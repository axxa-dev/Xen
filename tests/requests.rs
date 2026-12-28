//! What a window asks of whoever shows it, and what it is given there, is the same wherever it stands (D-0059).
#![cfg(not(target_os = "android"))]

mod places;

use places::*;
use std::{path::PathBuf, rc::Rc};
use xen::{
    Around, Did, Editor, Headless, InputKind, KeyValue, Keystroke, NamedKey, Pointer,
    PointerButton, Rect, ResizeEdge, WindowButton, WindowButtons, WindowCommand, WindowState,
    clipboard,
};

/// Every place a window can be in.
const PLACES: [At; 4] = [At::Alone, At::Inside, At::Attached(0, HOME), At::Outlet];

/// Window 1 stands there, and is at hand. In an outlet it is somebody else's to use.
fn placed(at: At) -> (Headless<App>, Option<Rc<Seat>>) {
    let mut app = App::new();
    app.parts.insert(1, Part::new(at, 0x203040));
    app.part(1).writes = true;
    app.part(1).knob = true;
    if at == At::Inside {
        app.part(0).shows.push(Whole(1, HOME));
    }
    let seat = Seat::new((80., 70.));
    app.seats.insert(1, seat.clone());
    let mut host = host(app);
    assert!(clipboard::write("mine") && clipboard::write_primary("mine too"));
    assert!(host.turn_to(Some(Window(1))));
    (host, (at == At::Outlet).then_some(seat))
}

/// Whoever has the window clicks there.
fn click(host: &mut Headless<App>, seat: &Option<Rc<Seat>>, point: (f32, f32)) {
    match seat {
        Some(seat) => seat.click(point),
        None => host.click(point.0, point.1),
    }
    settle(host);
    host.app_mut().told();
}

/// The application asks for this in window 1.
fn asks(host: &mut Headless<App>, command: WindowCommand) -> Vec<String> {
    host.app_mut().command = Some((1, command));
    settle(host);
    host.app_mut().told()
}

fn middle(pressed: bool, point: (f32, f32)) -> Did {
    Did::Button {
        pointer: Pointer::Mouse,
        button: PointerButton::Middle,
        pressed,
        point,
    }
}

const IN_FIELD: (f32, f32) = (20., 37.);

#[test]
fn what_is_pasted_comes_to_the_field_or_to_the_application_in_every_place() {
    for at in PLACES {
        let (mut host, seat) = placed(at);
        let mut theirs = "mine";
        if let Some(seat) = &seat {
            theirs = "theirs";
            *seat.paste.borrow_mut() = Some(theirs.into());
        }
        // Before anybody did anything there, it is about whoever has the window.
        for used in [false, true] {
            if used {
                click(&mut host, &seat, (15., 12.));
            }
            host.command(WindowCommand::Paste);
            settle(&mut host);
            assert_eq!(
                host.app_mut().told(),
                [format!("1: pasted {theirs}")],
                "{at:?}"
            );
        }
        click(&mut host, &seat, IN_FIELD);
        host.command(WindowCommand::Paste);
        settle(&mut host);
        assert_eq!(host.app().text(1), theirs, "{at:?}");
        assert_eq!(host.app_mut().told(), [""; 0], "{at:?}");
        // What is selected is another thing.
        if let Some(seat) = &seat {
            *seat.primary.borrow_mut() = Some("theirs too".into());
        }
        host.command(WindowCommand::PastePrimary);
        settle(&mut host);
        assert_eq!(host.app().text(1), format!("{theirs}{theirs} too"));
    }
}

#[test]
fn a_window_gives_the_keyboard_to_what_is_around_it() {
    for at in PLACES {
        let (mut host, seat) = placed(at);
        host.focus(true);
        click(&mut host, &seat, IN_FIELD);
        host.command(WindowCommand::Leave);
        settle(&mut host);
        let told = host.app_mut().told();
        match (at, seat) {
            (At::Inside | At::Attached(..), _) => {
                assert_eq!(told, ["1: blur", "1: no keyboard", "0: keyboard"], "{at:?}");
            }
            // There is nothing around it that this application knows of.
            (_, seat) => {
                assert_eq!(told, [""; 0], "{at:?}");
                let asked = seat.map_or(Vec::new(), |seat| seat.asked.take());
                let expected = vec![WindowCommand::Leave; usize::from(at == At::Outlet)];
                assert_eq!(asked, expected);
            }
        }
    }
}

