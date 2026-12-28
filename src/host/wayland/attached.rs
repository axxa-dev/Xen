//! Attached windows on Wayland (D-0056), each with a surface of the run's renderer.
//!
//! One is a part of its parent where it can be, and has frames of its own then and may have parts itself (`part.rs`).
//! Elsewhere it is a popup that takes no grab. The compositor places it from the corner of its parent. When a new place
//! may be asked for is as for a satellite (`satellites.rs`), and it is taken with the commit after the compositor agreed:
//! with the frame of the new size, or at once where the size stays.
//!
//! A pointer that is down in a window which moves under it has to be measured from where that window was, and what the
//! compositor says of the pointer is measured from where the window is to it as it says so. Most have it in its new place
//! once they read the commit, and Mutter once it has drawn the next frame. The corner is counted as changed when the
//! answer comes to a question that was asked at that point. A mouse is not measured at all in between (`seat.rs`).
use super::{Key, Native, Role, Services, State, part::Part, satellites, seat::Stands};
use crate::host::port::{self, Place};
use std::sync::{Arc, Mutex, MutexGuard};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle,
    protocol::{
        wl_callback::{self, WlCallback},
        wl_display::WlDisplay,
        wl_surface::WlSurface,
    },
};
use wayland_protocols::xdg::shell::client::{
    xdg_popup::{self, XdgPopup},
    xdg_surface::XdgSurface,
    xdg_wm_base::XdgWmBase,
};

/// What makes a window one that is attached to another.
#[derive(Debug)]
pub(super) struct Attached {
    stand: Mutex<Stand>,
    // It goes after this one, whoever keeps this one.
    parent: Arc<Native>,
}

#[derive(Debug)]
struct Stand {
    form: Form,
    /// Where the host wants it.
    place: Place,
    /// Its corner from the corner of its parent's content, as the compositor has it.
    corner: (i32, i32),
    /// The corner it has once the commit is made that says so.
    next: Option<(i32, i32)>,
    /// How many places it was given that no frame has shown yet, as far as the compositor said.
    flies: u32,
}

/// What an attached window is to the compositor.
#[derive(Debug)]
enum Form {
    Part {
        part: Part,
        sight: Sight,
    },
    Popup {
        wm: XdgWmBase,
        /// `None` until its parent is shown and it touches that one.
        popup: Option<Popup>,
    },
}

/// Whether a person sees a part whose new place waits for its next frame. No compositor says that it is time for one
/// to a part that is past the edge of the screen, and there it would wait for ever.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Sight {
    #[default]
    Unasked,
    /// The compositor was asked to say when it shows a frame of the window it is of.
    Asked,
    /// It did, and said nothing of the part.
    None,
}

/// Asks the compositor to say when it shows a frame of the window this one is a part of.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shows(u32);

#[derive(Debug)]
struct Popup {
    popup: XdgPopup,
    xdg: XdgSurface,
    /// Where the compositor was last asked to put it, and the height of the title bar this host painted above the
    /// parent's content then.
    asked: (Place, u32),
    /// It has not answered yet.
    waiting: bool,
}

/// Asks the compositor to say when the window has this corner to it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Took {
    window: u32,
    corner: (i32, i32),
    /// Asked for when it was drawn there, and not for when that was read.
    drawn: bool,
}

/// What the next commit of a surface says of the places of windows: of its own, or of those of its parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Places {
    #[default]
    Same,
    /// Another one.
    Told,
    /// That was committed, and the compositor has not been asked whether it read it.
    Committed,
}

impl Attached {
    pub(super) fn new(
        services: &Services,
        surface: &WlSurface,
        parent: Arc<Native>,
        place: Place,
    ) -> Self {
        let parts = services.subcompositor.as_ref();
        let form = match parts.filter(|_| services.parts.attaches(&parent)) {
            Some(parts) => Form::Part {
                part: Part::new(parts, surface, &parent),
                sight: Sight::default(),
            },
            None => Form::Popup {
                wm: services.wm.clone(),
                popup: None,
            },
        };
        Self {
            stand: Mutex::new(Stand {
                form,
                place,
                corner: (place.x, place.y),
                next: None,
                flies: 0,
            }),
            parent,
        }
    }

    fn stand(&self) -> MutexGuard<'_, Stand> {
        self.stand
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Whether the compositor knows it as a part of its parent.
    pub(super) fn is_part(&self) -> bool {
        matches!(self.stand().form, Form::Part { .. })
    }

