#![cfg(not(target_os = "android"))]

use std::time::Duration;
use xen::{
    Element, Event, Gestures, Headless, ListState, Pointer, Rect, Render, Role, Scene, ScrollAxis,
    Value,
};
use xen_kit::{Gesture, Interaction, Seat, Switch, SwitchState, Theme, motion::Snap};

const PAGE: u8 = 1;
const SWITCH: u8 = 2;
struct Page {
    scroll: ListState,
    state: SwitchState,
    on: bool,
    overflow: bool,
    horizontal: bool,
    mode: Interaction,
    gesture: Gesture,
    measures: Gestures,
    scroll_events: usize,
}
impl Render for Page {
    type Action = u8;
    fn gestures(&self) -> Gestures {
        self.measures
    }
    fn render(&mut self, s: &mut Scene<u8>, r: Rect) -> Option<Duration> {
        let t = Theme::dark();
        let mut switch = |s: &mut Scene<u8>, body: Rect| {
            Switch::new(SWITCH, self.on, &t)
                .state(&mut self.state)
                .interaction(self.mode)
                .gesture(self.gesture)
                .labels(["One", "Two"])
                .carry(Seat::Right)
                .free_only()
                .named("Mode")
                .motion(&Snap)
                .paint(s, body.at(0., 20., 300., 60.));
        };
        if self.horizontal {
            self.scroll.fit(r.w, r.w * 2., 16.);
            s.on_scroll_axis(r, PAGE, ScrollAxis::Horizontal);
            switch(s, r);
        } else {
            self.scroll.content(
                s,
                r,
                if self.overflow { r.h * 2. } else { r.h },
                16.,
                PAGE,
                switch,
            );
        }
        None
    }
    fn event(&mut self, id: u8, e: Event) -> bool {
        if id == PAGE
            && let Event::Scroll(by) = e
        {
            self.scroll_events += 1;
            return self.scroll.scroll(by);
        }
        id == SWITCH && self.state.handle(&e, &mut self.on)
    }
}
fn page(mode: Interaction) -> Headless<Page> {
    let mut h = Headless::new(
        Page {
            scroll: ListState::default(),
            state: SwitchState::default(),
            on: false,
            overflow: true,
            horizontal: false,
            mode,
            gesture: Gesture::default(),
            measures: Gestures::default(),
            scroll_events: 0,
        },
        320,
        160,
    );
    h.frame();
    h
}
fn drag(h: &mut Headless<Page>, p: Pointer, dx: f32, dy: f32) {
    h.press(p, 65., 65.);
    h.move_to(p, 65. + dx, 65. + dy);
    h.release(p, 65. + dx, 65. + dy);
    h.frame();
}
#[test]
fn horizontal_pull_and_vertical_scroll_share_the_free_half_even_when_the_page_fits() {
    for overflow in [true, false] {
        for p in [Pointer::Mouse, Pointer::Touch(4), Pointer::Pen] {
            let mut h = page(Interaction::Both);
            h.app_mut().overflow = overflow;
            h.frame();
            assert_eq!(h.scene().scroll_target(65., 65.), Some(PAGE));
            drag(&mut h, p, 32., -4.);
            assert!(h.app().on);
            assert_eq!(h.app().scroll_events, 0);
            assert_eq!(h.app().scroll.offset(), 0.);
            drag(&mut h, p, 5., -40.);
            assert!(h.app().on);
            assert_eq!(h.app().scroll_events, 1);
            assert_eq!(h.app().scroll.offset(), if overflow { 32. } else { 0. });
            assert!(h.click_on(Role::Switch, "Mode"));
            assert!(!h.app().on);
        }
    }
}
#[test]
fn the_press_measure_alone_selects_the_axis_including_ties_and_a_change_before_crossing() {
    for (ratio, dx, dy, pulled) in [
        (0.5, 30., -45., true),
        (1., 30., -30., false),
        (2., 36., -24., false),
        (1., 36., -24., true),
    ] {
        let mut h = page(Interaction::Pull);
        h.app_mut().measures = Gestures::default().slop(12.).scroll_ratio(ratio);
        let p = Pointer::Touch(8);
        h.press(p, 65., 65.);
        h.move_to(p, 72., 61.);
        h.app_mut().measures = Gestures::default().scroll_ratio(if pulled { 4. } else { 0.1 });
        h.frame();
        h.move_to(p, 65. + dx, 65. + dy);
        h.release(p, 65. + dx, 65. + dy);
        h.frame();
        assert_eq!(h.app().on, pulled, "{ratio}");
        assert_eq!(h.app().scroll.offset(), if pulled { 0. } else { -dy - 12. });
    }
}
#[test]
fn a_later_turn_never_changes_the_original_axis_and_cancellation_does_not_toggle() {
    let p = Pointer::Mouse;
    let mut h = page(Interaction::Both);
    h.press(p, 65., 65.);
    h.move_to(p, 65., 48.);
    h.move_to(p, 133., 45.);
    h.release(p, 133., 45.);
    assert!(!h.app().on);
    assert_eq!(h.app().scroll.offset(), 12.);
    h.frame();
    h.press(p, 65., 35.);
    h.move_to(p, 109., 37.);
    h.focus(false);
    h.release(p, 109., 37.);
    assert!(!h.app().on);
    assert_eq!(h.app().scroll.offset(), 12.);
}
#[test]
fn a_same_axis_parent_can_be_given_priority_without_disabling_taps() {
    for give_way in [false, true] {
        let mut h = page(Interaction::Both);
        h.app_mut().horizontal = true;
        h.app_mut().gesture.yield_horizontal = give_way;
        h.frame();
        assert!(h.app_mut().scroll.scroll_to(60.));
        drag(&mut h, Pointer::Touch(9), 38., 0.);
        assert_eq!(h.app().on, !give_way);
        assert_eq!(h.app().scroll_events, usize::from(give_way));
        assert_eq!(h.app().scroll.offset(), if give_way { 30. } else { 60. });
        h.click(65., 65.);
        assert_eq!(h.app().on, give_way);
    }
    let mut vertical = page(Interaction::Pull);
    vertical.app_mut().gesture.yield_horizontal = true;
    vertical.frame();
    drag(&mut vertical, Pointer::Mouse, 35., 0.);
    assert!(vertical.app().on);
}
#[test]
fn a_busy_switch_still_allows_vertical_scrolling_and_a_held_tap_does_not_cross_unlock() {
    let mut h = page(Interaction::Both);
    h.app_mut().gesture.settle = Duration::from_millis(200);
    h.frame();
    h.click(70., 50.);
    h.frame();
    assert!(h.app().on);
    drag(&mut h, Pointer::Mouse, 3., -22.);
    assert_eq!(h.app().scroll.offset(), 14.);
    h.press(Pointer::Mouse, 70., 35.);
    h.advance(Duration::from_millis(200));
    h.frame();
    h.release(Pointer::Mouse, 70., 35.);
    assert!(h.app().on);
    h.click(70., 35.);
    assert!(!h.app().on);
}
#[test]
fn an_ordinary_switch_can_activate_the_whole_labelled_row_without_stretching_its_track() {
    #[derive(Default)]
    struct Row {
        on: bool,
        wide: bool,
    }
    impl Render for Row {
        type Action = ();
        fn render(&mut self, s: &mut Scene<()>, r: Rect) -> Option<Duration> {
            let t = Theme::dark();
            let row = r.band(10., 60.);
            s.clip(r.at(12., 0., 300., 80.), |s| {
                t.label("Notifications", t.text)
                    .paint(s, row.at(20., 0., 180., 60.));
                let mut control = Switch::new((), self.on, &t).named("Notifications");
                if self.wide {
                    control = control.activation_bounds(row);
                }
                control.paint(s, row.at(230., 14., 64., 32.));
            });
            None
        }
        fn event(&mut self, _: (), e: Event) -> bool {
            let Some(on) = Switch::toggled(&e, self.on) else {
                return false;
            };
            self.on = on;
            true
        }
    }
    let mut h = Headless::new(Row::default(), 320, 80);
    h.frame();
    h.click(36., 40.);
    assert!(!h.app().on);
    h.leave(Pointer::Mouse, 320., 80.);
    h.frame();
    let normal = h.pixels().to_vec();
    h.app_mut().wide = true;
    h.frame();
    assert_eq!(h.pixels(), normal);
    let expected = Rect::new(12., 10., 300., 60.);
    assert_eq!(h.scene().target_with_bounds(36., 40.), Some(((), expected)));
    assert_eq!(
        h.find(Role::Switch, "Notifications").unwrap().bounds,
        expected
    );
    assert_eq!(h.scene().controls().count(), 1);
    h.click(8., 40.);
    assert!(!h.app().on);
    h.click(36., 40.);
    h.frame();
    assert!(h.app().on);
    assert_eq!(
        h.find(Role::Switch, "Notifications").unwrap().value,
        Value::On(true)
    );
    h.click(245., 40.);
    assert!(!h.app().on);
}
