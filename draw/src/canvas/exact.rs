//! Exact-area coverage for outlines that are small or busy. The general rasterizer pays a fixed price for
//! every antialiased path, and a canvas of many short strokes, or a line of text, is mostly that price. The
//! rasterizer of the engine's glyphs costs what the outline's box and edges cost.
use super::path;
use ab_glyph_rasterizer::{Point, Rasterizer, point};
use tiny_skia::{Mask, Path, PathSegment, PathStroker, PixmapMut, Rect, Transform};
use xen_scene::Outline;

/// A box of at most this many pixels is accumulated whatever is in it.
const SMALL: usize = 1 << 10;
/// A larger box is accumulated when it has at most this many pixels for each segment of its outline: a line
/// of text is, a plain panel is not.
const BUSY: usize = 64;
/// The largest box that is accumulated: its scratch is four bytes for each pixel.
const LARGEST: usize = 1 << 18;

/// What the route keeps between drawings, so that a stream of small shapes allocates nothing.
pub(super) struct Exact {
    raster: Rasterizer,
    pub(super) stroker: PathStroker,
}
impl Default for Exact {
    fn default() -> Self {
        Self {
            raster: Rasterizer::new(0, 0),
            stroker: PathStroker::new(),
        }
    }
}

/// Whether an outline of `segments` pieces whose pixels lie in `bounds` is drawn by this route.
pub(super) fn suits(bounds: Rect, segments: usize) -> bool {
    let area = sides(bounds).map_or(usize::MAX, |(_, _, width, height)| {
        width.saturating_mul(height)
    });
    area <= SMALL || (area <= LARGEST && area <= segments.saturating_mul(BUSY))
}

// The whole pixels around a box, with one more on every side: a curve may bulge past the box of its points
// by less than that. Left, top, width, height; none when the box is not one a canvas can hold.
fn sides(bounds: Rect) -> Option<(i32, i32, usize, usize)> {
    const FAR: f32 = 1e6;
    let inside = |side: f32| (-FAR..=FAR).contains(&side);
    if ![bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
        .into_iter()
        .all(inside)
    {
        return None;
    }
    let (left, top) = (
        bounds.left().floor() as i32 - 1,
        bounds.top().floor() as i32 - 1,
    );
    let width = (bounds.right().ceil() as i32 + 1 - left) as usize;
    let height = (bounds.bottom().ceil() as i32 + 1 - top) as usize;
    Some((left, top, width, height))
}

// Accumulate the signed area of `path`, which is in pixels, into a grid around it. The grid's left and top.
fn accumulate(raster: &mut Rasterizer, path: &Path) -> Option<(i32, i32)> {
    let (left, top, width, height) = sides(path.bounds())?;
    raster.reset(width, height);
    let at = |p: tiny_skia::Point| point(p.x - left as f32, p.y - top as f32);
    let (mut first, mut last): (Point, Point) = (point(0., 0.), point(0., 0.));
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => {
                // A contour left open is filled as if it were closed.
                raster.draw_line(last, first);
                first = at(p);
                last = first;
            }
            PathSegment::LineTo(p) => {
                raster.draw_line(last, at(p));
                last = at(p);
            }
            PathSegment::QuadTo(c, p) => {
                raster.draw_quad(last, at(c), at(p));
                last = at(p);
            }
            PathSegment::CubicTo(a, b, p) => {
                raster.draw_cubic(last, at(a), at(b), at(p));
                last = at(p);
            }
            PathSegment::Close => {
                raster.draw_line(last, first);
                last = first;
            }
        }
    }
    raster.draw_line(last, first);
    Some((left, top))
}

// Overlapping turns of one outline cover a pixel more than once; it is still one pixel.
fn level(cover: f32) -> u8 {
    (cover.min(1.) * 255. + 0.5) as u8
}

// Mix a premultiplied colour over one pixel through `cover` of 1 to 255.
fn mix(pixel: &mut [u8], color: [u8; 4], cover: u32) {
    if cover == 255 && color[3] == 255 {
        return pixel.copy_from_slice(&color);
    }
    let keep = 255 - (u32::from(color[3]) * cover + 127) / 255;
    for (to, from) in pixel.iter_mut().zip(color) {
        *to = ((u32::from(from) * cover + u32::from(*to) * keep + 127) / 255) as u8;
    }
}

