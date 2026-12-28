#![cfg(not(target_os = "android"))]

use std::time::{Duration, Instant};
use xen::{
    Align, Element, Event, Headless, KeyValue, Keystroke, NamedKey, Pointer, Primitive, Rect,
    Render, Role, Scene, Scroll, Typeface,
};
use xen_kit::{Glide, GlideState, OverflowLine, PopupPlacement, PopupSide, Theme, Tooltip};

fn motion(speed: f32) -> Glide {
    Glide {
        delay: Duration::from_millis(100),
        dwell: Duration::from_millis(200),
        speed,
        interval: Duration::from_millis(12),
        ease: |t| t * t * (3. - 2. * t),
    }
}

#[test]
fn a_parent_owned_label_takes_one_trip_without_an_extra_action() {
    struct Parent {
        start: Option<Instant>,
        once: bool,
        x: Option<f32>,
        speed: f32,
    }
    impl Render for Parent {
        type Action = u8;
        fn render(&mut self, s: &mut Scene<u8>, view: Rect) -> Option<Duration> {
            s.control(view, 1);
            let start = *self.start.get_or_insert_with(|| s.now());
            self.x = motion(self.speed).sample(s, start, 100., self.once);
            let dx = self.x.unwrap_or(0.);
            s.clip(view, |s| {
                s.quad(view.at(100. - dx, 0., 10., 10.), 0., 0xff0000)
            });
            None
        }
    }
    let mut h = Headless::new(
        Parent {
            start: None,
            once: true,
            x: None,
            speed: 100.,
        },
        120,
        24,
    );
    let ms = Duration::from_millis;
    assert_eq!(h.frame(), Some(ms(100)));
    assert_eq!(h.scene().controls().collect::<Vec<_>>(), [1]);
    h.advance(ms(50));
    assert_eq!(h.frame(), Some(ms(50)));
    h.advance(ms(550));
    assert_eq!(h.frame(), Some(ms(12)));
    assert_eq!(h.pixels()[50] & 0xffffff, 0xff0000);
    h.advance(ms(500));
    assert_eq!(h.frame(), Some(ms(200)));
    assert_eq!(h.app().x, Some(100.));
    h.advance(ms(700));
    h.frame();
    assert_eq!(h.app().x, Some(50.));
    h.advance(ms(500));
    assert_eq!(h.frame(), None);
    assert_eq!(h.app().x, None);
    assert_eq!(h.pixels()[100] & 0xffffff, 0xff0000);
    h.app_mut().once = false;
    assert_eq!(h.frame(), Some(ms(200)));
    assert_eq!(h.app().x, Some(0.));
    h.advance(ms(2400 * 10 + 700));
    h.frame();
    assert_eq!(h.app().x, Some(50.));
    h.app_mut().speed = 0.;
    assert_eq!(h.frame(), None);
    assert_eq!(h.app().x, None);
}

