//! Two applications of one person, in one process and through a real channel: what one lends, the other shows.
#![cfg(target_os = "linux")]
mod both;
mod common;

use both::*;
use std::{
    io::{Read, Write},
    os::unix::net::UnixListener,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use xen::{
    Around, ButtonPhase, Cursor, Event, Fill, Headless, HoverPhase, KeyCode, KeyValue, Keystroke,
    Modifiers, NamedKey, Outline, Picture, Pointer, PointerButton, Primitive, Rect, Render, Role,
    Scroll, Shape, TouchPhase, WindowCommand, clipboard,
};
use xen_lend::{
    Borrower, Ended, Friends, Lasts, Lender, Limits, LoanId, Meeting, News, Offer, Rights,
    Standing, Topic, View,
    wire::{Reason, ToLender},
};

#[test]
fn a_person_pairs_two_applications_and_one_shows_a_view_of_the_other() {
    let mut both = Both::paired(patience());
    let known = both.guest.app().borrower.friends().all();
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].name.as_str(), "Home");
    assert_eq!(known[0].program, Some(std::env::current_exe().unwrap()));
    let folder = PathBuf::from("/home/somebody/Pictures");
    both.ask("board", Topic::Folder(folder.clone()));
    let question = both.question();
    assert_eq!(question.friend.name.as_str(), "Guest");
    assert_eq!(
        (question.moved.clone(), question.may),
        (None, Rights::default())
    );
    assert_eq!(
        (question.view.as_str(), question.about.clone()),
        ("board", Topic::Folder(folder))
    );
    assert!(!question.runs_commands);
    both.until(|_, guest| guest.standing() == &Standing::Asks);
    // Nothing is composed for one that only asks, and it sees nothing.
    assert_eq!(both.home.app().composed, 0);
    assert!(both.home.app().lender.loans().is_empty());
    let nothing = both.seen();
    assert!(nothing.iter().all(|pixel| *pixel == nothing[0]));
    both.agree(Rights::ACT, Lasts::Once);
    assert_eq!(both.guest.app().view().rights(), Rights::ACT);
    assert!(both.seen() == at_home(0), "it looks as it does at home");
    // Tools read whose it is.
    let group = both.guest.find(Role::Group, "Home").unwrap();
    assert_eq!(group.target, Some(Here::View));
    // Giving it back closes the window at home.
    assert_eq!(both.home.windows().len(), 1);
    both.guest.app_mut().view = None;
    both.until(|home, _| matches!(home.news.last(), Some(News::Ended(_, Reason::Done))));
    both.settle();
    assert!(both.home.windows().is_empty());
}

#[test]
fn what_is_done_there_happens_at_home() {
    let mut both = Both::lent(Rights::ACT);
    // A pointer over the button looks as it does at home, and is told as the lender would.
    both.guest.move_to(Pointer::Mouse, 50. + 20., 40. + 20.);
    both.settle();
    let view = both.home.app().at;
    assert_eq!(view, None, "the window of the run is at hand again");
    let cursor = both.there(|guest| guest.scene().cursor_at(20., 20.));
    assert_eq!(cursor, Some(Cursor::Pointer));
    both.click(ON_BUTTON);
    both.until(|home, _| home.board.pressed == 1);
    both.settle();
    both.guest.leave(Pointer::Mouse, 300., 5.);
    both.settle();
    assert!(both.seen() == at_home(1), "the press is seen in both");
    // A press on something else of Guest's stays there.
    both.guest.click(5., 5.);
    both.settle();
    assert_eq!(both.guest.app().own_presses, 1);
    assert_eq!(both.home.app().board.pressed, 1);
}

#[test]
fn a_canvas_there_is_given_every_button_where_it_was_pressed() {
    let mut both = Both::lent(Rights::ACT);
    both.home.app_mut().board.heard.clear();
    let at = (50. + 120., 40. + 30.);
    let button = PointerButton::Middle;
    assert!(both.guest.button(button, true, at.0, at.1));
    // It is held, and leaves the view.
    both.guest.move_to(Pointer::Mouse, 390., 290.);
    both.guest.button(button, false, 390., 290.);
    both.until(|home, _| {
        let last = home.board.heard.iter().rev();
        let mut buttons = last.filter_map(|(_, event)| match event {
            Event::Button(button) => Some(button.phase),
            _ => None,
        });
        buttons.next() == Some(ButtonPhase::Up)
    });
    let heard: Vec<_> = both.home.app().board.heard.clone();
    let buttons: Vec<_> = heard
        .iter()
        .filter_map(|(target, event)| match event {
            Event::Button(input) => {
                assert_eq!((*target, input.button), (There::Canvas, button));
                Some((input.phase, input.point))
            }
            _ => None,
        })
        .collect();
    assert_eq!(buttons.first(), Some(&(ButtonPhase::Down, (120., 30.))));
    assert_eq!(buttons.last(), Some(&(ButtonPhase::Up, (340., 250.))));
    // The pointer that is outside by now is over nothing there.
    both.settle();
    let mut hovers = both.home.app().board.heard.iter().rev();
    let last = hovers.find_map(|(_, event)| match event {
        Event::Hover { phase, .. } => Some(*phase),
        _ => None,
    });
    assert!(matches!(last, None | Some(HoverPhase::Leave)), "{last:?}");
}

/// One loan, and the person who has the view puts it where it is wanted.
#[test]
fn a_view_goes_wherever_a_window_can_stand_and_nobody_is_asked_again() {
    let mut both = Both::lent(Rights::ACT);
    let loan = both.loan();
    both.write_in(IN_FIELD);
    both.guest.type_text("a");
    both.until(|home, _| home.board.written() == "a");
    both.settle();
    let inside = both.seen();

    // Attached to the right side of the window: the picture is the one that was there, before anything is sent for it.
    let place = Rect::new(400., 40., 200., 160.);
    both.guest.app_mut().at = At::Beside(place);
    both.guest.frame();
    assert!(both.there(|guest| guest.pixels().to_vec()) == inside);
    let window = both.guest.pixels().to_vec();
    let own = |pixel: &u32| *pixel == GROUND;
    assert!(
        window.iter().all(own),
        "nothing of it is left in the window"
    );

    // It is used there as anywhere: pressed, turned a wheel over, given every button, and typed in.
    both.there(|guest| {
        guest.focus(true);
        guest.move_to(Pointer::Mouse, 20., 20.);
    });
    both.settle();
    both.there(|guest| {
        assert_eq!(guest.scene().cursor_at(20., 20.), Some(Cursor::Pointer));
        guest.click(20., 20.);
    });
    both.until(|home, _| home.board.pressed == 1);
    both.home.app_mut().board.heard.clear();
    let button = PointerButton::Middle;
    both.there(|guest| {
        assert!(guest.wheel_by(120., 30., (0., 3.), false));
        assert!(guest.button(button, true, 120., 30.));
        guest.button(button, false, 110., 25.);
    });
    let heard = both.wait(|home, _| {
        let heard = home.board.heard.iter();
        let heard: Vec<_> = heard
            .filter_map(|(target, event)| match event {
                Event::Wheel { point, .. } => Some((*target, None, *point)),
                Event::Button(input) if input.phase != ButtonPhase::Move => {
                    Some((*target, Some(input.phase), input.point))
                }
                _ => None,
            })
            .collect();
        (heard.len() == 3).then_some(heard)
    });
    let canvas = |phase, at| (There::Canvas, phase, at);
    assert_eq!(
        heard,
        [
            canvas(None, (120., 30.)),
            canvas(Some(ButtonPhase::Down), (120., 30.)),
            canvas(Some(ButtonPhase::Up), (110., 25.)),
        ]
    );
    // What was written stays, and the next letter comes after it.
    both.there(|guest| guest.type_text("b"));
    both.until(|home, _| home.board.written() == "ab");
    // A press in the window itself takes the keyboard back.
    both.guest.click(5., 5.);
    both.until(|home, _| !home.focused);
    assert_eq!(both.guest.app().own_presses, 1);

    // It is composed for the size it has there.
    both.home.app_mut().board.field = None;
    both.there(|guest| guest.leave(Pointer::Mouse, 110., 25.));
    both.guest.app_mut().at = At::Beside(Rect::new(400., 0., 240., 300.));
    both.guest.frame();
    both.settle();
    assert!(both.there(|guest| guest.pixels().to_vec()) == composed((240, 300), 1));

    // On its own, and in the first one again.
    both.guest.app_mut().at = At::Apart;
    both.guest.frame();
    both.there(|guest| {
        guest.resize(200, 160);
        guest.focus(true);
        guest.frame();
    });
    both.settle();
    assert!(both.there(|guest| guest.pixels().to_vec()) == at_home(1));
    both.there(|guest| guest.click(20., 20.));
    both.until(|home, _| home.board.pressed == 2);
    both.there(|guest| guest.leave(Pointer::Mouse, 199., 159.));
    both.guest.app_mut().at = At::Inside;
    both.guest.frame();
    both.settle();
    assert!(both.seen() == at_home(2));

    assert_eq!(both.home.app().asks(), 1);
    assert_eq!(both.loan(), loan, "it is the same loan all the way");
}

