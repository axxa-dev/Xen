use crate::emoji::{self, Shown};
use crate::slant::Slant;
use crate::{Align, Label, TextSize, label};
use harfrust::{Buffer, Feature, ShapeOptions, ShapePlan, ShapePlanKey, ShaperFont};
use read_fonts::{
    TableProvider,
    model::{
        Blob, Font,
        glyph::{
            GlyphSourceOrder,
            outline::{DrawMemory, DrawOptions, PathSink},
        },
    },
    types::{GlyphId, Tag},
};
use std::{
    borrow::Cow,
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    fmt,
    ops::Range,
    rc::Rc,
    sync::Arc,
};
use unicode_segmentation::UnicodeSegmentation;
use xen_scene::{FontProvider, Outline, Rect, Resource, Scene, Segment};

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
        Self::of(Resource::indexed(bytes, index))
    }
    /// Parse face index zero of bytes that live as long as the program, such as `include_bytes!` data, without
    /// copying them.
    pub fn embedded(bytes: &'static [u8]) -> Result<Self, &'static str> {
        Self::of(Resource::embedded(bytes))
    }
    fn of(data: Resource) -> Result<Self, &'static str> {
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
                None,
                |glyph| pen += glyph.advance,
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
                for letter in word.graphemes(true) {
                    let wide = advance(letter);
                    if pen > 0. && pen + wide > width {
                        wrapped.push('\n');
                        pen = 0.;
                    }
                    wrapped.push_str(letter);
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
    /// Shape text at the top left of `r`, without centering, and cut it as a [`Label`] is cut: at the sides of `r`, and
    /// above and below where a line does not stand in it.
    /// Use opaque `0xRRGGBB` ink and a size of 1–512 logical pixels; other sizes are ignored.
    pub fn paint<A: Copy>(&self, s: &mut Scene<A>, r: Rect, size: f32, ink: u32, text: &str) {
        if text.is_empty() || !(1.0..=512.).contains(&size) {
            return;
        }
        let lines = (text.lines().count(), size * self.line_step);
        let clip = label::room(s, r, r.y, lines, size);
        if clip.w <= 0. || clip.h <= 0. {
            return;
        }
        self.label(text, size, ink)
            .emit(&mut s.text, &mut s.primitives, clip, r.x, r.y, text);
    }
    /// The contours of shaped text at `size` logical pixels, for a vector canvas or a [`Shape`](xen_scene::Shape).
    /// The first baseline is at zero, with `y` growing downward, and every further line of the text is one line
    /// step lower. Each line stands at zero as `align` says: it starts there, is centred on it or ends there. A
    /// character the face lacks is taken from `fallbacks` in order, then from `provider`, as a label takes it
    /// from its frame. Positions are not snapped to pixels, so the outline may be scaled. A size that is not
    /// positive gives no contour.
    pub fn outline(
        &self,
        text: &str,
        size: f32,
        align: Align,
        fallbacks: &[Resource],
        provider: Option<&FontProvider>,
    ) -> Outline {
        let mut contours = Outline::new();
        if !(size.is_finite() && size > 0.) {
            return contours;
        }
        let others = Fallbacks::styled(fallbacks, provider, self.degrees).ink_only();
        let scale = size / f32::from(self.data.font.units_per_em());
        let mut steps = Vec::new();
        let mut baseline = 0.;
        for line in text.lines() {
            let mut pen = 0.;
            shape(
                &self.data,
                self.weight,
                self.slant,
                line,
                size,
                self.ligatures,
                Some(&others),
                |glyph| {
                    let at = (pen + glyph.dx, baseline + glyph.dy);
                    pen += glyph.advance;
                    let (font, scale, slope) = match glyph.other {
                        Some(face) => (
                            &face.data.font,
                            size / face.metrics.units,
                            face.slant.slope(),
                        ),
                        None => (&self.data.font, scale, self.slant.slope()),
                    };
                    trace(font, glyph.index, scale, slope, at, &mut steps);
                },
            );
            let back = match align {
                Align::Start => 0.,
                Align::Center => pen / 2.,
                Align::End => pen,
            };
            contours.extend(steps.drain(..).map(|step| match step {
                Segment::Move(x, y) => Segment::Move(x - back, y),
                Segment::Line(x, y) => Segment::Line(x - back, y),
                Segment::Quad(cx, cy, x, y) => Segment::Quad(cx - back, cy, x - back, y),
                Segment::Cubic(ax, ay, bx, by, x, y) => {
                    Segment::Cubic(ax - back, ay, bx - back, by, x - back, y)
                }
                Segment::Close => Segment::Close,
            }));
            baseline += size * self.line_step;
        }
        contours
    }
}

// The unhinted contours of one glyph in the units of its line: scaled, sheared, at the pen, `y` downward.
struct Tracer<'a> {
    steps: &'a mut Vec<Segment>,
    scale: f32,
    slope: f32,
    at: (f32, f32),
}
impl Tracer<'_> {
    fn map(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.at.0 + (x + self.slope * y) * self.scale,
            self.at.1 - y * self.scale,
        )
    }
}
impl PathSink for Tracer<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.map(x, y);
        self.steps.push(Segment::Move(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.map(x, y);
        self.steps.push(Segment::Line(x, y));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ((cx, cy), (x, y)) = (self.map(x1, y1), self.map(x, y));
        self.steps.push(Segment::Quad(cx, cy, x, y));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let ((ax, ay), (bx, by), (x, y)) = (self.map(x1, y1), self.map(x2, y2), self.map(x, y));
        self.steps.push(Segment::Cubic(ax, ay, bx, by, x, y));
    }
    fn close(&mut self) {
        self.steps.push(Segment::Close);
    }
}
// Add the whole glyph to `steps`, or nothing of it. `false` when the face has no outline for it.
fn trace(
    font: &Font,
    index: u16,
    scale: f32,
    slope: f32,
    at: (f32, f32),
    steps: &mut Vec<Segment>,
) -> bool {
    let before = steps.len();
    let drawn = font
        .outline_glyphs()
        .get(index.into())
        .is_some_and(|glyph| {
            let mut tracer = Tracer {
                steps,
                scale,
                slope,
                at,
            };
            glyph
                .draw(&DrawOptions::new(), DrawMemory::Scratch, &mut tracer)
                .is_ok()
        });
    if !drawn {
        steps.truncate(before);
    }
    drawn
}

