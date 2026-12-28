//! A touch that lands while content glides under it (D-0070): what goes with the content is not pressed, what stays
//! where it is has its press.
#![cfg(not(target_os = "android"))]

use std::time::Duration;
use xen::{
    DragOffer, Editor, Event, Headless, InputKind, ListState, Placement, Pointer, Rect, Render,
    Scene, ScrollPhysics,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Id {
    Page,
    Row(usize),
    Float,
    Top,
    Back,
    Field,
}

/// What lies under the rows, beside them or above them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Rows,
    /// The region is declared after its rows.
    RegionLast,
    /// Rows stand on whole units only.
    Whole,
    /// One row is longer than what is seen.
    Long,
    /// Nothing but one target under all of the page.
    Backdrop,
    /// The page goes on for less than one more step.
    Short,
}

const VIEW: Rect = Rect {
    x: 0.,
    y: 0.,
    w: 200.,
    h: 400.,
};
const FLOAT: Rect = Rect {
    x: 130.,
    y: 330.,
    w: 50.,
    h: 50.,
};
const WRITTEN: Rect = Rect {
    x: 0.,
    y: 200.,
    w: 120.,
    h: 40.,
};

struct Line;
impl Placement for Line {
    fn caret(&self) -> Rect {
        Rect::new(10., 210., 2., 20.)
    }
    fn contains(&self, x: f32, y: f32) -> bool {
        WRITTEN.contains(x, y)
    }
    fn nearest(&self, _: f32, _: f32) -> usize {
        0
    }
}

struct Page {
    look: Look,
    rows: ListState,
    seen: Vec<(Id, Event)>,
    field: Option<Editor>,
}

impl Page {
    fn rows(&self, s: &mut Scene<Id>) {
        let row = if self.look == Look::Long { 2000. } else { 40. };
        let mut top = self.rows.offset();
        if self.look == Look::Whole {
            top = top.round();
        }
        for at in 0..(6000. / row) as usize {
            let bounds = VIEW.band(at as f32 * row - top, row);
            s.control_with_drag(bounds, Id::Row(at), DragOffer::ScrollOnly);
            s.hit(bounds.inset(20., 0.), Id::Row(at));
        }
    }
}

impl Render for Page {
    type Action = Id;

    fn event(&mut self, id: Id, event: Event) -> bool {
        self.seen.push((id, event));
        match (id, event) {
            (Id::Page, Event::Scroll(by)) => self.rows.scroll(by),
            (_, Event::Press) => true,
            _ => false,
        }
    }

    fn scroll_physics(&self, _: Id) -> Option<ScrollPhysics> {
        Some(ScrollPhysics::default())
    }

    fn editor(&mut self) -> Option<(Id, &mut Editor)> {
        self.field.as_mut().map(|editor| (Id::Field, editor))
    }

    fn render(&mut self, s: &mut Scene<Id>, view: Rect) -> Option<Duration> {
        let whole = if self.look == Look::Short {
            700.
        } else {
            6000.
        };
        self.rows.fit(view.h, whole, 40.);
        if self.look != Look::RegionLast {
            s.on_scroll(view, Id::Page);
        }
        if self.look == Look::Backdrop {
            s.hit(view, Id::Back);
        } else {
            self.rows(s);
        }
        if self.look == Look::RegionLast {
            s.on_scroll(view, Id::Page);
        }
        s.control(FLOAT, Id::Float);
        // The way back to the beginning is offered as soon as the page has left it.
        if self.rows.offset() > 200. {
            s.control(Rect::new(130., 10., 50., 30.), Id::Top);
        }
        None
    }
}

const TOUCH: Pointer = Pointer::Touch(1);

/// A page that glides, after a finger threw it.
fn thrown(look: Look) -> Headless<Page> {
    let page = Page {
        look,
        rows: ListState::default(),
        seen: Vec::new(),
        field: None,
    };
    let mut h = Headless::new(page, VIEW.w as u32, VIEW.h as u32);
    h.frame();
    h.press(TOUCH, 60., 300.);
    for step in 1..=6 {
        h.advance(Duration::from_millis(8));
        h.move_to(TOUCH, 60., 300. - 14. * step as f32);
        h.frame();
    }
    h.advance(Duration::from_millis(8));
    h.release(TOUCH, 60., 300. - 14. * 6.);
    let left = offset(&h);
    frames(&mut h, 4);
    assert!(offset(&h) > left + 20., "it does not glide");
    h.app_mut().seen.clear();
    h
}

