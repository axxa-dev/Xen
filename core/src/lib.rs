#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! A frame of XEN drawing primitives, interaction targets and optional descriptions.
//! Applications keep their state and supply stable target identities across frames.
//! Coordinates are logical pixels from the top left, increasing right and down.
//! As defined by D-0002 (Layers and agnosticism), the scene has no windowing,
//! rendering backend, file access or product-specific components.
use std::time::{Duration, Instant};
mod against;
pub use against::{Along, Side};
mod blur;
pub use blur::Blur;
mod clip;
mod transform;
pub use transform::Transform;
mod control;
use control::Hit;
pub use control::{DragOffer, Feedback, PointerTarget};
mod described;
pub use described::{Described, Description, Role, Value};
mod inside;
use inside::Filled;
pub use inside::Inside;
mod painting;
pub use painting::{Interactions, Painting, Region};
mod satellite;
pub use satellite::Satellite;
mod transition;
pub use transition::{Progress, Transition};
mod layout;
pub use layout::{Key, ListState, RowFlow, Scroll, ScrollAxis};
mod event;
pub use event::{
    ButtonInput, ButtonPhase, CarryPhase, Drag, DragPhase, Event, GesturePhase, Gestures, HOLD,
    HoverPhase, Input, Pointer, PointerButton, Touch, TouchPhase,
};
mod sense;
pub use sense::Cursor;
use sense::Sense;
mod keyboard;
pub use keyboard::{KeyCode, KeyValue, Keystroke, Modifiers, NamedKey};
/// An axis-aligned rectangle in logical pixels unless a caller specifies other units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Left edge, increasing to the right.
    pub x: f32,
    /// Top edge, increasing downward.
    pub y: f32,
    /// Horizontal extent from the left edge.
    pub w: f32,
    /// Vertical extent from the top edge.
    pub h: f32,
}
impl Rect {
    /// Store the top-left corner and extents as given, without clipping or normalizing.
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    /// Return the overlap, with zero extent on each axis where the rectangles do not overlap.
    pub fn intersect(self, b: Self) -> Self {
        let x = self.x.max(b.x);
        let y = self.y.max(b.y);
        Self::new(
            x,
            y,
            ((self.x + self.w).min(b.x + b.w) - x).max(0.),
            ((self.y + self.h).min(b.y + b.h) - y).max(0.),
        )
    }
    /// Include the left and top edges but exclude the right and bottom edges.
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}
mod paint;
pub use paint::{Gradient, GradientGeometry, GradientStop, Paint, Shadow};
mod glyphs;
pub use glyphs::{Glyphs, Mask};
mod resource;
pub use resource::{FontProvider, Picture, Resource, Sampling, Surface};
mod shape;
pub use shape::{
    Cap, Cover, Fill, Inked, Join, Outline, Part, Segment, Shape, ShapeBuilder, Stroke,
};
/// Corner radii in clockwise order, starting at the top left.
/// Both a scalar and an array of four radii convert to this type.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Radii(
    /// Top left, top right, bottom right and bottom left, in logical units.
    pub [f32; 4],
);

impl From<f32> for Radii {
    fn from(radius: f32) -> Self {
        Self([radius; 4])
    }
}

impl From<[f32; 4]> for Radii {
    fn from(radii: [f32; 4]) -> Self {
        Self(radii)
    }
}

