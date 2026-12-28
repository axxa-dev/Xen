#![cfg(not(target_os = "android"))]

use std::time::Duration;
use xen::{
    Drag, DragOffer, DragPhase, Event, Gestures, Headless, Pointer, Rect, Render, Scene, Scroll,
    ScrollAxis,
};

const CONTROL: u8 = 1;
const PARENT: u8 = 2;

struct Probe {
    events: Vec<(u8, Event)>,
    offer: DragOffer,
    accept: bool,
    show: bool,
    axis: ScrollAxis,
    gestures: Gestures,
}
impl Render for Probe {
    type Action = u8;
    fn gestures(&self) -> Gestures {
        self.gestures
    }
    fn ui_scale(&self, _: f32, _: f32) -> f32 {
        2.
    }
    fn render(&mut self, s: &mut Scene<u8>, r: Rect) -> Option<Duration> {
        s.on_scroll_axis(r, PARENT, self.axis);
        if self.show {
            s.clip(r.at(10., 10., 90., 40.), |s| {
                s.control_with_drag(r, CONTROL, self.offer)
            });
        }
        None
    }
    fn event(&mut self, id: u8, e: Event) -> bool {
        self.events.push((id, e));
        id == PARENT || self.accept
    }
}
fn host(axis: ScrollAxis) -> Headless<Probe> {
    let mut h = Headless::new(
        Probe {
            events: vec![],
            offer: DragOffer::Axis(axis),
            accept: true,
            show: true,
            axis,
            gestures: Gestures::default(),
        },
        400,
        200,
    );
    h.frame();
    h
}
fn drag(event: (u8, Event)) -> Drag {
    let (CONTROL, Event::Drag(d)) = event else {
        panic!("expected a drag, got {event:?}")
    };
    d
}