#[test]
fn a_wheel_and_a_pinch_go_as_far_there_as_here() {
    let mut both = Both::lent(Rights::ACT);
    both.guest.app_mut().zoom = 1.25;
    both.guest.frame();
    both.settle();
    both.home.app_mut().board.heard.clear();
    let at = (50. + 120. / 1.25, 40. + 30. / 1.25);
    both.guest.move_to(Pointer::Mouse, at.0, at.1);
    assert!(both.guest.wheel_by(at.0, at.1, (4., 8.), true));
    assert!(both.guest.wheel_by(at.0, at.1, (0., 3.), false));
    let wheels = both.wait(|home, _| {
        let heard = home.board.heard.iter();
        let wheels: Vec<_> = heard
            .filter_map(|(target, event)| match event {
                Event::Wheel {
                    point,
                    delta,
                    precise,
                    ..
                } if *target == There::Canvas => Some((*point, *delta, *precise)),
                _ => None,
            })
            .collect();
        (wheels.len() == 2).then_some(wheels)
    });
    // It begins on a whole pixel, so a point can be half of one away.
    let near = |one: (f32, f32), other: (f32, f32)| {
        (one.0 - other.0).abs() <= 0.5 && (one.1 - other.1).abs() <= 0.5
    };
    assert!(near(wheels[0].0, (120., 30.)), "{wheels:?}");
    // The zoom is Guest's: a pixel of the wheel is one on the screen in both.
    assert!(near(wheels[0].1, (5., 10.)) && wheels[0].2, "{wheels:?}");
    assert!(near(wheels[1].1, (0., 3.)) && !wheels[1].2, "{wheels:?}");
}

#[test]
fn a_finger_is_a_finger_there() {
    let mut both = Both::lent(Rights::ACT);
    both.home.app_mut().board.heard.clear();
    // A tap presses.
    both.guest.touch(7, TouchPhase::Start, 70., 60.);
    both.guest.touch(7, TouchPhase::End, 70., 60.);
    both.until(|home, _| home.board.pressed == 1);
    // One that travels scrolls the rows.
    both.guest.touch(8, TouchPhase::Start, 90., 160.);
    for step in 1..=6 {
        let y = 160. - 10. * step as f32;
        both.guest.touch(8, TouchPhase::Move, 90., y);
        both.settle();
    }
    both.guest.touch(8, TouchPhase::End, 90., 100.);
    both.until(|home, _| {
        let mut heard = home.board.heard.iter();
        heard.any(|(target, event)| *target == There::Rows && matches!(event, Event::Scroll(_)))
    });
}

#[test]
fn what_is_typed_there_is_written_at_home() {
    let mut both = Both::lent(Rights::ACT);
    // Without the keyboard it takes no key.
    both.guest
        .key(Keystroke::new(KeyValue::Named(NamedKey::Enter)));
    assert_eq!(both.guest.app().own_keys, 1);
    // A press gives it the keyboard, and the lender a field to write in.
    both.write_in(IN_FIELD);
    both.guest.type_text("h");
    both.guest.key(
        Keystroke::new(KeyValue::Character("i"))
            .text("i")
            .code(KeyCode::KeyI),
    );
    both.guest.key_up(Keystroke::new(KeyValue::Character("i")));
    both.until(|home, _| home.board.written() == "hi");
    // An input method is shown where the lender writes: the caret stands after two letters.
    both.settle();
    let row = Rect::new(0., 0., 1., 14.);
    let editor = both.guest.app_mut().view.as_mut().unwrap().editor();
    assert_eq!(editor.unwrap().1.reveal_y(row), 83.);
    // Every key is the lender's, with two exceptions: those the application wants everywhere, and the one that leads
    // out.
    let tab = Keystroke::new(KeyValue::Named(NamedKey::Tab));
    both.guest.key(tab);
    both.until(|home, _| home.keys.iter().any(|(key, _)| key.contains("Tab")));
    both.home.app_mut().keys.clear();
    both.guest.key(tab.modifiers(Modifiers::CONTROL));
    assert_eq!(both.guest.app().own_keys, 2);
    let out = Keystroke::new(KeyValue::Named(NamedKey::Escape)).modifiers(Modifiers::SHIFT);
    both.guest.key(out);
    both.until(|home, _| !home.focused);
    both.settle();
    assert_eq!(both.home.app().keys, []);
    assert_eq!(both.guest.app().own_keys, 2, "it was for the view");
    both.guest
        .key(Keystroke::new(KeyValue::Character("x")).text("x"));
    both.settle();
    assert_eq!(both.guest.app().own_keys, 3);
    assert_eq!(both.home.app().board.written(), "hi");
}

#[test]
fn an_input_method_is_shown_in_the_view_wherever_the_caret_is_said_to_be() {
    let mut both = Both::lent(Rights::ACT);
    both.write_in(IN_FIELD);
    // The first is cut by the lower edge of the view, and nothing is seen of the others.
    for (y, seen) in [(155., 155.), (1e9, 0.), (-1e9, 0.)] {
        both.settle();
        both.home.app_mut().board.strays = Some(Rect::new(1e9, y, 2., 14.));
        // It is composed again.
        both.guest.type_text("a");
        both.settle();
        let editor = both.guest.app_mut().view.as_mut().unwrap().editor();
        let row = Rect::new(0., 0., 1., 1.);
        assert_eq!(editor.unwrap().1.reveal_y(row), seen, "{y}");
    }
}

#[test]
fn the_keyboard_follows_presses_and_the_window() {
    let mut both = Both::lent(Rights::ACT);
    both.click(IN_FIELD);
    both.until(|home, _| home.focused);
    // The window of the guest loses the keyboard, and gets it back.
    both.guest.focus(false);
    both.until(|home, _| !home.focused);
    both.guest.focus(true);
    both.until(|home, _| home.focused);
    both.guest.click(5., 5.);
    both.until(|home, _| !home.focused);
    both.guest.type_text("x");
    assert_eq!(both.guest.app().own_keys, 1);
}

#[test]
fn the_clipboard_is_reached_only_with_the_right_and_with_a_stroke() {
    let mut both = Both::lent(Rights::ACT);
    clipboard::write("a secret of the desktop");
    both.write_in(IN_FIELD);
    // It may use it and not paste.
    both.guest.key(control("v"));
    both.guest.type_text("a");
    both.until(|home, _| home.board.written() == "a");
    both.allow(Rights::PASTE);
    both.guest.key(control("v"));
    both.until(|home, _| home.board.written() == "aa secret of the desktop");
    // What is copied there is on the clipboard here, because a key asked for it.
    both.guest.key(control("c"));
    both.until(|_, _| clipboard::read().as_deref() == Some("from home"));
    // One that copies by itself reaches no clipboard: not its own desktop's, and not this one.
    clipboard::write("mine");
    both.home.app_mut().mutters = Some("by itself");
    both.guest.key(control("q"));
    both.until(|home, guest| home.mutters.is_none() && guest.view().title() == "Board — 2 tasks");
    both.settle();
    assert_eq!(clipboard::read().as_deref(), Some("mine"));
}

