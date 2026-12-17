use crate::slant::Slant;
use crate::{Label, Rect, Resource, Scene, TextSize};
use harfrust::{Buffer, Feature, ShapeOptions, ShaperFont};
use read_fonts::{
    TableProvider,
    model::{Blob, Font, glyph::GlyphSourceOrder},
    types::{GlyphId, Tag},
};
use std::{
    borrow::Cow,
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    fmt,
    rc::Rc,
    sync::Arc,
};

/// An application-owned OpenType face with shared immutable bytes. Keep it across
/// frames so cloned faces and painted runs share the same resource identity.
#[derive(Clone)]
pub struct Typeface {
    pub(crate) resource: Resource,
    pub(crate) data: Design,
    pub(crate) ligatures: bool,
    pub(crate) weight: u16,
    pub(crate) degrees: f32,
    pub(crate) slant: Slant,
    pub(crate) line_step: f32,
}
impl fmt::Debug for Typeface {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Typeface")
            .field("id", &self.data.id())
            .field("ligatures", &self.ligatures)
            .field("weight", &self.weight)
            .field("slant", &self.degrees)
            .finish()
    }
}
/// A fallback uses the collection member, like [Typeface::fallback]. Run
/// settings (weight, ligatures and slant) are not part of this resource.
impl From<Typeface> for Resource {
    fn from(face: Typeface) -> Self {
        face.resource
    }
}
impl Typeface {
    /// Parse face index zero with ligatures enabled. Return an error if the bytes
    /// cannot be read as an OpenType face.
    pub fn new(bytes: impl Into<Arc<[u8]>>) -> Result<Self, &'static str> {
        Self::from_index(bytes, 0)
    }
    /// Select a zero-based OpenType collection member. Supply the same shared
    /// bytes for several members; each face has a distinct glyph cache key.
    pub fn from_index(bytes: impl Into<Arc<[u8]>>, index: u32) -> Result<Self, &'static str> {
        let data = Resource::indexed(bytes, index);
        let face = font(&data).ok_or("invalid OpenType face")?;
        let line_step = Metrics::new(&face).step;
        Ok(Self {
            data: Design {
                id: data.id(),
                font: face,
            },
            resource: data,
            ligatures: true,
            weight: 0,
            degrees: 0.,
            slant: Slant::Original,
            line_step,
        })
    }
    /// Ordered outline fallbacks, shared by labels and explicitly shaped text.
    /// Append this face before measuring or painting; scene reset clears the list.
    pub fn fallback<A>(&self, scene: &mut Scene<A>) {
        scene.fallback_fonts.push(self.resource.clone());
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
        self.update_metrics();
        self
    }
    /// Ask for a 12 degree right lean, or return to the face as supplied.
    /// See [Self::slant] for native variation and synthesis rules.
    pub fn italic(self, enabled: bool) -> Self {
        self.slant(if enabled { 12. } else { 0. })
    }
    /// Lean the top to the right by positive degrees. A slant axis takes
    /// precedence over an italic switch. Otherwise upright outlines shear
    /// about the baseline without changing advances. Zero, non-finite angles
    /// and magnitudes of 90 degrees or more restore the supplied style.
    pub fn slant(mut self, degrees: f32) -> Self {
        self.degrees = Slant::angle(degrees);
        self.update_metrics();
        self
    }
    fn update_metrics(&mut self) {
        let face = self.data.font.default_instance();
        self.slant = Slant::resolve(&face, self.degrees);
        self.data.font = instance(face, self.weight, self.slant);
        self.line_step = Metrics::new(&self.data.font).step;
    }
    /// How many glyphs of shaped lines this thread keeps between frames, per generation; two generations exist. A line
    /// is shaped once per face, native variations and ligature choice and then reused at every size, so scrolling, animating or
    /// measuring text that was already shown costs no shaping. The default is 65 536. A smaller number bounds memory
    /// more tightly, zero keeps nothing and shapes every time. Calling this drops what is kept now.
    pub fn keep_shaped(glyphs: usize) {
        keep_shaped(glyphs);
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
        let advance = |piece: &str| {
            let mut pen = 0.;
            shape(
                &self.data,
                self.weight,
                self.slant,
                piece,
                size,
                self.ligatures,
                |_, _, _, _, advance| pen += advance,
            );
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
    /// last line kept goes on with the word the wrap carried below it, ends in an ellipsis and loses letters from its
    /// end until both stand in `width`: the ellipsis stands at the edge of the column, not after the last whole word.
    /// A line its own paragraph ends is not continued. A column no letter fits in beside the ellipsis keeps the
    /// ellipsis alone. Text that stands in `lines` lines is given back as `wrap` gives it.
    pub fn clamp<'t>(&self, text: &'t str, size: f32, width: f32, lines: usize) -> Cow<'t, str> {
        const CUT: char = '\u{2026}';
        let wrapped = self.wrap(text, size, width);
        let Some((end, _)) = wrapped.match_indices('\n').nth(lines.max(1) - 1) else {
            return wrapped;
        };
        let mut kept = wrapped[..end].to_owned();
        let last = kept.rfind('\n').map_or(0, |at| at + 1);
        kept.push_str(carried(text, &wrapped[..end]));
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

// The instance owns the font's lazily populated OpenType table and layout
// caches. Reuse it across lines but never keep it in the shaped-line cache.
#[derive(Clone)]
pub(crate) struct Design {
    id: usize,
    pub(crate) font: Font,
}
impl Design {
    pub(crate) fn id(&self) -> usize {
        self.id
    }
}

/// What a cut line may still show of the text the wrap moved below it: the separating space and the next word, or the
/// rest of a word the wrap broke. Nothing where the source itself ends the line. `kept` is the wrapped text before the
/// break; the wrap only ever turns a space into a line break or adds one inside a word, so the two are walked together.
fn carried<'t>(text: &'t str, kept: &str) -> &'t str {
    let mut at = 0;
    for shown in kept.chars() {
        let Some(source) = text[at..].chars().next() else {
            return "";
        };
        if shown == source || (shown == '\n' && source == ' ') {
            at += source.len_utf8();
        }
    }
    let rest = &text[at..];
    let word = |from: &'t str| &from[..from.find([' ', '\n']).unwrap_or(from.len())];
    match rest.strip_prefix(' ') {
        Some(after) => &rest[..1 + word(after).len()],
        None => word(rest),
    }
}

