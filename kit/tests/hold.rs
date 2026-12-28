#![cfg(not(target_os = "android"))]
//! What is not to happen by accident (D-0073): a press that lasts, an end that was seen, a control that says why it is
//! locked.

use std::time::Duration;
use xen::{
    Element, Event, Headless, KeyValue, Keystroke, NamedKey, Pointer, Primitive, Rect, Render,
    Role, Scene, element,
};
use xen_kit::{Button, EndSeen, Held, HoldState, Theme, Tooltip, TooltipState};

const LASTS: Duration = Duration::from_millis(800);
const QUESTION: Duration = Duration::from_secs(5);
const TOLD: Duration = Duration::from_secs(3);
/// In the button, in the other one, and in neither.
const DELETE: (f32, f32) = (100., 25.);
const OTHER: (f32, f32) = (100., 75.);
const NOWHERE: (f32, f32) = (100., 130.);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Delete,
    Other,
}

/// Deletes what is held for, unless it is locked.
struct Shelf {
    theme: Theme,
    hold: HoldState,
    tips: TooltipState<Act>,
    locked: bool,
    came: Vec<Held>,
    deleted: usize,
    /// What the tooltip says in this frame.
    says: Option<String>,
}

impl Render for Shelf {
    type Action = Act;

    fn render(&mut self, s: &mut Scene<Act>, view: Rect) -> Option<Duration> {
        let plain = || element(|_: &mut Scene<Act>, _| {});
        let button = Rect::new(0., 0., 200., 50.);
        Button::new(Act::Delete, plain(), &self.theme)
            .named("Delete")
            .primary()
            .locked(self.locked)
            .held(&mut self.hold)
            .paint(s, button);
        Button::new(Act::Other, plain(), &self.theme)
            .named("Other")
            .paint(s, button.at(0., 50., 200., 50.));
        if self.locked {
            (self.tips).offer(s, Act::Delete, button, "Choose something first");
        }
        let tip = (self.tips).finish(s, Duration::from_millis(500), Duration::ZERO);
        self.says = tip.map(|(_, text)| text.to_owned());
        if let Some((anchor, text)) = tip {
            let below = xen_kit::PopupPlacement {
                side: xen_kit::PopupSide::Below,
                align: xen::Align::Start,
                gap: 4.,
            };
            Tooltip::new(anchor, text, below, (6., 4.), &self.theme).paint(s, view);
        }
        None
    }

    fn event(&mut self, on: Act, event: Event) -> bool {
        match (on, event) {
            (Act::Delete, Event::Press) if self.locked => self.tips.tell(on, TOLD),
            (Act::Delete, event) if !self.locked => {
                let Some(held) = self.hold.read(&event) else {
                    return false;
                };
                self.came.push(held);
                self.deleted += usize::from(held == Held::Done);
            }
            _ => return false,
        }
        true
    }
}

fn shelf(locked: bool) -> Headless<Shelf> {
    let mut h = Headless::new(
        Shelf {
            theme: Theme::dark(),
            hold: HoldState::new(LASTS).asks_for(QUESTION),
            tips: TooltipState::default(),
            locked,
            came: Vec::new(),
            deleted: 0,
            says: None,
        },
        200,
        150,
    );
    h.frame();
    h
}

fn key(h: &mut Headless<Shelf>, named: NamedKey) {
    h.key(Keystroke::new(KeyValue::Named(named)));
    h.frame();
}

/// How wide the part of the button is that is filled with the accent.
fn filled(h: &Headless<Shelf>) -> f32 {
    let accent = h.app().theme.accent;
    let parts = h.scene().primitives.iter().filter_map(|one| match one {
        Primitive::Quad {
            color, rect, clip, ..
        } if *color == accent => Some(rect.w.min(clip.x + clip.w - rect.x)),
        _ => None,
    });
    parts.fold(0., f32::max)
}

