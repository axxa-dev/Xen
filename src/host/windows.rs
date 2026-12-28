//! Free windows (D-0050): several windows of one application.
//!
//! The application names them from its state; the host opens and closes until there are the ones it named. The host
//! works for one window at a time, the one at hand ([`Host::own`]). The others wait with everything that is their
//! own, and a turn is an exchange of two pointers. What a system has to do is in the port: open a window, close one,
//! and say of which one it reports.
use super::{
    Host, Own, PendingScroll, Surface,
    content::Both,
    outlets::Through,
    port::{self, System},
};
use crate::{
    Changed, OutletView, Render, Windows, clipboard,
    window::{Named, Opens, Stand, Way},
};
use std::{path::PathBuf, sync::atomic::Ordering, time::Instant};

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
        [self.due, self.first_hold_due(), self.keyboard.due()]
            .into_iter()
            .flatten()
            .min()
    }

    /// How long the loop may sleep for this window. A frame of one inside another is a frame of that one.
    pub(super) fn wait(&self) -> port::Wait {
        match self.next_due() {
            _ if self.repaint.pending.get() && self.room.is_none() => port::Wait::Poll,
            Some(at) if self.active.is_some() => port::Wait::Until(at),
            _ => port::Wait::Event,
        }
    }

    /// Whether it is a window, and not what is at hand while there is none (D-0058).
    pub(super) fn is_window(&self) -> bool {
        !matches!(self.stand, Stand::Nowhere)
    }

    /// Makes it none.
    pub(super) fn leave_empty(&mut self) {
        self.stand = Stand::Nowhere;
        self.seen = false;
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

    /// One of them, by its place: the one at hand is the first, and there is one more than there are others.
    pub(super) fn nth(&self, at: usize) -> &Own<T::Action> {
        match at.checked_sub(1) {
            None => &self.own,
            Some(at) => &self.others[at],
        }
    }

    /// Makes the window the platform calls `key` the one at hand: what follows is about it, for the host and for the
    /// application. Returns false for one of which nothing more is said: it is gone, or about to go.
    pub(super) fn turn_to(&mut self, key: u32) -> bool {
        let Some(one) = self.all().find(|one| one.key == key) else {
            return false;
        };
        let told = !self.is_leaving(one);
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
            goes_on: &mut false,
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
        clipboard::turn(self.aside());
        if !self.leaving() {
            self.app.in_window(self.own.id);
        }
    }

    /// Whether nothing more is said of the window at hand: it is about to close, or is none.
    pub(super) fn leaving(&self) -> bool {
        self.is_leaving(&self.own)
    }

    pub(super) fn is_leaving(&self, one: &Own<T::Action>) -> bool {
        one.closing || !one.is_window() || self.unnamed(one.id)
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

    /// The other windows' part of [`Host::idle`].
    pub(super) fn idle_others(&mut self) -> Result<(), String> {
        let now = self.now();
        self.others(|one| one.stirs(now), Self::idle_here)
    }

    /// Whether a window is about to close.
    pub(super) fn closing(&self) -> bool {
        self.all().any(|one| one.closing)
    }

    /// The application woke the host: it takes in what came, and says which of the windows a person sees changed.
    pub(super) fn woken(&mut self) {
        // An outlet ends the sleep too, and is heard with everything else that happened.
        if !self.asked.swap(false, Ordering::AcqRel) {
            return;
        }
        let changed = self.app.woken();
        // What came for the content of a window is taken in whether that is seen or not.
        self.changed(changed, |app, id| app.woken_in(id));
    }

    /// The person opened files with the application from elsewhere. That is about no window, and there may be none.
    pub(super) fn files_opened(&mut self, paths: &[PathBuf]) {
        let changed = self.app.files_opened(paths);
        self.changed(changed, |_, _| false);
    }

    /// Draws the windows a person sees of which the application says that they changed, or `also` of one by its name. What
    /// it asks of the one at hand is not left for the next frame, because a window that is covered or minimized may have
    /// none. The others are asked by [`Self::sync_windows`].
    fn changed(
        &mut self,
        changed: Changed<T::Action>,
        also: impl Fn(&mut Both<T>, Option<T::Action>) -> bool,
    ) {
        let manual = self.manual.is_some();
        for at in 0..=self.others.len() {
            let one = self.nth(at);
            let (id, told) = (one.id, !self.is_leaving(one));
            let looks_other = match changed {
                Changed::All => true,
                Changed::Window(changed) => changed == id,
                Changed::Nothing => false,
            };
            let looks_other = told && also(&mut self.app, id) || looks_other;
            let one = self.nth(at);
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
            // One that shares the keyboard has it through the window the system gave it to.
            |one| one.keyboard.here && one.outlet.is_none(),
            |host| {
                host.focus(false);
                host.sync_window();
                Ok(())
            },
        );
    }

    /// Opens, shows, hides and closes windows until there are the ones the application names, and does what it asked
    /// of those that are not at hand. Returns whether the run is over: it has no window left on the desktop, and the
    /// application does not have it go on without. One that an outlet shows keeps no run going by itself: nobody here
    /// sees it, and nobody could close it.
    ///
    /// Of a window that closes the application is told nothing more, not even what ended in it: it may already have
    /// let go of everything it kept for that window.
    pub(super) fn sync_windows(
        &mut self,
        mut system: Option<&mut dyn System>,
    ) -> Result<bool, String> {
        self.settle_front(
            system
                .as_deref_mut()
                .map(|system| system as &mut dyn System),
        );
        // Where there is no desktop, what a window asks of its parent or of its outlet is asked all the same.
        let manual = self.manual.is_some();
        let asks = |one: &Own<T::Action>| one.has_parent() || one.outlet.is_some();
        if manual && asks(&self.own) {
            self.take_orders();
        } else if manual && !self.leaving() {
            self.settle_focus();
        }
        if !self.others.is_empty() {
            self.others(
                |one| !one.closing,
                |host| {
                    if !manual || asks(&host.own) {
                        host.take_orders();
                    } else {
                        host.settle_focus();
                    }
                    Ok(())
                },
            )?;
        }
        let mut named = self.named.take();
        let known = |id, way: Way| {
            // Where the desktop opens no window, one that is named there is none.
            let opens = match way {
                Way::Free => self.opens,
                Way::Against => self.attaches,
                Way::Inside | Way::Outlet | Way::Nowhere => true,
            };
            let there = |one: &Own<T::Action>| one.id == Some(id) && one.stand.way() == way;
            !opens || self.dismissed.contains(&id) || self.all().any(there)
        };
        let mut goes_on = false;
        self.app.windows(&mut Windows {
            known: &known,
            named: &mut named,
            goes_on: &mut goes_on,
            wake: &self.wake,
        });
        let left = self.settle_windows(&mut named, &mut system);
        named.clear();
        self.named.set(named);
        if left? || goes_on {
            self.rest_driver();
            return Ok(false);
        }
        self.own.closing = true;
        Ok(true)
    }

    /// Lets go of the graphics driver once no window is drawn by it.
    pub(super) fn rest_driver(&mut self) {
        let drawn = |one: &Own<T::Action>| matches!(one.active, Some((_, Surface::Gpu(_))));
        if self.device.is_some() && !self.all().any(drawn) {
            self.leave_device();
        }
        if self.opening.is_some() && self.all().all(|one| one.drawn_on().is_none()) {
            self.opening = None;
        }
    }

    /// Returns whether a window is left that stands on its own.
    fn settle_windows(
        &mut self,
        named: &mut [Named<T::Action>],
        system: &mut Option<&mut dyn System>,
    ) -> Result<bool, String> {
        let names = |id: T::Action| named.iter().any(|one| one.id == id);
        self.dismissed.retain(|id| names(*id));
        self.titles.retain(|(id, _)| names(*id));
        // One that an outlet is to show closes here, and opens there. Any other keeps all it has where it goes.
        let here = |own: &Own<T::Action>, id| {
            let outlet = |stand: &Stand<T::Action>| stand.way() == Way::Outlet;
            let same =
                |one: &Named<T::Action>| one.id == id && outlet(&one.stand) == outlet(&own.stand);
            named.iter().any(same)
        };
        let gone = |one: &Own<T::Action>| {
            one.closing || !one.is_window() || one.id.is_some_and(|id| !here(one, id))
        };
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
            let there = self.all().find(|own| own.id == Some(one.id));
            let there = there.map(|own| own.key);
            match (one.opens.take(), there) {
                (Some(Opens::Desktop(options)), None) => {
                    self.open_window(one.id, one.seen, one.stand, options, system)?;
                }
                (Some(Opens::Desktop(options)), Some(key)) => {
                    self.bring(key);
                    let grip = self.moved_away();
                    self.leave_desktop(system);
                    self.own.room = None;
                    self.own.options = options;
                    self.own.seen = one.seen;
                    self.own.stand = one.stand;
                    self.hold_on(grip);
                    if self.own.is_alone() {
                        self.give_window(system)?;
                    }
                }
                (Some(Opens::Outlet(shown, aside)), _) => {
                    self.add_window(one.id, true, Self::unframed());
                    self.give_outlet(Through::new(shown, aside))?;
                    if let (Some(outlet), Some(title)) = (&self.own.outlet, self.title()) {
                        outlet.titled(title);
                    }
                }
                (Some(Opens::Inside), None) => {
                    self.add_window(one.id, true, Self::unframed());
                    self.give_room(None);
                }
                (Some(Opens::Inside), Some(key)) => {
                    self.ask_who_shows(one.id);
                    self.bring(key);
                    let grip = self.moved_away();
                    self.leave_desktop(system);
                    let (size, scale) = (self.own.options.size, self.own.dpi);
                    self.own.options = Self::unframed();
                    self.own.seen = true;
                    self.give_room(Some(OutletView::new(size, scale)));
                    self.hold_on(grip);
                }
                // Its place against the other may have changed.
                (None, Some(key)) => {
                    let at = self.others.iter().position(|own| own.key == key);
                    let own = at.map_or(&mut self.own, |at| &mut self.others[at]);
                    // Where the desktop has no window for it, it stays what it is.
                    if own.stand.way() == one.stand.way() {
                        own.stand = one.stand;
                    }
                    self.show_window(one, system)?;
                }
                (None, None) => {}
            }
        }
        self.settle_attached(system)?;
        self.settle_carried(system);
        // The last window closed, and the application did not name another at once.
        if husk && self.own.key == back && self.own.is_window() {
            let mut none = Own::new(crate::WindowOptions::default());
            none.key = self.next_key;
            none.leave_empty();
            self.next_key += 1;
            self.others.push(Box::new(none));
            self.swap_in(self.others.len() - 1);
        }
        if !husk {
            self.bring(back);
        } else if let Some(at) = self.others.iter().position(|one| one.key == back) {
            let one = self.others.remove(at);
            self.close_window(one, system);
        }
        Ok(self.all().any(Own::is_alone))
    }

    /// The renderer's surface goes first, then the system's window.
    fn close_window(&mut self, one: Box<Own<T::Action>>, system: &mut Option<&mut dyn System>) {
        let (key, desktop) = (one.key, one.is_on_desktop() && one.active.is_some());
        self.drop_attached(key, system);
        self.rooms_close(key);
        drop(one);
        if let Some(system) = system.as_mut().filter(|_| desktop) {
            system.close(key);
        }
    }

    /// Opens a window the application named for the first time, and leaves it at hand.
    pub(super) fn open_window(
        &mut self,
        id: T::Action,
        seen: bool,
        stand: Stand<T::Action>,
        options: crate::WindowOptions,
        system: &mut Option<&mut dyn System>,
    ) -> Result<(), String> {
        // Which renderer that is may not be known yet.
        if self.opening.is_none() {
            self.shares_renderer(&options)?;
        }
        self.add_window(id, seen, options);
        self.own.stand = stand;
        // It may be held before its first frame, by a point in its own units.
        let (width, height) = self.own.options.size;
        self.own.scene.ui_scale = self.zoom(width, height);
        // One that is attached opens once it can stand against the other.
        if self.own.is_alone() {
            self.give_window(system)?;
        }
        Ok(())
    }

    /// Has a new window at hand, of which nothing exists yet but what the host keeps.
    fn add_window(&mut self, id: T::Action, seen: bool, options: crate::WindowOptions) {
        self.ask_who_shows(id);
        let mut own = Own::new(options);
        own.key = self.next_key;
        own.id = Some(id);
        own.seen = seen;
        self.next_key += 1;
        self.others.push(Box::new(own));
        self.swap_in(self.others.len() - 1);
    }

    /// What the application called the window at hand since it was named first.
    fn title(&self) -> Option<&str> {
        let id = self.own.id?;
        let title = self.titles.iter().find(|(known, _)| *known == id)?;
        Some(&title.1)
    }

    /// Has the system open the window at hand, and gives it a surface.
    pub(super) fn give_window(
        &mut self,
        system: &mut Option<&mut dyn System>,
    ) -> Result<(), String> {
        let Some(system) = system else {
            self.stand_nowhere();
            self.request_redraw();
            return Ok(());
        };
        let decorated = self.own.is_alone() && self.decorated();
        // It is called as it was wherever it was before.
        if let Some(title) = self.title() {
            self.own.options.title = title.to_owned();
        }
        // It is seen until the system says otherwise, also if the window it had before was not.
        self.own.occluded = false;
        // One that is carried opens under the pointer.
        self.settle_carried(&mut Some(&mut **system));
        let own = &self.own;
        let win = system.open(own.key, &own.options, decorated, own.seen, own.against)?;
        let moved = self.surface(win)?;
        if moved {
            // It could not have the renderer the others have: they change with it.
            self.renew_others()?;
        }
        if moved || !self.settled {
            self.renderer_settled();
        }
        self.sync_window();
        self.appeared();
        Ok(())
    }

    /// Shows a window that was made ready, or hides one that was seen.
    fn show_window(
        &mut self,
        one: &Named<T::Action>,
        system: &mut Option<&mut dyn System>,
    ) -> Result<(), String> {
        let (id, seen) = (one.id, one.seen);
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
            self.appeared();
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
            // It had its first size.
            self.own.options.fit_screen = false;
        }
        self.drop_attached(key, system);
        self.detach();
        self.own.focused = None;
        self.own.keyboard.here = false;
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
    pub(super) fn decorated(&mut self) -> bool {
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
