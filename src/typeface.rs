use crate::{Label, Rect, Resource, Scene, TextSize};
use rustybuzz::{Face, Feature, UnicodeBuffer, ttf_parser};
use std::{borrow::Cow, cell::OnceCell, fmt, sync::Arc};

/// An application-owned OpenType face with shared immutable bytes. Keep it across
/// frames so cloned faces and painted runs share the same resource identity.
#[derive(Clone)]
pub struct Typeface {
    pub(crate) data: Resource,
    pub(crate) ligatures: bool,
    pub(crate) weight: u16,
    pub(crate) line_step: f32,
}
impl fmt::Debug for Typeface {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Typeface")
            .field("id", &self.data.id())
            .field("ligatures", &self.ligatures)
            .field("weight", &self.weight)
            .finish()
    }
}
impl Typeface {
    /// Parse face index zero with ligatures enabled. Return an error if the bytes
    /// cannot be read as an OpenType face.
    pub fn new(bytes: impl Into<Arc<[u8]>>) -> Result<Self, &'static str> {
        let data = Resource::new(bytes);
        let face = Face::from_slice(data.bytes(), 0).ok_or("invalid OpenType face")?;
        let line_step = line_step(&face);
        Ok(Self {
            data,
            ligatures: true,
            weight: 0,
            line_step,
        })
    }
    /// Ordered outline fallbacks, shared by labels and explicitly shaped text.
    /// Append this face before measuring or painting; scene reset clears the list.
    pub fn fallback<A>(&self, scene: &mut Scene<A>) {
        scene.fallback_fonts.push(self.data.clone());
    }
    /// Set shaping for subsequent runs. Passing `false` disables the `liga` and
    /// `calt` features; `true` uses the shaper’s defaults.
    pub fn ligatures(mut self, enabled: bool) -> Self {
        self.ligatures = enabled;
        self
    }
    /// Select a position on the face's weight axis (`wght`), from 1 to 1000: 400 is regular and 700 bold.
    /// Zero returns to the face's own default, and a face without a weight axis is drawn as it is.
    /// Every weight of one face shares its bytes; their glyphs stay apart in the cache.
    pub fn weight(mut self, weight: u16) -> Self {
        self.weight = weight.min(1000);
        // A face may space its lines differently at each weight: text is measured with the step it is drawn with.
        if let Some(face) = shaper(self.data.bytes(), self.weight) {
            self.line_step = line_step(&face);
        }
        self
    }
    /// Logical advance of the widest independently shaped line.
    /// The requested font size and returned width are in logical pixels.
    pub fn width(&self, text: &str, size: f32) -> f32 {
        self.measure(text, size).width
    }
    /// `text` with a line break wherever its words would pass `width` at `size`, so that a label of it stands in a column that
    /// wide. The breaks the text already has are kept, a line breaks between words, and a word wider than the column alone
    /// breaks between its letters. Text that fits is given back as it is, without being copied.
    pub fn wrap<'t>(&self, text: &'t str, size: f32, width: f32) -> Cow<'t, str> {
        if !(1.0..=512.).contains(&size) || !width.is_finite() {
            return Cow::Borrowed(text);
        }
        let Some(face) = shaper(self.data.bytes(), self.weight) else {
            return Cow::Borrowed(text);
        };
        let advance = |piece: &str| {
            let mut pen = 0.;
            shape(&face, piece, size, self.ligatures, |_, _, _, _, advance| {
                pen += advance
            });
            pen
        };
        if text.split('\n').all(|line| advance(line) <= width) {
            return Cow::Borrowed(text);
        }
        let space = advance(" ");
        let mut wrapped = String::with_capacity(text.len() + 8);
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                wrapped.push('\n');
            }
            let (mut pen, mut begun) = (0., false);
            for word in line.split(' ') {
                let wide = advance(word);
                if begun && pen + space + wide > width {
                    wrapped.push('\n');
                    pen = 0.;
                } else if begun {
                    wrapped.push(' ');
                    pen += space;
                }
                begun = true;
                if wide <= width {
                    wrapped.push_str(word);
                    pen += wide;
                    continue;
                }
                let mut letter = [0; 4];
                for ch in word.chars() {
                    let wide = advance(ch.encode_utf8(&mut letter));
                    if pen > 0. && pen + wide > width {
                        wrapped.push('\n');
                        pen = 0.;
                    }
                    wrapped.push(ch);
                    pen += wide;
                }
            }
        }
        Cow::Owned(wrapped)
    }

    /// `text` wrapped as [`Self::wrap`] wraps it and cut after `lines` lines, at least one. Where text is left over, the
    /// last line kept ends in an ellipsis and loses letters from its end until both stand in `width`; a column no letter
    /// fits in beside the ellipsis keeps the ellipsis alone. Text that stands in `lines` lines is given back as `wrap`
    /// gives it.
    pub fn clamp<'t>(&self, text: &'t str, size: f32, width: f32, lines: usize) -> Cow<'t, str> {
        const CUT: char = '\u{2026}';
        let wrapped = self.wrap(text, size, width);
        let Some((end, _)) = wrapped.match_indices('\n').nth(lines.max(1) - 1) else {
            return wrapped;
        };
        let mut kept = wrapped[..end].to_owned();
        let last = kept.rfind('\n').map_or(0, |at| at + 1);
        loop {
            kept.truncate(last + kept[last..].trim_end().len());
            kept.push(CUT);
            if kept.len() == last + CUT.len_utf8() || self.width(&kept[last..], size) <= width {
                return Cow::Owned(kept);
            }
            kept.pop();
            kept.pop();
        }
    }

    /// Shaped line advances and block height, without frame fallbacks.
    pub fn measure(&self, text: &str, size: f32) -> TextSize {
        self.label(text, size, 0).measure()
    }
    /// An OpenType-shaped label using this face and its ligature settings.
    /// Use a logical font size and an opaque `0xRRGGBB` color.
    pub fn label<'a>(&'a self, text: &'a str, size: f32, color: u32) -> Label<'a> {
        let mut label = Label::new(text, size, color);
        label.face = Some(self);
        label
    }
    /// Shape text at the top left of `r` and clip to its visible area, without centering.
    /// Use opaque `0xRRGGBB` ink and a size of 1–512 logical pixels; other sizes are ignored.
    pub fn paint<A: Copy>(&self, s: &mut Scene<A>, r: Rect, size: f32, ink: u32, text: &str) {
        let clip = s.visible(r);
        if clip.w <= 0. || clip.h <= 0. || text.is_empty() || !(1.0..=512.).contains(&size) {
            return;
        }
        self.label(text, size, ink)
            .emit(&mut s.text, &mut s.primitives, clip, r.x, r.y, text);
    }
}

