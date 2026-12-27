use crate::{Motion, Rect};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
struct Segment {
    motion: Motion,
    from: Rect,
    started: Instant,
    duration: Duration,
}

/// Time-based geometry, owned by a component. An interrupted segment begins
/// at the previous curve's position at the exact same instant.
#[derive(Default)]
pub struct Transition {
    target: Option<Rect>,
    running: Option<Segment>,
}
impl Transition {
    /// Returns the current rectangle and whether another frame is necessary.
    /// Duration zero snaps immediately, also while a segment is active.
    pub fn update(
        &mut self,
        motion: Motion,
        target: Rect,
        now: Instant,
        duration: Duration,
    ) -> (Rect, bool) {
        let old = self.target.replace(target).unwrap_or(target);
        if duration.is_zero() {
            self.running = None;
            return (target, false);
        }
        let current = if let Some(segment) = self.running {
            let elapsed = now.saturating_duration_since(segment.started);
            if elapsed >= segment.duration {
                self.running = None;
                old
            } else {
                segment.motion.sample(
                    segment.from,
                    old,
                    elapsed.as_secs_f32() / segment.duration.as_secs_f32(),
                )
            }
        } else {
            old
        };
        if old != target {
            self.running = (current != target).then_some(Segment {
                motion,
                from: current,
                started: now,
                duration,
            });
        }
        (current, self.running.is_some())
    }
}

/// Application-owned linear progress between zero and one. Apply easing to the result.
#[derive(Clone, Copy, Debug, Default)]
pub struct Progress {
    forward: bool,
    position: Duration,
    duration: Duration,
    last: Option<Instant>,
}

impl Progress {
    /// Start at the chosen endpoint. The default is zero.
    pub fn new(initial: bool) -> Self {
        Self {
            forward: initial,
            ..Self::default()
        }
    }

    /// Advance the old direction up to the scene's instant, then aim at `target`.
    /// `duration` is the time for the **whole** distance; zero snaps immediately.
    /// Pass `None` to sample without requesting a frame, e.g. while offscreen.
    pub fn update<A: Copy>(
        &mut self,
        scene: &mut crate::Scene<A>,
        target: bool,
        duration: Duration,
        interval: Option<Duration>,
    ) -> f32 {
        let (position, remaining) = self.advance(scene.now(), target, duration);
        if !remaining.is_zero()
            && let Some(step) = interval
        {
            scene.request_frame_in(remaining.min(step));
        }
        position
    }

    /// Sample at an explicit instant, returning linear progress and the exact time
    /// remaining in the new direction, without requesting a frame. Use the scene's
    /// instant, or a previous landing instant to start a queued trip on a late frame.
    /// The old direction runs first. Zero duration snaps; changing speed keeps position.
    pub fn advance(&mut self, now: Instant, target: bool, duration: Duration) -> (f32, Duration) {
        if duration.is_zero() {
            *self = Self::new(target);
            return (f32::from(target), Duration::ZERO);
        }
        if let Some(last) = self.last {
            let elapsed = now.saturating_duration_since(last);
            self.position = if self.forward {
                self.position.saturating_add(elapsed).min(self.duration)
            } else {
                self.position.saturating_sub(elapsed)
            };
        }
        if self.duration != duration {
            // Preserve the fraction when an application changes the speed mid-leg.
            self.position = if self.duration.is_zero() {
                if self.forward {
                    duration
                } else {
                    Duration::ZERO
                }
            } else {
                let fraction = self.position.div_duration_f64(self.duration);
                Duration::try_from_secs_f64(duration.as_secs_f64() * fraction)
                    .unwrap_or(duration)
                    .min(duration)
            };
            self.duration = duration;
        }
        self.forward = target;
        let remaining = if target {
            duration - self.position
        } else {
            self.position
        };
        self.last = (!remaining.is_zero()).then_some(now);
        (self.position.div_duration_f32(duration), remaining)
    }
}

impl<A: Copy> crate::Scene<A> {
    /// Smooth progress for an entrance, independent of layout and frame rate.
    /// A zero duration implements reduced motion without scheduling a frame.
    pub fn entrance(&mut self, start: Instant, duration: Duration) -> f32 {
        let elapsed = self.now().saturating_duration_since(start);
        if elapsed >= duration {
            return 1.;
        }
        self.request_frame_in((duration - elapsed).min(Duration::from_millis(16)));
        let t = elapsed.as_secs_f32() / duration.as_secs_f32();
        1. - (1. - t).powi(3)
    }
}

#[test]
fn entrance_obeys_clock_and_goes_idle() {
    let start = Instant::now();
    let mut scene = crate::Scene::<()>::default();
    for (ms, duration, expected) in [(0, 200, 0.), (100, 200, 0.875), (230, 200, 1.), (0, 0, 1.)] {
        scene.reset_at(Rect::default(), start + Duration::from_millis(ms));
        assert_eq!(
            scene.entrance(start, Duration::from_millis(duration)),
            expected
        );
        assert_eq!(scene.next_frame().is_some(), expected < 1.);
    }
}
