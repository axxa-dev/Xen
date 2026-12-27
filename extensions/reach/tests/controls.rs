#![cfg(not(target_os = "android"))]
//! This crate deliberately has no access to the kit's private composition or input code.
use std::time::Duration;
use xen::{
    Element, Event, Headless, KeyValue, Keystroke, ListState, NamedKey, Pointer, Rect, Render,
    Scene,
};
use xen_kit::{
    Gesture, Interaction, List, Seat, Strip, StripState, Switch, SwitchState, TabLook, Tabs, Theme,
    motion::{Brush, Marker, Pull, Slide, Slime, Snap, Style, Timing},
};
use xen_reach::Reach;

const MS: fn(u64) -> Duration = Duration::from_millis;
const SLIDE: Slide = Slide {
    timing: Timing::millis(180),
    ease: std::convert::identity,
};
const REACH: Reach = Reach {
    timing: Timing::millis(260),
};
fn styles() -> [(&'static str, &'static dyn Style<usize>, u64); 5] {
    [
        ("none", &Snap, 0),
        ("slide", &SLIDE, 180),
        ("slime", &Slime::DEFAULT, 1150),
        ("pull", &Pull::DEFAULT, 1700),
        ("external", &REACH, 260),
    ]
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Thumb,
    Transfer,
    Flat,
    Segmented,
    Strip,
    List,
    Standalone,
}
struct App {
    kind: Control,
    style: &'static dyn Style<usize>,
    reduced: bool,
    mode: Interaction,
    gesture: Gesture,
    on: bool,
    state: SwitchState,
    marker: Marker,
    strip: StripState,
    list: ListState,
    delivered: Vec<(bool, bool)>,
    mapped: Vec<usize>,
}
impl App {
    fn host(
        kind: Control,
        style: &'static dyn Style<usize>,
        reduced: bool,
        mode: Interaction,
    ) -> Headless<Self> {
        let mut h = Headless::new(
            Self {
                kind,
                style,
                reduced,
                mode,
                on: false,
                gesture: Gesture::default(),
                state: SwitchState::default(),
                marker: Marker::default(),
                strip: StripState::default(),
                list: ListState::default(),
                delivered: vec![],
                mapped: vec![],
            },
            240,
            120,
        );
        assert_eq!(h.frame(), None);
        h
    }
}
impl Render for App {
    type Action = usize;
    fn render(&mut self, s: &mut Scene<usize>, view: Rect) -> Option<Duration> {
        let theme = Theme::dark();
        let index = usize::from(self.on);
        self.mapped.clear();
        let mapped = &mut self.mapped;
        let r = view.band(0., 48.);
        match self.kind {
            Control::Thumb | Control::Transfer => {
                let switch = Switch::new(0, self.on, &theme)
                    .named("Choice")
                    .state(&mut self.state)
                    .interaction(self.mode)
                    .gesture(self.gesture)
                    .motion(self.style)
                    .reduced_motion(self.reduced);
                let switch = if self.kind == Control::Transfer {
                    switch.labels(["A", "B"]).carry(Seat::Right).free_only()
                } else {
                    switch
                };
                switch.paint(s, r);
            }
            Control::Flat | Control::Segmented => {
                let look = if self.kind == Control::Flat {
                    TabLook::Flat
                } else {
                    TabLook::Segmented
                };
                Tabs::new(&["A", "B", "C"], index, &theme)
                    .appearance(look)
                    .marker(&mut self.marker)
                    .motion(self.style)
                    .reduced_motion(self.reduced)
                    .on_select(|i| {
                        mapped.push(i);
                        i
                    })
                    .paint(s, r);
            }
            Control::Strip => Strip::new(9, &mut self.strip, &[60., 100., 80.], 0., 16.)
                .selected(Some(index))
                .marker(&mut self.marker, &theme)
                .motion(self.style)
                .reduced_motion(self.reduced)
                .item(|s, row| {
                    mapped.push(row.index);
                    s.control(row.bounds, row.index);
                })
                .paint(s, r),
            Control::List => List::new(9, &mut self.list, 100_000, 40., &theme)
                .selected(Some(index))
                .marker(&mut self.marker)
                .motion(self.style)
                .reduced_motion(self.reduced)
                .on_select(|i| {
                    mapped.push(i);
                    i
                })
                .row(|s, row| s.quad(row.bounds, 0., theme.control))
                .paint(s, view),
            Control::Standalone => self.marker.paint(
                s,
                view,
                Rect::new(80. * index as f32, 0., 70., 40.),
                Brush {
                    ink: theme.accent,
                    radius: theme.radius,
                },
                self.style,
                self.reduced,
            ),
        }
        None
    }
    fn event(&mut self, id: usize, event: Event) -> bool {
        let consumed = if matches!(self.kind, Control::Thumb | Control::Transfer) {
            self.state.handle(&event, &mut self.on)
        } else if event == Event::Press {
            self.on = id == 1;
            true
        } else {
            false
        };
        self.delivered.push((consumed, self.on));
        consumed
    }
}