#[test]
fn deferred_start_retains_the_original_bounds_position_and_time_then_delivers_the_crossing_update()
{
    for pointer in [Pointer::Mouse, Pointer::Touch(7), Pointer::Pen] {
        let mut h = host(ScrollAxis::Horizontal);
        h.press(pointer, 30., 25.);
        h.advance(Duration::from_millis(12));
        h.move_to(pointer, 38., 25.);
        assert!(h.app().events.is_empty());
        h.advance(Duration::from_millis(9));
        h.move_to(pointer, 53., 25.);
        assert_eq!(h.app().events.len(), 2);
        let start = drag(h.app().events[0]);
        let moved = drag(h.app().events[1]);
        assert_eq!(start.phase, DragPhase::Start);
        assert_eq!(start.pointer, pointer);
        assert_eq!(start.bounds, Rect::new(20., 20., 180., 80.));
        assert_eq!(start.point, (60., 50.));
        assert_eq!(moved.phase, DragPhase::Move);
        assert_eq!(moved.point, (106., 50.));
        assert_eq!(moved.time - start.time, Duration::from_millis(21));
        h.release(pointer, 130., 90.);
        assert_eq!(h.app().events.len(), 3);
        let end = drag(h.app().events[2]);
        assert_eq!(end.phase, DragPhase::End);
        assert_eq!(end.point, (260., 180.));
        assert_eq!(end.bounds, start.bounds);
    }
}
#[test]
fn a_declined_offer_preserves_the_original_first_scroll_delta_and_is_never_reoffered() {
    let mut h = host(ScrollAxis::Vertical);
    h.app_mut().accept = false;
    let p = Pointer::Mouse;
    h.press(p, 20., 40.);
    h.move_to(p, 20., 36.);
    h.move_to(p, 20., 18.);
    h.move_to(p, 85., 12.);
    h.release(p, 85., 12.);
    assert_eq!(drag(h.app().events[0]).phase, DragPhase::Start);
    assert_eq!(
        h.app().events[1..],
        [
            (PARENT, Event::Scroll(Scroll::Pixels(14.))),
            (PARENT, Event::Scroll(Scroll::Pixels(6.)))
        ]
    );
}
#[test]
fn capture_on_release_is_exclusive_with_swipe_and_an_unmoved_contact_is_only_a_press() {
    let mut h = host(ScrollAxis::Horizontal);
    let p = Pointer::Touch(1);
    h.press(p, 30., 22.);
    h.release(p, 30., 22.);
    assert_eq!(h.app().events, [(CONTROL, Event::Press)]);
    h.app_mut().events.clear();
    h.press(p, 30., 22.);
    h.release(p, 120., 22.);
    let phases: Vec<_> = h
        .app()
        .events
        .iter()
        .copied()
        .map(|e| drag(e).phase)
        .collect();
    assert_eq!(phases, [DragPhase::Start, DragPhase::End]);
}
#[test]
fn disappearance_before_or_after_capture_has_distinct_cancellation_rules() {
    let p = Pointer::Mouse;
    for captured in [false, true] {
        let mut h = host(ScrollAxis::Horizontal);
        h.press(p, 30., 25.);
        if captured {
            h.move_to(p, 45., 25.);
        }
        h.app_mut().show = false;
        h.frame();
        h.move_to(p, 70., 25.);
        h.release(p, 70., 25.);
        if captured {
            let phases: Vec<_> = h
                .app()
                .events
                .iter()
                .copied()
                .map(|e| drag(e).phase)
                .collect();
            assert_eq!(
                phases,
                [DragPhase::Start, DragPhase::Move, DragPhase::Cancel]
            );
        } else {
            assert_eq!(
                h.app().events,
                [(PARENT, Event::Scroll(Scroll::Pixels(-32.)))]
            );
        }
    }
}
#[test]
fn axis_and_priority_are_frozen_at_press_and_regular_controls_still_get_immediate_capture() {
    let mut h = host(ScrollAxis::Horizontal);
    let p = Pointer::Mouse;
    h.app_mut().offer = DragOffer::Unclaimed(ScrollAxis::Horizontal);
    h.frame();
    h.press(p, 40., 20.);
    h.app_mut().offer = DragOffer::Axis(ScrollAxis::Horizontal);
    h.frame();
    h.move_to(p, 20., 20.);
    h.release(p, 20., 20.);
    assert_eq!(
        h.app().events,
        [(PARENT, Event::Scroll(Scroll::Pixels(12.)))]
    );
    h.app_mut().events.clear();
    h.app_mut().offer = DragOffer::Any;
    h.frame();
    h.press(p, 40., 20.);
    assert_eq!(drag(h.app().events[0]).phase, DragPhase::Start);
    h.focus(false);
    assert_eq!(drag(h.app().events[1]).phase, DragPhase::Cancel);
}

#[test]
fn a_deferred_target_respects_the_original_rounded_clip_and_transformed_bounds() {
    struct Panel {
        scale: f32,
        events: Vec<Drag>,
    }
    impl Render for Panel {
        type Action = ();
        fn render(&mut self, s: &mut Scene<()>, _: Rect) -> Option<Duration> {
            let r = Rect::new(0., 0., 100., 80.);
            s.scale_about((0., 0.), self.scale, |s| {
                s.clip_rounded(r, 18., |s| {
                    s.hit_with_drag(r, (), DragOffer::Axis(ScrollAxis::Horizontal));
                })
            });
            None
        }
        fn event(&mut self, _: (), e: Event) -> bool {
            if let Event::Drag(d) = e {
                self.events.push(d);
                true
            } else {
                false
            }
        }
    }
    let mut h = Headless::new(
        Panel {
            scale: 2.,
            events: Vec::new(),
        },
        240,
        180,
    );
    h.frame();
    assert_eq!(h.scene().target_with_drag(2., 2.), None);
    let projected = Rect::new(0., 0., 200., 160.);
    assert_eq!(
        h.scene().target_with_drag(60., 40.),
        Some(((), projected, DragOffer::Axis(ScrollAxis::Horizontal)))
    );
    h.press(Pointer::Mouse, 60., 40.);
    h.app_mut().scale = 1.;
    h.frame();
    h.move_to(Pointer::Mouse, 105., 40.);
    h.release(Pointer::Mouse, 130., 40.);
    assert_eq!(h.app().events.len(), 3);
    assert!(h.app().events.iter().all(|d| d.bounds == projected));
    assert_eq!(h.app().events[0].point, (60., 40.));
    assert_eq!(h.app().events[2].point, (130., 40.));
}