/// One draw operation in scene order, with logical geometry and its own clip.
///
/// The enum is exhaustive on purpose: every presenter must say what it does with every kind of drawing, and
/// the compiler holds them to it. A consumer that only looks for some kinds matches with a fallback, and is
/// then unaffected when a kind is added.
#[derive(Clone)]
pub enum Primitive {
    /// Scale a picture to its full destination before applying the clip.
    Image {
        /// Destination of the entire picture, including any hidden part.
        rect: Rect,
        /// Visible area in scene coordinates.
        clip: Rect,
        /// Shared source pixels retained for this draw.
        image: Picture,
    },
    /// Scale the pixels a live surface shows now to its full destination before applying the clip.
    Surface {
        /// Destination of the entire surface, including any hidden part.
        rect: Rect,
        /// Visible area in scene coordinates.
        clip: Rect,
        /// The identity kept across frames and the pixels retained for this draw.
        surface: Surface,
    },
    /// Cover the pixels of a vector drawing in one ink, its box stretched to the destination.
    Shape {
        /// Destination of the drawing's whole box, including any hidden part.
        rect: Rect,
        /// Visible area in scene coordinates.
        clip: Rect,
        /// The shared drawing and its cache identity.
        shape: Shape,
        /// Opaque ink in `0xRRGGBB` format.
        color: u32,
    },
    /// Fill a rectangle with a solid color and optionally rounded corners.
    Quad {
        /// Full rectangle before clipping, used to position the corners.
        rect: Rect,
        /// Clockwise from the top left, in logical pixels; zero gives a square corner.
        radii: Radii,
        /// Fill in `0xRRGGBB` format.
        color: u32,
        /// How much of what is under the fill it covers, from zero to one; one is opaque.
        opacity: f32,
        /// Limit drawing to this scene rectangle without moving the corners.
        clip: Rect,
    },
    /// A rounded rectangle with an application-supplied colour ramp.
    Gradient {
        /// Full rectangle before clipping.
        rect: Rect,
        /// Four independent corner radii.
        radii: Radii,
        /// Ramp in rectangle-local units.
        geometry: GradientGeometry,
        /// Normalized stops in [`Scene::gradient_stops`].
        stops: std::ops::Range<usize>,
        /// Overall opacity, multiplied by each stop's opacity.
        opacity: f32,
        /// The scene clip does not move the ramp.
        clip: Rect,
    },
    /// A softened outer silhouette or inset rim, evaluated directly per pixel.
    Shadow {
        /// Original rectangle, before offset and spread.
        rect: Rect,
        /// Original clockwise corner radii.
        radii: Radii,
        /// Geometry and ink for the shadow.
        shadow: Shadow,
        /// Scene clip, which may include the glow but not its source.
        clip: Rect,
    },
    /// One merged, softened body with an optional glow of the same ink.
    Goo {
        /// Bounds including filter margins, before clipping.
        rect: Rect,
        /// Range of (rectangle, corner radius) pairs in [`Scene::goo_shapes`].
        range: std::ops::Range<usize>,
        /// Gaussian standard deviation in logical pixels.
        soft: f32,
        /// Opacity of the glow under the body, from zero to one.
        halo: f32,
        /// Opaque ink in `0xRRGGBB` format.
        color: u32,
        /// Limit the merged result to this scene rectangle.
        clip: Rect,
    },
    /// Draw a run from the current frame’s text buffer, starting at its top left.
    Text {
        /// Horizontal origin of each line in logical pixels.
        x: f32,
        /// Top of the first line in logical pixels, not its baseline.
        y: f32,
        /// Font size in logical pixels before raster scaling.
        size: f32,
        /// Select the bold bundled face when available and no face is named.
        bold: bool,
        /// A named face for shaping, or `None` for the frame’s font chain.
        typeface: Option<Resource>,
        /// Enable standard ligatures and contextual alternates on the shaped path.
        ligatures: bool,
        /// Position on the named face's weight axis (`wght`), or zero for the face's own default.
        /// A face without that axis is drawn as it is.
        weight: u16,
        /// Rightward lean in degrees of a named face; zero keeps its supplied style.
        slant: f32,
        /// UTF-8 byte range in [`Scene::text`], valid only for this frame.
        range: std::ops::Range<usize>,
        /// Opaque text color in `0xRRGGBB` format.
        color: u32,
        /// Scene rectangle limiting visible glyph pixels.
        clip: Rect,
    },
    /// Set down glyphs that are given as masks, one pixel of a mask on one physical pixel.
    Glyphs {
        /// Horizontal origin of the run in logical pixels, taken to the nearest physical one.
        x: f32,
        /// Vertical origin of the run in logical pixels, taken to the nearest physical one.
        y: f32,
        /// The shared run and its cache identity.
        glyphs: Glyphs,
        /// Opaque ink in `0xRRGGBB` format for the masks that have no colours of their own.
        color: u32,
        /// Scene rectangle limiting visible glyph pixels.
        clip: Rect,
    },
    /// Replace a region with a Gaussian-filtered copy of earlier paint.
    BackdropBlur {
        /// Clipped destination in current logical coordinates.
        bounds: Rect,
        /// Standard deviation and sampling grid.
        blur: Blur,
    },
    /// Set the absolute local-to-scene mapping for subsequent operations.
    /// The closing boundary restores the previous mapping.
    Transform(Transform),
    /// Everything up to the matching [`LayerEnd`](Self::LayerEnd) is one layer: see [`Scene::opacity`].
    LayerStart,
    /// Begin a group whose composed coverage is limited by the rounded box.
    RoundedStart {
        /// Original, unclipped box.
        rect: Rect,
        /// Clockwise corner radii from the top left.
        radii: Radii,
    },
    /// Compose the matching [plain](Self::LayerStart) or [rounded](Self::RoundedStart)
    /// layer over earlier paint, with opacity between zero and one.
    LayerEnd {
        /// How much of the layer shows.
        opacity: f32,
    },
}
const DEFAULT_SAMPLING_CACHE_BYTES: usize = 16 * 1024 * 1024;

