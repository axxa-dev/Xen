//! The seats of a Wayland session: the pointer, the keyboard, the contacts and the tablet tools a person works
//! the windows with. Each is turned into the port's events, for the window it is on; none of them keeps anything of the
//! application.

use super::{
    Native, Own, Report, Reports, Services, State,
    cursor::{self, Device},
    frame::{Act, Part},
    text,
};
use crate::{
    Cursor, GesturePhase, PointerButton,
    host::{
        port::{Button, Event},
        xkb::{self, Change},
    },
    input::{Point, PointerKind, Tool, Wheel},
};
use std::time::{Duration, Instant};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
    globals::GlobalList,
    protocol::{
        wl_data_device::WlDataDevice,
        wl_data_device_manager::WlDataDeviceManager,
        wl_keyboard::{self, WlKeyboard},
        wl_pointer::{self, WlPointer},
        wl_seat::{self, WlSeat},
        wl_surface::WlSurface,
        wl_touch::{self, WlTouch},
    },
};
use wayland_protocols::wp::{
    cursor_shape::v1::client::{
        wp_cursor_shape_device_v1::WpCursorShapeDeviceV1,
        wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
    },
    pointer_gestures::zv1::client::{
        zwp_pointer_gesture_pinch_v1::{self, ZwpPointerGesturePinchV1},
        zwp_pointer_gestures_v1::ZwpPointerGesturesV1,
    },
    tablet::zv2::client::{
        zwp_tablet_manager_v2::ZwpTabletManagerV2,
        zwp_tablet_pad_group_v2::{self, ZwpTabletPadGroupV2},
        zwp_tablet_pad_ring_v2::ZwpTabletPadRingV2,
        zwp_tablet_pad_strip_v2::ZwpTabletPadStripV2,
        zwp_tablet_pad_v2::{self, ZwpTabletPadV2},
        zwp_tablet_seat_v2::{self, ZwpTabletSeatV2},
        zwp_tablet_tool_v2::{self, ZwpTabletToolV2},
        zwp_tablet_v2::{self, ZwpTabletV2},
    },
    text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3,
};
use wayland_protocols::xdg::toplevel_drag::v1::client::xdg_toplevel_drag_manager_v1::XdgToplevelDragManagerV1;

/// The kernel's numbers for the buttons the host routes.
const LEFT: u32 = 0x110;
const RIGHT: u32 = 0x111;
const MIDDLE: u32 = 0x112;
const SIDE: u32 = 0x113;
const EXTRA: u32 = 0x114;
const FORWARD: u32 = 0x115;
const BACK: u32 = 0x116;
/// The lower button on the barrel of a stylus: the one that asks for a menu.
const STYLUS: u32 = 0x14b;

/// The buttons the kernel names. Most mice call their thumb buttons side and extra.
fn named(button: u32) -> PointerButton {
    match button {
        MIDDLE => PointerButton::Middle,
        SIDE | BACK => PointerButton::Back,
        EXTRA | FORWARD => PointerButton::Forward,
        other => PointerButton::Other(other as u16),
    }
}

/// The compositor's services for input devices, where it has them.
pub(super) struct Devices {
    shapes: Option<WpCursorShapeManagerV1>,
    texts: Option<ZwpTextInputManagerV3>,
    gestures: Option<ZwpPointerGesturesV1>,
    tablets: Option<ZwpTabletManagerV2>,
    pub(super) data: Option<WlDataDeviceManager>,
    pub(super) along: Option<XdgToplevelDragManagerV1>,
}

impl Devices {
    pub(super) fn bind(globals: &GlobalList, queue: &QueueHandle<State>) -> Self {
        Self {
            shapes: globals.bind(queue, 1..=1, ()).ok(),
            texts: globals.bind(queue, 1..=1, ()).ok(),
            gestures: globals.bind(queue, 1..=3, ()).ok(),
            tablets: globals.bind(queue, 1..=1, ()).ok(),
            data: globals.bind(queue, 1..=3, ()).ok(),
            along: globals.bind(queue, 1..=1, ()).ok(),
        }
    }
}

/// What a wheel or a stroked surface said since the pointer's last frame.
#[derive(Default)]
struct Scroll {
    x: f64,
    y: f64,
    steps: (i32, i32),
    /// Steps in 120ths, from a wheel that reports less than a notch.
    fine: (i32, i32),
    any: bool,
}

impl Scroll {
    /// The frame's travel, with the sign the host reads: positive moves content right and down.
    fn take(&mut self, scale: f64) -> Option<Wheel> {
        let said = std::mem::take(self);
        if !said.any {
            return None;
        }
        // A wheel reports notches and a distance at once: the notches are what it means.
        Some(if said.fine != (0, 0) {
            Wheel::Lines(-(said.fine.0 as f32) / 120., -(said.fine.1 as f32) / 120.)
        } else if said.steps != (0, 0) {
            Wheel::Lines(-(said.steps.0 as f32), -(said.steps.1 as f32))
        } else {
            Wheel::Pixels((-said.x * scale) as f32, (-said.y * scale) as f32)
        })
    }
}

/// A surface a person works a window by, in the host's names: the window's own (`None`) or a satellite's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct On {
    pub(super) window: u32,
    pub(super) satellite: Option<u32>,
}

/// A pointer that is down, as the compositor has to be told of it to do something with it.
pub(super) struct Grab {
    /// The seat, by its name, and its part in what is dragged.
    pub(super) seat: u32,
    pub(super) device: WlDataDevice,
    /// The surface it is over.
    pub(super) on: On,
    /// The serial it went down with.
    pub(super) serial: u32,
}

/// The physical pixels to a logical unit of a window, by its key.
type Scales<'a> = &'a dyn Fn(u32) -> f64;

/// Where a mouse or a pen works.
///
/// One that is down belongs to the surface it went down on until it is up. Some compositors keep it there themselves.
/// Mutter lets it go from one surface of a window to another while it is down, so that a menu can be pressed, dragged
/// over and let go; the host is told of that as motion over the surface that holds it. Over another window of the run
/// it is still that surface's, but nobody can say where that is, because no window knows where another stands: it is
/// told no motion until the pointer is back or up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Work {
    over: Option<On>,
    held: Option<On>,
    /// It left while it was down, and the compositor has not said yet that it is over another of the surfaces.
    left: bool,
    /// Where it was last told to be, from the corner of the content of the window it is told of. A satellite that moves
    /// under a pointer at rest does not change it, and not every compositor speaks up then.
    at: (f64, f64),
    /// Where it is from the corner of the content of the window it is over: the same place, unless another holds it.
    there: (f64, f64),
}

impl Work {
    /// The surface what it does is told of.
    fn target(&self) -> Option<On> {
        self.held.or(self.over)
    }

    /// Where it is, in the physical pixels of the window it is told of.
    fn place(&self, scale: Scales) -> Point {
        let scale = self.target().map_or(1., |on| scale(on.window));
        physical(self.at, scale)
    }

    fn enter(
        &mut self,
        over: On,
        there: (f64, f64),
        kind: PointerKind,
        scale: Scales,
        to: &mut Reports,
    ) {
        // A surface that is gone from under it says nothing: what it was over is told that it left.
        if let Some(before) = self.over.replace(over)
            && before != over
            && self.held.is_none()
        {
            say_left(to, before, kind, physical(self.at, scale(before.window)));
        }
        self.left = false;
        if self.held.is_some() {
            return self.moved(there, kind, scale, to);
        }
        (self.at, self.there) = (there, there);
        let position = self.place(scale);
        say_over(to, over, Event::PointerEntered { kind, position });
    }

