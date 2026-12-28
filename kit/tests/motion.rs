#![cfg(not(target_os = "android"))]

use std::time::Duration;
use xen::{
    Element, Event, Headless, KeyValue, Keystroke, NamedKey, Pointer, Primitive, Rect, Render,
    Role, Scene, Value,
};
use xen_kit::{
    Gesture, Interaction, Seat, Switch, SwitchState, Theme,
    motion::{Brush, Marker, Pull, Slide, Slime, Snap, Style, Timing},
};

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

#[derive(Default, Clone, Copy)]
enum Look {
    #[default]
    Slide,
    Slime,
    Pull,
    Snap,
}
#[derive(Default)]
struct Track {
    marker: Marker,
    look: Look,
    slide: Slide,
    slime: Slime,
    pull: Pull,
    chosen: bool,
    reduced: bool,
    thin: bool,
}
impl Render for Track {
    type Action = ();
    fn render(&mut self, s: &mut Scene<()>, view: Rect) -> Option<Duration> {
        let style: &dyn Style<()> = match self.look {
            Look::Slide => &self.slide,
            Look::Slime => &self.slime,
            Look::Pull => &self.pull,
            Look::Snap => &Snap,
        };
        let target = Rect::new(
            if self.chosen { 160. } else { 0. },
            8.,
            80.,
            if self.thin { 3. } else { 40. },
        );
        self.marker.paint(
            s,
            view,
            target,
            Brush {
                ink: 0xffffff,
                radius: 5.,
            },
            style,
            self.reduced,
        );
        s.control(view, ());
        None
    }
    fn event(&mut self, _: (), event: Event) -> bool {
        if event == Event::Press {
            self.chosen = !self.chosen;
            true
        } else {
            false
        }
    }
}
fn track(look: Look) -> Headless<Track> {
    let mut h = Headless::new(
        Track {
            look,
            ..Track::default()
        },
        240,
        56,
    );
    assert_eq!(h.frame(), None);
    h
}
fn left(h: &Headless<Track>) -> f32 {
    let [Primitive::Quad { rect, .. }] = h.scene().primitives.as_slice() else {
        panic!("expected one sliding marker")
    };
    rect.x
}
#[test]
fn a_runtime_style_swap_keeps_phase_and_each_new_speed_owns_its_deadline() {
    let mut h = track(Look::Slide);
    h.app_mut().slide.timing = Timing {
        duration: ms(200),
        interval: ms(35),
    };
    h.click(20., 24.);
    assert_eq!(h.frame(), Some(ms(35)));
    h.advance(ms(100));
    h.frame();
    assert_eq!(left(&h), 80.);
    h.app_mut().slide.ease = |p| p * p;
    h.frame();
    assert_eq!(left(&h), 40.);
    for (look, half) in [(Look::Slime, 575), (Look::Pull, 850)] {
        let mut reference = track(look);
        reference.click(20., 24.);
        reference.frame();
        reference.advance(ms(half));
        reference.frame();
        h.app_mut().look = look;
        h.frame();
        assert_eq!(h.pixels(), reference.pixels());
    }
    h.app_mut().pull.timing.duration = ms(90);
    h.frame();
    h.advance(ms(44));
    h.frame();
    assert_eq!(h.scene().next_frame(), Some(ms(1)));
    h.advance(ms(1));
    assert_eq!(h.frame(), None);
    h.click(20., 24.);
    h.frame();
    h.advance(ms(15));
    h.app_mut().look = Look::Snap;
    assert_eq!(h.frame(), None);
    assert_eq!(left(&h), 0.);
    h.app_mut().look = Look::Slime;
    assert_eq!(h.frame(), None);
}

#[test]
fn configured_drop_counts_change_geometry_without_an_implicit_twelve_drop_limit() {
    for look in [Look::Slime, Look::Pull] {
        let mut h = track(look);
        for count in [0, 1, 12, 39] {
            h.app_mut().slime.drops.count = count;
            h.app_mut().pull.drops.count = count;
            h.frame();
            assert_eq!(h.scene().goo_shapes.len(), 1 + count);
            h.click(20., 24.);
            h.frame();
            h.advance(ms(300));
            h.frame();
            let with_drops = h.pixels().to_vec();
            h.app_mut().slime.drops.count = 0;
            h.app_mut().pull.drops.count = 0;
            h.frame();
            if count != 0 {
                assert_ne!(with_drops, h.pixels());
            }
            h.app_mut().reduced = true;
            assert_eq!(h.frame(), None);
            h.app_mut().reduced = false;
        }
    }
}

