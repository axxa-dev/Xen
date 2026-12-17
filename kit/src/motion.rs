//! Reversible travel for a selection or thumb. Controls own input, styles own pixels.
//! Keep one [Marker] per identity. A style is borrowed for one composition only.
use crate::Theme;
use std::time::{Duration, Instant};
use xen::{Progress, Rect, Scene};

mod exchange;
mod geometry;
mod params;
mod pull;
mod slime;
pub use exchange::{Exchange, Glyph, Word};
pub use params::*;

/// The whole trip's duration and the maximum time between moving frames.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// A zero duration means immediate settlement.
    pub duration: Duration,
    /// The last frame requests only the time left until landing.
    pub interval: Duration,
}
impl Timing {
    /// A duration in milliseconds, at the kit's usual cadence.
    pub const fn millis(ms: u64) -> Self {
        Self {
            duration: Duration::from_millis(ms),
            interval: Duration::from_millis(16),
        }
    }
}
impl Default for Timing {
    fn default() -> Self {
        Self::millis(180)
    }
}

/// Colour and roundness supplied by the control, in opaque RGB and logical units.
#[derive(Clone, Copy, Debug)]
pub struct Brush {
    /// Marker colour.
    pub ink: u32,
    /// Corner radius of the unadorned marker.
    pub radius: f32,
}

/// One sampling of a trip. Positions are in scene coordinates, not viewport fractions.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// Original departure, retained on reversal.
    pub from: Rect,
    /// Original destination, retained on reversal.
    pub to: Rect,
    /// Linear fraction; moves backwards on reversal. A settled marker has equal ends and t = 1.
    pub t: f32,
    /// Opaque RGB marker colour.
    pub ink: u32,
    /// Radius suggested by the control.
    pub radius: f32,
}
impl Frame {
    /// Build an exact resting picture, including the control's colour and radius.
    pub fn rest(r: Rect, brush: Brush) -> Self {
        Self {
            from: r,
            to: r,
            t: 1.,
            ink: brush.ink,
            radius: brush.radius,
        }
    }
    /// Interpolate all four dimensions at a caller-chosen fraction.
    pub fn at(self, p: f32) -> Rect {
        let a = self.from;
        let b = self.to;
        if p == 0. {
            return a;
        }
        if p == 1. {
            return b;
        }
        Rect::new(
            lerp(a.x, b.x, p),
            lerp(a.y, b.y, p),
            lerp(a.w, b.w, p),
            lerp(a.h, b.h, p),
        )
    }
    /// Canonicalize a leg at either endpoint into a resting frame. Interior samples
    /// are unchanged. Useful when composing a style from several shorter trips.
    pub fn endpoint(self) -> Self {
        if self.t <= 0. {
            Self {
                to: self.from,
                t: 1.,
                ..self
            }
        } else if self.t >= 1. {
            Self {
                from: self.to,
                t: 1.,
                ..self
            }
        } else {
            self
        }
    }
}

/// A passive painter. Implement for any action type; register no input and request no frames.
/// The same painter supplies resting, reduced and moving pictures. No engine registration.
pub trait Style<A: Copy> {
    /// Choose timing for this scene-space route. For exchanges the route is always
    /// free to fixed seat, even when the Boolean toggles back. Zero means snap.
    fn timing(&self, from: Rect, to: Rect) -> Timing;
    /// Draw the entire marker. Return the region whose captions need contrasting ink, if any.
    fn paint(&self, scene: &mut Scene<A>, frame: Frame) -> Option<Rect>;
    /// Paint a fixed-seat exchange, including the content. By default the marker goes
    /// to the free side, picks up the incoming caption and returns with it.
    fn exchange(&self, scene: &mut Scene<A>, frame: Frame, words: Exchange<'_>) {
        let lit = self.paint(scene, words.travel(frame));
        words.draw(scene, frame, lit);
    }
}

