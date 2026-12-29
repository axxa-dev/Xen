//! One window shown in several places at once (D-0057), through the public window-free host.
#![cfg(not(target_os = "android"))]

mod places;

use places::*;
use std::time::Duration;
use xen::{
    CarryPhase, Cursor, Did, Headless, KeyValue, Keystroke, Modifiers, NamedKey, Pointer, Rect,
    Scroll, WindowCommand, clipboard,
};

#[test]
fn one_that_opens_after_the_scene_that_shows_it_is_seen_there_once_it_is_composed() {
    let mut app = App::new();
    app.part(0).shows.push(Again(1, HOME));
    let mut host = host(app);
    host.app_mut()
        .parts
        .insert(1, Part::new(At::Alone, 0x203040));
    settle(&mut host);
    assert_eq!(pixel(&mut host, 150, 60), 0x203040);

    // One that stands nowhere and never did has no size to be shown at, and nobody waits for it.
    host.app_mut().parts.remove(&1);
    settle(&mut host);
    host.app_mut()
        .parts
        .insert(1, Part::new(At::Inside, 0x304050));
    settle(&mut host);
    assert_eq!(pixel(&mut host, 150, 60), 0x101010);
}

#[test]
fn it_is_seen_in_every_place_and_composed_once_for_all() {
    let mut host = host(App::shared());
    let (left, right) = (seat(&host, 2), seat(&host, 3));
    assert_eq!(left.quads(0x203040), [Rect::new(0., 0., 160., 140.)]);
    assert_eq!(right.quads(0x203040), [Rect::new(0., 15., 80., 70.)]);
    assert_eq!(left.quads(0x00ff00), [Rect::new(20., 20., 40., 20.)]);
    assert_eq!(right.quads(0x00ff00), [Rect::new(10., 25., 20., 10.)]);
    assert_eq!(pixel(&mut host, 170, 80), 0x203040);

    // Something in it changes: it is composed once, and what is around it not at all.
    let composed = |host: &Headless<App>| [0, 1, 2, 3].map(|id| host.app().parts[&id].composed);
    let (before, numbers) = (composed(&host), (left.frame(), right.frame()));
    host.app_mut().part(1).ink = 0x708090;
    host.click(115., 35.);
    settle(&mut host);
    let after = composed(&host);
    assert_eq!(after[1], before[1] + 1, "{before:?} {after:?}");
    assert_eq!(after[2..], before[2..]);
    assert_eq!(
        (left.frame(), right.frame()),
        (numbers.0 + 1, numbers.1 + 1)
    );
    assert_eq!(left.quads(0x708090).len(), 1);
    assert_eq!(right.quads(0x708090).len(), 1);
    assert_eq!(pixel(&mut host, 170, 80), 0x708090);
}

#[test]
fn what_is_done_in_any_place_is_done_to_it() {
    let mut host = host(App::shared());
    let (left, right) = (seat(&host, 2), seat(&host, 3));
    left.click((40., 30.));
    right.click((20., 30.));
    host.frame();
    host.click(120., 35.);
    assert_eq!(host.app().parts[&1].presses, 3);
    // The bars beside it are nobody's.
    right.click((20., 12.));
    right.click((20., 90.));
    host.frame();
    assert_eq!(host.app().parts[&1].presses, 3);
    // The pointer has the shape it asks for there.
    left.moved((40., 30.));
    settle(&mut host);
    assert_eq!(left.cursor.get(), Cursor::Pointer);
    assert_eq!(right.cursor.get(), Cursor::Default);
}