#[test]
fn a_view_that_may_only_be_seen_is_only_seen() {
    let mut both = Both::lent(Rights::SEE);
    assert!(both.seen() == at_home(0));
    both.home.app_mut().board.heard.clear();
    both.click(ON_BUTTON);
    both.guest.move_to(Pointer::Mouse, 50. + 120., 40. + 30.);
    both.guest.type_text("x");
    both.settle();
    assert_eq!(both.home.app().board.pressed, 0);
    assert!(both.home.app().board.heard.is_empty());
    assert!(both.home.app().keys.is_empty() && !both.home.app().focused);
    // The person lets it be used after all. It was pressed, and has the keyboard at once.
    both.allow(Rights::ACT);
    both.until(|home, _| home.focused);
    both.click(ON_BUTTON);
    both.until(|home, _| home.board.pressed == 1);
}

#[test]
fn a_no_is_a_no_for_a_while() {
    let mut both = Both::paired(firm());
    both.ask("board", Topic::Nothing);
    let question = both.question();
    both.home.app_mut().lender.refuse(question.loan);
    assert_eq!(both.ended(), Ended::Refused);
    both.until(|home, _| home.news.last() == Some(&News::Withdrawn(question.loan)));
    // Asked again at once, nobody is bothered.
    both.home.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::Refused);
    assert!(
        both.home.app().news.is_empty(),
        "{:?}",
        both.home.app().news
    );
    // After a while it is a question again.
    std::thread::sleep(NO);
    both.ask("board", Topic::Nothing);
    both.agree(Rights::SEE, Lasts::Once);
    assert!(both.seen() == at_home(0));
}

#[test]
fn a_question_that_is_dropped_asks_nobody_any_more() {
    let mut both = Both::paired(patience());
    both.ask("board", Topic::Nothing);
    let question = both.question();
    both.guest.app_mut().view = None;
    both.until(|home, _| home.news.last() == Some(&News::Withdrawn(question.loan)));
    // An answer that comes too late is given to nobody.
    let lender = &mut both.home.app_mut().lender;
    lender
        .lend(question.loan, Rights::PASTE, Lasts::Once)
        .unwrap();
    both.settle();
    assert!(both.home.app().lender.loans().is_empty());
    assert!(both.home.windows().is_empty());
}

#[test]
fn nobody_gets_what_is_not_offered() {
    let mut both = Both::paired(patience());
    for (view, about) in [
        ("vault", Topic::Nothing),
        ("board", Topic::Files(vec!["/etc/passwd".into()])),
        ("Board", Topic::Nothing),
        ("board", Topic::Folder("relative".into())),
    ] {
        both.ask(view, about.clone());
        assert_eq!(both.ended(), Ended::Unknown, "{view} {about:?}");
    }
    both.settle();
    assert!(
        both.home.app().news.is_empty(),
        "{:?}",
        both.home.app().news
    );
}

#[test]
fn one_that_is_not_paired_gets_nowhere() {
    let mut both = Both::strangers(patience());
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::NotPaired);
    // It says it is paired, and knows the key of the other. The other does not know it.
    let mut other = Both::paired(patience());
    let friend = other.home.app().lender.friends().all()[0].key;
    other.home.app().lender.friends().part(&friend).unwrap();
    other.ask("board", Topic::Nothing);
    assert_eq!(other.ended(), Ended::TurnedAway);
    other.settle();
    assert!(other.home.app().news.is_empty());
}

#[test]
fn nobody_is_paired_unless_the_person_said_so_in_both() {
    // Nobody opened Home for it.
    let mut both = Both::strangers(patience());
    let guest = both.guest.app_mut();
    guest.pairing = Some(guest.borrower.pair(&home(), Duration::from_secs(2)));
    both.until(|_, guest| {
        guest.pairing.as_ref().unwrap().meeting() == Meeting::Unpaired(Ended::TurnedAway)
    });
    assert!(both.home.app().news.is_empty());
    for (here, there) in [(true, false), (false, true), (false, false)] {
        both.home.app_mut().lender.pair(Duration::from_secs(60));
        both.call_to_pair();
        let shown = both.meet().1.digits;
        both.home.app_mut().lender.agree(shown, there);
        both.guest.app_mut().pairing.as_mut().unwrap().agree(here);
        both.until(|_, guest| {
            matches!(
                guest.pairing.as_ref().unwrap().meeting(),
                Meeting::Unpaired(_)
            )
        });
        both.until(|home, _| home.news.last() == Some(&News::Unpaired));
        both.home.app_mut().news.clear();
        assert!(both.home.app().lender.friends().all().is_empty());
        assert!(both.guest.app().borrower.friends().all().is_empty());
    }
}

#[test]
fn a_yes_is_for_the_digits_it_was_said_to() {
    let mut both = Both::strangers(patience());
    let lender = &mut both.home.app_mut().lender;
    lender.pair(Duration::from_secs(60));
    // Somebody else is there first, and says yes at once.
    let (other, mut first) = both.stranger("org.example.mallory", "Mallory");
    let before = both.shown();
    first.agree(true);
    both.until(|_, _| matches!(first.meeting(), Meeting::Meets(_)));
    // The person opens it again, for the one that is meant.
    let lender = &mut both.home.app_mut().lender;
    lender.pair(Duration::from_secs(60));
    both.call_to_pair();
    both.until(
        |home, _| matches!(home.news.last(), Some(News::Meets(one)) if one.digits != before.digits),
    );
    let (here, there) = both.meet();
    assert_eq!(here.digits, there.digits);
    // A yes to what was shown before is about nobody who is there now.
    let lender = &mut both.home.app_mut().lender;
    lender.agree(before.digits, true);
    let guest = both.guest.app_mut().pairing.as_mut().unwrap();
    guest.agree(true);
    both.settle();
    assert!(both.home.app().lender.friends().all().is_empty());
    let lender = &mut both.home.app_mut().lender;
    lender.agree(there.digits, true);
    both.until(|home, _| matches!(home.news.last(), Some(News::Paired(_))));
    let known = both.home.app().lender.friends().all();
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].name.as_str(), "Guest");
    both.until(|_, _| matches!(first.meeting(), Meeting::Unpaired(_)));
    assert!(other.friends().all().is_empty());
    // And nothing was said of it that could be taken for something about the other.
    assert!(!both.home.app().news.contains(&News::Unpaired));
}

#[test]
fn a_pairing_that_was_closed_pairs_nobody() {
    let mut both = Both::strangers(patience());
    let lender = &mut both.home.app_mut().lender;
    lender.pair(Duration::from_secs(60));
    both.call_to_pair();
    let (_, there) = both.meet();
    let lender = &mut both.home.app_mut().lender;
    lender.agree(there.digits, true);
    both.settle();
    // The person thinks better of it, before the yes in the other.
    both.home.app_mut().lender.stop_pairing();
    both.until(|home, _| home.news.last() == Some(&News::Unpaired));
    let guest = both.guest.app_mut().pairing.as_mut().unwrap();
    guest.agree(true);
    both.settle();
    assert!(both.home.app().lender.friends().all().is_empty());
    assert!(!both.home.app().lender.is_pairing());
}

#[test]
fn whoever_has_a_friends_identity_takes_its_place_and_the_person_is_told() {
    let mut both = Both::lent(Rights::ACT);
    let before = both.home.app().lender.friends().all()[0].clone();
    for yes in [false, true] {
        let lender = &mut both.home.app_mut().lender;
        lender.pair(Duration::from_secs(60));
        let (_, mut pairing) = both.stranger("org.example.guest", "Guest 2");
        let stranger = both.shown();
        assert_eq!(stranger.replaces.as_ref(), Some(&before));
        both.until(|_, _| matches!(pairing.meeting(), Meeting::Meets(_)));
        pairing.agree(true);
        let lender = &mut both.home.app_mut().lender;
        lender.agree(stranger.digits, yes);
        both.until(|home, _| {
            matches!(
                home.news.last(),
                Some(News::Paired(_) | News::Unpaired | News::Ended(..))
            )
        });
        if !yes {
            assert_eq!(both.standing(), Standing::Shows);
            let known = both.home.app().lender.friends().all();
            assert_eq!(known, std::slice::from_ref(&before));
        }
    }
    // What the one that was there had is over, and it is a stranger now.
    assert_eq!(both.ended(), Ended::Over(Reason::Withdrawn));
    let known = both.home.app().lender.friends().all();
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].name.as_str(), "Guest 2");
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::TurnedAway);
    // One with an identity of its own takes nobody's place.
    let lender = &mut both.home.app_mut().lender;
    lender.pair(Duration::from_secs(60));
    let (_, _pairing) = both.stranger("org.example.another", "Another");
    assert_eq!(both.shown().replaces, None);
}

