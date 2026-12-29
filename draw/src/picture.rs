//! Glyphs that bring their own colours: `COLR` layers and gradients, and the images of `sbix` and `CBDT` (D-0048).
use crate::typeface::{Face, mask_fits};
use read_fonts::{
    model::{
        Font,
        glyph::{
            bitmap::{BitmapGlyph, Pixels},
            color::{Brush, ColorGlyph, ColorStop, PaintSink},
            outline::{DrawMemory, DrawOptions, PathSink},
        },
        metrics::GlyphExtents,
    },
    tables::colr::{CompositeMode, Extend},
    types::{BoundingBox, GlyphId, Matrix},
};
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, GradientStop, LinearGradient, Mask, Paint, Path,
    PathBuilder, Pixmap, PixmapPaint, Point, RadialGradient, Shader, SpreadMode, SweepGradient,
    Transform,
};

/// A coloured glyph at one size, in straight RGBA.
pub struct Picture {
    /// The first column, from the pen.
    pub left: i32,
    /// The first row, from the baseline, downward.
    pub top: i32,
    /// Columns.
    pub width: u32,
    /// Rows.
    pub height: u32,
    /// Four bytes a pixel, not multiplied by the alpha.
    pub rgba: Vec<u8>,
    /// Some of it is drawn in the ink of the text, so it is a picture for that ink only.
    pub inked: bool,
}

/// Groups inside groups a glyph may open; what is deeper is drawn without its group.
const GROUPS: usize = 16;
/// The index of the palette that stands for the ink of the text.
const INK: u16 = 0xffff;

/// What a glyph has its colours from.
enum Colours<'a> {
    Layers(ColorGlyph<'a>),
    /// An image, and the box it fills in font units, `y` upward.
    Image(BitmapGlyph<'a>, [f32; 4]),
}

impl Face {
    /// Whether the face draws this glyph in its own colours.
    pub fn has_picture(&self, index: u16) -> bool {
        let (font, id) = (&self.data.font, GlyphId::from(index));
        font.color_glyphs().get(id).is_some() || strike(font, id, 1.).is_some()
    }

    /// The columns and rows of [`picture`](Self::picture), without drawing it. `None` when there is none.
    pub fn picture_size(&self, index: u16, size: f32) -> Option<(u32, u32)> {
        let (_, area) = self.colours(index, size)?;
        Some((area.width, area.height))
    }

    /// The glyph in its own colours at `size` pixels, for text in `ink` (`0xRRGGBB`). `None` when the face has no
    /// colours for it, or when it is too large to keep.
    pub fn picture(&self, index: u16, size: f32, ink: u32) -> Option<Picture> {
        let (colours, area) = self.colours(index, size)?;
        let scale = size / self.metrics.units;
        match colours {
            Colours::Layers(glyph) => self.layers(&glyph, area, scale, ink),
            Colours::Image(glyph, around) => image(&glyph, around, area, scale),
        }
    }

    /// The layers of a glyph or else its image, and the pixels they take.
    fn colours(&self, index: u16, size: f32) -> Option<(Colours<'_>, Area)> {
        let (font, id) = (&self.data.font, GlyphId::from(index));
        let scale = size / self.metrics.units;
        let layers = font.color_glyphs().get(id).and_then(|glyph| {
            let around = match glyph.clip_box() {
                Some(b) => [b.x_min, b.y_min, b.x_max, b.y_max],
                None => sides(&glyph.extents().ok()?),
            };
            Some((Colours::Layers(glyph), Area::new(around, scale)?))
        });
        layers.or_else(|| {
            let glyph = strike(font, id, size)?;
            let [x0, y0, x1, y1] = sides(&glyph.extents());
            let (x, y) = (glyph.x_bearing() as f32, glyph.y_bearing() as f32);
            let around = [x0 + x, y0 + y, x1 + x, y1 + y];
            Some((Colours::Image(glyph, around), Area::new(around, scale)?))
        })
    }

    fn layers(&self, glyph: &ColorGlyph<'_>, area: Area, scale: f32, ink: u32) -> Option<Picture> {
        let font = &self.data.font;
        let palettes = font.palettes();
        let mut painter = Painter {
            font,
            colors: palettes.get(0).map_or(&[][..], |palette| palette.colors()),
            ink,
            inked: false,
            groups: vec![(
                Pixmap::new(area.width, area.height)?,
                CompositeMode::SrcOver,
            )],
            unopened: 0,
            maps: vec![Transform::from_row(
                scale,
                0.,
                0.,
                -scale,
                -area.left as f32,
                -area.top as f32,
            )],
            clips: Vec::new(),
        };
        glyph.paint(&mut painter).ok()?;
        while painter.groups.len() > 1 {
            painter.close();
        }
        let inked = painter.inked;
        let (pixels, _) = painter.groups.pop()?;
        Some(area.picture(pixels, inked))
    }
}

fn sides(e: &GlyphExtents<f32>) -> [f32; 4] {
    [
        e.x_bearing,
        e.y_bearing - e.height,
        e.x_bearing + e.width,
        e.y_bearing,
    ]
}

/// The whole pixels a glyph takes.
struct Area {
    left: i32,
    top: i32,
    width: u32,
    height: u32,
}
impl Area {
    /// Around a box in font units, `y` upward.
    fn new([x0, y0, x1, y1]: [f32; 4], scale: f32) -> Option<Self> {
        let (left, top) = ((x0 * scale).floor(), (-y1 * scale).floor());
        let width = (x1 * scale).ceil() - left;
        let height = (-y0 * scale).ceil() - top;
        // A comparison with a NaN is false.
        if !(width > 0. && height > 0. && width < 65_536. && height < 65_536.) {
            return None;
        }
        let area = Self {
            left: left as i32,
            top: top as i32,
            width: width as u32,
            height: height as u32,
        };
        mask_fits(area.width, area.height).then_some(area)
    }
    fn picture(self, pixels: Pixmap, inked: bool) -> Picture {
        Picture {
            left: self.left,
            top: self.top,
            width: self.width,
            height: self.height,
            rgba: pixels.take_demultiplied(),
            inked,
        }
    }
}

/// The image of a glyph in colour, from the strike nearest above the size.
fn strike(font: &Font, id: GlyphId, size: f32) -> Option<BitmapGlyph<'_>> {
    let strikes = font.bitmap_strikes();
    if strikes.is_empty() {
        return None;
    }
    strikes
        .select_bitmap(id, Some(size))
        .filter(|glyph| matches!(glyph.pixels(), Pixels::Png(_) | Pixels::Bgra(_)))
}