fn drag(h: &mut Headless<App>, dx: f32, dy: f32, cancel: bool) {
    let pointer = Pointer::Mouse;
    h.press(pointer, 100., 20.);
    h.move_to(pointer, 100. + dx, 20. + dy);
    if cancel {
        h.focus(false);
    }
    h.release(pointer, 100. + dx, 20. + dy);
    if cancel {
        h.focus(true);
    }
}

#[test]
fn input_acceptance_and_repeat_timing_are_independent_of_every_painter() {
    use Interaction::*;
    for mode in [Press, Pull, Both] {
        for reduced in [false, true] {
            let mut reference = None;
            for (name, style, _) in styles() {
                let mut h = App::host(Control::Thumb, style, reduced, mode);
                let key = |key| Keystroke::new(KeyValue::Named(key));
                h.key(key(NamedKey::Tab));
                h.frame();
                h.key(key(NamedKey::Enter));
                h.frame();
                assert_eq!(h.app().on, mode != Pull, "{name} / {mode:?} keyboard");
                h.key(Keystroke::new(KeyValue::Character(" ")));
                h.frame();
                assert!(!h.app().on);
                h.click(100., 20.);
                h.frame();
                assert_eq!(h.app().on, mode != Pull);
                h.advance(MS(60));
                h.frame();
                h.click(100., 20.);
                h.frame();
                assert!(!h.app().on, "second click {name} / {mode:?}");
                drag(&mut h, 40., 0., true);
                h.frame();
                assert!(!h.app().on);
                drag(&mut h, -35., 0., false);
                h.frame();
                assert!(!h.app().on);
                drag(&mut h, 27., 31., false);
                h.frame();
                assert!(!h.app().on);
                drag(&mut h, 23., 0., false);
                h.frame();
                assert_eq!(
                    h.app().on,
                    mode == Both,
                    "short inside release is a tap only in Both"
                );
                if mode == Both {
                    h.click(100., 20.);
                    h.frame();
                }
                h.app_mut().gesture.tap_slop = 8.;
                h.frame();
                drag(&mut h, 23., 0., false);
                h.frame();
                assert!(!h.app().on);
                drag(&mut h, 24., 1., false);
                h.frame();
                assert_eq!(h.app().on, mode != Press);
                h.advance(MS(60));
                h.frame();
                drag(&mut h, -32., 0., false);
                h.frame();
                assert!(!h.app().on);
                h.app_mut().gesture.distance = 40.;
                h.app_mut().gesture.dominance = 2.;
                h.frame();
                drag(&mut h, 35., 0., false);
                h.frame();
                assert!(!h.app().on);
                drag(&mut h, 44., 24., false);
                h.frame();
                assert!(!h.app().on);
                drag(&mut h, 44., 20., false);
                h.frame();
                assert_eq!(h.app().on, mode != Press);
                let events = h.app().delivered.clone();
                assert_eq!(
                    reference.get_or_insert_with(|| events.clone()),
                    &events,
                    "{name} / {mode:?}, reduced={reduced}"
                );
            }
        }
    }
}

#[test]
fn an_explicit_lock_expires_at_its_own_deadline_not_the_style_duration() {
    for (name, style, _) in styles() {
        let mut h = App::host(Control::Transfer, style, false, Interaction::Both);
        h.app_mut().gesture.settle = MS(300);
        h.frame();
        h.click(190., 20.);
        assert!(!h.app().on);
        h.click(40., 20.);
        h.frame();
        assert!(h.app().on);
        h.advance(MS(299));
        h.frame();
        h.click(40., 20.);
        assert!(h.app().on, "{name} early");
        h.advance(MS(1));
        h.frame();
        h.click(40., 20.);
        assert!(!h.app().on, "{name} late");
        h.app_mut().reduced = true;
        assert_eq!(h.frame(), None);
        h.click(40., 20.);
        assert!(h.app().on);
    }
}

#[test]
fn every_control_uses_the_supplied_painter_and_settles_without_a_deadline() {
    use Control::*;
    for kind in [Thumb, Transfer, Flat, Segmented, Strip, List, Standalone] {
        for (name, style, full) in styles() {
            let duration = if name == "slime" && matches!(kind, Strip | List) {
                420
            } else {
                full
            };
            let mut expected = App::host(kind, style, true, Interaction::Both);
            expected.app_mut().on = true;
            expected.frame();
            let resting = expected.pixels().to_vec();
            for reduced in [false, true] {
                let mut h = App::host(kind, style, reduced, Interaction::Both);
                match kind {
                    Standalone => h.app_mut().on = true,
                    Thumb | Transfer => h.click(40., 20.),
                    Strip => h.click(90., 20.),
                    List => h.click(100., 60.),
                    Flat | Segmented => h.click(120., 20.),
                }
                h.leave(Pointer::Mouse, 240., 120.);
                assert!(h.app().on, "{kind:?} {name} failed to select");
                let moving = !reduced && duration != 0;
                assert_eq!(h.frame().is_some(), moving, "{kind:?} {name}");
                if matches!(kind, Flat | Segmented | Strip | List) {
                    assert_eq!(h.app().mapped, [0, 1, 2]);
                }
                if moving {
                    h.advance(MS(duration / 2));
                    assert!(h.frame().is_some());
                    assert_ne!(h.pixels(), resting, "{kind:?} {name} skipped the middle");
                    h.advance(MS(duration - duration / 2));
                    assert_eq!(h.frame(), None);
                }
                assert_eq!(h.scene().next_frame(), None);
                assert_eq!(h.pixels(), resting, "{kind:?} {name} failed to settle");
            }
        }
    }
}

