//! The keyboard several windows share (D-0056, D-0057).
//!
//! The system gives it to a window of its own, and whoever is at an outlet has another. Those inside a window share it,
//! and so do windows attached to it where the system gives them none. Which of them is typed in is kept with the one the
//! system knows, its seat, as the way that leads there: a window that is shown in several places can be typed in from
//! several seats. Everything else follows from that and is never kept: who is typed in, and who is lit. The Tab key goes
//! through the windows as through the stops of one scene.
use super::{Host, Interaction, KeyEffect, Own, inside::Room, port, requests::Who};
use crate::{
    Key, Modifiers, Rect, Render,
    input::{Command, Point},
    window::Stand,
};
use std::time::{Duration, Instant};

/// The system's keyboard, as a window has it.
pub(super) struct Keyboard<A> {
    /// The system gave it to this window.
    pub here: bool,
    /// The windows what is typed here goes on through, from the one next to this inwards: the last is typed in. It holds
    /// for as far as each is where the one before it shows it, and all the way again once they are back.
    way: Vec<u32>,
    /// It was pressed without having the keyboard: until when that may come. A window that is typed in from another place
    /// meanwhile goes on being typed in here, and the application is not told that the keyboard went.
    expected: Option<Instant>,
    /// The field that is written in, as of the window's last frame. Its caret is in the window's own system units.
    pub written: Option<Written<A>>,
    /// It was typed in and goes to another place: the keyboard may come after it, and the application is not told that it
    /// is gone.
    pub follows: Option<Follows>,
}

impl<A> Default for Keyboard<A> {
    fn default() -> Self {
        Self {
            here: false,
            way: Vec::new(),
            expected: None,
            written: None,
            follows: None,
        }
    }
}

/// The field that is written in, by its name.
#[derive(Clone, Copy)]
pub(super) struct Written<F> {
    pub name: F,
    pub field: port::Field,
}

impl<F: PartialEq> Written<F> {
    /// Whether what an input method composes in the one goes on in the other. It does not in another field, nor in the
    /// same one once that takes a password, or no more.
    pub fn goes_on(&self, other: &Self) -> bool {
        self.name == other.name && self.field.secret == other.field.secret
    }
}

/// How long the keyboard may take to come after a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Follows {
    /// For as long as something is carried, and [`FOLLOWS`] from there on. No system gives a window that is carried the
    /// keyboard while a person holds it, and macOS turns to the one it is held over for a while.
    Carried,
    Until(Instant),
}

impl<A> Keyboard<A> {
    /// When it is too late for the keyboard to come after the window.
    pub(super) fn due(&self) -> Option<Instant> {
        match self.follows {
            Some(Follows::Until(at)) => Some(at),
            Some(Follows::Carried) | None => None,
        }
    }
}

/// How long the system has to give the keyboard to where a window went that was typed in.
const FOLLOWS: Duration = Duration::from_millis(500);

impl<A: Copy + Eq> Own<A> {
    /// Whether what is typed in it comes through the window it belongs to.
    pub(super) fn shares_keyboard(&self) -> bool {
        match self.stand {
            Stand::Inside => true,
            Stand::Against(..) => match &self.active {
                Some((win, _)) => !win.has_keyboard(),
                None => true,
            },
            Stand::Free | Stand::Outlet | Stand::Nowhere => false,
        }
    }
}

impl<T: Render> Host<T> {
    // ---- Who is typed in

    /// Whether what is typed goes on from the window called `around` to `one`: a scene of it shows that one where it can
    /// be reached, or it is attached to it and has no keyboard of its own.
    fn passes_on(&self, around: u32, one: &Own<T::Action>) -> bool {
        let attached = one.against.is_some() && one.shares_keyboard();
        !one.closing
            && (self.shown_reached(around, one).is_some()
                || attached && self.parent(one) == Some(around))
    }