#[test]
fn everybody_types_in_it() {
    let mut host = host(App::shared());
    let (left, right) = (seat(&host, 2), seat(&host, 3));
    // A press in the field gives it the keyboard of whoever pressed.
    left.act(Did::Focused(true));
    left.click((60., 74.));
    left.typed("a");
    host.frame();
    let told = host.app_mut().told();
    assert!(
        told.ends_with(&["2: no keyboard".into(), "1: keyboard".into()]),
        "{told:?}"
    );
    assert!(host.app().state(1).focused && host.app().state(2).active);
    assert!(!host.app().state(3).active);
    right.click((30., 52.));
    right.act(Did::Focused(true));
    right.typed("b");
    host.frame();
    host.focus(true);
    host.click(130., 57.);
    host.type_text("c");
    settle(&mut host);
    assert_eq!(host.app().text(1), "abc");
    // It lost nothing meanwhile, and does not as long as one of them is there.
    host.app_mut().told();
    left.act(Did::Focused(false));
    host.frame();
    host.focus(false);
    assert!(host.app().parts[&1].typing);
    assert!(host.app().state(1).focused);
    right.typed("d");
    host.frame();
    assert_eq!(host.app().text(1), "abcd");
    right.act(Did::Focused(false));
    host.frame();
    assert!(!host.app().state(1).focused && !host.app().state(3).active);
    let told = host.app_mut().told();
    assert_eq!(told, ["1: blur", "1: no keyboard"]);
}

#[test]
fn whoever_leaves_it_in_one_place_leaves_it_there_alone() {
    let mut host = host(App::shared());
    let (left, right) = (seat(&host, 2), seat(&host, 3));
    for (one, at) in [(&left, (60., 74.)), (&right, (30., 52.))] {
        one.act(Did::Focused(true));
        one.click(at);
        one.typed("a");
        host.frame();
    }
    host.app_mut().told();
    host.turn_to(Some(Window(1)));
    host.command(WindowCommand::Leave);
    host.turn_to(None);
    // The last to type in it is the one who leaves.
    assert_eq!(host.app_mut().told(), ["3: keyboard"]);
    right.typed("b");
    left.typed("c");
    settle(&mut host);
    assert_eq!(host.app().text(1), "aac");
}

#[test]
fn what_one_composes_and_another_types_is_all_there() {
    let mut host = host(App::shared());
    let (left, right) = (seat(&host, 2), seat(&host, 3));
    for (one, at) in [(&left, (60., 74.)), (&right, (30., 52.))] {
        one.act(Did::Focused(true));
        one.click(at);
    }
    host.frame();
    left.act(Did::Composing("k".into()));
    host.frame();
    right.typed("x");
    host.frame();
    left.act(Did::Composing("ka".into()));
    host.frame();
    assert_eq!(host.app().text(1), "xka");
    left.act(Did::Composed("か".into()));
    host.frame();
    assert_eq!(host.app().text(1), "xか");
}

#[test]
fn one_can_look_at_it_without_reaching_it() {
    let mut app = App::shared();
    app.part(3).inert = true;
    let mut host = host(app);
    let (left, right) = (seat(&host, 2), seat(&host, 3));
    right.act(Did::Focused(true));
    right.click((20., 30.));
    right.click((30., 52.));
    right.typed("x");
    right.named(NamedKey::Tab);
    host.frame();
    assert_eq!((host.app().parts[&1].presses, host.app().text(1)), (0, ""));
    assert!(!host.app().state(1).focused);
    host.app_mut().part(1).ink = 0x708090;
    left.click((40., 30.));
    settle(&mut host);
    assert_eq!(right.quads(0x708090).len(), 1);
}

#[test]
fn a_press_elsewhere_takes_only_that_keyboard_away() {
    let mut app = App::shared();
    app.part(2).button = Some(Rect::new(150., 130., 10., 10.));
    // It lies over the window it shows.
    app.part(2).shows.clear();
    app.part(2)
        .shows
        .push(Again(1, Rect::new(0., 0., 160., 120.)));
    let mut host = host(app);
    let left = seat(&host, 2);
    left.act(Did::Focused(true));
    left.click((60., 62.));
    host.frame();
    host.focus(true);
    host.click(130., 57.);
    host.app_mut().told();
    left.click((155., 135.));
    left.typed("x");
    host.type_text("y");
    settle(&mut host);
    assert_eq!(host.app().text(1), "y");
    let told = host.app_mut().told();
    assert_eq!(told, ["2: keyboard", "2: Enter", "2: press"]);
}

