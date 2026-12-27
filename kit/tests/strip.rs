#![cfg(not(target_os = "android"))]

use std::time::Duration;
use xen::{
    DragPhase, Element, Event, Headless, ListState, Pointer, Rect, Render, Scene, Scroll,
    ScrollAxis, ScrollPhysics,
};
use xen_kit::{Strip, StripState};

struct Bar {
    state: StripState,
    page: ListState,
    widths: [f32; 4],
    selected: Option<usize>,
    painted: Vec<(usize, Rect)>,
    presses: Vec<usize>,
    capture: bool,
    visible: bool,
    zoom: f32,
}

impl Render for Bar {
    type Action = usize;
    fn ui_scale(&self, _: f32, _: f32) -> f32 {
        self.zoom
    }
    fn scroll_physics(&self, _: usize) -> Option<ScrollPhysics> {
        Some(ScrollPhysics::default())
    }
    fn render(&mut self, s: &mut Scene<usize>, r: Rect) -> Option<Duration> {
        self.painted.clear();
        self.page.content(s, r, 460., 12., 9, |s, body| {
            if self.visible {
                Strip::new(8, &mut self.state, &self.widths, 5., 12.)
                    .named("Controls")
                    .selected(self.selected)
                    .item(|s, item| {
                        self.painted.push((item.index, item.bounds));
                        if item.selected {
                            s.quad(item.bounds, 0., 0xff00ff);
                        }
                        s.control(item.bounds, item.index);
                    })
                    .paint(s, body.band(200., 24.));
            }
        });
        None
    }
    fn event(&mut self, id: usize, e: Event) -> bool {
        if let (9, Event::Scroll(by)) = (id, e) {
            return self.page.scroll(by);
        }
        if id == 8 {
            return Strip::scrolled(&e, &mut self.state);
        }
        match e {
            Event::Press => {
                self.presses.push(id);
                true
            }
            Event::Drag(d) if d.phase == DragPhase::Start => self.capture,
            _ => false,
        }
    }
}

fn bar(selected: Option<usize>) -> Headless<Bar> {
    let mut page = ListState::default();
    page.fit(60., 460., 12.);
    page.scroll_to(200.);
    let mut h = Headless::new(
        Bar {
            page,
            state: StripState::default(),
            widths: [45., 80., 40., 130.],
            selected,
            painted: vec![],
            presses: vec![],
            capture: false,
            visible: true,
            zoom: 1.,
        },
        100,
        60,
    );
    h.frame();
    h
}
fn offset(h: &Headless<Bar>) -> f32 {
    h.app().state.range().offset()
}

#[test]
fn a_changed_selection_or_span_reveals_once_and_preserves_partial_bounds() {
    let mut h = bar(Some(2));
    assert_eq!(offset(&h), 75.);
    assert_eq!(h.find(xen::Role::List, "Controls").unwrap().target, Some(8));
    let chosen: Vec<_> = h
        .scene()
        .described()
        .iter()
        .filter(|d| d.role == xen::Role::ListItem)
        .map(|d| d.value)
        .collect();
    assert_eq!(
        chosen,
        [xen::Value::Selected(false), xen::Value::Selected(true)]
    );
    let pixels = h.pixels();
    assert_eq!(pixels[60] & 0xffffff, 0xff00ff);
    assert_ne!(pixels[54] & 0xffffff, 0xff00ff);
    assert_eq!(
        h.app().painted,
        [
            (1, Rect::new(-25., 0., 80., 24.)),
            (2, Rect::new(60., 0., 40., 24.))
        ]
    );
    assert_eq!(
        h.scene().target_with_bounds(0., 5.),
        Some((1, Rect::new(0., 0., 55., 24.)))
    );
    h.wheel(4., 4., Scroll::Home);
    h.frame();
    h.frame();
    assert_eq!(offset(&h), 0.);
    h.resize(80, 60);
    h.frame();
    assert_eq!(offset(&h), 95.);
    h.app_mut().selected = Some(3);
    h.frame();
    assert_eq!(offset(&h), 180.);
    h.app_mut().widths.swap(0, 3);
    h.frame();
    assert_eq!(offset(&h), 230.);
    h.app_mut().selected = Some(0);
    h.frame();
    assert_eq!(offset(&h), 0.);
    h.resize(400, 60);
    h.frame();
    assert_eq!(
        h.scene().scroll_target_with_axis(5., 5.),
        Some((9, ScrollAxis::Vertical))
    );
}