// Fontations keeps its own shared table caches. Lend it the same allocation
// as the scene, including the collection member, never a copy of the file.
struct Bytes(Resource);
impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        self.0.bytes()
    }
}
fn font(data: &Resource) -> Option<Font> {
    let face = Font::new(Blob::Shared(Arc::new(Bytes(data.clone()))), data.index())?;
    let tables = face.tables();
    tables.hhea().ok()?;
    let units = tables.head().ok()?.units_per_em();
    ((16..=16384).contains(&units) && tables.maxp().ok()?.num_glyphs() != 0).then_some(face)
}

fn instance(face: Font, weight: u16, slant: Slant) -> Font {
    let weight = (weight != 0).then_some((Tag::new(b"wght"), f32::from(weight)));
    let lean = match slant {
        Slant::Axis(tag, bits) => Some((Tag::new(&tag), f32::from_bits(bits))),
        _ => None,
    };
    if weight.is_none() && lean.is_none() || face.axes().is_empty() {
        return face;
    }
    face.instance_builder()
        .variations(weight.into_iter().chain(lean))
        .build()
}

pub(crate) struct Metrics {
    pub(crate) units: f32,
    pub(crate) ascent: f32,
    pub(crate) height: f32,
    pub(crate) line: f32,
    step: f32,
}
impl Metrics {
    fn new(face: &Font) -> Self {
        let m = face.metrics();
        // Keep Xen's original OpenType choices. In particular a zero hhea
        // endpoint falls back independently of its nonzero counterpart, and
        // MVAR adjusts the OS/2 values, not the original hhea line.
        let hhea = face.tables().hhea().expect("validated horizontal metrics");
        let mut ascent = f32::from(hhea.ascender().to_i16());
        let mut descent = f32::from(hhea.descender().to_i16());
        let mut gap = f32::from(hhea.line_gap().to_i16());
        if let Some(typo) = m.typo_line
            && (m.use_typo_metrics || ascent == 0. || descent == 0.)
        {
            let win = m.win_line.unwrap_or_default();
            let top = typo.ascender.to_f32().trunc();
            let bottom = typo.descender.to_f32().trunc();
            if m.use_typo_metrics || ascent == 0. {
                ascent = if !m.use_typo_metrics && top == 0. {
                    win.ascender.to_f32().trunc()
                } else {
                    top
                };
            }
            if m.use_typo_metrics || descent == 0. {
                descent = if !m.use_typo_metrics && bottom == 0. {
                    win.descender.to_f32().trunc()
                } else {
                    bottom
                };
            }
            gap = if m.use_typo_metrics || top != 0. || bottom != 0. {
                typo.line_gap.to_f32().trunc()
            } else {
                0.
            };
        }
        let height = ascent - descent;
        let line = height + gap;
        let units = f32::from(face.units_per_em());
        Self {
            units,
            ascent,
            height,
            line,
            step: line / units,
        }
    }
}

