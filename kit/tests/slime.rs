#![cfg(not(target_os = "android"))]

use std::time::Duration;
use xen::{
    Element, Event, Headless, KeyValue, Keystroke, NamedKey, Primitive, Rect, Render, Role, Scene,
    Typeface, Value,
};
use xen_kit::{
    Gesture, Interaction, Seat, Switch, SwitchState, Tabs, Theme,
    motion::{self, Brush, Slime},
};

const LABELS: [&str; 4] = ["A", "B", "C", "D"];
const W: usize = 320;
const H: usize = 58;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Marker,
    Segments,
    Pull,
}
use Kind::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Choose(usize),
    Toggle,
}

struct Lab {
    kind: Kind,
    selected: usize,
    reduced: bool,
    drip: motion::Marker,
    pull: SwitchState,
    theme: Theme,
}

impl Render for Lab {
    type Action = Action;
    fn render(&mut self, s: &mut Scene<Action>, view: Rect) -> Option<Duration> {
        let t = &self.theme;
        match self.kind {
            Marker => self.drip.paint(
                s,
                view,
                Rect::new(4. + self.selected as f32 * 78., 4., 78., 50.),
                Brush {
                    ink: t.accent,
                    radius: t.radius,
                },
                &Slime::DEFAULT,
                self.reduced,
            ),
            Segments => Tabs::segmented(&LABELS, self.selected, &mut self.drip, t)
                .reduced_motion(self.reduced)
                .on_select(Action::Choose)
                .paint(s, view),
            Pull => Switch::new(Action::Toggle, self.selected == 1, t)
                .state(&mut self.pull)
                .interaction(Interaction::Both)
                .gesture(Gesture {
                    settle: ms(1700),
                    ..Gesture::default()
                })
                .labels(["A", "B"])
                .carry(Seat::Right)
                .free_only()
                .motion(&motion::Pull::DEFAULT)
                .named("View")
                .reduced_motion(self.reduced)
                .paint(s, view),
        }
        None
    }
    fn event(&mut self, action: Action, event: Event) -> bool {
        match action {
            Action::Choose(index) if event == Event::Press => self.selected = index,
            Action::Toggle => {
                let mut second = self.selected == 1;
                let handled = self.pull.handle(&event, &mut second);
                self.selected = usize::from(second);
                return handled;
            }
            _ => return false,
        }
        true
    }
}