/// Reusable storage for one frame. Begin with [`Scene::reset`] or [`Scene::reset_at`].
/// Later drawing covers earlier drawing; targets are searched in reverse registration order by kind.
pub struct Scene<A> {
    /// Draw operations in paint order, cleared on reset.
    pub primitives: Vec<Primitive>,
    /// UTF-8 storage for this frame’s [`Primitive::Text`] ranges.
    /// Keep referenced byte offsets valid until the frame is consumed.
    pub text: String,
    /// Rounded rectangles for this frame's [`Primitive::Goo`] ranges.
    /// Keep referenced indices valid until the frame is consumed.
    pub goo_shapes: Vec<(Rect, f32)>,
    /// Normalized stop ranges for this frame's [`Primitive::Gradient`] operations.
    pub gradient_stops: Vec<GradientStop>,
    /// Application zoom, before the system DPI transform.
    pub ui_scale: f32,
    /// Physical pixels per system logical unit, as the host reports it for this frame; one
    /// outside a host. Each root unit covers `system_scale * ui_scale` physical pixels
    /// per axis. For a local [Surface] also multiply by the [current group scale](Self::current_transform).
    pub system_scale: f32,
    /// Whether something other than the desktop shows this frame, as the host reports it: an outlet, D-0052. What is
    /// meant for the person at this screen and for nobody else is not painted then.
    pub off_desktop: bool,
    /// Text multiplier relative to the application zoom.
    /// Labels apply it during painting; raw primitives do not.
    pub text_scale: f32,
    /// Budget for retained [Sampling::Area] reductions in each raster, charged
    /// for RGBA bytes, keys and surface handles. Oldest insertions go first.
    /// Reset restores 16 MiB; set to zero each frame to disable retention.
    /// This does not limit the frame being drawn or the renderer's textures.
    pub sampling_cache_bytes: usize,
    /// Fallback faces in lookup order. Register them before measuring or painting each frame.
    pub fallback_fonts: Vec<Resource>,
    /// Optional last resort. Register via [FontProvider::install] so transient
    /// decisions are shared by all consumers of this frame.
    pub font_provider: Option<FontProvider>,
    font_deferred: Option<std::sync::Arc<resource::Deferred>>,
    clip: Rect,
    mask: usize,
    rounds: Vec<clip::Round>,
    transform: Transform,
    hits: Vec<(clip::Area, Hit<A>)>,
    /// Interaction state supplied before composition from the previous target map.
    pub feedback: Feedback<A>,
    now: Instant,
    next_frame: Option<Duration>,
    scrolls: Vec<layout::ScrollRegion<A>>,
    keys: Vec<(Key, A)>,
    // A modal inside inert content must not clear its parent's registrations.
    inert_base: Option<(usize, usize, usize, usize)>,
    senses: Vec<(clip::Area, usize, Sense<A>)>,
    window_border: f32,
    window_outline: Option<Radii>,
    window_backdrop: Option<u32>,
    satellites: Vec<Satellite<A>>,
    windows: Vec<Inside<A>>,
    filled: Vec<Filled>,
    described: Vec<Described<A>>,
    described_parent: Option<usize>,
    described_names: String,
    field_contents: Vec<std::ops::Range<usize>>,
}
impl<A> Default for Scene<A> {
    fn default() -> Self {
        Self {
            primitives: vec![],
            text: String::new(),
            goo_shapes: vec![],
            gradient_stops: vec![],
            ui_scale: 1.,
            system_scale: 1.,
            off_desktop: false,
            text_scale: 1.,
            sampling_cache_bytes: DEFAULT_SAMPLING_CACHE_BYTES,
            fallback_fonts: Vec::new(),
            font_provider: None,
            font_deferred: None,
            feedback: Feedback::default(),
            now: Instant::now(),
            next_frame: None,
            clip: Rect::default(),
            mask: 0,
            rounds: vec![],
            transform: Transform::default(),
            hits: vec![],
            scrolls: vec![],
            keys: vec![],
            inert_base: None,
            senses: vec![],
            window_border: 0.,
            window_outline: None,
            window_backdrop: None,
            satellites: vec![],
            windows: vec![],
            filled: vec![],
            described: vec![],
            described_parent: None,
            described_names: String::new(),
            field_contents: vec![],
        }
    }
}
/// A single-use painter that may borrow application data for the current frame.
pub trait Element<A> {
    /// Consume the element to draw and register interactions in the supplied logical bounds.
    /// Use [`Scene::clip`] when the bounds must also limit drawing and targets.
    fn paint(self, scene: &mut Scene<A>, bounds: Rect);

