//! Satellites on Wayland (D-0044): each a popup of the window that takes no grab.
//!
//! The compositor places a popup relative to the window and moves the two together. It answers each new place with a
//! configure, and the place is taken with the commit after it; what a satellite shows for a new size waits for that
//! commit too, so that the size and the place change at once.
//!
//! A popup has to touch its window whenever something is said of it, or the compositor dismisses it. The window and
//! its popups change in steps of their own, so a new place is asked for only when it touches both the window the
//! compositor shows and the one the host has: before the frame that makes the window smaller, and after the one that
//! makes it larger is shown. One place is asked for at a time.
use super::{Native, Services, State, pictures::Pictures};
use crate::host::port::Place;
use std::sync::{Arc, Mutex, MutexGuard};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop,
    protocol::{
        wl_callback::{self, WlCallback},
        wl_compositor::WlCompositor,
        wl_shm::WlShm,
        wl_surface::WlSurface,
    },
};
use wayland_protocols::{
    wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
    xdg::shell::client::{
        xdg_popup::{self, XdgPopup},
        xdg_positioner::{Anchor, Gravity, XdgPositioner},
        xdg_surface::{self, XdgSurface},
        xdg_wm_base::XdgWmBase,
    },
};

/// The first version of the shell that moves a popup already shown.
const REPOSITION: u32 = 3;
/// How often a satellite the compositor dismissed is opened again where it stands. A compositor that will not have it
/// there is not asked for ever.
const REOPENINGS: u32 = 3;

/// The compositor's part in satellites, and the ones shown.
#[derive(Debug)]
pub(super) struct Satellites {
    /// The window they stand against.
    window: u32,
    compositor: WlCompositor,
    wm: XdgWmBase,
    shm: WlShm,
    /// Present where the window itself is scaled through a viewport.
    viewporter: Option<WpViewporter>,
    shown: Mutex<Vec<Shown>>,
}

/// Names a satellite in the events of its objects, and the window it stands against.
#[derive(Clone, Copy, Debug)]
pub(super) struct Of {
    window: u32,
    key: u32,
}

#[derive(Debug)]
struct Shown {
    window: u32,
    /// Where the host wants it.
    place: Place,
    /// What makes it a window. `None` until it is first shown, and after the compositor dismissed it.
    role: Option<Role>,
    pictures: Pictures,
    /// How often the compositor dismissed it at this place.
    dismissed: u32,
}

#[derive(Debug)]
struct Role {
    popup: Arc<Popup>,
    /// Where the compositor was last asked to put it.
    asked: Place,
    /// Its corner as the compositor has it: of the last place it agreed to and was told is taken.
    corner: (i32, i32),
    /// It has not answered yet: nothing is shown before it does.
    waiting: bool,
    /// A picture was committed and the compositor has not said it is time for the next.
    paced: bool,
}

impl Drop for Role {
    /// A drag that began in it holds it as well: some compositors end a drag with the surface it began on, so that one
    /// is only taken from sight until the drag is over.
    fn drop(&mut self) {
        if Arc::strong_count(&self.popup) > 1 {
            self.popup.surface.attach(None, 0, 0);
            self.popup.surface.commit();
        }
    }
}

/// What makes a satellite a window of the system's.
#[derive(Debug)]
pub(super) struct Popup {
    pub(super) surface: WlSurface,
    xdg: XdgSurface,
    popup: XdgPopup,
    viewport: Option<WpViewport>,
}

impl Drop for Popup {
    fn drop(&mut self) {
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
        self.popup.destroy();
        self.xdg.destroy();
        self.surface.destroy();
    }
}

impl Satellites {
    /// What the satellites of `window` need of the compositor, or `None` where it has not all of it. `scaled` is whether
    /// the window is presented through a viewport.
    pub(super) fn new(services: &Services, window: u32, scaled: bool) -> Option<Self> {
        Some(Self {
            window,
            compositor: services.compositor.clone(),
            wm: services.wm.clone(),
            shm: services.shm.clone()?,
            viewporter: services.viewporter.clone().filter(|_| scaled),
            shown: Mutex::default(),
        })
    }

    fn shown(&self) -> MutexGuard<'_, Vec<Shown>> {
        self.shown
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Closes every one, before the window they are popups of.
    pub(super) fn close(&self) {
        self.shown().clear();
    }

    /// Whether there is any.
    pub(super) fn any(&self) -> bool {
        !self.shown().is_empty()
    }

    /// The corner of the satellite `key` from the corner of the window's content, as the compositor has it.
    pub(super) fn corner(&self, key: u32) -> (f64, f64) {
        self.shown()
            .iter()
            .find(|one| one.place.key == key)
            .and_then(|one| one.role.as_ref())
            .map_or((0., 0.), |role| {
                (f64::from(role.corner.0), f64::from(role.corner.1))
            })
    }