#[test]
fn the_tab_key_goes_on_from_the_window_that_was_left() {
    let mut app = App::new();
    app.part(0).knob = true;
    app.parts.insert(1, Part::new(At::Inside, 0x203040));
    app.part(1).writes = true;
    // It comes after the button around it and before the knob.
    app.part(0).shows.push(Whole(1, HOME));
    let mut host = host(app);
    host.focus(true);
    host.click(120., 57.);
    settle(&mut host);
    assert!(host.app().state(1).focused);
    host.turn_to(Some(Window(1)));
    asks(&mut host, WindowCommand::Leave);
    host.turn_to(None);
    // Enter presses nothing: the window that was left is no button.
    host.key(Keystroke::new(KeyValue::Named(NamedKey::Enter)));
    assert_eq!(host.app_mut().told(), [""; 0]);
    host.key(Keystroke::new(KeyValue::Named(NamedKey::Tab)));
    settle(&mut host);
    assert!(!host.app().state(1).focused, "it goes past it");
}

#[test]
fn with_nothing_to_paste_nothing_is_told() {
    let (mut host, seat) = placed(At::Outlet);
    let seat = seat.unwrap();
    host.command(WindowCommand::Paste);
    settle(&mut host);
    assert_eq!(seat.asked.take(), [WindowCommand::Paste]);
    assert_eq!(host.app_mut().told(), [""; 0]);
    // What comes from there unasked goes to where one types.
    seat.act(Did::Pasted {
        text: "let go there".into(),
        asked: None,
    });
    settle(&mut host);
    assert_eq!(host.app_mut().told(), ["1: pasted let go there"]);
}

#[test]
fn a_text_goes_to_the_window_that_asked_for_it_whenever_it_comes() {
    let (mut host, seat) = placed(At::Outlet);
    let seat = seat.unwrap();
    for (id, y) in [(4, 50.), (5, 60.)] {
        let part = Part::new(At::Inside, 0x708090);
        host.app_mut().parts.insert(id, part);
        let area = Rect::new(0., y, 80., 10.);
        host.app_mut().part(1).shows.push(Whole(id, area));
    }
    host.app_mut().part(1).ink += 1;
    seat.wake();
    settle(&mut host);
    host.frame();
    let ask = |host: &mut Headless<App>, of, command| {
        host.app_mut().command = Some((of, command));
        settle(host);
        host.app_mut().told();
        seat.pastes.take().pop().expect("they are asked")
    };
    let answer = |text: &str, asked| {
        let text = text.to_owned();
        seat.act(Did::Pasted { text, asked });
    };
    let one = ask(&mut host, 4, WindowCommand::Paste);
    let two = ask(&mut host, 5, WindowCommand::PastePrimary);
    assert_eq!((one.primary, two.primary), (false, true));
    answer("selected", Some(two));
    answer("copied", Some(one));
    settle(&mut host);
    assert_eq!(
        host.app_mut().told(),
        ["5: pasted selected", "4: pasted copied"]
    );

    // A window that is gone by then gets nothing, and no other gets it in its place.
    let one = ask(&mut host, 4, WindowCommand::Paste);
    host.app_mut().parts.remove(&4);
    let shows = &mut host.app_mut().part(1).shows;
    shows.retain(|one| !matches!(one, Whole(4, _)));
    host.app_mut().part(1).ink += 1;
    seat.wake();
    settle(&mut host);
    host.app_mut().told();
    answer("late", Some(one));
    settle(&mut host);
    assert_eq!(host.app_mut().told(), [""; 0]);
}

