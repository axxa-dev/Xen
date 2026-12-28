//! Something the application carries from one window to another on Wayland (D-0051), or to another program (D-0055): the
//! system's own drag.
//!
//! No program is told where its windows stand, and a pointer that is down belongs to the surface it went down on, so
//! the compositor follows it and says over which surface it is. It is offered one type of this engine's own, with a
//! number made for this drag, and no data. That name is how the drag is known again when it comes over a window of the
//! run: one that comes from elsewhere, or on another seat, or once this drag is over, names nothing. What another
//! program may be given is offered beside it, under the names programs know (`gives.rs`).
//!
//! The compositors end a drag in different words, and not all of them say that it was let go. The object that moves a
//! window along (`xdg_toplevel_drag_v1`) makes them say it, so it is made for every drag where there is one, also
//! without a window. A drag that ends is judged once everything the compositor had to say of it was read.
//!
//! A window that moves along is let go of only by being taken from the screen: until then it follows, whatever the host
//! names next.
use super::{
    Native, Report as Queued, Services, State,
    gives::{self, Gives},
    pictures::Pictures,
    satellites::Popup,
    seat::{Devices, Grab, On, moved_on, scale_of, worked_at},
};
use crate::{
    CarryEnd, Render,
    host::{Host, port},
    input::PointerKind,
};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop,
    protocol::{
        wl_callback::{self, WlCallback},
        wl_compositor::WlCompositor,
        wl_data_device::WlDataDevice,
        wl_data_device_manager::{DndAction, WlDataDeviceManager},
        wl_data_offer::WlDataOffer,
        wl_data_source::{self, WlDataSource},
        wl_shm::WlShm,
        wl_surface::{self, WlSurface},
    },
};
use wayland_protocols::{
    wp::{
        fractional_scale::v1::client::{
            wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
            wp_fractional_scale_v1::{self, WpFractionalScaleV1},
        },
        viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
    },
    xdg::toplevel_drag::v1::client::{
        xdg_toplevel_drag_manager_v1::XdgToplevelDragManagerV1,
        xdg_toplevel_drag_v1::XdgToplevelDragV1,
    },
};

/// The first version of the data device that says how a drag ended.
const ENDS: u32 = 3;

/// What happened to what is carried, for the host's turn.
pub(super) enum Report {
    /// It is over the window, at a new place.
    Over,
    /// It is not over the window any more.
    Gone,
    /// It was let go over the window.
    Dropped(Over),
    /// It ended, and over no window of the run.
    Ended(CarryEnd),
    /// Its picture is shown at this scale from now on, in 120ths.
    Rescaled(u32),
}

/// What a window needs of the compositor to show what is carried from it.
#[derive(Debug)]
pub(super) struct Carrier {
    compositor: WlCompositor,
    shm: WlShm,
    /// Whether the compositor moves a window along with a drag.
    pub(super) moves: bool,
    /// Present where windows are scaled through a viewport.
    scaled: Option<(WpViewporter, WpFractionalScaleManagerV1)>,
    icon: Shown,
}

/// What is under the pointer now. All windows of a run have the same one: the picture outlives the window it was taken
/// from.
pub(super) type Shown = Arc<Mutex<Weak<Icon>>>;

/// The surface under the pointer. The drag has it, and it goes with the drag.
#[derive(Debug)]
pub(super) struct Icon {
    surface: WlSurface,
    viewport: Option<WpViewport>,
    fractional: Option<WpFractionalScaleV1>,
    /// Its size and the point of it under the pointer, in logical units.
    size: (u32, u32),
    grip: (i32, i32),
    shows: Mutex<Shows>,
}

#[derive(Debug)]
struct Shows {
    pictures: Pictures,
    /// Physical pixels to a logical unit, in 120ths.
    scale: u32,
    /// The drag was asked for. Weston does not show a picture committed before.
    asked: bool,
    /// A window stands in its place.
    hidden: bool,
    /// It has shown a picture: the point it is held at was said.
    placed: bool,
    /// A picture was committed and the compositor has not said it is time for the next.
    paced: bool,
}

/// Makes the types the drags of a run are offered as: each for one drag, and none that could be foretold.
#[derive(Default)]
pub(super) struct Names {
    /// Keyed by the system's randomness.
    state: std::hash::RandomState,
    parts: u64,
}

