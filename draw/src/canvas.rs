//! Immediate vector drawing into a pixel buffer, and the coverage of a shape.
mod coverage;
mod exact;
mod path;
#[cfg(test)]
mod tests;
pub use coverage::coverage;
pub use exact::Stencil;

use tiny_skia::{
    Color, FillRule, FilterQuality, Mask, Paint, PathBuilder, PathStroker, Pattern, Pixmap,
    PixmapMut, Shader, SpreadMode, Transform,
};
use xen_scene::{Fill, Outline, Rect, Stroke};

/// An affine map of the plane: `x' = a·x + c·y + e` and `y' = b·x + d·y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    /// Horizontal scale.
    pub a: f32,
    /// Vertical shear: how far `y'` moves per unit of `x`.
    pub b: f32,
    /// Horizontal shear: how far `x'` moves per unit of `y`.
    pub c: f32,
    /// Vertical scale.
    pub d: f32,
    /// Horizontal displacement.
    pub e: f32,
    /// Vertical displacement.
    pub f: f32,
}
impl Default for Affine {
    fn default() -> Self {
        Self::scale(1.)
    }
}
impl Affine {
    /// The same scale on both axes about the origin.
    pub const fn scale(scale: f32) -> Self {
        Self {
            a: scale,
            b: 0.,
            c: 0.,
            d: scale,
            e: 0.,
            f: 0.,
        }
    }
    fn map(self) -> Transform {
        Transform::from_row(self.a, self.b, self.c, self.d, self.e, self.f)
    }
}

/// A picture ready to be drawn by a [`Frame`]: its pixels are copied once, when it is made.
pub struct Image(Pixmap);
impl Image {
    /// Copy `width * height * 4` bytes of sRGB RGBA with straight (not premultiplied) alpha, row by row from the
    /// top. `None` when a side is zero or the bytes are not exactly that many.
    pub fn rgba(width: u32, height: u32, straight: &[u8]) -> Option<Self> {
        let mut pixmap = Pixmap::new(width, height)?;
        let pixels = pixmap.data_mut();
        if pixels.len() != straight.len() {
            return None;
        }
        for (to, from) in pixels.chunks_exact_mut(4).zip(straight.chunks_exact(4)) {
            let alpha = u16::from(from[3]);
            let scaled = |c: u8| ((u16::from(c) * alpha + 127) / 255) as u8;
            to.copy_from_slice(&[scaled(from[0]), scaled(from[1]), scaled(from[2]), from[3]]);
        }
        Some(Self(pixmap))
    }
}

/// What drawing keeps between frames: one clip mask and the pushed scopes, so that a steady stream of frames
/// of one size allocates nothing. It holds no pixels of its own; drop it to return its memory.
#[derive(Default)]
pub struct Canvas {
    mask: Option<Mask>,
    // Where the mask may be other than zero: left, top, right, bottom in whole pixels.
    inked: [u32; 4],
    // The clips changed since the mask was made: it is made again before it is drawn through.
    stale: bool,
    clips: Vec<(Transform, Rect)>,
    saved: Vec<(Transform, usize)>,
    exact: exact::Exact,
}
impl Canvas {
    /// A canvas that has drawn nothing yet.
    pub fn new() -> Self {
        Self::default()
    }
    /// Draw into `pixels`: `width * height * 4` bytes of premultiplied sRGB RGBA, row by row from the top, which
    /// later drawing covers. `None` when a side is zero or the bytes are not exactly that many. The frame starts
    /// with no clip and the identity map; what an earlier frame pushed is forgotten.
    pub fn begin<'a>(
        &'a mut self,
        pixels: &'a mut [u8],
        width: u32,
        height: u32,
    ) -> Option<Frame<'a>> {
        let target = PixmapMut::from_bytes(pixels, width, height)?;
        if self
            .mask
            .as_ref()
            .is_some_and(|mask| (mask.width(), mask.height()) != (width, height))
        {
            self.mask = None;
        }
        self.inked = [0, 0, width, height];
        self.stale = true;
        self.clips.clear();
        self.saved.clear();
        Some(Frame {
            target,
            canvas: self,
            transform: Transform::identity(),
        })
    }
    // The mask of the pushed clips, or none when nothing is pushed. A clip whose sides stay upright (no turn,
    // no shear) is a box, and so is any number of them: its coverage is written directly, over the box of the
    // one before it, so that a clip costs its own area, not the frame's. Other clips are rasterized in turn.
    fn clip(&mut self, width: u32, height: u32) -> Option<&Mask> {
        if self.clips.is_empty() {
            return None;
        }
        if self.mask.is_none() {
            // The frame has pixels, so a mask of its size exists.
            self.mask = Mask::new(width, height);
        }
        let mask = self.mask.as_mut()?;
        if std::mem::take(&mut self.stale) {
            let [left, top, right, bottom] = self.inked;
            for row in top..bottom {
                let at = (row * width) as usize;
                mask.data_mut()[at + left as usize..at + right as usize].fill(0);
            }
            let upright = |(map, _): &(Transform, Rect)| map.kx == 0. && map.ky == 0.;
            if self.clips.iter().all(upright) {
                let all = [0., 0., width as f32, height as f32];
                let [l, t, r, b] = self.clips.iter().fold(all, |[l, t, r, b], (map, rect)| {
                    let (x, y) = (rect.x * map.sx + map.tx, rect.y * map.sy + map.ty);
                    let (w, h) = (rect.w * map.sx, rect.h * map.sy);
                    if ![x, y, w, h].into_iter().all(f32::is_finite) {
                        return [f32::INFINITY; 4];
                    }
                    [
                        l.max(x.min(x + w)),
                        t.max(y.min(y + h)),
                        r.min(x.max(x + w)),
                        b.min(y.max(y + h)),
                    ]
                });
                // Nothing shows through clips that do not meet, or through one that is not a box of numbers.
                self.inked = if l < r && t < b {
                    [l.floor(), t.floor(), r.ceil(), b.ceil()].map(|side| side as u32)
                } else {
                    [0; 4]
                };
                let [left, top, right, bottom] = self.inked;
                let cover = |from: u32, low: f32, high: f32| {
                    (high.min(from as f32 + 1.) - low.max(from as f32)).clamp(0., 1.)
                };
                for row in top..bottom {
                    let down = cover(row, t, b);
                    let at = (row * width) as usize;
                    for column in left..right {
                        mask.data_mut()[at + column as usize] =
                            (down * cover(column, l, r) * 255.).round() as u8;
                    }
                }
            } else {
                self.inked = [0, 0, width, height];
                for (index, (map, rect)) in self.clips.iter().enumerate() {
                    let Some(rect) = tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.w, rect.h)
                    else {
                        // Nothing shows through a clip that is not a box of numbers.
                        mask.clear();
                        break;
                    };
                    let path = PathBuilder::from_rect(rect);
                    if index == 0 {
                        mask.fill_path(&path, FillRule::Winding, true, *map);
                    } else {
                        mask.intersect_path(&path, FillRule::Winding, true, *map);
                    }
                }
            }
        }
        self.mask.as_ref()
    }
}

