//! What a lent view asks of whoever shows it and is given there, and who else shows it.
#![cfg(target_os = "linux")]
mod both;

use both::*;
use std::{
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    time::{Duration, Instant},
};
use xen::{
    Around, Headless, InputKind, KeyValue, Keystroke, NamedKey, Rect, Render, WindowCommand,
    clipboard,
};
use xen_lend::{Borrower, Ended, Lasts, News, Offer, Rights, Standing, Topic, wire::Reason};

/// A press on the button does this from now on.
fn presses(both: &mut Both, does: Does) {
    both.home.app_mut().presses = does;
}

/// The window at home asks for this, and nobody did anything for it.
fn asks_by_itself(both: &mut Both, command: WindowCommand) {
    let home = both.home.app_mut();
    home.command = Some(command);
    home.redraw.as_ref().unwrap().request();
    both.until(|home, _| home.command.is_none());
    both.settle();
}

/// Longer than anything a person did lets a view reach what is around it.
fn long_after(both: &mut Both) {
    std::thread::sleep(patience().acts + Duration::from_millis(50));
    both.settle();
}

#[test]
fn a_button_there_pastes_once_for_each_press() {
    let mut both = Both::lent(Rights::PASTE);
    assert!(clipboard::write("a text") && clipboard::write_primary("what is selected"));
    presses(&mut both, Does::Asks(WindowCommand::Paste));
    both.click(ON_BUTTON);
    both.until(|home, _| home.pasted == ["a text"]);
    // It was given one for that press, and gets no other. It is told so, and does not wait for it.
    asks_by_itself(&mut both, WindowCommand::Paste);
    asks_by_itself(&mut both, WindowCommand::PastePrimary);
    assert_eq!(both.home.app().pasted, ["a text"]);
    presses(&mut both, Does::Asks(WindowCommand::PastePrimary));
    both.click(ON_BUTTON);
    both.until(|home, _| home.pasted.len() == 2);
    assert_eq!(both.home.app().pasted[1], "what is selected");
    // Nor long after the last press, as the first.
    presses(&mut both, Does::Nothing);
    both.click(ON_BUTTON);
    long_after(&mut both);
    asks_by_itself(&mut both, WindowCommand::Paste);
    assert_eq!(both.home.app().pasted.len(), 2);
    assert_eq!(both.standing(), Standing::Shows);
}

#[test]
fn the_application_pastes_into_a_view_as_into_any_window() {
    let mut both = Both::lent(Rights::ACT);
    // By a menu of its own.
    let paste = |both: &mut Both, text: &str| {
        assert!(clipboard::write(text));
        both.there(|guest| guest.command(WindowCommand::Paste));
        both.settle();
    };
    paste(&mut both, "it may not");
    assert_eq!(both.home.app().pasted, [""; 0]);
    both.allow(Rights::PASTE);
    paste(&mut both, "it may");
    assert_eq!(both.home.app().pasted, ["it may"]);
    // A field that is written in there has an editor here, for the input method. What is pasted does not go that way.
    both.write_in(IN_FIELD);
    paste(&mut both, "into the field");
    assert_eq!(both.home.app().board.written(), "into the field");
    both.allow(Rights::ACT);
    paste(&mut both, ", but not this");
    assert_eq!(both.home.app().board.written(), "into the field");
}

#[test]
fn what_is_selected_there_can_be_pasted_here() {
    let mut both = Both::lent(Rights::ACT);
    clipboard::write_primary("mine");
    presses(&mut both, Does::Selects("a word"));
    both.click(ON_BUTTON);
    both.until(|_, _| clipboard::read_primary().as_deref() == Some("a word"));
}