fn lab(kind: Kind, selected: usize) -> Headless<Lab> {
    let theme = Theme {
        regular: Some(Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
        ..Theme::dark()
    };
    let mut h = Headless::new(
        Lab {
            kind,
            selected,
            reduced: false,
            drip: motion::Marker::default(),
            pull: SwitchState::default(),
            theme,
        },
        W as u32,
        H as u32,
    );
    assert_eq!(h.frame(), None);
    h
}

#[derive(Debug, PartialEq)]
enum Draw {
    Quad(Rect, xen::Radii, u32, Rect),
    Goo(Rect, Vec<(Rect, f32)>, f32, f32, u32, Rect),
    Text(f32, f32, f32, bool, bool, String, u32, Rect),
}
fn picture(s: &Scene<Action>) -> Vec<Draw> {
    s.primitives
        .iter()
        .map(|p| match *p {
            Primitive::Goo {
                rect,
                ref range,
                soft,
                halo,
                color,
                clip,
            } => Draw::Goo(
                rect,
                s.goo_shapes[range.clone()].to_vec(),
                soft,
                halo,
                color,
                clip,
            ),
            Primitive::Quad {
                rect,
                radii,
                color,
                clip,
                ..
            } => Draw::Quad(rect, radii, color, clip),
            Primitive::Text {
                x,
                y,
                size,
                bold,
                ligatures,
                ref range,
                color,
                clip,
                ..
            } => Draw::Text(
                x,
                y,
                size,
                bold,
                ligatures,
                s.text[range.clone()].into(),
                color,
                clip,
            ),
            Primitive::Image { .. }
            | Primitive::Surface { .. }
            | Primitive::Shape { .. }
            | Primitive::Glyphs { .. } => {
                panic!("a component may not bake the animation into a picture, a shape or masks")
            }
            Primitive::BackdropBlur { .. }
            | Primitive::Gradient { .. }
            | Primitive::Shadow { .. } => {
                panic!("the marker must use its supplied ink, not an extra paint effect")
            }
            Primitive::Transform(_)
            | Primitive::LayerStart
            | Primitive::RoundedStart { .. }
            | Primitive::LayerEnd { .. } => {
                panic!("a component may not hide a jump in the motion behind a layer")
            }
        })
        .collect()
}
fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
fn start(kind: Kind, from: usize, to: usize) -> Headless<Lab> {
    let mut h = lab(kind, from);
    let resting = picture(h.scene());
    h.app_mut().selected = to;
    assert!(h.frame().is_some());
    assert_eq!(picture(h.scene()), resting, "{kind:?} jumped at departure");
    h
}

#[test]
fn exact_deadlines_landing_and_reduced_motion() {
    for (kind, duration) in [(Marker, 1150), (Segments, 1150), (Pull, 1700)] {
        let mut h = start(kind, 0, 1);
        h.advance(ms(duration / 2));
        assert!(h.frame().is_some());
        let mut resting = lab(kind, 1);
        assert_ne!(h.pixels(), resting.pixels());
        h.advance(ms(duration / 2 - 1));
        // The host enforces an 8 ms floor; the component asks for the last millisecond.
        assert_eq!(h.frame(), Some(ms(8)));
        assert_eq!(h.scene().next_frame(), Some(ms(1)));
        h.advance(ms(1));
        assert_eq!(h.frame(), None);
        assert_eq!(
            picture(h.scene()),
            picture(resting.scene()),
            "{kind:?} landing"
        );
        assert_eq!(h.pixels(), resting.pixels());
        h.app_mut().selected = 0;
        h.app_mut().reduced = true;
        assert_eq!(h.frame(), None);
        assert_eq!(picture(h.scene()), picture(lab(kind, 0).scene()));
        h.app_mut().reduced = false;
        assert_eq!(h.frame(), None);
    }
}

// Track the visible ink, not just the input rectangles or a nominal progress.
fn body(h: &mut Headless<Lab>) -> (usize, usize, f64) {
    let accent = h.app().theme.accent;
    let (mut l, mut r, mut sum, mut count) = (W, 0, 0, 0);
    for (i, &color) in h.pixels().iter().enumerate() {
        if color == accent {
            l = l.min(i % W);
            r = r.max(i % W);
            sum += i % W;
            count += 1;
        }
    }
    assert!(l < r, "missing merged ink");
    (l, r, sum as f64 / count as f64)
}
fn step(h: &mut Headless<Lab>, delta: u64) -> (usize, usize, f64) {
    h.advance(ms(delta));
    assert!(h.frame().is_some());
    body(h)
}

#[test]
fn reversal_retraces_the_exact_uninterrupted_pixels_at_four_millisecond_steps() {
    for (kind, instant) in [(Marker, 367), (Segments, 741)] {
        let mut straight = start(kind, 0, 1);
        let prev = step(&mut straight, instant - 4);
        let turn = step(&mut straight, 4);
        let before = picture(straight.scene());
        let mut h = start(kind, 0, 1);
        h.advance(ms(instant)); // No frame between the last paint and the change.
        h.app_mut().selected = 0;
        assert!(h.frame().is_some());
        assert_eq!(picture(h.scene()), before);
        assert_eq!(body(&mut h), turn);
        assert_eq!(step(&mut h, 4), prev);
        h.advance(ms(instant - 4));
        assert_eq!(h.frame(), None);
        assert_eq!(picture(h.scene()), picture(lab(kind, 0).scene()));
    }
}

#[test]
fn third_choice_changes_now_but_only_the_newest_follows_the_current_flow() {
    for kind in [Marker, Segments] {
        let mut straight = start(kind, 0, 1);
        let before = step(&mut straight, 326);
        let next = step(&mut straight, 4);
        let mut h = start(kind, 0, 1);
        h.advance(ms(326));
        h.app_mut().selected = 2;
        assert!(h.frame().is_some());
        assert_eq!(body(&mut h), before);
        if kind == Segments {
            assert_eq!(h.find(Role::Tab, "C").unwrap().value, Value::Selected(true));
        }
        assert_eq!(step(&mut h, 4), next);
        h.app_mut().selected = 3;
        h.frame();
        h.advance(ms(820));
        assert!(h.frame().is_some());
        assert_eq!(picture(h.scene()), picture(lab(kind, 1).scene()));
        let mut onward = start(kind, 1, 3);
        assert_eq!(step(&mut h, 4), step(&mut onward, 4));
        assert_eq!(step(&mut h, 743), step(&mut onward, 743));
        h.advance(ms(403));
        assert_eq!(h.frame(), None);
        assert_eq!(picture(h.scene()), picture(lab(kind, 3).scene()));
    }
}

#[test]
fn a_late_frame_carries_elapsed_time_and_a_change_at_landing_wins_the_queue() {
    let mut reference = start(Segments, 1, 3);
    let expected = step(&mut reference, 575);
    for skipped in [false, true] {
        let mut h = start(Segments, 0, 1);
        h.advance(ms(100));
        h.app_mut().selected = if skipped { 3 } else { 2 };
        h.frame();
        h.advance(ms(1050));
        if !skipped {
            h.app_mut().selected = 3;
            h.frame();
        }
        assert_eq!(step(&mut h, 575), expected, "skipped={skipped}");
    }
}

#[test]
fn the_drip_gathers_in_the_gap_and_the_pull_grips_bubbles_and_rewrites() {
    let mut d = start(Marker, 0, 3);
    let (left, right, center) = step(&mut d, 575);
    assert!((center - 159.5).abs() < 1. && right - left < 32);
    let mut p = start(Pull, 0, 1);
    let resting = body(&mut p);
    let grip = step(&mut p, 306);
    assert!(resting.0 > W / 2 && grip.0 < W / 3);
    let letter = |h: &Headless<Lab>, name: &str| {
        let s = h.scene();
        s.primitives.iter().find_map(|p| match p {
            Primitive::Text { x, range, clip, .. } if &s.text[range.clone()] == name => {
                Some((*x, *clip))
            }
            _ => None,
        })
    };
    assert!(letter(&p, "B").unwrap().0 < 130.);
    step(&mut p, 646);
    assert!(letter(&p, "B").unwrap().0 > 200.);
    assert!(letter(&p, "A").is_none());
    assert!(p.scene().primitives.iter().any(|part| matches!(part,
        Primitive::Quad { radii, rect, .. } if radii.0.iter().all(|r| (1.0..=3.5).contains(r)) && rect.y < 29.
    )));
    step(&mut p, 238);
    let (x, partial) = letter(&p, "A").unwrap();
    assert!(x < 130. && partial.w < 10.);
    p.advance(ms(510));
    assert_eq!(p.frame(), None);
    assert_eq!(body(&mut p).0, resting.0);
    assert!(letter(&p, "A").unwrap().1.w > partial.w);
}

#[test]
fn segment_retargets_but_pull_ignores_keyboard_and_pointer_until_landing() {
    let tab = Keystroke::new(KeyValue::Named(NamedKey::Tab));
    let enter = Keystroke::new(KeyValue::Named(NamedKey::Enter));
    let mut tabs = lab(Segments, 0);
    assert!(tabs.click_on(Role::Tab, "C"));
    assert_eq!(tabs.app().selected, 2);
    tabs.frame();
    tabs.key(tab);
    tabs.frame();
    assert_eq!(tabs.scene().feedback.focused, Some(Action::Choose(3)));
    tabs.key(enter);
    tabs.frame();
    assert_eq!(tabs.app().selected, 3);
    assert_eq!(
        tabs.find(Role::Tab, "D").unwrap().value,
        Value::Selected(true)
    );
    let mut pull = lab(Pull, 0);
    pull.click(260., 29.); // A tap on the already selected side does nothing.
    assert_eq!(pull.app().selected, 0);
    assert!(pull.click_on(Role::Switch, "View"));
    assert_eq!(pull.app().selected, 1);
    pull.frame();
    assert_eq!(
        pull.find(Role::Switch, "View").unwrap().value,
        Value::On(true)
    );
    pull.advance(ms(400));
    pull.key(tab);
    pull.frame();
    assert_eq!(pull.scene().feedback.focused, Some(Action::Toggle));
    pull.key(Keystroke::new(KeyValue::Character(" ")));
    pull.frame();
    assert_eq!(pull.app().selected, 1);
    pull.click(60., 29.);
    pull.frame();
    assert_eq!(pull.app().selected, 1);
    pull.key(Keystroke::new(KeyValue::Named(NamedKey::ArrowRight)));
    assert_eq!(pull.app().selected, 1);
    pull.advance(ms(1299));
    pull.frame();
    pull.click(60., 29.);
    assert_eq!(pull.app().selected, 1);
    pull.advance(ms(1));
    assert_eq!(pull.frame(), None);
    assert_eq!(
        pull.find(Role::Switch, "View").unwrap().value,
        Value::On(true)
    );
    pull.key(enter);
    assert_eq!(pull.app().selected, 0);
    assert!(pull.frame().is_some());
}

#[test]
fn mirroring_moves_only_the_free_target_and_keeps_parent_scroll_ownership() {
    let mut scene = Scene::default();
    let mut state = SwitchState::default();
    let theme = Theme {
        regular: Some(Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
        ..Theme::dark()
    };
    let bounds = Rect::new(0., 0., 320., Switch::CARRY_HEIGHT);
    scene.reset(bounds);
    scene.on_scroll(bounds, Action::Choose(0));
    Switch::new(Action::Toggle, false, &theme)
        .state(&mut state)
        .interaction(Interaction::Both)
        .gesture(Gesture {
            settle: ms(1700),
            ..Gesture::default()
        })
        .labels(["One", "Two"])
        .carry(Seat::Left)
        .free_only()
        .motion(&motion::Pull::DEFAULT)
        .paint(&mut scene, bounds);
    assert_eq!(scene.control_at(80., 29.), None);
    assert_eq!(scene.control_at(240., 29.), Some(Action::Toggle));
    assert_eq!(scene.scroll_target(240., 29.), Some(Action::Choose(0)));
    assert_eq!(scene.name(&scene.described()[0]), "One");
    assert_eq!(scene.goo_shapes[0].0, Rect::new(7., 5., 151., 48.));
}

fn color_for(h: &Headless<Lab>, label: &str) -> u32 {
    let s = h.scene();
    s.primitives
        .iter()
        .find_map(|p| match p {
            Primitive::Text { range, color, .. } if &s.text[range.clone()] == label => Some(*color),
            _ => None,
        })
        .unwrap()
}

#[test]
fn ink_follows_the_painted_marker_not_the_requested_selection() {
    for kind in [Segments, Pull] {
        for (ink, on) in [
            (0xfefefe, 0x181818),
            (0x070707, 0xffffff),
            (0x787878, if kind == Pull { 0 } else { 0xffffff }),
        ] {
            let mut h = lab(kind, 0);
            h.app_mut().theme.accent = ink;
            h.app_mut().selected = 1;
            h.frame();
            assert_eq!(color_for(&h, "A"), on);
            let free = if kind == Pull {
                h.app().theme.text
            } else {
                h.app().theme.muted
            };
            assert_eq!(color_for(&h, "B"), free);
            h.advance(ms(920));
            h.frame();
            assert_eq!(color_for(&h, "B"), on);
        }
    }
}

#[test]
fn marker_moves_with_its_origin_without_starting_a_transition() {
    let mut drip = motion::Marker::default();
    let mut s = Scene::<()>::default();
    let view = Rect::new(0., 0., 400., 160.);
    let target = Rect::new(12., 8., 90., 40.);
    let mut paint = |dx| {
        s.reset(view);
        drip.paint(
            &mut s,
            view.at(dx, 20., 280., 58.),
            target,
            Brush {
                ink: 0x556677,
                radius: 0.,
            },
            &Slime::DEFAULT,
            false,
        );
        assert!(s.next_frame().is_none());
        assert_eq!(s.goo_shapes.len(), 13);
        s.goo_shapes[0].0
    };
    let rest = paint(0.);
    assert_eq!(rest, Rect::new(14., 30., 86., 36.));
    assert_eq!(paint(40.), Rect::new(54., 30., 86., 36.));
}

#[test]
fn thin_rails_keep_their_ink_and_move_along_either_axis() {
    let start = std::time::Instant::now();
    let view = Rect::new(0., 0., 128., 128.);
    for vertical in [false, true] {
        let target = |x| {
            if vertical {
                Rect::new(8., x, 3., 24.)
            } else {
                Rect::new(x, 8., 24., 2.)
            }
        };
        let mut marker = motion::Marker::default();
        let mut scene = Scene::<()>::default();
        let mut raster = xen::Raster::new();
        let mut paint = |at, x, reduced| {
            scene.reset_at(view, start + ms(at));
            marker.paint(
                &mut scene,
                view,
                target(x),
                Brush {
                    ink: 0xffffff,
                    radius: 0.,
                },
                &Slime::DEFAULT,
                reduced,
            );
            raster.prepare(&scene, 1.);
            let mut pixels = vec![0; 128 * 128];
            raster.software(&mut pixels, 128, 128);
            let lit = |x: usize, y: usize| {
                let i = if vertical { x * 128 + y } else { y * 128 + x };
                pixels[i] & 0xffffff != 0
            };
            let ink = [22, 62, 102].map(|x| lit(x, 9));
            let thickness = (0..128).filter(|&y| lit(102, y)).count();
            (ink, thickness, scene.next_frame().is_some())
        };
        assert_eq!(paint(0, 10., false), ([true, false, false], 0, false));
        assert_eq!(paint(0, 90., false), ([true, false, false], 0, true));
        assert_eq!(paint(210, 90., false), ([false, true, false], 0, true));
        let rest = ([false, false, true], if vertical { 3 } else { 2 }, false);
        assert_eq!(paint(420, 90., false), rest);
        paint(421, 10., false);
        assert_eq!(paint(500, 90., true), rest);
    }
}

#[test]
fn a_layout_change_from_a_full_marker_to_a_rail_ends_the_old_leg() {
    let mut drip = motion::Marker::default();
    let mut scene = Scene::<()>::default();
    let start = std::time::Instant::now();
    let view = Rect::new(0., 0., 320., 60.);
    let rail = Rect::new(6., 12., 3., 20.);
    let full = Rect::new(100., 2., 90., 40.);
    for (at, target) in [(0, view), (0, full), (700, full), (710, rail)] {
        scene.reset_at(view, start + ms(at));
        drip.paint(
            &mut scene,
            view,
            target,
            Brush {
                ink: 0xabcdef,
                radius: 0.,
            },
            &Slime::DEFAULT,
            false,
        );
    }
    assert_eq!(scene.next_frame(), None);
    assert!(matches!(scene.primitives.as_slice(), [Primitive::Quad { rect, .. }] if *rect == rail));
}

// D-0007: a control that emits no pixel must not keep the frame loop alive.
// Time still passes for it, so it is where it should be when it returns.
#[test]
fn a_moving_slime_outside_the_view_requests_no_frame_and_catches_up() {
    use std::time::Instant;
    type State = (motion::Marker, SwitchState);
    let theme = Theme {
        regular: Some(Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
        ..Theme::dark()
    };
    let view = Rect::new(0., 0., 320., 200.);
    let (inside, outside) = (view.at(0., 0., 320., 58.), view.at(0., 400., 320., 58.));
    let t0 = Instant::now();
    for kind in [Marker, Segments, Pull] {
        let mut s = Scene::<Action>::default();
        let mut paint = |state: &mut State, at: u64, bounds: Rect, selected: usize| {
            s.reset_at(view, t0 + ms(at));
            match kind {
                Marker => state.0.paint(
                    &mut s,
                    bounds,
                    Rect::new(4. + selected as f32 * 78., 4., 78., 50.),
                    Brush {
                        ink: theme.accent,
                        radius: theme.radius,
                    },
                    &Slime::DEFAULT,
                    false,
                ),
                Segments => Tabs::segmented(&LABELS, selected, &mut state.0, &theme)
                    .on_select(Action::Choose)
                    .paint(&mut s, bounds),
                Pull => Switch::new(Action::Toggle, selected == 1, &theme)
                    .state(&mut state.1)
                    .interaction(Interaction::Both)
                    .gesture(Gesture {
                        settle: ms(1700),
                        ..Gesture::default()
                    })
                    .labels(["A", "B"])
                    .carry(Seat::Right)
                    .free_only()
                    .motion(&motion::Pull::DEFAULT)
                    .paint(&mut s, bounds),
            }
            (s.next_frame(), picture(&s))
        };
        let mut hidden = State::default();
        assert_eq!(paint(&mut hidden, 0, inside, 0).0, None);
        assert!(
            paint(&mut hidden, 0, inside, 1).0.is_some(),
            "{kind:?} starts in view"
        );
        for at in [16, 300] {
            let (frame, drawn) = paint(&mut hidden, at, outside, 1);
            assert_eq!(
                frame, None,
                "{kind:?} asked for a frame while hidden at {at}"
            );
            assert!(drawn.is_empty(), "{kind:?} drew while hidden");
        }
        // Back in view mid-flight: it resumes from the elapsed time, not from where it left.
        let (resumed, moving) = paint(&mut hidden, 600, inside, 1);
        assert!(resumed.is_some(), "{kind:?} resumes");
        let mut seen = State::default();
        paint(&mut seen, 0, inside, 0);
        paint(&mut seen, 0, inside, 1);
        assert_eq!(
            moving,
            paint(&mut seen, 600, inside, 1).1,
            "{kind:?} lost time while hidden"
        );
        // Hidden through the landing: at rest when it returns, with no frame.
        paint(&mut hidden, 700, outside, 1);
        let (landed, rest) = paint(&mut hidden, 5_000, inside, 1);
        assert_eq!(landed, None, "{kind:?} still moving after its duration");
        assert_eq!(
            rest,
            paint(&mut State::default(), 5_000, inside, 1).1,
            "{kind:?} landing after hiding"
        );
    }
}

#[test]
fn one_inward_drag_consumes_one_choice_even_before_another_frame() {
    let mut h = lab(Pull, 0);
    for (dx, dy, expected) in [(-40., 0., 0), (28., 44., 0), (24., 1., 1)] {
        h.press(xen::Pointer::Mouse, 70., 29.);
        h.move_to(xen::Pointer::Mouse, 70. + dx, 29. + dy);
        h.release(xen::Pointer::Mouse, 70. + dx, 29. + dy);
        assert_eq!(h.app().selected, expected);
    }
    h.click(70., 29.);
    assert_eq!(h.app().selected, 1);
    h.frame();
    h.advance(ms(500));
    h.click(70., 29.);
    assert_eq!(h.app().selected, 1);
    h.advance(ms(1200));
    assert_eq!(h.frame(), None);
    h.click(70., 29.);
    assert_eq!(h.app().selected, 0);
}