fn image(glyph: &BitmapGlyph<'_>, around: [f32; 4], area: Area, scale: f32) -> Option<Picture> {
    let source = match glyph.pixels() {
        Pixels::Png(data) => Pixmap::decode_png(data).ok()?,
        Pixels::Bgra(pixels) => {
            // Already multiplied by the alpha, as a pixmap wants it.
            let mut map = Pixmap::new(pixels.width(), pixels.height())?;
            for (to, from) in map
                .data_mut()
                .chunks_exact_mut(4)
                .zip(pixels.rows().flat_map(|row| row.as_chunks::<4>().0))
            {
                let [b, g, r, a] = *from;
                to.copy_from_slice(&[r.min(a), g.min(a), b.min(a), a]);
            }
            map
        }
        Pixels::Mask(_) => return None,
    };
    let mut pixels = Pixmap::new(area.width, area.height)?;
    let (wide, high) = (
        (around[2] - around[0]) * scale,
        (around[3] - around[1]) * scale,
    );
    let source = reduced(source, wide, high);
    pixels.draw_pixmap(
        0,
        0,
        source.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..PixmapPaint::default()
        },
        Transform::from_row(
            wide / source.width() as f32,
            0.,
            0.,
            high / source.height() as f32,
            around[0] * scale - area.left as f32,
            -around[3] * scale - area.top as f32,
        ),
        None,
    );
    Some(area.picture(pixels, false))
}

/// Halve an image while it is at least twice as large as it will be drawn, so that every pixel of it counts.
fn reduced(mut source: Pixmap, wide: f32, high: f32) -> Pixmap {
    while source.width() as f32 >= 2. * wide
        && source.height() as f32 >= 2. * high
        && source.width() > 1
        && source.height() > 1
    {
        let (w, h) = (source.width() / 2, source.height() / 2);
        let Some(mut half) = Pixmap::new(w, h) else {
            break;
        };
        let (from, stride) = (source.data(), source.width() as usize * 4);
        for (y, row) in half.data_mut().chunks_exact_mut(w as usize * 4).enumerate() {
            for (x, to) in row.iter_mut().enumerate() {
                let at = 2 * y * stride + 2 * (x / 4) * 4 + x % 4;
                let sum = [at, at + 4, at + stride, at + stride + 4]
                    .iter()
                    .map(|&at| u32::from(from[at]))
                    .sum::<u32>();
                *to = ((sum + 2) / 4) as u8;
            }
        }
        source = half;
    }
    source
}