/// No animation: draw the destination quad immediately.
#[derive(Clone, Copy, Default, Debug)]
pub struct Snap;
impl<A: Copy> Style<A> for Snap {
    fn timing(&self, _: Rect, _: Rect) -> Timing {
        Timing {
            duration: Duration::ZERO,
            interval: Duration::ZERO,
        }
    }
    fn paint(&self, s: &mut Scene<A>, f: Frame) -> Option<Rect> {
        s.quad(f.to, f.radius, f.ink);
        Some(f.to)
    }
}
/// A travelling quad. By default it slides linearly without deforming.
#[derive(Clone, Copy)]
pub struct Slide {
    /// Travel duration and cadence.
    pub timing: Timing,
    /// Shape a unit fraction. The two resting frames are always exact.
    pub ease: fn(f32) -> f32,
}
impl Default for Slide {
    fn default() -> Self {
        Self {
            timing: Timing::default(),
            ease: std::convert::identity,
        }
    }
}
impl<A: Copy> Style<A> for Slide {
    fn timing(&self, _: Rect, _: Rect) -> Timing {
        self.timing
    }
    fn paint(&self, s: &mut Scene<A>, f: Frame) -> Option<Rect> {
        let r = if f.from == f.to {
            f.to
        } else {
            f.at((self.ease)(f.t))
        };
        Snap.paint(s, Frame { to: r, ..f })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Target {
    Slot(usize),
    Local(Rect),
}
impl Target {
    fn resolve(self, origin: Rect, place: &impl Fn(usize) -> Option<Rect>) -> Option<Rect> {
        match self {
            Self::Slot(i) => place(i),
            Self::Local(r) => Some(origin.at(r.x, r.y, r.w, r.h)),
        }
    }
}
struct Leg {
    from: Target,
    to: Target,
    forward: bool,
    progress: Progress,
    // Only the queue needs this: a late sample starts the next trip at the actual landing.
    landing: Option<Instant>,
}
impl Leg {
    fn new(from: Target, to: Target) -> Self {
        Self {
            from,
            to,
            forward: true,
            progress: Progress::default(),
            landing: None,
        }
    }
}

/// Application-owned state of one travelling marker. Contains no style or gesture state.
#[derive(Default)]
pub struct Marker {
    requested: Option<Target>,
    running: Option<Leg>,
}
impl Marker {
    /// Forget the prior identity and settle the next target immediately.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    /// Whether a trip has not yet landed at the last composition.
    pub fn moving(&self) -> bool {
        self.running.is_some()
    }
    pub(crate) fn destination(&self) -> Option<usize> {
        match self.running.as_ref().map(|l| l.to).or(self.requested) {
            Some(Target::Slot(i)) => Some(i),
            _ => None,
        }
    }
    /// Paint a local target relative to a moving origin. Scrolling alone never starts a trip.
    pub fn paint<A: Copy>(
        &mut self,
        s: &mut Scene<A>,
        origin: Rect,
        target: Rect,
        brush: Brush,
        style: &dyn Style<A>,
        reduced: bool,
    ) {
        let absolute = |r: Rect| origin.at(r.x, r.y, r.w, r.h);
        // A shape-class change (for example pill to rail) invalidates an in-flight
        // picture too: do not queue it as a third position on the old track.
        if self.moving()
            && let Some(Target::Local(last)) = self.requested
            && last != target
            && style
                .timing(absolute(last), absolute(target))
                .duration
                .is_zero()
        {
            self.reset();
        }
        let f = self.sample(
            s,
            Target::Local(target),
            Playback {
                view: origin,
                fixed: None,
                brush,
                style,
                reduced,
            },
            |_| None,
        );
        if shown(s, origin) {
            style.paint(s, f.endpoint());
        }
    }
    pub(crate) fn slot<A: Copy>(
        &mut self,
        s: &mut Scene<A>,
        index: usize,
        run: Playback<'_, A>,
        place: impl Fn(usize) -> Option<Rect>,
    ) -> Frame {
        self.sample(s, Target::Slot(index), run, place)
    }
    fn sample<A: Copy>(
        &mut self,
        s: &mut Scene<A>,
        target: Target,
        run: Playback<'_, A>,
        place: impl Fn(usize) -> Option<Rect>,
    ) -> Frame {
        let now = s.now();
        let previous = self.requested.replace(target).unwrap_or(target);
        let Some(end) = target.resolve(run.view, &place) else {
            self.reset();
            return Frame::rest(Rect::default(), run.brush);
        };
        let rest = Frame::rest(end, run.brush);
        if run.reduced {
            self.running = None;
            return rest;
        }
        let mut origin = previous;
        let mut start = now;
        loop {
            let mut leg = match self.running.take() {
                Some(leg) => leg,
                None if origin != target => Leg::new(origin, target),
                None => return rest,
            };
            let (Some(a), Some(b)) = (
                leg.from.resolve(run.view, &place),
                leg.to.resolve(run.view, &place),
            ) else {
                return rest;
            };
            let (from, to) = run.fixed.unwrap_or((a, b));
            let timing = run.style.timing(from, to);
            if timing.duration.is_zero() {
                return rest;
            }
            if let Some(at) = leg.landing
                && now >= at
            {
                origin = if leg.forward { leg.to } else { leg.from };
                if now > at && previous != origin {
                    start = at;
                    self.running = Some(Leg::new(origin, previous));
                } else {
                    start = now;
                }
                continue;
            }
            // A missed queued trip can itself have finished before this frame.
            if start < now {
                leg.progress.advance(start, true, timing.duration);
                if now.duration_since(start) >= timing.duration {
                    origin = leg.to;
                    start = now;
                    continue;
                }
            }
            if target == leg.from || target == leg.to {
                leg.forward = target == leg.to;
            }
            let (t, left) = leg.progress.advance(now, leg.forward, timing.duration);
            if left.is_zero() {
                return rest;
            }
            leg.landing = now.checked_add(left);
            let clip = s.visible(run.view);
            if crosses(from, to, clip) {
                s.request_frame_in(left.min(timing.interval));
            } else if target != leg.from
                && target != leg.to
                && crosses(if leg.forward { b } else { a }, end, clip)
            {
                // Skip an invisible leg but wake for a visible queued trip.
                s.request_frame_in(left);
            }
            self.running = Some(leg);
            return Frame {
                from: a,
                to: b,
                t,
                ..rest
            };
        }
    }
}

pub(crate) struct Playback<'a, A: Copy> {
    pub view: Rect,
    // Fixed-seat content moves from free to home in both toggle directions.
    pub fixed: Option<(Rect, Rect)>,
    pub brush: Brush,
    pub style: &'a dyn Style<A>,
    pub reduced: bool,
}
/// A control borrowing a marker for this frame. Finish it with its usual content builder.
#[must_use]
pub struct Marked<'a, A: Copy, C> {
    pub(crate) control: C,
    pub(crate) binding: Binding<'a, A>,
}
impl<'a, A: Copy, C> Marked<'a, A, C> {
    pub(crate) fn new(control: C, marker: &'a mut Marker, theme: &'a Theme) -> Self {
        Self {
            control,
            binding: Binding {
                marker,
                theme,
                style: &Snap,
                reduced: false,
                thickness: theme.stroke,
            },
        }
    }
    /// Borrow the marker painter. Changing it does not restart the trip.
    pub fn motion(mut self, style: &'a dyn Style<A>) -> Self {
        self.binding.style = style;
        self
    }
    /// Settle immediately, using the chosen painter's own resting picture.
    pub fn reduced_motion(mut self, reduced: bool) -> Self {
        self.binding.reduced = reduced;
        self
    }
}