#[test]
fn what_is_pasted_is_not_given_as_if_it_was_typed() {
    for at in PLACES {
        let (mut host, seat) = placed(at);
        if let Some(seat) = &seat {
            *seat.paste.borrow_mut() = Some("mine".into());
        }
        host.app_mut().part(1).field = Editor::new(InputKind::Direct, "");
        host.app_mut().part(1).typing = true;
        host.command(WindowCommand::Paste);
        settle(&mut host);
        assert_eq!(host.app_mut().told(), ["1: pasted mine"], "{at:?}");
        assert_eq!(host.app().text(1), "", "{at:?}");
    }
}

#[test]
fn a_field_pastes_and_selects_by_the_keys_and_the_buttons_of_whoever_writes_in_it() {
    let (mut host, seat) = placed(At::Outlet);
    let seat = seat.unwrap();
    click(&mut host, &Some(seat.clone()), IN_FIELD);
    // Whoever has no such selection is not asked for it, nor told of one.
    seat.act(middle(true, IN_FIELD));
    seat.act(middle(false, IN_FIELD));
    seat.typed("a");
    seat.act(control(true));
    seat.typed("a");
    settle(&mut host);
    assert_eq!(
        (seat.asked.take().len(), seat.selected.take().len()),
        (0, 0)
    );

    *seat.paste.borrow_mut() = Some("bc".into());
    *seat.primary.borrow_mut() = Some("d".into());
    seat.typed("v");
    settle(&mut host);
    assert_eq!(host.app().text(1), "bc", "in place of what was selected");
    seat.typed("a");
    seat.act(control(false));
    // The text goes to where the button was pressed, behind the last letter, and not to where the caret was.
    let end = (FIELD.x + FIELD.w - 2., FIELD.y + 7.);
    seat.act(middle(true, end));
    seat.act(middle(false, end));
    settle(&mut host);
    assert_eq!(host.app().text(1), "bcd");
    assert_eq!(
        seat.asked.take(),
        [WindowCommand::Paste, WindowCommand::PastePrimary]
    );
    assert_eq!(seat.selected.take(), ["bc"]);
    assert_eq!(clipboard::read_primary(), None, "at hand it is theirs");
}

#[test]
fn the_clipboard_is_that_of_whoever_used_the_window_last() {
    let mut host = host(App::shared());
    let (two, three) = (seat(&host, 2), seat(&host, 3));
    assert!(clipboard::write("mine"));
    *two.paste.borrow_mut() = Some("of two".into());
    *three.paste.borrow_mut() = Some("of three".into());

    two.click((30., 25.));
    settle(&mut host);
    host.app_mut().told();
    assert_eq!(asks(&mut host, WindowCommand::Paste), ["1: pasted of two"]);
    host.click(HOME.x + 15., HOME.y + 12.);
    host.app_mut().told();
    assert_eq!(asks(&mut host, WindowCommand::Paste), ["1: pasted mine"]);
    // A key says it as well as a press.
    three.act(Did::Focused(true));
    three.click((15., 27.));
    settle(&mut host);
    host.click(HOME.x + 15., HOME.y + 12.);
    three.typed("x");
    settle(&mut host);
    host.app_mut().told();
    assert_eq!(
        asks(&mut host, WindowCommand::Paste),
        ["1: pasted of three"]
    );
    assert_eq!(two.asked.take().len(), 1);

    // Whoever is gone took the clipboard along, and nobody else's is read for them.
    host.app_mut().parts.remove(&3);
    settle(&mut host);
    host.app_mut().told();
    assert_eq!(asks(&mut host, WindowCommand::Paste), [""; 0]);
    assert_eq!(two.asked.take().len(), 0);
    host.click(HOME.x + 15., HOME.y + 12.);
    host.app_mut().told();
    assert_eq!(asks(&mut host, WindowCommand::Paste), ["1: pasted mine"]);
}