/// The weight axis of a variable face.
pub(crate) const WEIGHT_AXIS: &[u8; 4] = b"wght";
/// The face as the shaper reads it, moved along its weight axis when a weight is asked for.
pub(crate) fn shaper(bytes: &[u8], weight: u16) -> Option<Face<'_>> {
    let mut face = Face::from_slice(bytes, 0)?;
    if weight != 0 {
        // `None` is a face without the axis: it stays as it is.
        let _ = face.set_variation(ttf_parser::Tag::from_bytes(WEIGHT_AXIS), f32::from(weight));
    }
    Some(face)
}
pub(crate) fn line_step(face: &ttf_parser::Face<'_>) -> f32 {
    (face.ascender() as f32 - face.descender() as f32 + face.line_gap() as f32)
        / face.units_per_em() as f32
}

pub(crate) fn mask_fits(width: u32, height: u32) -> bool {
    (1..=4096).contains(&width) && (1..=4096).contains(&height)
}

// Borrow a face for a label or a raster pass, never for a single character.
// Measurement needs only the tables, not allocated outline curves or masks.
pub(crate) struct Outline<'a> {
    pub(crate) data: &'a Resource,
    pub(crate) face: ttf_parser::Face<'a>,
    raster: OnceCell<ab_glyph::FontRef<'a>>,
}
impl<'a> Outline<'a> {
    fn new(data: &'a Resource) -> Option<Self> {
        Some(Self {
            data,
            face: ttf_parser::Face::parse(data.bytes(), 0).ok()?,
            raster: OnceCell::new(),
        })
    }
    pub(crate) fn raster(&self) -> &ab_glyph::FontRef<'a> {
        self.raster.get_or_init(|| {
            ab_glyph::FontRef::try_from_slice(self.data.bytes()).expect("validated OpenType face")
        })
    }
    pub(crate) fn advance(&self, index: u16, size: f32) -> f32 {
        self.face
            .glyph_hor_advance(ttf_parser::GlyphId(index))
            .unwrap_or_default() as f32
            * (size / self.face.units_per_em() as f32)
    }
}