fn frames(h: &mut Headless<Page>, count: usize) {
    for _ in 0..count {
        h.advance(Duration::from_millis(8));
        h.frame();
    }
}

fn offset(h: &Headless<Page>) -> f32 {
    h.app().rows.offset()
}

/// Down and up again before a frame is asked for, as a quick finger does it.
fn tap(h: &mut Headless<Page>, x: f32, y: f32) -> Vec<Id> {
    h.press(TOUCH, x, y);
    h.release(TOUCH, x, y);
    h.frame();
    let seen = std::mem::take(&mut h.app_mut().seen);
    let still = offset(h);
    frames(h, 6);
    assert_eq!(offset(h), still, "a touch did not stop the page");
    let pressed = seen.into_iter().filter(|(_, event)| *event == Event::Press);
    pressed.map(|(id, _)| id).collect()
}

#[test]
fn what_stays_above_a_gliding_page_is_pressed_and_the_page_stops() {
    for look in [Look::Rows, Look::RegionLast, Look::Whole, Look::Backdrop] {
        let mut h = thrown(look);
        assert_eq!(tap(&mut h, 150., 350.), [Id::Float]);
    }
    // Neither has one that came with the glide itself to wait for its end.
    let mut h = thrown(Look::Rows);
    while offset(&h) <= 200. {
        frames(&mut h, 1);
    }
    assert_eq!(tap(&mut h, 150., 20.), [Id::Top]);
}

#[test]
fn what_goes_with_the_page_only_stops_it() {
    for look in [
        Look::Rows,
        Look::RegionLast,
        Look::Whole,
        Look::Long,
        Look::Backdrop,
    ] {
        let mut h = thrown(look);
        assert_eq!(tap(&mut h, 60., 120.), []);
        // At rest the same place is pressed as ever.
        assert_eq!(tap(&mut h, 60., 120.).len(), 1);
    }
}

#[test]
fn the_last_of_a_glide_is_a_glide_too() {
    // The slowest there is goes on by less than a unit in a frame: rows on whole units then stand still for several.
    let mut h = thrown(Look::Whole);
    loop {
        let before = offset(&h);
        frames(&mut h, 1);
        if offset(&h) - before < 0.2 {
            break;
        }
    }
    assert_eq!(tap(&mut h, 60., 120.), []);
    let mut h = thrown(Look::Whole);
    frames(&mut h, 400);
    assert_eq!(tap(&mut h, 60., 120.).len(), 1, "it glides no more");
}

#[test]
fn a_page_that_is_at_its_end_moves_nothing_under_the_finger() {
    let mut h = thrown(Look::Short);
    while offset(&h) < 300. {
        frames(&mut h, 1);
    }
    assert_eq!(tap(&mut h, 60., 120.).len(), 1);
}

#[test]
fn a_field_above_a_gliding_page_takes_the_caret() {
    let mut h = thrown(Look::Rows);
    let mut field = Editor::new(InputKind::Text, "written");
    field.place_with(Box::new(Line));
    h.app_mut().field = Some(field);
    h.press(TOUCH, 60., 220.);
    h.release(TOUCH, 60., 220.);
    let field = h.app().field.as_ref().unwrap();
    assert_eq!(field.selection(), (0, 0));
}

#[test]
fn a_finger_that_rests_on_what_is_above_can_still_drag_the_page() {
    let mut h = thrown(Look::Rows);
    let before = offset(&h);
    h.press(TOUCH, 150., 350.);
    for step in 1..=5 {
        h.advance(Duration::from_millis(8));
        h.move_to(TOUCH, 150., 350. - 20. * step as f32);
        h.frame();
    }
    assert!(offset(&h) > before + 80.);
    h.advance(Duration::from_millis(200));
    h.release(TOUCH, 150., 250.);
    let pressed = |(_, event): &(Id, Event)| *event == Event::Press;
    assert!(!h.app().seen.iter().any(pressed));
}