#[test]
fn files_are_let_go_over_a_view_as_over_any_window() {
    let mut both = Both::lent(Rights::ACT);
    let paths = [PathBuf::from("/etc/hosts"), PathBuf::from("/etc/fstab")];
    let (x, y) = both.at(ON_ROWS);
    // It may not be given anything: nobody there hears of them.
    assert!(!both.guest.files_hover(Some((x, y))));
    both.settle();
    assert_eq!(both.home.app().held, None);
    both.guest.drop_files(&paths, x, y);
    both.allow(Rights::PASTE);
    both.settle();
    assert_eq!(both.home.app().dropped, []);
    // It may want them until it says otherwise, and does over its rows and nowhere else.
    let point = both.at(ON_CANVAS);
    assert!(both.guest.files_hover(Some(point)));
    for (there, takes) in [(ON_CANVAS, false), (ON_ROWS, true)].repeat(2) {
        let point = both.at(there);
        let late = Instant::now() + Duration::from_secs(5);
        while both.guest.files_hover(Some(point)) != takes {
            assert!(Instant::now() < late, "it says otherwise at {there:?}");
            both.settle();
        }
        assert_eq!(both.home.app().held, Some(there));
    }
    both.guest.files_hover(None);
    both.settle();
    assert_eq!(both.home.app().held, None);
    assert!(both.guest.drop_files(&paths, x, y));
    both.until(|home, _| !home.dropped.is_empty());
    assert_eq!(both.home.app().dropped, [(paths.to_vec(), ON_ROWS)]);
    assert_eq!(both.guest.app().files, 0, "they were for the view");
    // They were given, and not what is on the clipboard.
    assert!(clipboard::write("mine"));
    asks_by_itself(&mut both, WindowCommand::Paste);
    assert_eq!(both.home.app().pasted, [""; 0]);
}

#[test]
fn a_view_that_wants_to_be_looked_at_is_marked_until_somebody_does() {
    let mut both = Both::lent(Rights::ACT);
    let wants = |both: &Both| both.guest.app().view().wants_attention();
    for command in [WindowCommand::Attention, WindowCommand::Focus] {
        let told = both.guest.app().told;
        // It says so by itself. The keyboard stays where it is, and the application marks its tab.
        asks_by_itself(&mut both, command);
        assert!(
            wants(&both) && both.guest.app().told == told + 1,
            "{command:?}"
        );
        assert!(!both.home.app().focused);
        asks_by_itself(&mut both, command);
        assert_eq!(both.guest.app().told, told + 1, "it is known by now");
        both.click(ON_CANVAS);
        both.until(|home, _| home.focused);
        both.settle();
        assert!(
            !wants(&both) && both.guest.app().told == told + 2,
            "{command:?}"
        );
        // Whoever has it before them needs no mark.
        asks_by_itself(&mut both, WindowCommand::Attention);
        assert!(!wants(&both));
        both.guest.click(5., 5.);
        both.until(|home, _| !home.focused);
        long_after(&mut both);
    }
    // What follows from a press in it brings the keyboard there.
    both.click(ON_CANVAS);
    both.guest.click(5., 5.);
    both.until(|home, _| !home.focused);
    asks_by_itself(&mut both, WindowCommand::Focus);
    both.until(|home, _| home.focused);
}

#[test]
fn a_view_that_comes_into_a_window_with_the_keyboard_has_it() {
    let mut both = Both::paired(patience());
    let guest = both.guest.app_mut();
    (guest.at, guest.area) = (At::Itself, Rect::new(0., 0., 400., 300.));
    // Nothing changes for the window as the view comes, nor as the next one takes its place.
    for _ in 0..2 {
        both.home.app_mut().focused = false;
        both.ask("board", Topic::Nothing);
        both.agree(Rights::ACT, Lasts::Once);
        both.until(|home, _| home.focused);
        both.click(IN_FIELD);
        both.until(|home, _| home.board.field.is_some());
        both.settle();
        both.guest.composing("ka");
        both.until(|home, _| home.board.written() == "ka");
        both.guest.composed("");
        both.settle();
    }
    // One that comes back finds out what it missed.
    let view = both.guest.app_mut().view.take().unwrap();
    both.guest.frame();
    both.guest.focus(false);
    both.guest.app_mut().put(view);
    both.until(|home, _| !home.focused);
}