#[test]
fn rail_cutoff_and_cadence_come_from_the_selected_style() {
    let mut h = track(Look::Slime);
    h.app_mut().thin = true;
    h.app_mut().slime.rail.timing = Timing {
        duration: ms(80),
        interval: ms(12),
    };
    h.app_mut().slime.rail.drops = 3;
    h.frame();
    h.click(20., 24.);
    assert_eq!(h.frame(), Some(ms(12)));
    h.advance(ms(40));
    h.frame();
    assert_eq!(h.scene().goo_shapes.len(), 4);
    h.advance(ms(40));
    assert_eq!(h.frame(), None);
    assert_eq!(left(&h), 160.);
    h.app_mut().slime.rail.threshold = 2.;
    h.app_mut().slime.timing = Timing::millis(25);
    h.click(20., 24.);
    h.frame();
    h.advance(ms(24));
    h.frame();
    assert_eq!(h.scene().next_frame(), Some(ms(1)));
    h.advance(ms(1));
    assert_eq!(h.frame(), None);
}

#[derive(Default)]
struct Choice {
    state: SwitchState,
    on: bool,
    labels: bool,
    carry: Option<Seat>,
    mode: Interaction,
    parent: bool,
    gesture: Gesture,
    scrolls: usize,
}
impl Render for Choice {
    type Action = usize;
    fn render(&mut self, s: &mut Scene<usize>, r: Rect) -> Option<Duration> {
        if self.parent {
            s.on_scroll(r, 1);
        }
        let t = Theme::dark();
        let slide = Slide::default();
        let mut switch = Switch::new(0, self.on, &t)
            .named("Choice")
            .state(&mut self.state)
            .interaction(self.mode)
            .gesture(self.gesture)
            .motion(&slide);
        if self.labels {
            switch = switch.labels(["One", "Two"]);
        }
        if let Some(seat) = self.carry {
            switch = switch.carry(seat).free_only();
        }
        switch.paint(s, r);
        None
    }
    fn event(&mut self, id: usize, event: Event) -> bool {
        if id == 1 && matches!(event, Event::Scroll(_)) {
            self.scrolls += 1;
            return true;
        }
        id == 0 && self.state.handle(&event, &mut self.on)
    }
}
#[test]
fn labels_and_fixed_seats_do_not_require_drag_or_a_pull_painter() {
    for labels in [false, true] {
        for carry in [None, Some(Seat::Left), Some(Seat::Right)] {
            let mut h = Headless::new(
                Choice {
                    labels,
                    carry,
                    ..Choice::default()
                },
                300,
                58,
            );
            h.frame();
            assert_eq!(
                h.scene().target(40., 22.).is_some(),
                carry != Some(Seat::Left)
            );
            assert_eq!(
                h.scene().target(250., 22.).is_some(),
                carry != Some(Seat::Right)
            );
            assert!(h.click_on(Role::Switch, "Choice"));
            h.frame();
            assert_eq!(
                h.find(Role::Switch, "Choice").unwrap().value,
                Value::On(true)
            );
            h.advance(ms(180));
            assert_eq!(h.frame(), None);
            let t = Theme::dark();
            if !labels && carry.is_none() {
                assert_eq!(h.pixels()[29 * 300 + 150] & 0xffffff, t.accent_hover);
                assert_eq!(h.pixels()[29 * 300 + 271] & 0xffffff, t.on_accent);
            }
            h.leave(Pointer::Mouse, 300., 58.);
            h.frame();
            let x = if carry == Some(Seat::Left) { 75 } else { 215 };
            assert_eq!(
                h.pixels()[13 * 300 + x] & 0xffffff,
                t.accent,
                "labels={labels} seat={carry:?}"
            );
        }
    }
}
#[test]
fn a_parent_scroll_keeps_the_drag_but_focused_arrows_still_operate_both() {
    let mut h = Headless::new(
        Choice {
            mode: Interaction::Both,
            parent: true,
            ..Choice::default()
        },
        240,
        90,
    );
    h.frame();
    let p = Pointer::Mouse;
    h.press(p, 20., 10.);
    h.move_to(p, 75., 65.);
    h.release(p, 75., 65.);
    assert!(h.app().scrolls > 0);
    assert!(!h.app().on);
    h.key(Keystroke::new(KeyValue::Named(NamedKey::Tab)));
    h.frame();
    h.key(Keystroke::new(KeyValue::Named(NamedKey::ArrowRight)));
    assert!(h.app().on);
}
#[test]
fn a_drag_started_while_locked_cannot_activate_after_unlock_or_override_a_correction() {
    let mut h = Headless::new(
        Choice {
            mode: Interaction::Both,
            gesture: Gesture {
                settle: ms(80),
                ..Gesture::default()
            },
            ..Choice::default()
        },
        240,
        58,
    );
    h.frame();
    h.click(10., 20.);
    h.frame();
    h.press(Pointer::Mouse, 190., 20.);
    h.advance(ms(90));
    h.frame();
    h.release(Pointer::Mouse, 100., 20.);
    assert!(h.app().on);
    h.click(10., 20.);
    h.frame();
    assert!(!h.app().on);
    h.app_mut().on = true;
    assert_eq!(h.frame(), None);
    assert_eq!(
        h.find(Role::Switch, "Choice").unwrap().value,
        Value::On(true)
    );
}