pub(crate) fn mask_fits(width: u32, height: u32) -> bool {
    (1..=4096).contains(&width) && (1..=4096).contains(&height)
}

/// A sized mask's offset relative to the baseline, and its extent.
pub(crate) struct Mask {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) scale: f32,
}

/// The same native instance supplies charmap, advances and unhinted outlines.
pub(crate) struct Outline {
    pub(crate) data: Design,
    pub(crate) metrics: Metrics,
    pub(crate) slant: Slant,
    pub(crate) weight: u16,
}
impl Outline {
    #[cfg(feature = "bundled-font")]
    pub(crate) fn bundled(bold: bool) -> Self {
        let bytes = if bold {
            ttf_noto_sans::BOLD
        } else {
            ttf_noto_sans::REGULAR
        };
        let face = Font::new(bytes, 0).expect("embedded Noto Sans");
        Self {
            metrics: Metrics::new(&face),
            data: Design {
                id: bold as usize,
                font: face,
            },
            slant: Slant::Original,
            weight: 0,
        }
    }
    pub(crate) fn new(data: &Resource, weight: u16, degrees: f32) -> Option<Self> {
        let face = font(data)?;
        let slant = Slant::resolve(&face, degrees);
        let face = instance(face, weight, slant);
        Some(Self {
            metrics: Metrics::new(&face),
            data: Design {
                id: data.id(),
                font: face,
            },
            slant,
            weight,
        })
    }
    pub(crate) fn index(&self, ch: char) -> u16 {
        self.data
            .font
            .charmap()
            .map_unicode(ch)
            .map_or(0, |id| id.to_u32() as u16)
    }
    pub(crate) fn advance(&self, index: u16, size: f32) -> f32 {
        self.data
            .font
            .glyph_metrics()
            .h_advance(index.into())
            .round()
            * (size / self.metrics.units)
    }
    // Both fallback measurement and rasterization must reject an empty or
    // oversize outline. Do not mistake a bitmap or a colour layer for ink.
    pub(crate) fn mask(&self, index: u16, size: f32) -> Option<Mask> {
        let b = self
            .data
            .font
            .glyph_metrics()
            .with_extents_source_order(GlyphSourceOrder::OUTLINES)
            .extents(GlyphId::from(index))?;
        let h = self.metrics.height;
        if b.width <= 0. || b.height <= 0. || h == 0. {
            return None;
        }
        let scale = h * (size / self.metrics.units) / h;
        let bottom = b.y_bearing - b.height;
        let (lo, hi) = self.slant.extents(bottom, b.y_bearing);
        let left = ((b.x_bearing + lo) * scale).floor();
        let top = (-b.y_bearing * scale).floor();
        let width = (((b.x_bearing + b.width + hi) * scale).ceil() - left) as u32;
        let height = ((-bottom * scale).ceil() - top) as u32;
        mask_fits(width, height).then_some(Mask {
            left: left as i32,
            top: top as i32,
            width,
            height,
            scale,
        })
    }
}