    /// It is at a new place in the window it is over.
    fn moved(&mut self, there: (f64, f64), kind: PointerKind, scale: Scales, to: &mut Reports) {
        self.there = there;
        if let (Some(target), Some(over)) = (self.target(), self.over)
            && target.window == over.window
        {
            self.at = there;
            say_over(
                to,
                target,
                Event::PointerMoved {
                    kind,
                    position: self.place(scale),
                    primary: true,
                },
            );
        }
    }

    /// `alone` is whether the surface is the only one of the run it could be over next.
    fn leave(&mut self, alone: bool, kind: PointerKind, scale: Scales, to: &mut Reports) {
        let position = self.place(scale);
        let Some(over) = self.over.take() else { return };
        if self.held.is_some() && !alone {
            self.left = true;
            return;
        }
        let target = self.held.take().unwrap_or(over);
        say_left(to, target, kind, position);
    }

    fn press(&mut self) {
        if self.held.is_none() {
            self.held = self.over;
        }
    }

    /// The last button came up, and the surface that held it was told.
    fn release(&mut self, kind: PointerKind, scale: Scales, to: &mut Reports) {
        let last = self.place(scale);
        if let (Some(held), Some(over)) = (self.held.take(), self.over)
            && held != over
        {
            say_left(to, held, kind, last);
            self.at = self.there;
            let position = self.place(scale);
            say_over(to, over, Event::PointerEntered { kind, position });
        }
    }

    /// Everything the compositor had to say was read: one that left and came over nothing of the run is gone.
    fn settle(&mut self, kind: PointerKind, scale: Scales, to: &mut Reports) {
        let position = self.place(scale);
        if std::mem::take(&mut self.left)
            && let Some(held) = self.held.take()
        {
            say_left(to, held, kind, position);
        }
    }

    /// The device itself is gone.
    fn end(&mut self, kind: PointerKind, scale: Scales, to: &mut Reports) {
        let position = self.place(scale);
        if let Some(target) = std::mem::take(self).target() {
            say_left(to, target, kind, position);
        }
    }
}

/// The part of a window's frame a mouse is over.
struct Edge {
    window: u32,
    part: Part,
    /// The serial of its arrival, and the shape shown there.
    serial: u32,
    shown: Cursor,
    /// Where it is on that part.
    at: (f64, f64),
}

struct Mouse {
    pointer: WlPointer,
    shape: Option<WpCursorShapeDeviceV1>,
    pinch: Option<ZwpPointerGesturePinchV1>,
    /// The serial of its arrival over a window or a satellite: what a change of cursor names.
    over: Option<u32>,
    work: Work,
    /// How many of its buttons are down since it went down here, and the serial of the first.
    down: u32,
    serial: u32,
    /// The part of a frame it is over instead.
    edge: Option<Edge>,
    scroll: Scroll,
    /// The scale two fingers last reported, while they pinch over the window.
    pinching: Option<f64>,
}

struct Repeat {
    key: u32,
    at: Instant,
}

struct Keys {
    keyboard: WlKeyboard,
    layout: xkb::Keyboard,
    /// The window it is on.
    focused: Option<u32>,
    held: crate::Modifiers,
    /// The pause before a held key is counted again, and between the counts after. `None`: never.
    pace: Option<(Duration, Duration)>,
    repeat: Option<Repeat>,
}

/// A contact that is down, on the surface it landed on.
struct Contact {
    id: i32,
    serial: u32,
    /// Where it is from the corner of the content of that window.
    at: (f64, f64),
    on: On,
    /// It is the one the system follows in that window: the first to land there while none was down on it.
    first: bool,
}

struct Touch {
    touch: WlTouch,
    points: Vec<Contact>,
    /// A contact that landed on the frame of a window, with where it is and whose frame it is.
    frame: Option<(i32, (f64, f64), u32)>,
}

/// What a tablet tool said since its last frame.
enum Stroke {
    /// It arrived: with the serial, and over which of our surfaces.
    In(u32, Option<On>),
    Out,
    Down(u32),
    Up,
    Move(f64, f64),
    Button(u32, u32, bool),
}

struct Pen {
    tool: ZwpTabletToolV2,
    shape: Option<WpCursorShapeDeviceV1>,
    kind: Tool,
    /// The serial of its arrival over a window or a satellite.
    over: Option<u32>,
    work: Work,
    /// The serial its tip went down with.
    serial: u32,
    frame: Vec<Stroke>,
}

/// One person's devices.
pub(super) struct Seat {
    pub(super) name: u32,
    pub(super) seat: WlSeat,
    mouse: Option<Mouse>,
    keys: Option<Keys>,
    touch: Option<Touch>,
    pub(super) text: Option<text::Text>,
    pub(super) data: Option<WlDataDevice>,
    tablet: Option<ZwpTabletSeatV2>,
    pens: Vec<Pen>,
}

impl Seat {
    pub(super) fn new(
        name: u32,
        seat: WlSeat,
        devices: &Devices,
        queue: &QueueHandle<State>,
    ) -> Self {
        Self {
            name,
            mouse: None,
            keys: None,
            touch: None,
            text: devices
                .texts
                .as_ref()
                .map(|texts| text::Text::new(texts.get_text_input(&seat, queue, name))),
            data: devices
                .data
                .as_ref()
                .map(|data| data.get_data_device(&seat, queue, ())),
            tablet: devices
                .tablets
                .as_ref()
                .map(|tablets| tablets.get_tablet_seat(&seat, queue, ())),
            pens: Vec::new(),
            seat,
        }
    }
}

fn say(reports: &mut Reports, window: u32, event: Event<'static>) {
    reports.push_back((window, Report::Event(event)));
}

/// Says what a device did over a window, or over the satellite it is on.
fn say_over(reports: &mut Reports, on: On, event: Event<'static>) {
    let report = match on.satellite {
        Some(key) => Report::Satellite(key, event),
        None => Report::Event(event),
    };
    reports.push_back((on.window, report));
}

fn say_left(reports: &mut Reports, on: On, kind: PointerKind, position: Point) {
    let position = Some(position);
    say_over(reports, on, Event::PointerLeft { kind, position });
}

impl Native {
    /// Which of the window's surfaces `surface` is, if it is one a person works it by.
    fn worked_by(&self, surface: &WlSurface) -> Option<On> {
        let satellite = if surface == self.wl() {
            None
        } else {
            Some(self.satellites.as_ref()?.of(surface)?)
        };
        Some(On {
            window: self.key,
            satellite,
        })
    }

    /// Whether the window is the only surface a person works it by.
    fn alone(&self) -> bool {
        !self.satellites.as_ref().is_some_and(|all| all.any())
    }

    /// Where a place on the surface of `satellite`, or of the window, is from the corner of the window's content.
    pub(super) fn in_window(&self, satellite: Option<u32>, (x, y): (f64, f64)) -> (f64, f64) {
        let (left, top) = match (satellite, &self.satellites) {
            (Some(key), Some(all)) => all.corner(key),
            _ => (0., 0.),
        };
        (x + left, y + top)
    }
}

/// Which window a person works by `surface`, and by which of its surfaces.
pub(super) fn worked<'a>(windows: &'a [Own], surface: &WlSurface) -> Option<(&'a Own, On)> {
    windows
        .iter()
        .find_map(|own| Some((own, own.window.worked_by(surface)?)))
}