/// A face instance. It owns the font's lazily populated OpenType table and layout
/// caches: reuse it across lines but never keep it in the shaped-line cache.
#[derive(Clone)]
pub struct Design {
    id: usize,
    /// The instance: its charmap, metrics and outlines.
    pub font: Font,
}
impl Design {
    /// The identity of the bytes and the collection member, the same for every instance of them.
    pub fn id(&self) -> usize {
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

/// The line metrics of a face instance, in font units.
pub struct Metrics {
    /// Units per em.
    pub units: f32,
    /// Ascent above the baseline.
    pub ascent: f32,
    /// Ascent plus descent.
    pub height: f32,
    /// Height plus the line gap: the distance between baselines.
    pub line: f32,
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

/// Whether a glyph mask of this size may be made: each side from 1 to 4096 pixels.
pub fn mask_fits(width: u32, height: u32) -> bool {
    (1..=4096).contains(&width) && (1..=4096).contains(&height)
}

/// A sized mask's offset relative to the baseline, and its extent.
pub struct Mask {
    /// Left edge relative to the pen, in pixels.
    pub left: i32,
    /// Top edge relative to the baseline, in pixels; negative above it.
    pub top: i32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Pixels per font unit.
    pub scale: f32,
}

/// The same native instance supplies charmap, advances and unhinted outlines.
pub struct Face {
    /// The instance and its identity.
    pub data: Design,
    /// Its line metrics.
    pub metrics: Metrics,
    /// How it leans.
    pub slant: Slant,
    /// Its position on the weight axis; zero is the default of the face.
    pub weight: u16,
}
impl Face {
    /// The embedded Noto Sans, regular or bold.
    #[cfg(feature = "bundled-font")]
    pub fn bundled(bold: bool) -> Self {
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
    /// An instance of `data` at this weight and lean, opened once and shared by the texts that use it. `None` when
    /// the bytes are not a usable face.
    pub fn open(data: &Resource, weight: u16, degrees: f32) -> Option<Rc<Self>> {
        let key = (data.id(), weight, degrees.to_bits());
        if let Some(face) = OPEN.with_borrow_mut(|open| open.find(key)) {
            return Some(face);
        }
        let face = font(data)?;
        let slant = Slant::resolve(&face, degrees);
        let face = instance(face, weight, slant);
        let face = Rc::new(Self {
            metrics: Metrics::new(&face),
            data: Design {
                id: data.id(),
                font: face,
            },
            slant,
            weight,
        });
        OPEN.with_borrow_mut(|open| open.put(key, face.clone()));
        Some(face)
    }
    /// The glyph of a character; zero when the face lacks it.
    pub fn index(&self, ch: char) -> u16 {
        self.data
            .font
            .charmap()
            .map_unicode(ch)
            .map_or(0, |id| id.to_u32() as u16)
    }
    /// The horizontal advance of a glyph at `size` logical pixels.
    pub fn advance(&self, index: u16, size: f32) -> f32 {
        self.data
            .font
            .glyph_metrics()
            .h_advance(index.into())
            .round()
            * (size / self.metrics.units)
    }
    /// The pixel box of a glyph's outline at `size`. `None` for an empty or oversize outline: fallback
    /// measurement and rasterization must reject the same glyphs, and a bitmap or a colour layer is not ink.
    pub fn mask(&self, index: u16, size: f32) -> Option<Mask> {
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

type Instance = (usize, u16, u32);

/// Opened faces: their tables, the layout data the shaper derives from them and their line metrics. Two
/// generations bound them as they bound shaped lines, so an application that walks through fonts keeps the bytes
/// of a few.
#[derive(Default)]
struct Open {
    now: HashMap<Instance, Rc<Face>>,
    before: HashMap<Instance, Rc<Face>>,
}
/// Faces per generation: more than the styles of one page, few enough to forget an old choice.
const OPEN_FACES: usize = 32;
thread_local! {
    static OPEN: RefCell<Open> = RefCell::default();
}
impl Open {
    fn find(&mut self, key: Instance) -> Option<Rc<Face>> {
        if let Some(face) = self.now.get(&key) {
            return Some(face.clone());
        }
        let face = self.before.remove(&key)?;
        self.put(key, face.clone());
        Some(face)
    }
    fn put(&mut self, key: Instance, face: Rc<Face>) {
        if self.now.len() == OPEN_FACES {
            self.before = std::mem::take(&mut self.now);
        }
        self.now.insert(key, face);
    }
}

/// The fallback faces of one frame in lookup order, then its provider. A face is opened when it is first asked.
pub struct Fallbacks<'a> {
    sources: &'a [Resource],
    provider: Option<&'a FontProvider>,
    /// Set when the provider deferred an answer. The reader clears it and asks for another frame.
    pub pending: Cell<bool>,
    /// The caller has no use for colours: only faces with an outline are asked.
    ink_only: bool,
    degrees: f32,
    first: OnceCell<Option<Rc<Face>>>,
    rest: OnceCell<Vec<Rc<Face>>>,
}
impl<'a> Fallbacks<'a> {
    /// Upright fallbacks.
    pub fn new(sources: &'a [Resource], provider: Option<&'a FontProvider>) -> Self {
        Self::styled(sources, provider, 0.)
    }
    /// Fallbacks that lean by `degrees`, for a run that leans.
    pub fn styled(
        sources: &'a [Resource],
        provider: Option<&'a FontProvider>,
        degrees: f32,
    ) -> Self {
        Self {
            sources,
            provider,
            pending: Cell::new(false),
            ink_only: false,
            degrees,
            first: OnceCell::new(),
            rest: OnceCell::new(),
        }
    }
    /// The same faces for a caller that draws outlines and nothing else.
    pub fn ink_only(mut self) -> Self {
        self.ink_only = true;
        self
    }
    /// The first registered face.
    pub fn first(&self) -> Option<&Face> {
        self.first
            .get_or_init(|| {
                self.sources
                    .first()
                    .and_then(|f| Face::open(f, 0, self.degrees))
            })
            .as_deref()
    }
    /// Every registered face in order.
    fn each(&self) -> impl Iterator<Item = &Face> {
        let rest = || {
            self.rest.get_or_init(|| {
                self.sources
                    .iter()
                    .skip(1)
                    .filter_map(|f| Face::open(f, 0, self.degrees))
                    .collect()
            })
        };
        // The faces after the first are opened when the first does not do.
        self.first()
            .into_iter()
            .chain(std::iter::once_with(rest).flatten().map(|face| &**face))
    }
    /// The face the provider has for `ch`.
    fn provided(&self, ch: char) -> Option<Rc<Face>> {
        let data = match self.provider?.poll(ch) {
            std::task::Poll::Ready(data) => data?,
            std::task::Poll::Pending => {
                self.pending.set(true);
                return None;
            }
        };
        Face::open(&data, 0, self.degrees)
    }
    /// Whether the face puts something on the page for this glyph.
    fn draws(&self, face: &Face, index: u16, size: f32) -> bool {
        // The pixel limit of a mask does not bind contours.
        let ink = if self.ink_only { size.min(512.) } else { size };
        face.mask(index, ink).is_some() || !self.ink_only && face.has_picture(index)
    }
    /// Draw one grapheme cluster the face of a text lacks: give `glyph` what the first face that has the whole of it
    /// draws. A cluster that asks to be a picture is one where any face has it in colours. A cluster no face has whole
    /// is drawn in parts. Returns whether anything was given.
    #[cold]
    pub fn cluster(&self, text: &str, size: f32, glyph: &mut dyn FnMut(Drawn<'_>)) -> bool {
        let Some(first) = text.chars().next() else {
            return false;
        };
        let shown = if self.ink_only {
            Shown::Ink
        } else {
            emoji::shown(text)
        };
        if shown == Shown::Picture {
            /// A character every face of pictures has: it finds the one of the system for a cluster whose own first
            /// character the system would give to another.
            const FACE: char = '\u{1f600}';
            let picture = |face: &Face, glyph: &mut dyn FnMut(Drawn<'_>)| {
                self.whole(face, text, size, true, glyph)
            };
            if self.each().any(|face| picture(face, glyph))
                || [first, FACE]
                    .into_iter()
                    .any(|ch| self.provided(ch).is_some_and(|face| picture(&face, glyph)))
            {
                return true;
            }
        }
        if shown == Shown::Ink
            && self.each().any(|face| {
                !face.has_picture(face.index(first)) && self.whole(face, text, size, false, glyph)
            })
        {
            return true;
        }
        if self
            .each()
            .any(|face| self.whole(face, text, size, false, glyph))
            || self
                .provided(first)
                .is_some_and(|face| self.whole(&face, text, size, false, glyph))
        {
            return true;
        }
        // In parts, each from the face that has it.
        if text.len() == first.len_utf8() {
            return false;
        }
        let mut any = false;
        for (at, ch) in text.char_indices() {
            any |=
                !emoji::is_silent(ch) && self.cluster(&text[at..at + ch.len_utf8()], size, glyph);
        }
        any
    }
    /// Give all of `text` in one face, or nothing: every character found, and something drawn, in colours if asked.
    fn whole(
        &self,
        face: &Face,
        text: &str,
        size: f32,
        colours: bool,
        glyph: &mut dyn FnMut(Drawn<'_>),
    ) -> bool {
        let index = text.chars().next().map_or(0, |first| face.index(first));
        if index == 0 {
            return false;
        }
        let draws = |index| {
            if colours {
                face.has_picture(index)
            } else {
                self.draws(face, index, size)
            }
        };
        if text.chars().nth(1).is_none() {
            if draws(index) {
                glyph(Drawn {
                    other: Some(face),
                    index,
                    dx: 0.,
                    dy: 0.,
                    advance: face.advance(index, size),
                });
                return true;
            }
            return false;
        }
        let (mut found, mut drawn) = (true, false);
        let mut glyphs = Vec::new();
        let (weight, slant) = (face.weight, face.slant);
        shape(&face.data, weight, slant, text, size, true, None, |one| {
            found &= one.index != 0;
            drawn |= draws(one.index);
            glyphs.push(Drawn {
                other: Some(face),
                ..one
            });
        });
        if found && drawn {
            glyphs.into_iter().for_each(glyph);
        }
        found && drawn
    }
}

/// One glyph to draw.
#[derive(Clone, Copy)]
pub struct Drawn<'f> {
    /// The face it is in when that is not the face of the text.
    pub other: Option<&'f Face>,
    /// Its index in that face; zero is the glyph for what is missing.
    pub index: u16,
    /// How far it stands from the pen, to the right.
    pub dx: f32,
    /// How far it stands from the baseline, downward.
    pub dy: f32,
    /// How far the pen moves after it.
    pub advance: f32,
}

/// One glyph of a shaped line, in the units of its face.
#[derive(Clone, Copy)]
struct Shaped {
    index: u16,
    dx: i32,
    dy: i32,
    advance: i32,
}
struct Line {
    units: f32,
    glyphs: Box<[Shaped]>,
    /// The clusters another face may draw, in the order of their glyphs: the glyphs they have here and their text.
    /// Most lines have none.
    wanting: Box<[(Range<usize>, Range<usize>)]>,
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
    /// The features and lookups chosen for a face, a script and a direction; the text does not change them.
    plans: HashMap<Style, Vec<Rc<ShapePlan>>>,
    /// The shaper's working memory, empty between lines.
    buffer: Buffer,
}
/// Styles with plans kept; a page has a few.
const PLANNED: usize = 64;
impl Kept {
    fn plan(
        &mut self,
        style: Style,
        font: &Font,
        buffer: &Buffer,
        features: &[Feature],
    ) -> Rc<ShapePlan> {
        if self.plans.len() >= PLANNED && !self.plans.contains_key(&style) {
            self.plans.clear();
        }
        let plans = self.plans.entry(style).or_default();
        let key = ShapePlanKey::new(font, buffer.script(), buffer.direction())
            .language(buffer.language())
            .features(features);
        if let Some(plan) = plans.iter().find(|plan| key.matches(plan)) {
            return plan.clone();
        }
        let plan = Rc::new(ShapePlan::new(
            font,
            buffer.direction(),
            buffer.script(),
            buffer.language(),
            features,
        ));
        plans.push(plan.clone());
        plan
    }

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
        plans: HashMap::new(),
        buffer: Buffer::new(),
    });
}
pub(crate) fn keep_shaped(glyphs: usize) {
    KEPT.with_borrow_mut(|kept| {
        kept.limit = glyphs;
        kept.now.clear();
        kept.before.clear();
        kept.glyphs = 0;
        kept.plans.clear();
    });
}
fn shape_line(face: &Font, style: Style, line: &str) -> Option<Line> {
    let mut buffer = KEPT.with_borrow_mut(|kept| std::mem::take(&mut kept.buffer));
    buffer.reset();
    buffer.push_str(line);
    buffer.guess_segment_properties();
    let off = [
        Feature::new(Tag::new(b"liga"), 0, ..),
        Feature::new(Tag::new(b"calt"), 0, ..),
    ];
    let (.., ligatures) = style;
    let features: &[Feature] = if ligatures { &[] } else { &off };
    let plan = KEPT.with_borrow_mut(|kept| kept.plan(style, face, &buffer, features));
    let options = ShapeOptions::new().features(features).plan(Some(&plan));
    harfrust::shape(&ShaperFont::new(face), &mut buffer, options).ok()?;
    let shaped = Line {
        units: face.units_per_em() as f32,
        glyphs: buffer
            .glyph_infos()
            .iter()
            .zip(buffer.glyph_positions())
            .map(|(info, pos)| Shaped {
                index: info.glyph_id as u16,
                dx: pos.x_offset,
                dy: pos.y_offset,
                advance: pos.x_advance,
            })
            .collect(),
        wanting: wanting(face, line, buffer.glyph_infos()),
    };
    KEPT.with_borrow_mut(|kept| kept.buffer = buffer);
    Some(shaped)
}

/// The grapheme clusters of a shaped line that lack a glyph, or ask to be pictures where the face has only ink.
fn wanting(
    face: &Font,
    line: &str,
    glyphs: &[harfrust::GlyphInfo],
) -> Box<[(Range<usize>, Range<usize>)]> {
    let lacks = glyphs.iter().any(|info| info.glyph_id == 0);
    if !lacks && (line.is_ascii() || line.chars().all(|ch| ch < '\u{200d}')) {
        return Box::default();
    }
    let pictures = !face.color_glyphs().is_empty() || !face.bitmap_strikes().is_empty();
    let mut found: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    // Read once: a right-to-left line asks for its clusters from the last to the first.
    let ends: Vec<usize> = line
        .grapheme_indices(true)
        .map(|(from, text)| from + text.len())
        .collect();
    let mut at = 0;
    while at < glyphs.len() {
        let start = glyphs[at].cluster as usize;
        // The cluster around the byte: the shaper may split what is read as one, never join two.
        let after = ends.partition_point(|end| *end <= start);
        let from = after.checked_sub(1).map_or(0, |before| ends[before]);
        let text = from..ends.get(after).copied().unwrap_or(from);
        let end = glyphs[at..]
            .iter()
            .position(|info| !text.contains(&(info.cluster as usize)))
            .map_or(glyphs.len(), |more| at + more)
            .max(at + 1);
        let lacks = glyphs[at..end].iter().any(|info| info.glyph_id == 0);
        let asks = !pictures && emoji::shown(&line[text.clone()]) == Shown::Picture;
        if lacks || asks {
            found.push((at..end, text));
        }
        at = end;
    }
    found.into()
}

/// Give every glyph of one line of `face` at `px`. Shape once per native design and ligature choice; scale kept
/// glyphs and shear positioned offsets on replay. A cluster the face lacks is drawn by `others`, if they have it. A
/// face that cannot be read gives nothing.
#[allow(clippy::too_many_arguments)]
pub fn shape(
    face: &Design,
    weight: u16,
    slant: Slant,
    line: &str,
    px: f32,
    ligatures: bool,
    others: Option<&Fallbacks<'_>>,
    mut glyph: impl FnMut(Drawn<'_>),
) {
    let style = (face.id(), weight, slant.native(), ligatures);
    let Some(shaped) = KEPT
        .with_borrow_mut(|kept| kept.find(style, line))
        .or_else(|| {
            let shaped = Rc::new(shape_line(&face.font, style, line)?);
            KEPT.with_borrow_mut(|kept| kept.put(style, line.into(), shaped.clone()));
            Some(shaped)
        })
    else {
        return;
    };
    let factor = px / shaped.units;
    let own = |g: &Shaped| Drawn {
        other: None,
        index: g.index,
        dx: (g.dx as f32 + slant.slope() * g.dy as f32) * factor,
        dy: -(g.dy as f32) * factor,
        advance: g.advance as f32 * factor,
    };
    let Some(others) = others.filter(|_| !shaped.wanting.is_empty()) else {
        shaped.glyphs.iter().for_each(|g| glyph(own(g)));
        return;
    };
    let mut done = 0;
    for (here, text) in &shaped.wanting {
        shaped.glyphs[done..here.start]
            .iter()
            .for_each(|g| glyph(own(g)));
        done = here.end;
        if !others.cluster(&line[text.clone()], px, &mut glyph) {
            shaped.glyphs[here.clone()]
                .iter()
                .for_each(|g| glyph(own(g)));
        }
    }
    shaped.glyphs[done..].iter().for_each(|g| glyph(own(g)));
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
            None,
            |glyph| out.push(glyph.advance),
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
            None,
            |glyph| glyphs.push((glyph.index, glyph.advance * 64.)),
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

    // The extent of every point of an outline, control points included: left, top, right, bottom.
    fn extent(outline: &Outline) -> [f32; 4] {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut add = |x: f32, y: f32| b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        for step in outline.segments() {
            match *step {
                Segment::Move(x, y) | Segment::Line(x, y) => add(x, y),
                Segment::Quad(cx, cy, x, y) => {
                    add(cx, cy);
                    add(x, y);
                }
                Segment::Cubic(ax, ay, bx, by, x, y) => {
                    add(ax, ay);
                    add(bx, by);
                    add(x, y);
                }
                Segment::Close => {}
            }
        }
        b
    }

    #[test]
    fn embedded_bytes_are_borrowed_and_shape_like_shared_ones() {
        let embedded = Typeface::embedded(ttf_noto_sans::REGULAR).unwrap();
        assert_eq!(embedded.width("AV", 40.), face().width("AV", 40.));
        let bytes = |face: Typeface| Resource::from(face).bytes().as_ptr();
        assert_eq!(bytes(embedded), ttf_noto_sans::REGULAR.as_ptr());
        assert_ne!(bytes(face()), ttf_noto_sans::REGULAR.as_ptr());
        assert!(Typeface::embedded(b"not a face").is_err());
    }

    #[test]
    fn an_outline_stands_on_the_baseline_inside_the_measured_line() {
        let face = face();
        let line = face.outline("AV", 40., Align::Start, &[], None);
        let [left, top, right, bottom] = extent(&line);
        assert!(
            left >= 0. && right <= face.width("AV", 40.),
            "{left} {right}"
        );
        // Capitals rise about 0.7 em and do not descend.
        assert!(
            (-30.0..-26.).contains(&top) && bottom.abs() < 0.01,
            "{top} {bottom}"
        );
        // Nothing is snapped to pixels: twice the size is twice every coordinate.
        let double = extent(&face.outline("AV", 80., Align::Start, &[], None));
        for (twice, once) in double.into_iter().zip([left, top, right, bottom]) {
            assert!((twice - 2. * once).abs() < 0.001, "{twice} {once}");
        }
        for size in [0., -4., f32::NAN, f32::INFINITY] {
            assert!(
                face.outline("AV", size, Align::Start, &[], None)
                    .segments()
                    .is_empty()
            );
        }
    }

    #[test]
    fn each_line_of_an_outline_starts_is_centred_or_ends_at_zero() {
        let face = face();
        let left = |text, align| extent(&face.outline(text, 40., align, &[], None))[0];
        let (short, long) = (face.width("AV", 40.), face.width("AVAVAV", 40.));
        let start = left("AV", Align::Start);
        assert!((left("AV", Align::Center) - (start - short / 2.)).abs() < 0.001);
        assert!((left("AV", Align::End) - (start - short)).abs() < 0.001);
        // The longer line reaches further left; the shorter one above it is moved by its own width.
        assert!((left("AV\nAVAVAV", Align::End) - (start - long)).abs() < 0.001);
        let both = face.outline("AV\nAVAVAV", 40., Align::End, &[], None);
        let first = face.outline("AV", 40., Align::End, &[], None);
        assert_eq!(both.segments()[..first.segments().len()], *first.segments());
    }

    #[test]
    fn every_line_of_an_outline_is_one_step_lower_and_a_lean_moves_its_top() {
        let face = face();
        let one = face.outline("AV", 40., Align::Start, &[], None);
        let two = face.outline("AV\nAV", 40., Align::Start, &[], None);
        assert_eq!(two.segments().len(), 2 * one.segments().len());
        let step = face.measure("AV\nAV", 40.).height / 2.;
        let [.., bottom] = extent(&two);
        assert!((bottom - step).abs() < 0.01, "{bottom} {step}");

        let [left, top, right, _] = extent(&one);
        let [lean_left, lean_top, lean_right, _] = extent(&face.clone().slant(14.).outline(
            "AV",
            40.,
            Align::Start,
            &[],
            None,
        ));
        assert_eq!(lean_top, top);
        // The top of the V moves right by the tangent of the angle times its height; the foot of the A stays.
        assert!((lean_right - right - 14f32.to_radians().tan() * -top).abs() < 0.05);
        assert!((lean_left - left).abs() < 0.05);
    }

    #[test]
    fn a_synthetic_lean_replays_the_upright_line() {
        keep_shaped(KEPT_GLYPHS);
        let face = face();
        let upright = advances(&face, "x\u{301} lean", 40.);
        for degrees in [14., -14.] {
            let leaning = face.clone().slant(degrees);
            assert_eq!(advances(&leaning, "x\u{301} lean", 40.), upright);
        }
        assert_eq!(kept(), (1, 0));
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
    fn a_kept_line_still_asks_for_the_characters_its_face_lacks() {
        // What stands in for a missing character is chosen at every use, from the fallbacks of that frame: the kept
        // line holds the text, never a glyph of another face.
        keep_shaped(KEPT_GLYPHS);
        let face = face();
        let drawn = |others: Option<&Fallbacks<'_>>| {
            let mut out = Vec::new();
            shape(
                &face.data,
                0,
                Slant::Original,
                "a\u{6f22}b",
                14.,
                true,
                others,
                |glyph| out.push((glyph.index != 0, glyph.other.is_some())),
            );
            out
        };
        let lacking = [(true, false), (false, false), (true, false)];
        assert_eq!(drawn(None), lacking);
        let none = FontProvider::new(|_| None::<Resource>);
        let nothing = Fallbacks::new(&[], Some(&none));
        assert_eq!(drawn(Some(&nothing)), lacking);
        assert_eq!(drawn(None), lacking);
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

    #[test]
    fn what_a_line_wants_is_named_by_its_own_text_in_both_directions() {
        let face = face();
        // Lacking in the face: the ideographs, and Hebrew, whose glyphs come back from the last to the first.
        for (line, wanted) in [
            ("a — 漢 b 漢字", vec!["漢", "漢", "字"]),
            ("אב", vec!["ב", "א"]),
            ("e\u{301} — ok", vec![]),
        ] {
            let style = (face.data.id(), 0, Slant::Original, true);
            let shaped = shape_line(&face.data.font, style, line).unwrap();
            let texts: Vec<_> = shaped
                .wanting
                .iter()
                .map(|(_, text)| &line[text.clone()])
                .collect();
            assert_eq!(texts, wanted, "{line}");
        }
    }

    #[test]
    fn a_face_is_opened_once_and_old_ones_are_let_go() {
        let first = Resource::new(ttf_noto_sans::REGULAR);
        let face = Face::open(&first, 0, 0.).unwrap();
        assert!(Rc::ptr_eq(&face, &Face::open(&first, 0, 0.).unwrap()));
        assert!(!Rc::ptr_eq(&face, &Face::open(&first, 700, 0.).unwrap()));
        assert!(Face::open(&Resource::new(&b"no face"[..]), 0, 0.).is_none());
        let others: Vec<_> = (0..2 * OPEN_FACES + 1)
            .map(|_| Resource::new(ttf_noto_sans::REGULAR))
            .collect();
        for other in &others {
            Face::open(other, 0, 0.).unwrap();
        }
        assert_eq!(Rc::strong_count(&face), 1, "the old face is still held");
    }

    #[test]
    fn a_kept_plan_shapes_like_a_new_one() {
        let face = face();
        let lines = [
            "office ffi",
            "Привет мир",
            "AVATAR To",
            "שלום",
            "office ffi fi",
            "123 → x",
        ];
        for ligatures in [true, false] {
            for line in lines {
                let warm: Vec<_> = {
                    let style = (face.data.id(), 0, Slant::Original, ligatures);
                    let line = shape_line(&face.data.font, style, line).unwrap();
                    line.glyphs
                        .iter()
                        .map(|g| (g.index, g.dx, g.dy, g.advance))
                        .collect()
                };
                let mut buffer = Buffer::new();
                buffer.push_str(line);
                buffer.guess_segment_properties();
                let off = [
                    Feature::new(Tag::new(b"liga"), 0, ..),
                    Feature::new(Tag::new(b"calt"), 0, ..),
                ];
                let options = ShapeOptions::new().features(if ligatures { &[] } else { &off });
                harfrust::shape(&ShaperFont::new(&face.data.font), &mut buffer, options).unwrap();
                let cold: Vec<_> = buffer
                    .glyph_infos()
                    .iter()
                    .zip(buffer.glyph_positions())
                    .map(|(i, p)| (i.glyph_id as u16, p.x_offset, p.y_offset, p.x_advance))
                    .collect();
                assert_eq!(warm, cold, "{line}");
            }
        }
    }
}