pub(crate) struct Fallbacks<'a> {
    sources: &'a [Resource],
    provider: Option<&'a crate::FontProvider>,
    pub(crate) pending: Cell<bool>,
    degrees: f32,
    first: OnceCell<Option<Outline>>,
    rest: OnceCell<Vec<Outline>>,
}
impl<'a> Fallbacks<'a> {
    pub(crate) fn new(sources: &'a [Resource], provider: Option<&'a crate::FontProvider>) -> Self {
        Self::styled(sources, provider, 0.)
    }
    pub(crate) fn styled(
        sources: &'a [Resource],
        provider: Option<&'a crate::FontProvider>,
        degrees: f32,
    ) -> Self {
        Self {
            sources,
            provider,
            pending: Cell::new(false),
            degrees,
            first: OnceCell::new(),
            rest: OnceCell::new(),
        }
    }
    pub(crate) fn first(&self) -> Option<&Outline> {
        self.first
            .get_or_init(|| {
                self.sources
                    .first()
                    .and_then(|f| Outline::new(f, 0, self.degrees))
            })
            .as_ref()
    }
    pub(crate) fn find<T>(
        &self,
        ch: char,
        mut glyph: impl FnMut(&Outline, u16) -> Option<T>,
    ) -> Option<T> {
        let mut lookup = |font: &Outline| {
            let id = font.index(ch);
            if id == 0 {
                return None;
            }
            glyph(font, id)
        };
        self.first()
            .and_then(&mut lookup)
            .or_else(|| {
                self.rest
                    .get_or_init(|| {
                        self.sources
                            .iter()
                            .skip(1)
                            .filter_map(|f| Outline::new(f, 0, self.degrees))
                            .collect()
                    })
                    .iter()
                    .find_map(&mut lookup)
            })
            .or_else(|| {
                let data = match self.provider?.poll(ch) {
                    std::task::Poll::Ready(data) => data?,
                    std::task::Poll::Pending => {
                        self.pending.set(true);
                        return None;
                    }
                };
                lookup(&Outline::new(&data, 0, self.degrees)?)
            })
    }
    #[cold]
    pub(crate) fn advance(&self, ch: char, size: f32) -> Option<f32> {
        self.find(ch, |font, index| {
            font.mask(index, size)?;
            Some(font.advance(index, size))
        })
    }
}

/// One glyph of a shaped line, in the units of its face.
#[derive(Clone, Copy)]
struct Shaped {
    index: u16,
    missing: Option<char>,
    dx: i32,
    dy: i32,
    advance: i32,
}
struct Line {
    units: f32,
    glyphs: Box<[Shaped]>,
}
/// Font-unit lines do not depend on a synthetic shear or pixel size.
type Style = (usize, u16, Slant, bool);
type Lines = HashMap<Style, HashMap<Box<str>, Rc<Line>>>;