#[test]
fn who_takes_the_window_around_it_by_its_frame_goes_on_writing_in_it() {
    // It stood there first, and is a window of the desktop now, or stands nowhere: there it is only mirrored.
    for at in [At::Alone, At::Inside] {
        let mut app = App::shared();
        app.part(0).caption = true;
        let mut host = host(app);
        host.app_mut().part(1).at = at;
        host.app_mut().part(0).shows = vec![Again(1, HOME)];
        settle(&mut host);
        host.focus(true);
        host.click(130., 57.);
        host.type_text("a");
        host.app_mut().told();
        // The caption moves the one around it, and an edge sizes that.
        for (x, y) in [(150., 5.), (1., 60.)] {
            host.press(Pointer::Mouse, x, y);
            host.release(Pointer::Mouse, x, y);
            host.frame();
            host.type_text("b");
        }
        let told = host.app_mut().told();
        assert!(
            !told.iter().any(|one| one.contains("keyboard")),
            "{at:?}: {told:?}"
        );
        assert_eq!(host.app().text(1), "abb", "{at:?}");
        // Beside the frame it is the one around it that is written in.
        host.click(60., 80.);
        let told = host.app_mut().told();
        assert!(
            told.contains(&"1: no keyboard".to_owned()),
            "{at:?}: {told:?}"
        );
    }
}

#[test]
fn a_person_who_goes_from_one_place_to_the_other_types_on_and_loses_no_press() {
    let mut app = App::new();
    app.parts.insert(1, Part::new(At::Inside, 0x203040));
    app.part(1).writes = true;
    app.part(0).shows.push(Whole(1, HOME));
    let mut clone = Part::new(At::Alone, 0x606060);
    clone.button = None;
    clone.shows.push(Again(1, Rect::new(0., 0., 80., 70.)));
    app.parts.insert(4, clone);
    let mut host = host(app);
    host.turn_to(Some(Window(4)));
    host.focus(true);
    host.click(35., 37.);
    host.type_text("a");
    settle(&mut host);
    assert_eq!(host.app().text(1), "a");

    // The system gives the keyboard to the window that is pressed, and first takes it from the other.
    for comes in [true, false] {
        host.app_mut().told();
        host.turn_to(None);
        host.press(Pointer::Mouse, 120., 35.);
        host.turn_to(Some(Window(4)));
        host.focus(false);
        host.turn_to(None);
        if comes {
            host.focus(true);
        } else {
            // It does not come: that is told, and later.
            settle(&mut host);
            host.advance(Duration::from_secs(1));
            settle(&mut host);
        }
        host.release(Pointer::Mouse, 120., 35.);
        let told = host.app_mut().told();
        if comes {
            assert_eq!(
                told,
                ["1: blur", "1: Enter", "1: press"],
                "never a word of the keyboard"
            );
            host.click(155., 57.);
            host.type_text("b");
            assert_eq!(host.app().text(1), "ab");
            host.focus(false);
            host.turn_to(Some(Window(4)));
            host.focus(true);
        } else {
            assert!(told.contains(&"1: no keyboard".to_owned()), "{told:?}");
            assert_eq!(told.last().unwrap(), "1: press");
        }
    }
}

#[test]
fn keys_have_the_modifiers_of_whoever_presses_them() {
    let mut host = host(App::shared());
    let (left, right) = (seat(&host, 2), seat(&host, 3));
    for (one, at) in [(&left, (60., 74.)), (&right, (30., 52.))] {
        one.act(Did::Focused(true));
        one.click(at);
    }
    host.frame();
    left.act(control(true));
    host.frame();
    host.app_mut().told();
    right.typed("g");
    host.frame();
    assert_eq!(host.app().text(1), "g");
    left.typed("g");
    host.frame();
    assert_eq!(host.app().text(1), "g");
    let told = host.app_mut().told();
    assert_eq!(told, ["1: no control", "1: control", "1: go"]);
}

#[test]
fn one_hand_holds_it_at_a_time() {
    let mut app = App::shared();
    app.part(1).knob = true;
    let mut host = host(app);
    let (left, right) = (seat(&host, 2), seat(&host, 3));
    left.button(true, (140., 20.));
    left.moved((130., 40.));
    host.frame();
    // The others are there meanwhile, with a button down or without, and with the wheel.
    right.moved((20., 30.));
    right.click((20., 30.));
    host.frame();
    host.move_to(Pointer::Mouse, 120., 35.);
    host.click(120., 35.);
    host.press(Pointer::Touch(1), 120., 35.);
    host.release(Pointer::Touch(1), 120., 35.);
    left.moved((120., 60.));
    left.button(false, (120., 60.));
    host.frame();
    let told = host.app_mut().told();
    assert_eq!(
        told,
        [
            "1: Start (70.0, 10.0)",
            "1: Move (65.0, 20.0)",
            "1: Move (60.0, 30.0)",
            "1: End (60.0, 30.0)",
        ]
    );
    // Then it is anybody's.
    right.click((20., 30.));
    host.frame();
    host.click(120., 35.);
    assert_eq!(host.app().parts[&1].presses, 2);
}

