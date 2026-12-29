//! Windows that are shown inside others: where they stand (D-0056), and in further places (D-0057).
//!
//! Such a window is one of the host's like any other. A scene says where it stands ([`Scene::window`]) and where else it
//! is seen ([`Scene::mirror`]); what happens there reaches it from the window around it, in its own coordinates, and what
//! it paints is put into the paint of that window as it is prepared for its presenter. Neither scene is composed again
//! for the other: a window whose content moves is composed once, by whichever window shows it first, and those that show
//! it are asked to be shown.
//!
//! Which windows show which is read from their scenes. No window is ever inside itself.
use super::{
    Host, Interaction, Own, PendingScroll, PutOff, Surface,
    carry::Spot,
    outlets::{Nowhere, Through},
    port::Step,
    pull::Pull,
    satellites::{Satellite, holder},
    written,
};
use crate::{
    Cursor, Described, Inside, OutletView, Pointer, Rect, Render, Scene, Scroll, Stands,
    WindowState, clipboard,
    input::{Command, Point, PointerKind, Wheel, pointer},
    timing,
    window::{Stand, Way},
};
use std::{path::PathBuf, rc::Rc, sync::Arc, time::Instant};

/// Where a window is that stands inside another.
#[derive(Default)]
pub(super) struct Room {
    place: Arc<Nowhere>,
    /// Nowhere, as long as no scene shows it.
    at: Option<At>,
    /// The window it stood in before that.
    stood: Option<u32>,
}

impl Room {
    /// It stands somewhere else from now on, or nowhere. Returns where it stood.
    fn turn(&mut self, at: Option<At>) -> Option<At> {
        let before = std::mem::replace(&mut self.at, at);
        self.stood = before.map(|at| at.window).or(self.stood);
        before
    }

    /// Nobody shows it where it stands any more.
    pub(super) fn leave(&mut self) {
        self.turn(None);
    }

    pub(super) fn stood(&self) -> Option<u32> {
        self.stood
    }
}

impl<A> Own<A> {
    /// The size of one that stands inside another, in its system logical units. Its place says that: seen smaller there
    /// it has fewer pixels, and is as large as it was.
    pub(super) fn units(&self) -> Option<(f32, f32)> {
        self.room.as_ref()?.place.units()
    }
}

/// The place a scene has for a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct At {
    /// The window whose scene it is, and the satellite of that window if it is the scene of one.
    window: u32,
    satellite: Option<u32>,
    /// Its bounds in the units of that scene, and how many of those one of its own system units is.
    bounds: Rect,
    pub scale: f32,
    /// Whether it can be pressed and typed in there: no layer shuts it off.
    pub reached: bool,
    /// Whether it stands elsewhere, and is shown there as well.
    mirrored: bool,
}

/// Whose pointers are in a window: those of the system, or those that came through a window around it, where it may
/// only be mirrored.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Hand {
    pub through: Option<u32>,
    pub mirrored: bool,
}

impl At {
    /// The window whose scene shows it.
    pub(super) fn window(&self) -> u32 {
        self.window
    }

    /// The corner of a rectangle in its own system units, in the scene around it.
    pub(super) fn around(&self, area: Rect) -> Spot {
        let area = self.outward(area);
        Spot {
            window: self.window,
            satellite: self.satellite,
            point: (area.x, area.y),
        }
    }

    /// A point of the scene around it, in its own system units.
    pub(super) fn inward(&self, (x, y): Point) -> Point {
        (
            (x - self.bounds.x) / self.scale,
            (y - self.bounds.y) / self.scale,
        )
    }

    /// A rectangle in its own system units, in the units of the scene around it.
    pub(super) fn outward(&self, rect: Rect) -> Rect {
        Rect::new(
            self.bounds.x + rect.x * self.scale,
            self.bounds.y + rect.y * self.scale,
            rect.w * self.scale,
            rect.h * self.scale,
        )
    }

    /// The pointers that come to it there.
    pub(super) fn hand(&self) -> Hand {
        Hand {
            through: Some(self.window),
            mirrored: self.mirrored,
        }
    }
}

/// What a person holds a window by through the one around it. They go on holding it as it goes elsewhere there: out to a
/// side of that one, in again, or where nobody shows it for a while.
pub(super) struct Grip {
    pull: Pull,
    through: u32,
    guest: Guest,
}

/// A pointer that is in a window inside the one at hand.
#[derive(Clone, Copy)]
pub(super) struct Guest {
    kind: PointerKind,
    pub window: u32,
    /// Where that window was. While the pointer is down it is measured from there, wherever the window goes: moving
    /// it by the pointer would feed back into the measure otherwise.
    pub place: At,
    /// How many of its buttons went down there and are not up yet.
    down: u32,
    /// Where it was last, in the units of the scene at hand.
    pub point: Point,
}

impl Guest {
    /// Whether it is down there.
    pub(super) fn is_down(&self) -> bool {
        self.down > 0
    }

    /// Whether it is still to be looked after once the window called `key` is not where it was. One that is down in it
    /// is nobody's there from then on. One at rest is over something else, which is looked for once that is composed.
    pub(super) fn outlasts(&self, key: u32) -> bool {
        self.window != key || !self.is_down()
    }
}

impl<A> Stand<A> {
    pub(super) fn stands(&self) -> Stands {
        match self {
            Self::Free => Stands::Alone,
            Self::Against(..) => Stands::Attached,
            Self::Inside => Stands::Inside,
            Self::Outlet => Stands::Outlet,
            // Nobody is told of it.
            Self::Nowhere => Stands::Alone,
        }
    }
}

impl<A: Copy + Eq> Own<A> {
    /// Whether it stands on the desktop on its own.
    pub(super) fn is_alone(&self) -> bool {
        matches!(self.stand, Stand::Free)
    }

    /// Whether it is to fit its screen and the application was told no size of it yet (D-0066). Nothing is composed for it
    /// before.
    pub(super) fn has_no_size(&self) -> bool {
        self.options.fit_screen && self.is_alone() && self.window.is_none()
    }

    /// Whether it belongs to another window.
    pub(super) fn has_parent(&self) -> bool {
        matches!(self.stand, Stand::Against(..) | Stand::Inside)
    }