/// Shaped lines, kept in font units so that one entry serves measuring and painting at every size and scale.
/// Two generations bound the memory without a clock: a line found in the older one moves to the newer, and when
/// the newer one is full the older is dropped. A line used at least once per fill of the limit is never shaped again.
struct Kept {
    now: Lines,
    before: Lines,
    glyphs: usize,
    limit: usize,
}
impl Kept {
    fn find(&mut self, style: Style, line: &str) -> Option<Rc<Line>> {
        if let Some(found) = self.now.get(&style).and_then(|lines| lines.get(line)) {
            return Some(found.clone());
        }
        let (text, found) = self.before.get_mut(&style)?.remove_entry(line)?;
        self.put(style, text, found.clone());
        Some(found)
    }
    fn put(&mut self, style: Style, text: Box<str>, line: Rc<Line>) {
        // An entry costs its glyphs and its text; an empty line still costs one.
        let cost = line.glyphs.len() + text.len() / 4 + 1;
        if cost > self.limit {
            return;
        }
        if self.glyphs + cost > self.limit {
            self.before = std::mem::take(&mut self.now);
            self.glyphs = 0;
        }
        self.glyphs += cost;
        self.now.entry(style).or_default().insert(text, line);
    }
}
/// Glyphs kept per generation unless the application chooses with [`Typeface::keep_shaped`].
const KEPT_GLYPHS: usize = 1 << 16;
thread_local! {
    static KEPT: RefCell<Kept> = RefCell::new(Kept {
        now: Lines::new(),
        before: Lines::new(),
        glyphs: 0,
        limit: KEPT_GLYPHS,
    });
}
pub(crate) fn keep_shaped(glyphs: usize) {
    KEPT.with_borrow_mut(|kept| {
        kept.limit = glyphs;
        kept.now.clear();
        kept.before.clear();
        kept.glyphs = 0;
    });
}
fn shape_line(face: &Font, line: &str, ligatures: bool) -> Option<Line> {
    let mut buffer = Buffer::new();
    buffer.push_str(line);
    buffer.guess_segment_properties();
    let off = [
        Feature::new(Tag::new(b"liga"), 0, ..),
        Feature::new(Tag::new(b"calt"), 0, ..),
    ];
    let options = ShapeOptions::new().features(if ligatures { &[] } else { &off });
    harfrust::shape(&ShaperFont::new(face), &mut buffer, options).ok()?;
    Some(Line {
        units: face.units_per_em() as f32,
        glyphs: buffer
            .glyph_infos()
            .iter()
            .zip(buffer.glyph_positions())
            .map(|(info, pos)| Shaped {
                index: info.glyph_id as u16,
                missing: (info.glyph_id == 0)
                    .then(|| line.get(info.cluster as usize..)?.chars().next())
                    .flatten(),
                dx: pos.x_offset,
                dy: pos.y_offset,
                advance: pos.x_advance,
            })
            .collect(),
    })
}

/// Give every glyph of one line of `face` at `px`: glyph index, the character when the face lacks it, offsets and
/// advance. Shape once per native design and ligature choice; scale kept glyphs
/// and shear positioned offsets on replay. A face that cannot be read gives nothing.
pub(crate) fn shape(
    face: &Design,
    weight: u16,
    slant: Slant,
    line: &str,
    px: f32,
    ligatures: bool,
    mut glyph: impl FnMut(u16, Option<char>, f32, f32, f32),
) {
    let style = (face.id(), weight, slant.native(), ligatures);
    let Some(shaped) = KEPT
        .with_borrow_mut(|kept| kept.find(style, line))
        .or_else(|| {
            let shaped = Rc::new(shape_line(&face.font, line, ligatures)?);
            KEPT.with_borrow_mut(|kept| kept.put(style, line.into(), shaped.clone()));
            Some(shaped)
        })
    else {
        return;
    };
    let factor = px / shaped.units;
    for g in &shaped.glyphs {
        glyph(
            g.index,
            g.missing,
            (g.dx as f32 + slant.slope() * g.dy as f32) * factor,
            -(g.dy as f32) * factor,
            g.advance as f32 * factor,
        );
    }
}

#[cfg(all(test, feature = "bundled-font"))]
mod tests {
    use super::*;

    fn face() -> Typeface {
        Typeface::new(ttf_noto_sans::REGULAR).expect("bundled face")
    }
    fn advances(face: &Typeface, line: &str, px: f32) -> Vec<f32> {
        let mut out = Vec::new();
        shape(
            &face.data,
            face.weight,
            face.slant,
            line,
            px,
            face.ligatures,
            |_, _, _, _, advance| out.push(advance),
        );
        out
    }
    fn kept() -> (usize, usize) {
        KEPT.with_borrow(|k| {
            let count = |lines: &Lines| lines.values().map(HashMap::len).sum::<usize>();
            (count(&k.now), count(&k.before))
        })
    }

