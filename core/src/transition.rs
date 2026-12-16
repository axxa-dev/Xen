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