impl Exact {
    /// Mix `color` (premultiplied) over the pixels inside `path`, which is in pixels and filled by the
    /// non-zero rule, and inside `clip`. The caller asked [`suits`] first.
    pub(super) fn fill(
        &mut self,
        target: &mut PixmapMut<'_>,
        clip: Option<&Mask>,
        path: &Path,
        color: [u8; 4],
    ) {
        let Some((left, top)) = accumulate(&mut self.raster, path) else {
            return;
        };
        let (columns, rows) = (target.width() as i32, target.height() as i32);
        let clip = clip.map(Mask::data);
        let pixels = target.data_mut();
        self.raster.for_each_pixel_2d(|x, y, cover| {
            let (x, y) = (x as i32 + left, y as i32 + top);
            if cover <= 0. || x < 0 || y < 0 || x >= columns || y >= rows {
                return;
            }
            let at = (y * columns + x) as usize;
            let mut cover = u32::from(level(cover));
            if let Some(clip) = clip {
                cover = (cover * u32::from(clip[at]) + 127) / 255;
            }
            if cover != 0 {
                mix(&mut pixels[at * 4..at * 4 + 4], color, cover);
            }
        });
    }
}

/// The coverage of an outline at one size, made once and drawn many times in any colour: a label, a marker.
/// A [`Frame`](super::Frame) draws it at whole pixels, for the cost of the pixels it covers.
pub struct Stencil {
    left: i32,
    top: i32,
    width: usize,
    cover: Box<[u8]>,
}
impl Stencil {
    /// The inside of `outline` by the non-zero rule, with its units stretched to `scale` pixels each. `None`
    /// when nothing is inside, or the box is larger than a quarter of a million pixels.
    pub fn new(outline: &Outline, scale: f32) -> Option<Self> {
        let path = path::of(outline.segments())?.transform(Transform::from_scale(scale, scale))?;
        let (_, _, width, height) = sides(path.bounds())?;
        if width.saturating_mul(height) > LARGEST {
            return None;
        }
        let mut raster = Rasterizer::new(0, 0);
        let (left, top) = accumulate(&mut raster, &path)?;
        let mut cover = vec![0; width * height].into_boxed_slice();
        raster.for_each_pixel(|at, value| cover[at] = level(value));
        cover.iter().any(|&level| level != 0).then_some(Self {
            left,
            top,
            width,
            cover,
        })
    }
    /// The bytes this stencil holds, for a cache that bounds what it keeps.
    pub fn bytes(&self) -> usize {
        self.cover.len()
    }
    /// Mix `color` (premultiplied) through the stencil with its origin at the pixel (`x`, `y`), inside `clip`.
    pub(super) fn draw(
        &self,
        target: &mut PixmapMut<'_>,
        clip: Option<&Mask>,
        (x, y): (i32, i32),
        color: [u8; 4],
    ) {
        let (columns, rows) = (target.width() as i32, target.height() as i32);
        let clip = clip.map(Mask::data);
        let pixels = target.data_mut();
        let left = x.saturating_add(self.left);
        // The columns of the stencil that land on the canvas.
        let from = (-i64::from(left)).clamp(0, self.width as i64) as usize;
        let to = (i64::from(columns) - i64::from(left)).clamp(0, self.width as i64) as usize;
        for (row, line) in self.cover.chunks_exact(self.width).enumerate() {
            let down = i64::from(y) + i64::from(self.top) + row as i64;
            if down < 0 || down >= i64::from(rows) || from >= to {
                continue;
            }
            let start = down as usize * columns as usize + (i64::from(left) + from as i64) as usize;
            for (offset, &level) in line[from..to].iter().enumerate() {
                if level == 0 {
                    continue;
                }
                let at = start + offset;
                let mut cover = u32::from(level);
                if let Some(clip) = clip {
                    cover = (cover * u32::from(clip[at]) + 127) / 255;
                }
                if cover != 0 {
                    mix(&mut pixels[at * 4..at * 4 + 4], color, cover);
                }
            }
        }
    }
}