#[test]
fn whoever_is_replaced_while_the_application_borrows_loses_what_it_was_lent() {
    let mut both = Both::lent(Rights::ACT);
    // The application that lends borrows too, with the same friends. There is another with the identity of the one that
    // has a view of it, and the person has the two paired from this side.
    let again = friends("org.example.guest", "Guest 2");
    let identity = again.own().id;
    let again = Home::lends(&both.place.0, again, patience());
    let mut again = Headless::new(again, 400, 300);
    again.frame();
    again.app_mut().lender.pair(Duration::from_secs(60));
    let known = both.home.app().lender.friends().clone();
    let borrower = Borrower::new(known.clone())
        .patience(patience())
        .at(&both.place.0);
    let mut pairing = borrower.pair(&identity, Duration::from_secs(5));
    let digits = both.wait(|_, _| {
        if again.needs_frame() {
            again.frame();
        }
        match again.app().news.last() {
            Some(News::Meets(stranger)) => Some(stranger.digits),
            _ => None,
        }
    });
    both.until(|_, _| matches!(pairing.meeting(), Meeting::Meets(_)));
    assert_eq!(both.standing(), Standing::Shows);
    pairing.agree(true);
    again.app_mut().lender.agree(digits, true);
    assert_eq!(both.ended(), Ended::Over(Reason::Withdrawn));
    both.until(|home, _| {
        let last = home.news.last();
        matches!(last, Some(News::Ended(_, Reason::Withdrawn)))
    });
    let known = known.all();
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].name.as_str(), "Guest 2");
}

#[test]
fn what_is_shown_here_ends_when_the_two_are_parted_here() {
    let mut both = Both::lent(Rights::ACT);
    both.click(IN_FIELD);
    both.until(|home, _| home.focused);
    let known = both.guest.app().borrower.friends().clone();
    both.home.app_mut().keys.clear();
    known.part(&known.all()[0].key).unwrap();
    // Not a letter more goes there.
    both.guest.key(control("s"));
    assert_eq!(both.ended(), Ended::NotPaired);
    both.until(|home, _| matches!(home.news.last(), Some(News::Ended(..))));
    assert_eq!(both.home.app().keys, []);
    assert!(both.home.app().lender.loans().is_empty());
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::NotPaired);
}

#[test]
fn what_is_taken_back_is_gone_at_once() {
    let mut both = Both::lent(Rights::PASTE);
    both.click(IN_FIELD);
    both.until(|home, _| home.focused);
    let friend = both.home.app().lender.loans()[0].friend.key;
    // A button is down there meanwhile.
    both.guest
        .button(PointerButton::Middle, true, 50. + 120., 40. + 30.);
    both.home
        .app_mut()
        .lender
        .take_back(&friend, "board")
        .unwrap();
    assert_eq!(both.ended(), Ended::Over(Reason::Withdrawn));
    both.settle();
    assert!(both.home.windows().is_empty() && both.home.app().lender.loans().is_empty());
    // Not a pixel of it is left, and nothing done where it was goes anywhere.
    let nothing = both.seen();
    assert!(nothing.iter().all(|pixel| *pixel == nothing[0]));
    both.home.app_mut().board.heard.clear();
    let keys = both.home.app().keys.len();
    both.guest
        .button(PointerButton::Middle, false, 50. + 120., 40. + 30.);
    both.click(ON_BUTTON);
    both.guest.type_text("x");
    both.settle();
    assert!(both.home.app().board.heard.is_empty());
    assert_eq!(both.home.app().keys.len(), keys);
}

#[test]
fn no_right_at_all_is_the_end_of_it() {
    let mut both = Both::lent(Rights::PASTE);
    let loan = both.loan();
    let lender = &mut both.home.app_mut().lender;
    lender.lend(loan, Rights::default(), Lasts::Once).unwrap();
    assert_eq!(both.ended(), Ended::Over(Reason::Withdrawn));
    both.settle();
    assert!(both.home.windows().is_empty());
    // Of what was allowed for good, nothing is left either.
    both.home.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::UntilTakenBack);
    let loan = both.loan();
    let lender = &mut both.home.app_mut().lender;
    lender
        .lend(loan, Rights::default(), Lasts::UntilTakenBack)
        .unwrap();
    assert_eq!(both.ended(), Ended::Over(Reason::Withdrawn));
    assert_eq!(both.home.app().lender.friends().all()[0].rights, []);
    both.home.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    let question = both.question();
    assert_eq!(question.may, Rights::default());
    // To a question it is a no.
    let lender = &mut both.home.app_mut().lender;
    lender
        .lend(question.loan, Rights::default(), Lasts::Once)
        .unwrap();
    assert_eq!(both.ended(), Ended::Refused);
}

/// Keeps nothing while it is told that there is no room.
#[derive(Clone, Default)]
struct Full(std::sync::Arc<std::sync::Mutex<(Option<Vec<u8>>, bool)>>);

impl xen_lend::Keeper for Full {
    fn load(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        Ok(self.0.lock().unwrap().0.clone())
    }
    fn keep(&mut self, what: &[u8]) -> std::io::Result<()> {
        let mut kept = self.0.lock().unwrap();
        if kept.1 {
            return Err(std::io::Error::other("no room"));
        }
        kept.0 = Some(what.to_vec());
        Ok(())
    }
}

#[test]
fn what_is_taken_back_is_not_allowed_again_by_what_was_kept() {
    let full = Full::default();
    let own = || introduction("org.example.home", "Home");
    let open = || Friends::open(own(), full.clone()).unwrap();
    let mut both = Both::strangers(patience());
    both.home.app_mut().lender.close();
    let home = Home::lends(&both.place.0, open(), patience());
    both.home = Headless::new(home, 400, 300);
    both.turn();
    both.pair();
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::UntilTakenBack);
    let friend = both.home.app().lender.friends().all()[0].key;
    // There is no room to write it down. It ends all the same, and is a question from here on.
    full.0.lock().unwrap().1 = true;
    let lender = &mut both.home.app_mut().lender;
    assert!(lender.take_back(&friend, "board").is_err());
    assert_eq!(both.ended(), Ended::Over(Reason::Withdrawn));
    both.home.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    assert_eq!(both.question().may, Rights::default());
    // It is lent, and the application is told that the person will be asked again.
    let question = both.question();
    let lender = &mut both.home.app_mut().lender;
    let kept = lender.lend(question.loan, Rights::PASTE, Lasts::UntilTakenBack);
    assert!(kept.is_err());
    both.shows();
    full.0.lock().unwrap().1 = false;
    let lender = &mut both.home.app_mut().lender;
    lender
        .lend(question.loan, Rights::PASTE, Lasts::UntilTakenBack)
        .unwrap();
    both.guest.app_mut().view = None;
    both.settle();
    // The application runs a second time, and there the person takes it back.
    let mut second = Lender::new(open());
    second.take_back(&friend, "board").unwrap();
    both.home.app_mut().lender.close();
    let redraw = both.home.app().redraw.clone().unwrap();
    both.home.app_mut().lender.open(redraw).unwrap();
    both.home.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    assert_eq!(both.question().may, Rights::default());
    second.friends().part(&friend).unwrap();
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::TurnedAway);
}