#[test]
fn it_is_done_once_it_was_held_long_enough_and_is_let_go_there() {
    for pointer in [Pointer::Mouse, Pointer::Touch(3), Pointer::Pen] {
        let mut h = shelf(false);
        h.press(pointer, DELETE.0, DELETE.1);
        h.frame();
        h.advance(LASTS - Duration::from_millis(1));
        h.release(pointer, DELETE.0, DELETE.1);
        assert_eq!(
            (h.app().deleted, h.app().came.last()),
            (0, Some(&Held::Short))
        );

        h.press(pointer, DELETE.0, DELETE.1);
        h.frame();
        h.advance(LASTS);
        h.frame();
        assert_eq!(h.app().deleted, 0, "it can still be taken back");
        h.release(pointer, DELETE.0, DELETE.1);
        assert_eq!(
            (h.app().deleted, h.app().came.last()),
            (1, Some(&Held::Done))
        );
    }
}

#[test]
fn leaving_the_control_takes_it_back_and_coming_back_begins_anew() {
    let mut h = shelf(false);
    let mouse = Pointer::Mouse;
    h.press(mouse, DELETE.0, DELETE.1);
    h.frame();
    h.advance(LASTS * 2);
    h.move_to(mouse, NOWHERE.0, NOWHERE.1);
    h.frame();
    assert_eq!(filled(&h), 0.);
    h.release(mouse, NOWHERE.0, NOWHERE.1);
    assert_eq!(
        (h.app().deleted, h.app().came.last()),
        (0, Some(&Held::Short))
    );

    h.press(mouse, DELETE.0, DELETE.1);
    h.advance(LASTS);
    h.move_to(mouse, NOWHERE.0, NOWHERE.1);
    h.move_to(mouse, DELETE.0, DELETE.1);
    h.advance(LASTS / 2);
    h.release(mouse, DELETE.0, DELETE.1);
    assert_eq!(
        h.app().deleted,
        0,
        "the half before it was left does not count"
    );

    h.press(mouse, DELETE.0, DELETE.1);
    h.move_to(mouse, NOWHERE.0, NOWHERE.1);
    h.move_to(mouse, DELETE.0, DELETE.1);
    h.advance(LASTS);
    h.release(mouse, DELETE.0, DELETE.1);
    assert_eq!(h.app().deleted, 1);
}

#[test]
fn it_fills_while_it_is_held_and_rests_once_it_is_full() {
    let mut h = shelf(false);
    assert_eq!(filled(&h), 0., "a primary one begins plain");
    h.press(Pointer::Mouse, DELETE.0, DELETE.1);
    h.frame();
    h.advance(LASTS / 4);
    assert!(h.needs_frame(), "it goes on by itself");
    h.frame();
    assert!((filled(&h) - 50.).abs() < 1., "{}", filled(&h));
    h.advance(LASTS);
    h.frame();
    assert_eq!(filled(&h), 200.);
    h.advance(Duration::from_secs(60));
    assert!(!h.needs_frame(), "nothing changes any more");
    h.release(Pointer::Mouse, DELETE.0, DELETE.1);
    h.frame();
    assert_eq!(filled(&h), 0.);
}

#[test]
fn whoever_presses_with_a_key_is_asked_once_more() {
    let mut h = shelf(false);
    key(&mut h, NamedKey::Tab);
    key(&mut h, NamedKey::Enter);
    assert!(h.app().hold.asks());
    assert_eq!(
        (h.app().deleted, h.app().came.last()),
        (0, Some(&Held::Again))
    );
    key(&mut h, NamedKey::Enter);
    assert_eq!((h.app().deleted, h.app().hold.asks()), (1, false));

    // The question does not stand for ever.
    key(&mut h, NamedKey::Enter);
    h.advance(QUESTION);
    assert!(h.needs_frame());
    h.frame();
    assert!(!h.app().hold.asks());
    key(&mut h, NamedKey::Enter);
    assert_eq!(h.app().deleted, 1);

    // Nor for whoever goes on to something else.
    assert!(h.app().hold.asks());
    key(&mut h, NamedKey::Tab);
    assert!(!h.app().hold.asks());
}

#[test]
fn a_second_press_counts_once_the_question_was_shown() {
    let mut h = shelf(false);
    key(&mut h, NamedKey::Tab);
    // No frame between them: nobody can have seen that something is asked.
    for _ in 0..3 {
        h.key(Keystroke::new(KeyValue::Named(NamedKey::Enter)));
    }
    assert_eq!((h.app().deleted, h.app().hold.asks()), (0, true));
    h.frame();
    key(&mut h, NamedKey::Enter);
    assert_eq!((h.app().deleted, h.app().hold.asks()), (1, false));
}