    /// The satellite `surface` is of, if it is of one.
    pub(super) fn of(&self, surface: &WlSurface) -> Option<u32> {
        self.shown()
            .iter()
            .find(|one| {
                one.role
                    .as_ref()
                    .is_some_and(|role| role.popup.surface == *surface)
            })
            .map(|one| one.place.key)
    }

    /// The window the satellite `key` has now. Whoever keeps it keeps its surface.
    pub(super) fn popup(&self, key: u32) -> Option<Arc<Popup>> {
        let shown = self.shown();
        let one = shown.iter().find(|one| one.place.key == key)?;
        Some(one.role.as_ref()?.popup.clone())
    }

    /// Takes the places of the satellites the window's next frame has.
    pub(super) fn place(&self, places: &[Place]) {
        let mut shown = self.shown();
        shown.retain(|one| places.iter().any(|place| place.key == one.place.key));
        for (at, place) in places.iter().enumerate() {
            match shown
                .iter()
                .skip(at)
                .position(|one| one.place.key == place.key)
            {
                Some(0) => {}
                Some(ahead) => {
                    // A popup lies over the ones made before it: from the first out of order they are made again.
                    for one in &mut shown[at..] {
                        one.close();
                    }
                    shown.swap(at, at + ahead);
                }
                None => shown.insert(
                    at,
                    Shown {
                        window: self.window,
                        place: *place,
                        role: None,
                        pictures: Pictures::default(),
                        dismissed: 0,
                    },
                ),
            }
            if shown[at].place != *place {
                shown[at].place = *place;
                shown[at].dismissed = 0;
            }
        }
        // One made between two others lies under the ones after it, which are therefore made again as well.
        if let Some(first) = shown.iter().position(|one| one.role.is_none()) {
            for one in &mut shown[first..] {
                one.close();
            }
        }
    }

    /// Keeps the picture the satellite `key` is to show, painted for a window at `scale` in 120ths.
    pub(super) fn paint(
        &self,
        queue: &QueueHandle<State>,
        key: u32,
        size: (u32, u32),
        pixels: &[u32],
        scale: u32,
    ) {
        let mut shown = self.shown();
        let Some(one) = shown.iter_mut().find(|one| one.place.key == key) else {
            return;
        };
        if let Err(error) = one.pictures.keep(&self.shm, queue, size, pixels, scale) {
            // The rest of the application goes on without this picture.
            log::warn!("Wayland: satellite: {error}");
        }
    }
}

impl Shown {
    fn of(&self) -> Of {
        Of {
            window: self.window,
            key: self.place.key,
        }
    }

    /// Takes the window away. The one made in its place starts with what this one showed.
    fn close(&mut self) {
        if self.role.take().is_some() {
            self.pictures.start_over();
        }
    }

    /// Shows the picture that waits, if the compositor is ready for one and has it where it is to stand.
    fn show(&mut self, queue: &QueueHandle<State>) {
        if let Some(role) = &self.role
            && !role.waiting
            && !role.paced
            && role.asked == self.place
        {
            self.put(queue);
        }
    }

    /// Commits the picture that waits. Returns whether there was one.
    fn put(&mut self, queue: &QueueHandle<State>) -> bool {
        let of = self.of();
        let Some(role) = &mut self.role else {
            return false;
        };
        let Popup {
            surface, viewport, ..
        } = &*role.popup;
        let size = (role.asked.width, role.asked.height);
        if !self.pictures.give(surface, viewport.as_ref(), size, (0, 0)) {
            return false;
        }
        surface.frame(queue, of);
        surface.commit();
        role.paced = true;
        true
    }
}

impl Native {
    /// Asks the compositor for what the satellites still need of it: a window, a new place, a new picture. Called
    /// before the window's frame is presented and once it is, when the compositor shows one, and when it answers.
    pub(super) fn settle(&self) {
        let Some(satellites) = &self.satellites else {
            return;
        };
        let (shows, size, bar) = {
            let shared = self.shared();
            (shared.shows, shared.size, shared.bar)
        };
        for one in satellites.shown().iter_mut() {
            // A size the compositor asked for since the place was named counts as well as the one it shows.
            let fits = one.place.touches(shows) && one.place.touches(size);
            let Some(role) = &mut one.role else {
                if fits && one.pictures.waiting() && one.dismissed <= REOPENINGS {
                    self.open(satellites, one, bar);
                }
                continue;
            };
            if role.waiting {
                continue;
            }
            if role.asked.reached != one.place.reached {
                role.asked.reached = one.place.reached;
                self.reach(satellites, role);
                // It takes effect with a commit, and a picture that waits for one brings it along.
                if !one.pictures.waiting() && role.asked == one.place {
                    role.popup.surface.commit();
                }
            }
            if role.asked == one.place {
                one.show(&self.queue);
            } else if fits && satellites.wm.version() >= REPOSITION {
                let positioner = self.positioner(satellites, one.place, bar);
                role.popup.popup.reposition(&positioner, 0);
                positioner.destroy();
                role.asked = one.place;
                role.waiting = true;
            } else if fits {
                // An older shell cannot move a popup: it is made again where it is to stand.
                one.close();
                if one.pictures.waiting() {
                    self.open(satellites, one, bar);
                }
            }
        }
    }