    /// Whether the system has a window for it.
    pub(super) fn is_on_desktop(&self) -> bool {
        matches!(self.stand, Stand::Free | Stand::Against(..))
    }

    /// Where it stands inside another, if a scene shows it.
    pub(super) fn at(&self) -> Option<At> {
        self.room.as_ref()?.at
    }

    fn is_in(&self, window: u32, satellite: Option<u32>) -> bool {
        self.at()
            .is_some_and(|at| (at.window, at.satellite) == (window, satellite))
    }

    /// Whether anything is inside the scene at hand, or a pointer in what was.
    fn holds_windows(&self) -> bool {
        !self.scene.windows().is_empty() || !self.guests.is_empty()
    }

    /// The scenes it has: its own and those of its satellites.
    fn scenes(&self) -> impl Iterator<Item = &Scene<A>> {
        std::iter::once(&self.scene).chain(self.satellites.iter().map(Satellite::scene))
    }

    /// Whether one of them has a place for the window `id`, where it stands or besides.
    pub(super) fn names(&self, id: Option<A>) -> bool {
        let mut windows = self.scenes().flat_map(Scene::windows);
        windows.any(|named| Some(named.id) == id)
    }

    /// Whether one of them mirrors the window `id`.
    fn mirrors(&self, id: Option<A>) -> bool {
        let mut windows = self.scenes().flat_map(Scene::windows);
        windows.any(|named| named.mirrored && Some(named.id) == id)
    }

    /// Where the window called `key` was, inside this one or a satellite of it, as `pointer` went down in it.
    pub(super) fn guest_in(&self, key: u32, pointer: PointerKind) -> Option<At> {
        let satellites = self.satellites.iter().flat_map(Satellite::guests);
        let mut guests = self.guests.iter().chain(satellites);
        let guest = guests.find(|guest| guest.window == key && guest.kind == pointer);
        guest.map(|guest| guest.place)
    }

    /// Whether a pointer is down in it, in a satellite of it or in what is inside.
    fn is_held(&self) -> bool {
        let down = holder(&self.captured, &self.input, &self.buttons).is_some();
        down || self.pull.is_some()
            || self.senses.touched()
            || self.guests.iter().any(Guest::is_down)
            || self.satellites.iter().any(Satellite::held)
    }
}

/// What a described region has to be to be found.
type Wanted<'a, A> = &'a dyn Fn(&Scene<A>, &Described<A>) -> bool;

/// Paints into `scene`, which is composed for the window `here`, what is inside it.
fn fill<A: Copy + Eq>(
    scene: &mut Scene<A>,
    here: (u32, Option<u32>),
    others: &mut [Box<Own<A>>],
    describe: bool,
) {
    for slot in 0..scene.windows().len() {
        let named = scene.windows()[slot];
        let shown = |one: &Own<A>| {
            one.id == Some(named.id) && (named.mirrored || one.is_in(here.0, here.1))
        };
        let Some(at) = others.iter().position(|one| shown(one)) else {
            continue;
        };
        // Out of the list, so that what is inside this one can be looked up there.
        let mut inner = std::mem::take(&mut others[at].scene);
        fill(&mut inner, (others[at].key, None), others, describe);
        scene.fill(slot, &inner, describe);
        inner.empty();
        others[at].scene = inner;
    }
}

impl<T: Render> Host<T> {
    pub(super) fn find(&self, key: u32) -> Option<&Own<T::Action>> {
        self.all().find(|one| one.key == key)
    }

    pub(super) fn find_mut(&mut self, key: u32) -> Option<&mut Own<T::Action>> {
        if self.own.key == key {
            return Some(&mut self.own);
        }
        let one = self.others.iter_mut().find(|one| one.key == key)?;
        Some(&mut **one)
    }

    /// Has the window called `key` at hand for `act`, and comes back. `None` if nothing more is said of that window.
    pub(super) fn within<R>(&mut self, key: u32, act: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let back = self.own.key;
        if key == back {
            return Some(act(self));
        }
        if !self.turn_to(key) {
            return None;
        }
        let result = act(self);
        self.bring(back);
        Some(result)
    }

    /// The satellite whose scene stands in for the window's, by the host's name for it.
    fn beside_key(&self) -> Option<u32> {
        let (id, _) = self.own.beside?;
        Some(self.satellite_key(self.satellite_named(id)?))
    }

    /// The parent of a window: the one it is attached to, or the one whose scene shows it.
    pub(super) fn parent(&self, one: &Own<T::Action>) -> Option<u32> {
        match one.stand {
            Stand::Against(to, _) => self.all().find(|other| other.id == to).map(|one| one.key),
            Stand::Inside => one.at().map(|at| at.window),
            Stand::Free | Stand::Outlet | Stand::Nowhere => None,
        }
    }

    /// The window called `key`, the one around it, and so on for as long as `up` says so. It comes to an end also where
    /// two are named as each other's parents.
    pub(super) fn line(
        &self,
        key: u32,
        up: impl Fn(&Own<T::Action>) -> bool,
    ) -> impl Iterator<Item = &Own<T::Action>> {
        let up = move |one: &&Own<T::Action>| {
            let parent = up(one).then(|| self.parent(one)).flatten()?;
            self.find(parent)
        };
        std::iter::successors(self.find(key), up).take(self.others.len() + 1)
    }

    /// The window that shows what is inside it, for the one called `key`: that one itself if it is not inside another.
    pub(super) fn root(&self, key: u32) -> u32 {
        let line = self.line(key, |one| one.room.is_some());
        line.last().map_or(key, |one| one.key)
    }

    /// Whether `wants` is true of the window called `key`, or of any that shows it, there or in one it is inside.
    pub(super) fn any_around(
        &self,
        key: u32,
        mut wants: impl FnMut(&Own<T::Action>) -> bool,
    ) -> bool {
        let mut seen = self.around.take();
        seen.clear();
        seen.push(key);
        let (mut at, mut found) = (0, false);
        while let Some(one) = seen.get(at).and_then(|key| self.find(*key)) {
            found = wants(one);
            if found {
                break;
            }
            let stands = one.at().map(|at| at.window);
            for outer in self.all() {
                let shows = stands == Some(outer.key) || outer.mirrors(one.id);
                if shows && !seen.contains(&outer.key) {
                    seen.push(outer.key);
                }
            }
            at += 1;
        }
        self.around.set(seen);
        found
    }