struct Painter<'a> {
    font: &'a Font,
    colors: &'a [read_fonts::tables::cpal::ColorRecord],
    ink: u32,
    inked: bool,
    /// The pixels of each open group and how it goes onto the one under it; the first is the glyph.
    groups: Vec<(Pixmap, CompositeMode)>,
    unopened: usize,
    maps: Vec<Transform>,
    /// What may be drawn on, each within the one before it.
    clips: Vec<Mask>,
}

impl Painter<'_> {
    fn map(&self) -> Transform {
        self.maps.last().copied().unwrap_or_default()
    }
    fn outline(&self, glyph: GlyphId) -> Option<Path> {
        let mut pen = Pen(PathBuilder::new());
        self.font
            .outline_glyphs()
            .get(glyph)?
            .draw(&DrawOptions::new(), DrawMemory::Scratch, &mut pen)
            .ok()?;
        pen.0.finish()
    }
    fn clip(&mut self, path: Option<Path>, map: Transform) {
        let (pixels, _) = &self.groups[0];
        let size = (pixels.width(), pixels.height());
        let Some(mut mask) = self.clips.last().cloned().or_else(|| {
            let mut all = Mask::new(size.0, size.1)?;
            all.data_mut().fill(255);
            Some(all)
        }) else {
            return;
        };
        match path {
            Some(path) => mask.intersect_path(&path, FillRule::Winding, true, map),
            // A glyph without an outline leaves nothing to draw on.
            None => mask.clear(),
        }
        self.clips.push(mask);
    }
    fn color(&mut self, index: u16, alpha: f32) -> Color {
        let [r, g, b, a] = if index == INK {
            self.inked = true;
            let [_, r, g, b] = self.ink.to_be_bytes();
            [r, g, b, 255]
        } else {
            self.colors
                .get(usize::from(index))
                .map_or([0, 0, 0, 0], |c| [c.red, c.green, c.blue, c.alpha])
        };
        let part = |v: u8| f32::from(v) / 255.;
        let alpha = (part(a) * alpha).clamp(0., 1.);
        Color::from_rgba(part(r), part(g), part(b), alpha).unwrap_or(Color::TRANSPARENT)
    }
    fn stops(&mut self, stops: &[ColorStop], last: &mut Color) -> Vec<GradientStop> {
        stops
            .iter()
            .map(|stop| {
                *last = self.color(stop.palette_index, stop.alpha);
                GradientStop::new(stop.offset, *last)
            })
            .collect()
    }
    fn shader(&mut self, brush: &Brush<'_>, map: Transform) -> Shader<'static> {
        let point = |p: &read_fonts::types::Point<f32>| Point::from_xy(p.x, p.y);
        let mut last = Color::TRANSPARENT;
        let made = match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => return Shader::SolidColor(self.color(*palette_index, *alpha)),
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => {
                let stops = self.stops(color_stops, &mut last);
                LinearGradient::new(point(p0), point(p1), stops, spread(*extend), map)
            }
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
            } => {
                let stops = self.stops(color_stops, &mut last);
                RadialGradient::new(
                    point(c0),
                    r0.max(0.),
                    point(c1),
                    r1.max(0.),
                    stops,
                    spread(*extend),
                    map,
                )
            }
            Brush::SweepGradient {
                c0,
                start_angle,
                end_angle,
                color_stops,
                extend,
            } => {
                // The angles are given clockwise and the units of a font go upward: turn them over at the centre.
                let map = map
                    .pre_translate(c0.x, c0.y)
                    .pre_scale(1., -1.)
                    .pre_translate(-c0.x, -c0.y);
                let stops = self.stops(color_stops, &mut last);
                SweepGradient::new(
                    point(c0),
                    *start_angle,
                    *end_angle,
                    stops,
                    spread(*extend),
                    map,
                )
            }
        };
        // A gradient without an extent is its last colour.
        made.unwrap_or(Shader::SolidColor(last))
    }
    /// Draw `path`, in pixels, where the clip lets it, or everywhere. `map` takes the units of the brush to pixels.
    fn paint(&mut self, path: Option<Path>, brush: &Brush<'_>, map: Transform) {
        let paint = Paint {
            shader: self.shader(brush, map),
            anti_alias: true,
            ..Paint::default()
        };
        let Some((pixels, _)) = self.groups.last_mut() else {
            return;
        };
        let clip = self.clips.last();
        if let Some(path) = path {
            pixels.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                clip,
            );
        } else if let Some(all) =
            tiny_skia::Rect::from_xywh(0., 0., pixels.width() as f32, pixels.height() as f32)
        {
            pixels.fill_rect(all, &paint, Transform::identity(), clip);
        }
    }
    fn close(&mut self) {
        if self.unopened > 0 {
            self.unopened -= 1;
            return;
        }
        if self.groups.len() < 2 {
            return;
        }
        if let Some((group, mode)) = self.groups.pop()
            && let Some((under, _)) = self.groups.last_mut()
        {
            under.draw_pixmap(
                0,
                0,
                group.as_ref(),
                &PixmapPaint {
                    blend_mode: blend(mode),
                    ..PixmapPaint::default()
                },
                Transform::identity(),
                self.clips.last(),
            );
        }
    }
}