    // Recorded with the bundled Noto Sans in 52930fc. In particular AV and
    // To use GPOS on the shaped path but not on the unnamed label path.
    #[test]
    fn bundled_advances_and_breaks_match_the_reference() {
        let face = face();
        let text = "AVATAR To office ffi fi";
        let mut glyphs = Vec::new();
        shape(
            &face.data,
            0,
            Slant::Original,
            text,
            32.,
            true,
            |id, _, _, _, advance| {
                glyphs.push((id, advance * 64.));
            },
        );
        assert_eq!(
            glyphs,
            [
                (36, 1269.),
                (57, 1189.),
                (36, 1239.),
                (55, 1069.),
                (36, 1309.),
                (53, 1274.),
                (3, 532.),
                (55, 1069.),
                (82, 1239.),
                (3, 532.),
                (82, 1239.),
                (73, 705.),
                (73, 705.),
                (76, 528.),
                (70, 983.),
                (72, 1155.),
                (3, 532.),
                (73, 705.),
                (73, 705.),
                (76, 528.),
                (3, 532.),
                (73, 705.),
                (76, 528.),
            ]
        );
        let scale = 17.5 / 2048.;
        let size = |width| TextSize {
            width: width * scale,
            height: 2789. * scale,
        };
        assert_eq!(face.measure(text, 17.5), size(20271.));
        assert_eq!(Label::new(text, 17.5, 0).measure(), size(20561.));
        assert_eq!(Label::new(text, 17.5, 0).bold().measure(), size(22061.));
        assert_eq!(face.wrap(text, 13., 75.), "AVATAR To\noffice ffi fi");
        assert_eq!(face.clamp(text, 32., 75., 2), "AVA\nTA…");
        assert_eq!(face.width("Привет мир", 32.), 12021. / 64.);
    }

    #[test]
    fn a_cut_line_runs_to_the_edge_with_the_word_the_wrap_carried_below_it() {
        let face = face();
        let text = "update available now";
        let width = face.width("update avail", 17.5);
        assert_eq!(face.wrap(text, 17.5, width), "update\navailable\nnow");
        let shown = face.clamp(text, 17.5, width, 1).into_owned();
        let kept = shown
            .strip_suffix('\u{2026}')
            .expect("a cut line ends in the ellipsis");
        assert!(
            kept.starts_with("update a") && text.starts_with(kept),
            "{shown:?}"
        );
        assert!(face.width(&shown, 17.5) <= width);
        // One letter more would not stand in the column: the line is full, not merely cut at a word.
        let more = format!("{}\u{2026}", &text[..kept.len() + 1]);
        assert!(
            face.width(&more, 17.5) > width,
            "{shown:?} leaves room for {more:?}"
        );
        // A word the wrap broke goes on with its own letters; a space alone is never left before the ellipsis.
        assert_eq!(
            face.clamp("update          now", 17.5, face.width("update n", 17.5), 1),
            "update\u{2026}"
        );
        // The source ended this line itself, so nothing of the next paragraph is pulled up beside it.
        assert_eq!(
            face.clamp("update\navailable", 17.5, 400., 1),
            "update\u{2026}"
        );
    }

    #[test]
    fn bundled_grapheme_selection_tracks_the_reference_advance() {
        let text = "Știință, țară, înger, câmp";
        let face = face();
        assert_eq!(face.clamp(text, 17.5, 75., 2), "Știință,\nțară, în…");
        let mut field = crate::Editor::new(crate::InputKind::Text, text);
        field.typeface = Some(face);
        field.select(0, text.len());
        let mut scene = Scene::<()>::default();
        let rect = Rect::new(0., 0., 800., 80.);
        scene.reset(rect);
        field.paint(&mut scene, rect, 17.5, 0xffffff, 0, 0x444444);
        #[cfg(not(target_os = "android"))]
        assert_eq!(field.caret().x, 23541. * (17.5 / 2048.));
        field.place(32., false);
        field.place(77., true);
        assert_eq!(field.selection(), (6, 15));
    }

    #[test]
    fn synthetic_angles_resolve_marks_and_fallbacks_after_line_lookup() {
        keep_shaped(KEPT_GLYPHS);
        let primary = face();
        let fallback = Typeface::new(crate::testfont::rectangle(320, 600, 700)).unwrap();
        let mut scene = Scene::<()>::default();
        let mut raster = crate::Raster::new();
        let view = Rect::new(0., 0., 160., 80.);
        let mut image = |degrees| {
            scene.reset(view);
            fallback.fallback(&mut scene);
            let styled = primary.clone().slant(degrees);
            styled.paint(&mut scene, view, 40., 0xffffff, "x\u{301} \u{e000}");
            raster.prepare(&scene, 1.);
            let mut p = vec![0; 160 * 80];
            raster.software(&mut p, 160, 80);
            p
        };
        let a = image(14.);
        let b = image(-14.);
        assert_ne!(a, b);
        assert_eq!(image(14.), a);
        assert_eq!(kept(), (1, 0));
        keep_shaped(0);
        assert_eq!(image(-14.), b);
        keep_shaped(KEPT_GLYPHS);
    }