    /// Whether the window called `key` is anywhere: one inside others is where a scene shows it, for as long as that
    /// window is somewhere, and one that is attached is where it stands against another.
    pub(super) fn is_somewhere(&self, key: u32) -> bool {
        self.any_around(key, |one| match one.stand {
            Stand::Free | Stand::Outlet => true,
            Stand::Against(..) => one.against.is_some(),
            Stand::Inside | Stand::Nowhere => false,
        })
    }

    /// Whether somebody else than the person at this screen sees the window called `key`.
    pub(super) fn is_off_desktop(&self, key: u32) -> bool {
        self.any_around(key, |one| one.outlet.is_some())
    }

    /// The scene the window at hand has, if it still is what its next frame shows.
    pub(super) fn kept(&self) -> Option<(u32, u32, f32, timing::Frame)> {
        let (w, h, dpi) = self.extent()?;
        let fresh = self.own.repaint.fresh.get()
            && self.own.repaint.composed == Some((w, h, dpi))
            && self.own.scene.off_desktop == self.is_off_desktop(self.own.key);
        fresh.then(|| {
            let mut clock = timing::Frame::start(self.now());
            clock.lap();
            (w, h, dpi * self.own.scene.ui_scale, clock)
        })
    }

    // ---- Where they stand

    /// Makes the window at hand one that stands inside whatever window shows it. `was` is how it was seen before.
    pub(super) fn give_room(&mut self, was: Option<OutletView>) {
        let room = Room::default();
        if let Some(was) = was {
            room.place.had(was);
        }
        // The host asks for its frames itself, and is told of none.
        self.own.repaint.source = super::Provenance::Local;
        self.own.active = Some((room.place.clone(), Surface::Scene));
        self.own.room = Some(room);
        self.own.stand = Stand::Inside;
        self.request_redraw();
        self.sync_window();
    }

    /// The scene at hand was composed anew. What stands in it stands here from now on, and what stood here before and
    /// does no more stands nowhere.
    pub(super) fn house(&mut self) {
        let bare = !self.own.holds_windows();
        if bare && self.others.iter().all(|one| one.room.is_none()) {
            return;
        }
        let (window, satellite) = (self.own.key, self.beside_key());
        let mut moved = false;
        for at in 0..self.others.len() {
            let one = &self.others[at];
            let (Some(room), Some(id)) = (&one.room, one.id) else {
                continue;
            };
            let (key, before) = (one.key, room.at);
            let shown = (self.own.scene.windows().iter())
                .find(|named| named.id == id && !named.mirrored)
                .copied()
                // One that holds this window cannot stand in it.
                .filter(|_| self.line(window, |_| true).all(|around| around.key != key));
            let now = shown.map(|named| At {
                window,
                satellite,
                bounds: named.bounds,
                scale: named.scale / self.own.scene.ui_scale,
                reached: named.reached,
                mirrored: false,
            });
            let was_here =
                before.is_some_and(|at| (at.window, at.satellite) == (window, satellite));
            if now.is_none() && !was_here {
                continue;
            }
            let zoom = self.own.scene.ui_scale;
            let view = shown.map(|named| {
                let size = (named.size.0 * zoom, named.size.1 * zoom);
                OutletView::new(size, self.own.scene.system_scale * named.scale)
            });
            let one = &mut self.others[at];
            let Some(room) = &mut one.room else {
                continue;
            };
            room.turn(now);
            let changed = room.place.turn(view);
            let came = before.is_none_or(|at| at.window != window);
            moved |= came;
            if view.is_none() || came && before.is_some() {
                self.unhoused(key);
            } else if came {
                // It may be held through another window, which it stands with no more.
                self.within(key, |host| {
                    let grip = host.take_grip();
                    host.hold_on(grip);
                });
            }
            if view.is_some() && (changed || came) {
                self.within(key, Self::housed);
            }
        }
        self.open_circles(moved);
        self.forget_guests();
        self.settle_keyboard();
    }

    /// Takes away the places in which a window would show itself: those of the scene at hand, or of every scene once a
    /// window `moved`.
    fn open_circles(&mut self, moved: bool) {
        let circle = |one: &Own<T::Action>, id: T::Action| {
            self.any_around(one.key, |around| around.id == Some(id))
        };
        let mut circles = Vec::new();
        for one in self.all().take(if moved { usize::MAX } else { 1 }) {
            for (on, scene) in one.scenes().enumerate() {
                let slots = scene.windows().iter().enumerate().rev();
                let closed = slots.filter(|(_, named)| named.mirrored && circle(one, named.id));
                circles.extend(closed.map(|(slot, _)| (one.key, on, slot)));
            }
        }
        for (key, on, slot) in circles {
            if let Some(one) = self.find_mut(key) {
                match on.checked_sub(1) {
                    None => one.scene.forget_window(slot),
                    Some(at) => one.satellites[at].scene_mut().forget_window(slot),
                }
            }
        }
    }

    /// Takes what a person holds the window at hand by, if they do so through the window around it. It is held on with
    /// [`Self::hold_on`].
    pub(super) fn take_grip(&mut self) -> Option<Grip> {
        let (here, through) = (self.own.key, self.own.hand.through?);
        let (kind, ..) = self.own.pull.as_ref()?.held();
        let holds = |guest: &Guest| (guest.window, guest.kind) == (here, kind) && guest.is_down();
        let guests = &mut self.find_mut(through)?.guests;
        let at = guests.iter().position(holds)?;
        Some(Grip {
            guest: guests.swap_remove(at),
            through,
            pull: self.own.pull.take()?,
        })
    }

    /// The window at hand is held on where it is now, unless that is with another window than the one it is held through.
    pub(super) fn hold_on(&mut self, grip: Option<Grip>) {
        let Some(Grip {
            pull,
            through,
            guest,
        }) = grip
        else {
            return;
        };
        // Which window shows one that is inside is known once a scene does.
        let around = self.parent(&self.own);
        let nowhere = around.is_none() && self.own.stand.way() == Way::Inside;
        if around != Some(through) && !nowhere {
            return;
        }
        let Some(one) = self.find_mut(through) else {
            return;
        };
        one.guests.push(guest);
        self.own.pull = Some(pull);
        self.own.hand = guest.place.hand();
    }

