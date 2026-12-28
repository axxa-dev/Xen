#![cfg(not(target_os = "android"))]

use std::time::Duration;
use xen::{
    DragPhase, Event, Gestures, Headless, Pointer, Rect, Render, Scene, Scroll, ScrollAxis,
    ScrollPhysics,
};

const PAGE: u8 = 1;
const INNER: u8 = 2;
const STRIP: u8 = 3;
const BUTTON: u8 = 4;
const FINGER: Pointer = Pointer::Touch(1);

#[derive(Default)]
struct Probe {
    gestures: Gestures,
    nested: bool,
    shield: bool,
    no_page: bool,
    no_strip: bool,
    capture: bool,
    coast: bool,
    /// How far a coasting strip and page have gone. Their contents go with them.
    gone: (f32, f32),
    events: Vec<(u8, Event)>,
}

impl Render for Probe {
    type Action = u8;
    fn render(&mut self, s: &mut Scene<u8>, view: Rect) -> Option<Duration> {
        if !self.no_page {
            s.on_scroll(view, PAGE);
        }
        for at in 0..if self.coast { 5 } else { 1 } {
            let band = view.band(20. + 60. * at as f32 - self.gone.1, 60.);
            if self.shield {
                s.inert(band, |_| {});
            }
            if !self.no_strip {
                s.on_scroll_axis(band, STRIP, ScrollAxis::Horizontal);
            }
            if self.nested {
                s.on_scroll(band, INNER);
            }
            s.control(band.at(-self.gone.0, 0., band.w, band.h), BUTTON);
        }
        None
    }
    fn event(&mut self, id: u8, e: Event) -> bool {
        if let Event::Drag(drag) = e
            && drag.phase == DragPhase::Start
            && !self.capture
        {
            return false;
        }
        if let Event::Scroll(Scroll::Pixels(by)) = e
            && self.coast
        {
            match id {
                STRIP => self.gone.0 += by,
                _ => self.gone.1 += by,
            }
        }
        self.events.push((id, e));
        true
    }
    fn gestures(&self) -> Gestures {
        self.gestures
    }
    fn scroll_physics(&self, _: u8) -> Option<ScrollPhysics> {
        self.coast.then(ScrollPhysics::default)
    }
}
fn host(app: Probe) -> Headless<Probe> {
    let mut h = Headless::new(app, 240, 180);
    h.frame();
    h
}
fn pixels(id: u8, distance: f32) -> (u8, Event) {
    (id, Event::Scroll(Scroll::Pixels(distance)))
}

#[test]
fn a_diagonal_uses_the_press_measure_then_stays_locked_outside_the_original_band() {
    for (ratio, first, turn, second) in [
        (1., pixels(STRIP, 22.), (80., 160.), pixels(STRIP, 10.)),
        (2., pixels(PAGE, 12.), (0., 18.), pixels(PAGE, 10.)),
        (1.5, pixels(PAGE, 12.), (0., 18.), pixels(PAGE, 10.)),
        (
            f32::NAN,
            pixels(STRIP, 22.),
            (80., 160.),
            pixels(STRIP, 10.),
        ),
    ] {
        let mut h = host(Probe {
            gestures: Gestures::default().scroll_ratio(ratio),
            ..Default::default()
        });
        h.press(FINGER, 120., 48.);
        h.move_to(FINGER, 119., 41.);
        assert!(h.app().events.is_empty());
        // A setting changed before the gesture crosses slop applies to the next press.
        h.app_mut().gestures =
            Gestures::default().scroll_ratio(if first.0 == PAGE { 1. } else { 2. });
        h.move_to(FINGER, 90., 28.);
        h.frame();
        h.move_to(FINGER, turn.0, turn.1);
        h.release(FINGER, turn.0, turn.1);
        assert_eq!(h.app().events, [first, second]);
        h.app_mut().events.clear();
        assert!(h.wheel_by(120., 48., (30., 20.), true));
        assert_eq!(
            h.app().events,
            [if first.0 == PAGE {
                pixels(STRIP, 30.)
            } else {
                pixels(PAGE, 20.)
            }]
        );
    }
}

#[test]
fn innermost_of_the_matching_axis_wins_even_under_a_vertical_child() {
    let mut h = host(Probe {
        nested: true,
        ..Default::default()
    });
    assert_eq!(
        h.scene().scroll_targets_at(20., 40.).collect::<Vec<_>>(),
        [
            (INNER, ScrollAxis::Vertical),
            (STRIP, ScrollAxis::Horizontal),
            (PAGE, ScrollAxis::Vertical)
        ]
    );
    h.press(FINGER, 20., 40.);
    h.move_to(FINGER, 21., 64.);
    h.release(FINGER, 21., 64.);
    h.press(FINGER, 20., 40.);
    h.move_to(FINGER, 44., 41.);
    h.release(FINGER, 44., 41.);
    h.wheel_by(20., 40., (0.5, -4.), true);
    h.wheel_by(20., 40., (-6., 1.), true);
    assert_eq!(
        h.app().events,
        [
            pixels(INNER, -16.),
            pixels(STRIP, -16.),
            pixels(INNER, -4.),
            pixels(STRIP, -6.)
        ]
    );
}