    /// The windows that what is typed in `seat` goes through, that one first. The last is typed in.
    fn typing(&self, seat: u32) -> impl Iterator<Item = &Own<T::Action>> {
        let start = self.find(seat);
        let way = start.map_or(&[][..], |one| &one.keyboard.way);
        let mut around = seat;
        let on = way.iter().map_while(move |key| {
            let one = self.find(*key).filter(|one| self.passes_on(around, one))?;
            around = *key;
            Some(one)
        });
        start.into_iter().chain(on)
    }

    /// The window that is typed in once the system gives `seat` the keyboard.
    pub(super) fn typed(&self, seat: u32) -> u32 {
        self.typing(seat).last().map_or(seat, |one| one.key)
    }

    /// Whether anybody types in the window called `key`.
    pub(super) fn is_typed_in(&self, key: u32) -> bool {
        let mut seats = self.all().filter(|one| one.keyboard.here);
        seats.any(|seat| self.typed(seat.key) == key)
    }

    /// Whether the keyboard is in the window called `key`, or in one that is inside it, or attached to it.
    pub(super) fn is_active(&self, key: u32) -> bool {
        let mut seats = self.all().filter(|one| one.keyboard.here);
        seats.any(|seat| {
            let mut line = self.typing(seat.key).chain(self.line(seat.key, |_| true));
            line.any(|one| one.key == key)
        })
    }

    /// Tells every window that is typed in from now on, or no more, and has those shown as lit that are. To be called
    /// after everything that can change it.
    pub(super) fn settle_keyboard(&mut self) {
        for comes in [false, true] {
            for at in 0..=self.others.len() {
                let one = self.nth(at);
                let (key, told) = (one.key, one.focused == Some(true));
                let follows = one.keyboard.follows.is_some();
                // On its way elsewhere it may be typed in again before anybody notices.
                let news = if comes {
                    !told || follows
                } else {
                    told && !follows
                };
                if !news || self.is_typed_in(key) != comes {
                    continue;
                }
                self.within(key, |host| {
                    if comes {
                        host.own.keyboard.follows = None;
                    }
                    host.window_focus(comes);
                });
            }
        }
        for at in 0..=self.others.len() {
            let one = self.nth(at);
            let key = one.key;
            let Some(state) = one.window.filter(|_| one.keyboard.follows.is_none()) else {
                continue;
            };
            let now = (one.focused == Some(true), self.is_active(key));
            if (state.focused, state.active) != now {
                self.within(key, Self::sync_window);
            }
        }
    }

    // ---- Where it goes

    /// The window whose keyboard the one called `key` shares: the one the system gives it to.
    pub(super) fn seat(&self, key: u32) -> u32 {
        let line = self.line(key, |one| one.shares_keyboard());
        line.last().map_or(key, |one| one.key)
    }

    /// What is typed in the first of these windows goes through each to the next from now on, to the last.
    fn type_along(&mut self, mut way: Vec<u32>) {
        let manual = self.manual.is_some();
        let seat = way.remove(0);
        let Some(one) = self.find_mut(seat) else {
            return;
        };
        if one.keyboard.way != way {
            one.keyboard.way = way;
            // Where the caret is is told with a frame.
            one.request_show(manual);
        }
        // The same way goes on again once a window on it is back that was away.
        self.settle_keyboard();
    }

    /// What is typed goes to the window at hand from now on, where it stands: it asked for it, or went there with it.
    pub(super) fn take_keyboard(&mut self) {
        let way = self.line(self.own.key, |one| one.shares_keyboard());
        let mut way: Vec<_> = way.map(|one| one.key).collect();
        way.reverse();
        self.type_along(way);
    }

    /// Whether what is typed through `seat` goes on from the window at hand to one that a scene of it shows, wherever that
    /// one stands.
    fn writes_inside(&self, seat: u32) -> bool {
        let here = self.own.key;
        let mut from = self.typing(seat).skip_while(|one| one.key != here);
        let next = from.nth(1);
        next.is_some_and(|one| self.shown_reached(here, one).is_some())
    }

    /// No window has a frame there.
    #[cfg(target_os = "android")]
    fn is_frame(&self, _: Point) -> bool {
        false
    }

    #[cfg(target_os = "android")]
    pub(super) fn is_edge(&self, _: Point) -> bool {
        false
    }