#[test]
fn an_application_of_another_day_is_none_that_turns_away() {
    let mut both = Both::paired(patience());
    both.home.app_mut().lender.close();
    // It speaks the next version of the handshake, and says so to whoever knocks with this one.
    let door = both.place.0.join("xen-lend/org.example.home.door");
    let door = UnixListener::bind(door).unwrap();
    let stands = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut caller, _) = door.accept().unwrap();
            caller.read_exact(&mut [0; 10]).unwrap();
            caller.write_all(b"xen-lend\x02").unwrap();
        }
    });
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::Over(Reason::Version));
    // To be paired it knocks once, and not until it is let in.
    both.call_to_pair();
    let met = both.wait(|_, guest| match guest.pairing.as_ref()?.meeting() {
        Meeting::Unpaired(why) => Some(why),
        _ => None,
    });
    assert_eq!(met, Ended::Over(Reason::Version));
    stands.join().unwrap();
}

#[test]
fn a_lender_says_nothing_the_borrower_does_not_allow_and_the_loan_goes_on() {
    let few = Limits {
        name: 5,
        paste: 4,
        label: 3,
        ..Limits::default()
    };
    let mut both = Both::allowing(patience(), Limits::default(), few);
    both.pair();
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::Once);
    clipboard::write("mine");
    both.click(IN_FIELD);
    both.until(|home, _| home.board.field.is_some() && home.focused);
    // It calls itself more than there is room for.
    both.guest.key(control("q"));
    both.until(|_, guest| guest.view.as_ref().unwrap().title() == "Board");
    // Half of what was copied is something else: it does not cross at all.
    both.guest.key(control("c"));
    both.guest.type_text("b");
    both.until(|home, _| home.board.written() == "b");
    both.settle();
    assert_eq!(clipboard::read().as_deref(), Some("mine"));
    assert_eq!(both.standing(), Standing::Shows);
}

#[test]
fn a_borrower_says_nothing_the_lender_does_not_allow_and_the_loan_goes_on() {
    let few = Limits {
        text: 4,
        paste: 8,
        side: 190.,
        ..Limits::default()
    };
    let mut both = Both::allowing(patience(), few, Limits::default());
    both.pair();
    both.ask("board", Topic::Nothing);
    both.agree(Rights::PASTE, Lasts::Once);
    // The view is asked for before that is known. It is as wide as it may be, and the rest of its place is as it was.
    let seen = both.seen();
    let ground = GROUND;
    let row = &seen[150 * 200..151 * 200];
    assert!(row[..189].iter().all(|pixel| *pixel != ground));
    assert!(row[189..].iter().all(|pixel| *pixel == ground));
    clipboard::write("a secret of the desktop");
    both.click(IN_FIELD);
    both.until(|home, _| home.board.field.is_some() && home.focused);
    // What is pasted or typed is something else if it is cut: what is too long does not cross at all.
    both.guest.key(control("v"));
    for text in ["more", "a word that is longer"] {
        both.guest
            .key(Keystroke::new(KeyValue::Character(text)).text(text));
    }
    both.guest.type_text("b");
    both.until(|home, _| home.board.written() == "moreb");
    clipboard::write("a secret");
    both.guest.key(control("v"));
    both.until(|home, _| home.board.written() == "moreba secret");
    // A button that is let go of further away than anything may lie is let go of all the same.
    let button = PointerButton::Middle;
    both.guest.button(button, true, 50. + 120., 40. + 30.);
    both.guest.button(button, false, 390., 290.);
    let end = both.wait(|home, _| {
        let mut heard = home.board.heard.iter();
        heard.find_map(|(_, event)| match event {
            Event::Button(input) if input.phase == ButtonPhase::Up => Some(input.point),
            _ => None,
        })
    });
    assert_eq!(end, (190., 190.));
    assert_eq!(both.standing(), Standing::Shows);
}

/// Everything that is done with a view, where home and guest allow each other this. Returns how it stands then.
fn is_used(here: Limits, there: Limits) -> Standing {
    let mut both = Both::allowing(patience(), here, there);
    both.pair();
    both.ask("board", Topic::Text("a word".into()));
    let view = both.guest.app_mut().view.as_mut().unwrap();
    view.set_around(Some(Around {
        ground: 0x0010_1010,
        ink: 0x00f0_f0f0,
        accent: 0x0040_80ff,
    }));
    view.turn(&Topic::Folder("/home/somebody".into()));
    let over = |standing: &Standing| matches!(standing, Standing::Ended(_));
    both.until(|home, guest| {
        matches!(home.news.last(), Some(News::Asks(_))) || over(guest.standing())
    });
    if let Some(News::Asks(question)) = both.home.app().news.last() {
        let loan = question.loan;
        let lender = &mut both.home.app_mut().lender;
        lender.lend(loan, Rights::PASTE, Lasts::Once).unwrap();
        lender.about(loan, Topic::Folder("/home/somebody".into()));
    }
    both.until(|_, guest| guest.standing() == &Standing::Shows || over(guest.standing()));
    both.settle();
    clipboard::write("something else");
    clipboard::write_primary("selected");
    for command in [
        WindowCommand::Paste,
        WindowCommand::PastePrimary,
        WindowCommand::Size(300, 200),
        WindowCommand::Attention,
    ] {
        both.home.app_mut().presses = Does::Asks(command);
        both.click(ON_BUTTON);
        both.settle();
    }
    for does in [
        Does::Selects("a word that was selected"),
        Does::Chooses(Topic::Files(vec!["/etc/hosts".into(), "/etc/fstab".into()])),
    ] {
        both.home.app_mut().presses = does;
        both.click(ON_BUTTON);
        both.settle();
    }
    both.home.app_mut().presses = Does::Nothing;
    for point in [ON_CANVAS, IN_OTHER, IN_FIELD] {
        both.click(point);
    }
    let (x, y) = both.at(ON_ROWS);
    both.guest.wheel(x, y, Scroll::Lines(3.));
    both.guest.files_hover(Some((x, y)));
    both.settle();
    both.guest.drop_files(&["/etc/hosts".into()], x, y);
    both.guest.type_text("a word and");
    for letter in ["v", "c", "q"] {
        both.guest.key(control(letter));
    }
    let lender = &mut both.home.app_mut().lender;
    lender.offers(vec![Offer::new("something-else").about_files()]);
    for grown in [2., 1.25, 1.] {
        both.guest.app_mut().grown = grown;
        both.guest.frame();
        both.turn();
    }
    both.settle();
    let standing = both.standing();
    // Whoever lends knows as well whether it is over.
    let loans = both.home.app().lender.loans().len();
    assert_eq!(loans, usize::from(!over(&standing)), "{standing:?}");
    standing
}

#[test]
fn whatever_a_limit_is_a_view_is_shown_or_both_are_told_why_not() {
    let set_to = |number: u8, most: u64| {
        let hello = common::hello([number].into_iter(), most);
        match ToLender::read(&hello, &Limits::default()) {
            Ok(ToLender::Hello { limits, .. }) => limits,
            other => panic!("{other:?}"),
        }
    };
    // Without these there is no question and no picture: a message, the name of the view, the text it is about, pieces
    // and the time they take. Whatever else is not allowed is left out or not said, and ends nothing.
    let needed = [1, 3, 7, 9, 25];
    let goes_through = |number: u8| {
        for most in [0, 1, u64::MAX] {
            let (usual, odd) = (Limits::default(), set_to(number, most));
            for (here, there) in [(&odd, &usual), (&usual, &odd)] {
                let standing = is_used(here.clone(), there.clone());
                let own = here == &usual;
                let may_end = most < 2 && needed.contains(&number);
                let fine = match standing {
                    Standing::Shows => true,
                    // Both have a word for it: nobody takes the other for one that is broken.
                    Standing::Ended(Ended::Over(Reason::TooMuch)) => may_end,
                    // Whoever does not allow itself to ask did not.
                    Standing::Ended(Ended::Unknown) => may_end && own,
                    _ => false,
                };
                let whose = if own { "there" } else { "here" };
                assert!(fine, "limit {number} is {most} {whose}: {standing:?}");
            }
        }
    };
    std::thread::scope(|scope| {
        common::LIMITS.for_each(|number| drop(scope.spawn(move || goes_through(number))));
    });
}

