use crate::typeface::{self, Fallbacks};
use crate::{Element, Primitive, Rect, Resource, Scene, Typeface};
#[cfg(feature = "bundled-font")]
use fontdue::Font;
#[cfg(feature = "bundled-font")]
use std::sync::OnceLock;

#[cfg(feature = "bundled-font")]
fn font(bold: bool) -> &'static Font {
    static FONTS: [OnceLock<Font>; 2] = [const { OnceLock::new() }; 2];
    FONTS[bold as usize].get_or_init(|| {
        let bytes = if bold {
            ttf_noto_sans::BOLD
        } else {
            ttf_noto_sans::REGULAR
        };
        Font::from_bytes(bytes, Default::default()).expect("embedded Noto Sans")
    })
}

#[cfg(not(feature = "bundled-font"))]
pub(crate) fn missing_font() {
    static REPORT: std::sync::Once = std::sync::Once::new();
    REPORT.call_once(|| {
        log::error!("no font for frame text; register a Typeface::fallback or enable bundled-font")
    });
}

// Simple text uses per-character advances and pair kerning, never shaping.
pub(crate) struct Simple<F> {
    pub(crate) font: F,
    size: f32,
}
#[cfg(feature = "bundled-font")]
impl Simple<&'static Font> {
    pub(crate) fn new(bold: bool, size: f32, _: &Fallbacks<'_>) -> Option<Self> {
        Some(Self {
            font: font(bold),
            size,
        })
    }
    pub(crate) fn metrics(&self) -> (f32, f32) {
        let m = self
            .font
            .horizontal_line_metrics(self.size)
            .expect("horizontal Noto Sans");
        (m.ascent, m.new_line_size)
    }
    #[inline]
    pub(crate) fn index(&self, ch: char, previous: &mut Option<u16>, pen: &mut f32) -> u16 {
        let index = self.font.lookup_glyph_index(ch);
        if let Some(left) = previous.replace(index) {
            *pen += self
                .font
                .horizontal_kern_indexed(left, index, self.size)
                .unwrap_or_default();
        }
        index
    }
    fn advance(&self, index: u16) -> f32 {
        self.font.metrics_indexed(index, self.size).advance_width
    }
}
#[cfg(not(feature = "bundled-font"))]
impl<'a, 'b> Simple<&'a typeface::Outline<'b>> {
    pub(crate) fn new(_: bool, size: f32, faces: &'a Fallbacks<'b>) -> Option<Self> {
        Some(Self {
            font: faces.first()?,
            size,
        })
    }
    pub(crate) fn metrics(&self) -> (f32, f32) {
        let face = &self.font.face;
        let ascent = face.ascender() as f32 * (self.size / face.units_per_em() as f32);
        (ascent, typeface::line_step(face) * self.size)
    }
    #[inline]
    pub(crate) fn index(&self, ch: char, previous: &mut Option<u16>, pen: &mut f32) -> u16 {
        use rustybuzz::ttf_parser::GlyphId;
        let face = &self.font.face;
        let index = face.glyph_index(ch).map_or(0, |id| id.0);
        if let Some(left) = previous.replace(index)
            && let Some(table) = face.tables().kern
        {
            let kern = table
                .subtables
                .into_iter()
                .filter(|s| s.horizontal && !s.variable)
                .find_map(|s| s.glyphs_kerning(GlyphId(left), GlyphId(index)));
            *pen += kern.unwrap_or_default() as f32 * (self.size / face.units_per_em() as f32);
        }
        index
    }
    fn advance(&self, index: u16) -> f32 {
        self.font.advance(index, self.size)
    }
}

struct Fonts<'a> {
    fallbacks: Fallbacks<'a>,
}
impl<'a> Fonts<'a> {
    fn new(
        fallbacks: &'a [Resource],
        provider: Option<&'a crate::FontProvider>,
        face: Option<&Typeface>,
    ) -> Self {
        Self {
            fallbacks: Fallbacks::styled(fallbacks, provider, face.map_or(0., |f| f.degrees)),
        }
    }
}

