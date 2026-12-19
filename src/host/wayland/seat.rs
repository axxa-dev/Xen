//! The seats of a Wayland session: the pointer, the keyboard, the contacts and the tablet tools a person works
//! the window with. Each is turned into the port's events; none of them keeps anything of the application.

use super::{
    Native, Report, State,
    cursor::{self, Device},
    frame::{Act, Part},
    text,
};
use crate::{
    Cursor, GesturePhase,
    host::{
        port::{Button, Event},
        xkb::{self, Change},
    },
    input::{Point, PointerKind, Tool, Wheel},
};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
    globals::GlobalList,
    protocol::{
        wl_data_device::WlDataDevice,
        wl_data_device_manager::WlDataDeviceManager,
        wl_keyboard::{self, WlKeyboard},
        wl_pointer::{self, WlPointer},
        wl_seat::{self, WlSeat},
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

/// The kernel's numbers for the buttons the host routes.
const LEFT: u32 = 0x110;
const RIGHT: u32 = 0x111;
/// The lower button on the barrel of a stylus: the one that asks for a menu.
const STYLUS: u32 = 0x14b;

/// The compositor's services for input devices, where it has them.
pub(super) struct Devices {
    shapes: Option<WpCursorShapeManagerV1>,
    texts: Option<ZwpTextInputManagerV3>,
    gestures: Option<ZwpPointerGesturesV1>,
    tablets: Option<ZwpTabletManagerV2>,
    data: Option<WlDataDeviceManager>,
}

impl Devices {
    pub(super) fn bind(globals: &GlobalList, queue: &QueueHandle<State>) -> Self {
        Self {
            shapes: globals.bind(queue, 1..=1, ()).ok(),
            texts: globals.bind(queue, 1..=1, ()).ok(),
            gestures: globals.bind(queue, 1..=3, ()).ok(),
            tablets: globals.bind(queue, 1..=1, ()).ok(),
            data: globals.bind(queue, 1..=3, ()).ok(),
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

struct Mouse {
    pointer: WlPointer,
    shape: Option<WpCursorShapeDeviceV1>,
    pinch: Option<ZwpPointerGesturePinchV1>,
    /// The serial of its arrival over the window: what a change of cursor names.
    over: Option<u32>,
    /// The part of the frame it is over instead, with the serial of its arrival and the shape shown there.
    on: Option<(Part, u32, Cursor)>,
    at: (f64, f64),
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
    focused: bool,
    held: crate::Modifiers,
    /// The pause before a held key is counted again, and between the counts after. `None`: never.
    pace: Option<(Duration, Duration)>,
    repeat: Option<Repeat>,
}

struct Touch {
    touch: WlTouch,
    points: Vec<(i32, (f64, f64))>,
    /// The contact the system follows: the first to land while none was down.
    first: Option<i32>,
    /// A contact that landed on the frame, with where it is.
    frame: Option<(i32, (f64, f64))>,
}

/// What a tablet tool said since its last frame.
enum Stroke {
    In(u32, bool),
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
    /// The serial of its arrival over the window.
    over: Option<u32>,
    at: (f64, f64),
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

fn say(reports: &mut VecDeque<Report>, event: Event<'static>) {
    reports.push_back(Report::Event(event));
}

/// Shows `cursor` for a device over the window: by name where the compositor draws shapes, else as an image
/// from the theme, handed to `set` with its hot spot.
#[expect(
    clippy::too_many_arguments,
    reason = "the parts of the state a handler holds apart"
)]
fn point(
    cursors: &mut cursor::Cursors,
    compositor: &wayland_client::protocol::wl_compositor::WlCompositor,
    queue: &QueueHandle<State>,
    shape: Option<&WpCursorShapeDeviceV1>,
    device: Device,
    cursor: Cursor,
    scale: u32,
    serial: u32,
    set: impl FnOnce(&wayland_client::protocol::wl_surface::WlSurface, i32, i32),
) {
    if let Some(shape) = shape {
        shape.set_shape(serial, cursor::shape(cursor));
    } else if let Some((surface, x, y)) = cursors.image(compositor, queue, device, cursor, scale) {
        set(&surface, x, y);
    }
}

/// Does what a press or a release on the frame asks, with the press the compositor knows by `serial`.
fn perform(act: Act, window: &Native, seat: &WlSeat, serial: u32, reports: &mut VecDeque<Report>) {
    use crate::host::port::Window;
    match act {
        Act::Move => window.toplevel._move(seat, serial),
        Act::Resize(edge) => window.toplevel.resize(seat, serial, edge),
        Act::Menu(x, y) => window.toplevel.show_window_menu(seat, serial, x, y),
        Act::Close => say(reports, Event::Close),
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

    /// Shows the cursor the host last asked for on every device that is over the window.
    pub(super) fn show_cursor(&mut self) {
        let scale = self.window.shared().scale;
        for seat in &self.seats {
            if let Some(mouse) = &seat.mouse
                && let Some(serial) = mouse.over
            {
                point(
                    &mut self.cursors,
                    &self.compositor,
                    &self.queue,
                    mouse.shape.as_ref(),
                    Device::Pointer,
                    self.cursor,
                    scale,
                    serial,
                    |surface, x, y| mouse.pointer.set_cursor(serial, Some(surface), x, y),
                );
            }
            for pen in &seat.pens {
                if let Some(serial) = pen.over {
                    point(
                        &mut self.cursors,
                        &self.compositor,
                        &self.queue,
                        pen.shape.as_ref(),
                        Device::Tool,
                        self.cursor,
                        scale,
                        serial,
                        |surface, x, y| pen.tool.set_cursor(serial, Some(surface), x, y),
                    );
                }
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
            self.reports.push_back(Report::Key {
                stroke: keys.layout.key(repeat.key, Change::Repeat),
                repeat: true,
                pressed: true,
            });
        }
    }

    /// Lets go of a seat the compositor withdrew, and says what the window lost with it.
    pub(super) fn seat_gone(&mut self, mut seat: Seat) {
        let scale = self.window.scale();
        self.drop_mouse(&mut seat, scale);
        self.drop_keys(&mut seat);
        self.drop_touch(&mut seat, scale);
        for pen in seat.pens.drain(..) {
            if pen.over.is_some() {
                say(
                    &mut self.reports,
                    Event::PointerLeft {
                        kind: PointerKind::Pen(pen.kind),
                        position: Some(physical(pen.at, scale)),
                    },
                );
            }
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

    fn drop_mouse(&mut self, seat: &mut Seat, scale: f64) {
        let Some(mouse) = seat.mouse.take() else {
            return;
        };
        if mouse.over.is_some() {
            say(
                &mut self.reports,
                Event::PointerLeft {
                    kind: PointerKind::Mouse,
                    position: Some(physical(mouse.at, scale)),
                },
            );
        }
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
        if keys.focused {
            say(&mut self.reports, Event::Focused(false));
        }
        if keys.keyboard.version() >= 3 {
            keys.keyboard.release();
        }
    }

    fn drop_touch(&mut self, seat: &mut Seat, scale: f64) {
        let Some(touch) = seat.touch.take() else {
            return;
        };
        for (id, at) in touch.points {
            say(
                &mut self.reports,
                Event::PointerLeft {
                    kind: PointerKind::Touch(id as usize),
                    position: Some(physical(at, scale)),
                },
            );
        }
        if touch.touch.version() >= 3 {
            touch.touch.release();
        }
    }
}

/// A place on the surface, in the physical pixels the port speaks.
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
        let scale = state.window.scale();
        let Some(at) = state.seats.iter().position(|seat| seat.name == *name) else {
            return;
        };
        // Taken out while its devices change, so that what the window loses can be said.
        let mut seat = state.seats.remove(at);
        if !has.contains(wl_seat::Capability::Pointer) {
            state.drop_mouse(&mut seat, scale);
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
                on: None,
                at: (0., 0.),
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
                focused: false,
                held: Default::default(),
                // What compositors and the X server count by where they do not say.
                pace: Some((Duration::from_millis(200), Duration::from_millis(40))),
                repeat: None,
            });
        }
        if !has.contains(wl_seat::Capability::Touch) {
            state.drop_touch(&mut seat, scale);
        } else if seat.touch.is_none() {
            seat.touch = Some(Touch {
                touch: wl.get_touch(queue, *name),
                points: Vec::new(),
                first: None,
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
        let window = state.window.clone();
        let scale = window.scale();
        let Some(seat) = state.seats.iter_mut().find(|seat| seat.name == *name) else {
            return;
        };
        let Some(mouse) = &mut seat.mouse else { return };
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
                mouse.at = (surface_x, surface_y);
                mouse.over = (surface == *window.wl()).then_some(serial);
                mouse.on = None;
                if mouse.over.is_none()
                    && let Some(frame) = &mut state.frame
                    && let Some(part) = frame.part(&surface)
                {
                    let cursor = frame.point(part, mouse.at);
                    mouse.on = Some((part, serial, cursor));
                    point(
                        &mut state.cursors,
                        &state.compositor,
                        &state.queue,
                        mouse.shape.as_ref(),
                        Device::Pointer,
                        cursor,
                        window.shared().scale,
                        serial,
                        |surface, x, y| pointer.set_cursor(serial, Some(surface), x, y),
                    );
                }
                if mouse.over.is_some() {
                    say(
                        &mut state.reports,
                        Event::PointerEntered {
                            kind: PointerKind::Mouse,
                            position: physical(mouse.at, scale),
                        },
                    );
                    // A pointer arrives with the shape of whatever it left: it is always given this window's.
                    point(
                        &mut state.cursors,
                        &state.compositor,
                        &state.queue,
                        mouse.shape.as_ref(),
                        Device::Pointer,
                        state.cursor,
                        window.shared().scale,
                        serial,
                        |surface, x, y| pointer.set_cursor(serial, Some(surface), x, y),
                    );
                }
            }
            wl_pointer::Event::Leave { .. } => {
                mouse.scroll = Scroll::default();
                if mouse.on.take().is_some()
                    && let Some(frame) = &mut state.frame
                {
                    frame.leave();
                }
                if mouse.over.take().is_some() {
                    say(
                        &mut state.reports,
                        Event::PointerLeft {
                            kind: PointerKind::Mouse,
                            position: Some(physical(mouse.at, scale)),
                        },
                    );
                }
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                mouse.at = (surface_x, surface_y);
                if let Some((part, serial, shown)) = &mut mouse.on
                    && let Some(frame) = &mut state.frame
                {
                    let cursor = frame.point(*part, mouse.at);
                    if cursor != *shown {
                        *shown = cursor;
                        let serial = *serial;
                        point(
                            &mut state.cursors,
                            &state.compositor,
                            &state.queue,
                            mouse.shape.as_ref(),
                            Device::Pointer,
                            cursor,
                            window.shared().scale,
                            serial,
                            |surface, x, y| pointer.set_cursor(serial, Some(surface), x, y),
                        );
                    }
                }
                if mouse.over.is_some() {
                    say(
                        &mut state.reports,
                        Event::PointerMoved {
                            kind: PointerKind::Mouse,
                            position: physical(mouse.at, scale),
                            primary: true,
                        },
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
                if let Some((part, ..)) = mouse.on
                    && let Some(frame) = &mut state.frame
                {
                    let act = match (button, pressed) {
                        (LEFT, true) => frame.press(part, mouse.at, Instant::now()),
                        (LEFT, false) => frame.release(mouse.at),
                        (RIGHT, true) => frame.menu(part, mouse.at),
                        _ => None,
                    };
                    if let Some(act) = act {
                        perform(act, &window, &seat.seat, serial, &mut state.reports);
                    }
                }
                if mouse.over.is_some() {
                    say(
                        &mut state.reports,
                        Event::Button {
                            button: match button {
                                LEFT => Button::Contact(PointerKind::Mouse),
                                RIGHT => Button::Secondary,
                                _ => Button::Other,
                            },
                            pressed,
                            position: physical(mouse.at, scale),
                            primary: true,
                        },
                    );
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
        if whole
            && let Some(travel) = mouse.scroll.take(scale)
            && mouse.over.is_some()
        {
            say(&mut state.reports, Event::Wheel(travel));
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
        let window = state.window.clone();
        let Some(mouse) = state
            .seats
            .iter_mut()
            .find(|seat| seat.name == *name)
            .and_then(|seat| seat.mouse.as_mut())
        else {
            return;
        };
        let (pinch, turn, phase) = match event {
            // Two fingers, over the window itself: the host's gesture is a pinch of two contacts.
            zwp_pointer_gesture_pinch_v1::Event::Begin {
                surface, fingers, ..
            } if fingers == 2 && surface == *window.wl() => {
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
        say(
            &mut state.reports,
            Event::Pinch {
                delta: pinch,
                phase,
            },
        );
        say(&mut state.reports, Event::Rotation { delta: turn, phase });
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
            wl_keyboard::Event::Enter { serial, .. } => {
                state.input = Some((seat.seat.clone(), serial));
                keys.focused = true;
                say(&mut state.reports, Event::Focused(true));
            }
            wl_keyboard::Event::Leave { .. } => {
                keys.focused = false;
                keys.repeat = None;
                say(&mut state.reports, Event::Focused(false));
                // The keys held are no longer this window's to know.
                if std::mem::take(&mut keys.held) != Default::default() {
                    say(&mut state.reports, Event::Modifiers(Default::default()));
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
                state.reports.push_back(Report::Key {
                    stroke: keys.layout.key(key, change),
                    repeat: false,
                    pressed,
                });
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
                    say(&mut state.reports, Event::Modifiers(held));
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
        let window = state.window.clone();
        let scale = window.scale();
        let Some(seat) = state.seats.iter_mut().find(|seat| seat.name == *name) else {
            return;
        };
        let Some(touch) = &mut seat.touch else { return };
        let contact = |id: i32| PointerKind::Touch(id as usize);
        // A contact on the frame presses it as the pointer's button does, and is no contact of the scene's.
        match &event {
            wl_touch::Event::Down {
                serial,
                surface,
                id,
                x,
                y,
                ..
            } if *surface != *window.wl() => {
                if let Some(frame) = &mut state.frame
                    && let Some(part) = frame.part(surface)
                {
                    touch.frame = Some((*id, (*x, *y)));
                    if let Some(act) = frame.press(part, (*x, *y), Instant::now()) {
                        perform(act, &window, &seat.seat, *serial, &mut state.reports);
                    }
                }
                return;
            }
            wl_touch::Event::Motion { id, x, y, .. } => {
                if let Some((held, at)) = &mut touch.frame
                    && held == id
                {
                    *at = (*x, *y);
                    return;
                }
            }
            wl_touch::Event::Up { serial, id, .. } => {
                if let Some((_, at)) = touch.frame.take_if(|(held, _)| held == id) {
                    if let Some(frame) = &mut state.frame {
                        if let Some(act) = frame.release(at) {
                            perform(act, &window, &seat.seat, *serial, &mut state.reports);
                        }
                        frame.leave();
                    }
                    return;
                }
            }
            wl_touch::Event::Cancel => {
                if touch.frame.take().is_some()
                    && let Some(frame) = &mut state.frame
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
            } if surface == *window.wl() => {
                if touch.points.is_empty() {
                    touch.first = Some(id);
                }
                touch.points.retain(|(known, _)| *known != id);
                touch.points.push((id, (x, y)));
                state.input = Some((seat.seat.clone(), serial));
                state.pressed = state.input.clone();
                let position = physical((x, y), scale);
                say(
                    &mut state.reports,
                    Event::PointerEntered {
                        kind: contact(id),
                        position,
                    },
                );
                say(
                    &mut state.reports,
                    Event::Button {
                        button: Button::Contact(contact(id)),
                        pressed: true,
                        position,
                        primary: touch.first == Some(id),
                    },
                );
            }
            wl_touch::Event::Motion { id, x, y, .. } => {
                let Some((_, at)) = touch.points.iter_mut().find(|(known, _)| *known == id) else {
                    return;
                };
                *at = (x, y);
                say(
                    &mut state.reports,
                    Event::PointerMoved {
                        kind: contact(id),
                        position: physical((x, y), scale),
                        primary: touch.first == Some(id),
                    },
                );
            }
            wl_touch::Event::Up { id, .. } => {
                let Some(index) = touch.points.iter().position(|(known, _)| *known == id) else {
                    return;
                };
                let position = physical(touch.points.remove(index).1, scale);
                say(
                    &mut state.reports,
                    Event::Button {
                        button: Button::Contact(contact(id)),
                        pressed: false,
                        position,
                        primary: touch.first == Some(id),
                    },
                );
                say(
                    &mut state.reports,
                    Event::PointerLeft {
                        kind: contact(id),
                        position: Some(position),
                    },
                );
                if touch.first == Some(id) {
                    touch.first = None;
                }
            }
            // The compositor took the contacts for a gesture of its own: they leave without lifting.
            wl_touch::Event::Cancel => {
                touch.first = None;
                for (id, at) in touch.points.drain(..) {
                    say(
                        &mut state.reports,
                        Event::PointerLeft {
                            kind: contact(id),
                            position: Some(physical(at, scale)),
                        },
                    );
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
                at: (0., 0.),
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
        let window = state.window.clone();
        let scale = window.scale();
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
            } => pen.frame.push(Stroke::In(serial, surface == *window.wl())),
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
                let pen = seat.pens.remove(index);
                if pen.over.is_some() {
                    say(
                        &mut state.reports,
                        Event::PointerLeft {
                            kind: PointerKind::Pen(pen.kind),
                            position: Some(physical(pen.at, scale)),
                        },
                    );
                }
                if let Some(shape) = pen.shape {
                    shape.destroy();
                }
                pen.tool.destroy();
            }
            // What the tool said since its last frame holds together: it is told in the order it was said.
            Said::Frame { .. } => {
                let kind = PointerKind::Pen(pen.kind);
                // A tool that arrives says where only after saying that it did.
                if let Some(Stroke::Move(x, y)) = pen
                    .frame
                    .iter()
                    .find(|stroke| matches!(stroke, Stroke::Move(..)))
                    && matches!(pen.frame.first(), Some(Stroke::In(..)))
                {
                    pen.at = (*x, *y);
                }
                for stroke in std::mem::take(&mut pen.frame) {
                    let position = physical(pen.at, scale);
                    match stroke {
                        Stroke::In(serial, ours) => {
                            pen.over = ours.then_some(serial);
                            if ours {
                                say(&mut state.reports, Event::PointerEntered { kind, position });
                                point(
                                    &mut state.cursors,
                                    &state.compositor,
                                    &state.queue,
                                    pen.shape.as_ref(),
                                    Device::Tool,
                                    state.cursor,
                                    window.shared().scale,
                                    serial,
                                    |surface, x, y| tool.set_cursor(serial, Some(surface), x, y),
                                );
                            }
                        }
                        _ if pen.over.is_none() => {}
                        Stroke::Out => {
                            pen.over = None;
                            say(
                                &mut state.reports,
                                Event::PointerLeft {
                                    kind,
                                    position: Some(position),
                                },
                            );
                        }
                        Stroke::Move(x, y) => {
                            pen.at = (x, y);
                            say(
                                &mut state.reports,
                                Event::PointerMoved {
                                    kind,
                                    position: physical(pen.at, scale),
                                    primary: true,
                                },
                            );
                        }
                        Stroke::Down(serial) => {
                            // The tip is a press the compositor will move or resize the window by.
                            state.input = Some((seat.seat.clone(), serial));
                            state.pressed = state.input.clone();
                            say(
                                &mut state.reports,
                                Event::Button {
                                    button: Button::Contact(kind),
                                    pressed: true,
                                    position,
                                    primary: true,
                                },
                            );
                        }
                        Stroke::Up => say(
                            &mut state.reports,
                            Event::Button {
                                button: Button::Contact(kind),
                                pressed: false,
                                position,
                                primary: true,
                            },
                        ),
                        // The tip presses; the lower button of the barrel asks for a menu, as a mouse's right
                        // button does; the others are not routed.
                        Stroke::Button(serial, button, pressed) => {
                            state.input = Some((seat.seat.clone(), serial));
                            say(
                                &mut state.reports,
                                Event::Button {
                                    button: if button == STYLUS {
                                        Button::Secondary
                                    } else {
                                        Button::Other
                                    },
                                    pressed,
                                    position,
                                    primary: true,
                                },
                            );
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
delegate_noop!(State: WlDataDeviceManager);

#[cfg(test)]
mod tests {
    use super::*;

    fn scroll(change: impl FnOnce(&mut Scroll)) -> Option<Wheel> {
        let mut scroll = Scroll::default();
        change(&mut scroll);
        scroll.take(1.5)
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