#[test]
fn a_view_that_goes_from_screen_to_screen_is_shown_on_each() {
    let mut both = Both::lent(Rights::SEE);
    let before = both.home.app().composed;
    for at in 0..600 {
        // Every frame is on another one. The lender has a turn now and then, and what it composed is on its way while
        // the view is somewhere else already.
        both.guest.app_mut().grown = [1., 2., 1.25, 2., 1., 1.5, 1.75][at % 7];
        both.guest.frame();
        if at % 5 < 2 {
            both.turn();
        }
        std::thread::sleep(Duration::from_micros(at as u64 % 4 * 100));
    }
    let composed = both.home.app().composed - before;
    assert!(composed > 20, "only {composed} pictures were made");
    both.guest.app_mut().grown = 1.;
    both.guest.frame();
    both.settle();
    assert_eq!(both.standing(), Standing::Shows);
    assert!(both.seen() == at_home(0));
}

#[test]
fn a_picture_is_not_drawn_where_it_would_take_more_than_it_may() {
    let mut both = Both::lent(Rights::SEE);
    both.home.app_mut().board.letters = 100;
    both.guest.app_mut().grown = 0.25;
    both.guest.frame();
    both.settle();
    let letters = |both: &mut Both| {
        both.there(|guest| {
            let all = guest.scene().primitives.iter();
            let text = all.filter(|one| matches!(one, Primitive::Text { .. }));
            text.count()
        })
    };
    assert_eq!(letters(&mut both), 100);
    // The view grows, and the lender is silent. Each letter would have a mask sixteen times as large.
    both.guest.app_mut().grown = 1.;
    for _ in 0..3 {
        both.guest.frame();
        assert_eq!(letters(&mut both), 0);
    }
    assert_eq!(both.standing(), Standing::Shows);
    // It answers with as many as there is room for then.
    both.settle();
    let fits = letters(&mut both);
    assert!((1..100).contains(&fits), "{fits} letters");
}

#[test]
fn what_nobody_saw_is_not_pressed() {
    let mut both = Both::lent(Rights::ACT);
    both.home.app_mut().board.letters = 100;
    both.guest.app_mut().grown = 0.25;
    both.guest.frame();
    both.settle();
    let has = |both: &Both| both.guest.app().view().has_picture();
    assert!(has(&both));
    both.guest.app_mut().grown = 1.;
    both.guest.app_mut().told = 0;
    both.guest.frame();
    // The application is told that there is nothing to see, and that it may say so.
    assert!(!has(&both) && both.guest.needs_frame());
    both.guest.frame();
    assert_eq!(both.guest.app().told, 1);
    // A press where the button will be, once there is one again.
    both.click(ON_BUTTON);
    both.until(|home, _| {
        let mut heard = home.board.heard.iter();
        heard.any(|(target, _)| *target == There::Button) || home.focused
    });
    both.settle();
    assert_eq!(both.home.app().board.pressed, 0);
    assert!(has(&both));
    both.click(ON_BUTTON);
    both.until(|home, _| home.board.pressed == 1);
}

#[test]
fn a_view_between_two_pixels_is_as_large_for_one_side_as_for_the_other() {
    // Two bytes of masks for each pixel of the view, and nothing else: two drawings as large as it, to the last byte.
    let tight = Limits {
        masks: 0,
        ..Limits::default()
    };
    let mut both = Both::allowing(patience(), tight.clone(), tight);
    both.pair();
    both.guest.resize(1500, 1200);
    let ring = Outline::new().circle(50., 50., 40.);
    let drawing = |_| {
        let shape = Shape::builder(Rect::new(0., 0., 100., 100.));
        shape.fill(&ring, Fill::EvenOdd).build()
    };
    both.home.app_mut().board.drawings = (0..3).map(drawing).collect();
    both.guest.app_mut().area = Rect::new(0., 0., 600., 600.);
    both.ask("board", Topic::Nothing);
    both.agree(Rights::SEE, Lasts::Once);
    for (size, zoom, grown, there) in [
        ((600., 600.), 1., 1., 1.),
        ((700.3, 533.49), 1., 1.25, 1.),
        ((612.7, 580.5), 1.25, 1., 1.25),
        ((533.3, 501.1), 0.9, 1.5, 1.25),
        ((733.4, 700.6), 1., 1.1, 0.8),
    ] {
        let guest = both.guest.app_mut();
        guest.area = Rect::new(10.3, 20.7, size.0, size.1);
        (guest.zoom, guest.grown) = (zoom, grown);
        both.home.app_mut().zoom = there;
        both.guest.frame();
        // The masks of what is shown, once it is what was made for this place.
        let whole = |length: f32| (length * zoom * grown).round() as u32;
        let mask = (whole(size.0), whole(size.1));
        let late = Instant::now() + Duration::from_secs(10);
        loop {
            both.turn();
            let masks = both.there(|guest| {
                let pieces = guest.scene().primitives.iter();
                let masks = pieces.filter_map(|one| match one {
                    Primitive::Glyphs { glyphs, .. } => Some(glyphs.masks()[0].0.size()),
                    _ => None,
                });
                masks.collect::<Vec<_>>()
            });
            if masks == [mask, mask] {
                break;
            }
            let what = format!("{size:?}, enlarged by {zoom}, {grown} and there by {there}");
            assert_eq!(both.standing(), Standing::Shows, "{what}");
            assert!(Instant::now() < late, "{what}: {masks:?} and not {mask:?}");
        }
    }
}

#[test]
fn a_loan_ends_with_its_window() {
    let icon = Picture::rgba(8, 8, vec![200; 8 * 8 * 4]).unwrap();
    // The window that opens for it again knows nothing of what crossed: pixels were sent a second time then, or a
    // picture had a number the other side had asked with already, and neither said another word.
    for icon in [Some(icon), None] {
        for (between, after) in [
            // The application is locked for one round, or calls it something else from then on.
            (None, There::Lent as fn(LoanId) -> There),
            (Some(There::Moved as fn(LoanId) -> There), There::Moved),
        ] {
            let mut both = Both::paired(patience());
            both.home.app_mut().board.icon.clone_from(&icon);
            both.ask("board", Topic::Nothing);
            both.agree(Rights::ACT, Lasts::Once);
            let loan = both.loan();
            both.home.app_mut().names = between;
            both.home.frame();
            both.home.app_mut().names = Some(after);
            both.home.frame();
            assert_eq!(both.ended(), Ended::Over(Reason::Gone));
            let gone = News::Ended(loan, Reason::Gone);
            both.until(|home, _| home.news.last() == Some(&gone));
            both.settle();
            assert!(both.home.windows().is_empty());
            // It can be asked for again.
            both.ask("board", Topic::Nothing);
            both.agree(Rights::ACT, Lasts::Once);
            assert!(both.standing() == Standing::Shows);
        }
    }
}

#[test]
fn a_door_that_was_taken_away_can_be_opened_again() {
    let mut both = Both::lent(Rights::ACT);
    assert!(both.home.app().lender.is_open());
    let door = both.place.0.join("xen-lend/org.example.home.door");
    std::fs::rename(&door, both.place.0.join("elsewhere")).unwrap();
    assert!(!both.home.app().lender.is_open());
    let view = both.guest.app_mut().view.take();
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::NotThere);
    let redraw = both.home.app().redraw.clone().unwrap();
    both.home.app_mut().lender.open(redraw).unwrap();
    assert!(both.home.app().lender.is_open());
    // What was lent went on, and whoever calls is heard.
    both.guest.app_mut().put(view.unwrap());
    both.guest.frame();
    both.settle();
    assert_eq!(both.standing(), Standing::Shows);
    both.click(ON_BUTTON);
    both.until(|home, _| home.board.pressed == 1);
    both.home.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    both.question();
}

#[test]
fn whoever_closes_the_application_that_lends_closes_what_it_lends() {
    let mut both = Both::lent(Rights::ACT);
    assert!(both.home.close());
    both.home.frame();
    assert!(both.home.is_over());
    let nothing = Headless::new(
        Home::lends(
            &both.place.0,
            friends("org.example.other", "Other"),
            patience(),
        ),
        400,
        300,
    );
    drop(std::mem::replace(&mut both.home, nothing));
    assert_eq!(both.ended(), Ended::Over(Reason::Quit));
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::NotThere);
}