#[test]
fn a_view_that_is_seen_again_has_what_its_window_has() {
    for at in [At::Itself, At::Inside] {
        let mut both = Both::paired(patience());
        both.guest.app_mut().at = at;
        if at == At::Itself {
            both.guest.app_mut().area = Rect::new(0., 0., 400., 300.);
        }
        both.ask("board", Topic::Nothing);
        both.agree(Rights::ACT, Lasts::Once);
        both.click(ON_BUTTON);
        both.until(|home, _| home.focused);
        let shows = |both: &mut Both, visible| {
            let mut state = desktop();
            state.visible = visible;
            both.guest.window(state);
        };
        // Nothing is composed in a window that nobody sees.
        let home_alone = |both: &mut Both| {
            for _ in 0..100 {
                if both.home.needs_frame() {
                    both.home.frame();
                }
                std::thread::sleep(Duration::from_micros(500));
            }
            both.home.app().focused
        };
        both.settle();
        // It is covered altogether and keeps the keyboard.
        shows(&mut both, false);
        assert!(!home_alone(&mut both), "{at:?}: nobody sees it");
        shows(&mut both, true);
        both.until(|home, _| home.focused);
        both.settle();
        // It is put away, and has the keyboard again before it is painted.
        both.guest.focus(false);
        shows(&mut both, false);
        assert!(!home_alone(&mut both), "{at:?}: it was put away");
        both.guest.focus(true);
        assert!(!home_alone(&mut both), "{at:?}: nobody sees it yet");
        shows(&mut both, true);
        both.until(|home, _| home.focused);
        // What changes there is seen here.
        let pressed = both.home.app().board.pressed;
        both.click(ON_BUTTON);
        both.until(|home, _| home.board.pressed == pressed + 1);
        both.settle();
        assert_eq!(both.guest.app().standing(), &Standing::Shows);
    }
}

#[test]
fn what_a_view_asks_of_its_window_goes_to_whoever_has_that() {
    let mut both = Both::lent(Rights::ACT);
    // Of how large it would like to be it can speak at any time.
    let size = WindowCommand::Size(300, 200);
    asks_by_itself(&mut both, size);
    assert_eq!(both.guest.app().asked, [size]);
    asks_by_itself(&mut both, WindowCommand::Minimize);
    assert_eq!(
        both.guest.app().asked,
        [size],
        "nobody did anything for that"
    );
    presses(&mut both, Does::Asks(WindowCommand::Minimize));
    both.click(ON_BUTTON);
    both.until(|_, guest| guest.asked == [size, WindowCommand::Minimize]);
}

#[test]
fn a_window_with_a_view_is_called_after_whose_it_is() {
    let mut both = Both::lent(Rights::ACT);
    let guest = both.guest.app_mut();
    let mut view = guest
        .borrower
        .ask(&home(), "board", Topic::Nothing, Here::View);
    assert_eq!(view.take_window_title().as_deref(), Some("Home"));
    assert_eq!(view.take_window_title(), None);
    let asked = |home: &Home| home.asks() == 2;
    both.until(|home, _| asked(home));
    let question = both.question();
    let home = both.home.app_mut();
    let (loan, act) = (question.loan, Rights::ACT);
    home.lender.lend(loan, act, Lasts::Once).unwrap();
    home.title = Some("Board — 2 tasks".into());
    // Whichever of its windows is composed next says so: the first is another view.
    both.until(|_, guest| {
        view.news();
        let titles = [guest.view().title(), view.title()];
        titles.contains(&"Board — 2 tasks")
    });
    if view.title().is_empty() {
        view = both.guest.app_mut().view.take().unwrap();
    }
    let title = view.take_window_title();
    if let Some(title) = title {
        assert_eq!(title, "Home: Board — 2 tasks");
    }
}

#[test]
fn a_view_is_about_something_else_once_its_lender_says_so() {
    let folder = |name: &str| Topic::Folder(PathBuf::from("/home/somebody").join(name));
    let turn = |both: &mut Both, name: &str| {
        let view = both.guest.app_mut().view.as_mut().unwrap();
        assert!(view.turn(&folder(name)));
    };
    let turned = |home: &Home| {
        let turned = home.news.iter().filter_map(|news| match news {
            News::Turned(_, topic) => Some(topic.clone()),
            _ => None,
        });
        turned.collect::<Vec<_>>()
    };
    let mut both = Both::paired(patience());
    both.ask("board", folder("a"));
    // The person here goes on before the person there answered. They are asked about what was said first.
    turn(&mut both, "b");
    assert_eq!(both.question().about, folder("a"));
    both.agree(Rights::ACT, Lasts::Once);
    both.until(|home, _| turned(home) == [folder("b")]);
    let about = |both: &Both| both.guest.app().view().about().clone();
    assert_eq!(about(&both), folder("a"), "it does not follow by itself");
    let loan = both.loan();
    both.home.app_mut().lender.about(loan, folder("b"));
    both.until(|_, guest| guest.view().about() == &folder("b"));
    assert_eq!(both.home.app().lender.loans()[0].about, folder("b"));
    // Of several that nobody heard of yet the last one counts.
    both.home.app_mut().news.clear();
    for name in ["c", "d", "e"] {
        turn(&mut both, name);
    }
    std::thread::sleep(Duration::from_millis(50));
    both.until(|home, _| !turned(home).is_empty());
    assert_eq!(turned(both.home.app()), [folder("e")]);
    // What it cannot be about nobody hears of.
    let view = both.guest.app_mut().view.as_mut().unwrap();
    assert!(view.turn(&Topic::Files(vec!["/etc/hosts".into()])));
    both.settle();
    assert_eq!(turned(both.home.app()).len(), 1);
    // The person there goes elsewhere in it, and here that is news once.
    let told = both.guest.app().told;
    for _ in 0..2 {
        both.home.app_mut().lender.about(loan, folder("f"));
        both.settle();
    }
    assert_eq!(
        (about(&both), both.guest.app().told),
        (folder("f"), told + 1)
    );
}