    /// Where a popup stands: `place` is measured from the content's corner, and the shell measures from the corner of
    /// what it counts as the window, which a title bar painted by the host is part of.
    fn positioner(&self, satellites: &Satellites, place: Place, bar: u32) -> XdgPositioner {
        let positioner = satellites.wm.create_positioner(&self.queue, ());
        positioner.set_size(place.width as i32, place.height as i32);
        positioner.set_anchor_rect(0, 0, 1, 1);
        positioner.set_anchor(Anchor::TopLeft);
        positioner.set_gravity(Gravity::BottomRight);
        positioner.set_offset(place.x, place.y + bar as i32);
        positioner
    }

    /// Says where the pointer reaches a satellite: everywhere, or nowhere.
    fn reach(&self, satellites: &Satellites, role: &Role) {
        let surface = &role.popup.surface;
        if role.asked.reached {
            surface.set_input_region(None);
        } else {
            let nowhere = satellites.compositor.create_region(&self.queue, ());
            surface.set_input_region(Some(&nowhere));
            nowhere.destroy();
        }
    }

    fn open(&self, satellites: &Satellites, one: &mut Shown, bar: u32) {
        let queue = &self.queue;
        let of = one.of();
        let surface = satellites.compositor.create_surface(queue, ());
        let xdg = satellites.wm.get_xdg_surface(&surface, queue, of);
        let positioner = self.positioner(satellites, one.place, bar);
        let popup = xdg.get_popup(Some(&self.xdg), &positioner, queue, of);
        positioner.destroy();
        let viewport = satellites
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(&surface, queue, ()));
        let role = Role {
            popup: Arc::new(Popup {
                surface,
                xdg,
                popup,
                viewport,
            }),
            asked: one.place,
            corner: (one.place.x, one.place.y),
            waiting: true,
            paced: false,
        };
        if !one.place.reached {
            self.reach(satellites, &role);
        }
        // The first commit carries no buffer: it asks the compositor for the first configure.
        role.popup.surface.commit();
        one.role = Some(role);
    }
}

/// Finds the satellite an event is of.
fn with(
    state: &State,
    of: Of,
    act: impl FnOnce(&mut Shown, &QueueHandle<State>),
) -> Option<&Native> {
    let mut windows = state.windows.iter().map(|own| &*own.window);
    let window = windows.find(|window| window.key == of.window)?;
    let mut shown = window.satellites.as_ref()?.shown();
    act(
        shown.iter_mut().find(|one| one.place.key == of.key)?,
        &window.queue,
    );
    Some(window)
}

impl Dispatch<XdgSurface, Of> for State {
    fn event(
        state: &mut Self,
        xdg: &XdgSurface,
        event: xdg_surface::Event,
        of: &Of,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let xdg_surface::Event::Configure { serial } = event else {
            return;
        };
        let window = with(state, *of, |one, queue| {
            let Some(role) = one.role.as_mut().filter(|role| role.popup.xdg == *xdg) else {
                return;
            };
            xdg.ack_configure(serial);
            role.waiting = false;
            role.corner = (role.asked.x, role.asked.y);
            // The place, the size and the picture made for them are taken together. A picture for a place that was
            // named since waits for that one.
            let popup = role.popup.clone();
            if role.asked != one.place || !one.put(queue) {
                popup.surface.commit();
            }
        });
        if let Some(window) = window {
            window.settle();
        }
    }
}

impl Dispatch<XdgPopup, Of> for State {
    fn event(
        state: &mut Self,
        popup: &XdgPopup,
        event: xdg_popup::Event,
        of: &Of,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_popup::Event::PopupDone = event {
            let mut again = false;
            let window = with(state, *of, |one, _| {
                if one
                    .role
                    .as_ref()
                    .is_some_and(|role| role.popup.popup == *popup)
                {
                    one.close();
                    one.dismissed += 1;
                    again = one.dismissed <= REOPENINGS;
                }
            });
            if let Some(window) = window.filter(|_| again) {
                // The window's next frame opens it again, so that it is tried once a frame and not at once.
                window.owe();
            }
        }
    }
}

impl Dispatch<WlCallback, Of> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        of: &Of,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            with(state, *of, |one, queue| {
                if let Some(role) = &mut one.role {
                    role.paced = false;
                }
                one.show(queue);
            });
        }
    }
}

delegate_noop!(State: XdgPositioner);