#[test]
fn a_frame_a_window_paints_itself_is_held_in_an_outlet_too() {
    let (mut host, seat) = placed(At::Outlet);
    let seat = seat.unwrap();
    host.app_mut().part(1).caption = true;
    host.app_mut().part(1).button = None;
    host.app_mut().part(1).knob = false;
    host.app_mut().part(1).ink += 1;
    host.frame();
    for (point, asked) in [
        ((1., 40.), WindowCommand::Resize(ResizeEdge::West)),
        ((79., 69.), WindowCommand::Resize(ResizeEdge::SouthEast)),
        ((40., 5.), WindowCommand::Drag),
        // The second press in the same place.
        ((40., 5.), WindowCommand::ToggleMaximize),
    ] {
        seat.click(point);
        settle(&mut host);
        assert_eq!(seat.asked.take(), [asked], "{point:?}");
    }
    // Where the window is only shown again, there is no frame of it to be held.
    let mut app = App::shared();
    app.part(1).caption = true;
    app.part(1).button = None;
    let mut host = places::host(app);
    let two = places::seat(&host, 2);
    two.click((2., 80.));
    two.click((80., 10.));
    settle(&mut host);
    assert_eq!(two.asked.take(), []);
}

#[test]
fn a_command_has_the_pointer_that_is_down_hold_the_window_as_its_caption_does() {
    for at in [At::Inside, At::Attached(0, HOME)] {
        let (mut host, _) = placed(at);
        host.app_mut().knob = Some(WindowCommand::Drag);
        for obeys in [false, true] {
            host.app_mut().obeys = obeys;
            host.press(Pointer::Mouse, 70., 10.);
            host.app_mut().told();
            // The knob hears no more of it.
            host.frame();
            assert_eq!(host.app_mut().told(), ["1: Cancel (70.0, 10.0)"], "{at:?}");
            host.move_to(Pointer::Mouse, 71., 10.);
            assert_eq!(host.app_mut().told(), [""; 0], "it is in its place still");
            host.move_to(Pointer::Mouse, 90., 10.);
            host.release(Pointer::Mouse, 90., 10.);
            let told = host.app_mut().told();
            let pulled = ["Start", "Move", "End"].map(|phase| format!("1: pulled {phase}"));
            assert_eq!(told[0], "1: asked Drag", "{at:?}");
            // Who takes the drag has it, and nobody is told of a pull.
            assert_eq!(told[1..], pulled[..if obeys { 0 } else { 3 }], "{at:?}");
            settle(&mut host);
            host.app_mut().told();
        }
        // By an edge it is no drag.
        host.app_mut().knob = Some(WindowCommand::Resize(ResizeEdge::East));
        host.press(Pointer::Mouse, 70., 10.);
        host.frame();
        host.app_mut().told();
        host.move_to(Pointer::Mouse, 90., 10.);
        host.release(Pointer::Mouse, 90., 10.);
        assert_eq!(
            host.app_mut().told(),
            ["1: pulled Start", "1: pulled Move", "1: pulled End"]
        );
        // Without a pointer that is down nothing holds it.
        host.app_mut().knob = None;
        settle(&mut host);
        host.app_mut().told();
        assert_eq!(asks(&mut host, WindowCommand::Drag), [""; 0]);
        host.move_to(Pointer::Mouse, 20., 60.);
        host.move_to(Pointer::Mouse, 60., 60.);
        assert_eq!(host.app_mut().told(), [""; 0]);
    }
}

#[test]
fn what_is_inside_a_window_there_asks_through_it() {
    let (mut host, seat) = placed(At::Outlet);
    let seat = seat.unwrap();
    host.app_mut()
        .parts
        .insert(4, Part::new(At::Inside, 0x708090));
    host.app_mut()
        .part(1)
        .shows
        .push(Whole(4, Rect::new(0., 50., 80., 20.)));
    host.app_mut().part(1).ink += 1;
    seat.wake();
    settle(&mut host);
    host.frame();
    host.app_mut().told();
    for (command, asked) in [
        (WindowCommand::Attention, true),
        (WindowCommand::Focus, true),
        (WindowCommand::Size(10, 10), false),
    ] {
        host.app_mut().command = Some((4, command));
        settle(&mut host);
        let there = seat.asked.take();
        assert_eq!(there.contains(&command), asked, "{command:?}");
        // What it cannot do itself the application does.
        let told = host.app_mut().told();
        assert_eq!(told.contains(&format!("4: asked {command:?}")), !asked);
    }
    // They type there now, and paste what they have.
    *seat.paste.borrow_mut() = Some("theirs".into());
    host.app_mut().command = Some((4, WindowCommand::Paste));
    settle(&mut host);
    assert_eq!(host.app_mut().told(), ["4: pasted theirs"]);
}