#[test]
fn what_is_chosen_in_a_view_is_told_once() {
    let mut both = Both::lent(Rights::ACT);
    let files = Topic::Files(vec!["/etc/hosts".into(), "/etc/fstab".into()]);
    let chosen = |both: &mut Both| both.guest.app_mut().view.as_mut().unwrap().chosen();
    let told = both.guest.app().told;
    presses(&mut both, Does::Chooses(files.clone()));
    both.click(ON_BUTTON);
    both.until(|_, guest| guest.told > told);
    assert_eq!(chosen(&mut both), Some(files.clone()));
    assert_eq!(chosen(&mut both), None);
    // By itself it chooses nothing for anybody.
    long_after(&mut both);
    let loan = both.loan();
    assert!(both.home.app_mut().lender.chose(loan, &files));
    both.settle();
    assert_eq!(chosen(&mut both), None);
}

#[test]
fn a_view_can_look_like_what_is_around_it() {
    let around = Around {
        ground: 0x0020_2428,
        ink: 0x00f0_f0f0,
        accent: 0x0040_80ff,
    };
    let mut both = Both::paired(patience());
    both.ask("board", Topic::Nothing);
    let tells = |both: &mut Both, around| {
        both.guest
            .app_mut()
            .view
            .as_mut()
            .unwrap()
            .set_around(around);
    };
    tells(&mut both, Some(around));
    both.agree(Rights::SEE, Lasts::Once);
    assert_eq!(both.home.app().around, Some(around));
    for next in [
        Some(Around {
            ground: 0,
            ..around
        }),
        None,
    ] {
        tells(&mut both, next);
        both.until(|home, _| home.around == next);
    }
}

#[test]
fn what_is_not_settled_stays_in_the_field_it_was_written_in() {
    let mut both = Both::lent(Rights::ACT);
    both.write_in(IN_FIELD);
    both.guest.composing("ka");
    both.until(|home, _| home.board.written() == "ka");
    // Somebody presses in the other. For a moment there is no field here, and that ends what the input method was at.
    both.click(IN_OTHER);
    let late = Instant::now() + Duration::from_secs(5);
    loop {
        both.turn();
        let view = both.guest.app_mut().view.as_mut().unwrap();
        if view.editor().is_none() {
            break;
        }
        assert!(Instant::now() < late, "it goes on in the other");
        std::thread::sleep(Duration::from_micros(200));
    }
    // It is there again with the next frame of the display.
    both.settle();
    both.guest.advance(Duration::from_millis(16));
    both.settle();
    assert!(both.home.app().board.other);
    assert_eq!(both.home.app().board.written(), "");
    both.guest.composing("ku");
    both.guest.composed("\u{304f}");
    both.until(|home, _| home.board.written() == "\u{304f}");
}

/// An input method is part of the system of whoever types, and hears of a password from the application they type in.
#[test]
fn a_view_takes_a_password_for_as_long_as_the_field_there_does() {
    let mut both = Both::lent(Rights::ACT);
    both.write_in(IN_FIELD);
    for (text, kind) in [
        ("a", InputKind::Text),
        ("aa", InputKind::Password),
        ("aaa", InputKind::Text),
    ] {
        both.home.app_mut().board.field.as_mut().unwrap().kind = kind;
        both.guest.type_text("a");
        both.until(|home, _| home.board.written() == text);
        both.settle();
        let view = both.guest.app_mut().view.as_mut().unwrap();
        let (_, editor) = view.editor().expect("it is written in");
        assert_eq!(editor.secret, kind == InputKind::Password, "{kind:?}");
    }
}