#[test]
fn selection_rail_replaces_the_row_fill_and_follows_scroll_without_restarting() {
    #[derive(Default)]
    struct Rows {
        selected: usize,
        marker: Marker,
        scroll: xen::ListState,
        hidden: bool,
        nested: usize,
    }
    impl Render for Rows {
        type Action = usize;
        fn render(&mut self, s: &mut Scene<usize>, view: Rect) -> Option<Duration> {
            let bounds = if self.hidden {
                view.at(0., -200., view.w, view.h)
            } else {
                view
            };
            xen_kit::List::new(100, &mut self.scroll, 100, 40., &Theme::dark())
                .selected(Some(self.selected))
                .marker(&mut self.marker)
                .thickness(6.)
                .motion(&Slide::default())
                .on_select(|i| i)
                .row(|s, row| s.control(row.bounds.at(0., 0., 8., row.bounds.h), 101))
                .paint(s, bounds);
            None
        }
        fn event(&mut self, i: usize, event: Event) -> bool {
            if i == 100 {
                return xen_kit::List::scrolled(&event, &mut self.scroll);
            }
            if event != Event::Press {
                return false;
            }
            if i == 101 {
                self.nested += 1;
                return true;
            }
            self.selected = i;
            true
        }
    }
    let mut h = Headless::new(Rows::default(), 100, 120);
    let ink = Theme::dark().selected;
    h.frame();
    let pixel = |h: &mut Headless<Rows>, x: usize, y: usize| h.pixels()[y * 100 + x] & 0xffffff;
    assert_eq!(pixel(&mut h, 3, 20), ink);
    assert_ne!(pixel(&mut h, 9, 20), ink);
    h.click(3., 60.);
    assert_eq!(h.app().nested, 1);
    assert_eq!(h.app().selected, 0);
    h.click(50., 100.);
    h.leave(Pointer::Mouse, 100., 120.);
    h.frame();
    h.app_mut().hidden = true;
    h.advance(ms(40));
    assert_eq!(h.frame(), None);
    h.app_mut().hidden = false;
    h.advance(ms(50));
    h.frame();
    assert_eq!(pixel(&mut h, 3, 60), ink);
    assert_ne!(pixel(&mut h, 3, 100), ink);
    h.wheel(50., 20., xen::Scroll::Pixels(20.));
    h.frame();
    assert_eq!(pixel(&mut h, 3, 30), ink);
    h.advance(ms(90));
    assert_eq!(h.frame(), None);
    assert_eq!(pixel(&mut h, 3, 80), ink);
    assert_eq!(h.scene().target(20., 80.), Some(2));
    h.click(3., 80.);
    assert_eq!(h.app().nested, 2);
    assert_eq!(h.app().selected, 2);
    // Both endpoints are now far outside a still-visible list viewport.
    h.app_mut().selected = 20;
    h.frame();
    h.advance(ms(180));
    h.frame();
    h.app_mut().selected = 21;
    assert_eq!(
        h.frame(),
        None,
        "a completely clipped rail kept the host awake"
    );
    h.advance(ms(90));
    h.wheel(50., 20., xen::Scroll::Pixels(780.));
    h.frame();
    assert_eq!(pixel(&mut h, 3, 28), ink);
    h.advance(ms(90));
    assert_eq!(h.frame(), None);
    assert_eq!(pixel(&mut h, 3, 65), ink);
    // An invisible leg with a visible queued destination needs one wakeup,
    // not a tick every frame and not an indefinite wait for external input.
    h.app_mut().selected = 30;
    h.frame();
    h.advance(ms(180));
    h.frame();
    h.app_mut().selected = 31;
    assert_eq!(h.frame(), None);
    h.advance(ms(30));
    h.app_mut().selected = 20;
    assert_eq!(h.frame(), Some(ms(150)));
    h.advance(ms(150));
    assert!(h.frame().is_some());
    h.advance(ms(180));
    assert_eq!(h.frame(), None);
    assert_eq!(pixel(&mut h, 3, 20), ink);
}