#[test]
fn the_last_that_came_is_the_one_that_is_over_it() {
    let mut host = host(App::shared());
    let left = seat(&host, 2);
    host.move_to(Pointer::Mouse, 120., 35.);
    left.moved((44., 30.));
    host.frame();
    assert_eq!(host.app_mut().told(), ["1: Enter"]);
    // Leaving is nothing to who came later.
    host.leave(Pointer::Mouse, 0., 0.);
    settle(&mut host);
    assert!(host.app_mut().told().is_empty());
    left.act(Did::Left {
        pointer: Pointer::Mouse,
    });
    host.frame();
    assert_eq!(host.app_mut().told(), ["1: Leave"]);
}

#[test]
fn a_hand_that_is_gone_holds_nothing() {
    type Goes = fn(&mut Headless<App>);
    let gone: [(&str, Goes); 4] = [
        ("nobody looks", |host| {
            let left = seat(host, 2);
            left.view.set(None);
            left.wake();
        }),
        ("the window closes", |host| {
            host.app_mut().parts.remove(&2);
            host.app_mut().seats.remove(&2);
        }),
        ("it is not shown there any more", |host| {
            host.app_mut().part(2).shows.clear();
            host.turn_to(Some(Window(2)));
            host.resize(160, 140);
            host.turn_to(None);
        }),
        ("the keyboard goes", |host| {
            seat(host, 2).act(Did::Focused(false))
        }),
    ];
    for (why, goes) in gone {
        let mut app = App::shared();
        app.part(1).knob = true;
        let mut host = host(app);
        let left = seat(&host, 2);
        left.act(Did::Focused(true));
        left.button(true, (140., 20.));
        host.frame();
        host.click(120., 35.);
        assert_eq!(host.app().parts[&1].presses, 0, "{why}");
        host.app_mut().told();
        goes(&mut host);
        settle(&mut host);
        let told = host.app_mut().told();
        assert!(
            told.contains(&"1: Cancel (70.0, 10.0)".into()),
            "{why}: {told:?}"
        );
        assert!(!host.app().state(1).focused, "{why}");
        host.click(120., 35.);
        assert_eq!(host.app().parts[&1].presses, 1, "{why}");
    }
}

#[test]
fn it_is_not_for_this_screen_alone_as_long_as_others_see_it() {
    let mut app = App::shared();
    app.part(3).shows.clear();
    let mut host = host(app);
    let away = |host: &Headless<App>| [0, 1, 2].map(|id| host.app().parts[&id].away);
    assert_eq!(away(&host), [false, true, true]);
    host.app_mut().parts.remove(&2);
    host.app_mut().seats.remove(&2);
    settle(&mut host);
    assert!(!host.app().parts[&1].away, "it is composed again");
    // And before anybody else sees anything of it.
    host.app_mut()
        .part(3)
        .shows
        .push(Again(1, Rect::new(0., 0., 80., 70.)));
    let before = host.app().parts[&1].composed;
    host.turn_to(Some(Window(3)));
    host.resize(80, 100);
    host.turn_to(None);
    settle(&mut host);
    assert!(host.app().parts[&1].away);
    assert_eq!(host.app().parts[&1].composed, before + 1);
}

#[test]
fn what_is_copied_goes_to_whoever_copied() {
    let mut host = host(App::shared());
    let left = seat(&host, 2);
    left.act(Did::Focused(true));
    left.click((60., 74.));
    left.typed("a");
    let letter = |held: &str| {
        left.act(control(true));
        left.typed(held);
        left.act(control(false));
    };
    letter("a");
    letter("c");
    host.frame();
    assert_eq!(*left.copied.borrow(), ["a"]);
    assert_eq!(clipboard::read(), None);
    // The desktop's own is asked for whoever is at it.
    host.focus(true);
    host.click(130., 57.);
    assert!(clipboard::write("home"));
    host.key(Keystroke::new(KeyValue::Character("v")).modifiers(Modifiers::CONTROL));
    *left.paste.borrow_mut() = Some("left".into());
    letter("v");
    host.frame();
    assert_eq!(host.app().text(1), "ahomeleft");
    assert_eq!(clipboard::read().as_deref(), Some("home"));
}