fn find(windows: &[Own], key: u32) -> Option<&Own> {
    windows.iter().find(|own| own.window.key == key)
}

/// The frame of the window `key`, if this host paints one.
fn frame_of(windows: &mut [Own], key: u32) -> Option<(&mut super::frame::Frame, &Native)> {
    let own = windows.iter_mut().find(|own| own.window.key == key)?;
    Some((own.frame.as_mut()?, &own.window))
}

/// The scale of the window `key`; a window that is gone is told nothing, so any will do for it.
pub(super) fn scale_of(windows: &[Own], key: u32) -> f64 {
    find(windows, key).map_or(1., |own| own.window.scale())
}

/// Whether the run has one surface to work it by and no other.
fn alone(windows: &[Own]) -> bool {
    matches!(windows, [own] if own.window.alone())
}

/// Shows `cursor` for a device over the window: by name where the compositor draws shapes, else as an image
/// from the theme, handed to `set` with its hot spot.
#[expect(
    clippy::too_many_arguments,
    reason = "the parts of the state a handler holds apart"
)]
fn point(
    cursors: &mut cursor::Cursors,
    services: &Services,
    shape: Option<&WpCursorShapeDeviceV1>,
    device: Device,
    cursor: Cursor,
    scale: u32,
    serial: u32,
    set: impl FnOnce(&WlSurface, i32, i32),
) {
    if let Some(shape) = shape {
        shape.set_shape(serial, cursor::shape(cursor));
    } else if let Some((surface, x, y)) =
        cursors.image(&services.compositor, &services.queue, device, cursor, scale)
    {
        set(&surface, x, y);
    }
}

/// Does what a press or a release on the frame asks, with the press the compositor knows by `serial`.
fn perform(act: Act, window: &Native, seat: &WlSeat, serial: u32, reports: &mut Reports) {
    use crate::host::port::Window;
    match act {
        Act::Move => window.toplevel._move(seat, serial),
        Act::Resize(edge) => window.toplevel.resize(seat, serial, edge),
        Act::Menu(x, y) => window.toplevel.show_window_menu(seat, serial, x, y),
        Act::Close => say(reports, window.key, Event::Close),
        Act::Maximize => window.set_maximized(!window.is_maximized()),
        Act::Minimize => window.minimize(),
    }
}

impl State {
    /// The press in progress, which lets the compositor move or resize the window with it.
    pub(super) fn press(&self) -> Option<(WlSeat, u32)> {
        self.pressed.clone()
    }

    /// The latest thing a person did, which a request for focus follows.
    pub(super) fn latest(&self) -> Option<(WlSeat, u32)> {
        self.input.clone()
    }

    /// The press of `pointer` in the window `key`, while it is down.
    pub(super) fn grab(&self, key: u32, pointer: PointerKind) -> Option<Grab> {
        let held = |work: &Work| work.held.filter(|on| on.window == key).and(work.over);
        self.seats.iter().find_map(|seat| {
            let (on, serial) = match pointer {
                PointerKind::Mouse => {
                    let mouse = seat.mouse.as_ref()?;
                    (held(&mouse.work)?, mouse.serial)
                }
                PointerKind::Touch(id) => {
                    let mut contacts = seat.touch.as_ref()?.points.iter();
                    let contact =
                        contacts.find(|one| one.id as usize == id && one.on.window == key)?;
                    (contact.on, contact.serial)
                }
                PointerKind::Pen(kind) => {
                    let mut pens = seat.pens.iter().filter(|pen| pen.kind == kind);
                    pens.find_map(|pen| Some((held(&pen.work)?, pen.serial)))?
                }
                PointerKind::Unknown => return None,
            };
            Some(Grab {
                seat: seat.name,
                device: seat.data.clone()?,
                on,
                serial,
            })
        })
    }

    /// A contact or a pen that was down is the compositor's from now on: what it does is not told any more, not even
    /// that it lifts. Of a mouse the compositor says so itself.
    pub(super) fn lose_pointer(&mut self, name: u32, pointer: PointerKind) {
        let Some(seat) = self.seats.iter_mut().find(|seat| seat.name == name) else {
            return;
        };
        let scale: Scales = &|key| scale_of(&self.windows, key);
        match pointer {
            PointerKind::Touch(id) => {
                let Some(touch) = &mut seat.touch else { return };
                if let Some(at) = touch.points.iter().position(|one| one.id as usize == id) {
                    let contact = touch.points.remove(at);
                    let position = physical(contact.at, scale(contact.on.window));
                    say_left(&mut self.reports, contact.on, pointer, position);
                }
            }
            PointerKind::Pen(kind) => {
                for pen in seat.pens.iter_mut().filter(|pen| pen.kind == kind) {
                    pen.over = None;
                    pen.work.end(pointer, scale, &mut self.reports);
                }
            }
            PointerKind::Mouse | PointerKind::Unknown => {}
        }
    }

    /// Shows the cursor the host last asked for in the window `key` on every device that works it.
    pub(super) fn show_cursor(&mut self, key: u32) {
        let Some(own) = find(&self.windows, key) else {
            return;
        };
        let scale = own.window.shared().scale;
        let works = |work: &Work| work.target().is_some_and(|on| on.window == key);
        for seat in &self.seats {
            if let Some(mouse) = &seat.mouse
                && let Some(serial) = mouse.over
                && works(&mouse.work)
            {
                point(
                    &mut self.cursors,
                    &self.services,
                    mouse.shape.as_ref(),
                    Device::Pointer,
                    own.cursor,
                    scale,
                    serial,
                    |surface, x, y| mouse.pointer.set_cursor(serial, Some(surface), x, y),
                );
            }
            for pen in &seat.pens {
                if let Some(serial) = pen.over
                    && works(&pen.work)
                {
                    point(
                        &mut self.cursors,
                        &self.services,
                        pen.shape.as_ref(),
                        Device::Tool,
                        own.cursor,
                        scale,
                        serial,
                        |surface, x, y| pen.tool.set_cursor(serial, Some(surface), x, y),
                    );
                }
            }
        }
    }

    /// Tells the host of a mouse or a pen that left while it was down, once everything the compositor said was read.
    pub(super) fn settle_pointers(&mut self) {
        let scale: Scales = &|key| scale_of(&self.windows, key);
        for seat in &mut self.seats {
            if let Some(mouse) = &mut seat.mouse
                && mouse.work.left
            {
                mouse
                    .work
                    .settle(PointerKind::Mouse, scale, &mut self.reports);
                mouse.down = 0;
            }
            for pen in &mut seat.pens {
                let kind = PointerKind::Pen(pen.kind);
                pen.work.settle(kind, scale, &mut self.reports);
            }
        }
    }

    /// Reads what the keyboards put off until there was time for it ([`xkb::Keyboard::warm`]).
    pub(super) fn warm_keyboards(&mut self) {
        for seat in &mut self.seats {
            if let Some(keys) = &mut seat.keys
                && keys.layout.cold()
            {
                keys.layout.warm();
            }
        }
    }

    /// When the next held key is counted again, if one is held.
    pub(super) fn next_repeat(&self) -> Option<Instant> {
        self.seats
            .iter()
            .filter_map(|seat| seat.keys.as_ref()?.repeat.as_ref())
            .map(|repeat| repeat.at)
            .min()
    }