pub(crate) struct Fallbacks<'a> {
    sources: &'a [Resource],
    first: OnceCell<Option<Outline<'a>>>,
    rest: OnceCell<Vec<Outline<'a>>>,
}
impl<'a> Fallbacks<'a> {
    pub(crate) fn new(sources: &'a [Resource]) -> Self {
        Self {
            sources,
            first: OnceCell::new(),
            rest: OnceCell::new(),
        }
    }
    pub(crate) fn first(&self) -> Option<&Outline<'a>> {
        self.first
            .get_or_init(|| self.sources.first().and_then(Outline::new))
            .as_ref()
    }
    pub(crate) fn find<T>(
        &self,
        ch: char,
        mut glyph: impl FnMut(&Outline<'a>, u16) -> Option<T>,
    ) -> Option<T> {
        let mut lookup = |font: &Outline<'a>| {
            let id = font.face.glyph_index(ch)?;
            if id.0 == 0 {
                return None;
            }
            glyph(font, id.0)
        };
        self.first().and_then(&mut lookup).or_else(|| {
            self.rest
                .get_or_init(|| {
                    self.sources
                        .iter()
                        .skip(1)
                        .filter_map(Outline::new)
                        .collect()
                })
                .iter()
                .find_map(lookup)
        })
    }
    pub(crate) fn advance(&self, ch: char, size: f32) -> Option<f32> {
        self.find(ch, |font, index| {
            let b = font.face.glyph_bounding_box(ttf_parser::GlyphId(index))?;
            if b.x_min >= b.x_max || b.y_min >= b.y_max {
                return None;
            }
            // Match the atlas's ab_glyph height scale and outward pixel rounding
            // at logical size, without allocating outline curves or a mask.
            let height = font.face.ascender() as f32 - font.face.descender() as f32;
            if height == 0. {
                return None;
            }
            let scale = height * (size / font.face.units_per_em() as f32) / height;
            let extent = |min: i16, max: i16| {
                ((max as f32 * scale).ceil() - (min as f32 * scale).floor()) as u32
            };
            mask_fits(extent(b.x_min, b.x_max), extent(b.y_min, b.y_max))
                .then(|| font.advance(index, size))
        })
    }
}

pub(crate) fn shape(
    face: &Face<'_>,
    line: &str,
    px: f32,
    ligatures: bool,
    mut glyph: impl FnMut(u16, Option<char>, f32, f32, f32),
) {
    let factor = px / face.units_per_em() as f32;
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(line);
    buffer.guess_segment_properties();
    let off = [
        Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(b"liga"), 0, ..),
        Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(b"calt"), 0, ..),
    ];
    let buf = rustybuzz::shape(face, if ligatures { &[] } else { &off }, buffer);
    for (info, pos) in buf.glyph_infos().iter().zip(buf.glyph_positions()) {
        glyph(
            info.glyph_id as u16,
            if info.glyph_id == 0 {
                line.get(info.cluster as usize..)
                    .and_then(|s| s.chars().next())
            } else {
                None
            },
            pos.x_offset as f32 * factor,
            -(pos.y_offset as f32) * factor,
            pos.x_advance as f32 * factor,
        );
    }
}
