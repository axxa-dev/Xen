use crate::Typeface;
use crate::emoji::{self, Shown};
use crate::typeface::{self, Drawn, Face, Fallbacks};
use read_fonts::{
    TableProvider,
    tables::kern::{Kern, SubtableKind},
};
#[cfg(feature = "bundled-font")]
use std::sync::OnceLock;
use unicode_segmentation::UnicodeSegmentation;
use xen_scene::{Element, FontProvider, Primitive, Rect, Resource, Scene};

#[cfg(feature = "bundled-font")]
struct Bundled {
    face: Face,
    // The label path rebuilds every edited character. Avoid walking cmap
    // for the common single-byte range without indexing the rest of Unicode.
    ascii: [u16; 128],
}
#[cfg(feature = "bundled-font")]
fn bundled(bold: bool) -> &'static Bundled {
    static FONTS: [OnceLock<Bundled>; 2] = [const { OnceLock::new() }; 2];
    FONTS[bold as usize].get_or_init(|| {
        let face = Face::bundled(bold);
        let ascii = std::array::from_fn(|i| face.index(i as u8 as char));
        Bundled { face, ascii }
    })
}

/// Report once that frame text has no face to be drawn in.
#[cfg(not(feature = "bundled-font"))]
pub fn missing_font() {
    static REPORT: std::sync::Once = std::sync::Once::new();
    REPORT.call_once(|| {
        log::error!("no font for frame text; register a Typeface::fallback or enable bundled-font")
    });
}

/// The unnamed label path: per-character advances and pair kerning, never shaping. The face is the bundled one, or
/// the first fallback without the `bundled-font` feature.
pub struct Simple<'a> {
    /// The face every character of the run is drawn in.
    pub font: &'a Face,
    #[cfg(feature = "bundled-font")]
    ascii: &'static [u16; 128],
    kern: Option<Kern<'a>>,
    size: f32,
}
impl<'a> Simple<'a> {
    /// The face of an unnamed run at `size` logical pixels. `None` only without the bundled font, when no fallback
    /// is registered.
    pub fn new(_bold: bool, size: f32, _faces: &'a Fallbacks<'_>) -> Option<Self> {
        #[cfg(feature = "bundled-font")]
        let Bundled { face: font, ascii } = bundled(_bold);
        #[cfg(not(feature = "bundled-font"))]
        let font = _faces.first()?;
        Some(Self {
            font,
            #[cfg(feature = "bundled-font")]
            ascii,
            kern: font.data.font.tables().kern().ok(),
            size,
        })
    }
    /// The ascent above the baseline and the distance between baselines, in logical pixels.
    pub fn metrics(&self) -> (f32, f32) {
        let m = &self.font.metrics;
        let scale = self.size / m.units;
        #[cfg(feature = "bundled-font")]
        let step = m.line * scale;
        #[cfg(not(feature = "bundled-font"))]
        let step = (m.line / m.units) * self.size;
        (m.ascent * scale, step)
    }
    #[inline]
    fn glyph(&self, ch: char) -> u16 {
        #[cfg(feature = "bundled-font")]
        if let Some(index) = self.ascii.get(ch as usize) {
            return *index;
        }
        self.font.index(ch)
    }
    /// The glyph of `ch`. `previous` carries the glyph before it from call to call; the kerning of the pair is
    /// added to `pen`.
    #[inline]
    fn index(&self, ch: char, previous: &mut Option<u16>, pen: &mut f32) -> u16 {
        let index = self.glyph(ch);
        if let Some(table) = &self.kern
            && let Some(left) = previous.replace(index)
        {
            let kern = table
                .subtables()
                .flatten()
                .filter(|s| s.is_horizontal() && !s.is_variable())
                .find_map(|s| match s.kind().ok()? {
                    SubtableKind::Format0(t) => t.kerning(left.into(), index.into()),
                    SubtableKind::Format2(t) => t.kerning(left.into(), index.into()),
                    SubtableKind::Format3(t) => t.kerning(left.into(), index.into()),
                    _ => None,
                });
            *pen += kern.unwrap_or_default() as f32 * (self.size / self.font.metrics.units);
        }
        index
    }
    /// Give every glyph of a line with the pen it is drawn at, starting from `pen`. A cluster the face lacks, or one
    /// that asks to be a picture, is drawn by `others` if they have it. Returns `false` when the pen passed `stop`
    /// and the rest was left out.
    pub fn walk(
        &self,
        line: &str,
        others: &Fallbacks<'_>,
        mut pen: f32,
        stop: f32,
        mut glyph: impl FnMut(&Self, f32, Drawn<'_>),
    ) -> bool {
        let plain = line.is_ascii();
        let mut previous = None;
        // Where what others drew ends, and where the cluster ends that was looked at last.
        let (mut taken, mut end) = (0, 0);
        // Whether nobody has any of it: they were asked for all of its characters then.
        let mut refused = false;
        for (at, ch) in line.char_indices() {
            if at < taken {
                continue;
            }
            // Allow for negative bearings beyond the edge.
            if pen > stop {
                return false;
            }
            let index = if plain {
                self.index(ch, &mut previous, &mut pen)
            } else {
                // Once for a cluster, and again for a picture that is joined to something that is none.
                if at >= end || !refused && emoji::is_picture(ch) {
                    let cluster = cluster(&line[at..]);
                    end = at + cluster.len();
                    refused = false;
                    let lacks = cluster
                        .chars()
                        .any(|ch| self.glyph(ch) == 0 && !emoji::is_silent(ch));
                    if lacks || emoji::shown(cluster) == Shown::Picture {
                        let given = others.cluster(cluster, self.size, &mut |drawn| {
                            glyph(self, pen, drawn);
                            pen += drawn.advance;
                        });
                        if given {
                            taken = end;
                            previous = None;
                            continue;
                        }
                        refused = true;
                    }
                }
                if emoji::is_silent(ch) {
                    continue;
                }
                self.index(ch, &mut previous, &mut pen)
            };
            let advance = self.font.advance(index, self.size);
            glyph(
                self,
                pen,
                Drawn {
                    other: None,
                    index,
                    dx: 0.,
                    dy: 0.,
                    advance,
                },
            );
            pen += advance;
        }
        true
    }
}

/// The first cluster of a text: what is read as one character. Unicode lets one have any length, with marks upon
/// marks and joiners without end. Here it ends after 256 bytes, several times as many as the longest anybody writes.
fn cluster(text: &str) -> &str {
    let some = &text[..text.floor_char_boundary(256)];
    some.graphemes(true).next().unwrap_or_default()
}

struct Fonts<'a> {
    fallbacks: Fallbacks<'a>,
}
impl<'a> Fonts<'a> {
    fn new(
        fallbacks: &'a [Resource],
        provider: Option<&'a FontProvider>,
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

/// A vertically centered block. Explicit newlines are respected;
/// horizontal alignment is evaluated independently per line.
///
/// It is cut at the sides of its rectangle. Above and below it is cut only where its lines do not stand in the rectangle:
/// a face may declare its lines without the marks of its capitals, so the ink of a line that does stand in it reaches out
/// by up to the size of the letters. [`Element::clipped`] cuts at every edge.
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
    /// The distance between baselines with these fallbacks. Zero when the size is outside 1 to 512 or no face
    /// exists.
    pub fn step(self, fonts: &Fallbacks<'_>) -> f32 {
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
                Some(&fonts.fallbacks),
                |glyph| pen += glyph.advance,
            );
            return pen;
        }
        let Some(font) = Simple::new(self.bold, self.size, &fonts.fallbacks) else {
            return 0.;
        };
        font.walk(line, &fonts.fallbacks, 0., f32::INFINITY, |_, at, glyph| {
            pen = at + glyph.advance;
        });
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