    /// Counts again each held key whose time has come.
    pub(super) fn repeat_keys(&mut self, now: Instant) {
        for seat in &mut self.seats {
            let Some(keys) = &mut seat.keys else { continue };
            let (Some(repeat), Some((_, gap))) = (&mut keys.repeat, keys.pace) else {
                continue;
            };
            if repeat.at > now {
                continue;
            }
            // One count for each turn of the loop: a loop that was held up does not pour out the counts it missed.
            repeat.at = (repeat.at + gap).max(now);
            let stroke = keys.layout.key(repeat.key, Change::Repeat);
            if let Some(window) = keys.focused {
                let report = Report::Key {
                    stroke,
                    repeat: true,
                    pressed: true,
                };
                self.reports.push_back((window, report));
            }
        }
    }

    /// Lets go of a seat the compositor withdrew, and says what the window lost with it.
    pub(super) fn seat_gone(&mut self, mut seat: Seat) {
        self.drag_loses(seat.name);
        self.drop_mouse(&mut seat);
        self.drop_keys(&mut seat);
        self.drop_touch(&mut seat);
        for mut pen in seat.pens.drain(..) {
            let scale: Scales = &|key| scale_of(&self.windows, key);
            pen.work
                .end(PointerKind::Pen(pen.kind), scale, &mut self.reports);
            if let Some(shape) = pen.shape {
                shape.destroy();
            }
            pen.tool.destroy();
        }
        if let Some(text) = seat.text.take() {
            text.destroy();
        }
        if let Some(data) = seat.data.take()
            && data.version() >= 2
        {
            data.release();
        }
        if let Some(tablet) = seat.tablet.take() {
            tablet.destroy();
        }
        for held in [&mut self.pressed, &mut self.input] {
            if held.as_ref().is_some_and(|(of, _)| *of == seat.seat) {
                *held = None;
            }
        }
        if seat.seat.version() >= 5 {
            seat.seat.release();
        }
    }

    fn drop_mouse(&mut self, seat: &mut Seat) {
        let Some(mut mouse) = seat.mouse.take() else {
            return;
        };
        let scale: Scales = &|key| scale_of(&self.windows, key);
        mouse.work.end(PointerKind::Mouse, scale, &mut self.reports);
        if let Some(shape) = mouse.shape {
            shape.destroy();
        }
        if let Some(pinch) = mouse.pinch {
            pinch.destroy();
        }
        if mouse.pointer.version() >= 3 {
            mouse.pointer.release();
        }
    }

    fn drop_keys(&mut self, seat: &mut Seat) {
        let Some(keys) = seat.keys.take() else { return };
        if let Some(window) = keys.focused {
            say(&mut self.reports, window, Event::Focused(false));
        }
        if keys.keyboard.version() >= 3 {
            keys.keyboard.release();
        }
    }

    fn drop_touch(&mut self, seat: &mut Seat) {
        let Some(touch) = seat.touch.take() else {
            return;
        };
        for contact in touch.points {
            say_left(
                &mut self.reports,
                contact.on,
                PointerKind::Touch(contact.id as usize),
                physical(contact.at, scale_of(&self.windows, contact.on.window)),
            );
        }
        if touch.touch.version() >= 3 {
            touch.touch.release();
        }
    }
}

/// A place from the corner of the window's content, in the physical pixels the port speaks.
fn physical((x, y): (f64, f64), scale: f64) -> Point {
    ((x * scale) as f32, (y * scale) as f32)
}

impl Dispatch<WlSeat, u32> for State {
    fn event(
        state: &mut Self,
        wl: &WlSeat,
        event: wl_seat::Event,
        name: &u32,
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(has),
        } = event
        else {
            return;
        };
        let Some(at) = state.seats.iter().position(|seat| seat.name == *name) else {
            return;
        };
        // Taken out while its devices change, so that what the window loses can be said.
        let mut seat = state.seats.remove(at);
        if !has.contains(wl_seat::Capability::Pointer) {
            state.drop_mouse(&mut seat);
        } else if seat.mouse.is_none() {
            let pointer = wl.get_pointer(queue, *name);
            seat.mouse = Some(Mouse {
                shape: state
                    .devices
                    .shapes
                    .as_ref()
                    .map(|shapes| shapes.get_pointer(&pointer, queue, ())),
                pinch: state
                    .devices
                    .gestures
                    .as_ref()
                    .map(|gestures| gestures.get_pinch_gesture(&pointer, queue, *name)),
                pointer,
                over: None,
                work: Work::default(),
                down: 0,
                serial: 0,
                edge: None,
                scroll: Scroll::default(),
                pinching: None,
            });
        }
        if !has.contains(wl_seat::Capability::Keyboard) {
            state.drop_keys(&mut seat);
        } else if seat.keys.is_none() {
            seat.keys = Some(Keys {
                keyboard: wl.get_keyboard(queue, *name),
                layout: xkb::Keyboard::new(),
                focused: None,
                held: Default::default(),
                // What compositors and the X server count by where they do not say.
                pace: Some((Duration::from_millis(200), Duration::from_millis(40))),
                repeat: None,
            });
        }
        if !has.contains(wl_seat::Capability::Touch) {
            state.drop_touch(&mut seat);
        } else if seat.touch.is_none() {
            seat.touch = Some(Touch {
                touch: wl.get_touch(queue, *name),
                points: Vec::new(),
                frame: None,
            });
        }
        state.seats.insert(at, seat);
    }
}

