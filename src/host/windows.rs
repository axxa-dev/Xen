//! Free windows (D-0050): several windows of one application.
//!
//! The application names them from its state; the host opens and closes until there are the ones it named. The host
//! works for one window at a time, the one at hand ([`Host::own`]). The others wait with everything that is their
//! own, and a turn is an exchange of two pointers. What a system has to do is in the port: open a window, close one,
//! and say of which one it reports.
use super::{
    Host, Own, PendingScroll,
    outlets::Through,
    port::{self, System},
};
use crate::{
    Changed, Render, Renderer, Windows,
    window::{Named, Opens},
};
use std::{sync::atomic::Ordering, time::Instant};

impl<A> Own<A> {
    /// When the first hold armed in the window or in a satellite fires.
    pub(super) fn first_hold_due(&self) -> Option<Instant> {
        [self.senses.hold_due(), self.satellite_hold_due()]
            .into_iter()
            .flatten()
            .min()
    }

    /// When the window has something to do that no event brings: a frame or a hold.
    pub(super) fn next_due(&self) -> Option<Instant> {
        [self.due, self.first_hold_due()]
            .into_iter()
            .flatten()
            .min()
    }

    /// How long the loop may sleep for this window.
    pub(super) fn wait(&self) -> port::Wait {
        match self.next_due() {
            _ if self.repaint.pending.get() => port::Wait::Poll,
            Some(at) if self.active.is_some() => port::Wait::Until(at),
            _ => port::Wait::Event,
        }
    }

    /// Whether it has work of its own at `now`.
    pub(super) fn stirs(&self, now: Instant) -> bool {
        self.repaint.pending.get()
            || self.pending_scroll == PendingScroll::Wheel
            || self.next_due().is_some_and(|due| due <= now)
    }
}

impl<T: Render> Host<T> {
    /// Every window: the one at hand and the others.
    pub(super) fn all(&self) -> impl Iterator<Item = &Own<T::Action>> {
        std::iter::once(&self.own)
            .chain(&self.others)
            .map(|one| &**one)
    }

    /// Makes the window the platform calls `key` the one at hand: what follows is about it, for the host and for the
    /// application. Returns false for one of which nothing more is said: it is gone, or about to go.
    pub(super) fn turn_to(&mut self, key: u32) -> bool {
        let Some(one) = self.all().find(|one| one.key == key) else {
            return false;
        };
        let told = !one.closing && !self.unnamed(one.id);
        if told {
            self.bring(key);
        }
        told
    }

    /// Has the window called `key` at hand again.
    pub(super) fn bring(&mut self, key: u32) {
        if let Some(at) = self.others.iter().position(|one| one.key == key) {
            self.swap_in(at);
        }
    }

    /// Whether the application no longer names this window. It may already have let go of everything it kept for it, so
    /// this is asked before anything is said of a window, also within the turn that ended it.
    pub(super) fn unnamed(&self, id: Option<T::Action>) -> bool {
        let Some(id) = id else { return false };
        let mut named = self.named.take();
        self.app.windows(&mut Windows {
            known: &|_, _| true,
            named: &mut named,
            wake: &self.wake,
        });
        let gone = named.iter().all(|one| one.id != id);
        named.clear();
        self.named.set(named);
        gone
    }

    /// The window at hand and the one at `at` change places.
    fn swap_in(&mut self, at: usize) {
        let other = &mut self.others[at];
        // The drawn glyphs are common to all windows: they are with the one at hand.
        std::mem::swap(&mut self.own.raster.atlas, &mut other.raster.atlas);
        std::mem::swap(&mut self.own, other);
        self.own.turn_clipboard();
        if !self.leaving() {
            self.app.in_window(self.own.id);
        }
    }

    /// Whether nothing more is said of the window at hand: it is about to close.
    pub(super) fn leaving(&self) -> bool {
        self.own.closing || self.unnamed(self.own.id)
    }