    /// Measure outside a scene, with an explicit fallback list and provider: what [`Self::measure_in`] takes from
    /// the frame.
    pub fn measure_with(self, fallbacks: &[Resource], provider: Option<&FontProvider>) -> TextSize {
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
            typeface: self.face.map(|face| face.resource.clone()),
            ligatures: self.face.is_none_or(|face| face.ligatures),
            weight: self.face.map_or(0, |face| face.weight),
            slant: self.face.map_or(0., |face| face.degrees),
            range: start..buffer.len(),
            color: self.color,
            clip,
        });
    }
}
/// What the ink of `lines` lines, each `step` high and the first from `top`, may cover of what is seen: `bounds`, and as
/// far as `size` past the edge beside a first or a last line that stands in it, to the nearest unit. There is an end to
/// that because marks can be piled on a letter without one.
pub(crate) fn room<A: Copy>(
    scene: &Scene<A>,
    bounds: Rect,
    top: f32,
    (lines, step): (usize, f32),
    size: f32,
) -> Rect {
    let stands = |line: f32| line > bounds.y - 0.5 && line + step < bounds.y + bounds.h + 0.5;
    let past = |line: f32| if stands(line) { size } else { 0. };
    let above = past(top);
    let below = past(top + lines.saturating_sub(1) as f32 * step);
    scene.visible(bounds.at(0., -above, bounds.w, bounds.h + above + below))
}

impl<A: Copy> Element<A> for Label<'_> {
    fn paint(mut self, scene: &mut Scene<A>, bounds: Rect) {
        self = self.at_height(scene.text_scale, bounds.h);
        let around = bounds.at(0., -self.size, bounds.w, bounds.h + 2. * self.size);
        let seen = scene.visible(around);
        if seen.w <= 0. || seen.h <= 0. || self.text.is_empty() {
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
        let clip = room(scene, bounds, top, (lines, step), self.size);
        if clip.h <= 0. {
            return;
        }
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

#[cfg(all(test, feature = "bundled-font"))]
mod tests {
    use super::*;

    /// The glyphs of a line in the face the engine was built with, and where the pen is for each.
    fn laid(line: &str) -> Vec<(u16, f32)> {
        let others = Fallbacks::new(&[], None);
        let mut glyphs = Vec::new();
        let label = Simple::new(false, 13., &others).unwrap();
        label.walk(line, &others, 0., f32::INFINITY, |_, pen, drawn| {
            glyphs.push((drawn.index, pen));
        });
        glyphs
    }

    #[test]
    fn a_cluster_takes_time_that_grows_with_its_length_and_no_faster() {
        let long = |mark: &str| format!("a{}b", mark.repeat(400_000));
        // Joiners have no glyph of their own, and this mark none in any face there is.
        let joiners = laid(&long("\u{200d}"));
        assert_eq!(joiners, laid("ab"));
        let marks = laid(&long("\u{1abe}"));
        assert_eq!(marks.len(), 400_002);
        assert!(marks[1..400_001].iter().all(|(index, _)| *index == 0));
    }
}