    /// Asks whether a person sees the part `window`, if its place still waits for its next frame.
    fn ask_sight(&self, window: &Native) {
        let mut stand = self.stand();
        let corner = (stand.place.x, stand.place.y);
        if let Form::Part { part, sight } = &mut stand.form
            && !part.is_at(corner)
            && *sight == Sight::Unasked
        {
            *sight = Sight::Asked;
            (self.parent.wl()).frame(&window.queue, Shows(window.key));
            self.parent.shared().places = Places::Told;
        }
    }

    /// Takes away what makes it a window, before its surface goes.
    pub(super) fn close(&self) {
        match &mut self.stand().form {
            Form::Part { part, .. } => part.destroy(),
            Form::Popup { popup, .. } => {
                if let Some(popup) = popup.take() {
                    popup.popup.destroy();
                    popup.xdg.destroy();
                }
            }
        }
    }
}

impl Sight {
    /// Whether nobody sees it. That is told once.
    fn take_none(&mut self) -> bool {
        let none = *self == Self::None;
        if none {
            *self = Self::Unasked;
        }
        none
    }
}

impl Stand {
    /// The window called `window` has this corner with the next commit of `surface`.
    fn goes(
        &mut self,
        window: u32,
        corner: (i32, i32),
        surface: &WlSurface,
        queue: &QueueHandle<State>,
    ) {
        self.next = Some(corner);
        self.flies += 1;
        let took = Took {
            window,
            corner,
            drawn: true,
        };
        surface.frame(queue, took);
    }
}

impl Native {
    pub(super) fn attached(&self) -> Option<&Attached> {
        match &self.role {
            Role::Attached(attached) => Some(attached),
            Role::Alone { .. } => None,
        }
    }

    /// The window it is attached to.
    pub(super) fn parent(&self) -> Option<&Arc<Native>> {
        self.attached().map(|attached| &attached.parent)
    }

    /// The window it is a part of, to the compositor.
    pub(super) fn whole(&self) -> Option<&Arc<Native>> {
        (self.attached())
            .filter(|attached| attached.is_part())
            .map(|attached| &attached.parent)
    }

    /// The window, the one it is attached to, and so on, to the one that stands alone.
    pub(super) fn line(&self) -> impl Iterator<Item = &Native> {
        std::iter::successors(Some(self), |one| one.parent().map(|parent| &**parent))
    }

    /// Where the corner of its content is from the one of the window it is attached to, as the compositor has it.
    pub(super) fn corner(&self) -> (f64, f64) {
        self.attached().map_or((0., 0.), |attached| {
            let (x, y) = attached.stand().corner;
            (x.into(), y.into())
        })
    }

    /// What the compositor knows as the window, this one or the one it is a part of, and where the corner of its content
    /// is from the one of that.
    pub(super) fn known(&self) -> (&Native, (f64, f64)) {
        let (mut one, mut from) = (self, (0., 0.));
        while let Some(whole) = one.whole() {
            let (x, y) = one.corner();
            (one, from) = (whole, (from.0 + x, from.1 + y));
        }
        (one, from)
    }

    /// What a popup of the window is made against, once there is this one, and where the corner of the window's content
    /// is from the one a popup is placed from: that of what the shell counts as the window, which a title bar painted by
    /// the host is part of.
    pub(super) fn shell(&self) -> Option<(XdgSurface, (i32, i32))> {
        let mut from = (0, 0);
        let mut one = self;
        loop {
            let attached = match &one.role {
                Role::Alone { xdg, .. } => {
                    from.1 += one.shared().bar as i32;
                    return Some((xdg.clone(), from));
                }
                Role::Attached(attached) => attached,
            };
            let stand = attached.stand();
            if let Form::Popup { popup, .. } = &stand.form {
                return popup.as_ref().map(|popup| (popup.xdg.clone(), from));
            }
            from = (from.0 + stand.place.x, from.1 + stand.place.y);
            one = &attached.parent;
        }
    }

    /// How the window stands, to a pointer in it.
    pub(super) fn stands(&self) -> Stands {
        let (width, height) = self.shared().contents();
        let mut stands = Stands {
            scale: self.scale(),
            base: self.key,
            size: (width.into(), height.into()),
            ..Stands::default()
        };
        for one in self.line() {
            stands.base = one.key;
            let Some(attached) = one.attached() else {
                continue;
            };
            let stand = attached.stand();
            let add = |to: &mut (f64, f64), (x, y): (i32, i32)| {
                *to = (to.0 + f64::from(x), to.1 + f64::from(y));
            };
            add(&mut stands.corner, stand.corner);
            add(&mut stands.goes, (stand.place.x, stand.place.y));
            stands.flies |= stand.flies > 0;
        }
        stands
    }