#[test]
fn what_is_covered_is_not_seen_by_asking_again() {
    let mut both = Both::paired(patience());
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::WhileBothRun);
    let first = both.loan();
    both.home.app_mut().lender.cover(first, true);
    let first = both.guest.app_mut().view.take();
    both.ask("board", Topic::Text("again".into()));
    both.until(|_, guest| guest.standing() == &Standing::Covered);
    both.settle();
    let nothing = both.seen();
    assert!(nothing.iter().all(|pixel| *pixel == nothing[0]));
    let loans = both.home.app().lender.loans();
    assert_eq!(loans.len(), 2);
    assert!(loans.iter().all(|loan| loan.covered), "{loans:?}");
    let news = both.home.app().news.last().cloned();
    assert_eq!(news, Some(News::Lends(loans[1].clone())));
    both.click(ON_BUTTON);
    both.settle();
    assert_eq!(both.home.app().board.pressed, 0);
    both.guest.leave(Pointer::Mouse, 300., 5.);
    // The person shows this one.
    both.home.app_mut().lender.cover(loans[1].id, false);
    both.shows();
    assert!(both.seen() == at_home(0));
    let covered = both.home.app().lender.loans();
    let covered: Vec<_> = covered.iter().map(|loan| loan.covered).collect();
    assert_eq!(covered, [true, false]);
    // Nor by giving it back first: one that was covered as it ended is covered as it begins.
    drop(first);
    both.guest.app_mut().view = None;
    both.until(|home, _| home.lender.loans().is_empty());
    let is_covered = |_: &Home, guest: &Guest| guest.standing() == &Standing::Covered;
    for _ in 0..2 {
        both.ask("board", Topic::Nothing);
        both.until(is_covered);
        both.until(|home, _| home.lender.loans().len() == 1);
        assert!(both.home.app().lender.loans()[0].covered);
        both.guest.app_mut().view = None;
        both.until(|home, _| home.lender.loans().is_empty());
    }
    both.ask("board", Topic::Nothing);
    both.until(is_covered);
    both.until(|home, _| home.lender.loans().len() == 1);
    let loan = both.loan();
    both.home.app_mut().lender.cover(loan, false);
    both.shows();
    // Once the person has shown it, it is seen again.
    both.guest.app_mut().view = None;
    both.until(|home, _| home.lender.loans().is_empty());
    both.ask("board", Topic::Nothing);
    both.shows();
    assert!(both.seen() == at_home(0));
    // One that is asked about can be covered before it is answered, and says so with the answer.
    both.home.app_mut().news.clear();
    both.guest.app_mut().view = None;
    both.settle();
    both.ask("shell", Topic::Nothing);
    let question = both.question();
    let lender = &mut both.home.app_mut().lender;
    lender.cover(question.loan, true);
    lender
        .lend(question.loan, Rights::SEE, Lasts::Once)
        .unwrap();
    both.until(is_covered);
    both.until(|home, _| home.lender.loans().len() == 1);
    assert!(both.home.app().lender.loans()[0].covered);
}

#[test]
fn a_no_answers_every_question_about_the_same() {
    let mut both = Both::paired(patience());
    let views: Vec<_> = (0..3)
        .map(|_| {
            let guest = both.guest.app();
            guest
                .borrower
                .ask(&home(), "board", Topic::Nothing, Here::View)
        })
        .collect();
    let mut views = views;
    both.ask("shell", Topic::Nothing);
    both.until(|home, _| {
        let asks = |news: &&News| matches!(news, News::Asks(_));
        home.news.iter().filter(asks).count() == 4
    });
    let about_the_board = |news: &News| match news {
        News::Asks(question) if question.view == "board" => Some(question.loan),
        _ => None,
    };
    let one = both.home.app().news.iter().find_map(about_the_board);
    both.home.app_mut().lender.refuse(one.unwrap());
    both.until(|_, _| {
        views.iter_mut().all(|view| {
            view.news();
            view.standing() == &Standing::Ended(Ended::Refused)
        })
    });
    // The other question is another one.
    both.until(|_, guest| guest.standing() == &Standing::Asks);
    both.until(|home, _| {
        let withdrawn = |news: &&News| matches!(news, News::Withdrawn(_));
        home.news.iter().filter(withdrawn).count() == 3
    });
}

#[test]
fn a_view_of_a_size_nobody_has_shows_nothing_and_goes_on() {
    let mut both = Both::lent(Rights::ACT);
    let area = both.guest.app().area;
    both.guest.app_mut().area = Rect::new(area.x, area.y, 30_000., 30_000.);
    both.guest.frame();
    both.settle();
    assert_eq!(both.standing(), Standing::Shows);
    both.guest.app_mut().area = area;
    both.guest.frame();
    both.settle();
    assert!(both.seen() == at_home(0));
}

#[test]
fn a_covered_view_shows_nothing_and_takes_nothing() {
    let mut both = Both::lent(Rights::ACT);
    both.click(IN_FIELD);
    both.until(|home, _| home.focused && home.board.field.is_some());
    let loan = both.loan();
    both.home.app_mut().lender.cover(loan, true);
    both.until(|_, guest| guest.standing() == &Standing::Covered);
    both.settle();
    let nothing = both.seen();
    assert!(nothing.iter().all(|pixel| *pixel == nothing[0]));
    assert!(!both.home.app().focused);
    let (composed, keys) = (both.home.app().composed, both.home.app().keys.len());
    both.home.app_mut().board.heard.clear();
    both.guest.type_text("a password");
    both.click(ON_BUTTON);
    both.settle();
    assert!(both.home.app().board.heard.is_empty());
    assert_eq!(both.home.app().keys.len(), keys);
    assert_eq!(both.home.app().composed, composed, "nobody looks");
    assert_eq!(
        both.guest.app().own_keys,
        0,
        "nor is it typed into the application that shows it"
    );
    // It is as it was once it is uncovered, and has the keyboard again.
    both.home.app_mut().lender.cover(loan, false);
    both.until(|home, _| home.focused);
    both.settle();
    both.guest.type_text("b");
    both.until(|home, _| home.board.written() == "b");
    // The same when it ends while the person types. The keyboard is the application's again once the person says so.
    both.home.app_mut().lender.end(loan);
    both.ended();
    both.guest.type_text("c");
    both.guest
        .key_up(Keystroke::new(KeyValue::Named(NamedKey::Enter)));
    assert_eq!(both.guest.app().own_keys, 0);
    both.guest.click(5., 5.);
    both.guest.type_text("d");
    assert_eq!(both.guest.app().own_keys, 1);
}

#[test]
fn what_was_allowed_for_good_is_not_asked_again_and_commands_are() {
    let mut both = Both::paired(patience());
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::UntilTakenBack);
    both.guest.app_mut().view = None;
    both.settle();
    both.home.app_mut().news.clear();
    both.home.app_mut().composed = 0;
    both.ask("board", Topic::Text("another".into()));
    both.shows();
    let news = &both.home.app().news;
    assert!(
        matches!(&news[..], [News::Lends(loan)] if loan.rights == Rights::ACT),
        "{news:?}"
    );
    both.guest.app_mut().view = None;
    both.settle();
    // One that runs commands is seen again without a question, and to use it the person is asked at every start.
    both.home.app_mut().news.clear();
    both.ask("shell", Topic::Nothing);
    assert!(both.question().runs_commands);
    both.agree(Rights::ACT, Lasts::UntilTakenBack);
    let kept = both.home.app().lender.friends().all()[0].rights.clone();
    assert_eq!(
        kept,
        [
            ("board".to_owned(), Rights::ACT),
            ("shell".to_owned(), Rights::SEE)
        ]
    );
    both.guest.app_mut().view = None;
    both.settle();
    both.home.app_mut().news.clear();
    // The same two still run.
    both.ask("shell", Topic::Nothing);
    both.until(|_, guest| guest.view.as_ref().unwrap().rights() == Rights::ACT);
    // Home is started anew with what it kept.
    let kept = both.home.app().lender.friends().clone();
    both.home.app_mut().lender.close();
    both.ended();
    both.home = Headless::new(Home::lends(&both.place.0, kept, patience()), 400, 300);
    both.turn();
    both.ask("shell", Topic::Nothing);
    let question = both.question();
    assert_eq!((question.may, question.runs_commands), (Rights::SEE, true));
    both.shows();
    assert_eq!(both.guest.app().view().rights(), Rights::SEE);
}

