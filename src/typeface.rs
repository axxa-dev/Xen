use crate::slant::Slant;
use crate::{Label, Rect, Resource, Scene, TextSize};
use rustybuzz::{Face, Feature, UnicodeBuffer, ttf_parser};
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
    pub(crate) data: Resource,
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
        face.data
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
        let face = Face::from_slice(data.bytes(), index).ok_or("invalid OpenType face")?;
        let line_step = line_step(&face);
        Ok(Self {
            data,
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
        if let Ok(face) = ttf_parser::Face::parse(self.data.bytes(), self.data.index()) {
            self.slant = Slant::resolve(&face, self.degrees);
        }
        self.update_metrics();
        self
    }
    fn update_metrics(&mut self) {
        if let Some(face) = shaper(&self.data, self.weight, self.slant) {
            self.line_step = line_step(&face);
        }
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
/// Apply identical design coordinates to measurement and shaping.
fn shaper(data: &Resource, weight: u16, slant: Slant) -> Option<Face<'_>> {
    let mut face = Face::from_slice(data.bytes(), data.index())?;
    if weight != 0 {
        // `None` is a face without the axis: it stays as it is.
        let _ = face.set_variation(ttf_parser::Tag::from_bytes(WEIGHT_AXIS), f32::from(weight));
    }
    slant.apply(&mut face);
    Some(face)
}
pub(crate) fn line_step(face: &ttf_parser::Face<'_>) -> f32 {
    (face.ascender() as f32 - face.descender() as f32 + face.line_gap() as f32)
        / face.units_per_em() as f32
}

pub(crate) fn mask_fits(width: u32, height: u32) -> bool {
    (1..=4096).contains(&width) && (1..=4096).contains(&height)
}

// Borrow explicit faces for a label or raster pass. A provider answer can be
// evicted, so its resource must stay alive until the glyph callback returns.
// Measurement needs only the tables, not allocated outline curves or masks.
pub(crate) struct Outline<'a> {
    pub(crate) data: &'a Resource,
    pub(crate) face: ttf_parser::Face<'a>,
    pub(crate) slant: Slant,
    raster: OnceCell<ab_glyph::FontRef<'a>>,
}
impl<'a> Outline<'a> {
    fn new(data: &'a Resource, degrees: f32) -> Option<Self> {
        let mut face = ttf_parser::Face::parse(data.bytes(), data.index()).ok()?;
        let slant = Slant::resolve(&face, degrees);
        slant.apply(&mut face);
        Some(Self {
            data,
            face,
            slant,
            raster: OnceCell::new(),
        })
    }
    pub(crate) fn raster(&self) -> &ab_glyph::FontRef<'a> {
        self.raster.get_or_init(|| {
            let mut font =
                ab_glyph::FontRef::try_from_slice_and_index(self.data.bytes(), self.data.index())
                    .expect("validated OpenType");
            self.slant.apply_to_font(&mut font);
            font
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
    provider: Option<&'a crate::FontProvider>,
    pub(crate) pending: Cell<bool>,
    degrees: f32,
    first: OnceCell<Option<Outline<'a>>>,
    rest: OnceCell<Vec<Outline<'a>>>,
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
    pub(crate) fn first(&self) -> Option<&Outline<'a>> {
        self.first
            .get_or_init(|| {
                self.sources
                    .first()
                    .and_then(|f| Outline::new(f, self.degrees))
            })
            .as_ref()
    }
    pub(crate) fn find<T>(
        &self,
        ch: char,
        mut glyph: impl FnMut(&Outline<'_>, u16) -> Option<T>,
    ) -> Option<T> {
        let mut lookup = |font: &Outline<'_>| {
            let id = font.face.glyph_index(ch)?;
            if id.0 == 0 {
                return None;
            }
            glyph(font, id.0)
        };
        self.first()
            .and_then(&mut lookup)
            .or_else(|| {
                self.rest
                    .get_or_init(|| {
                        self.sources
                            .iter()
                            .skip(1)
                            .filter_map(|f| Outline::new(f, self.degrees))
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
                lookup(&Outline::new(&data, self.degrees)?)
            })
    }
    #[cold]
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
            let (left, right) = font.slant.extents(b.y_min as f32, b.y_max as f32);
            let width = (((b.x_max as f32 + right) * scale).ceil()
                - ((b.x_min as f32 + left) * scale).floor()) as u32;
            let height =
                ((b.y_max as f32 * scale).ceil() - (b.y_min as f32 * scale).floor()) as u32;
            mask_fits(width, height).then(|| font.advance(index, size))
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
fn shape_line(face: &Face<'_>, line: &str, ligatures: bool) -> Line {
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(line);
    buffer.guess_segment_properties();
    let off = [
        Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(b"liga"), 0, ..),
        Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(b"calt"), 0, ..),
    ];
    let buf = rustybuzz::shape(face, if ligatures { &[] } else { &off }, buffer);
    Line {
        units: face.units_per_em() as f32,
        glyphs: buf
            .glyph_infos()
            .iter()
            .zip(buf.glyph_positions())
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
    }
}

/// Give every glyph of one line of `face` at `px`: glyph index, the character when the face lacks it, offsets and
/// advance. Shape once per native design and ligature choice; scale kept glyphs
/// and shear positioned offsets on replay. A face that cannot be read gives nothing.
pub(crate) fn shape(
    face: &Resource,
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
            let shaped = Rc::new(shape_line(&shaper(face, weight, slant)?, line, ligatures));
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