impl PaintSink for Painter<'_> {
    fn push_transform(&mut self, t: Matrix<f32>) {
        let map = self
            .map()
            .pre_concat(Transform::from_row(t.xx, t.yx, t.xy, t.yy, t.dx, t.dy));
        self.maps.push(map);
    }
    fn pop_transform(&mut self) {
        if self.maps.len() > 1 {
            self.maps.pop();
        }
    }
    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        self.clip(self.outline(glyph), self.map());
    }
    fn push_clip_box(&mut self, b: BoundingBox<f32>) {
        let path = tiny_skia::Rect::from_ltrb(b.x_min, b.y_min, b.x_max, b.y_max)
            .map(PathBuilder::from_rect);
        self.clip(path, self.map());
    }
    fn pop_clip(&mut self) {
        self.clips.pop();
    }
    fn fill(&mut self, brush: Brush<'_>) {
        self.paint(None, &brush, self.map());
    }
    fn fill_glyph(
        &mut self,
        glyph: GlyphId,
        brush_transform: Option<Matrix<f32>>,
        brush: Brush<'_>,
    ) {
        let at = self.map();
        let Some(path) = self.outline(glyph).and_then(|path| path.transform(at)) else {
            return;
        };
        let map = brush_transform.map_or(at, |t| {
            at.pre_concat(Transform::from_row(t.xx, t.yx, t.xy, t.yy, t.dx, t.dy))
        });
        self.paint(Some(path), &brush, map);
    }
    fn push_layer(&mut self, mode: CompositeMode) {
        let (pixels, _) = &self.groups[0];
        if self.unopened == 0
            && self.groups.len() <= GROUPS
            && let Some(group) = Pixmap::new(pixels.width(), pixels.height())
        {
            self.groups.push((group, mode));
        } else {
            self.unopened += 1;
        }
    }
    fn pop_layer(&mut self) {
        self.close();
    }
}

struct Pen(PathBuilder);
impl PathSink for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

fn spread(extend: Extend) -> SpreadMode {
    match extend {
        Extend::Repeat => SpreadMode::Repeat,
        Extend::Reflect => SpreadMode::Reflect,
        _ => SpreadMode::Pad,
    }
}

fn blend(mode: CompositeMode) -> BlendMode {
    use CompositeMode as M;
    match mode {
        M::Clear => BlendMode::Clear,
        M::Src => BlendMode::Source,
        M::Dest => BlendMode::Destination,
        M::DestOver => BlendMode::DestinationOver,
        M::SrcIn => BlendMode::SourceIn,
        M::DestIn => BlendMode::DestinationIn,
        M::SrcOut => BlendMode::SourceOut,
        M::DestOut => BlendMode::DestinationOut,
        M::SrcAtop => BlendMode::SourceAtop,
        M::DestAtop => BlendMode::DestinationAtop,
        M::Xor => BlendMode::Xor,
        M::Plus => BlendMode::Plus,
        M::Screen => BlendMode::Screen,
        M::Overlay => BlendMode::Overlay,
        M::Darken => BlendMode::Darken,
        M::Lighten => BlendMode::Lighten,
        M::ColorDodge => BlendMode::ColorDodge,
        M::ColorBurn => BlendMode::ColorBurn,
        M::HardLight => BlendMode::HardLight,
        M::SoftLight => BlendMode::SoftLight,
        M::Difference => BlendMode::Difference,
        M::Exclusion => BlendMode::Exclusion,
        M::Multiply => BlendMode::Multiply,
        M::HslHue => BlendMode::Hue,
        M::HslSaturation => BlendMode::Saturation,
        M::HslColor => BlendMode::Color,
        M::HslLuminosity => BlendMode::Luminosity,
        _ => BlendMode::SourceOver,
    }
}