#[test]
fn the_tab_key_goes_through_a_mirror_and_stays_in_that_window() {
    let mut app = App::shared();
    app.part(2).button = Some(Rect::new(0., 130., 10., 10.));
    let mut host = host(app);
    let left = seat(&host, 2);
    left.act(Did::Focused(true));
    host.frame();
    host.app_mut().told();
    let focused = |host: &mut Headless<App>, of: u8| {
        host.turn_to((of != 0).then_some(Window(of)));
        let focused = host.scene().feedback.focused;
        host.turn_to(None);
        focused
    };
    // Its own button is first, then those of the window it shows, and then its own again.
    let stops = [
        (2, Id::Button),
        (1, Id::Button),
        (1, Id::Field),
        (2, Id::Button),
    ];
    for (of, stop) in stops {
        left.named(NamedKey::Tab);
        settle(&mut host);
        assert_eq!(focused(&mut host, of), Some(stop));
        assert_eq!(focused(&mut host, 0), None);
    }
    assert!(host.app().state(2).focused);
}

#[test]
fn what_is_carried_finds_a_place_in_a_mirror() {
    let mut app = App::shared();
    app.part(1).shelf = true;
    app.part(0)
        .shows
        .push(Again(1, Rect::new(0., 30., 40., 35.)));
    app.part(0).knob = true;
    let mut host = host(app);
    host.press(Pointer::Mouse, 70., 10.);
    host.app_mut().carries = true;
    host.move_to(Pointer::Mouse, 70., 16.);
    host.app_mut().told();
    host.move_to(Pointer::Mouse, 20., 40.);
    host.move_to(Pointer::Mouse, 90., 40.);
    host.move_to(Pointer::Mouse, 140., 40.);
    host.release(Pointer::Mouse, 140., 40.);
    let told = host.app_mut().told();
    let phase = |phase: CarryPhase, point: (f32, f32)| format!("1: {phase:?} {point:?}");
    assert_eq!(
        told,
        [
            phase(CarryPhase::Over, (40., 20.)),
            phase(CarryPhase::Leave, (40., 20.)),
            phase(CarryPhase::Over, (40., 20.)),
            phase(CarryPhase::Over, (40., 20.)),
            phase(CarryPhase::Drop, (40., 20.)),
            "Taken".into(),
        ]
    );
}

#[test]
fn nothing_is_carried_out_of_a_place_that_cannot_carry() {
    let mut app = App::shared();
    app.part(1).knob = true;
    let mut host = host(app);
    let left = seat(&host, 2);
    left.button(true, (140., 20.));
    host.app_mut().carries = true;
    left.moved((130., 40.));
    host.frame();
    let told = host.app_mut().told();
    assert!(told.contains(&"Cancelled".into()), "{told:?}");
    // At home, the same window carries.
    left.button(false, (130., 40.));
    host.frame();
    host.press(Pointer::Mouse, 170., 30.);
    host.app_mut().carries = true;
    host.move_to(Pointer::Mouse, 165., 35.);
    assert!(host.carried().is_some());
    host.cancel_carry();
}

