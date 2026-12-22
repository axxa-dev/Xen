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
//!
//! The pixels are painted by the host and written through the file behind a shared-memory pool.
use super::{Native, State};
use crate::host::port::Place;
use std::{
    fs::File,
    io,
    os::{fd::AsFd, unix::fs::FileExt},
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop,
    globals::GlobalList,
    protocol::{
        wl_buffer::{self, WlBuffer},
        wl_callback::{self, WlCallback},
        wl_compositor::WlCompositor,
        wl_shm::{Format, WlShm},
        wl_shm_pool::WlShmPool,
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
    compositor: WlCompositor,
    wm: XdgWmBase,
    shm: WlShm,
    /// Present where the window itself is scaled through a viewport.
    viewporter: Option<WpViewporter>,
    shown: Mutex<Vec<Shown>>,
}

/// Names a satellite in the events of its objects.
#[derive(Clone, Copy, Debug)]
pub(super) struct Of(u32);

#[derive(Debug)]
struct Shown {
    /// Where the host wants it.
    place: Place,
    /// What makes it a window. `None` until it is first shown, and after the compositor dismissed it.
    role: Option<Role>,
    buffers: Vec<Arc<Buffer>>,
    /// The picture that is to be shown, and the one that is.
    fresh: Option<Picture>,
    last: Option<Picture>,
    /// How often the compositor dismissed it at this place.
    dismissed: u32,
}

/// What a satellite shows, painted for a window at `scale` in 120ths.
#[derive(Clone, Debug)]
struct Picture {
    buffer: Arc<Buffer>,
    scale: u32,
}

#[derive(Debug)]
struct Role {
    surface: WlSurface,
    xdg: XdgSurface,
    popup: XdgPopup,
    viewport: Option<WpViewport>,
    /// Where the compositor was last asked to put it.
    asked: Place,
    /// Its corner as the compositor has it: of the last place it agreed to and was told is taken.
    corner: (i32, i32),
    /// It has not answered yet: nothing is shown before it does.
    waiting: bool,
    /// A picture was committed and the compositor has not said it is time for the next.
    paced: bool,
}

#[derive(Debug)]
struct Buffer {
    buffer: WlBuffer,
    file: File,
    size: (u32, u32),
    /// The compositor may read it until it lets go of it.
    busy: Arc<AtomicBool>,
}

impl Drop for Role {
    fn drop(&mut self) {
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
        self.popup.destroy();
        self.xdg.destroy();
        self.surface.destroy();
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

impl Satellites {
    /// What satellites need of the compositor, or `None` where it has not all of it. `scaled` is whether the window
    /// is presented through a viewport.
    pub(super) fn bind(
        globals: &GlobalList,
        queue: &QueueHandle<State>,
        compositor: &WlCompositor,
        wm: &XdgWmBase,
        viewporter: Option<&WpViewporter>,
        scaled: bool,
    ) -> Option<Self> {
        Some(Self {
            compositor: compositor.clone(),
            wm: wm.clone(),
            shm: globals.bind(queue, 1..=1, ()).ok()?,
            viewporter: viewporter.filter(|_| scaled).cloned(),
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
                    .is_some_and(|role| role.surface == *surface)
            })
            .map(|one| one.place.key)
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
                        place: *place,
                        role: None,
                        buffers: Vec::new(),
                        fresh: None,
                        last: None,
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
        if let Err(error) = one.keep(&self.shm, queue, size, pixels, scale) {
            // The rest of the application goes on without this picture.
            log::warn!("Wayland: satellite: {error}");
        }
    }
}

impl Shown {
    /// Takes the window away. The one made in its place starts with what this one showed.
    fn close(&mut self) {
        if self.role.take().is_some() && self.fresh.is_none() {
            self.fresh = self.last.take();
        }
    }

    /// Writes a picture where the compositor does not read, for [`show`](Self::show) to show.
    fn keep(
        &mut self,
        shm: &WlShm,
        queue: &QueueHandle<State>,
        size: (u32, u32),
        pixels: &[u32],
        scale: u32,
    ) -> io::Result<()> {
        self.fresh = None;
        let free = |buffer: &Arc<Buffer>| !buffer.busy.load(Ordering::Acquire);
        self.buffers
            .retain(|buffer| buffer.size == size || !free(buffer));
        let buffer = match self
            .buffers
            .iter()
            .find(|buffer| buffer.size == size && free(buffer))
        {
            Some(buffer) => buffer.clone(),
            None => {
                let buffer = Arc::new(Buffer::new(shm, queue, size)?);
                self.buffers.push(buffer.clone());
                buffer
            }
        };
        buffer.file.write_all_at(bytemuck::cast_slice(pixels), 0)?;
        self.fresh = Some(Picture { buffer, scale });
        Ok(())
    }

    /// Shows the picture that waits, if the compositor is ready for one and has it where it is to stand.
    fn show(&mut self, queue: &QueueHandle<State>) {
        if let Some(role) = &self.role
            && !role.waiting
            && !role.paced
            && role.asked == self.place
            && let Some(picture) = self.fresh.take()
        {
            self.put(picture, queue);
        }
    }

    fn put(&mut self, picture: Picture, queue: &QueueHandle<State>) {
        let Some(role) = &mut self.role else { return };
        let buffer = &picture.buffer;
        match &role.viewport {
            Some(viewport) => {
                viewport.set_destination(role.asked.width as i32, role.asked.height as i32);
            }
            None => {
                role.surface
                    .set_buffer_scale((picture.scale / 120).max(1) as i32);
            }
        }
        role.surface.attach(Some(&buffer.buffer), 0, 0);
        role.surface
            .damage_buffer(0, 0, buffer.size.0 as i32, buffer.size.1 as i32);
        role.surface.frame(queue, Of(self.place.key));
        role.surface.commit();
        buffer.busy.store(true, Ordering::Release);
        role.paced = true;
        self.last = Some(picture);
    }
}

impl Buffer {
    fn new(shm: &WlShm, queue: &QueueHandle<State>, size: (u32, u32)) -> io::Result<Self> {
        let bytes = u64::from(size.0) * u64::from(size.1) * 4;
        let length = i32::try_from(bytes).map_err(|_| io::Error::other("larger than a pool"))?;
        let file = unnamed()?;
        file.set_len(bytes)?;
        let busy = Arc::new(AtomicBool::new(false));
        let pool = shm.create_pool(file.as_fd(), length, queue, ());
        let buffer = pool.create_buffer(
            0,
            size.0 as i32,
            size.1 as i32,
            size.0 as i32 * 4,
            Format::Argb8888,
            queue,
            busy.clone(),
        );
        pool.destroy();
        Ok(Self {
            buffer,
            file,
            size,
            busy,
        })
    }
}

/// A file with no name in the directory a session keeps in memory, which is where its Wayland socket is.
fn unnamed() -> io::Result<File> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let directory = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| io::Error::other("no XDG_RUNTIME_DIR for shared memory"))?;
    loop {
        let name = format!(
            ".xen-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = Path::new(&directory).join(name);
        match File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => {
                std::fs::remove_file(&path)?;
                return Ok(file);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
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
                if fits && one.fresh.is_some() && one.dismissed <= REOPENINGS {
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
                if one.fresh.is_none() && role.asked == one.place {
                    role.surface.commit();
                }
            }
            if role.asked == one.place {
                one.show(&self.queue);
            } else if fits && satellites.wm.version() >= REPOSITION {
                let positioner = self.positioner(satellites, one.place, bar);
                role.popup.reposition(&positioner, 0);
                positioner.destroy();
                role.asked = one.place;
                role.waiting = true;
            } else if fits {
                // An older shell cannot move a popup: it is made again where it is to stand.
                one.close();
                if one.fresh.is_some() {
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
        if role.asked.reached {
            role.surface.set_input_region(None);
        } else {
            let nowhere = satellites.compositor.create_region(&self.queue, ());
            role.surface.set_input_region(Some(&nowhere));
            nowhere.destroy();
        }
    }

    fn open(&self, satellites: &Satellites, one: &mut Shown, bar: u32) {
        let queue = &self.queue;
        let of = Of(one.place.key);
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
            surface,
            xdg,
            popup,
            viewport,
            asked: one.place,
            corner: (one.place.x, one.place.y),
            waiting: true,
            paced: false,
        };
        if !one.place.reached {
            self.reach(satellites, &role);
        }
        // The first commit carries no buffer: it asks the compositor for the first configure.
        role.surface.commit();
        one.role = Some(role);
    }
}

/// Finds the satellite an event is of.
fn with(state: &State, of: Of, act: impl FnOnce(&mut Shown, &QueueHandle<State>)) {
    if let Some(satellites) = &state.window.satellites
        && let Some(one) = satellites
            .shown()
            .iter_mut()
            .find(|one| one.place.key == of.0)
    {
        act(one, &state.window.queue);
    }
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
        with(state, *of, |one, queue| {
            let Some(role) = one.role.as_mut().filter(|role| role.xdg == *xdg) else {
                return;
            };
            xdg.ack_configure(serial);
            role.waiting = false;
            role.corner = (role.asked.x, role.asked.y);
            // The place, the size and the picture made for them are taken together. A picture for a place that was
            // named since waits for that one.
            let current = role.asked == one.place;
            match one.fresh.take_if(|_| current) {
                Some(picture) => one.put(picture, queue),
                None => role.surface.commit(),
            }
        });
        state.window.settle();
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
            with(state, *of, |one, _| {
                if one.role.as_ref().is_some_and(|role| role.popup == *popup) {
                    one.close();
                    one.dismissed += 1;
                    again = one.dismissed <= REOPENINGS;
                }
            });
            if again {
                // The window's next frame opens it again, so that it is tried once a frame and not at once.
                state.window.owe();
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

impl Dispatch<WlBuffer, Arc<AtomicBool>> for State {
    fn event(
        _: &mut Self,
        _: &WlBuffer,
        event: wl_buffer::Event,
        busy: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            busy.store(false, Ordering::Release);
        }
    }
}

delegate_noop!(State: WlShmPool);
delegate_noop!(State: XdgPositioner);