#[test]
fn a_strip_rail_preserves_child_activation_reveal_and_manual_scroll() {
    #[derive(Default)]
    struct Bar {
        selected: usize,
        marker: Marker,
        scroll: xen_kit::StripState,
    }
    impl Render for Bar {
        type Action = usize;
        fn render(&mut self, s: &mut Scene<usize>, r: Rect) -> Option<Duration> {
            xen_kit::Strip::new(9, &mut self.scroll, &[50., 75., 40.], 5., 10.)
                .selected(Some(self.selected))
                .marker(&mut self.marker, &Theme::dark())
                .thickness(4.)
                .motion(&Slime::DEFAULT)
                .item(|s, item| s.control(item.bounds, item.index))
                .paint(s, r);
            None
        }
        fn event(&mut self, i: usize, event: Event) -> bool {
            if i == 9 {
                return xen_kit::Strip::scrolled(&event, &mut self.scroll);
            }
            if event != Event::Press {
                return false;
            }
            self.selected = i;
            true
        }
    }
    let mut h = Headless::new(Bar::default(), 100, 40);
    h.frame();
    h.click(90., 38.);
    assert_eq!(h.app().selected, 1);
    h.frame();
    assert_eq!(h.app().scroll.range().offset(), 30.);
    let flags: Vec<_> = h
        .scene()
        .described()
        .iter()
        .filter(|d| d.role == Role::ListItem)
        .map(|d| d.value)
        .collect();
    assert_eq!(flags, [Value::Selected(false), Value::Selected(true)]);
    h.advance(ms(210));
    h.frame();
    assert!(h.wheel_by(80., 38., (40., 0.), true));
    h.frame();
    assert_eq!(h.app().scroll.range().offset(), 70.);
    h.advance(ms(210));
    assert_eq!(h.frame(), None);
    assert_eq!(h.app().scroll.range().offset(), 70.);
    assert_eq!(h.pixels()[38 * 100 + 10] & 0xffffff, Theme::dark().selected);
    h.click(90., 38.);
    h.frame();
    assert_eq!(h.app().selected, 2);
    assert_eq!(h.app().scroll.range().offset(), 75.);
    h.wheel(20., 20., xen::Scroll::Home);
    h.frame();
    assert_eq!(h.app().scroll.range().offset(), 0.);
    h.click(25., 38.);
    assert_eq!(h.app().selected, 0);
}