impl Names {
    fn next(&mut self) -> String {
        let mut part = || {
            self.parts += 1;
            std::hash::BuildHasher::hash_one(&self.state, self.parts)
        };
        format!("application/x-xen-carry;{:016x}{:016x}", part(), part())
    }
}

/// What the compositor takes a drag from.
pub(super) struct Source {
    /// The object, and what moves a window along with it. The compositor has nothing more to say of them once they are
    /// gone.
    object: Option<(WlDataSource, Option<XdgToplevelDragV1>)>,
    /// What other programs are given. What one of them did not read yet is still written once the object is gone.
    gives: Option<Gives>,
}

/// The drag that carries what the application holds.
pub(super) struct Drag {
    /// Tells the answers about this drag from those about an earlier one.
    number: u32,
    over: Option<Over>,
    source: Source,
    /// The type it is offered as to the windows of the run, and what would be done with it there. Other programs copy
    /// it, and a compositor asks for one answer from all.
    name: String,
    action: DndAction,
    /// The seat's part in it.
    device: WlDataDevice,
    icon: Arc<Icon>,
    /// Where it began. The popup goes before the window it stands against.
    _popup: Option<Arc<Popup>>,
    window: Arc<Native>,
    /// The seat and the pointer that carry it.
    pointer: (u32, PointerKind),
    /// The compositor took the pointer for it, as far as can be seen.
    began: bool,
    /// Everything was read that the compositor said of the request, which may be nothing: see [`State::drag_refused`].
    settled: bool,
    /// It was let go over a window of the run: the host decides about it.
    dropped: bool,
    /// It was let go over a window of another program, which has it from there on.
    given: bool,
    /// How the compositor said that it is over.
    ends: Vec<Ending>,
    /// The window that moves along with it.
    along: Option<u32>,
}

/// One word of a compositor about the end of a drag. Some say more than one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    /// The person let go.
    LetGo,
    /// Whoever it was let go over has what it wants.
    Finished,
    /// It came to nothing. Mutter says so after it was finished, too.
    Cancelled,
    /// It came to nothing where it would have been taken, so nobody let go there: the person gave it up.
    GivenUp,
}

/// Where a drag of the run is over one of its windows.
pub(super) struct Over {
    on: On,
    offer: WlDataOffer,
    serial: u32,
    /// From the corner of the window's content, in logical units.
    at: (f64, f64),
    /// What the compositor was last told: whether it would be taken here.
    wanted: Option<bool>,
    /// The compositor read that it would.
    known: bool,
}

/// What the compositor is asked to answer once it has said everything it had to say of a drag.
#[derive(Clone, Copy, Debug)]
pub(super) enum Asked {
    /// Whether it began.
    Began(u32),
    /// How it ended.
    Ended(u32),
}

/// Names the picture under the pointer in the events of its objects.
#[derive(Clone, Copy, Debug)]
pub(super) struct Carried;

impl Drop for Icon {
    fn drop(&mut self) {
        if let Some(fractional) = &self.fractional {
            fractional.destroy();
        }
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
        self.surface.destroy();
    }
}

impl Drop for Over {
    fn drop(&mut self) {
        self.offer.destroy();
    }
}

impl Source {
    fn is(&self, source: &WlDataSource) -> bool {
        self.object.as_ref().is_some_and(|(it, _)| it == source)
    }

    fn close(&mut self) {
        // The object that moves a window along may not go before the drag is over, and without its source it is.
        if let Some((it, along)) = self.object.take() {
            it.destroy();
            if let Some(along) = along {
                along.destroy();
            }
        }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        self.close();
    }
}

impl Carrier {
    /// `None` where the compositor has not all it takes. `scaled` is whether the window is presented through a viewport.
    pub(super) fn new(services: &Services, devices: &Devices, scaled: bool) -> Option<Self> {
        (devices.data.as_ref()).filter(|data| data.version() >= ENDS)?;
        let both = services.viewporter.clone().zip(services.scales.clone());
        Some(Self {
            compositor: services.compositor.clone(),
            shm: services.shm.clone()?,
            moves: devices.along.is_some(),
            scaled: both.filter(|_| scaled),
            icon: devices.icon.clone(),
        })
    }