    /// Has the window stand there from now on. Returns false where the compositor cannot move it: then it has to be
    /// made again.
    pub(super) fn stand(&self, place: Place) -> bool {
        let Some(attached) = self.attached() else {
            return true;
        };
        {
            let mut stand = attached.stand();
            stand.place = place;
            if let Form::Popup { wm, popup: Some(_) } = &stand.form
                && wm.version() < satellites::REPOSITION
            {
                return false;
            }
        }
        self.settle_stand();
        true
    }

    /// Asks the compositor for what an attached window still needs of it: a popup, or a new place. Called when the
    /// host names a place, when the compositor shows a frame of the parent, and when it answers.
    pub(super) fn settle_stand(&self) {
        let Some(attached) = self.attached() else {
            return;
        };
        if attached.is_part() {
            // A frame that is about to come brings the place along: it may be the one of another size.
            let (bare, waits) = {
                let shared = self.shared();
                let fits = shared.contents() == shared.size && shared.owed.is_none();
                (fits, shared.frame)
            };
            if bare {
                self.move_part();
            } else if waits {
                attached.ask_sight(self);
            }
            return;
        }
        let Some((shell, _)) = attached.parent.shell() else {
            return;
        };
        let (shows, size, bar) = {
            let shared = attached.parent.shared();
            (shared.shows, shared.size, shared.bar)
        };
        let mut stand = attached.stand();
        let (place, next) = (stand.place, (stand.place, bar));
        // A popup needs a parent that is shown, and touches it now and with the size it has next.
        if shows == (0, 0) || !place.touches(shows) || !place.touches(size) {
            return;
        }
        let Form::Popup { wm, popup } = &mut stand.form else {
            return;
        };
        let (queue, name) = (&self.queue, Key(self.key));
        let positioner = || satellites::positioner(wm, queue, place, (0, bar as i32));
        match popup {
            Some(popup) if popup.waiting || popup.asked == next => {}
            Some(popup) => {
                if wm.version() >= satellites::REPOSITION {
                    let positioner = positioner();
                    popup.popup.reposition(&positioner, 0);
                    positioner.destroy();
                    popup.asked = next;
                    popup.waiting = true;
                }
            }
            none => {
                let xdg = wm.get_xdg_surface(self.wl(), queue, name);
                let positioner = positioner();
                let popup = xdg.get_popup(Some(&shell), &positioner, queue, name);
                positioner.destroy();
                // The first commit carries no buffer: it asks the compositor for the first configure.
                self.wl().commit();
                *none = Some(Popup {
                    popup,
                    xdg,
                    asked: next,
                    waiting: true,
                });
                stand.corner = (place.x, place.y);
            }
        }
    }

    /// Has a part stand where it is to with what it shows.
    fn move_part(&self) {
        if self.tell_place(false) {
            // Smithay, which niri is made with, takes the place from the part itself.
            self.wl().commit();
        }
    }

    /// The compositor says that it is time for the next frame: somebody sees it.
    pub(super) fn is_seen(&self) {
        if let Some(attached) = self.attached()
            && let Form::Part { sight, .. } = &mut attached.stand().form
            && *sight == Sight::None
        {
            *sight = Sight::Unasked;
        }
    }

    /// Tells the compositor where a part stands with the next commit of the window it is of. `held` is whether its own
    /// next commit is shown with that one and not before. Returns whether that is somewhere else.
    pub(super) fn tell_place(&self, held: bool) -> bool {
        let Some(attached) = self.attached() else {
            return false;
        };
        let mut stand = attached.stand();
        let corner = (stand.place.x, stand.place.y);
        let Form::Part { part, .. } = &mut stand.form else {
            return false;
        };
        if part.is_at(corner) {
            return false;
        }
        if held {
            part.hold();
        }
        part.tell(corner);
        stand.goes(self.key, corner, attached.parent.wl(), &self.queue);
        attached.parent.shared().places = Places::Told;
        true
    }

    /// The compositor agreed to where it was asked to put a popup. It is there with the next commit.
    pub(super) fn agreed(&self) {
        let Some(attached) = self.attached() else {
            return;
        };
        let mut stand = attached.stand();
        let Form::Popup {
            popup: Some(popup), ..
        } = &mut stand.form
        else {
            return;
        };
        popup.waiting = false;
        let (Place { x, y, .. }, _) = popup.asked;
        stand.goes(self.key, (x, y), self.wl(), &self.queue);
        self.shared().places = Places::Told;
    }