#[test]
fn the_wheel_projects_once_and_drag_over_a_control_does_not_press_or_swipe_twice() {
    let mut h = bar(None);
    assert_eq!(
        h.scene().scroll_target_with_axis(4., 4.),
        Some((8, ScrollAxis::Horizontal))
    );
    h.click(20., 10.);
    assert_eq!(h.app().presses, [0]);
    assert!(h.wheel_by(10., 10., (2., 1.), false));
    h.frame();
    assert_eq!(offset(&h), 24.);
    assert!(h.wheel_by(10., 10., (6., 0.), true));
    h.frame();
    assert_eq!(offset(&h), 30.);
    h.press(Pointer::Mouse, 90., 10.);
    h.move_to(Pointer::Mouse, 10., 11.);
    assert_eq!(offset(&h), 102.);
    h.release(Pointer::Mouse, 10., 11.);
    h.frame();
    assert_eq!(offset(&h), 102.);
    assert_eq!(h.app().presses, [0]);
    h.app_mut().capture = true;
    h.press(Pointer::Mouse, 10., 10.);
    h.move_to(Pointer::Mouse, 90., 10.);
    h.release(Pointer::Mouse, 90., 10.);
    h.frame();
    assert_eq!(offset(&h), 102.);
    h.app_mut().capture = false;
    h.press(Pointer::Mouse, 10., 10.);
    h.app_mut().visible = false;
    h.frame();
    h.move_to(Pointer::Mouse, 90., 10.);
    h.release(Pointer::Mouse, 90., 10.);
    assert_eq!(offset(&h), 102.);
}

#[test]
fn touch_velocity_uses_horizontal_travel_and_stops_when_the_strip_disappears() {
    let mut h = bar(None);
    h.app_mut().zoom = 1.5;
    h.resize(150, 90);
    h.frame();
    let touch = Pointer::Touch(7);
    h.press(touch, 88., 10.);
    h.advance(Duration::from_millis(12));
    h.move_to(touch, 48., 10.);
    assert_eq!(offset(&h), 32.);
    h.release(touch, 48., 10.);
    h.frame();
    let before = offset(&h);
    h.advance(Duration::from_millis(16));
    h.frame();
    assert!(offset(&h) > before);
    h.app_mut().visible = false;
    h.frame();
    let stopped = offset(&h);
    h.advance(Duration::from_millis(16));
    h.frame();
    assert_eq!(offset(&h), stopped);
    assert_eq!(h.scene().next_frame(), None);
    assert!(h.app().presses.is_empty());
}

#[test]
fn a_release_only_swipe_moves_the_strip_but_not_its_child() {
    let mut h = bar(None);
    let touch = Pointer::Touch(4);
    h.press(touch, 88., 10.);
    h.release(touch, 12., 10.);
    h.frame();
    assert_eq!(offset(&h), 76.);
    assert!(h.app().presses.is_empty());
    assert_eq!(h.scene().target(10., 10.), Some(1));
}

#[test]
fn the_page_and_strip_split_travel_at_both_ends_and_in_the_middle() {
    // At each edge test both inward travel and an outward attempt. A
    // clamped horizontal gesture must not leak its small drift to the page.
    for start in [0., 105., 210.] {
        for touch in [false, true] {
            for axis in [ScrollAxis::Vertical, ScrollAxis::Horizontal] {
                for along in [1., -1.] {
                    let mut h = bar(None);
                    if start != 0. {
                        assert!(h.wheel_by(20., 10., (start, 0.), true));
                        h.frame();
                    }
                    assert_eq!(offset(&h), start);
                    let horizontal = axis == ScrollAxis::Horizontal;
                    let travel = if touch { 20. } else { 12. };
                    let drift = if along > 0. { 0. } else { 1. };
                    let (dx, dy) = if horizontal {
                        (along * travel, drift)
                    } else {
                        (drift, along * travel)
                    };
                    if touch {
                        let finger = Pointer::Touch(4);
                        h.press(finger, 20., 10.);
                        h.move_to(finger, 20. - dx, 10. - dy);
                        h.release(finger, 20. - dx, 10. - dy);
                    } else if !horizontal && drift == 0. {
                        h.wheel(20., 10., Scroll::Lines(along));
                    } else {
                        h.wheel_by(20., 10., (dx, dy), true);
                    }
                    h.frame();
                    let page = if horizontal { 200. } else { 200. + 12. * along };
                    assert_eq!(h.app().page.offset(), page, "{start} {touch} {axis:?}");
                    let strip = if horizontal {
                        (start + 12_f32 * along).clamp(0., 210.)
                    } else {
                        start
                    };
                    assert_eq!(offset(&h), strip, "{start} {touch} {axis:?}");
                    assert_eq!(h.app().painted[0].1.y, 200. - page);
                    assert!(h.app().presses.is_empty());
                }
            }
        }
    }
}