    fn icon(&self) -> MutexGuard<'_, Weak<Icon>> {
        self.icon
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Makes the surface of what is about to be carried, for a window at `scale` in 120ths.
    pub(super) fn begin(
        &self,
        queue: &QueueHandle<State>,
        held: &port::Held,
        scale: u32,
    ) -> Arc<Icon> {
        let surface = self.compositor.create_surface(queue, ());
        let (viewport, fractional) = match &self.scaled {
            Some((viewporter, scales)) => (
                Some(viewporter.get_viewport(&surface, queue, ())),
                Some(scales.get_fractional_scale(&surface, queue, Carried)),
            ),
            None => (None, None),
        };
        let icon = Arc::new(Icon {
            surface,
            viewport,
            fractional,
            size: held.size,
            grip: held.grip,
            shows: Mutex::new(Shows {
                pictures: Pictures::default(),
                scale,
                asked: false,
                hidden: false,
                placed: false,
                paced: false,
            }),
        });
        *self.icon() = Arc::downgrade(&icon);
        icon
    }

    /// Shows this picture under the pointer from now on.
    pub(super) fn paint(&self, queue: &QueueHandle<State>, size: (u32, u32), pixels: &[u32]) {
        let Some(icon) = self.icon().upgrade() else {
            return;
        };
        let mut shows = icon.shows();
        let scale = shows.scale;
        if let Err(error) = shows.pictures.keep(&self.shm, queue, size, pixels, scale) {
            // It goes on being carried without this picture.
            log::warn!("Wayland: what is carried: {error}");
        }
        icon.show(&mut shows, queue);
    }
}

impl Icon {
    fn shows(&self) -> MutexGuard<'_, Shows> {
        self.shows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Takes the picture away, or shows it again.
    fn hide(self: &Arc<Self>, hidden: bool, queue: &QueueHandle<State>) {
        let mut shows = self.shows();
        if shows.hidden == hidden {
            return;
        }
        shows.hidden = hidden;
        if hidden {
            shows.pictures.withdraw(&self.surface);
            shows.paced = false;
            self.surface.commit();
        } else {
            self.show(&mut shows, queue);
        }
    }

    /// Shows the picture that waits, if the compositor is ready for one.
    fn show(self: &Arc<Self>, shows: &mut Shows, queue: &QueueHandle<State>) {
        if !shows.asked || shows.paced || shows.hidden {
            return;
        }
        // The corner of the first picture is where the pointer is; the ones after it take its place.
        let shift = if shows.placed {
            (0, 0)
        } else {
            (-self.grip.0, -self.grip.1)
        };
        if !shows
            .pictures
            .give(&self.surface, self.viewport.as_ref(), self.size, shift)
        {
            return;
        }
        self.surface.frame(queue, Arc::downgrade(self));
        self.surface.commit();
        shows.placed = true;
        shows.paced = true;
    }
}

impl Over {
    /// Tells the compositor whether it would be taken here, if that changed.
    fn answer(&mut self, name: &str, action: DndAction, wanted: bool) {
        if self.wanted == Some(wanted) {
            return;
        }
        self.wanted = Some(wanted);
        self.known = false;
        self.offer
            .accept(self.serial, wanted.then(|| name.to_owned()));
        let action = if wanted { action } else { DndAction::None };
        self.offer.set_actions(action, action);
        // A person may let go while the frame is drawn that shows this. What was not said by then is a no.
        if let Some(connection) = self.offer.backend().upgrade() {
            // What is wrong with the connection is found where the loop sleeps.
            let _ = connection.flush();
        }
    }
}

impl Drag {
    /// Whether this is the type it is offered as.
    pub(super) fn is_named(&self, name: &str) -> bool {
        self.name == name
    }

    /// Whether this data device speaks of it: the compositor has said of no other seat that it has it.
    fn is_on(&self, device: &WlDataDevice) -> bool {
        self.device == *device
    }

    /// Whether a window has to stay until the drag is over: the one it began in, and those that is attached to.
    fn needs(&self, window: &Native) -> bool {
        self.window.line().any(|one| std::ptr::eq(one, window))
    }
}

impl State {
    fn carried(&mut self, window: u32, report: Report) {
        self.reports.push_back((window, Queued::Carry(report)));
    }

