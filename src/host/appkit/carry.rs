//! Something the application carries on macOS, over its windows (D-0051) and over other programs (D-0055): the system's own
//! drag, from beginning to end.
//!
//! A window that is carried itself stands under the mouse in the place of the picture. The system says where that is, the
//! window is put there, and the mouse goes through it to what lies under it.
use super::{Runner, State, held, modifiers};
use crate::{CarryEnd, Content, Render, host::port};
use std::iter::successors;
use xen_appkit::{self as sys, Carried, End, Session};

/// The windows that are carried.
#[derive(Default)]
pub(super) struct Along {
    /// The one under the mouse, by the host's key, and the point of its content that is there.
    window: Option<(u32, (f64, f64))>,
    /// Where those that stood somewhere before did.
    stood: Vec<(u32, (f64, f64))>,
    /// The same of those that were carried until the person thought better of it, for the turn of the loop in which that is:
    /// one that opens again in it opens there.
    pub(super) returns: Vec<(u32, (f64, f64))>,
}

/// Has the system carry something with the press in progress in `window`.
pub(super) fn begin(window: &sys::Window, held: &port::Held) {
    let forms: Vec<_> = held
        .gives
        .iter()
        .flat_map(|gives| &gives.contents)
        .map(|content| match content {
            Content::Files(files) => sys::Form::Files(files),
            Content::Text(text) => sys::Form::Text(text),
        })
        .collect();
    window.carry(&sys::Carry {
        size: (held.size.0.into(), held.size.1.into()),
        grip: (held.grip.0.into(), held.grip.1.into()),
        forms: &forms,
        early: held.gives.as_ref().is_some_and(|gives| gives.early),
    });
}

impl State {
    /// Has this window under the mouse from now on, held at this point of its content, or the picture.
    pub(super) fn take_along(&mut self, held: Option<(u32, (i32, i32))>) {
        self.along.window = held.map(|(key, (x, y))| (key, (x.into(), y.into())));
        sys::show_carried(held.is_none());
        if let Some((key, _)) = held
            && let Some(at) = self.at(key)
            && !self.windows[at].window.unseen()
        {
            let window = &self.windows[at].window.window;
            let stood = &mut self.along.stood;
            if stood.iter().all(|(known, _)| *known != key) {
                stood.push((key, window.position()));
            }
            window.show(true, false);
        }
        self.settle_along();
    }

    /// Puts the window that is carried where the mouse is, and has the mouse go through it and through what belongs to it.
    pub(super) fn settle_along(&self) {
        let carried = self.along.window.map(|(key, _)| key);
        for own in &self.windows {
            let parent = |key: &u32| self.windows[self.at(*key)?].window.to;
            let mut line = successors(Some(own.window.key), parent);
            let through = line.any(|key| Some(key) == carried);
            own.window.window.let_through(through);
        }
        self.bring_along();
    }

    fn bring_along(&self) {
        if let Some(place) = sys::carried_at() {
            self.bring(place);
        }
    }

    /// Puts the window that is carried where it is under the mouse if that is at this place.
    fn bring(&self, place: (f64, f64)) {
        if let Some((key, grip)) = self.along.window
            && let Some(at) = self.at(key)
        {
            self.windows[at].window.window.hold(grip, place);
        }
    }

    /// Nothing is carried any more. The windows that were stay where they are, or go `back`.
    fn let_go(&mut self, back: bool) {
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
    /// What the system says of what is carried over the window at `at`.
    pub(super) fn carried_over(&mut self, at: usize, carried: Carried) {
        let own = self.state.windows[at].window.clone();
        let accepted = match carried {
            _ if !self.host.turn_to(own.key) => false,
            Carried::Over { x, y } => {
                let point = self.point(at, x, y);
                point.is_some_and(|point| self.host.carry_over(None, point))
            }
            Carried::Left => {
                self.host.carry_left();
                false
            }
            Carried::Dropped { x, y } => {
                let point = self.point(at, x, y);
                let taken = point.is_some_and(|point| self.host.carry_drop(None, point));
                if taken {
                    // The system says a little later that it is over, too.
                    self.state.let_go(false);
                    self.host.carry_end(CarryEnd::Taken);
                }
                taken
            }
        };
        own.window.accept(accepted);
        self.host.after_event();
    }

    /// What the system says of it wherever it is.
    pub(super) fn carried_on(&mut self, session: Session) -> Result<(), String> {
        match session {
            Session::Moved => {
                self.state.bring_along();
                let scale = sys::carried_at().and_then(|(x, y)| sys::scale_at(x, y));
                if let Some(scale) = scale {
                    self.host.carry_scale(scale as f32);
                }
            }
            Session::Ended { x, y, end } => {
                let back = end == End::Cancelled;
                if !back {
                    // All of it can be over before the host had a turn to name the window that comes out.
                    self.sync();
                    self.state.bring((x, y));
                }
                self.state.let_go(back);
                self.host.carry_end(match end {
                    End::Given => CarryEnd::Given,
                    End::Cancelled => CarryEnd::Cancelled,
                    // The host has heard already if one of its windows took it.
                    End::Left | End::Taken => {
                        // A window that is to open there counts in the pixels of the main screen.
                        let scale = sys::scale_at(0., 0.).unwrap_or(1.);
                        let pixels = |points: f64| (points * scale).round() as i32;
                        CarryEnd::Left {
                            position: Some((pixels(x), pixels(y))),
                        }
                    }
                });
                self.host.after_event();
                self.hear_modifiers()?;
            }
        }
        Ok(())
    }

    /// The system had the keyboard as well: a key that changes what the others mean may have come up unheard.
    fn hear_modifiers(&mut self) -> Result<(), String> {
        for at in 0..self.state.windows.len() {
            let own = &mut self.state.windows[at];
            own.down.clear();
            if self.host.turn_to(own.window.key) && self.host.own.focused == Some(true) {
                self.held(at, modifiers(held(sys::held())))?;
            }
        }
        Ok(())
    }
}