#[test]
fn a_key_that_stays_down_is_neither_the_first_press_nor_the_second() {
    let mut h = shelf(false);
    let stays = |h: &mut Headless<Shelf>| {
        for _ in 0..5 {
            h.key(Keystroke::new(KeyValue::Named(NamedKey::Enter)).repeat(true));
            h.frame();
        }
    };
    key(&mut h, NamedKey::Tab);
    // It went down on the page before this one, and is still down.
    stays(&mut h);
    assert!(h.app().came.is_empty() && !h.app().hold.asks());
    key(&mut h, NamedKey::Enter);
    stays(&mut h);
    assert_eq!((h.app().deleted, h.app().hold.asks()), (0, true));
    key(&mut h, NamedKey::Enter);
    assert_eq!(h.app().deleted, 1);
}

#[test]
fn a_locked_control_hears_is_not_held_and_says_why() {
    let mut h = shelf(true);
    let region = h.scene().described().iter();
    let region = region.copied().find(|one| one.target == Some(Act::Delete));
    let region = region.unwrap();
    assert!(region.role == Role::Button && region.blocked);
    // A finger points at nothing, so nothing is said until it presses.
    h.advance(Duration::from_secs(1));
    h.frame();
    assert_eq!(h.app().says, None);
    h.press(Pointer::Touch(1), DELETE.0, DELETE.1);
    h.frame();
    h.advance(LASTS * 2);
    h.release(Pointer::Touch(1), DELETE.0, DELETE.1);
    h.frame();
    assert_eq!(h.app().says.as_deref(), Some("Choose something first"));
    assert!(h.app().came.is_empty() && h.app().deleted == 0);
    h.advance(TOLD);
    assert!(h.needs_frame());
    h.frame();
    assert_eq!(h.app().says, None);
    assert!(!h.needs_frame());
    // The Tab key reaches it, and Enter asks why.
    let mut h = shelf(true);
    key(&mut h, NamedKey::Tab);
    assert_eq!(h.scene().feedback.focused, Some(Act::Delete));
    key(&mut h, NamedKey::Enter);
    assert!(h.app().says.is_some() && h.app().deleted == 0);
}

#[test]
fn what_was_told_ends_with_dismiss_and_does_not_return_by_a_pointer_that_rests() {
    let mut h = shelf(true);
    h.click(DELETE.0, DELETE.1);
    h.frame();
    assert!(h.app().says.is_some());
    h.advance(TOLD);
    h.frame();
    assert_eq!(h.app().says, None);
    h.advance(Duration::from_secs(5));
    h.frame();
    assert_eq!(h.app().says, None, "the pointer still rests there");

    h.click(DELETE.0, DELETE.1);
    h.frame();
    assert!(h.app().says.is_some());
    h.app_mut().tips.dismiss();
    h.click(OTHER.0, OTHER.1);
    h.frame();
    assert_eq!(h.app().says, None);
}

#[test]
fn locking_it_takes_back_what_was_held() {
    let mut h = shelf(false);
    key(&mut h, NamedKey::Tab);
    key(&mut h, NamedKey::Enter);
    h.app_mut().locked = true;
    h.resize(200, 151);
    h.frame();
    h.app_mut().locked = false;
    h.resize(200, 150);
    h.frame();
    assert!(!h.app().hold.asks());
}

#[test]
fn the_end_of_a_list_is_seen_with_its_last_row() {
    let mut seen = EndSeen::default();
    assert!(!seen.look("changes", 99., Some(100.)));
    assert!(!seen.end());
    assert!(seen.look("changes", 100., Some(100.)));
    // More was added since: it is another list only if the application says so.
    assert!(seen.look("changes", 100., Some(140.)));
    assert!(!seen.look("changes of today", 100., Some(140.)));
    // What fits is seen at once.
    assert!(EndSeen::default().look(1, 300., Some(120.)));
}