    /// Inset the child on each side. Apply before [Self::on_press] to keep
    /// padding clickable or after it to shrink the target with the picture.
    fn padded(self, horizontal: f32, vertical: f32) -> impl Element<A>
    where
        Self: Sized,
    {
        element(move |s, r| self.paint(s, r.inset(horizontal, vertical)))
    }

    /// Center the child in the largest area fitting this width-to-height ratio.
    /// Does not clip overflow. See [Rect::fit_aspect].
    fn aspect_ratio(self, ratio: f32) -> impl Element<A>
    where
        Self: Sized,
    {
        element(move |s, r| self.paint(s, r.fit_aspect(ratio)))
    }

    /// Limit both drawing and input to the supplied bounds using [Scene::clip].
    fn clipped(self) -> impl Element<A>
    where
        Self: Sized,
        A: Copy,
    {
        element(move |s, r| s.clip(r, |s| self.paint(s, r)))
    }

    /// Paint another element first, in the same bounds. Its targets sit behind
    /// this element's targets and can still be active in uncovered regions.
    fn background(self, behind: impl Element<A>) -> impl Element<A>
    where
        Self: Sized,
    {
        element(move |s, r| {
            behind.paint(s, r);
            self.paint(s, r)
        })
    }

    /// Paint another element last. Its registered targets take priority;
    /// simply painting on top does not block the input underneath.
    fn overlay(self, front: impl Element<A>) -> impl Element<A>
    where
        Self: Sized,
    {
        front.background(self)
    }

    /// Register a pointer and keyboard control around this element.
    /// Child controls take priority over the surrounding area.
    fn on_press(self, action: A) -> Clickable<Self, A>
    where
        Self: Sized,
        A: Copy,
    {
        Clickable {
            child: self,
            action,
        }
    }
}

/// Turn a closure into a composable element. The closure may borrow application
/// state, including third-party animation objects; it is consumed in this frame.
pub fn element<A>(paint: impl FnOnce(&mut Scene<A>, Rect)) -> impl Element<A> {
    struct Paint<F>(F);
    impl<A, F: FnOnce(&mut Scene<A>, Rect)> Element<A> for Paint<F> {
        fn paint(self, scene: &mut Scene<A>, bounds: Rect) {
            (self.0)(scene, bounds);
        }
    }
    Paint(paint)
}

/// A wrapper that registers its entire visible bounds as a control before painting its child.
#[must_use = "paint the element to register its action"]
pub struct Clickable<E, A> {
    child: E,
    action: A,
}