/// One drawing in progress. Coordinates are in the units of the current map; colours are opaque `0xRRGGBB`
/// with an opacity from zero to one. Edges are antialiased.
pub struct Frame<'a> {
    target: PixmapMut<'a>,
    canvas: &'a mut Canvas,
    transform: Transform,
}
impl Frame<'_> {
    /// The current map from drawing units to pixels, every pushed map included.
    pub fn transform(&self) -> Affine {
        let t = self.transform;
        Affine {
            a: t.sx,
            b: t.ky,
            c: t.kx,
            d: t.sy,
            e: t.tx,
            f: t.ty,
        }
    }
    /// Replace every pixel inside the clip with this colour; with zero opacity the pixels become transparent.
    pub fn clear(&mut self, color: u32, opacity: f32) {
        let color = ink(color, opacity);
        let (width, height) = (self.target.width(), self.target.height());
        let Some(mask) = self.canvas.clip(width, height) else {
            return self.target.fill(color);
        };
        // The rasterizer scales a replacing colour by a mask instead of mixing it with what is there.
        let color = laid(color);
        let pixels = self.target.data_mut().chunks_exact_mut(4);
        for (pixel, &cover) in pixels.zip(mask.data()) {
            let cover = u16::from(cover);
            for (to, from) in pixel.iter_mut().zip(color) {
                *to =
                    ((u16::from(*to) * (255 - cover) + u16::from(from) * cover + 127) / 255) as u8;
            }
        }
    }
    /// Fill the inside of an outline.
    pub fn fill(&mut self, outline: &Outline, rule: Fill, color: u32, opacity: f32) {
        let Some(path) = path::of(outline.segments()) else {
            return;
        };
        self.cover(path, rule, color, opacity);
    }
    /// Draw a line along an outline. A zero width is the thinnest line the pixels can show.
    pub fn stroke(&mut self, outline: &Outline, stroke: Stroke, color: u32, opacity: f32) {
        let Some(path) = path::of(outline.segments()) else {
            return;
        };
        let map = self.transform;
        // How long the width is across the pixels, as the rasterizer measures it for the same decision.
        let across = |x: f32, y: f32| x.abs().max(y.abs()) + x.abs().min(y.abs()) / 2.;
        let width = stroke.width;
        let thin = across(width * map.sx, width * map.ky) <= 1.
            && across(width * map.kx, width * map.sy) <= 1.;
        if thin || width <= 0. || width.is_nan() {
            // A line no wider than a pixel is drawn as a hairline of thinned coverage, not as an outline.
            let mask = self.canvas.clip(self.target.width(), self.target.height());
            return self.target.stroke_path(
                &path,
                &solid(color, opacity),
                &path::stroke(stroke),
                map,
                mask,
            );
        }
        // The line's own outline, made in the drawing's units at the precision of the pixels it lands on.
        let precision = PathStroker::compute_resolution_scale(&map);
        let line = self
            .canvas
            .exact
            .stroker
            .stroke(&path, &path::stroke(stroke), precision);
        if let Some(line) = line {
            self.cover(line, Fill::NonZero, color, opacity);
        }
    }
    // Cover the inside of a path given in the drawing's units: exactly when it is small or busy and filled by
    // the non-zero rule, by the general rasterizer otherwise.
    fn cover(&mut self, path: tiny_skia::Path, rule: Fill, color: u32, opacity: f32) {
        let (width, height) = (self.target.width(), self.target.height());
        let clipped = self.canvas.clip(width, height).is_some();
        let Canvas { mask, exact, .. } = &mut *self.canvas;
        let mask = mask.as_ref().filter(|_| clipped);
        let lands = path.bounds().transform(self.transform);
        if matches!(rule, Fill::NonZero) && lands.is_some_and(|b| exact::suits(b, path.len())) {
            if let Some(path) = path.transform(self.transform) {
                exact.fill(&mut self.target, mask, &path, laid(ink(color, opacity)));
            }
            return;
        }
        self.target.fill_path(
            &path,
            &solid(color, opacity),
            path::rule(rule),
            self.transform,
            mask,
        );
    }
    /// Draw a stencil in a colour, with its origin at the point (`x`, `y`) of the current map, moved to the
    /// nearest whole pixel. The stencil is drawn as it was made, whatever the map stretches or turns: make it at
    /// the scale of [`transform`](Self::transform), and fill the outline itself where the map turns.
    pub fn stencil(&mut self, stencil: &Stencil, x: f32, y: f32, color: u32, opacity: f32) {
        let map = self.transform;
        let (x, y) = (
            map.sx * x + map.kx * y + map.tx,
            map.ky * x + map.sy * y + map.ty,
        );
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        let clipped = self
            .canvas
            .clip(self.target.width(), self.target.height())
            .is_some();
        let mask = self.canvas.mask.as_ref().filter(|_| clipped);
        let at = (x.round() as i32, y.round() as i32);
        stencil.draw(&mut self.target, mask, at, laid(ink(color, opacity)));
    }
    /// Draw a picture stretched to `rect`, smoothed where it is not drawn pixel for pixel.
    pub fn image(&mut self, image: &Image, rect: Rect) {
        let source = image.0.as_ref();
        let Some(to) = tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.w, rect.h) else {
            return;
        };
        let stretch = Transform::from_row(
            rect.w / source.width() as f32,
            0.,
            0.,
            rect.h / source.height() as f32,
            rect.x,
            rect.y,
        );
        let paint = Paint {
            shader: Pattern::new(
                source,
                SpreadMode::Pad,
                FilterQuality::Bilinear,
                1.,
                stretch,
            ),
            ..Paint::default()
        };
        let mask = self.canvas.clip(self.target.width(), self.target.height());
        self.target.fill_rect(to, &paint, self.transform, mask);
    }
    /// Keep later drawing inside `rect`, in the current units, and inside every clip already pushed, until the
    /// matching [`pop`](Self::pop). The first clip of a frame size allocates one byte per pixel, however many
    /// clips are pushed; a canvas kept across frames reuses it.
    pub fn push_clip(&mut self, rect: Rect) {
        let canvas = &mut *self.canvas;
        canvas.saved.push((self.transform, canvas.clips.len()));
        canvas.clips.push((self.transform, rect));
        canvas.stale = true;
    }
    /// Apply `local` before the current map, until the matching [`pop`](Self::pop).
    pub fn push_transform(&mut self, local: Affine) {
        let canvas = &mut *self.canvas;
        canvas.saved.push((self.transform, canvas.clips.len()));
        self.transform = self.transform.pre_concat(local.map());
    }
    /// End the innermost pushed clip or map. `false` when nothing is pushed.
    pub fn pop(&mut self) -> bool {
        let Some((transform, clips)) = self.canvas.saved.pop() else {
            return false;
        };
        self.transform = transform;
        if self.canvas.clips.len() != clips {
            self.canvas.clips.truncate(clips);
            self.canvas.stale = true;
        }
        true
    }
}

fn ink(color: u32, opacity: f32) -> Color {
    let [_, r, g, b] = color.to_be_bytes();
    let alpha = if opacity.is_finite() {
        (opacity.clamp(0., 1.) * 255.).round() as u8
    } else {
        0
    };
    Color::from_rgba8(r, g, b, alpha)
}

// A colour as the pixels hold it: premultiplied red, green, blue and alpha.
fn laid(color: Color) -> [u8; 4] {
    let color = color.premultiply().to_color_u8();
    [color.red(), color.green(), color.blue(), color.alpha()]
}

fn solid(color: u32, opacity: f32) -> Paint<'static> {
    Paint {
        shader: Shader::SolidColor(ink(color, opacity)),
        ..Paint::default()
    }
}