#[test]
fn a_plain_labelled_switch_honours_the_same_appearance_scale_as_a_transfer() {
    struct Labels(Theme);
    impl Render for Labels {
        type Action = ();
        fn render(&mut self, s: &mut Scene<()>, r: Rect) -> Option<Duration> {
            Switch::new((), false, &self.0)
                .labels(["North", "South"])
                .appearance(xen_kit::SwitchLook {
                    scale: 1.5,
                    foreground: |_| 0xabcdef,
                    ..Default::default()
                })
                .paint(s, r);
            None
        }
    }
    let theme = Theme {
        regular: Some(xen::Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
        ..Theme::dark()
    };
    let mut h = Headless::new(Labels(theme), 320, 58);
    h.frame();
    let s = h.scene();
    let caption = s.primitives.iter().find_map(|p| match p {
        Primitive::Text {
            range, size, color, ..
        } if &s.text[range.clone()] == "North" => Some((*size, *color)),
        _ => None,
    });
    assert_eq!(caption, Some((24., 0xabcdef)));
    assert_eq!(
        h.find(Role::Switch, "North").unwrap().value,
        Value::On(false)
    );
}

#[test]
fn rebinding_a_marker_discards_the_in_flight_identity() {
    let mut h = track(Look::Slide);
    h.click(15., 25.);
    h.frame();
    h.advance(ms(60));
    h.frame();
    assert!(h.app().marker.moving());
    h.app_mut().marker.reset();
    assert_eq!(h.frame(), None);
    assert!(!h.app().marker.moving());
    assert_eq!(left(&h), 160.);
}

#[test]
fn a_hovered_destination_does_not_cover_the_travelling_tab_marker() {
    #[derive(Default)]
    struct Tabs {
        marker: Marker,
        index: usize,
    }
    impl Render for Tabs {
        type Action = usize;
        fn render(&mut self, s: &mut Scene<usize>, r: Rect) -> Option<Duration> {
            xen_kit::Tabs::new(&["A", "B"], self.index, &Theme::dark())
                .marker(&mut self.marker)
                .motion(&Slime::DEFAULT)
                .on_select(|i| i)
                .paint(s, r);
            None
        }
        fn event(&mut self, i: usize, event: Event) -> bool {
            if event != Event::Press {
                return false;
            }
            self.index = i;
            true
        }
    }
    let mut h = Headless::new(Tabs::default(), 240, 48);
    h.frame();
    h.click(180., 24.);
    h.frame();
    h.advance(ms(575));
    h.frame();
    assert_eq!(h.scene().feedback.hovered, Some(1));
    let pixels = h.pixels();
    for x in [114, 126] {
        assert_eq!(pixels[24 * 240 + x] & 0xffffff, Theme::dark().selected);
    }
}

#[test]
fn drop_layout_and_cutoffs_change_the_emitted_geometry() {
    let mut h = track(Look::Slime);
    h.app_mut().slime.drops.count = 9;
    h.app_mut().slime.drops.row_count = 3;
    h.frame();
    let shapes = &h.scene().goo_shapes;
    let rows = [1, 4, 7].map(|i| {
        let r = shapes[i].0;
        r.y + r.h / 2.
    });
    assert_eq!(rows, [24., 28., 32.]);
    h.app_mut().slime.goo.min_blob = 13.;
    h.frame();
    assert_eq!(h.scene().goo_shapes.len(), 1);
    h.app_mut().slime.goo.min_bar = 100.;
    h.frame();
    assert!(h.scene().primitives.is_empty());
    h.app_mut().thin = true;
    h.app_mut().slime.rail.roundness = 0.;
    h.frame();
    let [Primitive::Quad { radii, .. }] = h.scene().primitives.as_slice() else {
        panic!("resting rail");
    };
    assert_eq!(radii.0, [0.; 4]);
}

#[test]
fn a_custom_control_can_measure_shorten_and_reuse_a_word_through_the_public_api() {
    use xen_kit::motion::{Exchange, Frame, Word};
    struct Caption {
        theme: Theme,
        word: Word,
        short: bool,
    }
    impl Render for Caption {
        type Action = ();
        fn render(&mut self, s: &mut Scene<()>, r: Rect) -> Option<Duration> {
            let t = &self.theme;
            let measure = |ch| t.strong_label(ch, t.text).measure_in(s).width;
            let room = if self.short {
                measure("N") + measure("…")
            } else {
                r.w
            };
            self.word.layout(s, t, "North", room, 1., '…');
            let run = Exchange {
                outgoing: &[],
                incoming: self.word.glyphs(),
                bounds: r,
                theme: t,
                scale: 1.,
                on_ink: t.on_selected,
                pickup: 0.5,
            };
            let f = Frame::rest(
                r,
                Brush {
                    ink: t.selected,
                    radius: t.radius,
                },
            );
            run.draw(s, f, Some(r));
            None
        }
    }
    let theme = Theme {
        regular: Some(xen::Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
        ..Theme::dark()
    };
    let mut h = Headless::new(
        Caption {
            theme,
            word: Word::default(),
            short: true,
        },
        240,
        52,
    );
    h.frame();
    assert_eq!(h.scene().text, "N…");
    let g = h.app().word.glyphs();
    assert!((g[0].x + g[1].width / 2.).abs() < 0.001);
    assert!((g[1].x - g[0].width / 2.).abs() < 0.001);
    h.app_mut().short = false;
    h.frame();
    assert_eq!(h.scene().text, "North");
}

#[test]
fn segmented_chrome_accepts_custom_padding_type_and_contrast_without_motion() {
    struct Options(Theme);
    impl Render for Options {
        type Action = usize;
        fn render(&mut self, s: &mut Scene<usize>, r: Rect) -> Option<Duration> {
            xen_kit::Tabs::new(&["Left", "Right"], 99, &self.0)
                .appearance(xen_kit::TabLook::Segmented)
                .segment_look(xen_kit::SegmentLook {
                    pad: 10.,
                    scale: 1.25,
                    foreground: |_| 0x00aabb,
                })
                .on_select(|i| i)
                .paint(s, r);
            None
        }
    }
    let theme = Theme {
        regular: Some(xen::Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
        ..Theme::dark()
    };
    let mut h = Headless::new(Options(theme), 300, 60);
    assert_eq!(h.frame(), None);
    assert_eq!(h.scene().target(9., 25.), None);
    assert_eq!(
        h.scene().target_with_bounds(10., 25.),
        Some((0, Rect::new(10., 10., 140., 40.)))
    );
    assert_eq!(
        h.find(Role::Tab, "Left").unwrap().value,
        Value::Selected(true)
    );
    assert!(h.scene().primitives.iter().any(|p| matches!(
        p,
        Primitive::Text {
            size: 20.,
            color: 0x00aabb,
            ..
        }
    )));
}

#[test]
fn changing_recoil_or_strand_waves_repaints_without_advancing_the_clock() {
    let mut h = track(Look::Slime);
    h.click(10., 20.);
    h.frame();
    h.advance(ms(740));
    h.frame();
    let elastic = h.pixels().to_vec();
    h.app_mut().slime.curves.recoil.strength = 0.;
    h.frame();
    assert_ne!(h.pixels(), elastic);
    let mut p = track(Look::Pull);
    p.click(10., 20.);
    p.frame();
    p.advance(ms(310));
    p.frame();
    let before = p.scene().goo_shapes.clone();
    p.app_mut().pull.pulses.sway.amplitude = 10.;
    p.app_mut().pull.tongue.lobes = 0;
    p.frame();
    assert_eq!(before.len() - p.scene().goo_shapes.len(), 7);
    assert_ne!(before[9].0.y, p.scene().goo_shapes[2].0.y);
}

#[test]
fn bubble_ink_is_a_parameter_not_the_switch_value() {
    struct Transfer {
        state: SwitchState,
        style: Pull,
        theme: Theme,
        on: bool,
    }
    impl Render for Transfer {
        type Action = ();
        fn render(&mut self, s: &mut Scene<()>, r: Rect) -> Option<Duration> {
            Switch::new((), self.on, &self.theme)
                .state(&mut self.state)
                .labels(["A", "B"])
                .carry(Seat::Right)
                .motion(&self.style)
                .paint(s, r);
            None
        }
        fn event(&mut self, _: (), event: Event) -> bool {
            self.state.handle(&event, &mut self.on)
        }
    }
    let theme = Theme {
        regular: Some(xen::Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
        ..Theme::dark()
    };
    let mut h = Headless::new(
        Transfer {
            state: SwitchState::default(),
            style: Pull::default(),
            theme,
            on: false,
        },
        320,
        58,
    );
    h.frame();
    h.click(30., 25.);
    h.frame();
    h.advance(ms(884));
    h.frame();
    let original = h.pixels().to_vec();
    h.app_mut().style.bubbles.shadow_ink = 0xff0033;
    h.app_mut().style.bubbles.shadow = 0.;
    h.frame();
    assert!(h.scene().primitives.iter().any(|p| matches!(
        p,
        Primitive::Quad {
            color: 0xff0033,
            ..
        }
    )));
    assert_ne!(h.pixels(), original);
    assert!(h.app().on);
}