    /// Whether the window called `key` is held through the one at hand.
    pub(super) fn is_held_from_here(&self, key: u32) -> bool {
        let one = self.find(key);
        one.is_some_and(|one| one.pull.is_some() && one.hand.through == Some(self.own.key))
    }

    /// A pointer that is in a window the scene at hand shows no more is in that window no more, unless it holds it.
    /// Where it is instead is for [`Self::settle_guests`].
    fn forget_guests(&mut self) {
        let here = (self.own.key, self.beside_key());
        for at in (0..self.own.guests.len()).rev() {
            let key = self.own.guests[at].window;
            let mut windows = self.own.scene.windows().iter();
            let shown =
                windows.any(|named| self.placed(here, named).is_some_and(|(one, _)| one == key));
            if !shown && !self.is_held_from_here(key) {
                if self.own.guests[at].is_down() {
                    self.own.guests.remove(at);
                }
                self.let_go_through(here.0, key);
            }
        }
    }

    /// A pointer at rest is in whatever is under it by now. The window it was in may have gone from there, and another
    /// one may have come: it is entered without a move, as a region of a scene is.
    fn settle_guests(&mut self) {
        if !self.own.holds_windows() {
            return;
        }
        let here = self.own.input.over;
        let here = here.filter(|(kind, _)| !self.is_down_here(*kind));
        let here = here.map(|(kind, point)| (kind, point, None));
        let mut astray = Vec::new();
        for at in 0..=self.own.guests.len() {
            let inside = at.checked_sub(1).map(|at| self.own.guests[at]);
            let rests = inside.map_or(here, |guest| {
                (!guest.is_down()).then_some((guest.kind, guest.point, Some(guest.window)))
            });
            if let Some((kind, point, window)) = rests {
                let under = self.pointed_at(kind, point).map(|(key, _)| key);
                if under.filter(|key| self.is_told(*key)) != window {
                    astray.push((kind, point));
                }
            }
        }
        for (kind, point) in astray {
            self.moves(kind, point);
        }
    }

    /// Whatever pointers of the window called `through` do in the one called `key` is over.
    fn let_go_through(&mut self, through: u32, key: u32) {
        self.within(key, |host| {
            if host.own.hand.through == Some(through) {
                host.reset_input();
                host.own.hand = Hand::default();
            }
        });
    }

    /// The window at hand is shown, or shown at another size than before.
    fn housed(&mut self) {
        self.own.repaint.fresh.set(false);
        self.sync_window();
        self.recall_keyboard();
        self.sync_inside();
    }

    /// What is inside the window at hand came to be seen with it, or went out of sight.
    pub(super) fn sync_inside(&mut self) {
        let here = self.own.key;
        for at in 0..self.others.len() {
            let one = &self.others[at];
            let stands = one.at().is_some_and(|at| at.window == here);
            if stands || self.own.mirrors(one.id) {
                self.within(one.key, |host| {
                    host.sync_window();
                    host.recall_keyboard();
                });
            }
        }
    }

    /// The window called `key` stands where it stood no more: nothing holds a pointer in it that came through there, but
    /// one that holds the window.
    fn unhoused(&mut self, key: u32) {
        let grip = self.within(key, |host| {
            let mut grip = None;
            if !host.own.hand.mirrored {
                grip = host.take_grip();
                host.reset_input();
            }
            host.sync_window();
            host.sync_inside();
            grip
        });
        for one in std::iter::once(&mut self.own).chain(&mut self.others) {
            one.guests
                .retain(|guest| guest.outlasts(key) || guest.place.mirrored);
        }
        self.within(key, |host| host.hold_on(grip.flatten()));
    }

    /// The window called `key` closes: what stood inside it stands nowhere, and what came through it is over.
    pub(super) fn rooms_close(&mut self, key: u32) {
        self.rooms_leave(|at| at.window == key);
        for at in 0..self.others.len() {
            self.let_go_through(key, self.others[at].key);
        }
        self.let_go_through(key, self.own.key);
        self.settle_keyboard();
    }

    /// The satellite called `key` of the window at hand goes, and what stood inside it stands nowhere. Returns whether
    /// anything did: whoever has the keyboard is to be found again then.
    pub(super) fn satellite_leaves(&mut self, key: u32) -> bool {
        let here = self.own.key;
        self.rooms_leave(|at| (at.window, at.satellite) == (here, Some(key)))
    }

    /// Nobody shows any more what stood in such places. Returns whether anything did.
    fn rooms_leave(&mut self, gone: impl Fn(&At) -> bool) -> bool {
        let mut any = false;
        for at in 0..self.others.len() {
            let one = &mut self.others[at];
            let key = one.key;
            if let Some(room) = &mut one.room
                && room.at.as_ref().is_some_and(&gone)
            {
                room.leave();
                room.place.turn(None);
                self.unhoused(key);
                any = true;
            }
        }
        any
    }

    /// The application named the window `id`, or named it elsewhere: scenes that already have a place for it are
    /// composed again, to have it there.
    pub(super) fn ask_who_shows(&self, id: T::Action) {
        let manual = self.manual.is_some();
        for one in self.all().filter(|one| one.names(Some(id))) {
            one.request_redraw(manual);
        }
    }

    /// What the state of the window at hand is where the system does not know all of it: what the window around it can,
    /// it can, and it is seen if any that shows it is.
    pub(super) fn in_its_place(&self, mut state: WindowState) -> WindowState {
        let here = self.own.key;
        state.active = self.is_active(here);
        let shows = |one: &Own<T::Action>| one.key != here && one.room.is_none();
        let mut around = None;
        if let Some(room) = &self.own.room {
            state.visible = false;
            around = room.at.and_then(|at| self.find(at.window)?.window);
        }
        self.any_around(here, |one| {
            if shows(one) {
                // One that has yet to say how it is hides nothing.
                state.visible |= one.window.is_none_or(|shown| shown.visible);
                around = around.or(one.window);
            }
            false
        });
        if self.own.room.is_some() {
            let around = around.unwrap_or_default();
            (state.windows, state.carry) = (around.windows, around.carry);
            state.carries_windows = around.carries_windows;
            state.around = around.around;
            state.outline = true;
        } else if self.manual.is_some()
            && let Some(parent) = self
                .parent(&self.own)
                .and_then(|key| self.find(key)?.window)
        {
            // Without a desktop, one that is attached is on the same one as what it is attached to.
            (state.windows, state.attached) = (parent.windows, parent.attached);
            (state.carry, state.carries_windows) = (parent.carry, parent.carries_windows);
            state.satellites = parent.satellites;
        }
        state
    }