    /// Whether what it shows waits for the next commit of the window it is a part of.
    fn is_held(&self) -> bool {
        self.attached().is_some_and(|attached| {
            let form = &attached.stand().form;
            matches!(form, Form::Part { part, .. } if part.is_held())
        })
    }

    /// The commit was made that says where it stands. `by_frame` is whether the compositor has it there once it has
    /// drawn that, and not as soon as it read it.
    fn took(&self, display: &WlDisplay, by_frame: bool) {
        let Some(attached) = self.attached() else {
            return;
        };
        let mut stand = attached.stand();
        let Some(corner) = stand.next.take() else {
            return;
        };
        if let Form::Part { part, .. } = &mut stand.form {
            part.release();
        }
        if !by_frame {
            let (window, drawn) = (self.key, false);
            display.sync(
                &self.queue,
                Took {
                    window,
                    corner,
                    drawn,
                },
            );
        }
    }
}

impl State {
    /// Has what is attached to the window `key` opened again if that stands otherwise now, and it is no part of that for
    /// it, or could be one.
    pub(super) fn settle_forms(&mut self, key: u32) {
        let parts = self.services.parts;
        for own in &mut self.windows {
            let outdated = own.window.attached().is_some_and(|attached| {
                let parent = &attached.parent;
                parent.key == key && attached.is_part() != parts.attaches(parent)
            });
            if outdated {
                own.report(&mut self.reports, port::Event::Reopened);
            }
        }
    }

    /// Makes the commits that say where windows stand from now on, where no frame is about to say it.
    pub(super) fn commit_places(&self) {
        for own in &self.windows {
            let attached = own.window.attached();
            let hidden = attached.is_some_and(|attached| match &mut attached.stand().form {
                Form::Part { sight, .. } => sight.take_none(),
                Form::Popup { .. } => false,
            });
            if hidden {
                own.window.move_part();
            }
        }
        for own in &self.windows {
            let mut shared = own.window.shared();
            let shown = shared.contents() != (0, 0);
            let bare = shared.places == Places::Told && shown && shared.owed.is_none();
            if bare {
                shared.places = Places::Committed;
                drop(shared);
                own.window.wl().commit();
            }
        }
        self.ask_places();
    }

    /// Asks the compositor to say when it has read the commits that said where windows stand. The one of a window that
    /// is held back itself does nothing before the window it is a part of is committed, which comes before it here. Made
    /// with wlroots, a compositor would never show what is a part of that one if it were let go of sooner.
    pub(super) fn ask_places(&self) {
        for own in &self.windows {
            let window = &own.window;
            if window.is_held() {
                continue;
            }
            let committed = {
                let mut shared = window.shared();
                let committed = shared.places == Places::Committed;
                if committed {
                    shared.places = Places::Same;
                }
                committed
            };
            if !committed {
                continue;
            }
            for one in self.windows.iter().map(|own| &own.window) {
                let says = one.whole().unwrap_or(one);
                if says.key == window.key {
                    one.took(&self.services.display, self.services.by_frame);
                }
            }
            if let Some(satellites) = &window.satellites {
                satellites.took(&self.services.display, &window.queue);
            }
        }
    }
}

impl Dispatch<XdgPopup, Key> for State {
    fn event(
        state: &mut Self,
        _: &XdgPopup,
        event: xdg_popup::Event,
        key: &Key,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some((own, _, reports)) = state.window(key.0) else {
            return;
        };
        match event {
            xdg_popup::Event::Configure { width, height, .. } => {
                own.pending.size =
                    (width > 0 && height > 0).then_some((width as u32, height as u32));
            }
            xdg_popup::Event::PopupDone => own.report(reports, port::Event::Dismissed),
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, Took> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        took: &Took,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let by_frame = state.services.by_frame;
        if let wl_callback::Event::Done { .. } = event
            && let Some((own, ..)) = state.window(took.window)
            && let Some(attached) = own.window.attached()
        {
            let mut stand = attached.stand();
            if took.drawn {
                stand.flies = stand.flies.saturating_sub(1);
            }
            if took.drawn == by_frame {
                stand.corner = took.corner;
            }
        }
    }
}

impl Dispatch<WlCallback, Shows> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        Shows(key): &Shows,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event
            && let Some((own, ..)) = state.window(*key)
        {
            // What it says of the part itself may be next: that is seen once all of it was read.
            let waits = own.window.shared().frame;
            if let Some(attached) = own.window.attached()
                && let Form::Part { sight, .. } = &mut attached.stand().form
            {
                *sight = if waits { Sight::None } else { Sight::Unasked };
            }
        }
    }
}