#[test]
fn no_window_shows_itself() {
    let mut app = App::new();
    for (id, other) in [(1, 2), (2, 1)] {
        let mut part = Part::new(At::Inside, u32::from(id));
        part.shows.push(Again(id, Rect::new(0., 40., 20., 20.)));
        part.shows.push(Again(other, Rect::new(40., 40., 20., 20.)));
        app.parts.insert(id, part);
    }
    app.part(0).shows.push(Whole(1, HOME));
    app.part(0)
        .shows
        .push(Whole(2, Rect::new(0., 20., 80., 70.)));
    app.part(0)
        .shows
        .push(Again(0, Rect::new(0., 0., 20., 20.)));
    let mut host = host(app);
    // The first of the two shows the other, and that one not the first.
    let shows = |host: &mut Headless<App>, of: u8| {
        host.turn_to(Some(Window(of)));
        let shown: Vec<_> = host.scene().windows().iter().map(|one| one.id).collect();
        host.turn_to(None);
        shown
    };
    let shown = [shows(&mut host, 1), shows(&mut host, 2)];
    assert!(
        shown == [vec![Window(2)], vec![]] || shown == [vec![], vec![Window(1)]],
        "{shown:?}"
    );
    // One can press through it, and look for what there is, and all that comes to an end.
    host.click(145., 65.);
    host.click(45., 65.);
    assert_eq!(host.target_of_everything(), 3);
    // A third that shows one of them is shown.
    let mut third = Part::new(At::Alone, 3);
    third.shows.push(Again(1, Rect::new(0., 0., 80., 70.)));
    host.app_mut().parts.insert(3, third);
    settle(&mut host);
    assert_eq!(shows(&mut host, 3), [Window(1)]);
}

trait Everything {
    fn target_of_everything(&mut self) -> usize;
}

impl Everything for Headless<App> {
    /// How many of the points of a coarse grid meet a button in some window.
    fn target_of_everything(&mut self) -> usize {
        let before: usize = self.app().parts.values().map(|part| part.presses).sum();
        for at in [(120., 35.), (20., 35.), (20., 15.)] {
            self.click(at.0, at.1);
        }
        let after: usize = self.app().parts.values().map(|part| part.presses).sum();
        after - before
    }
}

#[test]
fn a_satellite_shows_one_too() {
    let mut app = App::shared();
    app.part(0).palette = Some((
        Rect::new(200., 0., 40., 35.),
        Again(1, Rect::new(200., 0., 40., 35.)),
    ));
    let mut host = host(app);
    host.click(210., 7.5);
    assert_eq!(host.app().parts[&1].presses, 1);
    host.app_mut().part(1).ink = 0x111213;
    host.click(210., 7.5);
    settle(&mut host);
    let pixels = host.satellite_pixels(Id::Palette).expect("it is shown");
    assert_eq!(pixels[39] & 0xffffff, 0x111213);
}

#[test]
fn a_window_of_the_desktop_is_shown_in_another() {
    let mut app = App::shared();
    app.part(1).at = At::Alone;
    app.part(0).shows.clear();
    app.part(0).shows.push(Again(1, HOME));
    let mut host = host(app);
    assert_eq!(pixel(&mut host, 170, 80), 0x203040);
    // It is pressed here and there, and shows it here and there.
    host.click(120., 35.);
    host.turn_to(Some(Window(1)));
    host.click(20., 15.);
    assert_eq!(host.app().parts[&1].presses, 2);
    host.app_mut().part(1).ink = 0x708090;
    let before = host.app().parts[&1].composed;
    host.click(20., 15.);
    host.turn_to(None);
    settle(&mut host);
    assert_eq!(host.app().parts[&1].composed, before + 1);
    assert_eq!(pixel(&mut host, 170, 80), 0x708090);
    // Composed for the other it is still new to its own desktop.
    host.app_mut().part(1).ink = 0x010203;
    host.click(120., 35.);
    settle(&mut host);
    host.turn_to(Some(Window(1)));
    assert_eq!(host.pixels()[69 * 80 + 79] & 0xffffff, 0x010203);
    // Pressed here, it is this window's keyboard that types there.
    host.turn_to(None);
    host.focus(true);
    host.click(130., 57.);
    host.type_text("x");
    assert_eq!(host.app().text(1), "x");
}

#[test]
fn a_window_of_the_desktop_is_used_there_and_by_whoever_else_is_shown_it() {
    let mut app = App::shared();
    app.part(1).at = At::Alone;
    app.part(0).shows.clear();
    let mut host = host(app);
    let (left, right) = (seat(&host, 2), seat(&host, 3));
    left.click((40., 30.));
    right.click((20., 30.));
    host.turn_to(Some(Window(1)));
    host.click(20., 15.);
    settle(&mut host);
    assert_eq!(host.app().parts[&1].presses, 3);
    left.act(Did::Focused(true));
    left.click((60., 74.));
    left.typed("a");
    host.frame();
    right.act(Did::Focused(true));
    right.click((30., 52.));
    right.typed("b");
    host.frame();
    host.focus(true);
    host.type_text("c");
    settle(&mut host);
    assert_eq!(host.app().text(1), "abc");
}