    /// Whoever answers for the clipboard: of what is heard now that is whoever did it, and otherwise the one who has the
    /// window at hand.
    pub(super) fn aside(&self) -> Option<Rc<dyn clipboard::Aside>> {
        let of = self.hearing.unwrap_or_else(|| self.root(self.own.key));
        let outlet = self.find(of)?.outlet.as_ref()?;
        Some(outlet.aside(self.own.key))
    }

    // ---- Composing and painting

    /// Composes each window inside the scene at hand that changed, and what is inside those. One that several scenes
    /// show is composed by the first of them, and is the same in all.
    pub(super) fn compose_rooms(&mut self) {
        let here = (self.own.key, self.beside_key());
        let mut slot = 0;
        // What is composed may take a place away here.
        while let Some(named) = self.own.scene.windows().get(slot).copied() {
            if let Some(key) = self.named_there(here, &named).map(|one| one.key) {
                self.within(key, Self::compose_room);
            }
            slot += 1;
        }
        self.settle_guests();
    }

    /// Nobody sees the window at hand, so nothing moves in it, nor in those inside it: they are composed again once
    /// somebody does, here or elsewhere.
    pub(super) fn hold_still(&mut self) {
        self.own.due = None;
        for at in 0..self.showing.len() {
            let (key, _) = self.showing[at];
            if let Some(one) = self.find_mut(key).filter(|one| one.room.is_some())
                && one.due.take().is_some()
            {
                one.repaint.fresh.set(false);
            }
        }
    }

    /// A face can be found missing only once the letters are asked for: whoever asked is composed again when it may be
    /// there.
    pub(super) fn await_faces(&mut self) {
        for at in 0..=self.showing.len() {
            let key = match at.checked_sub(1) {
                None => self.own.key,
                Some(at) => self.showing[at].0,
            };
            let Some(one) = self.find_mut(key) else {
                continue;
            };
            if one.scene.fonts_pending() {
                let due = Self::frame_deadline(&one.scene);
                one.due = one.due.into_iter().chain(due).min();
            }
        }
    }

    fn compose_room(&mut self) {
        let here = self.own.key;
        if self.showing.iter().any(|(key, _)| *key == here) {
            return;
        }
        let slot = self.showing.len();
        self.showing.push((here, 0));
        // One that has a place of its own on the desktop or in an outlet is presented there by itself.
        let guest = self.own.room.is_some();
        if guest {
            self.own.repaint.pending.set(false);
            self.own.put_off = PutOff::Nothing;
        }
        let now = self.now();
        if self.own.due.is_some_and(|due| due <= now) || self.kept().is_none() {
            self.own.pending_scroll = PendingScroll::None;
            self.compose();
            // Where frames come on demand, one that has to be corrected is, once, before it is seen.
            if self.manual.is_some() && guest && self.own.repaint.pending.replace(false) {
                self.compose();
            }
            self.own.keyboard.written = written(&mut self.app, self.own.scene.ui_scale);
        }
        self.showing[slot].1 = self.own.edition;
        self.compose_rooms();
        // A face can be found missing only once the letters are asked for.
        if self.own.scene.fonts_pending() {
            self.request_redraw();
        }
    }

    /// Paints into the scene at hand what is inside it, until [`Scene::empty`].
    pub(super) fn fill(&mut self, describe: bool) {
        if self.own.scene.windows().is_empty() {
            return;
        }
        let here = (self.own.key, self.beside_key());
        fill(&mut self.own.scene, here, &mut self.others, describe);
    }

    /// The same for the satellite `at` of the window at hand, whose scene stands in for no other now.
    pub(super) fn fill_satellite(&mut self, at: usize) {
        let here = (self.own.key, Some(self.satellite_key(at)));
        let scene = self.satellite_scene_mut(at);
        if scene.windows().is_empty() {
            return;
        }
        let mut scene = std::mem::take(scene);
        fill(&mut scene, here, &mut self.others, false);
        *self.satellite_scene_mut(at) = scene;
    }

    /// Whether what a window showed with its last frame is not all of it any more what it is: it was composed since, or
    /// is to be. Only a window that is presented knows: one inside others is a part of those, and one that is only made
    /// ready, or that has no surface, shows nobody anything.
    pub(super) fn is_behind(&self, one: &Own<T::Action>, now: Instant) -> bool {
        let watched = one.outlet.as_ref().is_none_or(Through::is_watched);
        let presented = one.active.is_some() && !one.is_flat() || self.manual.is_some();
        if one.room.is_some() || !watched || !presented || !one.seen {
            return false;
        }
        let inside = |(key, edition): &(u32, u64)| {
            self.find(*key).is_none_or(|inner| {
                let stale = || {
                    !inner.repaint.fresh.get()
                        || inner.due.is_some_and(|due| due <= now)
                        || inner.scene.off_desktop != self.is_off_desktop(*key)
                };
                // One that never had a size is composed once it has one.
                let extent = self.extent_of(inner).filter(|(w, h, _)| *w > 0 && *h > 0);
                inner.edition != *edition || extent.is_some() && stale()
            })
        };
        one.shown != one.edition
            || one.scene.off_desktop != self.is_off_desktop(one.key)
            || one.shows.iter().any(inside)
    }

    /// Asks each window for a frame that shows others as they are no more.
    pub(super) fn ask_around(&mut self) {
        if self.others.is_empty() {
            return;
        }
        let (now, manual) = (self.now(), self.manual.is_some());
        for one in self.all().filter(|one| self.is_behind(one, now)) {
            one.request_show(manual);
        }
    }

    /// The part of the window at hand in the host's turn, for one inside another.
    pub(super) fn idle_room(&mut self) {
        let due = self.own.due.is_some_and(|due| due <= self.now());
        if self.poll_holds() || due {
            self.own.due = None;
            self.request_redraw();
        }
        self.poll_keyboard();
    }