#[test]
fn no_vertical_candidate_means_no_vertical_drag_but_preserves_the_wheel_fallback() {
    for shield in [false, true] {
        let mut h = host(Probe {
            shield,
            no_page: !shield,
            ..Default::default()
        });
        h.press(FINGER, 20., 40.);
        h.move_to(FINGER, 22., 90.);
        h.move_to(FINGER, 180., 90.);
        h.release(FINGER, 180., 90.);
        assert!(h.app().events.is_empty());
        h.wheel(20., 40., Scroll::Lines(2.));
        h.wheel_by(20., 40., (1., 5.), true);
        assert_eq!(
            h.app().events,
            [(STRIP, Event::Scroll(Scroll::Lines(2.))), pixels(STRIP, 1.)]
        );
    }
}

#[test]
fn velocity_uses_the_locked_coordinate_from_the_first_sample_and_a_touch_arrests_it() {
    for (origin, at, target) in [
        ((10., 60.), (11., 30.), PAGE),
        ((130., 40.), (100., 39.), STRIP),
    ] {
        let mut h = host(Probe {
            coast: true,
            ..Default::default()
        });
        h.press(FINGER, origin.0, origin.1);
        h.advance(Duration::from_millis(12));
        h.move_to(FINGER, at.0, at.1);
        h.release(FINGER, at.0, at.1);
        h.frame();
        assert_eq!(h.app().events, [pixels(target, 22.)]);
        h.advance(Duration::from_millis(16));
        h.frame();
        assert!(
            matches!(h.app().events.as_slice(), [_,(id,Event::Scroll(Scroll::Pixels(n)))] if *id==target && *n>0.)
        );
        h.app_mut().events.clear();
        h.press(FINGER, 10., 40.);
        h.release(FINGER, 10., 40.);
        h.advance(Duration::from_millis(20));
        h.frame();
        assert!(
            h.app()
                .events
                .iter()
                .all(|(id, e)| *id == target && matches!(e, Event::Scroll(_))),
            "stopping the page through the strip must not press the button: {:?}",
            h.app().events
        );
        h.app_mut().events.clear();
        h.advance(Duration::from_millis(20));
        h.frame();
        assert!(h.app().events.is_empty(), "the page did not stop");
    }
}

#[test]
fn capture_has_first_refusal_and_a_stationary_press_still_belongs_to_the_child() {
    let mut h = host(Probe::default());
    h.press(FINGER, 30., 40.);
    h.move_to(FINGER, 30., 48.);
    h.release(FINGER, 30., 48.);
    assert_eq!(h.app().events, [(BUTTON, Event::Press)]);
    h.app_mut().capture = true;
    h.app_mut().events.clear();
    h.press(FINGER, 30., 40.);
    h.move_to(FINGER, 35., 130.);
    h.release(FINGER, 35., 130.);
    let phases: Vec<_> = h
        .app()
        .events
        .iter()
        .map(|(id, e)| match e {
            Event::Drag(d) if *id == BUTTON => d.phase,
            _ => panic!("a captured drag leaked {e:?}"),
        })
        .collect();
    assert_eq!(phases, [DragPhase::Start, DragPhase::Move, DragPhase::End]);
}

#[test]
fn swipe_has_its_own_ratio_and_does_not_scroll_a_vertical_page_sideways() {
    for (ratio, expected) in [
        (1.5, true),
        (2., false),
        (0., false),
        (f32::INFINITY, false),
    ] {
        let mut h = host(Probe {
            no_strip: true,
            gestures: Gestures::default().swipe_ratio(ratio),
            ..Default::default()
        });
        h.press(FINGER, 10., 30.);
        h.move_to(FINGER, 90., 70.);
        h.release(FINGER, 90., 70.);
        if expected {
            assert_eq!(h.app().events, [(PAGE, Event::Swipe { dx: 80. })]);
        } else {
            assert!(h.app().events.is_empty());
        }
    }
}

#[test]
fn a_disappearing_locked_child_does_not_transfer_its_contact_to_the_page() {
    let mut h = host(Probe {
        nested: true,
        coast: true,
        ..Default::default()
    });
    h.press(FINGER, 60., 60.);
    h.advance(Duration::from_millis(12));
    h.move_to(FINGER, 59., 30.);
    h.app_mut().nested = false;
    h.frame();
    h.move_to(FINGER, 180., 10.);
    h.release(FINGER, 180., 10.);
    h.advance(Duration::from_millis(16));
    h.frame();
    assert_eq!(h.app().events, [pixels(INNER, 22.)]);
    assert_eq!(h.scene().next_frame(), None);
}