#[test]
fn a_friend_says_what_it_lends_and_whenever_that_changes() {
    let mut both = Both::paired(patience());
    let offers = |both: &Both| {
        let friends = both.guest.app().borrower.friends().all();
        let offers = friends[0].offers.iter();
        let named = offers.map(|offer| (offer.name().to_owned(), offer.title().to_owned()));
        named.collect::<Vec<_>>()
    };
    let named = |all: &[(&str, &str)]| -> Vec<(String, String)> {
        let owned = |(name, title): &(&str, &str)| ((*name).to_owned(), (*title).to_owned());
        all.iter().map(owned).collect()
    };
    // It is known with the pairing, for a menu that never heard of a board before.
    let first = named(&[("board", "board"), ("shell", "shell")]);
    assert_eq!(offers(&both), first);
    let friend = both.guest.app().borrower.friends().all()[0].clone();
    let folder = Topic::Folder("/home".into());
    let shell = friend
        .offers
        .iter()
        .find(|one| one.takes(&folder) && one.has_commands());
    assert_eq!(shell.map(Offer::name), Some("shell"));
    // Nobody has a view of it, so it says nothing of the change. It is asked.
    let title = xen_lend::Name::new("A gallery").unwrap();
    let gallery = Offer::new("gallery").titled(title).about_files();
    let now = vec![Offer::new("board"), gallery.clone()];
    both.home.app_mut().lender.offers(now);
    both.settle();
    assert_eq!(offers(&both), first);
    both.guest.app().borrower.refresh();
    let second = named(&[("board", "board"), ("gallery", "A gallery")]);
    let late = Instant::now() + Duration::from_secs(5);
    while offers(&both) != second {
        assert!(Instant::now() < late, "{:?}", offers(&both));
        both.turn();
    }
    // Whoever has a view hears of it at once, and the view that is lent goes on.
    both.ask("board", Topic::Nothing);
    both.agree(Rights::SEE, Lasts::Once);
    both.home.app_mut().lender.offers(vec![gallery]);
    let late = Instant::now() + Duration::from_secs(5);
    while offers(&both) != named(&[("gallery", "A gallery")]) {
        assert!(Instant::now() < late, "{:?}", offers(&both));
        both.turn();
    }
    assert_eq!(both.standing(), Standing::Shows);
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::Unknown);
    // Nobody was asked for any of this but for the view.
    assert_eq!(both.home.app().asks(), 1);
}

#[test]
fn whoever_waits_to_be_paired_is_found_and_nobody_else() {
    let mut both = Both::strangers(patience());
    let waiting = |both: &Both| {
        let waiting = both.guest.app().borrower.waiting().into_iter();
        waiting.map(|one| one.id).collect::<Vec<_>>()
    };
    assert_eq!(waiting(&both), []);
    both.home.app_mut().lender.pair(Duration::from_secs(60));
    assert_eq!(waiting(&both), [home()]);
    both.home.app_mut().lender.stop_pairing();
    assert_eq!(waiting(&both), []);
    both.home.app_mut().lender.pair(Duration::from_millis(80));
    assert_eq!(waiting(&both), [home()]);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(waiting(&both), []);
    // Once the two are paired nobody waits.
    both.pair();
    assert_eq!(waiting(&both), []);
}