impl Dispatch<WlPointer, u32> for State {
    fn event(
        state: &mut Self,
        pointer: &WlPointer,
        event: wl_pointer::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(seat) = state.seats.iter_mut().find(|seat| seat.name == *name) else {
            return;
        };
        let Some(mouse) = &mut seat.mouse else { return };
        let away = match &event {
            wl_pointer::Event::Enter { .. } => Some(false),
            wl_pointer::Event::Leave { .. } => Some(true),
            _ => None,
        };
        // A frame groups what one movement of the device said. An old compositor sends none, and each report
        // of a wheel stands alone.
        let whole = match &event {
            wl_pointer::Event::Frame => true,
            wl_pointer::Event::Axis { .. } | wl_pointer::Event::AxisStop { .. } => {
                pointer.version() < 5
            }
            _ => false,
        };
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                let at = (surface_x, surface_y);
                mouse.over = None;
                mouse.edge = None;
                if let Some((own, on)) = worked(&state.windows, &surface) {
                    mouse.over = Some(serial);
                    mouse.work.enter(
                        on,
                        own.window.in_window(on.satellite, at),
                        PointerKind::Mouse,
                        &|key| scale_of(&state.windows, key),
                        &mut state.reports,
                    );
                    // A pointer arrives with the shape of whatever it left: it is always given the one of the window
                    // it works.
                    let works = mouse.work.target().map_or(on.window, |on| on.window);
                    point(
                        &mut state.cursors,
                        &state.services,
                        mouse.shape.as_ref(),
                        Device::Pointer,
                        find(&state.windows, works).map_or(own.cursor, |own| own.cursor),
                        own.window.shared().scale,
                        serial,
                        |surface, x, y| pointer.set_cursor(serial, Some(surface), x, y),
                    );
                } else if let Some((window, part)) = state.windows.iter().find_map(|own| {
                    let part = own.frame.as_ref()?.part(&surface)?;
                    Some((own.window.key, part))
                }) && let Some((frame, native)) = frame_of(&mut state.windows, window)
                {
                    let shown = frame.point(part, at);
                    mouse.edge = Some(Edge {
                        window,
                        part,
                        serial,
                        shown,
                        at,
                    });
                    point(
                        &mut state.cursors,
                        &state.services,
                        mouse.shape.as_ref(),
                        Device::Pointer,
                        shown,
                        native.shared().scale,
                        serial,
                        |surface, x, y| pointer.set_cursor(serial, Some(surface), x, y),
                    );
                }
            }
            wl_pointer::Event::Leave { .. } => {
                mouse.scroll = Scroll::default();
                if let Some(edge) = mouse.edge.take()
                    && let Some((frame, _)) = frame_of(&mut state.windows, edge.window)
                {
                    frame.leave();
                }
                mouse.over = None;
                mouse.work.leave(
                    alone(&state.windows),
                    PointerKind::Mouse,
                    &|key| scale_of(&state.windows, key),
                    &mut state.reports,
                );
                if mouse.work.held.is_none() {
                    mouse.down = 0;
                }
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                let at = (surface_x, surface_y);
                if let Some(edge) = &mut mouse.edge
                    && let Some((frame, native)) = frame_of(&mut state.windows, edge.window)
                {
                    edge.at = at;
                    let cursor = frame.point(edge.part, at);
                    if cursor != edge.shown {
                        edge.shown = cursor;
                        let serial = edge.serial;
                        point(
                            &mut state.cursors,
                            &state.services,
                            mouse.shape.as_ref(),
                            Device::Pointer,
                            cursor,
                            native.shared().scale,
                            serial,
                            |surface, x, y| pointer.set_cursor(serial, Some(surface), x, y),
                        );
                    }
                }
                if mouse.over.is_some()
                    && let Some(over) = mouse.work.over
                    && let Some(own) = find(&state.windows, over.window)
                {
                    mouse.work.moved(
                        own.window.in_window(over.satellite, at),
                        PointerKind::Mouse,
                        &|key| scale_of(&state.windows, key),
                        &mut state.reports,
                    );
                }
            }
            wl_pointer::Event::Button {
                serial,
                button,
                state: change,
                ..
            } => {
                let pressed = change == WEnum::Value(wl_pointer::ButtonState::Pressed);
                state.input = Some((seat.seat.clone(), serial));
                if pressed {
                    state.pressed = state.input.clone();
                }
                if let Some(edge) = &mouse.edge
                    && let Some((frame, native)) = frame_of(&mut state.windows, edge.window)
                {
                    let act = match (button, pressed) {
                        (LEFT, true) => frame.press(edge.part, edge.at, Instant::now()),
                        (LEFT, false) => frame.release(edge.at),
                        (RIGHT, true) => frame.menu(edge.part, edge.at),
                        _ => None,
                    };
                    if let Some(act) = act {
                        perform(act, native, &seat.seat, serial, &mut state.reports);
                    }
                }
                if mouse.over.is_some() {
                    if pressed {
                        mouse.work.press();
                        if mouse.down == 0 {
                            mouse.serial = serial;
                        }
                        mouse.down += 1;
                    }
                    let scale: Scales = &|key| scale_of(&state.windows, key);
                    if let Some(target) = mouse.work.target() {
                        say_over(
                            &mut state.reports,
                            target,
                            Event::Button {
                                button: match button {
                                    LEFT => Button::Contact(PointerKind::Mouse),
                                    RIGHT => Button::Secondary(PointerKind::Mouse),
                                    other => Button::Other(PointerKind::Mouse, named(other)),
                                },
                                pressed,
                                position: mouse.work.place(scale),
                                primary: true,
                            },
                        );
                    }
                    if !pressed {
                        mouse.down = mouse.down.saturating_sub(1);
                        if mouse.down == 0 {
                            mouse
                                .work
                                .release(PointerKind::Mouse, scale, &mut state.reports);
                        }
                    }
                }
            }
            wl_pointer::Event::Axis {
                axis: WEnum::Value(axis),
                value,
                ..
            } => {
                match axis {
                    wl_pointer::Axis::HorizontalScroll => mouse.scroll.x += value,
                    _ => mouse.scroll.y += value,
                }
                mouse.scroll.any = true;
            }
            wl_pointer::Event::AxisDiscrete {
                axis: WEnum::Value(axis),
                discrete,
            } => {
                match axis {
                    wl_pointer::Axis::HorizontalScroll => mouse.scroll.steps.0 += discrete,
                    _ => mouse.scroll.steps.1 += discrete,
                }
                mouse.scroll.any = true;
            }
            wl_pointer::Event::AxisValue120 {
                axis: WEnum::Value(axis),
                value120,
            } => {
                match axis {
                    wl_pointer::Axis::HorizontalScroll => mouse.scroll.fine.0 += value120,
                    _ => mouse.scroll.fine.1 += value120,
                }
                mouse.scroll.any = true;
            }
            // Fingers lifted: said as a stroke of no length, which ends the scroll.
            wl_pointer::Event::AxisStop { .. } => mouse.scroll.any = true,
            _ => {}
        }
        if whole {
            let target = mouse.work.target();
            let scale = target.map_or(1., |on| scale_of(&state.windows, on.window));
            if let Some(travel) = mouse.scroll.take(scale)
                && mouse.over.is_some()
                && let Some(target) = target
            {
                say_over(&mut state.reports, target, Event::Wheel(travel));
            }
        }
        if let Some(away) = away {
            state.drag_mouse(*name, away);
        }
    }
}

impl Dispatch<ZwpPointerGesturePinchV1, u32> for State {
    fn event(
        state: &mut Self,
        _: &ZwpPointerGesturePinchV1,
        event: zwp_pointer_gesture_pinch_v1::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(mouse) = state
            .seats
            .iter_mut()
            .find(|seat| seat.name == *name)
            .and_then(|seat| seat.mouse.as_mut())
        else {
            return;
        };
        let (pinch, turn, phase) = match event {
            // Two fingers, over the window or a satellite: the host's gesture is a pinch of two contacts.
            zwp_pointer_gesture_pinch_v1::Event::Begin {
                surface, fingers, ..
            } if fingers == 2 && worked(&state.windows, &surface).is_some() => {
                mouse.pinching = Some(1.);
                (0., 0., GesturePhase::Start)
            }
            zwp_pointer_gesture_pinch_v1::Event::Update {
                scale, rotation, ..
            } => {
                let Some(last) = mouse.pinching.replace(scale) else {
                    return;
                };
                // The compositor turns clockwise in degrees, as a scene does in radians.
                (
                    (scale - last) as f32,
                    rotation.to_radians() as f32,
                    GesturePhase::Update,
                )
            }
            zwp_pointer_gesture_pinch_v1::Event::End { cancelled, .. } => {
                if mouse.pinching.take().is_none() {
                    return;
                }
                let phase = if cancelled == 0 {
                    GesturePhase::End
                } else {
                    GesturePhase::Cancel
                };
                (0., 0., phase)
            }
            _ => return,
        };
        let Some(target) = mouse.work.target() else {
            return;
        };
        say_over(
            &mut state.reports,
            target,
            Event::Pinch {
                delta: pinch,
                phase,
            },
        );
        say_over(
            &mut state.reports,
            target,
            Event::Rotation { delta: turn, phase },
        );
    }
}