    // ---- Pointers

    pub(super) fn guest(&self, kind: PointerKind) -> Option<Guest> {
        let mut guests = self.own.guests.iter();
        guests.find(|guest| guest.kind == kind).copied()
    }

    /// The window that a scene names in one of its places. `here` is whose scene it is: a window's or that of a
    /// satellite of it.
    fn named_there(
        &self,
        here: (u32, Option<u32>),
        named: &Inside<T::Action>,
    ) -> Option<&Own<T::Action>> {
        let there = |one: &&Own<T::Action>| named.mirrored || one.is_in(here.0, here.1);
        let mut all = self.all().filter(|one| one.id == Some(named.id));
        all.find(there)
    }

    /// The same, and where it is there: nowhere as long as it was never composed.
    fn placed(&self, here: (u32, Option<u32>), named: &Inside<T::Action>) -> Option<(u32, At)> {
        let one = self.named_there(here, named)?;
        let scene = self.scene_of(here.0, here.1)?;
        let (bounds, scale) = scene.window_place(named, &one.scene)?;
        let at = At {
            window: here.0,
            satellite: here.1,
            bounds,
            scale,
            reached: named.reached,
            mirrored: named.mirrored,
        };
        Some((one.key, at))
    }

    /// The same for the window at a point of that scene, if one is there.
    pub(super) fn placed_at(
        &self,
        here: (u32, Option<u32>),
        named: &Inside<T::Action>,
        (x, y): Point,
    ) -> Option<(u32, At)> {
        // A place can be larger than what is mirrored there.
        self.placed(here, named)
            .filter(|(_, at)| !at.mirrored || at.bounds.contains(x, y))
    }

    /// The window inside the scene at hand that is under a point of it for `kind`.
    fn room_under(&self, kind: PointerKind, (x, y): Point) -> Option<(u32, At)> {
        let named = self.own.scene.window_at(pointer(kind), x, y)?;
        self.placed_at((self.own.key, self.beside_key()), named, (x, y))
    }

    /// The one that `kind` is in there. An edge that sizes the window at hand is its frame, and lies above all that it
    /// shows.
    fn pointed_at(&mut self, kind: PointerKind, at: Point) -> Option<(u32, At)> {
        let under = self.room_under(kind, at)?;
        (!self.is_edge(at)).then_some(under)
    }

    /// Where a scene of the window called `around` shows `one` so that it can be reached: where it stands, if it does so
    /// there, and else where it is mirrored.
    pub(super) fn shown_reached(&self, around: u32, one: &Own<T::Action>) -> Option<At> {
        let stands = one.at().filter(|at| at.window == around && at.reached);
        stands.or_else(|| {
            let outer = self.find(around)?;
            let satellites = outer
                .satellites
                .iter()
                .map(|satellite| Some(satellite.key()));
            std::iter::once(None).chain(satellites).find_map(|on| {
                let mut windows = self.scene_of(around, on)?.windows().iter();
                let named = windows
                    .find(|named| named.mirrored && named.reached && Some(named.id) == one.id)?;
                Some(self.placed((around, on), named)?.1)
            })
        })
    }

    /// The window that the scene at hand shows as `stop` of the Tab key.
    pub(super) fn window_inside(&self, stop: T::Action) -> Option<u32> {
        let here = (self.own.key, self.beside_key());
        let named = self.own.scene.windows().iter();
        let mut named = named.filter(|named| named.reached && named.id == stop);
        named.find_map(|named| Some(self.placed(here, named)?.0))
    }

    /// Delivers what a pointer did in the scene at hand: to it, or to the window inside it that the pointer is in.
    pub(super) fn deliver(&mut self, event: Interaction<T::Action>) -> Result<(), String> {
        let (kind, step, point) = match &event {
            Interaction::Press(kind, point) => (*kind, Step::Down, *point),
            Interaction::Move(kind, point) => (*kind, Step::Moves, *point),
            Interaction::Release(kind, point) => (*kind, Step::Up, *point),
            Interaction::Leave(kind, point) => (*kind, Step::Leaves, point.unwrap_or_default()),
            _ => return self.dispatch(event),
        };
        self.guide(kind, step, point, |host, to| {
            host.dispatch(event.placed(to))
        })
        .unwrap_or(Ok(()))
    }

    /// Does `act` where the pointer `kind` is, which the system told of the window at hand: in that window, or in one
    /// inside it, which is at hand for it then and has the point in its own units. A pointer that is down belongs to the
    /// window it went down in. Going from one to another it leaves the first.
    ///
    /// `None` if nothing was done: the window is in another hand.
    pub(super) fn guide<R>(
        &mut self,
        kind: PointerKind,
        step: Step,
        point: Point,
        act: impl FnOnce(&mut Self, Point) -> R,
    ) -> Option<R> {
        self.guide_in(Hand::default(), kind, step, point, act)
    }

    /// Whether the window at hand is in this hand from now on: it is in no other that holds it.
    pub(super) fn comes_to(&mut self, hand: Hand) -> bool {
        if self.own.hand != hand {
            if self.own.is_held() {
                return false;
            }
            self.own.hand = hand;
        }
        true
    }