    /// Has each of the other windows that `wants` it do `act` at hand, and comes back. `act` opens and closes none.
    pub(super) fn others(
        &mut self,
        wants: impl Fn(&Own<T::Action>) -> bool,
        mut act: impl FnMut(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        let back = self.own.key;
        for at in 0..self.others.len() {
            // What was exchanged before stands before `at`, so each has its turn once.
            if wants(&self.others[at]) && !self.unnamed(self.others[at].id) {
                self.swap_in(at);
                act(self)?;
            }
        }
        self.bring(back);
        Ok(())
    }

    /// The other windows' part of [`Host::idle`], and how long the loop may sleep for all of them.
    pub(super) fn idle_others(&mut self) -> Result<port::Wait, String> {
        let now = self.now();
        self.others(|one| one.stirs(now), Self::idle_here)?;
        let waits = self.all().map(Own::wait);
        Ok(waits.fold(port::Wait::Event, port::Wait::sooner))
    }

    /// Whether a window is about to close.
    pub(super) fn closing(&self) -> bool {
        self.all().any(|one| one.closing)
    }

    /// The application woke the host: it takes in what came, and says which of the windows a person sees changed. What
    /// it asks of one is not left for the next frame, because a window that is covered or minimized may have none. The
    /// others are asked by [`Self::sync_windows`].
    pub(super) fn woken(&mut self) {
        // An outlet ends the sleep too, and is heard with everything else that happened.
        if !self.asked.swap(false, Ordering::AcqRel) {
            return;
        }
        let manual = self.manual.is_some();
        let changed = self.app.woken();
        for one in self.all() {
            let looks_other = match changed {
                Changed::All => true,
                Changed::Window(id) => one.id == id,
                Changed::Nothing => false,
            };
            if one.seen && looks_other {
                one.request_redraw(manual);
            }
        }
        if !manual {
            self.take_orders();
        }
    }

    /// The window that has the desktop's keyboard loses it before the one at hand gains it, in whichever order the
    /// system tells the two.
    pub(super) fn take_focus_from_others(&mut self) {
        let _ = self.others(
            |one| one.focused == Some(true) && one.outlet.is_none(),
            |host| {
                host.focus(false);
                host.sync_window();
                Ok(())
            },
        );
    }

    /// Opens, shows, hides and closes windows until there are the ones the application names, and does what it asked
    /// of those that are not at hand. Returns whether the run is over: it has no window left on the desktop. One that an
    /// outlet shows keeps no run going: nobody here sees it, and nobody could close it.
    ///
    /// Of a window that closes the application is told nothing more, not even what ended in it: it may already have
    /// let go of everything it kept for that window.
    pub(super) fn sync_windows(
        &mut self,
        mut system: Option<&mut dyn System>,
    ) -> Result<bool, String> {
        if !self.others.is_empty() && self.manual.is_none() {
            self.others(
                |one| !one.closing,
                |host| {
                    host.take_orders();
                    Ok(())
                },
            )?;
        }
        let mut named = self.named.take();
        let known = |id, outlet| {
            // Where the desktop opens no window, one that is named there is none.
            let opens = outlet || self.opens;
            let there = |one: &Own<T::Action>| one.id == Some(id) && one.outlet.is_some() == outlet;
            !opens || self.dismissed.contains(&id) || self.all().any(there)
        };
        self.app.windows(&mut Windows {
            known: &known,
            named: &mut named,
            wake: &self.wake,
        });
        let over = self.settle_windows(&mut named, &mut system);
        named.clear();
        self.named.set(named);
        over
    }

    fn settle_windows(
        &mut self,
        named: &mut [Named<T::Action>],
        system: &mut Option<&mut dyn System>,
    ) -> Result<bool, String> {
        let names = |id: T::Action| named.iter().any(|one| one.id == id);
        self.dismissed.retain(|id| names(*id));
        // One that is to be shown elsewhere closes here, and opens there.
        let here = |own: &Own<T::Action>, id| {
            let same = |one: &Named<T::Action>| one.id == id && one.outlet == own.outlet.is_some();
            named.iter().any(same)
        };
        let gone = |one: &Own<T::Action>| one.closing || one.id.is_some_and(|id| !here(one, id));
        // One that is closed while the application still names it stays closed until it stopped naming it.
        let mut left = Vec::new();
        let mut at = 0;
        while at < self.others.len() {
            if gone(&self.others[at]) {
                left.push(self.others.remove(at));
            } else {
                at += 1;
            }
        }
        let mut husk = gone(&self.own);
        if husk && !self.others.is_empty() {
            self.swap_in(0);
            left.push(self.others.remove(0));
            husk = false;
        }
        let closed = |one: &Own<T::Action>| one.id.filter(|id| one.closing && names(*id));
        self.dismissed
            .extend(left.iter().filter_map(|one| closed(one)));
        for one in left {
            self.close_window(one, system);
        }
        if husk && let Some(id) = closed(&self.own) {
            self.dismissed.push(id);
        }

        let back = self.own.key;
        for one in named {
            if self.dismissed.contains(&one.id) {
                continue;
            }
            match one.opens.take() {
                Some(Opens::Desktop(options)) => {
                    self.open_window(one.id, one.seen, options, system)?;
                }
                Some(Opens::Outlet(shown, aside)) => {
                    self.add_window(one.id, true, Self::outlet_options());
                    self.give_outlet(Through::new(shown, aside))?;
                }
                None => self.show_window(one.id, one.seen, system)?,
            }
        }
        // The last window closed. It is the end unless the application named another at once.
        if husk && self.own.key == back {
            self.own.closing = true;
            return Ok(true);
        }
        if !husk {
            self.bring(back);
        } else if let Some(at) = self.others.iter().position(|one| one.key == back) {
            let one = self.others.remove(at);
            self.close_window(one, system);
        }
        if self.all().any(|one| one.outlet.is_none()) {
            return Ok(false);
        }
        self.own.closing = true;
        Ok(true)
    }

    /// The renderer's surface goes first, then the system's window.
    fn close_window(&mut self, one: Box<Own<T::Action>>, system: &mut Option<&mut dyn System>) {
        let (key, desktop) = (one.key, one.outlet.is_none());
        self.carry_loses(key);
        drop(one);
        if let Some(system) = system.as_mut().filter(|_| desktop) {
            system.close(key);
        }
    }

    /// Opens a window the application named for the first time, and leaves it at hand.
    fn open_window(
        &mut self,
        id: T::Action,
        seen: bool,
        options: crate::WindowOptions,
        system: &mut Option<&mut dyn System>,
    ) -> Result<(), String> {
        let active = self.plan.status.active;
        if let Renderer::Exact(asked) = options.renderer
            && asked != active
        {
            return Err(format!(
                "a window asked for {asked:?} alone, and the windows of a run share one renderer: {active:?}"
            ));
        }
        self.add_window(id, seen, options);
        self.give_window(system)
    }

    /// Has a new window at hand, of which nothing exists yet but what the host keeps.
    fn add_window(&mut self, id: T::Action, seen: bool, options: crate::WindowOptions) {
        let mut own = Own::new(options);
        own.key = self.next_key;
        own.id = Some(id);
        own.seen = seen;
        self.next_key += 1;
        self.others.push(Box::new(own));
        self.swap_in(self.others.len() - 1);
    }

    /// Has the system open the window at hand, and gives it a surface.
    fn give_window(&mut self, system: &mut Option<&mut dyn System>) -> Result<(), String> {
        let Some(system) = system else {
            self.request_redraw();
            return Ok(());
        };
        let decorated = self.decorated();
        let own = &self.own;
        let win = system.open(own.key, &own.options, decorated, own.seen)?;
        if self.surface(win)? {
            // It could not have the renderer the others have: they change with it.
            self.renew_others()?;
            self.renderer_settled();
        }
        self.sync_window();
        Ok(())
    }

    /// Shows a window that was made ready, or hides one that was seen.
    fn show_window(
        &mut self,
        id: T::Action,
        seen: bool,
        system: &mut Option<&mut dyn System>,
    ) -> Result<(), String> {
        let named = |one: &&Own<T::Action>| one.id == Some(id) && one.seen != seen;
        let Some(key) = self.all().find(named).map(|one| one.key) else {
            return Ok(());
        };
        self.bring(key);
        self.own.seen = seen;
        if seen {
            if let Some((win, _)) = &self.own.active {
                win.set_visible(true);
            }
            self.request_redraw();
            return Ok(());
        }
        // A window is hidden by opening it again unseen, with the size and the place it had: not every system can
        // take one off the screen and keep it.
        if let Some(state) = self.own.window.take()
            && !(state.maximized || state.fullscreen)
        {
            self.own.options.size = state.size;
            self.own.options.position = state.position.or(self.own.options.position);
        }
        self.carry_loses(key);
        self.detach();
        self.own.focused = None;
        if let Some(system) = system {
            system.close(key);
        }
        self.give_window(system)
    }

    /// Gives every other window a surface of the renderer in use. One that cannot have it moves the renderer on, and
    /// then all of them start again.
    pub(super) fn renew_others(&mut self) -> Result<(), String> {
        let mut again = !self.others.is_empty();
        while again {
            again = false;
            self.others(
                |one| one.active.is_some(),
                |host| {
                    again |= host.renew()?;
                    Ok(())
                },
            )?;
            if again {
                self.renew()?;
            }
        }
        Ok(())
    }

    /// Whether the system is to frame the window at hand: as it was described, else unless the application paints its
    /// own caption.
    pub(super) fn decorated(&self) -> bool {
        self.own
            .options
            .decorations
            .unwrap_or_else(|| self.app.caption_height().is_none())
    }

    /// The person asked for the window at hand to close.
    pub(super) fn close_asked(&mut self) {
        self.own.closing = self.app.close_asked();
        if !self.own.closing {
            self.request_redraw();
        }
    }
}