#[test]
fn another_program_with_the_key_has_none_of_its_rights() {
    let mut both = Both::paired(patience());
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::UntilTakenBack);
    both.guest.app_mut().view = None;
    both.settle();
    // What was paired with Home was another program than the one that calls now, and Home was started anew.
    let friends = both.home.app().lender.friends().clone();
    both.home.app_mut().lender.close();
    let home = Home::lends(&both.place.0, friends.clone(), patience());
    both.home = Headless::new(home, 400, 300);
    both.turn();
    let friend = friends.all()[0].clone();
    let before = Some(PathBuf::from("/usr/bin/guest-of-before"));
    friends.accept(&friend.key, before.clone()).unwrap();
    assert_eq!(friends.all()[0].rights, [], "they were another program's");
    both.home.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    let question = both.question();
    assert_eq!(question.moved, Some(friend.program.clone()));
    assert_eq!(question.may, Rights::default());
    both.agree(Rights::ACT, Lasts::UntilTakenBack);
    assert_eq!(friends.all()[0].program, friend.program);
    both.guest.app_mut().view = None;
    both.settle();
    // And one that lends from another place is not even asked.
    let friends = both.guest.app().borrower.friends().clone();
    let lender = friends.all()[0].clone();
    friends.accept(&lender.key, before).unwrap();
    both.home.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::Moved(lender.program.clone()));
    both.settle();
    assert!(both.home.app().news.is_empty());
    friends.accept(&lender.key, lender.program).unwrap();
    both.ask("board", Topic::Nothing);
    both.shows();
}

#[test]
fn one_that_hangs_is_late_and_one_that_ends_is_gone() {
    let mut both = Both::lent(Rights::ACT);
    // What changes nothing is answered too, a little later.
    both.guest.move_to(Pointer::Mouse, 50. + 195., 40. + 150.);
    both.settle();
    std::thread::sleep(Duration::from_millis(150));
    both.settle();
    both.guest.advance(Duration::from_secs(5));
    both.guest.frame();
    assert_eq!(both.standing(), Standing::Shows);
    // Home does nothing for a while.
    both.click(ON_BUTTON);
    both.guest.frame();
    both.guest.advance(Duration::from_millis(499));
    both.guest.frame();
    assert_eq!(both.standing(), Standing::Shows);
    both.guest.advance(Duration::from_millis(2));
    both.guest.frame();
    assert_eq!(both.standing(), Standing::Late);
    let last = both.seen();
    assert!(last == at_home(0), "the last picture stays");
    // It goes on, and all that was done is done.
    both.until(|_, guest| guest.standing() == &Standing::Shows);
    both.until(|home, _| home.board.pressed == 1);
    both.home.app_mut().lender.close();
    assert_eq!(both.ended(), Ended::Over(Reason::Quit));
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::NotThere);
}

#[test]
fn a_view_that_no_frame_paints_composes_nothing() {
    let mut both = Both::lent(Rights::ACT);
    both.guest.app_mut().area = Rect::new(500., 40., 200., 160.);
    both.guest.frame();
    both.settle();
    let composed = both.home.app().composed;
    for pressed in 1..4 {
        both.home.app_mut().board.pressed = pressed;
        let window = both.home.windows()[0].0;
        both.home.turn_to(Some(window));
        both.home.frame();
        both.settle();
    }
    assert_eq!(both.home.app().composed, composed);
    both.guest.app_mut().area = Rect::new(50., 40., 200., 160.);
    both.guest.frame();
    both.settle();
    assert!(both.seen() == at_home(3), "it is what it is now");
}

#[test]
fn a_lent_view_is_not_lent_on() {
    let mut both = Both::lent(Rights::ACT);
    let seen = Arc::new(Mutex::new(0));
    both.guest.app_mut().away = Some(seen.clone());
    both.guest.frame();
    both.settle();
    let quads = *seen.lock().unwrap();
    assert_eq!(quads, 1, "the ground, and nothing of the view");
    // It is one window with one picture: as long as somebody else would see it, nobody does.
    assert!(both.seen().iter().all(|pixel| *pixel == GROUND));
    both.guest.app_mut().away = None;
    both.guest.frame();
    both.settle();
    assert!(both.seen() == at_home(0));
}

#[test]
fn it_is_composed_for_the_place_it_has() {
    let mut both = Both::lent(Rights::ACT);
    both.guest.app_mut().area = Rect::new(50.3, 40.4, 120., 90.);
    both.guest.frame();
    both.settle();
    let window = both.home.windows()[0].0;
    both.home.turn_to(Some(window));
    assert_eq!(both.home.pixels().len(), 120 * 90);
    both.home.turn_to(None);
    // It begins on a whole pixel: what is shown is what was composed, moved and nothing else.
    assert!(both.seen() == composed((120, 90), 0));
}

#[test]
fn whoever_only_knocks_keeps_nobody_out() {
    let mut both = Both::paired(patience());
    let door = both.place.0.join("xen-lend/org.example.home.door");
    let silent: Vec<_> = (0..40)
        .map(|_| std::os::unix::net::UnixStream::connect(&door).unwrap())
        .collect();
    let since = Instant::now();
    both.ask("board", Topic::Nothing);
    both.agree(Rights::SEE, Lasts::Once);
    assert!(
        since.elapsed() < patience().greeting,
        "nobody waited for them"
    );
    drop(silent);
}

#[test]
fn one_friend_does_not_flood_the_person_with_questions() {
    let mut both = Both::paired(firm());
    let guest = both.guest.app();
    let asked: Vec<_> = (0..7)
        .map(|_| {
            guest
                .borrower
                .ask(&home(), "board", Topic::Nothing, Here::View)
        })
        .collect();
    let mut asked = asked;
    both.until(|_, _| {
        for view in &mut asked {
            view.news();
        }
        let mut waits = asked.iter().map(View::standing);
        !waits.any(|standing| *standing == Standing::Calls)
    });
    let refused = Standing::Ended(Ended::Refused);
    let refused = asked.iter().filter(|view| *view.standing() == refused);
    assert_eq!(refused.count(), 3);
    both.settle();
    both.until(|home, _| home.asks() == 4);
    // Whoever takes a question back can ask another.
    asked.clear();
    both.until(|home, _| {
        let withdrawn = home.news.iter();
        let withdrawn = withdrawn.filter(|news| matches!(news, News::Withdrawn(_)));
        withdrawn.count() == 4
    });
    both.home.app_mut().news.clear();
    // But not at once: a question that comes and goes is no less of a nuisance.
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::Refused);
    std::thread::sleep(NO);
    both.ask("board", Topic::Nothing);
    both.agree(Rights::SEE, Lasts::Once);
}

#[test]
fn a_view_that_was_prepared_is_there_in_the_first_frame_that_paints_it() {
    let mut both = Both::paired(patience());
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::UntilTakenBack);
    both.guest.app_mut().view = None;
    both.guest.frame();
    both.settle();
    both.home.app_mut().composed = 0;
    // It is asked for ahead, and no frame paints it.
    let guest = both.guest.app_mut();
    let borrower = &guest.borrower;
    let mut view = borrower.ask(&home(), "board", Topic::Nothing, Here::View);
    view.prepare((200., 160.), 1.);
    both.until(|_, _| {
        view.news();
        view.has_picture()
    });
    let window = both.home.windows()[0].0;
    both.home.turn_to(Some(window));
    for pressed in 1..4 {
        both.home.app_mut().board.pressed = pressed;
        both.home.frame();
        both.settle();
    }
    both.home.turn_to(None);
    let composed = both.home.app().composed;
    assert_eq!(composed, 1, "once, and no more until it is seen");
    both.guest.app_mut().view = Some(view);
    assert!(both.seen() == at_home(0));
    both.settle();
    assert!(both.seen() == at_home(3));
}