impl<A: Copy, E: Element<A>> Element<A> for Clickable<E, A> {
    fn paint(self, scene: &mut Scene<A>, bounds: Rect) {
        scene.control(bounds, self.action);
        self.child.paint(scene, bounds);
    }
}
impl<A: Copy> Scene<A> {
    /// Start a frame at the current instant with `viewport` as the logical clip.
    /// Discard previous drawings, text, targets, descriptions, feedback, fonts and deadlines.
    pub fn reset(&mut self, viewport: Rect) {
        self.reset_at(viewport, Instant::now());
    }

    /// Begin a frame with one timestamp shared by every element and transition.
    /// Like [`Self::reset`], it clears the previous frame and restores the scales to one.
    pub fn reset_at(&mut self, viewport: Rect, now: Instant) {
        self.now = now;
        self.next_frame = None;
        self.ui_scale = 1.;
        self.system_scale = 1.;
        self.off_desktop = false;
        self.text_scale = 1.;
        self.sampling_cache_bytes = DEFAULT_SAMPLING_CACHE_BYTES;
        self.fallback_fonts.clear();
        self.font_provider = None;
        if let Some(deferred) = &self.font_deferred {
            deferred.reset();
        }
        self.primitives.clear();
        self.feedback = Feedback::default();
        self.inert_base = None;
        self.described.clear();
        self.described_parent = None;
        self.described_names.clear();
        self.field_contents.clear();
        self.senses.clear();
        self.window_border = 0.;
        self.window_outline = None;
        self.window_backdrop = None;
        self.satellites.clear();
        self.windows.clear();
        self.filled.clear();
        self.clear_interactions();
        self.text.clear();
        self.goo_shapes.clear();
        self.gradient_stops.clear();
        self.clip = viewport;
        self.mask = 0;
        self.transform = Transform::default();
        self.rounds.clear();
    }

    /// The instant fixed at frame start, shared by every element until reset.
    pub fn now(&self) -> Instant {
        self.now
    }

    /// The earliest deadline wins. Stop calling this when animation settles;
    /// no timer or component registration survives the current frame.
    pub fn request_frame_in(&mut self, delay: Duration) {
        self.next_frame = Some(self.next_frame.map_or(delay, |old| old.min(delay)));
    }

    /// Shortest delay requested since reset, or `None` when no frame was requested.
    pub fn next_frame(&self) -> Option<Duration> {
        if self.fonts_pending() {
            Some(Duration::ZERO)
        } else {
            self.next_frame
        }
    }

    fn clear_interactions(&mut self) {
        let (hits, scrolls, keys, senses) = self.inert_base.unwrap_or_default();
        self.clear_senses(senses, hits);
        self.shut_windows(hits);
        self.hits.truncate(hits);
        self.scrolls.truncate(scrolls);
        self.keys.truncate(keys);
    }

    /// Paint normally, discard the child's interactions, then shield earlier
    /// pointer and scroll targets inside `bounds`. Only the shield is clipped to it.
    pub fn inert(&mut self, bounds: Rect, paint: impl FnOnce(&mut Self)) {
        let outer = self.inert_base;
        self.inert_base = Some((
            self.hits.len(),
            self.scrolls.len(),
            self.keys.len(),
            self.senses.len(),
        ));
        paint(self);
        self.clear_interactions();
        self.inert_base = outer;
        self.register(bounds, Hit::Blocked);
    }

    /// Discard earlier targets, scroll regions, key bindings and tab stops
    /// before painting. Already emitted primitives remain in the scene.
    /// Inside [`Self::inert`], only registrations made within that inert scope are discarded.
    pub fn modal(&mut self, paint: impl FnOnce(&mut Self)) {
        self.clear_interactions();
        if self.inert_base.is_none() {
            for region in &mut self.described {
                region.blocked = true;
            }
        }
        paint(self);
    }