/// Horizontal placement of each line within the label’s logical bounds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    /// Place the line at the left edge without measuring for alignment.
    Start,
    /// Center the line’s advance width horizontally.
    Center,
    /// Align the end of the line’s advance with the right edge.
    End,
}

/// Natural size of a text block in logical pixels, measured by advances rather than ink bounds.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct TextSize {
    /// Advance of the widest line, or zero for empty text.
    pub width: f32,
    /// Line count times the primary face’s line step, or zero without a usable face.
    pub height: f32,
}

/// A clipped, vertically centered block. Explicit newlines are respected;
/// horizontal alignment is evaluated independently per line.
#[derive(Clone, Copy, Debug)]
pub struct Label<'a> {
    text: &'a str,
    size: f32,
    min_size: f32,
    color: u32,
    bold: bool,
    align: Align,
    pub(crate) face: Option<&'a Typeface>,
}
impl<'a> Label<'a> {
    /// Borrow text for a left-aligned label using the frame’s font chain.
    /// Specify font size in logical pixels and opaque color as `0xRRGGBB`.
    /// Painting applies [`Scene::text_scale`]; natural measurement does not.
    pub fn new(text: &'a str, size: f32, color: u32) -> Self {
        Self {
            text,
            size,
            min_size: size,
            color,
            bold: false,
            align: Align::Start,
            face: None,
        }
    }
    /// Select the bundled bold face. This has no effect on a label from
    /// [`Typeface::label`] or when the bundled font is disabled.
    pub fn bold(mut self) -> Self {
        self.bold = self.face.is_none() && cfg!(feature = "bundled-font");
        self
    }
    /// Choose horizontal alignment per line without changing the block’s natural size.
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }
    /// Shrink the whole block only when its longest line overflows. Leave
    /// one logical unit for rounding and clip at the requested size floor.
    /// The floor can never enlarge the label. Measurement stays unconstrained.
    pub fn shrink_to_fit(mut self, min_size: f32) -> Self {
        self.min_size = min_size.max(1.).min(self.size);
        self
    }
    pub(crate) fn step(self, fonts: &Fallbacks<'_>) -> f32 {
        if !(1.0..=512.0).contains(&self.size) {
            return 0.;
        }
        if let Some(face) = self.face {
            return self.size * face.line_step;
        }
        Simple::new(self.bold, self.size, fonts).map_or(0., |f| f.metrics().1)
    }
    fn width(self, line: &str, fonts: &Fonts<'a>) -> f32 {
        let mut pen = 0.;
        if let Some(face) = self.face {
            typeface::shape(
                &face.data,
                face.weight,
                face.slant,
                line,
                self.size,
                face.ligatures,
                |_, missing, _, _, advance| {
                    pen += missing
                        .and_then(|ch| fonts.fallbacks.advance(ch, self.size))
                        .unwrap_or(advance);
                },
            );
            return pen;
        }
        let Some(font) = Simple::new(self.bold, self.size, &fonts.fallbacks) else {
            return 0.;
        };
        let mut previous = None;
        for ch in line.chars() {
            let id = font.index(ch, &mut previous, &mut pen);
            if id == 0
                && let Some(width) = fonts.fallbacks.advance(ch, self.size)
            {
                pen += width;
            } else {
                pen += font.advance(id);
            }
        }
        pen
    }
    fn line_metrics(self, fonts: &Fonts<'a>) -> (usize, f32) {
        let mut count = 0;
        let mut width = 0.0_f32;
        for line in self.text.lines() {
            count += 1;
            width = width.max(self.width(line, fonts));
        }
        (count, width)
    }
    /// Logical advance and height using only this label's own face.
    /// Without a bundled or named face, use [`Self::measure_in`] instead.
    /// An unnamed label with no bundled face measures zero here.
    pub fn measure(self) -> TextSize {
        self.measure_with(&[], None)
    }
    /// Include the fallback faces registered so far in this frame.
    pub fn measure_in<A>(self, scene: &Scene<A>) -> TextSize {
        self.measure_with(&scene.fallback_fonts, scene.font_provider.as_ref())
    }

    /// Measure at the text scale and height limit used when painting. Includes
    /// the frame's fallbacks, but not any width-dependent shrinking or clipping.
    pub fn measure_at_height<A>(self, scene: &Scene<A>, height: f32) -> TextSize {
        self.at_height(scene.text_scale, height).measure_in(scene)
    }

    fn at_height(mut self, scale: f32, height: f32) -> Self {
        if scale != 1. {
            self.size = (self.size * scale).min(height / 1.36);
            self.min_size = self.min_size.min(self.size).min(10.);
        }
        self
    }

    pub(crate) fn measure_with(
        self,
        fallbacks: &[Resource],
        provider: Option<&crate::FontProvider>,
    ) -> TextSize {
        if self.text.is_empty() {
            return TextSize::default();
        }
        let fonts = Fonts::new(fallbacks, provider, self.face);
        let step = self.step(&fonts.fallbacks);
        if step == 0. {
            return TextSize::default();
        }
        let (lines, width) = self.line_metrics(&fonts);
        TextSize {
            width,
            height: lines as f32 * step,
        }
    }
    pub(crate) fn emit(
        self,
        buffer: &mut String,
        primitives: &mut Vec<Primitive>,
        clip: Rect,
        x: f32,
        y: f32,
        text: &str,
    ) {
        if text.is_empty() {
            return;
        }
        let start = buffer.len();
        buffer.push_str(text);
        primitives.push(Primitive::Text {
            x,
            y,
            size: self.size,
            bold: self.bold,
            typeface: self.face.map(|face| face.data.clone()),
            ligatures: self.face.is_none_or(|face| face.ligatures),
            weight: self.face.map_or(0, |face| face.weight),
            slant: self.face.map_or(0., |face| face.degrees),
            range: start..buffer.len(),
            color: self.color,
            clip,
        });
    }
}
impl<A: Copy> Element<A> for Label<'_> {
    fn paint(mut self, scene: &mut Scene<A>, bounds: Rect) {
        self = self.at_height(scene.text_scale, bounds.h);
        let clip = scene.visible(bounds);
        if clip.w <= 0. || clip.h <= 0. || self.text.is_empty() {
            return;
        }
        let fonts = Fonts::new(
            &scene.fallback_fonts,
            scene.font_provider.as_ref(),
            self.face,
        );
        let mut step = self.step(&fonts.fallbacks);
        if step == 0. {
            #[cfg(not(feature = "bundled-font"))]
            if self.face.is_none() && scene.fallback_fonts.is_empty() {
                missing_font();
            }
            return;
        }
        let mut single_width = None;
        let lines = if self.min_size < self.size {
            let (count, width) = self.line_metrics(&fonts);
            if width > bounds.w {
                self.size = (self.size * (bounds.w - 1.) / width).max(self.min_size);
                step = self.step(&fonts.fallbacks);
            } else if count == 1 {
                single_width = Some(width);
            }
            count
        } else {
            self.text.lines().count()
        };
        let top = bounds.y + (bounds.h - lines as f32 * step) * 0.5;
        let mut emit =
            |x, y, text: &str| self.emit(&mut scene.text, &mut scene.primitives, clip, x, y, text);
        if self.align == Align::Start {
            emit(bounds.x, top, self.text);
            return;
        }
        for (i, line) in self.text.lines().enumerate() {
            let gap = bounds.w - single_width.unwrap_or_else(|| self.width(line, &fonts));
            let x = bounds.x
                + if self.align == Align::End {
                    gap
                } else {
                    gap * 0.5
                };
            emit(x, top + i as f32 * step, line);
        }
    }
}