    /// Asks the compositor to carry on with a pointer that is down in `window` as a drag. What it answers comes as a
    /// report, also that it did not begin.
    pub(super) fn begin_drag(
        &mut self,
        window: &Arc<Native>,
        pointer: PointerKind,
        icon: Arc<Icon>,
        gives: Option<Arc<port::Gives>>,
    ) {
        // An earlier one is over for the host, whatever the compositor still has to say of it, and the window that moved
        // along with it stays where it is.
        self.drag = None;
        self.follows = None;
        let grab = self.grab(window.key, pointer);
        let Some((grab, manager)) = grab.zip(self.devices.data.as_ref()) else {
            return self.carried(window.key, Report::Ended(CarryEnd::Cancelled));
        };
        let Grab {
            seat,
            device,
            on,
            serial,
        } = grab;
        // The surface the pointer is over is the one a compositor expects, also when it went down on another.
        let origin = self
            .windows
            .iter()
            .find(|own| own.window.key == on.window)
            .map(|own| own.window.clone());
        let popup = origin.as_ref().zip(on.satellite);
        let popup = popup.and_then(|(origin, key)| origin.satellites.as_ref()?.popup(key));
        let (Some(origin), true) = (origin, popup.is_some() == on.satellite.is_some()) else {
            return self.carried(window.key, Report::Ended(CarryEnd::Cancelled));
        };

        gives::make_room();
        self.drags = self.drags.wrapping_add(1);
        let number = self.drags;
        let name = self.names.next();
        let queue = &self.services.queue;
        let source = manager.create_data_source(queue, ());
        let gives = gives.map(Gives::new);
        for name in gives.iter().flat_map(Gives::names) {
            source.offer(name.to_owned());
        }
        source.offer(name.clone());
        let action = if gives.is_some() {
            DndAction::Copy
        } else {
            DndAction::Move
        };
        source.set_actions(action);
        let along = self
            .devices
            .along
            .as_ref()
            .map(|manager| manager.get_xdg_toplevel_drag(&source, queue, ()));
        let surface = popup
            .as_ref()
            .map_or_else(|| origin.wl(), |popup| &popup.surface);
        device.start_drag(Some(&source), surface, Some(&icon.surface), serial);
        {
            let mut shows = icon.shows();
            shows.asked = true;
            icon.show(&mut shows, queue);
        }
        self.services.display.sync(queue, Asked::Began(number));
        self.drag = Some(Drag {
            number,
            over: None,
            source: Source {
                object: Some((source, along)),
                gives,
            },
            name,
            action,
            device,
            icon,
            _popup: popup,
            window: origin,
            pointer: (seat, pointer),
            began: false,
            settled: false,
            dropped: false,
            given: false,
            ends: Vec::new(),
            along: None,
        });
    }

    /// Has the window the host named move along with the drag, once there is a drag and that window. The one before it
    /// does until it is gone.
    pub(super) fn settle_along(&mut self) {
        let Some(drag) = &mut self.drag else { return };
        drag.icon.hide(self.follows.is_some(), &self.services.queue);
        let (Some((key, (x, y))), None) = (self.follows, drag.along) else {
            return;
        };
        let own = self.windows.iter().find(|own| own.window.key == key);
        let toplevel = own.and_then(|own| own.window.toplevel());
        let along = drag.source.object.as_ref();
        if let (Some(toplevel), Some(along)) =
            (toplevel, along.and_then(|(_, along)| along.as_ref()))
        {
            along.attach(toplevel, x, y);
            drag.along = Some(key);
        }
    }

    /// A mouse left the surface it was over, or came over one. Nothing is said of it while the compositor has it for a
    /// drag, so the first is the sign that a drag began, and the second that there is none.
    pub(super) fn drag_mouse(&mut self, seat: u32, away: bool) {
        let mouse = (seat, PointerKind::Mouse);
        let Some(drag) = &mut self.drag else { return };
        if drag.pointer != mouse || !drag.ends.is_empty() {
            return;
        }
        drag.began = away;
        if !away && drag.settled {
            self.judge();
        }
    }

    /// The compositor says what a pointer does in a window of the run, so it has not taken it for a drag. Mutter refuses
    /// one without a word. Those made with Smithay say nothing of one that began either, until the pointer moves: only
    /// then does it leave the window.
    pub(super) fn drag_refused(&mut self, seat: u32, pointer: PointerKind) {
        let of = |drag: &&Drag| drag.pointer == (seat, pointer) && drag.settled;
        let drag = self.drag.as_ref().filter(of);
        if drag.is_some_and(|drag| !drag.began && drag.ends.is_empty()) {
            self.drag_ended();
        }
    }