    /// Intersect the current clip with `r` for drawing and interactions in `f`.
    /// Skip `f` if the intersection is empty, then restore the previous clip.
    pub fn clip(&mut self, r: Rect, f: impl FnOnce(&mut Self)) {
        let prev = self.clip;
        self.clip = prev.intersect(r);
        if self.clip.w > 0.
            && self.clip.h > 0.
            && (self.mask == 0 || self.area(self.clip).is_some())
        {
            f(self)
        }
        self.clip = prev;
    }
    /// Paint what `paint` paints as one layer and let what is under it show through: `opacity` runs from zero,
    /// which shows nothing, to one, which is painting directly.
    ///
    /// The layer fades as a whole. Text on a panel inside it stays as readable against the panel as it was,
    /// where giving each of the two its own opacity would let the panel show through the text. Targets, wheel
    /// regions and descriptions registered inside are unaffected, at zero too: what cannot be seen can still be
    /// pressed, so leave out of the frame what should not be. Layers nest.
    pub fn opacity(&mut self, opacity: f32, paint: impl FnOnce(&mut Self)) {
        let opacity = if opacity.is_finite() {
            opacity.clamp(0., 1.)
        } else {
            1.
        };
        if opacity >= 1. {
            return paint(self);
        }
        let start = self.primitives.len();
        let first_description = self.described.len();
        let first_field = self.field_contents.len();
        self.primitives.push(Primitive::LayerStart);
        paint(self);
        if opacity <= 0. || self.primitives.len() == start + 1 {
            // Interaction and description records survive even when their
            // primitive slots will be reused by an unrelated sibling.
            self.preserve_names(first_description);
            self.field_contents.truncate(first_field);
            self.hide_windows(start);
            self.primitives.truncate(start);
        } else {
            self.primitives.push(Primitive::LayerEnd { opacity });
        }
    }
    /// Intersect a local rectangle with the rectangular clip used for layout.
    /// For projected bounds including rounded corners, use [Self::visible_bounds].
    pub fn visible(&self, rect: Rect) -> Rect {
        self.clip.intersect(rect)
    }

