use crate::Theme;
use std::time::{Duration, Instant};
use xen::{
    Description, Element, Event, HoverPhase, Label, ListState, Rect, Role, Scene, Scroll,
    ScrollAxis,
};

/// Application-selected timing for a round trip along a clipped line.
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    /// Wait at the beginning before moving.
    pub delay: Duration,
    /// Rest at each end before reversing or starting the next cycle.
    pub dwell: Duration,
    /// Average travel speed in logical units per second, before easing.
    pub speed: f32,
    /// Maximum delay between frames while the line moves.
    pub interval: Duration,
    /// Shape a single leg's unit progress. Expected to map zero to zero and one to one.
    pub ease: fn(f32) -> f32,
}

impl Glide {
    /// Sample a nonnegative offset to subtract from the text origin. Use this
    /// directly for content inside an existing control: no target is added.
    /// A one-shot trip ends on returning to the start, without a final dwell.
    /// Finished trips, invalid speed and nonpositive overflow return `None`.
    pub fn sample<A: Copy>(
        &self,
        scene: &mut Scene<A>,
        started: Instant,
        overflow: f32,
        once: bool,
    ) -> Option<f32> {
        if !self.speed.is_finite() || self.speed <= 0. || !overflow.is_finite() || overflow <= 0. {
            return None;
        }
        let travel =
            Duration::try_from_secs_f64(f64::from(overflow) / f64::from(self.speed)).ok()?;
        if travel.is_zero() {
            return None;
        }
        let elapsed = scene.now().saturating_duration_since(started);
        if elapsed < self.delay {
            scene.request_frame_in(self.delay - elapsed);
            return Some(0.);
        }
        // Duration counts fit in u128 nanoseconds, even across many missed cycles.
        let elapsed = (elapsed - self.delay).as_nanos();
        let leg = travel.as_nanos() + self.dwell.as_nanos();
        if once && elapsed >= leg + travel.as_nanos() {
            return None;
        }
        let back = elapsed % (2 * leg) >= leg;
        let phase = elapsed % leg;
        let fraction = if phase < travel.as_nanos() {
            let phase = duration(phase);
            let value = (self.ease)(phase.div_duration_f32(travel));
            if !value.is_finite() {
                return None;
            }
            scene.request_frame_in((travel - phase).min(self.interval));
            value.clamp(0., 1.)
        } else {
            scene.request_frame_in(duration(leg - phase));
            1.
        };
        Some(overflow * if back { 1. - fraction } else { fraction })
    }
}

// Each conversion above is bounded by either travel or dwell.
fn duration(nanos: u128) -> Duration {
    Duration::new(
        (nanos / 1_000_000_000) as u64,
        (nanos % 1_000_000_000) as u32,
    )
}

/// Model-owned state for a standalone [`OverflowLine`]. Keep one per identity.
#[derive(Default, Debug)]
pub struct GlideState {
    range: ListState,
    since: Option<Instant>,
    once: bool,
    manual: bool,
    pointed: bool,
    seen: bool,
}

impl GlideState {
    /// Rewind when reusing the state for a different line.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Call after composition if a line can leave the frame altogether. An
    /// absent line forgets any manual position or unfinished trip.
    pub fn finish_frame(&mut self) {
        if !std::mem::take(&mut self.seen) {
            self.reset();
        }
    }

    fn rewind(&mut self) {
        self.since = None;
        self.once = false;
        self.manual = false;
        self.range.scroll(Scroll::Home);
    }
}

/// A single clipped label. Overflow alone registers a control and a horizontal
/// viewport. The full label remains its semantic name even at rest.
#[must_use]
pub struct OverflowLine<'a, A> {
    id: A,
    state: &'a mut GlideState,
    text: &'a str,
    name: &'a str,
    label: Label<'a>,
    resting: Option<Label<'a>>,
    glide: Glide,
    line_step: f32,
    automatic: bool,
    reduced: bool,
}

