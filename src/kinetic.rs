use std::time::{Duration, Instant};

/// Touch scroll parameters in logical pixels and seconds. Pointer tracking is
/// always 1:1. These values apply only after the finger leaves the surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollPhysics {
    /// Signed percentage applied to the speed curve: +30 boosts by 30%,
    /// -50 halves it. Values at or below -100 stop inertia, never reverse it.
    pub slide_strong_factor: f32,
    /// Hard speed limit, in logical pixels per second.
    pub max_velocity: f32,
    /// Exponential decay rate, in inverse seconds. Larger values stop sooner.
    /// A flight always stops within three seconds, including at tiny decay rates.
    pub friction: f32,
}
impl Default for ScrollPhysics {
    fn default() -> Self {
        Self {
            slide_strong_factor: 30.,
            max_velocity: 6000.,
            friction: 5.2,
        }
    }
}
impl ScrollPhysics {
    fn launch(self, v: f32) -> f32 {
        if !v.is_finite()
            || v.abs() < 80.
            || !self.max_velocity.is_finite()
            || self.max_velocity <= 0.
            || !self.friction.is_finite()
            || self.friction <= 0.
            || !self.slide_strong_factor.is_finite()
        {
            return 0.;
        }
        let speed = v.abs().min(self.max_velocity);
        let gain = (1. + self.slide_strong_factor / 100.).max(0.)
            * (0.5 * speed / self.max_velocity).exp();
        (speed * gain).min(self.max_velocity).copysign(v)
    }
}

#[derive(Clone, Copy)]
struct Flight {
    frame: Instant,
    deadline: Instant,
    friction: f32,
}