    /// A pointer went down in the window at hand: what is typed where it came from comes here from now on.
    pub(super) fn pressed_here(&mut self, at: Point) {
        let mut way = vec![self.own.key];
        let mut told = self.own.key;
        while let Some(outer) = self.find(told).and_then(|one| one.hand.through) {
            if way.contains(&outer) {
                break;
            }
            way.push(outer);
            told = outer;
        }
        way.extend(
            self.line(told, |one| one.shares_keyboard())
                .skip(1)
                .map(|one| one.key),
        );
        way.reverse();
        self.used_by(self.who_is_at(told));
        let expected = self.now() + FOLLOWS;
        if let Some(seat) = self.find_mut(way[0]).filter(|one| !one.keyboard.here) {
            seat.keyboard.expected = Some(expected);
        }
        // A satellite has no keyboard, and who takes the window by its frame moves or sizes it: they go on writing in what
        // is inside it, as with a frame of the system's.
        let stays = self.writes_inside(way[0]) && (self.own.beside.is_some() || self.is_frame(at));
        if !stays {
            self.type_along(way);
        }
        // The system turns to a window that is pressed if it gives it the keyboard. For one that has it through another
        // that other one is asked for.
        if self.find(told).is_some_and(Own::shares_keyboard) {
            self.focus_seat(told);
        }
    }

    /// Asks the system for the keyboard for the window called `key`, or for the one whose keyboard it shares.
    pub(super) fn focus_seat(&self, key: u32) {
        let seat = self.seat(key);
        if self.find(seat).is_some_and(|one| !one.keyboard.here) {
            self.focus_window(seat);
        }
    }

    /// The window at hand stands somewhere again. If it was typed in as it went, or one that is inside it, that one is
    /// again. Returns whether it is.
    pub(super) fn bring_keyboard(&mut self) -> bool {
        let here = self.own.key;
        let comes = |one: &&Own<T::Action>| {
            let mut way = self.line(one.key, |one| one.shares_keyboard());
            one.keyboard.follows.is_some() && way.any(|one| one.key == here)
        };
        let Some(key) = self.all().find(comes).map(|one| one.key) else {
            return false;
        };
        self.within(key, |host| {
            host.take_keyboard();
            if host.carrying.is_none() {
                host.focus_seat(key);
            } else if let Some(follows) = &mut host.own.keyboard.follows {
                // While a person carries something some systems give nobody the keyboard, and one that is asked for it
                // marks the window as wanting attention instead. It is asked for as that is let go.
                *follows = Follows::Carried;
            }
        });
        true
    }

    /// The window at hand came to stand where it can be reached. If it was typed in on its way here, or as it went from
    /// where it stood before, it is again.
    pub(super) fn recall_keyboard(&mut self) {
        if !self.own.at().is_some_and(|at| at.reached) || self.bring_keyboard() {
            return;
        }
        let here = self.own.key;
        let stood = self.own.room.as_ref().and_then(Room::stood);
        let left = |one: &Own<T::Action>| {
            let way = &one.keyboard.way;
            let at = way.iter().position(|key| *key == here)?;
            let around = at.checked_sub(1).map_or(one.key, |at| way[at]);
            let there = self.typing(one.key).any(|one| one.key == here);
            (Some(around) == stood && !there).then_some((one.key, at))
        };
        let Some((seat, at)) = self.all().find_map(left) else {
            return;
        };
        if let Some(one) = self.find_mut(seat) {
            one.keyboard.way.truncate(at);
        }
        self.take_keyboard();
    }