    /// Fill with `0xRRGGBB` or a [`Gradient`]. Give one radius or four clockwise
    /// from the top left. Each is clamped to half the short side.
    pub fn quad<'a>(&mut self, rect: Rect, radii: impl Into<Radii>, paint: impl Into<Paint<'a>>) {
        self.veil(rect, radii, paint, 1.);
    }

    /// As [`Self::quad`], multiplying coverage (including stop alpha) by `opacity`.
    pub fn veil<'a>(
        &mut self,
        rect: Rect,
        radii: impl Into<Radii>,
        paint: impl Into<Paint<'a>>,
        opacity: f32,
    ) {
        let clip = self.clip;
        let visible = clip.intersect(rect);
        if visible.w > 0. && visible.h > 0. && opacity > 0. {
            let radii = radii.into().clamped(rect);
            let opacity = opacity.min(1.);
            match paint.into() {
                Paint::Solid(color) => self.primitives.push(Primitive::Quad {
                    rect,
                    radii,
                    color,
                    opacity,
                    clip,
                }),
                Paint::Gradient(ramp) => self.gradient(rect, radii, ramp, opacity),
            }
        }
    }

    /// Merge rounded rectangles into one body in opaque `0xRRGGBB` ink.
    /// Each pair gives a rectangle and its corner radius, clamped as for [`Self::quad`].
    /// For union coverage blurred by a Gaussian of standard deviation `soft` logical
    /// pixels, the body's coverage is `clamp(20 * blurred - 8, 0, 1)`. The optional
    /// glow underneath blurs that body at `1.1 * soft` and opacity `halo` (0–1).
    /// Clipping is applied after both filters. Empty shapes are ignored.
    pub fn goo(
        &mut self,
        color: u32,
        soft: f32,
        halo: f32,
        shapes: impl IntoIterator<Item = (Rect, f32)>,
    ) {
        if !soft.is_finite() || !halo.is_finite() {
            return;
        }
        let soft = soft.max(0.);
        let halo = halo.clamp(0., 1.);
        // One sigma already puts a solid half-plane below the body cutoff.
        // Five cover both that expansion and the quantized 1.1-sigma glow.
        let margin = soft * if halo > 0. { 5. } else { 1. };
        let start = self.goo_shapes.len();
        let (mut left, mut top) = (f32::INFINITY, f32::INFINITY);
        let (mut right, mut bottom) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
        let mut visible = false;
        for (r, radius) in shapes {
            if r.w <= 0. || r.h <= 0. || !(r.x + r.w).is_finite() || !(r.y + r.h).is_finite() {
                continue;
            }
            let radius = radius.max(0.).min(0.5 * r.w.min(r.h));
            self.goo_shapes.push((r, radius));
            let x = r.x - margin;
            let y = r.y - margin;
            let w = r.w + 2. * margin;
            let h = r.h + 2. * margin;
            let part = self.visible(Rect::new(x, y, w, h));
            visible |= part.w > 0. && part.h > 0.;
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + w);
            bottom = bottom.max(y + h);
        }
        if !visible {
            self.goo_shapes.truncate(start);
            return;
        }
        self.primitives.push(Primitive::Goo {
            rect: Rect::new(left, top, right - left, bottom - top),
            range: start..self.goo_shapes.len(),
            soft,
            halo,
            color,
            clip: self.clip,
        });
    }

    /// Record text at the logical top left `(x, y)` in opaque `0xRRGGBB` using the frame chain.
    /// Empty text and font sizes outside 1–512 logical pixels are ignored.
    pub fn label(&mut self, x: f32, y: f32, size: f32, bold: bool, color: u32, value: &str) {
        if !(1.0..=512.).contains(&size) || value.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(value);
        self.primitives.push(Primitive::Text {
            x,
            y,
            size,
            bold,
            typeface: None,
            ligatures: true,
            weight: 0,
            slant: 0.,
            color,
            range: start..self.text.len(),
            clip: self.clip,
        })
    }
    /// Register the visible part of `r` for pointer input only, without adding a Tab stop.
    pub fn hit(&mut self, r: Rect, a: A) {
        self.hit_with_drag(r, a, DragOffer::Any);
    }
    /// Return the topmost pointer identity at this logical point, or `None` for a shield or miss.
    pub fn target(&self, x: f32, y: f32) -> Option<A> {
        self.target_with_bounds(x, y).map(|(action, _)| action)
    }

    /// The topmost pointer target and the clipped rectangle hit at this point.
    /// A shield or miss returns `None`; coordinates are in scene units.
    pub fn target_with_bounds(&self, x: f32, y: f32) -> Option<(A, Rect)> {
        self.target_with_drag(x, y)
            .map(|(action, bounds, _)| (action, bounds))
    }

    /// Whether this pointer target is still present, even if it has moved.
    /// This checks registration, not whether a later target or shield covers it.
    pub fn has_target(&self, action: A) -> bool
    where
        A: Eq,
    {
        self.hits
            .iter()
            .any(|(_, hit)| matches!(hit,Hit::Control(a,_,_)|Hit::Pointer(a,_) if *a==action))
    }
}
/// A horizontal motion profile for interpolating between two rectangles.
#[derive(Clone, Copy)]
pub enum Motion {
    /// Move the center smoothly and draw the width toward the height at mid-flight.
    Squeeze,
    /// Move the leading horizontal edge first and let the trailing edge catch up.
    Stretch,
}
impl Motion {
    /// Sample normalized progress `t`, returning `a` at or below zero and `b` at or above one.
    pub fn sample(self, a: Rect, b: Rect, t: f32) -> Rect {
        if t <= 0. {
            return a;
        }
        if t >= 1. {
            return b;
        }
        let ease = |v: f32| {
            let v = v.clamp(0., 1.);
            v * v * (3. - 2. * v)
        };
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let p = ease(t);
        let y = mix(a.y, b.y, p);
        let h = mix(a.h, b.h, p);
        match self {
            Self::Squeeze => {
                let w = mix(mix(a.w, b.w, p), h, ease(1. - (2. * t - 1.).abs()));
                Rect::new(mix(a.x + a.w / 2., b.x + b.w / 2., p) - w / 2., y, w, h)
            }
            Self::Stretch => {
                let lead = ease(t * 1.6);
                let tail = ease(t * 1.6 - 0.6);
                let (l, r) = if a.x < b.x {
                    (tail, lead)
                } else {
                    (lead, tail)
                };
                let x = mix(a.x, b.x, l);
                Rect::new(x, y, mix(a.x + a.w, b.x + b.w, r) - x, h)
            }
        }
    }
}
