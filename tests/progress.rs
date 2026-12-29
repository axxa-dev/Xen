#![cfg(not(target_os = "android"))]

use std::time::Duration;
use xen::{Headless, Progress, Rect, Render, Scene};

struct Motion {
    progress: Progress,
    goal: bool,
    duration: Duration,
    interval: Option<Duration>,
    value: f32,
}

impl Render for Motion {
    type Action = ();
    fn render(&mut self, s: &mut Scene<()>, view: Rect) -> Option<Duration> {
        self.value = self
            .progress
            .update(s, self.goal, self.duration, self.interval);
        s.quad(view.at(0., 0., view.w * self.value, view.h), 0., 0xffffff);
        None
    }
}

#[test]
fn a_reversal_samples_the_clock_even_when_no_frame_preceded_it() {
    let ms = Duration::from_millis;
    let mut h = Headless::new(
        Motion {
            progress: Progress::new(false),
            goal: true,
            duration: ms(200),
            interval: Some(ms(16)),
            value: 0.,
        },
        100,
        10,
    );
    assert_eq!(h.frame(), Some(ms(16)));
    assert_eq!(h.app().value, 0.);
    h.advance(ms(75));
    h.app_mut().goal = false;
    h.frame();
    assert_eq!(h.app().value, 0.375);
    h.frame();
    assert_eq!(h.app().value, 0.375);
    h.advance(ms(65));
    h.frame();
    assert_eq!(h.scene().next_frame(), Some(ms(10)));
    assert_eq!(h.app().value, 0.05);
    h.advance(ms(10));
    assert_eq!(h.frame(), None);
    assert_eq!(h.app().value, 0.);
    h.app_mut().goal = true;
    h.app_mut().interval = None;
    assert_eq!(h.frame(), None);
    h.advance(ms(100));
    h.app_mut().duration = ms(400);
    h.frame();
    assert_eq!(h.app().value, 0.5);
    assert_eq!(h.pixels()[49] & 0xffffff, 0xffffff);
    assert_eq!(h.pixels()[50] & 0xffffff, 0);
    h.advance(ms(1000));
    h.app_mut().interval = Some(ms(40));
    assert_eq!(h.frame(), None);
    assert_eq!(h.app().value, 1.);
    h.app_mut().goal = false;
    h.frame();
    h.advance(ms(120));
    h.app_mut().duration = Duration::ZERO;
    assert_eq!(h.frame(), None);
    assert_eq!(h.app().value, 0.);
}

#[test]
fn the_first_target_can_reverse_a_full_initial_value() {
    let ms = Duration::from_millis;
    let mut h = Headless::new(
        Motion {
            progress: Progress::new(true),
            goal: false,
            duration: ms(200),
            interval: Some(ms(20)),
            value: 0.,
        },
        100,
        10,
    );
    assert_eq!(h.frame(), Some(ms(20)));
    assert_eq!(h.app().value, 1.);
    h.advance(ms(50));
    h.frame();
    assert_eq!(h.app().value, 0.75);
    h.advance(ms(150));
    assert_eq!(h.frame(), None);
    assert_eq!(h.app().value, 0.);
}

fn clock() -> Headless<Motion> {
    let mut host = Headless::new(
        Motion {
            progress: Progress::default(),
            goal: false,
            duration: Duration::ZERO,
            interval: None,
            value: 0.,
        },
        1,
        1,
    );
    host.frame();
    host
}

#[test]
fn explicit_samples_can_carry_a_late_frame_across_a_landing() {
    let mut host = clock();
    let start = host.scene().now();
    let full = Duration::from_millis(100);
    host.advance(Duration::from_millis(125));
    host.frame();
    let late = host.scene().now();
    let mut p = Progress::default();
    let (_, left) = p.advance(start, true, full);
    assert_eq!(p.advance(late, true, full), (1., Duration::ZERO));
    let mut next = Progress::default();
    next.advance(start + left, true, full);
    assert_eq!(
        next.advance(late, true, full),
        (0.25, Duration::from_millis(75))
    );
}

#[test]
fn reversal_at_landing_takes_the_whole_distance_and_zero_cancels_it() {
    let mut host = clock();
    let now = host.scene().now();
    let full = Duration::from_millis(80);
    let mut p = Progress::default();
    p.advance(now, true, full);
    host.advance(full);
    host.frame();
    assert_eq!(p.advance(host.scene().now(), false, full), (1., full));
    host.advance(full / 2);
    host.frame();
    assert_eq!(p.advance(host.scene().now(), false, full), (0.5, full / 2));
    assert_eq!(
        p.advance(host.scene().now(), true, Duration::ZERO),
        (1., Duration::ZERO)
    );
    host.advance(full / 2);
    host.frame();
    assert_eq!(
        p.advance(host.scene().now(), true, full),
        (1., Duration::ZERO)
    );
}