pub(crate) struct Binding<'a, A: Copy> {
    pub marker: &'a mut Marker,
    pub style: &'a dyn Style<A>,
    pub theme: &'a Theme,
    pub reduced: bool,
    pub thickness: f32,
}
impl<A: Copy> Binding<'_, A> {
    pub fn rail(
        self,
        s: &mut Scene<A>,
        view: Rect,
        selected: Option<usize>,
        place: impl Fn(usize) -> Option<Rect>,
    ) {
        let Some(index) = selected.filter(|_| self.thickness > 0.) else {
            self.marker.reset();
            return;
        };
        let brush = Brush {
            ink: self.theme.selected,
            radius: self.thickness * 0.5,
        };
        let run = Playback {
            view,
            fixed: None,
            brush,
            style: self.style,
            reduced: self.reduced,
        };
        let frame = self.marker.slot(s, index, run, place);
        if frame.to.w > 0. && frame.to.h > 0. {
            s.clip(view, |s| {
                self.style.paint(s, frame.endpoint());
            });
        }
    }
}

// Bounding box swept between the rests, including variable end sizes.
pub(crate) fn crosses(a: Rect, b: Rect, clip: Rect) -> bool {
    clip.w > 0.
        && clip.h > 0.
        && a.x.min(b.x) < clip.x + clip.w
        && a.y.min(b.y) < clip.y + clip.h
        && (a.x + a.w).max(b.x + b.w) > clip.x
        && (a.y + a.h).max(b.y + b.h) > clip.y
}
pub(crate) fn shown<A: Copy>(s: &Scene<A>, r: Rect) -> bool {
    let v = s.visible(r);
    v.w > 0. && v.h > 0.
}
pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn seg(t: f32, a: f32, b: f32) -> f32 {
    if b <= a {
        f32::from(t >= b)
    } else {
        ((t - a) / (b - a)).clamp(0., 1.)
    }
}