impl Dispatch<WlKeyboard, u32> for State {
    fn event(
        state: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(seat) = state.seats.iter_mut().find(|seat| seat.name == *name) else {
            return;
        };
        let Some(keys) = &mut seat.keys else { return };
        match event {
            wl_keyboard::Event::Keymap { format, fd, size } => {
                if format != WEnum::Value(wl_keyboard::KeymapFormat::XkbV1) {
                    keys.layout.clear();
                    return;
                }
                // Read from its start whatever another holder of the same file has read: the compositor may
                // hand one file to every client.
                let mut text = vec![0; size as usize];
                let file = std::fs::File::from(fd);
                match std::os::unix::fs::FileExt::read_exact_at(&file, &mut text, 0) {
                    Ok(()) => keys.layout.keymap(text),
                    Err(error) => {
                        log::warn!("keymap not read: {error}");
                        keys.layout.clear();
                    }
                }
            }
            wl_keyboard::Event::Enter {
                serial, surface, ..
            } => {
                state.input = Some((seat.seat.clone(), serial));
                let on = state.windows.iter().find(|own| *own.window.wl() == surface);
                keys.focused = on.map(|own| own.window.key);
                if let Some(window) = keys.focused {
                    say(&mut state.reports, window, Event::Focused(true));
                }
            }
            wl_keyboard::Event::Leave { .. } => {
                keys.repeat = None;
                let held = std::mem::take(&mut keys.held);
                if let Some(window) = keys.focused.take() {
                    say(&mut state.reports, window, Event::Focused(false));
                    // The keys held are no longer this window's to know.
                    if held != Default::default() {
                        let none = Event::Modifiers(Default::default());
                        say(&mut state.reports, window, none);
                    }
                }
            }
            wl_keyboard::Event::Key {
                serial,
                key,
                state: change,
                ..
            } => {
                state.input = Some((seat.seat.clone(), serial));
                let pressed = change == WEnum::Value(wl_keyboard::KeyState::Pressed);
                if pressed {
                    // A key that repeats takes the count from the one before it; one that does not, a modifier,
                    // leaves the held key counting.
                    if let Some((delay, _)) = keys.pace
                        && keys.layout.repeats(key)
                    {
                        keys.repeat = Some(Repeat {
                            key,
                            at: Instant::now() + delay,
                        });
                    }
                } else if keys.repeat.as_ref().is_some_and(|repeat| repeat.key == key) {
                    keys.repeat = None;
                }
                let change = if pressed {
                    Change::Press
                } else {
                    Change::Release
                };
                let stroke = keys.layout.key(key, change);
                if let Some(window) = keys.focused {
                    let report = Report::Key {
                        stroke,
                        repeat: false,
                        pressed,
                    };
                    state.reports.push_back((window, report));
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                let held = keys
                    .layout
                    .modifiers(mods_depressed, mods_latched, mods_locked, group);
                if held != keys.held {
                    keys.held = held;
                    if let Some(window) = keys.focused {
                        say(&mut state.reports, window, Event::Modifiers(held));
                    }
                }
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                keys.pace = (rate > 0).then(|| {
                    (
                        Duration::from_millis(delay.max(0) as u64),
                        Duration::from_secs_f64(1. / f64::from(rate)),
                    )
                });
                if keys.pace.is_none() {
                    keys.repeat = None;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlTouch, u32> for State {
    fn event(
        state: &mut Self,
        _: &WlTouch,
        event: wl_touch::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(seat) = state.seats.iter_mut().find(|seat| seat.name == *name) else {
            return;
        };
        let Some(touch) = &mut seat.touch else { return };
        let kind = |id: i32| PointerKind::Touch(id as usize);
        // A contact on a frame presses it as the pointer's button does, and is no contact of a scene's.
        match &event {
            wl_touch::Event::Down {
                serial,
                surface,
                id,
                x,
                y,
                ..
            } if worked(&state.windows, surface).is_none() => {
                if let Some((window, part)) = state.windows.iter().find_map(|own| {
                    let part = own.frame.as_ref()?.part(surface)?;
                    Some((own.window.key, part))
                }) && let Some((frame, native)) = frame_of(&mut state.windows, window)
                {
                    touch.frame = Some((*id, (*x, *y), window));
                    if let Some(act) = frame.press(part, (*x, *y), Instant::now()) {
                        perform(act, native, &seat.seat, *serial, &mut state.reports);
                    }
                }
                return;
            }
            wl_touch::Event::Motion { id, x, y, .. } => {
                if let Some((held, at, _)) = &mut touch.frame
                    && held == id
                {
                    *at = (*x, *y);
                    return;
                }
            }
            wl_touch::Event::Up { serial, id, .. } => {
                if let Some((_, at, window)) = touch.frame.take_if(|(held, ..)| held == id) {
                    if let Some((frame, native)) = frame_of(&mut state.windows, window) {
                        if let Some(act) = frame.release(at) {
                            perform(act, native, &seat.seat, *serial, &mut state.reports);
                        }
                        frame.leave();
                    }
                    return;
                }
            }
            wl_touch::Event::Cancel => {
                if let Some((.., window)) = touch.frame.take()
                    && let Some((frame, _)) = frame_of(&mut state.windows, window)
                {
                    frame.leave();
                }
            }
            _ => {}
        }
        match event {
            wl_touch::Event::Down {
                serial,
                surface,
                id,
                x,
                y,
                ..
            } => {
                let Some((own, on)) = worked(&state.windows, &surface) else {
                    return;
                };
                touch.points.retain(|known| known.id != id);
                let contact = Contact {
                    id,
                    serial,
                    at: own.window.in_window(on.satellite, (x, y)),
                    on,
                    first: touch.points.iter().all(|one| one.on.window != on.window),
                };
                state.input = Some((seat.seat.clone(), serial));
                state.pressed = state.input.clone();
                let position = physical(contact.at, own.window.scale());
                say_over(
                    &mut state.reports,
                    on,
                    Event::PointerEntered {
                        kind: kind(id),
                        position,
                    },
                );
                say_over(
                    &mut state.reports,
                    on,
                    Event::Button {
                        button: Button::Contact(kind(id)),
                        pressed: true,
                        position,
                        primary: contact.first,
                    },
                );
                touch.points.push(contact);
            }
            wl_touch::Event::Motion { id, x, y, .. } => {
                let Some(contact) = touch.points.iter_mut().find(|known| known.id == id) else {
                    return;
                };
                let Some(own) = find(&state.windows, contact.on.window) else {
                    return;
                };
                contact.at = own.window.in_window(contact.on.satellite, (x, y));
                say_over(
                    &mut state.reports,
                    contact.on,
                    Event::PointerMoved {
                        kind: kind(id),
                        position: physical(contact.at, own.window.scale()),
                        primary: contact.first,
                    },
                );
            }
            wl_touch::Event::Up { id, .. } => {
                let Some(index) = touch.points.iter().position(|known| known.id == id) else {
                    return;
                };
                let contact = touch.points.remove(index);
                let scale = scale_of(&state.windows, contact.on.window);
                let position = physical(contact.at, scale);
                say_over(
                    &mut state.reports,
                    contact.on,
                    Event::Button {
                        button: Button::Contact(kind(id)),
                        pressed: false,
                        position,
                        primary: contact.first,
                    },
                );
                say_left(&mut state.reports, contact.on, kind(id), position);
            }
            // The compositor took the contacts for a gesture of its own: they leave without lifting.
            wl_touch::Event::Cancel => {
                for contact in touch.points.drain(..) {
                    let scale = scale_of(&state.windows, contact.on.window);
                    let position = physical(contact.at, scale);
                    say_left(&mut state.reports, contact.on, kind(contact.id), position);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpTabletSeatV2, ()> for State {
    fn event(
        state: &mut Self,
        tablet: &ZwpTabletSeatV2,
        event: zwp_tablet_seat_v2::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let zwp_tablet_seat_v2::Event::ToolAdded { id } = event
            && let Some(seat) = state
                .seats
                .iter_mut()
                .find(|seat| seat.tablet.as_ref() == Some(tablet))
        {
            seat.pens.push(Pen {
                shape: state
                    .devices
                    .shapes
                    .as_ref()
                    .map(|shapes| shapes.get_tablet_tool_v2(&id, queue, ())),
                tool: id,
                kind: Tool::Pen,
                over: None,
                work: Work::default(),
                serial: 0,
                frame: Vec::new(),
            });
        }
    }

    event_created_child!(State, ZwpTabletSeatV2, [
        zwp_tablet_seat_v2::EVT_TABLET_ADDED_OPCODE => (ZwpTabletV2, ()),
        zwp_tablet_seat_v2::EVT_TOOL_ADDED_OPCODE => (ZwpTabletToolV2, ()),
        zwp_tablet_seat_v2::EVT_PAD_ADDED_OPCODE => (ZwpTabletPadV2, ()),
    ]);
}

impl Dispatch<ZwpTabletToolV2, ()> for State {
    fn event(
        state: &mut Self,
        tool: &ZwpTabletToolV2,
        event: zwp_tablet_tool_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_tablet_tool_v2::{ButtonState, Event as Said, Type};
        let Some(seat) = state
            .seats
            .iter_mut()
            .find(|seat| seat.pens.iter().any(|pen| pen.tool == *tool))
        else {
            return;
        };
        let Some(index) = seat.pens.iter().position(|pen| pen.tool == *tool) else {
            return;
        };
        let pen = &mut seat.pens[index];
        match event {
            Said::Type {
                tool_type: WEnum::Value(kind),
            } => {
                pen.kind = match kind {
                    Type::Pen => Tool::Pen,
                    Type::Eraser => Tool::Eraser,
                    Type::Brush => Tool::Brush,
                    Type::Pencil => Tool::Pencil,
                    Type::Airbrush => Tool::Airbrush,
                    Type::Finger => Tool::Finger,
                    Type::Mouse => Tool::Mouse,
                    Type::Lens => Tool::Lens,
                    _ => Tool::Other,
                }
            }
            Said::ProximityIn {
                serial, surface, ..
            } => {
                let on = worked(&state.windows, &surface).map(|(_, on)| on);
                pen.frame.push(Stroke::In(serial, on));
            }
            Said::ProximityOut => pen.frame.push(Stroke::Out),
            Said::Down { serial } => pen.frame.push(Stroke::Down(serial)),
            Said::Up => pen.frame.push(Stroke::Up),
            Said::Motion { x, y } => pen.frame.push(Stroke::Move(x, y)),
            Said::Button {
                serial,
                button,
                state: change,
            } => pen.frame.push(Stroke::Button(
                serial,
                button,
                change == WEnum::Value(ButtonState::Pressed),
            )),
            Said::Removed => {
                let mut pen = seat.pens.remove(index);
                pen.work.end(
                    PointerKind::Pen(pen.kind),
                    &|key| scale_of(&state.windows, key),
                    &mut state.reports,
                );
                if let Some(shape) = pen.shape {
                    shape.destroy();
                }
                pen.tool.destroy();
            }
            // What the tool said since its last frame holds together: it is told in the order it was said.
            Said::Frame { .. } => {
                let kind = PointerKind::Pen(pen.kind);
                let windows = &state.windows;
                let scale: Scales = &|key| scale_of(windows, key);
                let frame = std::mem::take(&mut pen.frame);
                // A tool that arrives says where only after saying that it did.
                let arrives = match frame.first() {
                    Some(Stroke::In(..)) => frame.iter().find_map(|stroke| match stroke {
                        Stroke::Move(x, y) => Some((*x, *y)),
                        _ => None,
                    }),
                    _ => None,
                };
                for stroke in frame {
                    if let Stroke::In(serial, on) = stroke {
                        pen.over = on.map(|_| serial);
                        if let Some(on) = on
                            && let Some(own) = find(windows, on.window)
                        {
                            let there = arrives.map_or(pen.work.there, |at| {
                                own.window.in_window(on.satellite, at)
                            });
                            pen.work.enter(on, there, kind, scale, &mut state.reports);
                            let works = pen.work.target().map_or(on.window, |on| on.window);
                            point(
                                &mut state.cursors,
                                &state.services,
                                pen.shape.as_ref(),
                                Device::Tool,
                                find(windows, works).map_or(own.cursor, |own| own.cursor),
                                own.window.shared().scale,
                                serial,
                                |surface, x, y| tool.set_cursor(serial, Some(surface), x, y),
                            );
                        }
                        continue;
                    }
                    if pen.over.is_none() {
                        continue;
                    }
                    let Some(target) = pen.work.target() else {
                        continue;
                    };
                    let press = |button, pressed, position| Event::Button {
                        button,
                        pressed,
                        position,
                        primary: true,
                    };
                    let position = pen.work.place(scale);
                    match stroke {
                        Stroke::In(..) => {}
                        Stroke::Out => {
                            pen.over = None;
                            pen.work
                                .leave(alone(windows), kind, scale, &mut state.reports);
                        }
                        Stroke::Move(x, y) => {
                            if let Some(over) = pen.work.over
                                && let Some(own) = find(windows, over.window)
                            {
                                let there = own.window.in_window(over.satellite, (x, y));
                                pen.work.moved(there, kind, scale, &mut state.reports);
                            }
                        }
                        Stroke::Down(serial) => {
                            // The tip is a press the compositor will move or resize the window by.
                            state.input = Some((seat.seat.clone(), serial));
                            state.pressed = state.input.clone();
                            pen.serial = serial;
                            pen.work.press();
                            let down = press(Button::Contact(kind), true, position);
                            say_over(&mut state.reports, target, down);
                        }
                        Stroke::Up => {
                            let up = press(Button::Contact(kind), false, position);
                            say_over(&mut state.reports, target, up);
                            pen.work.release(kind, scale, &mut state.reports);
                        }
                        // The tip presses; the lower button of the barrel asks for a menu, as a mouse's right
                        // button does; the others are not routed.
                        Stroke::Button(serial, button, pressed) => {
                            state.input = Some((seat.seat.clone(), serial));
                            let button = if button == STYLUS {
                                Button::Secondary(kind)
                            } else {
                                Button::Other(kind, named(button))
                            };
                            let change = press(button, pressed, position);
                            say_over(&mut state.reports, target, change);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpTabletV2, ()> for State {
    fn event(
        _: &mut Self,
        tablet: &ZwpTabletV2,
        event: zwp_tablet_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_tablet_v2::Event::Removed = event {
            tablet.destroy();
        }
    }
}

// The buttons, rings and strips beside a tablet's surface are not input a scene routes. Their objects are taken
// because the compositor creates them whether or not anyone listens.
impl Dispatch<ZwpTabletPadV2, ()> for State {
    fn event(
        _: &mut Self,
        pad: &ZwpTabletPadV2,
        event: zwp_tablet_pad_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_tablet_pad_v2::Event::Removed = event {
            pad.destroy();
        }
    }

    event_created_child!(State, ZwpTabletPadV2, [
        zwp_tablet_pad_v2::EVT_GROUP_OPCODE => (ZwpTabletPadGroupV2, ()),
    ]);
}

impl Dispatch<ZwpTabletPadGroupV2, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwpTabletPadGroupV2,
        _: zwp_tablet_pad_group_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(State, ZwpTabletPadGroupV2, [
        zwp_tablet_pad_group_v2::EVT_RING_OPCODE => (ZwpTabletPadRingV2, ()),
        zwp_tablet_pad_group_v2::EVT_STRIP_OPCODE => (ZwpTabletPadStripV2, ()),
    ]);
}

delegate_noop!(State: ignore ZwpTabletPadRingV2);
delegate_noop!(State: ignore ZwpTabletPadStripV2);
delegate_noop!(State: ZwpTabletManagerV2);
delegate_noop!(State: ZwpPointerGesturesV1);
delegate_noop!(State: ZwpTextInputManagerV3);

#[cfg(test)]
mod tests {
    use super::*;

    fn scroll(change: impl FnOnce(&mut Scroll)) -> Option<Wheel> {
        let mut scroll = Scroll::default();
        change(&mut scroll);
        scroll.take(1.5)
    }

    /// What the host is told: over which surface of which window, and what.
    fn told(reports: Reports) -> Vec<(u32, Option<u32>, &'static str)> {
        reports
            .into_iter()
            .map(|(window, report)| match report {
                Report::Event(event) => (window, None, name(&event)),
                Report::Satellite(key, event) => (window, Some(key), name(&event)),
                _ => unreachable!("only a pointer works here"),
            })
            .collect()
    }

    fn name(event: &Event) -> &'static str {
        match event {
            Event::PointerEntered { .. } => "entered",
            Event::PointerMoved { .. } => "moved",
            Event::PointerLeft { .. } => "left",
            _ => "other",
        }
    }

    const MOUSE: PointerKind = PointerKind::Mouse;
    const AT: (f64, f64) = (1., 1.);
    /// The first window has two pixels to a unit, every other one.
    const SCALE: Scales = &|key| if key == 0 { 2. } else { 1. };
    const WINDOW: On = On {
        window: 0,
        satellite: None,
    };
    const PALETTE: On = On {
        window: 0,
        satellite: Some(7),
    };
    const OTHER: On = On {
        window: 3,
        satellite: None,
    };

    #[test]
    fn a_pointer_that_is_down_stays_with_the_surface_it_went_down_on() {
        let (mut work, mut to) = (Work::default(), Reports::new());
        work.enter(PALETTE, AT, MOUSE, SCALE, &mut to);
        work.press();
        // A compositor that lets it go to another surface of the window says so in two steps.
        work.leave(false, MOUSE, SCALE, &mut to);
        work.enter(WINDOW, AT, MOUSE, SCALE, &mut to);
        work.settle(MOUSE, SCALE, &mut to);
        assert_eq!(work.target(), Some(PALETTE));
        // Let go there, it is over that one from now on.
        work.release(MOUSE, SCALE, &mut to);
        assert_eq!(work.target(), Some(WINDOW));
        assert_eq!(
            told(to),
            [
                (0, Some(7), "entered"),
                (0, Some(7), "moved"),
                (0, Some(7), "left"),
                (0, None, "entered")
            ]
        );
    }

    #[test]
    fn a_pointer_that_is_down_is_told_no_place_while_it_is_over_another_window() {
        let (mut work, mut to) = (Work::default(), Reports::new());
        work.enter(WINDOW, (10., 20.), MOUSE, SCALE, &mut to);
        work.press();
        work.leave(false, MOUSE, SCALE, &mut to);
        work.enter(OTHER, (300., 5.), MOUSE, SCALE, &mut to);
        work.moved((301., 5.), MOUSE, SCALE, &mut to);
        assert_eq!(to.len(), 1, "where that is from the first nobody knows");
        assert_eq!(work.target(), Some(WINDOW));
        assert_eq!(work.place(SCALE), (20., 40.), "where it was last there");
        // Back in the window it went down on, it moves there again.
        work.leave(false, MOUSE, SCALE, &mut to);
        work.enter(WINDOW, (30., 20.), MOUSE, SCALE, &mut to);
        assert_eq!(work.place(SCALE), (60., 40.));
        work.leave(false, MOUSE, SCALE, &mut to);
        work.enter(OTHER, (302., 6.), MOUSE, SCALE, &mut to);
        work.release(MOUSE, SCALE, &mut to);
        assert_eq!(
            work.place(SCALE),
            (302., 6.),
            "and now it is over the other"
        );
        assert_eq!(
            told(to),
            [
                (0, None, "entered"),
                (0, None, "moved"),
                (0, None, "left"),
                (3, None, "entered")
            ]
        );
    }

    #[test]
    fn a_pointer_taken_away_while_it_is_down_is_gone_once_nothing_else_has_it() {
        let (mut work, mut to) = (Work::default(), Reports::new());
        work.enter(PALETTE, AT, MOUSE, SCALE, &mut to);
        work.press();
        work.leave(false, MOUSE, SCALE, &mut to);
        assert_eq!(to.len(), 1, "it may be over another surface next");
        work.settle(MOUSE, SCALE, &mut to);
        assert_eq!(work.target(), None);
        assert_eq!(told(to), [(0, Some(7), "entered"), (0, Some(7), "left")]);
    }

    #[test]
    fn a_surface_gone_from_under_the_pointer_is_left() {
        let (mut work, mut to) = (Work::default(), Reports::new());
        work.enter(PALETTE, AT, MOUSE, SCALE, &mut to);
        // The compositor closed it: the next thing said is that the pointer is over what lay under it.
        work.enter(WINDOW, AT, MOUSE, SCALE, &mut to);
        assert_eq!(
            told(to),
            [
                (0, Some(7), "entered"),
                (0, Some(7), "left"),
                (0, None, "entered")
            ]
        );
    }

    #[test]
    fn a_window_without_satellites_is_told_at_once() {
        let (mut work, mut to) = (Work::default(), Reports::new());
        work.enter(WINDOW, AT, MOUSE, SCALE, &mut to);
        work.press();
        work.leave(true, MOUSE, SCALE, &mut to);
        assert_eq!(work.target(), None);
        assert_eq!(told(to), [(0, None, "entered"), (0, None, "left")]);
        // Up over the surface it went down on says nothing more than the button did.
        let mut to = Reports::new();
        work.enter(WINDOW, AT, MOUSE, SCALE, &mut to);
        work.press();
        work.release(MOUSE, SCALE, &mut to);
        work.leave(true, MOUSE, SCALE, &mut to);
        assert_eq!(told(to), [(0, None, "entered"), (0, None, "left")]);
    }

    #[test]
    fn a_wheel_is_counted_in_notches_and_a_stroked_surface_in_pixels() {
        assert_eq!(
            scroll(|_| {}),
            None,
            "a frame that said nothing of scrolling scrolls nothing"
        );
        // A notch down is fifteen units and one step; the step is what the wheel means.
        assert_eq!(
            scroll(|s| {
                s.y = 15.;
                s.steps.1 = 1;
                s.any = true;
            }),
            Some(Wheel::Lines(-0., -1.))
        );
        // A wheel finer than its notches says a part of one.
        assert_eq!(
            scroll(|s| {
                s.y = 7.5;
                s.fine.1 = 60;
                s.any = true;
            }),
            Some(Wheel::Lines(-0., -0.5))
        );
        // Fingers move the content by what they travelled, in the pixels of the surface.
        assert_eq!(
            scroll(|s| {
                s.x = -4.;
                s.y = 10.;
                s.any = true;
            }),
            Some(Wheel::Pixels(6., -15.))
        );
        // Lifting them is a stroke of no length.
        assert_eq!(scroll(|s| s.any = true), Some(Wheel::Pixels(-0., -0.)));
    }
}