    /// The window at hand goes to another place. What was typed in it, or through it in one that is inside it, goes on
    /// there, if the keyboard comes after it.
    pub(super) fn leave_room(&mut self) {
        let here = self.own.key;
        let follows = self.follows();
        let seats = self.all().filter(|one| one.keyboard.here);
        let way = seats
            .map(|one| one.key)
            .chain([self.seat(here)])
            .find_map(|seat| {
                let mut way = self.typing(seat).map(|one| one.key);
                way.find(|key| *key == here)?;
                Some((seat, way.collect::<Vec<_>>()))
            });
        let (seat, on) = way.unwrap_or((here, Vec::new()));
        let typed = on.last().copied().unwrap_or(here);
        if seat != here {
            // It may have a keyboard of its own where it goes.
            self.own.keyboard.way = on;
        }
        let typed = self.find_mut(typed);
        if let Some(one) = typed.filter(|one| one.focused == Some(true)) {
            one.keyboard.follows = Some(follows);
        }
        self.own.keyboard.here = false;
        self.own.against = None;
        if let Some(room) = &mut self.own.room {
            room.leave();
        }
        self.own.hand = Default::default();
        for one in &mut self.others {
            one.guests.retain(|guest| guest.outlasts(here));
        }
        self.settle_keyboard();
    }

    fn follows(&self) -> Follows {
        match self.carrying {
            Some(_) => Follows::Carried,
            None => Follows::Until(self.now() + FOLLOWS),
        }
    }

    /// Nothing is carried any more: a window that was typed in as a person took it is typed in where it is now.
    pub(super) fn keyboards_come(&mut self) {
        let follows = self.follows();
        let carried = |one: &&Own<T::Action>| one.keyboard.follows == Some(Follows::Carried);
        loop {
            let next = self.all().find(carried).map(|one| one.key);
            let Some(one) = next.and_then(|key| self.find_mut(key)) else {
                return;
            };
            let key = one.key;
            one.keyboard.follows = Some(follows);
            self.within(key, |host| {
                host.take_keyboard();
                host.focus_seat(key);
            });
        }
    }

    /// The keyboard did not come after the window at hand where it went: the application is told that it is gone.
    pub(super) fn poll_keyboard(&mut self) {
        let now = self.now();
        if self.own.keyboard.due().is_some_and(|until| until <= now) {
            self.own.keyboard.follows = None;
            self.settle_keyboard();
        }
    }

    /// Whether the window called `key` is to be typed in from a place that was pressed, once the system gives that one
    /// the keyboard.
    fn is_expected_in(&self, key: u32) -> bool {
        let now = self.now();
        let comes = |one: &&Own<T::Action>| one.keyboard.expected.is_some_and(|until| now < until);
        self.all()
            .filter(comes)
            .any(|one| self.typed(one.key) == key)
    }

    /// The window of the system, or of an outlet, that the pointers in the one called `key` came to.
    fn hand_from(&self, key: u32) -> u32 {
        let mut from = key;
        // No longer than there are windows, whatever leads where.
        for _ in 0..=self.others.len() {
            match self.find(from).and_then(|one| one.hand.through) {
                Some(outer) => from = outer,
                None => break,
            }
        }
        from
    }

    /// The system gave the window at hand the keyboard, or took it away.
    pub(super) fn focus(&mut self, focused: bool) {
        // Whoever is at an outlet has a keyboard of their own.
        if focused && self.own.outlet.is_none() {
            self.take_focus_from_others();
        }
        let here = self.own.key;
        let typed = self.typed(here);
        let was = self
            .find(typed)
            .is_some_and(|one| one.focused == Some(true));
        let follows = if self.is_carried(typed) {
            Follows::Carried
        } else {
            Follows::Until(self.now() + FOLLOWS)
        };
        if focused {
            self.own.keyboard.expected = None;
        } else if was
            && (follows == Follows::Carried || self.is_expected_in(typed))
            && let Some(one) = self.find_mut(typed)
        {
            one.keyboard.follows.get_or_insert(follows);
        }
        self.own.keyboard.here = focused;
        self.settle_keyboard();
        if focused {
            // Somebody else typed in it already: where the caret is is told this system too.
            if was {
                self.own.request_show(self.manual.is_some());
            }
            return;
        }
        // A window that is carried is still the one a person types in: it has the keyboard again where it is put.
        let carried = |one: &Own<T::Action>| one.keyboard.follows == Some(Follows::Carried);
        let carried = self.find(typed).is_some_and(carried);
        if typed != here && !carried && !self.is_typed_in(typed) {
            let pressed_here = self.hand_from(typed) == here;
            self.within(typed, |host| {
                // A pointer that holds something there from another place is not this window's.
                if pressed_here {
                    host.reset_input();
                } else {
                    host.holds(Modifiers::default());
                }
                host.refresh_feedback();
            });
        }
        // What pointers hold here is over with the window's turn, whoever is typed in. One that holds a window by its
        // frame does so on: that window took the keyboard along to where it stands now.
        let went = |one: &&Own<T::Action>| {
            one.keyboard.follows.is_some() && self.is_held_from_here(one.key)
        };
        let went = self.all().find(went).map(|one| one.key);
        let grip = went.and_then(|key| self.within(key, Self::take_grip));
        if typed != here || self.is_typed_in(here) {
            self.reset_input();
        } else if !carried {
            self.focus_lost();
        }
        if let Some(key) = went {
            self.within(key, |host| host.hold_on(grip.flatten()));
        }
        self.refresh_feedback();
    }