impl<'a, A> OverflowLine<'a, A> {
    /// Use the theme's regular label and explicit timing and wheel step.
    /// A nonpositive or nonfinite line step disables interaction and motion.
    pub fn new(
        id: A,
        state: &'a mut GlideState,
        text: &'a str,
        glide: Glide,
        line_step: f32,
        theme: &'a Theme,
    ) -> Self {
        Self {
            id,
            state,
            text,
            name: text,
            label: theme.label(text, theme.text),
            resting: None,
            glide,
            line_step,
            automatic: false,
            reduced: false,
        }
    }
    /// Loop without requiring hover or focus. Manual scrolling still takes precedence.
    pub fn automatic(mut self, automatic: bool) -> Self {
        self.automatic = automatic;
        self
    }
    /// Disable automatic movement while retaining manual scrolling and the accessible name.
    pub fn reduced_motion(mut self, reduced: bool) -> Self {
        self.reduced = reduced;
        self
    }
    /// Replace the clipped resting caption, for example with an ellipsized label.
    pub fn resting(mut self, label: Label<'a>) -> Self {
        self.resting = Some(label);
        self
    }
    /// Supply an accessible name other than the complete line.
    pub fn named(mut self, name: &'a str) -> Self {
        self.name = name;
        self
    }
}

impl OverflowLine<'_, ()> {
    /// Apply a targeted activation, hover departure or manual scroll. The
    /// application matches the identity before forwarding the event.
    pub fn changed(event: &Event, state: &mut GlideState) -> bool {
        if state.range.limit() <= 0. {
            return false;
        }
        match *event {
            Event::Press => {
                state.rewind();
                state.once = true;
                return true;
            }
            Event::Hover {
                phase: HoverPhase::Leave,
                ..
            } => return std::mem::take(&mut state.once),
            _ => {}
        }
        let Some(by) = crate::horizontal_scroll(event) else {
            return false;
        };
        // Start at the offset that was actually painted, not at a later clock sample.
        let takeover = !state.manual;
        state.manual = true;
        state.since = None;
        state.once = false;
        state.range.scroll(by) || takeover
    }
}

impl<A: Copy + Eq> Element<A> for OverflowLine<'_, A> {
    fn paint(self, scene: &mut Scene<A>, bounds: Rect) {
        let state = self.state;
        let visible = scene.visible(bounds);
        if visible.w <= 0. || visible.h <= 0. || self.text.is_empty() {
            state.reset();
            return;
        }
        let measured = self.label.measure_at_height(scene, bounds.h);
        let desc = Description::new(Role::Text, bounds).name(self.name);
        if measured.width <= bounds.w || !state.range.fit(bounds.w, measured.width, self.line_step)
        {
            state.reset();
            scene.describe(desc, |s| self.label.paint(s, bounds));
            return;
        }
        state.seen = true;
        let pointed =
            scene.feedback.hovered == Some(self.id) || scene.feedback.focused == Some(self.id);
        let pressed = scene.feedback.pressed == Some(self.id);
        if !self.automatic && state.pointed && !pointed && !state.once {
            state.rewind();
        }
        state.pointed = pointed;
        // A press on a focused or hovered line restarts its loop, not a
        // second, independent trip that would survive losing focus.
        state.once &= !pointed && !self.automatic;
        let active = self.automatic || pointed || pressed || state.once;
        if !state.manual {
            if active && !self.reduced {
                let start = *state.since.get_or_insert_with(|| scene.now());
                if let Some(offset) =
                    self.glide
                        .sample(scene, start, state.range.limit(), state.once)
                {
                    state.range.scroll_to(offset);
                } else {
                    state.rewind();
                }
            } else {
                state.rewind();
            }
        }
        scene.describe(desc.target(self.id), |s| {
            s.control(bounds, self.id);
            if !self.automatic && !self.reduced {
                s.on_hover(bounds, self.id);
            }
            s.on_scroll_axis(bounds, self.id, ScrollAxis::Horizontal);
            if !state.manual
                && !self.automatic
                && state.since.is_none()
                && let Some(label) = self.resting
            {
                label.paint(s, bounds);
            } else {
                s.clip(bounds, |s| {
                    self.label.paint(
                        s,
                        bounds.at(-state.range.offset(), 0., measured.width, bounds.h),
                    )
                });
            }
        });
    }
}