const WORDS: &str = "A complete name that needs room to travel";
struct Line {
    state: GlideState,
    theme: Theme,
    automatic: bool,
    reduced: bool,
    shown: bool,
    overflow: f32,
    outer_scrolls: u32,
}
impl Render for Line {
    type Action = u8;
    fn render(&mut self, s: &mut Scene<u8>, r: Rect) -> Option<Duration> {
        s.text_scale = 1.5;
        let t = &self.theme;
        let slot = r.at(8., 4., r.w - 16., 36.);
        self.overflow = t.label(WORDS, t.text).measure_at_height(s, slot.h).width - slot.w;
        s.on_scroll(r, 0);
        if self.shown {
            OverflowLine::new(1, &mut self.state, WORDS, motion(self.overflow), 14., t)
                .automatic(self.automatic)
                .reduced_motion(self.reduced)
                .named(if self.automatic { "Now playing" } else { WORDS })
                .resting(t.label("Short", t.muted))
                .paint(s, slot);
            if self.reduced && s.feedback.pressed == Some(1) {
                let placement = PopupPlacement {
                    side: PopupSide::Below,
                    align: Align::Start,
                    gap: 4.,
                };
                Tooltip::new(slot, WORDS, placement, (5., 4.), t).paint(s, r);
            }
        }
        s.control(r.band(80., 20.), 2);
        self.state.finish_frame();
        None
    }
    fn event(&mut self, id: u8, e: Event) -> bool {
        if id == 0 && matches!(e, Event::Scroll(_)) {
            self.outer_scrolls += 1;
            return true;
        }
        id == 1 && OverflowLine::changed(&e, &mut self.state)
    }
}
fn line() -> Headless<Line> {
    let theme = Theme {
        regular: Some(Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
        ..Theme::dark()
    };
    let mut h = Headless::new(
        Line {
            state: GlideState::default(),
            theme,
            automatic: false,
            reduced: false,
            shown: true,
            overflow: 0.,
            outer_scrolls: 0,
        },
        160,
        160,
    );
    h.frame();
    h
}
fn offset(h: &Headless<Line>) -> Option<f32> {
    let s = h.scene();
    s.primitives.iter().find_map(|p| match p {
        Primitive::Text { range, x, clip, .. }
            if s.text[range.clone()] == *WORDS && clip.y == 4. =>
        {
            Some(8. - x)
        }
        _ => None,
    })
}
fn near(actual: Option<f32>, expected: f32) {
    assert!(
        (actual.unwrap() - expected).abs() < 0.01,
        "{actual:?} vs {expected}"
    );
}

#[test]
fn hover_focus_touch_and_manual_input_share_the_painted_offset() {
    let mut h = line();
    let ms = Duration::from_millis;
    assert_eq!(offset(&h), None);
    assert_eq!(h.find(Role::Text, WORDS).unwrap().target, Some(1));
    h.move_to(Pointer::Mouse, 20., 10.);
    h.frame();
    assert_eq!(h.scene().next_frame(), Some(ms(100)));
    h.advance(ms(600));
    h.frame();
    let half = h.app().overflow * 0.5;
    near(offset(&h), half);
    h.wheel_by(40., 12., (15., 0.), true);
    assert_eq!(h.frame(), None);
    near(offset(&h), half + 15.);
    h.advance(ms(5000));
    h.frame();
    near(offset(&h), half + 15.);
    h.wheel(20., 10., Scroll::End);
    h.frame();
    near(offset(&h), h.app().overflow);
    assert_eq!(h.app().outer_scrolls, 0);
    h.wheel(20., 10., Scroll::Pixels(15.));
    h.frame();
    assert_eq!(h.app().outer_scrolls, 1);
    near(offset(&h), h.app().overflow);
    h.click(20., 10.);
    h.frame();
    h.leave(Pointer::Mouse, 0., 0.);
    h.frame();
    assert_eq!(offset(&h), None);
    let touch = Pointer::Touch(1);
    h.press(touch, 20., 10.);
    h.release(touch, 20., 10.);
    h.frame();
    h.advance(ms(600));
    h.frame();
    near(offset(&h), half);
    h.advance(ms(1700));
    assert_eq!(h.frame(), None);
    assert_eq!(offset(&h), None);
    h.key(Keystroke::new(KeyValue::Named(NamedKey::Tab)));
    h.frame();
    assert_eq!(h.scene().feedback.focused, Some(2));
    h.key(Keystroke::new(KeyValue::Named(NamedKey::Tab)));
    h.frame();
    assert_eq!(h.scene().feedback.focused, Some(1));
    h.advance(ms(600));
    h.frame();
    near(offset(&h), half);
}

#[test]
fn automatic_motion_yields_to_manual_input_and_disappearing_lines_reset() {
    let mut h = line();
    h.app_mut().automatic = true;
    h.frame();
    assert_eq!(h.find(Role::Text, "Now playing").unwrap().target, Some(1));
    h.advance(Duration::from_millis(600));
    h.frame();
    near(offset(&h), h.app().overflow * 0.5);
    h.wheel(20., 10., Scroll::Home);
    h.frame();
    h.leave(Pointer::Mouse, 0., 0.);
    h.advance(Duration::from_secs(3));
    assert_eq!(h.frame(), None);
    near(offset(&h), 0.);
    h.app_mut().shown = false;
    assert_eq!(h.frame(), None);
    h.app_mut().shown = true;
    h.frame();
    assert_eq!(h.scene().next_frame(), Some(Duration::from_millis(100)));
    h.resize(1800, 160);
    h.frame();
    assert_eq!(h.scene().control_at(20., 10.), None);
    assert_eq!(h.scene().scroll_target(20., 10.), Some(0));
    assert_eq!(h.scene().next_frame(), None);
}

#[test]
fn reduced_motion_allows_held_disclosure_and_hand_scrolling_without_a_timer() {
    let mut h = line();
    h.app_mut().reduced = true;
    h.frame();
    let touch = Pointer::Touch(1);
    h.press(touch, 70., 10.);
    h.frame();
    assert!(h.find(Role::Text, WORDS).unwrap().bounds.y >= 40.);
    assert_eq!(h.scene().next_frame(), None);
    h.release(touch, 70., 10.);
    h.frame();
    assert_eq!(h.find(Role::Text, WORDS).unwrap().bounds.y, 4.);
    assert_eq!(offset(&h), None);
    h.press(touch, 70., 10.);
    h.move_to(touch, 35., 10.);
    h.release(touch, 35., 10.);
    h.frame();
    near(offset(&h), 27.);
    assert_eq!(h.scene().next_frame(), None);
}

#[test]
fn keyboard_activation_does_not_turn_into_a_touch_trip_when_focus_moves() {
    let mut h = line();
    for key in [NamedKey::Tab, NamedKey::Enter, NamedKey::Tab] {
        h.key(Keystroke::new(KeyValue::Named(key)));
        h.frame();
    }
    assert_eq!(h.scene().feedback.focused, Some(2));
    assert_eq!(offset(&h), None);
    assert_eq!(h.scene().next_frame(), None);
}

#[test]
fn rebinding_a_manual_line_rewinds_it_and_restarts_the_configured_delay() {
    let mut h = line();
    h.app_mut().automatic = true;
    h.frame();
    h.wheel(20., 10., Scroll::End);
    assert_eq!(h.frame(), None);
    near(offset(&h), h.app().overflow);
    h.app_mut().state.reset();
    h.frame();
    near(offset(&h), 0.);
    assert_eq!(h.scene().next_frame(), Some(Duration::from_millis(100)));
    h.advance(Duration::from_millis(600));
    h.frame();
    near(offset(&h), h.app().overflow * 0.5);
    h.app_mut().reduced = true;
    assert_eq!(h.frame(), None);
    near(offset(&h), 0.);
}