    /// Has the drag that is over judged once everything was read that the compositor had to say of it.
    fn judge(&self) {
        if let Some(drag) = &self.drag {
            self.services
                .display
                .sync(&self.services.queue, Asked::Ended(drag.number));
        }
    }

    /// The drag comes over a surface of the run, or over one no scene is in.
    pub(super) fn drag_entered(
        &mut self,
        device: &WlDataDevice,
        offer: WlDataOffer,
        serial: u32,
        surface: &WlSurface,
        at: (f64, f64),
    ) {
        self.drag_left(device);
        let found = worked_at(&self.windows, surface, at);
        // The name alone is not enough: every program the drag passes over is told it, and could use it for a drag of
        // its own, on another seat or once this one is over.
        let ours = |drag: &&mut Drag| drag.is_on(device) && drag.ends.is_empty();
        let Some((drag, (on, at))) = self.drag.as_mut().filter(ours).zip(found) else {
            return self.files.refuse(offer, serial);
        };
        drag.began = true;
        drag.over = Some(Over {
            on,
            offer,
            serial,
            at,
            wanted: None,
            known: false,
        });
        // Not every compositor says of a contact or a pen that it was taken for the drag.
        let (seat, pointer) = drag.pointer;
        self.lose_pointer(seat, pointer);
        self.carried(on.window, Report::Over);
    }

    pub(super) fn drag_moved(&mut self, device: &WlDataDevice, at: (f64, f64)) {
        let drag = self.drag.as_mut().filter(|drag| drag.is_on(device));
        let Some(over) = drag.and_then(|drag| drag.over.as_mut()) else {
            return;
        };
        let window = over.on.window;
        if let Some(at) = moved_on(&self.windows, over.on, at) {
            over.at = at;
        }
        // One turn is told of the last of them.
        let told = matches!(self.reports.back(), Some((key, Queued::Carry(Report::Over))) if *key == window);
        if !told {
            self.carried(window, Report::Over);
        }
    }

    /// It is over no surface of the run any more.
    pub(super) fn drag_left(&mut self, device: &WlDataDevice) {
        let drag = self.drag.as_mut().filter(|drag| drag.is_on(device));
        if let Some(over) = drag.and_then(|drag| drag.over.take()) {
            self.carried(over.on.window, Report::Gone);
        }
    }

    /// It was let go over the surface it is over.
    pub(super) fn drag_dropped(&mut self, device: &WlDataDevice) {
        let drag = self.drag.as_mut().filter(|drag| drag.is_on(device));
        if let Some(drag) = drag
            && let Some(over) = drag.over.take()
        {
            drag.dropped = true;
            self.carried(over.on.window, Report::Dropped(over));
        }
    }

    /// The compositor read that whatever is carried would be taken where it is.
    fn drag_welcome(&mut self, source: &WlDataSource) {
        let drag = self.drag.as_mut().filter(|drag| drag.source.is(source));
        if let Some(over) = drag.and_then(|drag| drag.over.as_mut()) {
            over.known = over.wanted == Some(true);
        }
    }

    /// The compositor says that the drag is over, and may have more to say. Let go over a window of another program that
    /// takes it, that program has it from here on.
    fn drag_ends(&mut self, source: &WlDataSource, mut ending: Ending) {
        // One that was given is over for the host. What was asked for is still written.
        if let Some(given) = self.given.as_mut().filter(|given| given.is(source)) {
            return given.close();
        }
        let Some(drag) = self.drag.as_mut().filter(|drag| drag.source.is(source)) else {
            return;
        };
        // The windows of the run take it too, and are not given it.
        if ending == Ending::LetGo
            && drag.over.is_none()
            && !drag.dropped
            && let Some(gives) = &mut drag.source.gives
        {
            drag.given = gives.let_go();
        }
        if ending == Ending::Cancelled && drag.over.as_ref().is_some_and(|over| over.known) {
            ending = Ending::GivenUp;
        }
        drag.ends.push(ending);
        if drag.ends.len() == 1 {
            self.judge();
        }
    }

