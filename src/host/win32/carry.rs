//! Something the application carries on Windows, over its windows (D-0051) and over other programs (D-0055).
//!
//! The platform crate follows the pointer and says which window of the run it is over; other programs hear of what is
//! carried only where it is over none, and only if there is something for them. A window that is carried itself is put
//! under the pointer here, in the place of the picture, and the pointer goes through it to what lies under it.
use super::{Runner, State, UNIT, shape};
use crate::{
    CarryEnd, Content, Cursor, Render,
    host::port,
    input::{Point, PointerKind},
};
use std::iter::successors;
use xen_win32::{self as sys, Carried, Spot};

/// The windows that are carried.
#[derive(Default)]
pub(super) struct Along {
    /// The one under the pointer, by the host's key, and the point of its content that is there, in logical units.
    window: Option<(u32, (i32, i32))>,
    /// Where those that stood somewhere before did.
    stood: Vec<(u32, (i32, i32))>,
    /// Where they are to be again, for one of them that opens in the turn in which that was said.
    pub(super) returns: Vec<(u32, (i32, i32))>,
}

/// Has the pointer that is down in `window` carry something.
pub(super) fn begin(window: &sys::Window, held: &port::Held) {
    let form = |content: &Content| match content {
        Content::Files(files) => sys::Form::Files(files.clone()),
        Content::Text(text) => sys::Form::Text(text.clone()),
    };
    window.carry(sys::Carry {
        hand: match held.pointer {
            PointerKind::Mouse | PointerKind::Unknown => sys::Hand::Mouse,
            PointerKind::Touch(id) => sys::Hand::Contact(id as u32),
            PointerKind::Pen(_) => sys::Hand::Pen,
        },
        grip: held.grip,
        shape: shape(Cursor::Grabbing),
        gives: held.gives.as_ref().map(|gives| sys::Gives {
            forms: gives.contents.iter().map(form).collect(),
            early: gives.early,
        }),
    });
}

impl State {
    /// Has this window under the pointer from now on, held at this point of its content, or the picture.
    pub(super) fn take_along(&mut self, held: Option<(u32, (i32, i32))>) {
        if self.along.window.map(|(key, _)| key) != held.map(|(key, _)| key) {
            self.let_down(sys::carried_at());
        }
        self.along.window = held;
        sys::show_carried(held.is_none());
        if let Some((key, _)) = held
            && let Some(at) = self.at(key)
            && self.along.stood.iter().all(|(known, _)| *known != key)
        {
            let stood = self.windows[at].window.window.position();
            self.along.stood.push((key, stood));
        }
        self.settle_along();
    }

    /// Puts the window that is carried where the pointer is, and has every pointer go through it and through what belongs
    /// to it.
    pub(super) fn settle_along(&self) {
        let carried = self.along.window.map(|(key, _)| key);
        for own in &self.windows {
            let parent = |key: &u32| Some(self.windows[self.at(*key)?].against?.to);
            let mut line = successors(Some(own.window.key), parent);
            let through = carried.is_some() && line.any(|key| Some(key) == carried);
            own.window.window.let_through(through);
        }
        if let Some(at) = sys::carried_at() {
            self.bring_along(at);
        }
    }

    /// The pointer is at this place of the desktop.
    fn bring_along(&self, at: (i32, i32)) {
        if let Some((key, (x, y))) = self.along.window
            && let Some(own) = self.windows.iter().find(|own| own.window.key == key)
        {
            own.window.window.hold((x, y), at);
        }
    }

    /// The window that was carried is not under the pointer any more, which is `at` this place of the desktop if it is
    /// known.
    fn let_down(&self, at: Option<(i32, i32)>) {
        if let Some((key, _)) = self.along.window
            && let Some(own) = self.windows.iter().find(|own| own.window.key == key)
        {
            let window = &own.window.window;
            window.let_down(at.unwrap_or_else(|| window.position()));
        }
    }

    /// Nothing is carried any more, and the pointer was `at` this place of the desktop last. The windows that were stay
    /// where they are, or go `back`: one that was put away meanwhile once it opens again.
    fn let_go(&mut self, at: Option<(i32, i32)>, back: bool) {
        self.let_down(at);
        let along = std::mem::take(&mut self.along);
        self.settle_along();
        if back {
            for (key, (x, y)) in &along.stood {
                if let Some(at) = self.at(*key) {
                    self.windows[at].window.window.move_to(*x, *y);
                }
            }
            self.along.returns = along.stood;
        }
    }
}

impl<T: Render> Runner<T> {
    /// What the system says of what is carried.
    pub(super) fn carried_on(&mut self, carried: Carried) {
        let at = match carried {
            Carried::Over(spot) | Carried::Dropped(spot) => Some(spot.at),
            _ => None,
        };
        let end = match carried {
            Carried::Over(spot) => {
                self.state.bring_along(spot.at);
                match self.brought(spot) {
                    Some(point) => {
                        self.host.carry_over(None, point);
                    }
                    None => self.host.carry_away(),
                }
                None
            }
            Carried::Dots(dots) => {
                self.host.carry_scale(dots as f32 / UNIT);
                None
            }
            Carried::Dropped(spot) => {
                // The last movement and the end can be heard in one turn. A window that the application named because of
                // the one is open before it is told of the other, and stands where it was let go.
                self.sync();
                self.state.bring_along(spot.at);
                let point = self.brought(spot);
                let taken = point.is_some_and(|point| self.host.carry_drop(None, point));
                Some(if taken {
                    CarryEnd::Taken
                } else {
                    CarryEnd::Left {
                        position: Some(spot.at),
                    }
                })
            }
            Carried::Given => Some(CarryEnd::Given),
            Carried::Cancelled => Some(CarryEnd::Cancelled),
        };
        if let Some(end) = end {
            self.state.let_go(at, end == CarryEnd::Cancelled);
            self.host.carry_end(end);
        }
        self.host.after_event();
    }

    /// Has the window that the pointer is over at hand, and returns the place in its scene. `None` over none, and over one
    /// that is said nothing.
    fn brought(&mut self, spot: Spot) -> Option<Point> {
        let (key, (x, y)) = spot.over?;
        if !self.host.turn_to(key) {
            return None;
        }
        let unit = self.host.pointer_scale()?;
        Some((x as f32 / unit, y as f32 / unit))
    }
}