    fn guide_in<R>(
        &mut self,
        hand: Hand,
        kind: PointerKind,
        step: Step,
        point: Point,
        act: impl FnOnce(&mut Self, Point) -> R,
    ) -> Option<R> {
        // Where one leaves that others came after, nothing is over.
        if step == Step::Leaves && self.own.hand != hand || !self.comes_to(hand) {
            return None;
        }
        if !self.own.holds_windows() {
            if step == Step::Down {
                self.pressed_here(point);
            }
            return Some(act(self, point));
        }
        let known = self.guest(kind);
        let next = match known {
            Some(guest) if guest.down > 0 => Some((guest.window, guest.place)),
            Some(guest) if step == Step::Leaves => Some((guest.window, guest.place)),
            _ if step == Step::Leaves || self.is_down_here(kind) => None,
            _ => self.pointed_at(kind, point),
        };
        if let Some(guest) = known.filter(|guest| next.is_none_or(|(key, _)| key != guest.window)) {
            self.own.guests.retain(|one| one.kind != kind);
            self.within(guest.window, |host| {
                host.pointer_goes(guest.place.hand(), kind);
            });
        }
        let back = self.own.key;
        let Some((key, place)) = next.filter(|(key, _)| self.is_told(*key)) else {
            self.own.guests.retain(|one| one.kind != kind);
            if step == Step::Down {
                self.pressed_here(point);
            }
            return Some(act(self, point));
        };
        let new = known.is_none_or(|guest| guest.window != key);
        if new && !matches!(kind, PointerKind::Touch(_)) {
            // It is over nothing of the scene around it any more.
            self.leave_here(kind);
        }
        let down = known.filter(|_| !new).map_or(0, |guest| guest.down);
        let down = match step {
            Step::Down => down + 1,
            Step::Up => down.saturating_sub(1),
            Step::Moves | Step::Leaves => down,
        };
        self.own.guests.retain(|one| one.kind != kind);
        let lifted = step == Step::Up && down == 0 && matches!(kind, PointerKind::Touch(_));
        if step != Step::Leaves && !lifted {
            self.own.guests.push(Guest {
                kind,
                window: key,
                place,
                down,
                point,
            });
        }
        let modifiers = self.own.input.modifiers;
        self.bring(key);
        if self.own.focused == Some(true) {
            self.holds(modifiers);
        } else {
            self.own.input.modifiers = modifiers;
        }
        let (x, y) = place.inward(point);
        let zoom = self.own.scene.ui_scale;
        let result = self.guide_in(place.hand(), kind, step, (x / zoom, y / zoom), act);
        self.bring(back);
        // Let go over something else, the pointer is over that now.
        if step == Step::Up && down == 0 && !lifted {
            let under = self.pointed_at(kind, point);
            if under.is_none_or(|(under, _)| under != key) {
                self.moves(kind, point);
            } else if let Some((_, place)) = under
                && let Some(guest) = self.own.guests.iter_mut().find(|one| one.kind == kind)
            {
                guest.place = place;
            }
        }
        result
    }

    /// Whether something is still said of the window called `key`.
    pub(super) fn is_told(&self, key: u32) -> bool {
        self.find(key).is_some_and(|one| !self.is_leaving(one))
    }

    /// Whether `kind` went down in the scene at hand and is down still.
    pub(super) fn is_down_here(&self, kind: PointerKind) -> bool {
        let touched = match kind {
            PointerKind::Touch(id) => self.touch_place(id).is_some(),
            _ => false,
        };
        let pulled = self
            .own
            .pull
            .as_ref()
            .is_some_and(|pull| pull.held().0 == kind);
        touched || pulled || self.pointer_owner() == Some(kind)
    }

    /// Reports a pointer over whatever there is at a point of the scene at hand.
    fn moves(&mut self, kind: PointerKind, point: Point) {
        self.guide_in(self.own.hand, kind, Step::Moves, point, |host, point| {
            // A frame that fails says so when it is drawn next.
            let _ = host.dispatch(Interaction::Move(kind, point));
        });
    }

    /// The pointer went out of the window at hand, which it was in by this hand, and out of what is inside it.
    fn pointer_goes(&mut self, hand: Hand, kind: PointerKind) {
        self.guide_in(hand, kind, Step::Leaves, (0., 0.), |host, _| {
            host.leave_here(kind)
        });
    }

    fn leave_here(&mut self, kind: PointerKind) {
        let _ = self.dispatch(Interaction::Leave(kind, None));
    }

    /// The window at hand lost its input: what is inside it loses what came to it through there.
    pub(super) fn release_rooms(&mut self) {
        self.own.guests.clear();
        let here = self.own.key;
        for at in 0..self.others.len() {
            let one = &self.others[at];
            let stands = one.at().is_some_and(|at| at.window == here);
            if one.hand.through.map_or(stands, |through| through == here) {
                self.within(one.key, Self::reset_input);
            }
        }
    }

    /// The shape the pointer has over the window at hand, or over what is inside it.
    pub(super) fn cursor_within(&mut self) -> Cursor {
        // Of a mouse and a pen it is that of the one that moved last, in here or in there.
        let hovers = |guest: &&Guest| !matches!(guest.kind, PointerKind::Touch(_));
        let last = self.own.guests.iter().rev().find(hovers).copied();
        let Some(guest) = last.filter(|_| self.own.input.over.is_none()) else {
            return self.cursor();
        };
        let shape = self.within(guest.window, |host| {
            // Where another pointer came after this one, it is that one's.
            (host.own.hand == guest.place.hand()).then(|| host.cursor_within())
        });
        shape.flatten().unwrap_or_default()
    }

    // ---- For whoever looks at all of it from outside

    /// The windows inside the scene at a place that can be reached there, the topmost first, each with where it is.
    fn shown_in(&self, spot: Spot) -> impl Iterator<Item = (&Own<T::Action>, At)> {
        let here = (spot.window, spot.satellite);
        let scene = self.scene_of(here.0, here.1);
        let named = scene
            .into_iter()
            .flat_map(|scene| scene.windows().iter().rev());
        named
            .filter(|named| named.reached)
            .filter_map(move |named| {
                let (key, at) = self.placed(here, named)?;
                Some((self.find(key)?, at))
            })
    }

    /// The topmost region that is described there as `wanted`, in what is inside it before what is around that. Its
    /// bounds are in the units of the scene that was asked.
    pub(super) fn find_described(
        &self,
        spot: Spot,
        wanted: Wanted<T::Action>,
    ) -> Option<Described<T::Action>> {
        let inside = self.shown_in(spot).find_map(|(one, at)| {
            let inner = Spot {
                window: one.key,
                satellite: None,
                point: spot.point,
            };
            let mut found = self.find_described(inner, wanted)?;
            let (r, zoom) = (found.bounds, one.scene.ui_scale);
            found.bounds = at.outward(Rect::new(r.x * zoom, r.y * zoom, r.w * zoom, r.h * zoom));
            Some(found)
        });
        inside.or_else(|| {
            let scene = self.scene_of(spot.window, spot.satellite)?;
            let mut regions = scene.described().iter().rev();
            regions
                .find(|region| !region.blocked && wanted(scene, region))
                .copied()
        })
    }