    #[test]
    fn a_line_is_shaped_once_and_serves_every_size() {
        keep_shaped(KEPT_GLYPHS);
        let face = face();
        let small = advances(&face, "Offering", 10.);
        assert_eq!(kept(), (1, 0));
        let large = advances(&face, "Offering", 30.);
        assert_eq!(kept(), (1, 0), "another size reuses the kept line");
        assert_eq!(small.len(), large.len());
        for (s, l) in small.iter().zip(&large) {
            assert!(
                (s * 3. - l).abs() < 1e-3,
                "{s} at 10 px against {l} at 30 px"
            );
        }
        assert_eq!(advances(&face.clone().italic(true), "Offering", 10.), small);
        assert_eq!(kept(), (1, 0), "shear leaves the shaped line alone");
        // Weight and ligature choice shape apart; the same text in each is still one line.
        advances(&face.clone().ligatures(false), "Offering", 10.);
        assert_eq!(kept(), (2, 0));
    }

    #[test]
    fn kept_and_unkept_shaping_agree() {
        let face = face();
        keep_shaped(0);
        let fresh = advances(&face, "Tw\u{e9}lve fjords, 12 km", 17.5);
        assert_eq!(kept(), (0, 0), "a limit of zero keeps nothing");
        keep_shaped(KEPT_GLYPHS);
        let first = advances(&face, "Tw\u{e9}lve fjords, 12 km", 17.5);
        let again = advances(&face, "Tw\u{e9}lve fjords, 12 km", 17.5);
        assert_eq!(fresh, first);
        assert_eq!(first, again);
        assert!(!fresh.is_empty());
    }

    #[test]
    fn a_kept_line_still_names_the_characters_its_face_lacks() {
        // What stands in for a missing character is chosen by the caller at every use, from the fallbacks of that
        // frame: the kept line holds the character, never a glyph of another face.
        keep_shaped(KEPT_GLYPHS);
        let face = face();
        let missing = |line: &str| {
            let mut out = Vec::new();
            shape(
                &face.data,
                0,
                Slant::Original,
                line,
                14.,
                true,
                |index, missing, _, _, _| out.push((index, missing)),
            );
            out
        };
        let first = missing("a\u{6f22}b");
        assert_eq!(first.len(), 3);
        assert_eq!(first[1], (0, Some('\u{6f22}')));
        assert!(first[0].1.is_none() && first[2].1.is_none());
        assert_eq!(
            missing("a\u{6f22}b"),
            first,
            "the kept line reports the same"
        );
    }

    #[test]
    fn the_limit_bounds_what_is_kept_and_used_lines_survive() {
        keep_shaped(40);
        let face = face();
        advances(&face, "kept", 12.);
        for n in 0..200 {
            advances(&face, &format!("line {n}"), 12.);
            advances(&face, "kept", 12.);
            let cost = KEPT.with_borrow(|k| k.glyphs);
            assert!(cost <= 40, "one generation holds {cost}");
        }
        let (now, before) = kept();
        assert!(
            now + before <= 16,
            "{now} and {before} lines for a limit of 40 glyphs"
        );
        let found =
            KEPT.with_borrow_mut(|k| k.find((face.data.id(), 0, Slant::Original, true), "kept"));
        assert!(found.is_some(), "a line used all along was never dropped");
        // A line larger than the limit is shaped and given, never kept.
        keep_shaped(4);
        assert_eq!(advances(&face, "longer than four", 12.).len(), 16);
        assert_eq!(kept(), (0, 0));
        keep_shaped(KEPT_GLYPHS);
    }
}