    // ---- What is typed

    /// Hands on what the system typed in the window at hand to the one that is typed in through it, if that is another.
    /// `Err` is the event if it is not.
    pub(super) fn type_on<'a>(
        &mut self,
        event: port::Event<'a>,
    ) -> Result<Result<(), String>, port::Event<'a>> {
        let typed = self.typed(self.own.key);
        if typed == self.own.key || !self.is_told(typed) {
            return Err(event);
        }
        // Whoever types there from elsewhere holds others.
        let held = self.own.input.modifiers;
        let told = self.within(typed, |host| {
            if !matches!(event, port::Event::Modifiers(_)) {
                host.holds(held);
            }
            host.event_here(event)
        });
        Ok(told.unwrap_or(Ok(())))
    }

    /// The field that is written in, in the window at hand or in one that is typed in through it: by the window it is in
    /// and its name there, its caret in the system units of the one at hand.
    pub(super) fn written_within(&self) -> Option<Written<(u32, T::Action)>> {
        let typed = self.typed(self.own.key);
        let there = self.find(typed)?.keyboard.written?;
        let mut way = self.typing(self.own.key);
        let caret = self.caret_along(way.next()?, &mut way)?;
        Some(Written {
            name: (typed, there.name),
            field: port::Field {
                caret,
                ..there.field
            },
        })
    }

    /// The same, unless it is somebody elsewhere who writes there: that is nothing to the keyboard at the one at hand.
    pub(super) fn written_here(&self) -> Option<Written<(u32, T::Action)>> {
        let here = self.own.keyboard.here || !self.is_typed_in(self.own.key);
        here.then(|| self.written_within()).flatten()
    }

    fn caret_along<'a>(
        &'a self,
        around: &Own<T::Action>,
        inwards: &mut dyn Iterator<Item = &'a Own<T::Action>>,
    ) -> Option<Rect> {
        let Some(inner) = inwards.next() else {
            return around.keyboard.written.map(|written| written.field.caret);
        };
        let area = self.caret_along(inner, inwards)?;
        let zoom = around.scene.ui_scale;
        if let Some(at) = self.shown_reached(around.key, inner) {
            let out = at.outward(area);
            return Some(Rect::new(
                out.x * zoom,
                out.y * zoom,
                out.w * zoom,
                out.h * zoom,
            ));
        }
        let Stand::Against(_, bounds) = inner.stand else {
            return None;
        };
        let (x, y) = (bounds.x * zoom + area.x, bounds.y * zoom + area.y);
        Some(Rect::new(x, y, area.w, area.h))
    }

    // ---- The Tab key

    /// The one whose keyboard is heard now, or would be for the window at hand.
    fn heard_seat(&self) -> u32 {
        self.hearing.unwrap_or_else(|| self.seat(self.own.key))
    }

    /// The window that shows the one at hand and that the Tab key goes on in: the one what is typed here came through,
    /// or the one this stands in.
    fn around_tab(&self) -> Option<u32> {
        let mut around = None;
        for one in self.typing(self.heard_seat()) {
            if one.key == self.own.key {
                return around.filter(|around| self.shown_reached(*around, one).is_some());
            }
            around = Some(one.key);
        }
        Some(self.own.at()?.window())
    }

    /// What is typed goes to the window `to` from now on: one it came through on its way here, or one inside this one.
    fn tab_to(&mut self, to: u32) {
        let way = self.typing(self.heard_seat());
        let mut way: Vec<_> = way.map(|one| one.key).collect();
        if let Some(at) = way.iter().position(|key| *key == to) {
            way.truncate(at + 1);
        } else if way.last() == Some(&self.own.key) {
            way.push(to);
        } else {
            self.within(to, Self::take_keyboard);
            return;
        }
        self.type_along(way);
    }

    /// Gives the keyboard of whoever used the window at hand last to what is around it, where they are. The Tab key goes
    /// on from the place this one has there. Returns whether there is anything around it.
    pub(super) fn leave_keyboard(&mut self) -> bool {
        let here = self.own.key;
        let by = self.own.by;
        let used = |one: &&Own<T::Action>| {
            let theirs = match by {
                Some(Who::There(key)) => one.key == key,
                Some(Who::Here) | None => one.keyboard.here && one.outlet.is_none(),
            };
            theirs && self.typed(one.key) == here
        };
        let seat = self.all().find(used).map(|one| one.key);
        let way = self.typing(seat.unwrap_or_else(|| self.seat(here)));
        let mut way: Vec<_> = way.map(|one| one.key).collect();
        if way.last() == Some(&here) {
            way.pop();
        }
        let Some(around) = way.last().copied().or_else(|| self.parent(&self.own)) else {
            return false;
        };
        let id = self.own.id;
        self.own.input.unfocus();
        self.refresh_feedback();
        if way.is_empty() {
            // It has a keyboard of its own, beside that of the one it is attached to.
            self.within(around, |host| {
                host.take_keyboard();
                host.focus_seat(around);
            });
        } else {
            self.type_along(way);
        }
        self.within(around, |host| {
            if let Some(id) = id.filter(|id| host.own.names(Some(*id))) {
                host.own.input.focus(id);
                host.own.input.rest();
                host.refresh_feedback();
            }
        });
        true
    }

    /// Whether the Tab key goes past the last stop of the window at hand, to what is around it.
    pub(super) fn goes_past(&mut self, key: Key) -> bool {
        self.backwards = key == Key::BackTab;
        let inside = self.around_tab().is_some() && self.own.scene.key_target(key).is_none();
        inside && (self.own.input).is_last(&self.own.scene, self.backwards)
    }

    /// The Tab key goes on in the window around the one at hand, from the place this one has there.
    pub(super) fn tab_out(&mut self, key: Key) -> Option<KeyEffect<T::Action>> {
        let around = self.around_tab()?;
        let id = self.own.id?;
        self.own.input.unfocus();
        self.refresh_feedback();
        self.tab_to(around);
        self.within(around, |host| {
            host.own.input.focus(id);
            if host.goes_past(key) {
                host.tab_out(key);
            } else if let Some(command) = host.own.input.navigation(&host.own.scene, key, false) {
                let _ = host.dispatch(Interaction::Command(command));
            }
        });
        None
    }

    /// The Tab key came to `stop` of the window at hand. If that is a window inside it, that one has the keyboard, and
    /// its first stop the focus.
    pub(super) fn tab_in(&mut self, stop: T::Action) {
        let Some(key) = self.window_inside(stop) else {
            return;
        };
        let tab = if self.backwards {
            Key::BackTab
        } else {
            Key::Tab
        };
        self.tab_to(key);
        self.within(key, |host| {
            host.own.input.unfocus();
            // A field that is written in has it already.
            if host.app.editor().is_some() {
                return;
            }
            match host.own.input.navigation(&host.own.scene, tab, false) {
                Some(command @ Command::Focus(_)) => {
                    let _ = host.dispatch(Interaction::Command(command));
                }
                // Nothing in it takes the focus: past it.
                _ => {
                    host.tab_past(tab);
                }
            }
        });
    }

    fn tab_past(&mut self, tab: Key) {
        // Where there is nothing to stop at in any of them it stays.
        self.passed += 1;
        if self.passed <= self.others.len() {
            self.tab_out(tab);
        }
    }
}