#[test]
fn reversal_in_the_middle_retraces_the_uninterrupted_picture() {
    for (name, style, full) in styles() {
        if full == 0 {
            continue;
        }
        let leg = || {
            let mut h = App::host(Control::Standalone, style, false, Interaction::Press);
            h.app_mut().on = true;
            h.frame();
            h
        };
        let mut forward = leg();
        let mut reverse = leg();
        let turn = full / 3;
        forward.advance(MS(turn - 7));
        forward.frame();
        let earlier = forward.pixels().to_vec();
        forward.advance(MS(7));
        forward.frame();
        reverse.advance(MS(turn));
        reverse.app_mut().on = false;
        reverse.frame();
        assert_eq!(reverse.pixels(), forward.pixels(), "{name} jumped");
        reverse.advance(MS(7));
        reverse.frame();
        assert_eq!(reverse.pixels(), earlier, "{name} failed to retrace");
        reverse.advance(MS(turn - 7));
        assert_eq!(reverse.frame(), None);
    }
}

// An asymmetric external style must see the actual free and home geometry in
// both timing and exchange, not the Boolean's alternating storage indices.
struct Directional;
impl Style<usize> for Directional {
    fn timing(&self, from: Rect, to: Rect) -> Timing {
        Timing::millis(if from.x < to.x { 100 } else { 400 })
    }
    fn paint(&self, s: &mut Scene<usize>, f: xen_kit::motion::Frame) -> Option<Rect> {
        REACH.paint(s, f)
    }
    fn exchange(
        &self,
        s: &mut Scene<usize>,
        f: xen_kit::motion::Frame,
        words: xen_kit::motion::Exchange<'_>,
    ) {
        let lit = self.paint(s, words.travel(f));
        words.draw(s, f, lit);
        // Mark the current caption with one small underline per measured glyph.
        let word = if f.t < 0.5 {
            words.outgoing
        } else {
            words.incoming
        };
        for g in word {
            let x = f.to.x + f.to.w / 2. + g.x;
            let y = f.to.y + f.to.h - 3.;
            let ink = if g.ch == 'A' { 0xff5500 } else { 0x0088ff };
            s.quad(Rect::new(x - 2., y, 4., 2.), 0., ink);
        }
    }
}
#[test]
fn external_exchange_gets_the_same_route_for_both_values_and_usable_glyphs() {
    let mut h = App::host(Control::Transfer, &Directional, false, Interaction::Both);
    for (on, color) in [(true, 0x0088ff), (false, 0xff5500)] {
        h.click(50., 20.);
        h.frame();
        assert_eq!(h.app().on, on);
        h.advance(MS(99));
        h.frame();
        assert_eq!(h.scene().next_frame(), Some(MS(1)));
        h.advance(MS(1));
        assert_eq!(h.frame(), None);
        assert_eq!(h.pixels()[40 * 240 + 177] & 0xffffff, color);
    }
}

#[test]
fn a_live_exchange_style_swap_preserves_phase_and_the_same_free_target_on_reversal() {
    let mut h = App::host(Control::Transfer, &Pull::DEFAULT, false, Interaction::Both);
    h.click(40., 20.);
    h.frame();
    h.advance(MS(850));
    h.app_mut().style = &Directional;
    h.frame();
    assert!(h.app().on);
    h.advance(MS(49));
    h.frame();
    assert_eq!(h.scene().next_frame(), Some(MS(1)));
    h.click(40., 20.);
    h.frame();
    assert!(!h.app().on);
    h.advance(MS(98));
    h.frame();
    assert_eq!(h.scene().next_frame(), Some(MS(1)));
    h.advance(MS(1));
    assert_eq!(h.frame(), None);
    assert_eq!(h.pixels()[40 * 240 + 177] & 0xffffff, 0xff5500);
}

#[test]
fn reach_leads_along_the_vertical_axis_of_a_list_as_well() {
    let mut h = App::host(Control::List, &REACH, false, Interaction::Press);
    h.click(50., 60.);
    h.frame();
    h.advance(MS(130));
    h.frame();
    let pixels = h.pixels();
    for y in [12, 69] {
        assert_eq!(pixels[y * 240] & 0xffffff, Theme::dark().selected);
    }
}