/// Input time comes from the platform; animation time comes from the frame clock.
/// Keeping the two clocks separate avoids spikes when Android batches events.
pub(crate) struct Kinetic<A> {
    sample: Option<(Duration, f32)>,
    target: Option<A>,
    velocity: f32,
    flight: Option<Flight>,
}
impl<A> Default for Kinetic<A> {
    fn default() -> Self {
        Self {
            sample: None,
            target: None,
            velocity: 0.,
            flight: None,
        }
    }
}
impl<A: Copy + Eq> Kinetic<A> {
    /// A pointer is down, and nothing glides any more. Gives what glided, if that is `under` it, and which way it went.
    pub fn begin(
        &mut self,
        at: Duration,
        position: f32,
        under: impl IntoIterator<Item = A>,
    ) -> Option<(A, f32)> {
        let interrupt = self
            .target
            .filter(|target| self.flying() && under.into_iter().any(|one| one == *target))
            .map(|target| (target, self.velocity.signum()));
        *self = Self {
            sample: Some((at, position)),
            ..Self::default()
        };
        interrupt
    }
    pub fn moved(&mut self, at: Duration, position: f32, target: A) {
        let Some((previous, from)) = self.sample else {
            return;
        };
        let dt = at.saturating_sub(previous).as_secs_f32();
        if dt < 0.003 {
            return;
        }
        let speed = (from - position) / dt;
        self.velocity = if dt > 0.1 || self.velocity * speed <= 0. {
            speed
        } else {
            self.velocity + (speed - self.velocity) * (-(-dt / 0.032).exp_m1())
        };
        self.sample = Some((at, position));
        self.target = Some(target);
    }
    pub fn lift(
        &mut self,
        at: Duration,
        now: Instant,
        physics: impl FnOnce(A) -> Option<ScrollPhysics>,
    ) -> bool {
        let Some((last, _)) = self.sample.take() else {
            return false;
        };
        let Some(settings) = self.target.and_then(physics) else {
            return false;
        };
        let delay = at.saturating_sub(last).as_secs_f32();
        if delay >= 0.080 {
            return false;
        }
        self.velocity = settings.launch(self.velocity * (-(delay - 0.016).max(0.) / 0.035).exp());
        if self.velocity.abs() < 15. {
            return false;
        }
        self.flight = Some(Flight {
            frame: now,
            deadline: now + Duration::from_secs(3),
            friction: settings.friction,
        });
        true
    }
    pub fn retain_target(&mut self, live: impl FnOnce(A) -> bool) {
        if (self.sample.is_some() || self.flying())
            && self.target.is_some_and(|target| !live(target))
        {
            *self = Self::default();
        }
    }
    pub fn flying(&self) -> bool {
        self.flight.is_some()
    }
    pub fn step(&mut self, now: Instant, mut scroll: impl FnMut(A, f32) -> bool) {
        let (Some(mut flight), Some(target)) = (self.flight, self.target) else {
            return;
        };
        let dt = now.saturating_duration_since(flight.frame).as_secs_f32();
        let friction = flight.friction;
        if dt <= 0. {
            return;
        }
        if dt > 0.25 || now >= flight.deadline {
            self.flight = None;
            return;
        }
        // Exact integral of v(t) = v0 exp(-friction t), not velocity per frame.
        let decay = -(-friction * dt).exp_m1();
        let distance = self.velocity * decay / friction;
        self.velocity *= 1. - decay;
        flight.frame = now;
        self.flight = (scroll(target, distance) && self.velocity.abs() >= 15.).then_some(flight);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_strength_can_stop_but_never_reverse_a_gesture() {
        let speed = |v, factor| {
            ScrollPhysics {
                slide_strong_factor: factor,
                ..Default::default()
            }
            .launch(v)
        };
        for v in [100., -100., 550., -550.] {
            let neutral = speed(v, 0.);
            assert_eq!(speed(v, -50.), neutral * 0.5);
            assert!((speed(v, 30.) - neutral * 1.30).abs() < 0.001);
            assert_eq!(speed(v, -100.), 0.);
            assert_eq!(speed(v, -1000.), 0.);
            assert_eq!(speed(v, f32::MAX), 6000_f32.copysign(v));
            assert_eq!(speed(v, f32::NAN), 0.);
        }
    }
    #[test]
    fn billion_percent_gain_cannot_create_a_perpetual_scroll() {
        let now = Instant::now();
        for friction in [5.2, f32::MIN_POSITIVE] {
            let mut k = Kinetic::default();
            k.begin(Duration::ZERO, 10., Some(1));
            k.moved(Duration::from_millis(10), 9., 1);
            let settings = ScrollPhysics {
                slide_strong_factor: 1_000_000_000.,
                friction,
                ..Default::default()
            };
            assert!(k.lift(Duration::from_millis(11), now, |_| Some(settings)));
            assert_eq!(k.velocity, 6000.);
            let mut last = 0;
            for i in 1..=310 {
                k.step(now + Duration::from_millis(i * 10), |_, d| {
                    assert!(d.is_finite() && (0.0..=60.01).contains(&d));
                    last = i;
                    true
                });
            }
            assert!(!k.flying());
            if friction > 1. {
                assert!((114..=117).contains(&last));
            } else {
                assert_eq!(last, 299);
            }
        }
    }
    fn flick(now: Instant, speed: f32) -> Kinetic<u8> {
        let mut k = Kinetic::default();
        k.begin(Duration::ZERO, 100., Some(7));
        for i in 1..=6 {
            k.moved(
                Duration::from_millis(i * 10),
                100. - speed * i as f32 * 0.01,
                7,
            );
        }
        assert!(k.lift(Duration::from_millis(64), now, |_| Some(
            ScrollPhysics::default()
        )));
        k
    }
    #[test]
    fn idle_momentum_does_not_query_scroll_regions() {
        let now = Instant::now();
        let at = Duration::from_millis(16);
        let mut declined = Kinetic::default();
        declined.begin(Duration::ZERO, 10., Some(7));
        declined.moved(at, 30., 7);
        assert!(!declined.lift(at, now, |_| None));
        declined.retain_target(|_| panic!("a declined lift has no live target"));

        let mut stopped = flick(now, 1000.);
        stopped.step(now + at, |_, _| false);
        assert!(!stopped.flying());
        stopped.retain_target(|_| panic!("a finished flight has no live target"));
    }

    #[test]
    fn stronger_flicks_coast_farther_but_are_bounded_and_frame_rate_independent() {
        let now = Instant::now();
        let distance = |speed, frames| {
            let mut k = flick(now, speed);
            let mut total = 0.;
            let mut prev = f32::MAX;
            for i in 1..=frames {
                k.step(
                    now + Duration::from_secs_f32(i as f32 / frames as f32 * 0.5),
                    |target, d| {
                        assert_eq!(target, 7);
                        assert!(d.abs() < prev);
                        prev = d.abs();
                        total += d;
                        true
                    },
                );
            }
            total
        };
        let normal = distance(1000., 30);
        assert!((normal - distance(1000., 60)).abs() < 0.01);
        assert!(distance(2000., 60) > 2. * normal);
        assert!((distance(1000., 30) + distance(-1000., 30)).abs() < 0.01);
        assert_eq!(distance(9000., 60), distance(100000., 60));
        assert_eq!(
            flick(now, 9000.).velocity,
            ScrollPhysics::default().max_velocity
        );
    }
    #[test]
    fn touch_edge_long_pause_and_opt_out_stop_motion() {
        let now = Instant::now();
        let mut k = flick(now, 840.);
        k.step(now + Duration::from_millis(8), |_, _| false);
        assert!(!k.flying());
        let mut k = flick(now, 900.);
        assert_eq!(k.begin(Duration::ZERO, 0., Some(7)), Some((7, 1.)));
        assert!(!k.flying());
        k.moved(Duration::from_millis(20), 50., 7);
        assert!(!k.lift(
            Duration::from_millis(120),
            now,
            |_| Some(Default::default())
        ));
        k.begin(Duration::ZERO, 0., Some(7));
        k.moved(Duration::from_millis(20), 50., 7);
        assert!(!k.lift(Duration::from_millis(20), now, |_| None));
        let mut k = flick(now, 3000.);
        for i in 1..=200 {
            k.step(now + Duration::from_millis(i * 10), |_, _| true);
        }
        assert!(!k.flying());
    }
}
