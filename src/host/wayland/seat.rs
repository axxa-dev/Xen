//! The seats of a Wayland session: the pointer, the keyboard, the contacts and the tablet tools a person works
//! the windows with. Each is turned into the port's events, for the window it is on; none of them keeps anything of the
//! application.

use super::{
    Native, Own, Report, Reports, Services, State,
    clipboard::Selection,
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
    relative_pointer::zv1::client::{
        zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1,
        zwp_relative_pointer_v1::{self, ZwpRelativePointerV1},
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
/// The buttons on the barrel of a pen, by what they do in the other programs of the desktop: the middle one, the one that
/// asks for a menu, and the one that goes back. GTK and Qt read them so, and GNOME names by them what a person chose for
/// each button, whichever that one is on the pen.
const STYLUS: u32 = 0x14b;
const STYLUS2: u32 = 0x14c;
const STYLUS3: u32 = 0x149;

/// The buttons the kernel names. Most mice call their thumb buttons side and extra.
fn named(button: u32) -> PointerButton {
    match button {
        MIDDLE => PointerButton::Middle,
        SIDE | BACK => PointerButton::Back,
        EXTRA | FORWARD => PointerButton::Forward,
        other => PointerButton::Other(other as u16),
    }
}

/// What a button of a tablet tool is that is not its tip. A tablet can have a mouse as well, with the buttons of one.
fn tool_button(kind: PointerKind, button: u32) -> Button {
    match button {
        STYLUS2 | RIGHT => Button::Secondary(kind),
        STYLUS => Button::Other(kind, PointerButton::Middle),
        STYLUS3 => Button::Other(kind, PointerButton::Back),
        other => Button::Other(kind, named(other)),
    }
}

/// The compositor's services for input devices, where it has them.
pub(super) struct Devices {
    shapes: Option<WpCursorShapeManagerV1>,
    texts: Option<ZwpTextInputManagerV3>,
    gestures: Option<ZwpPointerGesturesV1>,
    travels: Option<ZwpRelativePointerManagerV1>,
    tablets: Option<ZwpTabletManagerV2>,
    pub(super) data: Option<WlDataDeviceManager>,
    pub(super) along: Option<XdgToplevelDragManagerV1>,
    pub(super) icon: super::carry::Shown,
}

impl Devices {
    pub(super) fn bind(globals: &GlobalList, queue: &QueueHandle<State>) -> Self {
        Self {
            shapes: globals.bind(queue, 1..=1, ()).ok(),
            texts: globals.bind(queue, 1..=1, ()).ok(),
            gestures: globals.bind(queue, 1..=3, ()).ok(),
            travels: globals.bind(queue, 1..=1, ()).ok(),
            tablets: globals.bind(queue, 1..=1, ()).ok(),
            data: globals.bind(queue, 1..=3, ()).ok(),
            along: globals.bind(queue, 1..=1, ()).ok(),
            icon: Default::default(),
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

/// Something a person did, as a request that follows it names it.
#[derive(Clone)]
pub(super) struct Deed {
    pub(super) seat: WlSeat,
    pub(super) serial: u32,
    /// Where it was done, if that is a surface a person works a window by.
    pub(super) on: Option<On>,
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

/// How a window stands, as far as a pointer in it is concerned.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Stands {
    /// Physical pixels to a logical unit.
    pub(super) scale: f64,
    /// The window that stands alone in its line of parents, and where the corner of its own content is from that one's.
    pub(super) base: u32,
    pub(super) corner: (f64, f64),
    /// It is on its way to another place, where that corner is there, and what the compositor says is measured from the
    /// one or the other.
    pub(super) flies: bool,
    pub(super) goes: (f64, f64),
    /// How large its content is, in logical units.
    pub(super) size: (f64, f64),
}

/// From where the compositor measures a pointer that is down in a window, if that moved meanwhile.
///
/// None says so. Some are known by what they alone offer ([`super::Services`]), and of the rest it is found out by how
/// far a mouse travels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Measures {
    /// From where the window stands by then.
    #[default]
    Now,
    /// From where it stood as the pointer was over it last. What is made with Smithay does since July 2026.
    Over,
    /// From where it stood as the pointer went down. What is made with Smithay did before, and still does for a finger.
    Down,
}

/// How each window stands, by its key.
trait Ground {
    fn stands(&self, window: u32) -> Stands;
}

/// Where a mouse or a pen works.
///
/// One that is down belongs to the surface it went down on until it is up, and is measured from where that one stood
/// then: a window that is moved by the pointer in it would feed back into the measure. Some compositors keep it there
/// themselves. Mutter lets it go from one surface of a window to another while it is down, so that a menu can be
/// pressed, dragged over and let go; the host is told of that as motion over the surface that holds it, and so it is
/// over a window that is attached to that one. Over any other window of the run it is still that surface's, but nobody
/// can say where that is, because no window knows where another stands: it is told no motion until the pointer is back
/// or up.
///
/// While the window that holds it moves, a mouse is taken to be as far from where it was as it travelled, where the
/// compositor says so. Where it says that it is may be measured from either of two places then, and some say nothing of
/// a mouse that stays where it is in a window that went along.
#[derive(Clone, Copy, Debug, Default)]
struct Work {
    over: Option<On>,
    held: Option<On>,
    /// How the window that holds it stood when it went down there.
    from: Stands,
    /// The compositor may say how far it travels, in one breath with where it is.
    travels: bool,
    /// What it does now was told already, or is only known by where it seems to be.
    told: bool,
    seems: bool,
    /// It left while it was down, and the compositor has not said yet that it is over another of the surfaces.
    left: bool,
    /// Where it was last told to be, from the corner of the content of the window it is told of. A satellite that moves
    /// under a pointer at rest does not change it, and not every compositor speaks up then.
    at: (f64, f64),
    /// Where it is from the corner of the content of the window it is over: the same place, unless another holds it.
    there: (f64, f64),
    measures: Measures,
    /// Where the corner was that it was measured from last, and how far it went then.
    stood: (f64, f64),
    pace: (f64, f64),
    /// Where it was in the window it is over when that was last compared with how far it travelled, with the corner of
    /// that window then, and how far it travelled since.
    seen: ((f64, f64), (f64, f64)),
    went: (f64, f64),
}

impl Work {
    /// The surface what it does is told of.
    fn target(&self) -> Option<On> {
        self.held.or(self.over)
    }

    /// Where it is, in the physical pixels of the window it is told of.
    fn place(&self, ground: &impl Ground) -> Point {
        let scale = self
            .target()
            .map_or(1., |on| ground.stands(on.window).scale);
        physical(self.at, scale)
    }

    fn enter(
        &mut self,
        over: On,
        there: (f64, f64),
        kind: PointerKind,
        ground: &impl Ground,
        to: &mut Reports,
    ) {
        // A surface that is gone from under it says nothing: what it was over is told that it left.
        if let Some(before) = self.over.replace(over)
            && before != over
            && self.held.is_none()
        {
            let scale = ground.stands(before.window).scale;
            say_left(to, before, kind, physical(self.at, scale));
        }
        self.left = false;
        if self.held.is_some() {
            return self.moved(there, kind, ground, to);
        }
        (self.at, self.there) = (there, there);
        let position = self.place(ground);
        say_over(to, over, Event::PointerEntered { kind, position });
    }

    /// It is at a new place in the window it is over.
    fn moved(
        &mut self,
        there: (f64, f64),
        kind: PointerKind,
        ground: &impl Ground,
        to: &mut Reports,
    ) {
        self.there = there;
        let flies = |over: On| ground.stands(over.window).flies;
        if self.held.is_some() && self.travels && self.over.is_some_and(flies) {
            self.seems = !self.told;
        } else {
            self.measure(kind, ground, to);
        }
    }

    /// It went so far, in logical units.
    fn travelled(
        &mut self,
        by: (f64, f64),
        kind: PointerKind,
        ground: &impl Ground,
        to: &mut Reports,
    ) {
        self.went = plus(self.went, by);
        if let Some(held) = self.held
            && !self.told
            // One that says where it is and not how far it went, as in a virtual machine, says nothing by this.
            && by != (0., 0.)
        {
            (self.told, self.seems) = (true, false);
            (self.at, self.pace) = (plus(self.at, by), by);
            self.say_moved(held, kind, ground, to);
        }
    }

    /// The compositor said all there is to say of one movement.
    fn whole(&mut self, kind: PointerKind, ground: &impl Ground, to: &mut Reports) {
        if self.seems {
            self.measure(kind, ground, to);
        }
        if let Some(went) = self.learns(ground) {
            self.measure(kind, ground, to);
            self.pace = went;
        }
        (self.told, self.seems) = (false, false);
    }

    /// Finds out from where the compositor measures it, if the window that holds it moved and how far it travelled
    /// meanwhile tells that. Returns how far that was if it is another place than was thought.
    fn learns(&mut self, ground: &impl Ground) -> Option<(f64, f64)> {
        let thought = self.measures;
        let held = self.held.filter(|held| self.over == Some(*held))?;
        let now = ground.stands(held.window);
        if thought == Measures::Now || now.flies {
            return None;
        }
        let (there, corner) = std::mem::replace(&mut self.seen, (self.there, now.corner));
        let went = std::mem::take(&mut self.went);
        // What it says of the way beyond how far that was: nothing, or how far the window came after it.
        let beyond = less(less(self.there, there), went);
        let with = less(less(corner, now.corner), beyond);
        let (pinned, along) = (beyond.0.hypot(beyond.1), with.0.hypot(with.1));
        // At the edge of the screen it travels and goes nowhere, and one of a virtual machine does not say how far.
        if went == (0., 0.) || pinned.min(along) >= 1. || pinned.max(along) <= 2. {
            return None;
        }
        let goes = along < pinned;
        let from = if goes { now.corner } else { self.stood };
        self.measures = match (goes, now.has(less(plus(self.there, from), now.corner))) {
            (true, true) => Measures::Over,
            (true, false) => Measures::Now,
            (false, true) => Measures::Down,
            // Beside the window the last two are one.
            (false, false) => thought,
        };
        (self.measures != thought).then(|| {
            self.stood = from;
            went
        })
    }

    fn measure(&mut self, kind: PointerKind, ground: &impl Ground, to: &mut Reports) {
        if let (Some(target), Some((at, stood))) = (self.target(), self.measured(ground)) {
            (self.stood, self.pace) = (stood, less(at, self.at));
            (self.at, self.told) = (at, true);
            self.say_moved(target, kind, ground, to);
        }
    }

    fn say_moved(&self, target: On, kind: PointerKind, ground: &impl Ground, to: &mut Reports) {
        let event = Event::PointerMoved {
            kind,
            position: self.place(ground),
            primary: true,
        };
        say_over(to, target, event);
    }

    /// Where it is from the corner it is told from, and where the corner is the compositor measured it from, if anybody
    /// knows.
    fn measured(&self, ground: &impl Ground) -> Option<((f64, f64), (f64, f64))> {
        let over = self.over?;
        let now = ground.stands(over.window);
        if self.held.is_none() {
            return Some((self.there, now.corner));
        }
        let holds = self.held == Some(over);
        if holds && self.measures == Measures::Down {
            return Some((self.there, self.from.corner));
        }
        if now.base != self.from.base {
            return None;
        }
        // On its way the window is at either of two places for the compositor.
        let goes = if now.flies { now.goes } else { now.corner };
        let at = |corner| self.from.measure(Stands { corner, ..now }, self.there);
        let nearest = |to: (f64, f64), all: &[(f64, f64)]| {
            let far = |corner: &(f64, f64)| {
                let off = less(at(*corner), to);
                off.0.hypot(off.1)
            };
            (all.iter().copied()).min_by(|a, b| far(a).total_cmp(&far(b)))
        };
        // A satellite has another corner than its window, and goes nowhere by itself.
        let corner = if holds && over.satellite.is_none() && self.measures == Measures::Over {
            // It does not say whether it was over the window. If it was, that is where this says; if it was not, it was
            // beside it, as measured from where the window stood before. Where both can be, a hand goes on as it went.
            let before = less(plus(self.there, self.stood), now.corner);
            let beside = !now.has(before) || !now.has(less(plus(before, now.corner), goes));
            let all = [now.corner, goes, self.stood];
            let can = match (now.has(self.there), beside) {
                (true, true) => &all[..],
                (true, false) => &all[..2],
                (false, _) => &all[2..],
            };
            nearest(plus(self.at, self.pace), can)
        } else {
            // A window that is pulled goes from under a mouse at rest or comes under it, and that is still where it was.
            nearest(self.at, &[now.corner, goes])
        };
        corner.map(|corner| (at(corner), corner))
    }

    /// `alone` is whether the surface is the only one of the run it could be over next.
    fn leave(&mut self, alone: bool, kind: PointerKind, ground: &impl Ground, to: &mut Reports) {
        let position = self.place(ground);
        let Some(over) = self.over.take() else { return };
        if self.held.is_some() && !alone {
            self.left = true;
            return;
        }
        let target = self.held.take().unwrap_or(over);
        say_left(to, target, kind, position);
    }

    fn press(&mut self, ground: &impl Ground) {
        if self.held.is_none()
            && let Some(over) = self.over
        {
            self.held = Some(over);
            self.from = ground.stands(over.window);
            (self.stood, self.pace) = (self.from.corner, (0., 0.));
            (self.seen, self.went) = ((self.there, self.from.corner), (0., 0.));
        }
    }

    /// The last button came up, and the surface that held it was told.
    fn release(&mut self, kind: PointerKind, ground: &impl Ground, to: &mut Reports) {
        let last = self.place(ground);
        let (Some(held), Some(over)) = (self.held.take(), self.over) else {
            return;
        };
        let apart = self.at != self.there;
        self.at = self.there;
        if held != over {
            say_left(to, held, kind, last);
            let position = self.place(ground);
            say_over(to, over, Event::PointerEntered { kind, position });
        } else if apart {
            // The window moved while it held the pointer.
            self.say_moved(over, kind, ground, to);
        }
    }

    /// Everything the compositor had to say was read: one that left and came over nothing of the run is gone.
    fn settle(&mut self, kind: PointerKind, ground: &impl Ground, to: &mut Reports) {
        let position = self.place(ground);
        if std::mem::take(&mut self.left)
            && let Some(held) = self.held.take()
        {
            say_left(to, held, kind, position);
        }
    }

    /// The device itself is gone.
    fn end(&mut self, kind: PointerKind, ground: &impl Ground, to: &mut Reports) {
        let position = self.place(ground);
        if let Some(target) = std::mem::take(self).target() {
            say_left(to, target, kind, position);
        }
    }
}

impl Stands {
    /// A place in a window that stands as `now` says, from the corner this one had. The two belong to one base.
    fn measure(&self, now: Stands, there: (f64, f64)) -> (f64, f64) {
        less(plus(there, now.corner), self.corner)
    }

    /// Whether a place from the corner of its content is one of that.
    fn has(&self, (x, y): (f64, f64)) -> bool {
        (0. ..self.size.0).contains(&x) && (0. ..self.size.1).contains(&y)
    }
}

fn plus(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 + b.0, a.1 + b.1)
}

fn less(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 - b.0, a.1 - b.1)
}

/// A surface of a window, by what is seen there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Scene(On),
    /// A part of the frame this host paints around the window.
    Frame(u32, Part),
}

/// The part of a window's frame a mouse is over.
struct Edge {
    window: u32,
    part: Part,
    /// The shape shown there.
    shown: Cursor,
    /// Where it is on that part.
    at: (f64, f64),
    /// It is down there.
    down: bool,
}

struct Mouse {
    pointer: WlPointer,
    shape: Option<WpCursorShapeDeviceV1>,
    pinch: Option<ZwpPointerGesturePinchV1>,
    /// Says how far it travels, while a window that can move under it holds it.
    travel: Option<ZwpRelativePointerV1>,
    /// The surface the compositor says it is over, and the serial of its arrival there, which a change of cursor names.
    named: Option<(Spot, u32)>,
    /// Where it is from the corner of the content of what the compositor knows as the window. A part of the window that
    /// moves under it does not change that.
    place: (f64, f64),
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

impl Spot {
    fn window(self) -> u32 {
        match self {
            Self::Scene(on) => on.window,
            Self::Frame(window, _) => window,
        }
    }
}

impl Mouse {
    /// The compositor said where it is on the surface it named.
    fn is_at(&mut self, windows: &[Own], at: (f64, f64)) {
        if let Some((named, _)) = self.named
            && let Some((_, (left, top))) = origin(windows, named)
        {
            let (x, y) = match named {
                Spot::Scene(on) => find(windows, on.window)
                    .map_or(at, |own| own.window.in_window(on.satellite, at)),
                Spot::Frame(..) => at,
            };
            self.place = (x + left, y + top);
        }
    }

    /// Where it is on what is seen there.
    fn on(&self, windows: &[Own], spot: Spot) -> Option<(Spot, (f64, f64))> {
        let (_, (left, top)) = origin(windows, spot)?;
        Some((spot, (self.place.0 - left, self.place.1 - top)))
    }

    /// What is under it, and where it is there.
    ///
    /// What the compositor names is not always what a person sees. Once a window was moved or resized by a press, KWin
    /// goes on naming the surface that was pressed until the next press is over; and a part of a window that comes under
    /// a mouse at rest is named only once that moves. So it is looked up which part of the window is there.
    fn seen(&self, windows: &[Own]) -> Option<(Spot, (f64, f64))> {
        let (named, _) = self.named?;
        let (window, _) = origin(windows, named)?;
        let apart = matches!(named, Spot::Scene(on) if !is_part(windows, on));
        let seen = seen_at(windows, window, self.place).filter(|_| !apart);
        seen.or_else(|| self.on(windows, named))
    }

    /// What it works, and where it is there: what it went down on while it is down, and else what is under it.
    fn works(&self, windows: &[Own]) -> Option<(Spot, (f64, f64))> {
        if self.work.held.is_some() {
            // That is measured from the window that does not move.
            let (window, _) = origin(windows, self.named?.0)?;
            return self.on(
                windows,
                Spot::Scene(On {
                    window,
                    satellite: None,
                }),
            );
        }
        match &self.edge {
            Some(edge) if edge.down => self.on(windows, Spot::Frame(edge.window, edge.part)),
            _ => self.seen(windows),
        }
    }

    /// Tells what it works that it is there. `arrives` is whether the compositor just said that it came to a surface.
    fn look(
        &mut self,
        windows: &mut Vec<Own>,
        reports: &mut Reports,
        cursors: &mut cursor::Cursors,
        services: &Services,
        arrives: bool,
    ) {
        let (Some((_, serial)), Some((spot, at))) = (self.named, self.works(windows)) else {
            return;
        };
        let on = match spot {
            Spot::Scene(on) => on,
            Spot::Frame(window, part) => {
                self.work.leave(true, PointerKind::Mouse, windows, reports);
                let Some((frame, native)) = frame_of(windows, window) else {
                    return;
                };
                let shown = frame.point(part, at);
                let before = self.edge.take();
                if arrives || before.as_ref().is_none_or(|edge| edge.shown != shown) {
                    let scale = native.shared().scale;
                    self.show(cursors, services, shown, scale, serial);
                }
                self.edge = Some(Edge {
                    window,
                    part,
                    shown,
                    at,
                    down: before.is_some_and(|edge| edge.down),
                });
                return;
            }
        };
        self.leave_edge(windows);
        let before = self.work.target().map(|on| on.window);
        let kind = PointerKind::Mouse;
        if arrives || self.work.over != Some(on) {
            self.work.enter(on, at, kind, windows, reports);
        } else {
            self.work.moved(at, kind, windows, reports);
        }
        // A pointer arrives with the shape of whatever it left: it is always given the one of the window it works.
        let works = self.work.target().map(|on| on.window);
        if (arrives || works != before)
            && let Some(own) = works.and_then(|key| find(windows, key))
        {
            let scale = own.window.shared().scale;
            self.show(cursors, services, own.cursor, scale, serial);
        }
    }

    /// Shows a cursor, with the serial of its arrival.
    fn show(
        &self,
        cursors: &mut cursor::Cursors,
        services: &Services,
        cursor: Cursor,
        scale: u32,
        serial: u32,
    ) {
        point(
            cursors,
            services,
            self.shape.as_ref(),
            Device::Pointer,
            cursor,
            scale,
            serial,
            |surface, x, y| self.pointer.set_cursor(serial, Some(surface), x, y),
        );
    }

    /// It is over no frame any more.
    fn leave_edge(&mut self, windows: &mut [Own]) {
        if let Some(edge) = self.edge.take()
            && let Some((frame, _)) = frame_of(windows, edge.window)
        {
            frame.leave();
        }
    }

    /// Whether it is down, and over a window that may be moved under it: one that is attached.
    fn may_move(&self, windows: &Vec<Own>) -> bool {
        let over = self.work.over.filter(|_| self.work.held.is_some());
        over.is_some_and(|on| windows.stands(on.window).base != on.window)
    }

    /// The last button came up, and the surface that held it was told.
    fn release(&mut self, windows: &Vec<Own>, reports: &mut Reports) {
        if let Some((Spot::Scene(on), there)) = self.seen(windows) {
            (self.work.over, self.work.there) = (Some(on), there);
        }
        self.work.release(PointerKind::Mouse, windows, reports);
        self.stays();
    }

    /// No window holds it any more: how far it travels is nobody's business.
    fn stays(&mut self) {
        if let Some(travel) = self.travel.take() {
            travel.destroy();
        }
        self.work.travels = false;
    }
}

struct Repeat {
    key: u32,
    at: Instant,
}

struct Keys {
    keyboard: WlKeyboard,
    layout: xkb::Keyboard,
    /// The window it is on, and the serial it came there with.
    focused: Option<u32>,
    entered: u32,
    held: crate::Modifiers,
    /// The pause before a held key is counted again, and between the counts after. `None`: never.
    pace: Option<(Duration, Duration)>,
    repeat: Option<Repeat>,
}

impl Keys {
    fn on(&self) -> Option<On> {
        self.focused.map(|window| On {
            window,
            satellite: None,
        })
    }
}

/// A contact that is down, on the surface it landed on.
struct Contact {
    id: i32,
    serial: u32,
    /// Where it is from the corner the content of that window had when it landed.
    at: (f64, f64),
    on: On,
    from: Stands,
    /// The compositor goes on measuring it from there.
    stays: bool,
    /// It is the one the system follows in that window: the first to land there while none was down on it.
    first: bool,
}

impl Contact {
    /// Where the compositor says it is, from the corner the content of its window had when it landed.
    ///
    /// KWin measures a contact from the part of a window that is under it by now, or from the window that has the parts
    /// where there is none, and does not say from which. So of those it would be over if it were measured from them, it
    /// is the one that has it nearest to where it was.
    fn measured(&self, windows: &Vec<Own>, (x, y): (f64, f64)) -> Option<(f64, f64)> {
        let own = &find(windows, self.on.window)?.window;
        if self.stays {
            return Some(own.in_window(self.on.satellite, (x, y)));
        }
        let from = |key, there| self.from.measure(windows.stands(key), there);
        let itself = from(own.key, own.in_window(self.on.satellite, (x, y)));
        if !is_part(windows, self.on) {
            return Some(itself);
        }
        let whole = On {
            window: own.known().0.key,
            satellite: None,
        };
        let areas = areas(windows);
        let others = areas.iter().filter_map(|area| {
            let of = &find(windows, area.on.window)?.window;
            let (known, (left, top)) = of.known();
            let (x, y) = of.in_window(area.on.satellite, (x, y));
            let there = scene_at(&areas, whole, (x + left, y + top));
            let under = there.map_or(whole, |(under, _)| under);
            (known.key == whole.window && under == area.on).then(|| from(area.on.window, (x, y)))
        });
        let far = |at: &(f64, f64)| (at.0 - self.at.0).hypot(at.1 - self.at.1);
        (others.chain([itself])).min_by(|a, b| far(a).total_cmp(&far(b)))
    }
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
    /// The one it arrived over, until it says where there: some compositors say that in its next frame.
    comes: Option<On>,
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
    pub(super) clipboard: Selection,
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
            clipboard: Selection::default(),
            tablet: devices
                .tablets
                .as_ref()
                .map(|tablets| tablets.get_tablet_seat(&seat, queue, ())),
            pens: Vec::new(),
            seat,
        }
    }

    /// Whether a window of the application has its keyboard.
    pub(super) fn is_typed_in(&self) -> bool {
        self.keys
            .as_ref()
            .is_some_and(|keys| keys.focused.is_some())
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
fn worked<'a>(windows: &'a [Own], surface: &WlSurface) -> Option<(&'a Own, On)> {
    windows
        .iter()
        .find_map(|own| Some((own, own.window.worked_by(surface)?)))
}

/// The same, and where a place on that surface is from the corner of the window's content.
pub(super) fn worked_at(
    windows: &[Own],
    surface: &WlSurface,
    at: (f64, f64),
) -> Option<(On, (f64, f64))> {
    let (_, on) = worked(windows, surface)?;
    Some((on, moved_on(windows, on, at)?))
}

/// Where another place on the same surface is from there.
pub(super) fn moved_on(windows: &[Own], on: On, at: (f64, f64)) -> Option<(f64, f64)> {
    Some(find(windows, on.window)?.window.in_window(on.satellite, at))
}

/// Which surface of which window `surface` is.
fn spot_of(windows: &[Own], surface: &WlSurface) -> Option<Spot> {
    let scene = worked(windows, surface).map(|(_, on)| Spot::Scene(on));
    let part = |own: &Own| {
        let part = own.frame.as_ref()?.part(surface)?;
        Some(Spot::Frame(own.window.key, part))
    };
    scene.or_else(|| windows.iter().find_map(part))
}

/// A person came to a window, and may have moved it since they were there.
fn come_back(windows: &[Own], key: Option<u32>) {
    if let Some(own) = key.and_then(|key| find(windows, key)) {
        own.window.strays();
    }
}

pub(super) fn find(windows: &[Own], key: u32) -> Option<&Own> {
    windows.iter().find(|own| own.window.key == key)
}

/// The window the compositor knows a surface as a part of, and where what is seen there begins from the corner of the
/// content of that one.
fn origin(windows: &[Own], spot: Spot) -> Option<(u32, (f64, f64))> {
    match spot {
        Spot::Scene(on) => {
            let (known, corner) = find(windows, on.window)?.window.known();
            Some((known.key, corner))
        }
        Spot::Frame(window, part) => {
            let frame = find(windows, window)?.frame.as_ref()?;
            Some((window, frame.corner(part)))
        }
    }
}

/// What is seen of a window at a place from the corner of its content, and where that is there: a part of it, itself, or
/// the frame around it.
fn seen_at(windows: &[Own], key: u32, (x, y): (f64, f64)) -> Option<(Spot, (f64, f64))> {
    let whole = On {
        window: key,
        satellite: None,
    };
    if let Some((on, there)) = scene_at(&areas(windows), whole, (x, y)) {
        return Some((Spot::Scene(on), there));
    }
    let frame = find(windows, key)?.frame.as_ref()?;
    let part = frame.part_at((x, y))?;
    let (left, top) = frame.corner(part);
    Some((Spot::Frame(key, part), (x - left, y - top)))
}

/// A window or a satellite that is a part of one, as far as a place in it is looked up.
#[derive(Clone, Copy, Debug)]
struct Area {
    on: On,
    /// What it is a part of, and where its corner is from the one of that one's content.
    of: Option<On>,
    corner: (f64, f64),
    size: (u32, u32),
}

/// The windows as areas in the order they were opened, and over them the satellites that are parts.
fn areas(windows: &[Own]) -> Vec<Area> {
    let itself = |window| On {
        window,
        satellite: None,
    };
    let area = |own: &Own| Area {
        on: itself(own.window.key),
        of: own.window.whole().map(|whole| itself(whole.key)),
        corner: own.window.corner(),
        size: own.window.shared().contents(),
    };
    let mut areas: Vec<_> = windows.iter().map(area).collect();
    for window in windows.iter().map(|own| &own.window) {
        let of = itself(window.key);
        if let Some(satellites) = &window.satellites {
            satellites.each_part(|key, corner, size| {
                let satellite = Some(key);
                areas.push(Area {
                    on: On { satellite, ..of },
                    of: Some(of),
                    corner,
                    size,
                });
            });
        }
    }
    areas
}

/// What is at a place of `on`, itself or a part of it, and where that is from the corner of the content of its window. A
/// part lies over what it is of, and over the parts that were made before it.
fn scene_at(areas: &[Area], on: On, (x, y): (f64, f64)) -> Option<(On, (f64, f64))> {
    let mut parts = areas.iter().rev().filter(|area| area.of == Some(on));
    let over = parts.find_map(|part| {
        let (left, top) = part.corner;
        let (under, there) = scene_at(areas, part.on, (x - left, y - top))?;
        let satellite = under.satellite.is_some() && under == part.on;
        Some((under, if satellite { (x, y) } else { there }))
    });
    let itself = || {
        let (width, height) = areas.iter().find(|area| area.on == on)?.size;
        let within = |at: f64, long: u32| (0. ..f64::from(long)).contains(&at);
        (within(x, width) && within(y, height)).then_some((on, (x, y)))
    };
    over.or_else(itself)
}

/// Whether what a surface shows is known to the compositor as a window's: the window itself, or a satellite that is a
/// part of it.
fn is_part(windows: &[Own], on: On) -> bool {
    let satellites = || find(windows, on.window)?.window.satellites.as_ref();
    on.satellite
        .is_none_or(|key| satellites().is_some_and(|all| all.is_part(key)))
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

impl Ground for Vec<Own> {
    fn stands(&self, key: u32) -> Stands {
        let gone = Stands {
            scale: 1.,
            base: key,
            ..Default::default()
        };
        find(self, key).map_or(gone, |own| own.window.stands())
    }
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
    // Only what stands alone has a frame.
    let Some(toplevel) = window.toplevel() else {
        return;
    };
    match act {
        Act::Move => toplevel._move(seat, serial),
        Act::Resize(edge) => toplevel.resize(seat, serial, edge),
        Act::Menu(x, y) => toplevel.show_window_menu(seat, serial, x, y),
        Act::Close => say(reports, window.key, Event::Close),
        Act::Maximize => window.set_maximized(!window.is_maximized()),
        Act::Minimize => window.minimize(),
    }
}

impl State {
    /// The press in progress, which lets the compositor move or resize the window with it.
    pub(super) fn press(&self) -> Option<&Deed> {
        self.pressed.as_ref()
    }

    /// The latest thing a person did, which a request to come to the front follows.
    ///
    /// For Mutter that is to have the keyboard, while a window here has it. It counts a press for no longer than the
    /// pointer is over what was pressed, and a window that opens there because of the press ends that.
    pub(super) fn latest(&self) -> Option<Deed> {
        let did = self.input.as_ref()?;
        let typed_in = |seat: &Seat| {
            let keys = seat.keys.as_ref().filter(|keys| keys.focused.is_some())?;
            Some(Deed {
                seat: seat.seat.clone(),
                serial: keys.entered,
                on: keys.on(),
            })
        };
        let by_focus = self.services.by_focus.then_some(&self.seats);
        let typed_in = by_focus.and_then(|seats| seats.iter().find_map(typed_in));
        Some(typed_in.unwrap_or_else(|| did.clone()))
    }

    /// The surface of what the compositor knows as the window something was done in: a popup is one of its own.
    pub(super) fn place_of(&self, deed: &Deed) -> Option<WlSurface> {
        let on = deed.on?;
        let window = &find(&self.windows, on.window)?.window;
        match on.satellite.filter(|_| !is_part(&self.windows, on)) {
            Some(key) => {
                let popup = window.satellites.as_ref()?.popup(key)?;
                Some(popup.surface.clone())
            }
            None => Some(window.known().0.wl().clone()),
        }
    }

    /// The press of `pointer` in the window `key`, while it is down.
    pub(super) fn grab(&self, key: u32, pointer: PointerKind) -> Option<Grab> {
        let held = |work: &Work| work.held.filter(|on| on.window == key).and(work.over);
        self.seats.iter().find_map(|seat| {
            let (on, serial) = match pointer {
                PointerKind::Mouse => {
                    let mouse = seat.mouse.as_ref()?;
                    let over = held(&mouse.work)?;
                    match mouse.named?.0 {
                        Spot::Scene(on) => (on, mouse.serial),
                        Spot::Frame(..) => (over, mouse.serial),
                    }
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
        let ground = &self.windows;
        match pointer {
            PointerKind::Touch(id) => {
                let Some(touch) = &mut seat.touch else { return };
                if let Some(at) = touch.points.iter().position(|one| one.id as usize == id) {
                    let contact = touch.points.remove(at);
                    let position = physical(contact.at, ground.stands(contact.on.window).scale);
                    say_left(&mut self.reports, contact.on, pointer, position);
                }
            }
            PointerKind::Pen(kind) => {
                for pen in seat.pens.iter_mut().filter(|pen| pen.kind == kind) {
                    pen.over = None;
                    pen.work.end(pointer, ground, &mut self.reports);
                }
            }
            PointerKind::Mouse | PointerKind::Unknown => {}
        }
    }

    /// What is down is not for the run any more: it was to be taken for a drag, and nobody says whether it came up while
    /// that had it.
    pub(super) fn lift_pointer(&mut self, name: u32, pointer: PointerKind) {
        let Some(seat) = self.seats.iter_mut().find(|seat| seat.name == name) else {
            return;
        };
        let ground = &self.windows;
        match pointer {
            PointerKind::Mouse => {
                let mouse = seat.mouse.as_mut();
                if let Some(mouse) = mouse.filter(|mouse| mouse.work.held.is_some()) {
                    mouse.down = 0;
                    mouse.release(ground, &mut self.reports);
                }
            }
            PointerKind::Pen(kind) => {
                for pen in seat.pens.iter_mut().filter(|pen| pen.kind == kind) {
                    pen.work.release(pointer, ground, &mut self.reports);
                }
            }
            PointerKind::Touch(_) | PointerKind::Unknown => self.lose_pointer(name, pointer),
        }
    }

    /// Whether a pointer is down in a window of the run, as far as the compositor said.
    pub(super) fn is_down(&self, name: u32, pointer: PointerKind) -> bool {
        let Some(seat) = self.seats.iter().find(|seat| seat.name == name) else {
            return false;
        };
        let holds = |work: &Work| work.held.is_some();
        match pointer {
            PointerKind::Mouse => seat.mouse.as_ref().is_some_and(|mouse| holds(&mouse.work)),
            PointerKind::Pen(kind) => {
                let mut pens = seat.pens.iter().filter(|pen| pen.kind == kind);
                pens.any(|pen| holds(&pen.work))
            }
            PointerKind::Touch(id) => {
                let points = seat.touch.iter().flat_map(|touch| &touch.points);
                points.map(|one| one.id as usize).any(|one| one == id)
            }
            PointerKind::Unknown => false,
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
                && let Some((_, serial)) = mouse.named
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
        let ground = &self.windows;
        for seat in &mut self.seats {
            if let Some(mouse) = &mut seat.mouse
                && mouse.work.left
            {
                mouse
                    .work
                    .settle(PointerKind::Mouse, ground, &mut self.reports);
                mouse.down = 0;
                mouse.stays();
            }
            for pen in &mut seat.pens {
                let kind = PointerKind::Pen(pen.kind);
                pen.work.settle(kind, ground, &mut self.reports);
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
            let ground = &self.windows;
            pen.work
                .end(PointerKind::Pen(pen.kind), ground, &mut self.reports);
            if let Some(shape) = pen.shape {
                shape.destroy();
            }
            pen.tool.destroy();
        }
        if let Some(text) = seat.text.take() {
            text.destroy();
        }
        seat.clipboard.ended();
        if let Some(data) = seat.data.take()
            && data.version() >= 2
        {
            data.release();
        }
        if let Some(tablet) = seat.tablet.take() {
            tablet.destroy();
        }
        for held in [&mut self.pressed, &mut self.input] {
            if held.as_ref().is_some_and(|held| held.seat == seat.seat) {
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
        let ground = &self.windows;
        mouse
            .work
            .end(PointerKind::Mouse, ground, &mut self.reports);
        mouse.stays();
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
                travel: None,
                named: None,
                place: (0., 0.),
                work: Work {
                    measures: state.services.measures,
                    ..Work::default()
                },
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
                entered: 0,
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
        queue: &QueueHandle<Self>,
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
        let works = matches!(
            &event,
            wl_pointer::Event::Motion { .. } | wl_pointer::Event::Button { .. }
        );
        // A frame groups what one movement of the device said. An old compositor sends none, and each report
        // of a wheel stands alone.
        let whole = match &event {
            wl_pointer::Event::Frame => true,
            wl_pointer::Event::Axis { .. } | wl_pointer::Event::AxisStop { .. } => {
                pointer.version() < 5
            }
            _ => false,
        };
        // Whether what it is over is to be told, and whether it came there just now.
        let mut looks = None;
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                mouse.named = spot_of(&state.windows, &surface).map(|spot| (spot, serial));
                come_back(&state.windows, mouse.named.map(|(spot, _)| spot.window()));
                mouse.is_at(&state.windows, (surface_x, surface_y));
                looks = Some(true);
            }
            wl_pointer::Event::Leave { .. } => {
                mouse.scroll = Scroll::default();
                mouse.leave_edge(&mut state.windows);
                mouse.named = None;
                // From a window that is gone it may come back to the one that holds it.
                let over = mouse.work.over;
                let there = over.is_none_or(|on| find(&state.windows, on.window).is_some());
                let alone = there && alone(&state.windows);
                mouse.work.leave(
                    alone,
                    PointerKind::Mouse,
                    &state.windows,
                    &mut state.reports,
                );
                if mouse.work.held.is_none() {
                    mouse.down = 0;
                    mouse.stays();
                }
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                mouse.is_at(&state.windows, (surface_x, surface_y));
                looks = Some(false);
            }
            wl_pointer::Event::Button {
                serial,
                button,
                state: change,
                ..
            } => {
                let pressed = change == WEnum::Value(wl_pointer::ButtonState::Pressed);
                if pressed && mouse.down == 0 {
                    // What is under it may be another part of the window by now.
                    mouse.look(
                        &mut state.windows,
                        &mut state.reports,
                        &mut state.cursors,
                        &state.services,
                        false,
                    );
                    mouse.serial = serial;
                }
                state.input = Some(Deed {
                    seat: seat.seat.clone(),
                    serial,
                    on: mouse.work.over,
                });
                if pressed {
                    state.pressed = state.input.clone();
                }
                if let Some(edge) = &mut mouse.edge
                    && let Some((frame, native)) = frame_of(&mut state.windows, edge.window)
                {
                    edge.down = pressed;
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
                if mouse.work.over.is_some() {
                    if pressed {
                        mouse.work.press(&state.windows);
                        mouse.down += 1;
                    }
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
                                position: mouse.work.place(&state.windows),
                                primary: true,
                            },
                        );
                    }
                    if !pressed {
                        mouse.down = mouse.down.saturating_sub(1);
                        if mouse.down == 0 {
                            mouse.release(&state.windows, &mut state.reports);
                        }
                    }
                }
                looks = (!pressed && mouse.down == 0).then_some(false);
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
        if let Some(arrives) = looks {
            mouse.look(
                &mut state.windows,
                &mut state.reports,
                &mut state.cursors,
                &state.services,
                arrives,
            );
        }
        if mouse.travel.is_none() && mouse.may_move(&state.windows) && pointer.version() >= 5 {
            // Without a word for all of one movement the two could not be told apart, which an older one has none for.
            let travels = state.devices.travels.as_ref();
            mouse.travel =
                travels.map(|travels| travels.get_relative_pointer(pointer, queue, *name));
            mouse.work.travels = mouse.travel.is_some();
        }
        if whole {
            let work = &mut mouse.work;
            work.whole(PointerKind::Mouse, &state.windows, &mut state.reports);
            let target = mouse.work.target();
            let scale = target.map_or(1., |on| scale_of(&state.windows, on.window));
            if let Some(travel) = mouse.scroll.take(scale)
                && mouse.work.over.is_some()
                && let Some(target) = target
            {
                say_over(&mut state.reports, target, Event::Wheel(travel));
            }
        }
        if let Some(away) = away {
            state.drag_mouse(*name, away);
        } else if works {
            state.drag_refused(*name, PointerKind::Mouse);
        }
    }
}

impl Dispatch<ZwpRelativePointerV1, u32> for State {
    fn event(
        state: &mut Self,
        _: &ZwpRelativePointerV1,
        event: zwp_relative_pointer_v1::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let zwp_relative_pointer_v1::Event::RelativeMotion { dx, dy, .. } = event else {
            return;
        };
        let mut seats = state.seats.iter_mut();
        let seat = seats.find(|seat| seat.name == *name);
        if let Some(mouse) = seat.and_then(|seat| seat.mouse.as_mut()) {
            let work = &mut mouse.work;
            work.travelled(
                (dx, dy),
                PointerKind::Mouse,
                &state.windows,
                &mut state.reports,
            );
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
                let on = state.windows.iter().find(|own| *own.window.wl() == surface);
                keys.focused = on.map(|own| own.window.key);
                keys.entered = serial;
                come_back(&state.windows, keys.focused);
                state.input = Some(Deed {
                    seat: seat.seat.clone(),
                    serial,
                    on: keys.on(),
                });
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
                state.input = Some(Deed {
                    seat: seat.seat.clone(),
                    serial,
                    on: keys.on(),
                });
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
                    from: state.windows.stands(on.window),
                    stays: state.services.measures != Measures::Now,
                    first: touch.points.iter().all(|one| one.on.window != on.window),
                };
                state.input = Some(Deed {
                    seat: seat.seat.clone(),
                    serial,
                    on: Some(on),
                });
                state.pressed = state.input.clone();
                own.window.strays();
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
                let Some(at) = contact.measured(&state.windows, (x, y)) else {
                    return;
                };
                contact.at = at;
                say_over(
                    &mut state.reports,
                    contact.on,
                    Event::PointerMoved {
                        kind: kind(id),
                        position: physical(at, scale_of(&state.windows, contact.on.window)),
                        primary: contact.first,
                    },
                );
                state.drag_refused(*name, kind(id));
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
                state.drag_refused(*name, kind(id));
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
                comes: None,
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
                    &state.windows,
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
                let ground = windows;
                let frame = std::mem::take(&mut pen.frame);
                let goes = |stroke: &Stroke| matches!(stroke, Stroke::In(..) | Stroke::Out);
                let works = pen.over.is_some() && !frame.iter().all(goes);
                for stroke in frame {
                    if let Stroke::In(serial, on) = stroke {
                        (pen.over, pen.comes) = (on.map(|_| serial), on);
                        if let Some(on) = on
                            && let Some(own) = find(windows, on.window)
                        {
                            pen.work.left = false;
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
                    if let Stroke::Out = stroke {
                        (pen.over, pen.comes) = (None, None);
                        pen.work
                            .leave(alone(windows), kind, ground, &mut state.reports);
                        continue;
                    }
                    if pen.over.is_none() {
                        continue;
                    }
                    if let Some(on) = pen.comes.take()
                        && let Some(own) = find(windows, on.window)
                    {
                        let there = match stroke {
                            Stroke::Move(x, y) => own.window.in_window(on.satellite, (x, y)),
                            _ => pen.work.there,
                        };
                        pen.work.enter(on, there, kind, ground, &mut state.reports);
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
                    let position = pen.work.place(ground);
                    match stroke {
                        Stroke::In(..) | Stroke::Out => {}
                        Stroke::Move(x, y) => {
                            if let Some(over) = pen.work.over
                                && let Some(own) = find(windows, over.window)
                            {
                                let there = own.window.in_window(over.satellite, (x, y));
                                pen.work.moved(there, kind, ground, &mut state.reports);
                            }
                        }
                        Stroke::Down(serial) => {
                            // The tip is a press the compositor will move or resize the window by.
                            state.input = Some(Deed {
                                seat: seat.seat.clone(),
                                serial,
                                on: pen.work.over,
                            });
                            state.pressed = state.input.clone();
                            pen.serial = serial;
                            pen.work.press(ground);
                            let down = press(Button::Contact(kind), true, position);
                            say_over(&mut state.reports, target, down);
                        }
                        Stroke::Up => {
                            let up = press(Button::Contact(kind), false, position);
                            say_over(&mut state.reports, target, up);
                            pen.work.release(kind, ground, &mut state.reports);
                        }
                        Stroke::Button(serial, button, pressed) => {
                            state.input = Some(Deed {
                                seat: seat.seat.clone(),
                                serial,
                                on: pen.work.over,
                            });
                            let change = press(tool_button(kind, button), pressed, position);
                            say_over(&mut state.reports, target, change);
                        }
                    }
                }
                let seat = seat.name;
                if works {
                    state.drag_refused(seat, kind);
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
delegate_noop!(State: ZwpRelativePointerManagerV1);
delegate_noop!(State: ZwpTextInputManagerV3);

#[cfg(test)]
mod tests {
    use super::*;

    fn scroll(change: impl FnOnce(&mut Scroll)) -> Option<Wheel> {
        let mut scroll = Scroll::default();
        change(&mut scroll);
        scroll.take(1.5)
    }

    impl<F: Fn(u32) -> Stands> Ground for F {
        fn stands(&self, window: u32) -> Stands {
            self(window)
        }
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
    const GROUND: &fn(u32) -> Stands = &((|key| Stands {
        scale: if key == 0 { 2. } else { 1. },
        base: key,
        ..Stands::default()
    }) as fn(u32) -> Stands);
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
    fn a_button_of_a_pen_is_what_other_programs_take_it_for() {
        let is = |tool, button| {
            let kind = PointerKind::Pen(tool);
            match tool_button(kind, button) {
                Button::Contact(told) => (told == kind, PointerButton::Primary),
                Button::Secondary(told) => (told == kind, PointerButton::Secondary),
                Button::Other(told, button) => (told == kind, button),
            }
        };
        // A desktop gives these numbers to what a person chose for a button, whichever that is on the barrel.
        assert_eq!(is(Tool::Pen, 0x14c), (true, PointerButton::Secondary));
        assert_eq!(is(Tool::Pen, 0x14b), (true, PointerButton::Middle));
        assert_eq!(is(Tool::Eraser, 0x149), (true, PointerButton::Back));
        // A mouse that works on a tablet has the buttons of one.
        assert_eq!(is(Tool::Mouse, RIGHT), (true, PointerButton::Secondary));
        assert_eq!(is(Tool::Mouse, SIDE), (true, PointerButton::Back));
    }

    #[test]
    fn what_is_seen_at_a_place_is_the_part_that_lies_on_top_there() {
        // A page; two parts beside it that overlap, the first with a part of its own; and a window apart from them.
        let on = |window, satellite| On { window, satellite };
        let area = |key, of: Option<u32>, corner, size| Area {
            on: on(key, None),
            of: of.map(|key| on(key, None)),
            corner,
            size,
        };
        let windows = [
            area(1, None, (0., 0.), (300, 200)),
            area(2, Some(1), (280., 40.), (100, 100)),
            area(3, Some(1), (360., 40.), (100, 100)),
            area(4, None, (0., 0.), (500, 500)),
            area(5, Some(2), (70., 20.), (50, 50)),
            // And a satellite of the page, below it: that is told of in the places of the page.
            Area {
                on: on(1, Some(7)),
                ..area(1, Some(1), (40., 200.), (60, 60))
            },
        ];
        let at = |x, y| {
            let (on, there) = scene_at(&windows, on(1, None), (x, y))?;
            Some((on.satellite.unwrap_or(on.window), there))
        };
        assert_eq!(at(50., 210.), Some((7, (50., 210.))), "a satellite");
        assert_eq!(at(10., 10.), Some((1, (10., 10.))));
        assert_eq!(at(290., 50.), Some((2, (10., 10.))), "over the page");
        assert_eq!(at(355., 65.), Some((5, (5., 5.))), "over what it is of");
        assert_eq!(
            at(365., 65.),
            Some((3, (5., 25.))),
            "one made later covers both"
        );
        assert_eq!(at(470., 50.), None, "a window apart is not looked at");
        assert_eq!(at(300., 10.), None);
    }

    #[test]
    fn a_pointer_that_is_down_stays_with_the_surface_it_went_down_on() {
        let (mut work, mut to) = (Work::default(), Reports::new());
        work.enter(PALETTE, AT, MOUSE, GROUND, &mut to);
        work.press(GROUND);
        // A compositor that lets it go to another surface of the window says so in two steps.
        work.leave(false, MOUSE, GROUND, &mut to);
        work.enter(WINDOW, AT, MOUSE, GROUND, &mut to);
        work.settle(MOUSE, GROUND, &mut to);
        assert_eq!(work.target(), Some(PALETTE));
        // Let go there, it is over that one from now on.
        work.release(MOUSE, GROUND, &mut to);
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
        work.enter(WINDOW, (10., 20.), MOUSE, GROUND, &mut to);
        work.press(GROUND);
        work.leave(false, MOUSE, GROUND, &mut to);
        work.enter(OTHER, (300., 5.), MOUSE, GROUND, &mut to);
        work.moved((301., 5.), MOUSE, GROUND, &mut to);
        assert_eq!(to.len(), 1, "where that is from the first nobody knows");
        assert_eq!(work.target(), Some(WINDOW));
        assert_eq!(work.place(GROUND), (20., 40.), "where it was last there");
        // Back in the window it went down on, it moves there again.
        work.leave(false, MOUSE, GROUND, &mut to);
        work.enter(WINDOW, (30., 20.), MOUSE, GROUND, &mut to);
        assert_eq!(work.place(GROUND), (60., 40.));
        work.leave(false, MOUSE, GROUND, &mut to);
        work.enter(OTHER, (302., 6.), MOUSE, GROUND, &mut to);
        work.release(MOUSE, GROUND, &mut to);
        assert_eq!(
            work.place(GROUND),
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

    /// `OTHER` is attached to `WINDOW` with its corner there, in the units of that one.
    fn attached(x: f64, y: f64) -> impl Fn(u32) -> Stands {
        move |key| Stands {
            scale: if key == 0 { 2. } else { 1. },
            base: 0,
            corner: if key == 0 { (0., 0.) } else { (x, y) },
            goes: if key == 0 { (0., 0.) } else { (x, y) },
            size: if key == 0 { (300., 200.) } else { (160., 140.) },
            flies: false,
        }
    }

    #[test]
    fn a_mouse_is_as_far_as_it_travelled_while_the_window_under_it_moves() {
        let (mut work, mut to) = (Work::default(), Reports::new());
        let (rests, there) = (attached(300., 40.), attached(320., 40.));
        let flies = |key| Stands {
            flies: true,
            ..rests(key)
        };
        work.enter(OTHER, (10., 5.), MOUSE, &rests, &mut to);
        work.press(&rests);
        work.travels = true;
        // Said both ways it moved once.
        work.moved((30., 5.), MOUSE, &rests, &mut to);
        work.travelled((20., 0.), MOUSE, &rests, &mut to);
        assert_eq!((work.at, to.len()), ((30., 5.), 2));
        work.whole(MOUSE, &rests, &mut to);
        // On its way nobody knows which place this is measured from. Compositors say the two in either order.
        work.moved((22., 5.), MOUSE, &flies, &mut to);
        work.travelled((12., 0.), MOUSE, &flies, &mut to);
        work.whole(MOUSE, &flies, &mut to);
        assert_eq!((work.at, to.len()), ((42., 5.), 3));
        work.travelled((1., 0.), MOUSE, &flies, &mut to);
        work.moved((23., 5.), MOUSE, &flies, &mut to);
        work.whole(MOUSE, &flies, &mut to);
        assert_eq!((work.at, to.len()), ((43., 5.), 4));
        // It went along with the window, and the compositor has no other place in it to tell.
        work.travelled((2., 0.), MOUSE, &there, &mut to);
        work.whole(MOUSE, &there, &mut to);
        assert_eq!(work.at, (45., 5.));
        // At rest it is where the compositor says, whatever was counted.
        work.moved((20., 5.), MOUSE, &there, &mut to);
        work.whole(MOUSE, &there, &mut to);
        assert_eq!(work.at, (40., 5.));
        // One that only says where it is has to be believed.
        work.travelled((0., 0.), MOUSE, &flies, &mut to);
        work.moved((60., 5.), MOUSE, &flies, &mut to);
        work.whole(MOUSE, &flies, &mut to);
        assert_eq!(work.at, (60., 5.));
    }

    #[test]
    fn a_pointer_that_is_down_is_measured_from_where_the_window_stood_then() {
        let (mut work, mut to) = (Work::default(), Reports::new());
        work.enter(OTHER, (10., 5.), MOUSE, &attached(300., 40.), &mut to);
        work.press(&attached(300., 40.));
        work.moved((30., 5.), MOUSE, &attached(300., 40.), &mut to);
        assert_eq!(work.at, (30., 5.));
        // It follows the pointer, which is where it was in it. From where it stood the pointer is as far as it went.
        work.moved((10., 5.), MOUSE, &attached(320., 40.), &mut to);
        assert_eq!(work.at, (30., 5.));
        work.moved((10., 6.), MOUSE, &attached(320., 40.), &mut to);
        assert_eq!(work.at, (30., 6.));
        // Up, it is where it is in the window as that stands now.
        work.release(MOUSE, &attached(320., 40.), &mut to);
        assert_eq!(work.at, (10., 6.));
        assert_eq!(
            told(to),
            [(3, None, "entered")]
                .into_iter()
                .chain([(3, None, "moved"); 4])
                .collect::<Vec<_>>()
        );
    }

    /// Pulls `OTHER` by a mouse that is down in it, along the sides of `WINDOW`, on a compositor that `measures` so and is
    /// `thought` to. Returns what it is thought to do in the end, and how often the mouse was not where it is.
    fn pulls(measures: Measures, thought: Measures, by: &[(f64, f64)]) -> (Measures, usize) {
        let (mut work, mut to) = (Work::default(), Reports::new());
        let (first, grip) = ((300., 40.), (10., 5.));
        let (mut corner, mut at, mut stood) = (first, plus(first, grip), first);
        (work.measures, work.travels) = (thought, thought != measures);
        let ground = attached(first.0, first.1);
        work.enter(OTHER, grip, MOUSE, &ground, &mut to);
        work.press(&ground);
        let mut wrong = 0;
        for step in by {
            let ground = attached(corner.0, corner.1);
            at = plus(at, *step);
            let over = ground(3).has(less(at, corner));
            if measures == Measures::Now || measures == Measures::Over && over {
                stood = corner;
            }
            work.moved(less(at, stood), MOUSE, &ground, &mut to);
            if work.travels {
                work.travelled(*step, MOUSE, &ground, &mut to);
            }
            work.whole(MOUSE, &ground, &mut to);
            let off = less(work.at, less(at, first));
            wrong += usize::from(off.0.hypot(off.1) > 1e-6);
            // It goes where the hand has it, beside the other or below it.
            let (x, y) = less(at, grip);
            corner = if x > 220. {
                (300., y.clamp(-140., 200.))
            } else {
                (x.max(-160.), 200.)
            };
        }
        (work.measures, wrong)
    }

    #[test]
    fn a_mouse_that_pulls_a_window_is_where_it_is_however_the_compositor_measures_it() {
        use Measures::{Down, Now, Over};
        let mut by = Vec::new();
        for (times, step) in [
            (6, (0., 4.)),
            (6, (1., 16.)),
            (3, (0., 5.)),
            // Up again it is out of the window with every step, and that comes after it.
            (3, (0., -4.)),
            (4, (0., -20.)),
            (9, (-2., 17.)),
            // Around the corner, where the window goes away from under it.
            (12, (-12., 1.)),
            (5, (-3., 9.)),
            (8, (15., -8.)),
            (9, (6., -14.)),
        ] {
            by.extend([step].repeat(times));
        }
        for measures in [Now, Over, Down] {
            assert_eq!(pulls(measures, measures, &by), (measures, 0));
            // Of one that nobody knows it is found out as soon as the window moves.
            assert_eq!(pulls(measures, Down, &by), (measures, 0));
        }
    }

    #[test]
    fn a_mouse_that_travels_on_at_the_edge_of_the_screen_says_nothing_of_the_compositor() {
        let (mut work, mut to) = (Work::default(), Reports::new());
        let (rests, there) = (attached(300., 40.), attached(320., 40.));
        (work.measures, work.travels) = (Measures::Down, true);
        work.enter(OTHER, (10., 5.), MOUSE, &rests, &mut to);
        work.press(&rests);
        work.travelled((50., 0.), MOUSE, &there, &mut to);
        work.whole(MOUSE, &there, &mut to);
        assert_eq!(work.measures, Measures::Down);
    }

    #[test]
    fn a_pointer_that_is_down_goes_on_over_a_window_that_is_attached_to_the_one_that_holds_it() {
        let (mut work, mut to) = (Work::default(), Reports::new());
        let ground = attached(300., 40.);
        work.enter(WINDOW, (290., 50.), MOUSE, &ground, &mut to);
        work.press(&ground);
        work.leave(false, MOUSE, &ground, &mut to);
        work.enter(OTHER, (5., 12.), MOUSE, &ground, &mut to);
        assert_eq!(work.target(), Some(WINDOW));
        assert_eq!(
            work.place(&ground),
            (610., 104.),
            "in the pixels of the one that holds it"
        );
        work.release(MOUSE, &ground, &mut to);
        assert_eq!(work.place(&ground), (5., 12.));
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
    fn a_mouse_at_rest_stays_where_it_is_as_the_window_under_it_goes_to_another_place() {
        let (mut work, mut to) = (Work::default(), Reports::new());
        let rests = attached(300., 40.);
        work.enter(WINDOW, (310., 45.), MOUSE, &rests, &mut to);
        work.press(&rests);
        // It is pulled there by the pointer that is down in the other, and goes on under it to (290, 30).
        let flies = |key| Stands {
            flies: true,
            goes: if key == 0 { (0., 0.) } else { (290., 30.) },
            ..rests(key)
        };
        work.leave(false, MOUSE, &flies, &mut to);
        work.enter(OTHER, (10., 5.), MOUSE, &flies, &mut to);
        assert_eq!(work.at, (310., 45.), "said before it went");
        work.moved((20., 15.), MOUSE, &flies, &mut to);
        assert_eq!(work.at, (310., 45.), "and said once it is there");
        // Where nothing is on its way there is one place.
        work.moved((20., 15.), MOUSE, &rests, &mut to);
        assert_eq!(work.at, (320., 55.));
    }

    #[test]
    fn a_pointer_taken_away_while_it_is_down_is_gone_once_nothing_else_has_it() {
        let (mut work, mut to) = (Work::default(), Reports::new());
        work.enter(PALETTE, AT, MOUSE, GROUND, &mut to);
        work.press(GROUND);
        work.leave(false, MOUSE, GROUND, &mut to);
        assert_eq!(to.len(), 1, "it may be over another surface next");
        work.settle(MOUSE, GROUND, &mut to);
        assert_eq!(work.target(), None);
        assert_eq!(told(to), [(0, Some(7), "entered"), (0, Some(7), "left")]);
    }

    #[test]
    fn a_surface_gone_from_under_the_pointer_is_left() {
        let (mut work, mut to) = (Work::default(), Reports::new());
        work.enter(PALETTE, AT, MOUSE, GROUND, &mut to);
        // The compositor closed it: the next thing said is that the pointer is over what lay under it.
        work.enter(WINDOW, AT, MOUSE, GROUND, &mut to);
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
        work.enter(WINDOW, AT, MOUSE, GROUND, &mut to);
        work.press(GROUND);
        work.leave(true, MOUSE, GROUND, &mut to);
        assert_eq!(work.target(), None);
        assert_eq!(told(to), [(0, None, "entered"), (0, None, "left")]);
        // Up over the surface it went down on says nothing more than the button did.
        let mut to = Reports::new();
        work.enter(WINDOW, AT, MOUSE, GROUND, &mut to);
        work.press(GROUND);
        work.release(MOUSE, GROUND, &mut to);
        work.leave(true, MOUSE, GROUND, &mut to);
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