#[test]
fn files_are_held_and_let_go_there_as_on_the_desktop() {
    let mut app = App::shared();
    app.takes_files = true;
    let mut host = host(app);
    let two = seat(&host, 2);
    let paths = vec![PathBuf::from("/one"), PathBuf::from("/two")];
    two.act(Did::FilesHeld(Some((40., 60.))));
    settle(&mut host);
    assert_eq!(host.app_mut().told(), ["1: files (20.0, 30.0)"]);
    assert!(two.takes.get(), "it is told with a frame");
    two.act(Did::FilesHeld(None));
    settle(&mut host);
    assert_eq!(host.app_mut().told()[0], "1: files left");
    assert!(!two.takes.get());
    two.act(Did::FilesHeld(Some((40., 60.))));
    two.act(Did::FilesDropped {
        paths: paths.clone(),
        point: (42., 60.),
    });
    settle(&mut host);
    let told = host.app_mut().told();
    assert_eq!(told.last().unwrap(), "1: 2 files at (21.0, 30.0)");
    assert!(!two.takes.get());

    // Between the bars beside it nobody takes any, whatever was said before.
    let three = seat(&host, 3);
    three.act(Did::FilesDropped {
        paths,
        point: (40., 5.),
    });
    settle(&mut host);
    assert_eq!(
        host.app_mut().told(),
        ["3: files (40.0, 5.0)", "3: files left"]
    );
    // Nor at a place that no window has.
    three.act(Did::FilesHeld(Some((f32::NAN, 5.))));
    settle(&mut host);
    assert_eq!(host.app_mut().told(), [""; 0]);
}

#[test]
fn another_field_has_another_number() {
    let (mut host, seat) = placed(At::Outlet);
    let seat = seat.unwrap();
    assert_eq!((seat.field.get(), seat.caret.get()), (0, None));
    seat.click(IN_FIELD);
    settle(&mut host);
    let first = seat.field.get();
    assert!(first != 0 && seat.caret.get().is_some());
    seat.typed("a");
    settle(&mut host);
    assert_eq!(seat.field.get(), first, "it is the same field");
    host.app_mut().part(1).typing = false;
    host.app_mut().part(1).ink += 1;
    host.frame();
    assert_eq!((seat.field.get(), seat.caret.get()), (0, None));
    host.app_mut().part(1).field = Editor::new(InputKind::Text, "another");
    host.app_mut().part(1).typing = true;
    host.frame();
    assert!(![0, first].contains(&seat.field.get()));
}

#[test]
fn a_window_knows_the_colours_it_is_shown_among() {
    let (mut host, seat) = placed(At::Outlet);
    let seat = seat.unwrap();
    host.app_mut()
        .parts
        .insert(4, Part::new(At::Inside, 0x708090));
    let below = Rect::new(0., 50., 80., 20.);
    host.app_mut().part(1).shows.push(Whole(4, below));
    host.app_mut().part(1).ink += 1;
    settle(&mut host);
    host.frame();
    assert_eq!(host.app().state(1).around, None);

    let night = Around {
        ground: 0x101010,
        ink: 0xf0f0f0,
        accent: 0x4080ff,
    };
    seat.act(button(true, (70., 10.)));
    settle(&mut host);
    host.app_mut().told();
    let mut view = seat.view.get().unwrap();
    view.around = Some(night);
    seat.view.set(Some(view));
    seat.wake();
    settle(&mut host);
    host.frame();
    for of in [1, 4] {
        assert_eq!(host.app().state(of).around, Some(night), "{of}");
    }
    assert_eq!(host.app().state(0).around, None);
    seat.moved((74., 10.));
    settle(&mut host);
    assert_eq!(
        host.app_mut().told(),
        ["1: Move (74.0, 10.0)"],
        "what a person holds is held on"
    );
}