#[test]
fn a_question_may_come_to_the_front_because_of_what_was_pressed_here() {
    let mut both = Both::paired(patience());
    // Nobody pressed anything yet.
    both.ask("board", Topic::Nothing);
    both.question();
    assert_eq!(both.home.handed(), None);
    both.guest.app_mut().view = None;
    both.settle();
    both.home.app_mut().news.clear();
    both.guest.click(5., 5.);
    both.ask("board", Topic::Text("because of that".into()));
    both.question();
    assert!(both.home.handed().is_some());
    both.agree(Rights::ACT, Lasts::Once);
    // A window that asks for the keyboard at home because of a press in the view is put before what the person has here.
    let redraw = both.home.app().redraw.clone().unwrap();
    let leave = |both: &mut Both, redraw: &xen::Redraw| {
        let (tells, told) = std::sync::mpsc::channel();
        redraw.hand_over(None, move |leave| tells.send(leave.is_some()).unwrap());
        both.settle();
        let late = Instant::now() + Duration::from_secs(5);
        loop {
            both.turn();
            if let Ok(told) = told.try_recv() {
                return told;
            }
            assert!(Instant::now() < late, "nobody was told");
        }
    };
    both.click(ON_BUTTON);
    both.until(|home, _| home.board.pressed == 1);
    assert!(leave(&mut both, &redraw));
    assert!(
        !leave(&mut both, &redraw),
        "once for each thing that is done"
    );
}

#[test]
fn a_friend_that_does_not_run_is_started_once_and_waited_for() {
    let mut both = Both::paired(patience());
    both.home.app_mut().lender.close();
    // In the place of its program there is one that only notes how it was called.
    let (program, calls) = (both.place.0.join("home"), both.place.0.join("calls"));
    let script = format!("#!/bin/sh\necho \"$@ $HOW\" >> '{}'\n", calls.display());
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let known = both.guest.app().borrower.friends().clone();
    known.accept(&known.all()[0].key, Some(program)).unwrap();
    // Nobody said that it may be.
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::NotThere);
    assert!(!calls.exists());
    let mut few = patience();
    few.starts = Duration::from_secs(1);
    let starts = Borrower::new(known)
        .patience(few)
        .at(&both.place.0)
        // As an application does that has changed something of its own which the other is not to have.
        .starts_by(|command| command.env("HOW", "its own way").spawn());
    both.guest.app_mut().borrows_with(starts);
    let since = Instant::now();
    both.ask("board", Topic::Nothing);
    let first = both.guest.app_mut().view.take();
    both.ask("board", Topic::Text("two at a time".into()));
    assert_eq!(both.ended(), Ended::NotThere);
    assert!(
        since.elapsed() >= Duration::from_secs(1),
        "it was waited for"
    );
    let called = std::fs::read_to_string(&calls).unwrap();
    assert_eq!(
        called, "--xen-lend its own way\n",
        "once, and with nothing of what is asked"
    );
    drop(first);
    // This time it opens. It is this program, and not the one that was started: nothing more is said to it.
    both.ask("board", Topic::Nothing);
    let redraw = both.home.app().redraw.clone().unwrap();
    std::thread::sleep(Duration::from_millis(100));
    both.home.app_mut().lender.open(redraw).unwrap();
    let this = std::env::current_exe().unwrap();
    assert_eq!(both.ended(), Ended::Moved(Some(this)));
}

/// As a program that was started for it does, or one that was closed to the tray.
#[test]
fn an_application_with_no_window_of_its_own_lends_one() {
    let mut both = Both::strangers(patience());
    both.home.app_mut().lender.close();
    let own = friends(home().as_str(), "Home");
    let mut waits = Home::lends(&both.place.0, own, patience());
    waits.stays = true;
    both.home = Headless::without_window(waits);
    both.turn();
    both.pair();
    for _ in 0..2 {
        both.home.app_mut().news.clear();
        both.ask("board", Topic::Nothing);
        both.agree(Rights::ACT, Lasts::Once);
        let pressed = both.home.app().board.pressed;
        assert!(both.seen() == at_home(pressed));
        both.click(ON_BUTTON);
        both.until(|home, _| home.board.pressed == pressed + 1);
        let (x, y) = (300., 5.);
        both.guest.leave(xen::Pointer::Mouse, x, y);
        // The last window it has goes with the loan. It waits for the next.
        both.guest.app_mut().view = None;
        both.until(|home, _| home.lender.loans().is_empty());
        both.settle();
        assert!(both.home.windows().is_empty() && !both.home.is_over());
    }
}