    /// Everything was read that the compositor had to say of the drag, and it ends here.
    fn drag_ended(&mut self) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        if drag.dropped {
            return;
        }
        if !drag.began {
            // It may have been let go before it moved, and that was said of the drag alone.
            let (seat, pointer) = drag.pointer;
            self.lift_pointer(seat, pointer);
        }
        let window = drag.window.key;
        let said = |ending| drag.ends.contains(&ending);
        let (finished, cancelled) = (said(Ending::Finished), said(Ending::Cancelled));
        // Where nothing would say that it was let go, a drag that is cancelled mostly was. A window it is over can end
        // it there too, and that looks the same.
        let along = drag.source.object.as_ref().map(|(_, along)| along);
        let says_nothing = along.is_some_and(Option::is_none);
        let let_go = said(Ending::LetGo) || cancelled && says_nothing;
        // Whoever read it has it, also if it says afterwards that it does not want it.
        let gave = drag.source.gives.as_ref().is_some_and(Gives::gave);
        let end = if drag.given && (finished || gave || !cancelled) {
            if finished || cancelled {
                drag.source.close();
            }
            // Whoever did not read the one before by now gets no more of it.
            self.given = Some(drag.source);
            CarryEnd::Given
        } else if drag.began && let_go {
            CarryEnd::Left { position: None }
        } else {
            CarryEnd::Cancelled
        };
        self.carried(window, Report::Ended(end));
    }

    /// What is said of this source is about it: the one of the drag, or of what was given last.
    fn source(&mut self, source: &WlDataSource) -> Option<&mut Source> {
        let drag = self.drag.as_mut().map(|drag| &mut drag.source);
        let mut both = drag.into_iter().chain(&mut self.given);
        both.find(|one| one.is(source))
    }

    /// The seat of the drag is gone, and what it carried with it.
    pub(super) fn drag_loses(&mut self, seat: u32) {
        if let Some(drag) = self.drag.take_if(|drag| drag.pointer.0 == seat)
            && !drag.dropped
        {
            self.carried(drag.window.key, Report::Ended(CarryEnd::Cancelled));
        }
    }

    /// The window `key` closed. The one a drag began in is only taken from sight: some compositors end the drag with
    /// its surface. Another may move along with it now.
    pub(super) fn drag_keeps(&mut self, key: u32) {
        if let Some(drag) = &mut self.drag {
            drag.along.take_if(|along| *along == key);
        }
        // One that came out of its place and goes back there is another each time, and only the first has to stay. To those
        // made with Smithay a popup that was taken from sight is none any more, and they end the connection if it is
        // committed again.
        let own = self.windows.iter().find(|own| own.window.key == key);
        let window = own.map(|own| &own.window);
        let needs =
            |window: &&Arc<Native>| self.drag.as_ref().is_some_and(|drag| drag.needs(window));
        if let Some(window) = window.filter(needs) {
            if let Some(satellites) = &window.satellites {
                satellites.close();
            }
            window.wl().attach(None, 0, 0);
            window.wl().commit();
        }
    }

    /// The host's turn for what is carried.
    pub(super) fn carry_report<T: Render>(
        &mut self,
        host: &mut Host<T>,
        window: u32,
        report: Report,
    ) {
        match report {
            Report::Over => {
                let Some(drag) = &mut self.drag else { return };
                let over = drag.over.as_mut();
                let Some(over) = over.filter(|over| over.on.window == window) else {
                    return;
                };
                let scale = scale_of(&self.windows, window);
                if let Some(point) = place(host, over, scale) {
                    let wanted = host.carry_over(over.on.satellite, point);
                    over.answer(&drag.name, drag.action, wanted);
                }
            }
            Report::Gone => {
                let over = self.drag.as_ref().and_then(|drag| drag.over.as_ref());
                // Over another surface of the same window, the host finds out by itself what it left.
                if over.is_none_or(|over| over.on.window != window) && host.turn_to(window) {
                    host.carry_left();
                }
            }
            Report::Dropped(over) => {
                let scale = scale_of(&self.windows, window);
                // One the compositor was told is not wanted here was not let go here.
                let taken = over.wanted == Some(true)
                    && place(host, &over, scale)
                        .is_some_and(|point| host.carry_drop(over.on.satellite, point));
                if taken {
                    over.offer.finish();
                }
                drop(over);
                host.carry_end(if taken {
                    CarryEnd::Taken
                } else {
                    CarryEnd::Left { position: None }
                });
            }
            Report::Ended(end) => host.carry_end(end),
            Report::Rescaled(scale) => host.carry_scale(scale as f32 / 120.),
        }
    }

    /// Tells the compositor when a place under a pointer at rest changed its mind.
    pub(super) fn answer_drag(&mut self, wanted: bool) {
        if let Some(drag) = &mut self.drag
            && let Some(over) = drag.over.as_mut().filter(|over| over.wanted.is_some())
        {
            over.answer(&drag.name, drag.action, wanted);
        }
    }

    fn rescale_carried(&mut self, scale: u32) {
        let Some(drag) = &self.drag else { return };
        drag.icon.shows().scale = scale.max(1);
        self.carried(drag.window.key, Report::Rescaled(scale.max(1)));
    }

    /// Whether the event was of the picture under the pointer: on a compositor that tells a surface its scale in whole
    /// numbers, here is where it does.
    pub(super) fn carried_surface(
        &mut self,
        surface: &WlSurface,
        event: &wl_surface::Event,
    ) -> bool {
        let Some(drag) = self
            .drag
            .as_ref()
            .filter(|drag| drag.icon.surface == *surface)
        else {
            return false;
        };
        let scale = match event {
            _ if drag.icon.fractional.is_some() => None,
            wl_surface::Event::Enter { output } => self
                .outputs
                .iter()
                .find(|known| known.output == *output)
                .map(|known| known.scale),
            wl_surface::Event::PreferredBufferScale { factor } => Some(*factor),
            _ => None,
        };
        if let Some(scale) = scale {
            self.rescale_carried(scale.max(1) as u32 * 120);
        }
        true
    }
}