#[test]
fn what_the_person_chose_is_told_to_every_window_wherever_it_stands() {
    use WindowButton::{Close, Minimize};
    for at in PLACES {
        let (mut host, _seat) = placed(at);
        if at == At::Alone {
            // What a desktop says of a window as it opens is for the test to say here.
            host.window(WindowState::new((80., 70.), 1.));
        }
        assert!(host.turn_to(None));
        let mut state = host.app().state(0);
        assert_eq!(state.dark, None);
        state.dark = Some(true);
        state.buttons = WindowButtons::new([Close], [Minimize]);
        host.window(state);
        // One that comes after it is told as well.
        let late = Part::new(At::Inside, 0x708090);
        host.app_mut().parts.insert(4, late);
        let below = Rect::new(0., 50., 80., 20.);
        host.app_mut().part(0).shows.push(Whole(4, below));
        host.app_mut().part(0).ink += 1;
        settle(&mut host);
        host.frame();
        for of in [0, 1, 4] {
            let told = host.app().state(of);
            let (dark, buttons) = (told.dark, told.buttons);
            assert_eq!((dark, buttons), (Some(true), state.buttons), "{at:?} {of}");
        }
        state.dark = Some(false);
        host.window(state);
        assert_eq!(host.app().state(4).dark, Some(false), "{at:?}");
    }
}

#[test]
fn a_button_stands_where_it_is_named_first_and_asks_for_what_it_is_called() {
    use WindowButton::{Close, Maximize, Minimize};
    let both = WindowButtons::new([Close, Minimize, Close], [Maximize, Close]);
    let ends = |all: WindowButtons| {
        let (leading, trailing) = (all.leading(), all.trailing());
        (leading.collect::<Vec<_>>(), trailing.collect::<Vec<_>>())
    };
    assert_eq!(ends(both), (vec![Close, Minimize], vec![Maximize]));
    assert_eq!(ends(WindowButtons::new([], [])), (vec![], vec![]));
    let asked = [Minimize, Maximize, Close].map(WindowCommand::from);
    use WindowCommand as Asks;
    assert_eq!(asked, [Asks::Minimize, Asks::ToggleMaximize, Asks::Close]);
}

#[test]
fn one_that_is_attached_can_what_its_desktop_can() {
    let (host, _) = placed(At::Attached(0, HOME));
    let state = host.app().state(1);
    assert!(state.carry && state.windows && state.attached && state.satellites);
}

#[test]
fn how_far_the_screen_goes_around_a_window_is_told_to_all_that_is_attached_to_it() {
    let (mut host, _) = placed(At::Attached(0, HOME));
    let further = At::Attached(1, Rect::new(80., 10., 40., 30.));
    host.app_mut().parts.insert(2, Part::new(further, 0x304050));
    settle(&mut host);
    let reach = |host: &Headless<App>| [0, 1, 2].map(|of| host.app().state(of).reach);
    assert_eq!(reach(&host), [None; 3], "nobody says it");

    // The desktop says it of the one that stands alone.
    let from = |x, y| Some(Rect::new(x, y, 800., 600.));
    let mut state = host.app().state(0);
    state.reach = from(-500., -300.);
    host.turn_to(None);
    host.window(state);
    let around = [from(-500., -300.), from(-600., -320.), from(-680., -330.)];
    assert_eq!(reach(&host), around, "each from its own corner");

    // One goes to another side of its parent, and takes along what is attached to it.
    host.app_mut().part(1).at = At::Attached(0, Rect::new(-80., 20., 80., 70.));
    settle(&mut host);
    let around = [from(-500., -300.), from(-420., -320.), from(-500., -330.)];
    assert_eq!(reach(&host), around);
}