#[test]
fn a_view_is_shown_twice_and_used_in_both_places() {
    let mut both = Both::lent(Rights::ACT);
    let composed = both.home.app().composed;
    // Half as large, beside the one there is.
    let again = Rect::new(280., 40., 100., 80.);
    both.guest.app_mut().again = Some(again);
    both.guest.frame();
    both.settle();
    assert!(both.seen() == at_home(0));
    let ground = |both: &mut Both| part(both.guest.pixels(), 400, again);
    assert!(ground(&mut both).iter().all(|pixel| *pixel != GROUND));
    assert_eq!(both.home.app().composed, composed, "it is one picture");
    let there = |(x, y): (f32, f32)| (again.x + x / 2., again.y + y / 2.);
    let (x, y) = there(ON_BUTTON);
    both.guest.click(x, y);
    both.until(|home, _| home.board.pressed == 1);
    // Written in one, and in the other, and it is one text in one field.
    let (x, y) = there(IN_FIELD);
    both.guest.click(x, y);
    both.until(|home, _| home.focused && home.board.field.is_some());
    both.guest.type_text("a");
    both.until(|home, _| home.board.written() == "a");
    both.guest.move_to(xen::Pointer::Mouse, 60., 200. - 1.);
    let (x, y) = both.at(ON_ROWS);
    both.guest.click(x, y);
    both.guest.type_text("b");
    both.until(|home, _| home.board.written() == "ab");
    assert_eq!(both.home.app().lender.loans().len(), 1);
}

/// One window, on the desktop of the application that has it and lent to two others at the same time.
#[test]
fn several_applications_show_one_window_and_everybody_writes_in_it() {
    let mut both = Both::strangers(patience());
    both.home.app_mut().shares = true;
    both.home.frame();
    both.pair();
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::Once);
    both.home.app_mut().news.clear();
    both.another("org.example.other", "Other", Rights::ACT);
    both.settle();
    assert_eq!(both.home.app().lender.loans().len(), 2);
    let home_shows = |both: &mut Both| {
        assert!(both.home.turn_to(Some(There::Shared)));
        let pixels = both.home.pixels().to_vec();
        assert!(both.home.turn_to(None));
        pixels
    };
    let everywhere = |both: &mut Both| {
        both.settle();
        let own = home_shows(both);
        assert!(both.seen() == own);
        both.swap();
        assert!(both.seen() == own);
        both.swap();
    };
    everywhere(&mut both);
    // What one of them does the others see, and it is composed once for all of them.
    let composed = both.home.app().composed;
    both.click(ON_BUTTON);
    both.until(|home, _| home.board.pressed == 1);
    everywhere(&mut both);
    let made = both.home.app().composed - composed;
    assert!((1..=3).contains(&made), "{made} times");
    // Each of the three writes, and all have the whole of it.
    both.write_in(IN_FIELD);
    both.guest.type_text("a");
    both.until(|home, _| home.board.written() == "a");
    both.swap();
    both.click(ON_ROWS);
    both.guest.type_text("b");
    both.until(|home, _| home.board.written() == "ab");
    both.swap();
    both.home.turn_to(Some(There::Shared));
    both.home.focus(true);
    both.home.type_text("c");
    both.home.turn_to(None);
    both.until(|home, _| home.board.written() == "abc");
    both.guest.type_text("d");
    both.until(|home, _| home.board.written() == "abcd");
    everywhere(&mut both);
    // Each is lent it for itself: what one may no longer do another still can.
    let other = both.home.app().lender.loans()[1].id;
    let lender = &mut both.home.app_mut().lender;
    lender.lend(other, Rights::SEE, Lasts::Once).unwrap();
    both.swap();
    both.until(|_, guest| !guest.view().rights().act);
    both.guest.type_text("x");
    both.click(ON_BUTTON);
    both.settle();
    assert_eq!(both.home.app().board.pressed, 1);
    both.swap();
    both.guest.type_text("e");
    both.until(|home, _| home.board.written() == "abcde");
    everywhere(&mut both);
    // One is covered or over, and nothing changes for the others.
    both.home.app_mut().lender.cover(other, true);
    both.settle();
    both.swap();
    assert_eq!(both.standing(), Standing::Covered);
    both.home.app_mut().lender.end(other);
    assert_eq!(both.ended(), Ended::Over(Reason::Gone));
    both.swap();
    both.guest.type_text("f");
    both.until(|home, _| home.board.written() == "abcdef");
    both.settle();
    let own = home_shows(&mut both);
    assert!(both.seen() == own);
    // A window at home that is closed takes nothing away from whoever shows it elsewhere.
    let keys = Keystroke::new(KeyValue::Named(NamedKey::Backspace));
    both.guest.key(keys);
    both.until(|home, _| home.board.written() == "abcde");
}