/// Where in the scene of its window it is, with that window at hand. `None` for a window of which nothing more is said.
fn place<T: Render>(host: &mut Host<T>, over: &Over, scale: f64) -> Option<(f32, f32)> {
    if !host.turn_to(over.on.window) {
        return None;
    }
    let unit = host.pointer_scale()?;
    Some((
        (over.at.0 * scale) as f32 / unit,
        (over.at.1 * scale) as f32 / unit,
    ))
}

impl Dispatch<WlDataSource, ()> for State {
    fn event(
        state: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_data_source::Event;
        match event {
            Event::DndDropPerformed => return state.drag_ends(source, Ending::LetGo),
            Event::DndFinished => return state.drag_ends(source, Ending::Finished),
            Event::Cancelled => return state.drag_ends(source, Ending::Cancelled),
            Event::Action {
                dnd_action: WEnum::Value(action),
            } if action != DndAction::None => state.drag_welcome(source),
            _ => {}
        }
        let Some(gives) = state.source(source).and_then(|one| one.gives.as_mut()) else {
            // Where there is nothing to give, whoever asks reads an empty answer.
            if let Event::Send { fd, .. } = event {
                gives::refuse(fd);
            }
            return;
        };
        match event {
            Event::Target { mime_type } => gives.taken(mime_type.as_deref()),
            Event::Action {
                dnd_action: WEnum::Value(action),
            } => gives.acted(action != DndAction::None),
            Event::Send { mime_type, fd } => gives.asked(&mime_type, fd),
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, Asked> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        asked: &Asked,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let wl_callback::Event::Done { .. } = event else {
            return;
        };
        let Some(drag) = &mut state.drag else { return };
        match *asked {
            Asked::Began(number) if number == drag.number => {
                drag.settled = true;
                let (seat, pointer) = drag.pointer;
                // What came up before the compositor read the request is carried by none.
                if !state.is_down(seat, pointer) {
                    state.drag_refused(seat, pointer);
                }
            }
            Asked::Ended(number) if number == drag.number => state.drag_ended(),
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, Weak<Icon>> for State {
    fn event(
        _: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        icon: &Weak<Icon>,
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event
            && let Some(icon) = icon.upgrade()
        {
            let mut shows = icon.shows();
            shows.paced = false;
            icon.show(&mut shows, queue);
        }
    }
}

impl Dispatch<WpFractionalScaleV1, Carried> for State {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &Carried,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.rescale_carried(scale);
        }
    }
}

delegate_noop!(State: WlDataDeviceManager);
delegate_noop!(State: XdgToplevelDragManagerV1);
delegate_noop!(State: XdgToplevelDragV1);