    /// The target a press at a point would meet, in the innermost window there.
    pub(super) fn target_at(&self, spot: Spot) -> Option<T::Action> {
        let (x, y) = spot.point;
        let scene = self.scene_of(spot.window, spot.satellite)?;
        let Some(named) = scene.window_at(Pointer::Mouse, x, y) else {
            return scene.target(x, y);
        };
        let (key, at) = self.placed_at((spot.window, spot.satellite), named, spot.point)?;
        self.target_at(self.inner_spot(key, &at, spot.point))
    }

    /// The window that a pointer is in at a point of the one called `key`, inside that one, and the point in its units.
    pub(super) fn window_inside_at(
        &self,
        key: u32,
        pointer: Pointer,
        point: Point,
    ) -> Option<Spot> {
        let scene = self.scene_of(key, None)?;
        let named = scene.window_at(pointer, point.0, point.1)?;
        let (inner, at) = self.placed_at((key, None), named, point)?;
        Some(self.inner_spot(inner, &at, point))
    }

    /// The point `at` a place that shows the window called `key`, as a point of that one.
    pub(super) fn inner_spot(&self, key: u32, at: &At, point: Point) -> Spot {
        let zoom = self.find(key).map_or(1., |one| one.scene.ui_scale);
        let (x, y) = at.inward(point);
        Spot {
            window: key,
            satellite: None,
            point: (x / zoom, y / zoom),
        }
    }

    /// Whether a region that takes every button holds the mouse, in the window at hand or in one inside it.
    pub(super) fn holds_buttons(&self) -> bool {
        let here = self.own.key;
        let mut all = self.all().filter(|one| one.buttons.owner().is_some());
        all.any(|one| self.any_around(one.key, |around| around.key == here))
    }

    /// Offers every hold whose time has come in what the window at hand shows, where nothing else does.
    pub(super) fn poll_rooms(&mut self) {
        for at in 0..self.own.shows.len() {
            let Some(&(key, _)) = self.own.shows.get(at) else {
                break;
            };
            if self.find(key).is_some_and(|one| one.room.is_some()) {
                self.within(key, Self::idle_room);
            }
        }
    }

    /// Composes what is inside the satellites of the window at hand.
    pub(super) fn compose_satellite_rooms(&mut self) {
        for at in 0..self.own.satellites.len() {
            self.beside(at, Self::compose_rooms);
        }
    }

    // ---- Files

    /// Offers files held at a point of the window at hand to the window inside it that is there, or to the one inside the
    /// satellite that covers it there. Returns whether that one would take them; one they were over before is told that
    /// they left.
    pub(super) fn files_inside(&mut self, at: Option<Point>) -> bool {
        let under = at.and_then(|point| match self.satellite_at(point) {
            Some(on) => self.beside(on, |host| host.room_under(PointerKind::Mouse, point)),
            None => self.room_under(PointerKind::Mouse, point),
        });
        let last = std::mem::replace(&mut self.own.files_in, under);
        if let Some((last, _)) = last.filter(|(last, _)| under.is_none_or(|(key, _)| key != *last))
        {
            self.within(last, |host| host.files_hover(None));
        }
        let (Some((key, place)), Some(point)) = (under, at) else {
            return false;
        };
        let point = self.inner_spot(key, &place, point).point;
        self.within(key, |host| host.files_hover(Some(point)))
            .unwrap_or(false)
    }

    /// Hands dropped files to the window inside that said it would take them. Returns whether one did.
    pub(super) fn files_dropped_inside(&mut self, paths: &[PathBuf], point: Point) -> bool {
        let Some((key, place)) = self.own.files_in.take() else {
            return false;
        };
        if !self.wants_files(key) {
            self.within(key, |host| host.files_hover(None));
            return false;
        }
        let point = self.inner_spot(key, &place, point).point;
        self.within(key, |host| host.files_drop(paths, point))
            .is_some()
    }

    /// Whether files held over the window called `key` would be taken, by it or by one inside it.
    fn wants_files(&self, key: u32) -> bool {
        self.find(key).is_some_and(|one| {
            one.files_wanted || (one.files_in).is_some_and(|(inner, _)| self.wants_files(inner))
        })
    }

    // ---- The wheel

    /// The wheel turned over a point of the scene at hand, where the mouse is from now on.
    pub(super) fn wheel_from(&mut self, point: Point, delta: Wheel) -> bool {
        if self.pointed_at(PointerKind::Mouse, point).is_none() {
            self.own.input.place(PointerKind::Mouse, point);
        }
        self.wheel_over(point, delta)
    }

    /// Scrolls what is under a point as a key would.
    pub(super) fn scroll_over(&mut self, point: Point, delta: Scroll) -> bool {
        self.offer_wheel(Hand::default(), point, &|host, point| {
            let target = host.own.scene.scroll_target(point.0, point.1);
            target.is_some_and(|target| {
                let _ = host.dispatch(Interaction::Command(Command::Scroll(target, delta)));
                true
            })
        })
    }

    /// The wheel turned over a point of the scene at hand. A window inside that is there is offered it first, and what
    /// it has no use for is this scene's.
    pub(super) fn wheel_over(&mut self, point: Point, delta: Wheel) -> bool {
        self.offer_wheel(Hand::default(), point, &|host, point| {
            host.wheel_here(point, delta)
        })
    }

    fn offer_wheel(
        &mut self,
        hand: Hand,
        point: Point,
        turn: &dyn Fn(&mut Self, Point) -> bool,
    ) -> bool {
        // In another hand that holds it, nothing turns.
        if self.own.hand != hand && self.own.is_held() {
            return true;
        }
        self.sync_targets();
        let here = (self.own.key, self.beside_key());
        let named = self.own.scene.window_wheeled_at(point.0, point.1);
        let inner = named.and_then(|named| self.placed_at(here, named, point));
        if let Some((key, place)) = inner {
            let point = self.inner_spot(key, &place, point).point;
            let turned = self.within(key, |host| host.offer_wheel(place.hand(), point, turn));
            if turned == Some(true) {
                return true;
            }
        }
        let turned = turn(self, point);
        // One that is a part of others has no frame of its own that would follow the wheel.
        if turned && self.own.room.is_some() {
            self.request_redraw();
        }
        turned
    }
}