#[test]
fn one_that_moves_moves_everywhere_and_once() {
    let mut app = App::shared();
    app.part(1).next = Some(Duration::from_millis(16));
    let mut host = Headless::new(app, 200, 100);
    for _ in 0..3 {
        host.frame();
    }
    let (left, right) = (seat(&host, 2), seat(&host, 3));
    let composed = |host: &Headless<App>| [0, 1, 2, 3].map(|id| host.app().parts[&id].composed);
    let (before, numbers) = (composed(&host), (left.frame(), right.frame()));
    for _ in 0..20 {
        host.advance(Duration::from_millis(16));
        assert!(host.needs_frame());
        host.frame();
    }
    let after = composed(&host);
    assert_eq!(after[1], before[1] + 20);
    assert_eq!(
        after[2..],
        before[2..],
        "what is around it stays what it is"
    );
    assert_eq!(
        (left.frame(), right.frame()),
        (numbers.0 + 20, numbers.1 + 20)
    );
}

#[test]
fn whoever_takes_no_frame_holds_up_nobody() {
    let mut host = host(App::shared());
    let (left, right) = (seat(&host, 2), seat(&host, 3));
    left.ready.set(false);
    let number = left.frame();
    for _ in 0..3 {
        host.app_mut().part(1).ink += 1;
        host.click(120., 35.);
        settle(&mut host);
    }
    assert_eq!(left.frame(), number);
    assert_eq!(right.quads(0x203043).len(), 1);
    // Once it does, it has the last.
    left.ready.set(true);
    left.wake();
    settle(&mut host);
    assert_eq!((left.frame(), left.quads(0x203043).len()), (number + 1, 1));
}

#[test]
fn files_are_offered_to_it_there() {
    let mut app = App::shared();
    app.takes_files = true;
    app.part(0)
        .shows
        .push(Again(1, Rect::new(0., 30., 40., 35.)));
    let mut host = host(app);
    assert!(host.files_hover(Some((20., 40.))));
    assert!(host.files_hover(Some((10., 40.))));
    assert!(host.drop_files(&["/a".into()], 20., 50.));
    let told = host.app_mut().told();
    assert_eq!(
        told,
        [
            "1: files (40.0, 20.0)",
            "1: files (20.0, 20.0)",
            "1: files (40.0, 40.0)",
            "1: 1 files at (40.0, 40.0)",
        ]
    );
}

#[test]
fn its_frame_is_held_only_where_it_stands() {
    let mut app = App::shared();
    app.part(1).caption = true;
    app.part(0)
        .shows
        .push(Again(1, Rect::new(0., 30., 40., 35.)));
    let mut host = host(app);
    let drag = |host: &mut Headless<App>, from: (f32, f32)| {
        host.press(Pointer::Mouse, from.0, from.1);
        for by in 1..12 {
            host.move_to(Pointer::Mouse, from.0 + by as f32, from.1);
        }
        host.release(Pointer::Mouse, from.0 + 12., from.1);
        host.app_mut().told()
    };
    assert_eq!(drag(&mut host, (20., 32.)), Vec::<String>::new());
    let told = drag(&mut host, (145., 24.));
    assert_eq!(told[..2], ["1: asked Drag", "1: pulled Start"]);
}

#[test]
fn the_caret_is_where_each_of_them_sees_it() {
    let mut host = host(App::shared());
    let (left, right) = (seat(&host, 2), seat(&host, 3));
    left.act(Did::Focused(true));
    left.click((60., 74.));
    right.act(Did::Focused(true));
    right.click((30., 52.));
    settle(&mut host);
    let (left, right) = (left.caret.get().unwrap(), right.caret.get().unwrap());
    assert_eq!((left.x, left.y), (right.x * 2., (right.y - 15.) * 2.));
    assert_eq!((left.w, left.h), (right.w * 2., right.h * 2.));
}

#[test]
fn what_was_seen_is_what_is_pressed() {
    let mut host = host(App::shared());
    let left = seat(&host, 2);
    let anew = |host: &mut Headless<App>| {
        host.turn_to(Some(Window(1)));
        host.resize(80, 70);
        host.turn_to(None);
        settle(host);
    };
    // The button moves away, and before that is seen, somebody presses where it was.
    let then = left.frame();
    host.app_mut().part(1).button = Some(Rect::new(50., 50., 20., 10.));
    anew(&mut host);
    assert!(left.frame() > then);
    left.act_on(then, button(true, (40., 30.)));
    left.act_on(then, button(false, (40., 30.)));
    host.frame();
    assert_eq!(host.app().parts[&1].presses, 1);
    left.click((40., 30.));
    left.click((120., 110.));
    host.frame();
    assert_eq!(host.app().parts[&1].presses, 2);
    // One that is gone altogether is not pressed, whoever still sees it.
    let then = left.frame();
    host.app_mut().part(1).button = None;
    anew(&mut host);
    left.act_on(then, button(true, (120., 110.)));
    left.act_on(then, button(false, (120., 110.)));
    host.frame();
    assert_eq!(host.app().parts[&1].presses, 2);
    // Nor is what was seen in a frame of long ago.
    let long_ago = left.frame();
    host.app_mut().part(1).button = Some(BUTTON);
    for _ in 0..5 {
        host.app_mut().part(1).ink += 1;
        anew(&mut host);
    }
    left.act_on(long_ago, button(true, (40., 30.)));
    left.act_on(long_ago, button(false, (40., 30.)));
    host.frame();
    assert_eq!(host.app().parts[&1].presses, 2);
}

#[test]
fn it_goes_on_where_it_is_mirrored_when_nobody_has_it_stand() {
    let mut host = host(App::shared());
    let left = seat(&host, 2);
    left.act(Did::Focused(true));
    left.click((60., 74.));
    host.frame();
    host.app_mut().told();
    host.app_mut().part(0).shows.clear();
    host.resize(200, 100);
    settle(&mut host);
    left.typed("a");
    host.frame();
    assert_eq!(host.app().text(1), "a");
    assert_eq!(host.app_mut().told(), Vec::<String>::new());
    let state = host.app().state(1);
    assert!(state.visible && state.focused);
    assert_eq!(state.size, (80., 70.));
    host.app_mut().part(1).ink = 0x708090;
    left.click((40., 30.));
    settle(&mut host);
    assert_eq!(left.quads(0x708090), [Rect::new(0., 0., 160., 140.)]);
    // Nobody anywhere: it is not seen, and nothing is composed for it.
    for id in [2, 3] {
        host.app_mut().parts.remove(&id);
        host.app_mut().seats.remove(&id);
    }
    settle(&mut host);
    let state = host.app().state(1);
    assert!(!state.visible && !state.focused);
}

#[test]
fn one_that_is_named_later_is_shown_then() {
    let mut app = App::new();
    app.part(0).shows.push(Again(1, HOME));
    app.part(0)
        .shows
        .push(Whole(4, Rect::new(0., 40., 50., 50.)));
    let mut host = host(app);
    assert_eq!(pixel(&mut host, 170, 80), 0x101010);
    host.click(120., 35.);
    host.app_mut()
        .parts
        .insert(1, Part::new(At::Alone, 0x203040));
    host.app_mut()
        .parts
        .insert(4, Part::new(At::Inside, 0x405060));
    settle(&mut host);
    assert_eq!(pixel(&mut host, 170, 80), 0x203040);
    assert_eq!(pixel(&mut host, 45, 85), 0x405060);
}

#[test]
fn a_wheel_turns_it_in_every_place() {
    let mut app = App::shared();
    app.part(1).list = true;
    let mut host = host(app);
    let left = seat(&host, 2);
    left.act(Did::Wheel {
        point: (10., 10.),
        delta: (0., 1.),
        precise: false,
    });
    host.frame();
    host.wheel(170., 80., Scroll::Lines(1.));
    settle(&mut host);
    assert_eq!(host.app_mut().told(), ["1: scroll 1", "1: scroll 1"]);
    // The frame follows the wheel, whoever turned it.
    assert_eq!(left.quads(0x203042).len(), 1);
    assert_eq!(pixel(&mut host, 170, 80), 0x203042);
}
