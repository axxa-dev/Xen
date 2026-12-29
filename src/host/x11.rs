//! The host on X11 (D-0041).
//!
//! One connection and every window of the run on it. What the server says is turned into [`port::Event`]s and handed
//! to the host in the order it arrived, each with the window it is about; then the loop sleeps on the connection, on
//! the pipe an application wakes it by and on the nearest deadline. At rest it sleeps without a deadline.
//!
//! Renderers have a connection of their own. A driver may read it from a thread, and an event of the host's that came
//! with what it reads would wait in the library with nothing to wake the loop.
//!
//! The server paces nothing. Pixels it lost and a redraw the host asked of its window are answered alike, at the
//! end of the turn they arrived in; the frames an application asks for are drawn by the host itself, which is how
//! it can tell them apart (D-0039).

use super::{
    Host, Win, port, portal,
    unix::{Waker, names, timeout},
    xkb,
};
use crate::{
    CarryEnd, Cursor, Handover, Modifiers, Monitor, PointerButton, Rect, Render, ResizeEdge, Sides,
    WindowKind, WindowLevel, WindowOptions,
    editor::Composition,
    handover::Wish,
    input::{Point, PointerKind, Wheel},
};
use kbvm::xkb::x11::KbvmX11Ext as _;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::{Connection as _, RequestConnection as _},
    properties::{WmSizeHints, WmSizeHintsSpecification},
    protocol::{
        Event,
        present::{self, ConnectionExt as _},
        randr::{self, ConnectionExt as _},
        xinput::{self, ConnectionExt as _, PointerEventFlags, XIEventMask},
        xkb::{self as xkb_x11, ConnectionExt as _},
        xproto::{
            self, AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConfigureWindowAux,
            ConnectionExt as _, CreateWindowAux, EventMask, PropMode, WindowClass,
        },
    },
    resource_manager::{self, Database},
    wrapper::ConnectionExt as _,
    xcb_ffi::{XCBConnection, load_libxcb},
};
use xen_x11_handle::{Display, Window as Owned};

mod attached;
mod canvas;
mod carry;
pub(super) mod clipboard;
mod devices;
mod files;
mod front;
mod gives;
mod ibus;
mod screens;

/// Whether this session speaks X11: it names a display.
pub(super) fn offered() -> bool {
    std::env::var_os("DISPLAY").is_some_and(|value| !value.is_empty())
}

x11rb::atom_manager! {
    /// The names this host says to the server and to the window manager.
    Atoms: AtomsCookie {
        WM_PROTOCOLS,
        WM_DELETE_WINDOW,
        WM_STATE,
        WM_CHANGE_STATE,
        WM_CLIENT_MACHINE,
        UTF8_STRING,
        INCR,
        RESOURCE_MANAGER,
        _MOTIF_WM_HINTS,
        _NET_WM_NAME,
        _NET_WM_PID,
        _NET_WM_PING,
        _NET_WM_STATE,
        _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_MAXIMIZED_VERT,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_STATE_HIDDEN,
        _GTK_EDGE_CONSTRAINTS,
        _NET_WM_STATE_ABOVE,
        _NET_WM_STATE_DEMANDS_ATTENTION,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_STATE_SKIP_PAGER,
        _KDE_NET_WM_STATE_SKIP_SWITCHER,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_NORMAL,
        _NET_WM_WINDOW_TYPE_UTILITY,
        _NET_WM_WINDOW_TYPE_DIALOG,
        _NET_WM_WINDOW_TYPE_NOTIFICATION,
        _NET_WM_WINDOW_TYPE_DND,
        _NET_WM_WINDOW_OPACITY,
        _NET_WM_MOVERESIZE,
        _NET_MOVERESIZE_WINDOW,
        _NET_ACTIVE_WINDOW,
        _NET_STARTUP_ID,
        _NET_STARTUP_INFO_BEGIN,
        _NET_STARTUP_INFO,
        _NET_FRAME_EXTENTS,
        _NET_WM_USER_TIME,
        _NET_WORKAREA,
        _NET_CURRENT_DESKTOP,
        _NET_SUPPORTED,
        _NET_SUPPORTING_WM_CHECK,
        _GTK_FRAME_EXTENTS,
        XdndAware,
        XdndProxy,
        XdndEnter,
        XdndPosition,
        XdndStatus,
        XdndLeave,
        XdndDrop,
        XdndFinished,
        XdndSelection,
        XdndActionCopy,
        XdndTypeList,
        TARGETS,
        text_uri_list: b"text/uri-list",
        // The property a dropped list is asked into.
        XEN_DROPPED,
        // The axes only a pen has.
        pressure: b"Abs Pressure",
        tilt_x: b"Abs Tilt X",
        tilt_y: b"Abs Tilt Y",
    }
}

/// What the host asked of its window that takes the loop's own state to do: carried out after the host's turn.
#[derive(Debug)]
enum Command {
    Ime(port::Ime),
    Cursor(Cursor),
    /// Have the keyboard, by the leave of another program if there is one.
    Focus(Option<Handover>),
    /// Be shown as an icon.
    Minimize,
    /// Go with the press in progress, moved or resized the way the window manager numbers it.
    Manage(u32),
    /// Carry on with the pointer that is down.
    Carry(port::Held),
    /// Show what was painted last under it, of this size.
    Carried((u32, u32)),
}

/// The limits an application set on its window, in logical units: what the window manager is told of them
/// depends on the scale.
#[derive(Clone, Copy, Debug)]
struct Limits {
    min: Option<(f32, f32)>,
    max: Option<(f32, f32)>,
    resizable: bool,
}

/// The part of the window both the host and the loop touch.
#[derive(Debug)]
struct Shared {
    /// The surface, in physical pixels.
    size: (u32, u32),
    /// Physical pixels to one logical unit.
    scale: f64,
    /// The outer corner on the screen and that of the surface, once the server has said where the window is.
    position: Option<(i32, i32)>,
    corner: Option<(i32, i32)>,
    maximized: bool,
    fullscreen: bool,
    minimized: bool,
    tiled: Sides,
    /// Shown, as far as this window asked.
    visible: bool,
    /// The server lost pixels.
    redraw: bool,
    /// The host asked to draw.
    asked: bool,
    /// When a frame was given to the server that it has not said is shown, and whether it ever says so: it does of
    /// what a graphics driver presents.
    given: Option<Instant>,
    completes: bool,
    /// What is left to do until the window has its first size, if that is to fit the screen.
    first: Option<screens::First>,
    commands: Vec<Command>,
    /// What is under the pointer while something is carried from here; kept for its memory.
    carried: Vec<u32>,
}

impl Shared {
    /// Until when the frame that was given last is waited for at the latest. A server inside a compositor says of a
    /// window nobody sees that its frame is shown once a second; one that says nothing for longer is not waited for.
    fn waits_until(&self) -> Option<Instant> {
        let latest = self.given.filter(|_| self.completes)? + LATE;
        (latest > Instant::now()).then_some(latest)
    }

    /// Whether the host asked to draw and there is a size to draw for.
    fn wants(&self) -> bool {
        self.asked && self.first.is_none()
    }
}

/// What panels leave of each screen, once a window was told how far those go around it, and until that may be something
/// else.
type Areas = Arc<Mutex<Option<Vec<port::Area>>>>;

/// Where a window is asked to stand: the corner of whatever the window manager puts around it, or of its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Position {
    Outer((i32, i32)),
    Content((i32, i32)),
}

/// A window behind the host's port.
#[derive(Debug)]
struct Native {
    /// What the host calls it.
    key: u32,
    atoms: Atoms,
    root: u32,
    limits: Limits,
    /// It stands against another window, and is typed in through the one that stands alone.
    attached: bool,
    /// Whoever puts windows on the screen puts one where the program asks for it.
    placed: bool,
    /// It has a visual with alpha, and somebody composes the screen from what the windows show.
    clear: bool,
    areas: Areas,
    shared: Mutex<Shared>,
    // Last: nothing above is said to the server after the window is gone.
    window: Owned,
}

/// How long a frame is waited for that the server does not say is shown.
const LATE: Duration = Duration::from_millis(1200);

/// The largest length the protocol carries.
fn length(value: f64) -> u32 {
    (value.round() as u32).clamp(1, u32::from(u16::MAX))
}

/// Physical pixels of a size in logical units.
fn physical((width, height): (f32, f32), scale: f64) -> (u32, u32) {
    (
        length(f64::from(width) * scale),
        length(f64::from(height) * scale),
    )
}

impl Native {
    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn conn(&self) -> &XCBConnection {
        self.window.connection()
    }

    fn id(&self) -> u32 {
        self.window.id()
    }

    /// Takes the need to draw, once the server is ready for what the host asked for itself.
    fn take_redraw(&self) -> Option<port::Event<'static>> {
        let mut shared = self.shared();
        if std::mem::take(&mut shared.redraw) {
            shared.asked = false;
            return Some(port::Event::Redraw);
        }
        let ready = shared.wants() && shared.waits_until().is_none();
        ready.then(|| {
            shared.asked = false;
            port::Event::Requested
        })
    }

    /// Asks the window manager, which listens on the root for what windows want of it.
    fn to_root(&self, kind: u32, data: [u32; 5]) {
        let message = ClientMessageEvent::new(32, self.id(), kind, data);
        let _ = self.conn().send_event(
            false,
            self.root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            message,
        );
    }

    /// Adds or removes up to two states of the window among the others.
    fn state(&self, add: bool, first: u32, second: u32) {
        // The fourth number says an application asks, rather than a pager.
        self.to_root(
            self.atoms._NET_WM_STATE,
            [u32::from(add), first, second, 1, 0],
        );
    }

    /// Asks the window manager to have the content of the window begin there, and to have it as large as this.
    fn ask_place(&self, (x, y): (i32, i32), size: Option<(u32, u32)>) {
        // Which of the four numbers count, that they are those of the content, and that an application asks.
        let counts = if size.is_some() { 0b1111 } else { 0b0011 };
        let what = 10 | counts << 8 | 1 << 12;
        let (width, height) = size.unwrap_or_default();
        let there = [what, x as u32, y as u32, width, height];
        self.to_root(self.atoms._NET_MOVERESIZE_WINDOW, there);
    }

    /// Tells the window manager the sizes the window may take, and where it was asked to stand.
    fn hint(&self, size: (u32, u32), scale: f64, position: Option<Position>) {
        let sized = |(width, height): (u32, u32)| (width as i32, height as i32);
        let mut hints = WmSizeHints::new();
        hints.position = position.map(|position| {
            let (Position::Outer((x, y)) | Position::Content((x, y))) = position;
            (WmSizeHintsSpecification::UserSpecified, x, y)
        });
        hints.win_gravity =
            matches!(position, Some(Position::Content(_))).then_some(xproto::Gravity::STATIC);
        if self.limits.resizable {
            hints.min_size = self.limits.min.map(|min| sized(physical(min, scale)));
            hints.max_size = self.limits.max.map(|max| sized(physical(max, scale)));
        } else {
            hints.min_size = Some(sized(size));
            hints.max_size = Some(sized(size));
        }
        let _ = hints.set_normal_hints(self.conn(), self.id());
    }

    /// Asks for a surface of this size, and for the outer corner to stand there as far as it is said where.
    fn ask(&self, size: (u32, u32), (x, y): (Option<i32>, Option<i32>)) {
        if !self.limits.resizable {
            let (scale, position) = {
                let shared = self.shared();
                (shared.scale, shared.position)
            };
            // A window of one size is told so by its limits, which would refuse the new one.
            self.hint(size, scale, x.zip(y).or(position).map(Position::Outer));
        }
        let asked = ConfigureWindowAux::new().width(size.0).height(size.1);
        let asked = asked.x(x).y(y);
        let _ = self.conn().configure_window(self.id(), &asked);
    }

    /// Reads how the window manager holds the window. `true` when that changed.
    fn read_state(&self) -> bool {
        let atoms = &self.atoms;
        let own = |property, kind| numbers(self.conn(), self.id(), property, kind);
        let states = own(atoms._NET_WM_STATE, AtomEnum::ATOM.into());
        let has = |state: u32| states.contains(&state);
        // The older convention: 3 is a window shown as its icon.
        let iconic = own(atoms.WM_STATE, atoms.WM_STATE).first() == Some(&3);
        let maximized =
            has(atoms._NET_WM_STATE_MAXIMIZED_HORZ) && has(atoms._NET_WM_STATE_MAXIMIZED_VERT);
        let edges = own(atoms._GTK_EDGE_CONSTRAINTS, AtomEnum::CARDINAL.into());
        let edges = edges.first().filter(|_| !maximized);
        let now = (
            maximized,
            has(atoms._NET_WM_STATE_FULLSCREEN),
            has(atoms._NET_WM_STATE_HIDDEN) || iconic,
            edges.copied().map(tiled).unwrap_or_default(),
        );
        let mut shared = self.shared();
        let before = (
            shared.maximized,
            shared.fullscreen,
            shared.minimized,
            shared.tiled,
        );
        (
            shared.maximized,
            shared.fullscreen,
            shared.minimized,
            shared.tiled,
        ) = now;
        before != now
    }
}

impl HasWindowHandle for Native {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.window.window_handle()
    }
}

impl HasDisplayHandle for Native {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.window.display_handle()
    }
}

/// The names or numbers in a property of a window that lists some.
fn numbers(conn: &XCBConnection, window: u32, property: u32, kind: impl Into<u32>) -> Vec<u32> {
    conn.get_property(false, window, property, kind.into(), 0, 1024)
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .and_then(|reply| reply.value32().map(Iterator::collect))
        .unwrap_or_default()
}

/// What GNOME's window manager and those made from it say of the sides of a window: two bits to each, from the top one on
/// clockwise, of which the first says that something is there and the other whether it can be sized all the same.
fn tiled(edges: u32) -> Sides {
    let at = |side: u32| edges >> (2 * side) & 1 != 0;
    Sides {
        top: at(0),
        right: at(1),
        bottom: at(2),
        left: at(3),
    }
}

/// The window manager's number for the way an edge is pulled.
fn direction(edge: ResizeEdge) -> u32 {
    match edge {
        ResizeEdge::NorthWest => 0,
        ResizeEdge::North => 1,
        ResizeEdge::NorthEast => 2,
        ResizeEdge::East => 3,
        ResizeEdge::SouthEast => 4,
        ResizeEdge::South => 5,
        ResizeEdge::SouthWest => 6,
        ResizeEdge::West => 7,
    }
}
/// The same number for moving the whole window.
const MOVE: u32 = 8;

impl port::Window for Native {
    fn display(&self) -> Arc<dyn port::Display> {
        Arc::new(self.window.display().clone())
    }

    fn surface_size(&self) -> (u32, u32) {
        self.shared().size
    }

    fn scale_factor(&self) -> f64 {
        self.shared().scale
    }

    fn request_redraw(&self) {
        self.shared().asked = true;
    }

    fn pre_present_notify(&self) {
        self.shared().given = Some(Instant::now());
    }

    fn takes_frames(&self) -> bool {
        self.shared().first.is_none()
    }

    fn awaits(&self) -> bool {
        self.shared().waits_until().is_some()
    }

    fn canvas(self: Arc<Self>, _clear: bool) -> Result<Box<dyn port::Canvas>, String> {
        Ok(Box::new(canvas::Canvas::new(&self.window)?))
    }

    fn ime(&self, request: port::Ime) {
        self.shared().commands.push(Command::Ime(request));
    }

    fn set_cursor(&self, cursor: Cursor) {
        self.shared().commands.push(Command::Cursor(cursor));
    }

    fn set_title(&self, title: &str) {
        let (conn, id, text) = (self.conn(), self.id(), self.atoms.UTF8_STRING);
        let _ = conn.change_property8(
            PropMode::REPLACE,
            id,
            AtomEnum::WM_NAME,
            text,
            title.as_bytes(),
        );
        let _ = conn.change_property8(
            PropMode::REPLACE,
            id,
            self.atoms._NET_WM_NAME,
            text,
            title.as_bytes(),
        );
    }

    fn drag(&self) {
        self.shared().commands.push(Command::Manage(MOVE));
    }

    fn drag_resize(&self, edge: ResizeEdge) {
        let way = Command::Manage(direction(edge));
        self.shared().commands.push(way);
    }

    fn is_maximized(&self) -> bool {
        self.shared().maximized
    }

    fn tiled(&self) -> Sides {
        self.shared().tiled
    }

    fn set_maximized(&self, maximized: bool) {
        self.state(
            maximized,
            self.atoms._NET_WM_STATE_MAXIMIZED_HORZ,
            self.atoms._NET_WM_STATE_MAXIMIZED_VERT,
        );
    }

    fn position(&self) -> Option<(i32, i32)> {
        self.shared().position
    }

    fn is_minimized(&self) -> bool {
        self.shared().minimized
    }

    fn is_fullscreen(&self) -> bool {
        self.shared().fullscreen
    }

    fn is_visible(&self) -> bool {
        self.shared().visible
    }

    fn minimize(&self) {
        self.shared().commands.push(Command::Minimize);
    }

    fn set_fullscreen(&self, fullscreen: bool) {
        self.state(fullscreen, self.atoms._NET_WM_STATE_FULLSCREEN, NONE);
    }

    fn set_visible(&self, visible: bool) {
        if std::mem::replace(&mut self.shared().visible, visible) == visible {
            return;
        }
        let (conn, id) = (self.conn(), self.id());
        if visible {
            // What was done in it before it went is no reason to put it behind another now.
            let _ = conn.delete_property(id, self.atoms._NET_WM_USER_TIME);
            let _ = conn.map_window(id);
        } else {
            let _ = conn.unmap_window(id);
            // The window manager is told as well: it may have put the window away itself, and then the server
            // has nothing to tell it.
            let gone = xproto::UnmapNotifyEvent {
                response_type: xproto::UNMAP_NOTIFY_EVENT,
                sequence: 0,
                event: self.root,
                window: id,
                from_configure: false,
            };
            let _ = conn.send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                gone,
            );
        }
    }

    fn focus(&self, by: Option<Handover>) {
        self.shared().commands.push(Command::Focus(by));
    }

    /// The window manager marks the window until the person comes to it.
    fn request_attention(&self) {
        self.state(true, self.atoms._NET_WM_STATE_DEMANDS_ATTENTION, NONE);
    }

    fn request_size(&self, width: u32, height: u32) {
        let scale = self.shared().scale;
        self.ask(physical((width as f32, height as f32), scale), (None, None));
    }

    fn takes_windows(&self) -> bool {
        true
    }

    fn takes_attached(&self) -> bool {
        true
    }

    fn has_keyboard(&self) -> bool {
        !self.attached
    }

    fn takes_carry(&self) -> bool {
        true
    }

    fn carries_windows(&self) -> bool {
        self.placed
    }

    fn shows_through(&self) -> bool {
        self.clear
    }

    fn reach(&self) -> Option<Rect> {
        let (content, fullscreen, scale) = {
            let shared = self.shared();
            let content = (shared.corner?, shared.size);
            (content, shared.fullscreen, shared.scale as f32)
        };
        let mut areas = self.areas.lock().unwrap_or_else(PoisonError::into_inner);
        let areas =
            areas.get_or_insert_with(|| screens::work_areas(self.conn(), self.root, &self.atoms));
        port::reach(content, fullscreen, areas.iter().copied(), scale)
    }

    fn carry(&self, held: port::Held) {
        self.shared().commands.push(Command::Carry(held));
    }

    fn paint_carried(&self, size: (u32, u32), pixels: &[u32]) {
        let mut shared = self.shared();
        shared.carried.clear();
        shared.carried.extend_from_slice(pixels);
        shared.commands.push(Command::Carried(size));
    }

    fn set_position(&self, x: i32, y: i32) {
        let _ = self
            .conn()
            .configure_window(self.id(), &ConfigureWindowAux::new().x(x).y(y));
    }

    fn set_level(&self, level: WindowLevel) {
        self.state(
            level == WindowLevel::AlwaysOnTop,
            self.atoms._NET_WM_STATE_ABOVE,
            NONE,
        );
    }
}

/// A screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Screen {
    position: (i32, i32),
    /// In physical pixels.
    size: (u32, u32),
    millimetres: (u32, u32),
}

/// The screen the desktop calls its first, or else any.
fn first_screen(conn: &XCBConnection, root: u32) -> Screen {
    let first = screens::screens(conn, root).into_iter().next();
    first.unwrap_or_default()
}

/// Physical pixels to one logical unit on a screen of `pixels` that measures `millimetres`: its density against
/// 96 to the inch, in twelfths, and never less than one. A screen that reports no size, or an absurd one, is 1.
fn density(pixels: (u32, u32), millimetres: (u32, u32)) -> f64 {
    if millimetres.0 == 0 || millimetres.1 == 0 {
        return 1.;
    }
    let per_millimetre = (f64::from(pixels.0) * f64::from(pixels.1)
        / (f64::from(millimetres.0) * f64::from(millimetres.1)))
    .sqrt();
    let scale = ((per_millimetre * (12. * 25.4 / 96.)).round() / 12.).max(1.);
    if scale <= 20. { scale } else { 1. }
}

/// Physical pixels to one logical unit: the density the desktop publishes for text, against 96 to the inch, and
/// without one the density of the screen itself.
fn scale(settings: &Database, screen: &Screen) -> f64 {
    match settings.get_value::<f64>("Xft.dpi", "") {
        Ok(Some(dots)) if dots.is_normal() && dots > 0. => dots / 96.,
        _ => density(screen.size, screen.millimetres),
    }
}

/// A place the server sends as a whole part and a fraction of 2¹⁶.
fn place(x: i32, y: i32) -> Point {
    (x as f32 / 65536., y as f32 / 65536.)
}

/// Whether of the buttons in a report one is down that holds the pointer, apart from `but`. The four that a wheel turns
/// as hold nothing.
fn holds(buttons: &[u32], but: u32) -> bool {
    let word = |at: usize| {
        let wheel = if at == 0 { 0b1111 << 4 } else { 0 };
        let other = if at == but as usize / 32 {
            1 << (but % 32)
        } else {
            0
        };
        wheel | other
    };
    (buttons.iter().enumerate()).any(|(at, down)| down & !word(at) != 0)
}

/// A window, and what the loop keeps for it between two things the server says.
struct Own {
    window: Arc<Native>,
    /// The contacts on the window, the one the system follows, and where the corner of the surface was as the first
    /// of them went down, as the server counts it.
    touches: Vec<u32>,
    first: Option<u32>,
    touched: (i32, i32),
    /// The corner of the surface on the screen, and the left, right, top and bottom of the frame the window manager put
    /// around it, once it said so of a window that is to have one.
    origin: (i32, i32),
    borders: Option<[u32; 4]>,
    /// Where the application had it opened.
    named: Option<(i32, i32)>,
    /// It is in a window of the window manager's, and which one that is on the screen, once that was looked for.
    framed: bool,
    frame: Option<u32>,
    /// It is the window manager's to place and to put over others, if there is one. Another is the server's alone.
    managed: bool,
    /// It is on the screen, as far as what is attached to it goes.
    shown: bool,
    /// What it stands against, if it is attached to another.
    attached: Option<attached::Attached>,
    /// What the pointer goes through, to what lies beneath: this window, or what a window manager put around it. Both, if
    /// that came later.
    deaf: Vec<carry::Deaf>,
    /// It is said that it would not have the keyboard, for as long as it is carried over other programs.
    aloof: bool,
    /// The window manager was told to have its content where it opens, and nothing else yet.
    still: bool,
    files: files::Files,
    /// The field that has focus.
    editing: Option<port::Field>,
}

impl Own {
    /// Takes where the window is, and says so when a corner of it moved: the outer one or that of the surface.
    fn placed(&self) -> bool {
        let [left, _, top, _] = self.borders.unwrap_or_default();
        let position = Some((self.origin.0 - left as i32, self.origin.1 - top as i32));
        let mut shared = self.window.shared();
        let before = (shared.position, shared.corner);
        (shared.position, shared.corner) = (position, Some(self.origin));
        before != (shared.position, shared.corner)
    }
}

/// A window that a button of the mouse is down in, by the host's key, and where the corner of its surface was as it went
/// down, as the server counts it.
struct Grip {
    window: u32,
    corner: (i32, i32),
}

/// The connection, its windows and what is common to them. The server names a window by its own number; the host by a
/// key; between them stands its place among the windows, which holds for as long as one thing the server said is
/// answered.
struct State {
    conn: Arc<XCBConnection>,
    /// The renderers' connection.
    renderers: Display,
    windows: Vec<Own>,
    atoms: Atoms,
    root: xproto::Screen,
    number: usize,
    /// The screen windows open on and physical pixels to one logical unit, as the desktop last had them.
    screen: Screen,
    scale: f64,
    areas: Areas,
    /// The visual with alpha a window needs to show what is behind it, and the colours that go with it, once one did.
    clear: Option<(u32, u32)>,
    keyboard: xkb::Keyboard,
    /// The server's name for the keyboard a person types on.
    keys: u16,
    /// The keys that are down, by the server's numbers: one that goes down again repeats.
    down: Vec<u8>,
    /// The window that has the keyboard, by its key.
    focused: Option<u32>,
    /// The modifiers the host was last told.
    mods: Modifiers,
    devices: devices::Devices,
    /// What moved the pointer last, and where it was said to be, as the server counts it.
    over: Option<(PointerKind, (i32, i32))>,
    /// The button that went down first, while it is down, and what is held by whichever are.
    pressed: Option<u32>,
    grip: Option<Grip>,
    /// Where on the screen the pointer was last heard of, and which pointer it is: what the window manager is told when
    /// it is to move or resize a window by the press in progress.
    pointer: (i32, i32),
    device: u16,
    /// When the person last did something, as the server counts time.
    time: u32,
    /// What the window manager does, once that mattered.
    manager: Option<attached::Manager>,
    /// A window that something may be attached to, or the frame around one, was moved or raised.
    stirred: bool,
    /// What the application carries; what was let go over another program that has yet to answer; and what was given
    /// last, for as long as somebody reads it.
    drag: Option<carry::Drag>,
    /// Where the content of windows was that were carried until the person thought better of it, by their keys, for the
    /// turn of the loop in which that is: one that opens again in it opens there.
    returns: Vec<(u32, (i32, i32))>,
    offered: Option<carry::Offered>,
    given: Option<gives::Gives>,
    /// The cursor theme, and the shapes loaded from it.
    theme: Option<x11rb::cursor::Handle>,
    shapes: HashMap<Cursor, u32>,
    /// The desktop's input method, once a field needed it and it answered.
    method: Option<ibus::Method>,
}

fn failed(error: impl std::fmt::Display) -> String {
    format!("X11: {error}")
}

/// A connection to the server the environment names, and which of its screens that means. The library is loaded for it:
/// asked for one without the library, `x11rb` panics.
fn connect() -> Result<(XCBConnection, usize), String> {
    load_libxcb().map_err(failed)?;
    XCBConnection::connect(None).map_err(failed)
}

impl State {
    fn new(conn: Arc<XCBConnection>, number: usize) -> Result<Self, String> {
        let atoms = Atoms::new(&*conn)
            .map_err(failed)?
            .reply()
            .map_err(failed)?;
        let root = conn
            .setup()
            .roots
            .get(number)
            .ok_or_else(|| failed("the display has no such screen"))?
            .clone();

        // The pointer, with the axes that scroll and the contacts of a touch surface.
        let version = conn
            .xinput_xi_query_version(2, 2)
            .map_err(failed)?
            .reply()
            .map_err(|_| failed("the server has no XInput 2"))?;
        if (version.major_version, version.minor_version) < (2, 2) {
            return Err(failed("the server's XInput is older than 2.2"));
        }
        // The keyboard: its layout, and a key that repeats goes down again without coming up in between.
        conn.setup_xkb_extension()
            .map_err(|error| failed(format_args!("{error:?}")))?;
        let keys = conn
            .get_xkb_core_device_id()
            .map_err(|error| failed(format_args!("{error:?}")))?;
        let heard = xkb_x11::EventType::NEW_KEYBOARD_NOTIFY
            | xkb_x11::EventType::MAP_NOTIFY
            | xkb_x11::EventType::STATE_NOTIFY;
        let parts = xkb_x11::MapPart::KEY_TYPES
            | xkb_x11::MapPart::KEY_SYMS
            | xkb_x11::MapPart::MODIFIER_MAP
            | xkb_x11::MapPart::EXPLICIT_COMPONENTS
            | xkb_x11::MapPart::KEY_ACTIONS
            | xkb_x11::MapPart::KEY_BEHAVIORS
            | xkb_x11::MapPart::VIRTUAL_MODS
            | xkb_x11::MapPart::VIRTUAL_MOD_MAP;
        conn.xkb_select_events(
            keys,
            xkb_x11::EventType::from(0u16),
            heard,
            parts,
            parts,
            &xkb_x11::SelectEventsAux::new(),
        )
        .map_err(failed)?;
        let repeat = xkb_x11::PerClientFlag::DETECTABLE_AUTO_REPEAT;
        conn.xkb_per_client_flags(
            keys,
            repeat,
            repeat,
            xkb_x11::BoolCtrl::from(0u32),
            xkb_x11::BoolCtrl::from(0u32),
            xkb_x11::BoolCtrl::from(0u32),
        )
        .map_err(failed)?;

        // A device that comes or goes, and the desktop's settings, are said on the root.
        hear(&conn, root.root, devices::ALL, XIEventMask::HIERARCHY)?;
        conn.change_window_attributes(
            root.root,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )
        .map_err(failed)?;
        // A server without this extension has one screen that never changes.
        let _ = conn.randr_select_input(root.root, randr::NotifyMask::SCREEN_CHANGE);

        let (renderers, _) = connect()?;
        let renderers = Display::new(Arc::new(renderers), number)
            .ok_or_else(|| failed("the display has no such screen"))?;
        let settings = resource_manager::new_from_default(&*conn).map_err(failed)?;
        let screen = first_screen(&conn, root.root);
        let mut state = Self {
            renderers,
            theme: None,
            shapes: HashMap::new(),
            scale: scale(&settings, &screen),
            conn,
            windows: Vec::new(),
            atoms,
            root,
            number,
            screen,
            areas: Areas::default(),
            clear: None,
            keyboard: xkb::Keyboard::new(),
            keys,
            down: Vec::new(),
            focused: None,
            mods: Modifiers::default(),
            devices: devices::Devices::default(),
            over: None,
            pressed: None,
            grip: None,
            pointer: (0, 0),
            device: 2,
            time: CURRENT_TIME,
            manager: None,
            stirred: false,
            drag: None,
            returns: Vec::new(),
            offered: None,
            given: None,
            method: None,
        };
        state.settled(&settings);
        state.layout();
        state
            .devices
            .read(&*state.conn, [atoms.pressure, atoms.tilt_x, atoms.tilt_y]);
        Ok(state)
    }

    /// Whether a program composes the screen from what the windows show. Without one nothing is seen through any of them.
    fn composes(&self) -> bool {
        let owner = || {
            let name = format!("_NET_WM_CM_S{}", self.number);
            let atom = self.conn.intern_atom(false, name.as_bytes()).ok()?;
            let owner = self
                .conn
                .get_selection_owner(atom.reply().ok()?.atom)
                .ok()?;
            Some(owner.reply().ok()?.owner)
        };
        owner().is_some_and(|owner| owner != NONE)
    }

    /// The visual with alpha a window needs to show what is behind it, and colours of its own to go with it. `None`
    /// where the screen has none.
    fn clear(&mut self) -> Result<Option<(u32, u32)>, String> {
        if self.clear.is_none() {
            let found = self
                .root
                .allowed_depths
                .iter()
                .filter(|depth| depth.depth == 32)
                .flat_map(|depth| &depth.visuals)
                .find(|visual| visual.class == xproto::VisualClass::TRUE_COLOR);
            if let Some(visual) = found.map(|visual| visual.visual_id) {
                let colours = self.conn.generate_id().map_err(failed)?;
                self.conn
                    .create_colormap(xproto::ColormapAlloc::NONE, colours, self.root.root, visual)
                    .map_err(failed)?;
                self.clear = Some((visual, colours));
            }
        }
        Ok(self.clear)
    }

    /// The place of the window with this number of the server's.
    fn at(&self, id: u32) -> Option<usize> {
        self.windows.iter().position(|own| own.window.id() == id)
    }

    /// The place of the window the host calls `key`.
    fn keyed(&self, key: u32) -> Option<usize> {
        self.windows.iter().position(|own| own.window.key == key)
    }

    /// Hands the host one thing the server said of the window at `at`, and then lets the windows do what the host asked
    /// of them. Nothing is said of a window that is gone, or going.
    fn say<T: Render>(
        &mut self,
        host: &mut Host<T>,
        at: usize,
        event: port::Event,
    ) -> Result<(), String> {
        if !host.turn_to(self.windows[at].window.key) {
            return Ok(());
        }
        let result = host.window_event(event);
        host.after_event();
        self.carry_out(host);
        result
    }

    /// Carries out what the host asked of its windows during its turn.
    fn carry_out<T: Render>(&mut self, host: &mut Host<T>) {
        let mut painted = None;
        for at in 0..self.windows.len() {
            let commands = std::mem::take(&mut self.windows[at].window.shared().commands);
            for command in commands {
                match command {
                    Command::Cursor(cursor) => self.cursor(at, cursor),
                    Command::Ime(request) => self.ime(at, request),
                    Command::Focus(by) => self.activate(at, by),
                    Command::Minimize => self.minimize(at),
                    Command::Manage(way) => self.manage(at, way),
                    Command::Carry(held) => {
                        if !self.begin_drag(at, held) {
                            host.carry_end(CarryEnd::Cancelled);
                        }
                    }
                    // Any window is given the picture, also one that comes before the one that carries.
                    Command::Carried(size) => painted = Some((at, size)),
                }
            }
        }
        if let Some((at, size)) = painted {
            let window = self.windows[at].window.clone();
            self.paint_drag(size, &window.shared().carried);
        }
    }

    /// Hands the press in progress to the window manager, to move the window at `at` or to resize it.
    fn manage(&mut self, at: usize, way: u32) {
        // The press holds the pointer for this window until it is let go; the window manager cannot take it.
        let _ = self.conn.xinput_xi_ungrab_device(CURRENT_TIME, self.device);
        let _ = self.conn.ungrab_pointer(CURRENT_TIME);
        self.grip = None;
        let (x, y) = self.pointer;
        (self.windows[at].window).to_root(
            self.atoms._NET_WM_MOVERESIZE,
            [x as u32, y as u32, way, 1, 1],
        );
    }

    /// Asks the window manager to show the window at `at` as an icon.
    fn minimize(&mut self, at: usize) {
        // 3 is that.
        (self.windows[at].window).to_root(self.atoms.WM_CHANGE_STATE, [3, 0, 0, 0, 0]);
        // One that does not keep a window and what is attached to it together need not say when it did so either, nor when
        // it brings it back, as Weston does not.
        let manager = self.manager();
        if manager.runs && !manager.places {
            self.windows[at].shown = false;
        }
    }

    /// Says something to the input method, and lets go of one that is gone.
    fn method(&mut self, say: impl FnOnce(&mut ibus::Method) -> Option<()>) {
        if let Some(method) = &mut self.method
            && say(method).is_none()
        {
            self.method = None;
        }
    }

    /// A field took focus, moved its caret or lost focus. The input method hears of it while its window has the
    /// keyboard, and of the field as it then is when the window takes it.
    fn ime(&mut self, at: usize, request: port::Ime) {
        let own = &mut self.windows[at];
        let key = own.window.key;
        let typed_in = self.focused == Some(key);
        match request {
            port::Ime::Enable(field) => {
                own.editing = Some(field);
                if typed_in {
                    self.enter_field(at);
                }
            }
            port::Ime::Update(caret) => {
                if let Some(field) = &mut own.editing {
                    field.caret = caret;
                }
                if typed_in {
                    self.caret(at);
                }
            }
            port::Ime::Disable => {
                if own.editing.take().is_some() && typed_in {
                    self.method(|method| method.leave(key));
                }
            }
        }
    }

    /// The field of the window at `at` has the keyboard. The input method is looked for when the first field needs it,
    /// and again by a later one while none answered.
    fn enter_field(&mut self, at: usize) {
        if self.method.is_none() {
            self.method = ibus::Method::open();
        }
        let own = &self.windows[at];
        let (key, secret) = (
            own.window.key,
            own.editing.is_some_and(|field| field.secret),
        );
        self.method(|method| method.enter(key, secret));
        self.caret(at);
    }

    /// The input method shows its candidates beside the caret, which it is told in pixels of the screen.
    fn caret(&mut self, at: usize) {
        let own = &self.windows[at];
        let Some(port::Field { caret: area, .. }) = own.editing else {
            return;
        };
        let (key, origin) = (own.window.key, own.origin);
        let scale = own.window.shared().scale;
        let pixels = |length: f32| (f64::from(length) * scale).round() as i32;
        let caret = (
            origin.0.saturating_add(pixels(area.x)),
            origin.1.saturating_add(pixels(area.y)),
            pixels(area.w),
            pixels(area.h),
        );
        self.method(|method| method.caret(key, caret));
    }

    /// Hands the host what the input method said since it was last heard, and lets go of one that is gone.
    fn composed<T: Render>(&mut self, host: &mut Host<T>) -> Result<(), String> {
        let Some(method) = &mut self.method else {
            return Ok(());
        };
        let (said, alive) = method.heard();
        if !alive {
            self.method = None;
            log::warn!("the input method stopped answering");
        }
        for (key, said) in said {
            let Some(at) = self.keyed(key) else { continue };
            let event = match said {
                ibus::Said::Commit(text) => {
                    port::Event::Composition(Some(Composition::Commit(text)))
                }
                ibus::Said::Preedit(text) => {
                    port::Event::Composition(Some(Composition::Preedit(text)))
                }
                // A key the input method was offered and has no use for.
                ibus::Said::Key { code, pressed } => {
                    let change = if pressed {
                        xkb::Change::Press
                    } else {
                        xkb::Change::Release
                    };
                    let stroke = self.keyboard.key(code, change);
                    let stroke = stroke.keystroke(false);
                    self.say(host, at, port::Event::Key { stroke, pressed })?;
                    continue;
                }
            };
            self.say(host, at, event)?;
        }
        if alive { Ok(()) } else { self.uncomposed(host) }
    }

    /// The input method is gone, and what it was composing went with it.
    fn uncomposed<T: Render>(&mut self, host: &mut Host<T>) -> Result<(), String> {
        for at in 0..self.windows.len() {
            if self.windows[at].editing.is_some() {
                let nothing = port::Event::Composition(Some(Composition::Disabled));
                self.say(host, at, nothing)?;
            }
        }
        Ok(())
    }

    /// Takes the desktop's settings: the cursor theme is one of them.
    fn settled(&mut self, settings: &Database) {
        self.shapes.clear();
        self.theme = x11rb::cursor::Handle::new(&*self.conn, self.number, settings)
            .ok()
            .and_then(|cookie| cookie.reply().ok());
    }

    /// The theme's shape for a cursor. One it does not have is that of whatever is under the pointer.
    fn shape(&mut self, cursor: Cursor) -> u32 {
        let Some(theme) = &self.theme else {
            return NONE;
        };
        let conn = &*self.conn;
        *self.shapes.entry(cursor).or_insert_with(|| {
            names(cursor)
                .iter()
                .filter_map(|name| theme.load_cursor(conn, name).ok())
                .find(|shape| *shape != NONE)
                .unwrap_or(NONE)
        })
    }

    fn cursor(&mut self, at: usize, cursor: Cursor) {
        if self.theme.is_none() {
            return;
        }
        // A theme without the shape leaves the one the window had.
        let shape = self.shape(cursor);
        let _ = self.conn.change_window_attributes(
            self.windows[at].window.id(),
            &ChangeWindowAttributesAux::new().cursor(shape),
        );
    }

    /// Reads the layout of the keyboard and the modifiers that are held.
    fn layout(&mut self) {
        match self.conn.get_xkb_keymap(self.keys) {
            Ok(keymap) => self.keyboard.layout(&keymap),
            Err(error) => {
                log::warn!("keyboard layout refused: {error:?}");
                self.keyboard.clear();
            }
        }
        if let Ok(now) = self.conn.get_xkb_components(self.keys) {
            self.keyboard.modifiers(
                now.mods_pressed.0,
                now.mods_latched.0,
                now.mods_locked.0,
                now.group.0,
            );
        }
    }

    /// The place of the window that has the keyboard.
    fn typed_in(&self) -> Option<usize> {
        self.keyed(self.focused?)
    }

    /// Tells the host the modifiers held, when they changed and a window has the keyboard.
    fn modifiers<T: Render>(&mut self, host: &mut Host<T>, mods: Modifiers) -> Result<(), String> {
        let Some(at) = self.typed_in().filter(|_| mods != self.mods) else {
            return Ok(());
        };
        self.mods = mods;
        self.say(host, at, port::Event::Modifiers(mods))
    }

    /// The keyboard came to the window at `at`. The one that had it loses it first, should the server not have said so.
    fn focus<T: Render>(&mut self, host: &mut Host<T>, at: usize) -> Result<(), String> {
        let key = self.windows[at].window.key;
        if self.focused == Some(key) {
            return Ok(());
        }
        if let Some(last) = self.typed_in() {
            self.blur(host, last)?;
        }
        self.focused = Some(key);
        if self.windows[at].editing.is_some() {
            self.enter_field(at);
        }
        self.say(host, at, port::Event::Focused(true))?;
        let held = self.keyboard.held();
        self.modifiers(host, held)
    }

    /// The keyboard left the window at `at`.
    fn blur<T: Render>(&mut self, host: &mut Host<T>, at: usize) -> Result<(), String> {
        let key = self.windows[at].window.key;
        if self.focused != Some(key) {
            return Ok(());
        }
        // A key held while the keyboard goes elsewhere comes up there.
        self.down.clear();
        if self.windows[at].editing.is_some() {
            self.method(|method| method.leave(key));
        }
        self.modifiers(host, Modifiers::default())?;
        self.focused = None;
        self.say(host, at, port::Event::Focused(false))
    }

    fn key<T: Render>(
        &mut self,
        host: &mut Host<T>,
        at: usize,
        event: &xproto::KeyPressEvent,
        pressed: bool,
    ) -> Result<(), String> {
        if pressed {
            self.worked(at, event.time);
        }
        let own = &self.windows[at];
        self.time = event.time;
        let code = event.detail;
        let change = if !pressed {
            self.down.retain(|key| *key != code);
            xkb::Change::Release
        } else if self.down.contains(&code) {
            xkb::Change::Repeat
        } else {
            self.down.push(code);
            xkb::Change::Press
        };
        // The server numbers keys eight above the kernel.
        let Some(key) = u32::from(code).checked_sub(8) else {
            return Ok(());
        };
        // While a field has focus the input method is offered every key first, and a key it takes is not typed.
        if own.editing.is_some()
            && let Some(method) = &mut self.method
        {
            let symbol = self.keyboard.symbol(key);
            let state = u32::from(u16::from(event.state));
            let taken = method.key(own.window.key, symbol, key, state, pressed);
            if taken.is_none() {
                // It is gone: typing goes on without it.
                self.method = None;
                self.uncomposed(host)?;
            }
            // What it said before it answered comes first: text it settled on because of this key stands
            // before what the key itself types.
            self.composed(host)?;
            if matches!(taken, Some(ibus::Taken::Yes | ibus::Taken::Later)) {
                return Ok(());
            }
        }
        let stroke = self.keyboard.key(key, change);
        self.say(
            host,
            at,
            port::Event::Key {
                stroke: stroke.keystroke(change == xkb::Change::Repeat),
                pressed,
            },
        )
    }

    /// The person did something in the window at `at`. A window manager that another program asks to bring a window forward
    /// compares when they did what that follows from with this, and leaves them where they are if this came later.
    fn worked(&mut self, at: usize, time: u32) {
        self.time = time;
        let seat = self.windows[self.seat(at)].window.id();
        let named = self.atoms._NET_WM_USER_TIME;
        let (mode, kind) = (PropMode::REPLACE, AtomEnum::CARDINAL);
        let _ = self
            .conn
            .change_property32(mode, seat, named, kind, &[time]);
    }

    /// Notes when and where on the screen the pointer was last heard of, and returns where it is in the window that
    /// hears of it. While a button is down in one that is measured from where the window was as it went down: it may be
    /// moved by the pointer in it, and would feed back into the measure.
    fn noted(&mut self, event: &xinput::ButtonPressEvent) -> (i32, i32) {
        self.time = event.time;
        self.pointer = (event.root_x >> 16, event.root_y >> 16);
        self.device = event.deviceid;
        self.grip
            .as_ref()
            .map_or((event.event_x, event.event_y), |grip| {
                (event.root_x - grip.corner.0, event.root_y - grip.corner.1)
            })
    }

    /// Lets go of what the mouse held if the window at `at` hears of it with these `buttons` down and that cannot be so
    /// any more: another window has it, or a server inside another system did not hear that it was let go.
    fn lost<T: Render>(
        &mut self,
        host: &mut Host<T>,
        at: usize,
        buttons: &[u32],
    ) -> Result<(), String> {
        let key = self.windows[at].window.key;
        let lost = |grip: &mut Grip| grip.window != key || !holds(buttons, 0);
        let grip = self.grip.take_if(lost);
        match grip.and_then(|grip| self.keyed(grip.window)) {
            Some(at) => self.left(host, at, None),
            None => Ok(()),
        }
    }

    /// The pointer left the window at `at`, or was taken from it.
    fn left<T: Render>(
        &mut self,
        host: &mut Host<T>,
        at: usize,
        position: Option<Point>,
    ) -> Result<(), String> {
        let kind = self.over.take().map_or(PointerKind::Mouse, |over| over.0);
        self.say(host, at, port::Event::PointerLeft { kind, position })
    }

    /// The pointer is brought to a place of the window at `at` by a device of this `kind`. There is one for all of them:
    /// what brought it before is over nothing from then on, and where that one holds something it alone is followed. A
    /// report that moves nothing is not passed on.
    fn pointed<T: Render>(
        &mut self,
        host: &mut Host<T>,
        at: usize,
        kind: PointerKind,
        to: (i32, i32),
    ) -> Result<(), String> {
        if self.over == Some((kind, to)) {
            return Ok(());
        }
        let position = place(to.0, to.1);
        if self.over.is_some_and(|(before, _)| before != kind) {
            if self.grip.is_some() {
                return Ok(());
            }
            self.left(host, at, Some(position))?;
        }
        self.over = Some((kind, to));
        self.say(
            host,
            at,
            port::Event::PointerMoved {
                kind,
                position,
                primary: true,
            },
        )
    }

    fn moved<T: Render>(
        &mut self,
        host: &mut Host<T>,
        at: usize,
        event: &xinput::ButtonPressEvent,
    ) -> Result<(), String> {
        let Some(kind) = self.devices.kind(event.sourceid).pointer() else {
            return Ok(());
        };
        self.lost(host, at, &event.button_mask)?;
        let to = self.noted(event);
        self.pointed(host, at, kind, to)?;
        match self
            .devices
            .scrolled(event.sourceid, &event.valuator_mask, &event.axisvalues)
        {
            Some(travel) => self.say(host, at, port::Event::Wheel(travel)),
            None => Ok(()),
        }
    }

    fn button<T: Render>(
        &mut self,
        host: &mut Host<T>,
        at: usize,
        event: &xinput::ButtonPressEvent,
        pressed: bool,
    ) -> Result<(), String> {
        // A contact and a stroked surface are also sent as the buttons they stand in for; the real thing has
        // been said already.
        if event.flags.contains(PointerEventFlags::POINTER_EMULATED) {
            return Ok(());
        }
        let Some(kind) = self.devices.kind(event.sourceid).pointer() else {
            return Ok(());
        };
        self.lost(host, at, &event.button_mask)?;
        if pressed {
            let to = self.noted(event);
            self.pointed(host, at, kind, to)?;
        }
        // A wheel's notches hold nothing.
        if pressed && !(4..=7).contains(&event.detail) {
            self.pressed.get_or_insert(event.detail);
            let window = self.windows[at].window.key;
            self.grip.get_or_insert(Grip {
                window,
                corner: (event.root_x - event.event_x, event.root_y - event.event_y),
            });
            self.worked(at, event.time);
            self.typed_into(at);
        } else if self.pressed == Some(event.detail) {
            self.pressed = None;
        }
        let (x, y) = self.noted(event);
        let button = match event.detail {
            1 => port::Button::Contact(kind),
            3 => port::Button::Secondary(kind),
            // A wheel without axes turns as four buttons, one press to a notch.
            4..=7 if pressed => {
                let travel = match event.detail {
                    4 => Wheel::Lines(0., 1.),
                    5 => Wheel::Lines(0., -1.),
                    6 => Wheel::Lines(1., 0.),
                    _ => Wheel::Lines(-1., 0.),
                };
                return self.say(host, at, port::Event::Wheel(travel));
            }
            4..=7 => return Ok(()),
            other => port::Button::Other(
                kind,
                match other {
                    2 => PointerButton::Middle,
                    8 => PointerButton::Back,
                    9 => PointerButton::Forward,
                    _ => PointerButton::Other(other as u16),
                },
            ),
        };
        let told = port::Event::Button {
            button,
            pressed,
            position: place(x, y),
            primary: true,
        };
        self.say(host, at, told)?;
        if !pressed && !holds(&event.button_mask, event.detail) {
            self.grip = None;
        }
        Ok(())
    }

    /// A person pressed the window at `at`. Where there is no window manager nobody gives it the keyboard for that.
    fn typed_into(&mut self, at: usize) {
        let seat = self.seat(at);
        let own = &self.windows[seat];
        if own.managed && self.focused != Some(own.window.key) && !self.manager().runs {
            self.activate(seat, None);
        }
    }

    /// A contact on a touch surface: it comes over the window as it goes down, and leaves as it lifts.
    fn touch<T: Render>(
        &mut self,
        host: &mut Host<T>,
        at: usize,
        event: &xinput::TouchBeginEvent,
        pressed: Option<bool>,
    ) -> Result<(), String> {
        let id = event.detail;
        let kind = PointerKind::Touch(id as usize);
        self.time = event.time;
        let entered = pressed == Some(true);
        if entered {
            self.worked(at, event.time);
        }
        let own = &mut self.windows[at];
        if entered {
            if own.touches.is_empty() {
                own.first = Some(id);
                own.touched = (event.root_x - event.event_x, event.root_y - event.event_y);
            }
            own.touches.push(id);
        }
        // Measured as the mouse is while a button of it is down.
        let position = place(event.root_x - own.touched.0, event.root_y - own.touched.1);
        let primary = own.first == Some(id);
        if entered {
            self.typed_into(at);
        }
        if entered {
            self.say(host, at, port::Event::PointerEntered { kind, position })?;
        }
        let Some(pressed) = pressed else {
            return self.say(
                host,
                at,
                port::Event::PointerMoved {
                    kind,
                    position,
                    primary,
                },
            );
        };
        self.say(
            host,
            at,
            port::Event::Button {
                button: port::Button::Contact(kind),
                pressed,
                position,
                primary,
            },
        )?;
        if pressed {
            return Ok(());
        }
        let own = &mut self.windows[at];
        own.touches.retain(|touch| *touch != id);
        if primary {
            own.first = None;
        }
        self.say(
            host,
            at,
            port::Event::PointerLeft {
                kind,
                position: Some(position),
            },
        )
    }

    fn configured<T: Render>(
        &mut self,
        host: &mut Host<T>,
        at: usize,
        event: &xproto::ConfigureNotifyEvent,
    ) -> Result<(), String> {
        let size = (u32::from(event.width), u32::from(event.height));
        self.stirred |= self.windows[at].attached.is_none();
        // The window manager says where the window is on the screen; the server, where it is in its frame if it has one.
        let origin = if event.response_type & 0x80 != 0 || !self.windows[at].framed {
            (event.x.into(), event.y.into())
        } else {
            self.corner(at)
        };
        let own = &mut self.windows[at];
        own.origin = origin;
        let reshaped = std::mem::replace(&mut own.window.shared().size, size) != size;
        let moved = own.placed();
        if reshaped {
            self.say(host, at, port::Event::Reshaped)?;
        }
        if moved {
            self.say(host, at, port::Event::Moved)?;
        }
        Ok(())
    }

    /// Where the content of the window at `at` is on the screen, as the server has it now.
    fn corner(&self, at: usize) -> (i32, i32) {
        let own = &self.windows[at];
        (self.conn)
            .translate_coordinates(own.window.id(), self.root.root, 0, 0)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map_or(own.origin, |on| (on.dst_x.into(), on.dst_y.into()))
    }

    /// The desktop's settings or its screens changed: the scale may have, and the cursor theme.
    fn resettled<T: Render>(&mut self, host: &mut Host<T>, themed: bool) -> Result<(), String> {
        let Ok(settings) = resource_manager::new_from_default(&*self.conn) else {
            return Ok(());
        };
        if themed {
            self.settled(&settings);
        }
        self.screen = first_screen(&self.conn, self.root.root);
        let scale = scale(&settings, &self.screen);
        if std::mem::replace(&mut self.scale, scale) == scale {
            return Ok(());
        }
        for at in 0..self.windows.len() {
            let window = &self.windows[at].window;
            let (size, position) = {
                let mut shared = window.shared();
                shared.scale = scale;
                (shared.size, shared.position)
            };
            window.hint(size, scale, position.map(Position::Outer));
            self.say(host, at, port::Event::Reshaped)?;
        }
        Ok(())
    }

    /// The screens are others now, or what panels leave of them.
    fn areas_changed<T: Render>(&mut self, host: &mut Host<T>) -> Result<(), String> {
        let mut areas = self.areas.lock().unwrap_or_else(PoisonError::into_inner);
        if areas.take().is_none() {
            // Nobody went by them.
            return Ok(());
        }
        drop(areas);
        for at in 0..self.windows.len() {
            if self.windows[at].attached.is_none() {
                self.say(host, at, port::Event::Moved)?;
            }
        }
        Ok(())
    }

    fn property<T: Render>(
        &mut self,
        host: &mut Host<T>,
        event: &xproto::PropertyNotifyEvent,
    ) -> Result<(), String> {
        let atoms = self.atoms;
        if event.window == self.root.root {
            if event.atom == atoms.RESOURCE_MANAGER {
                return self.resettled(host, true);
            }
            if [atoms._NET_SUPPORTED, atoms._NET_SUPPORTING_WM_CHECK].contains(&event.atom) {
                self.manager = None;
            }
            if [atoms._NET_WORKAREA, atoms._NET_CURRENT_DESKTOP].contains(&event.atom) {
                return self.areas_changed(host);
            }
            return Ok(());
        }
        let Some(at) = self.at(event.window) else {
            return Ok(());
        };
        let own = &mut self.windows[at];
        // How the window stands among the others is told like a move: the host reads its window again.
        let states = [
            atoms._NET_WM_STATE,
            atoms.WM_STATE,
            atoms._GTK_EDGE_CONSTRAINTS,
        ];
        if states.contains(&event.atom) {
            if own.window.read_state() {
                return self.say(host, at, port::Event::Moved);
            }
        } else if event.atom == atoms._NET_FRAME_EXTENTS {
            // Left, right, top, bottom.
            let (extents, kind) = (atoms._NET_FRAME_EXTENTS, AtomEnum::CARDINAL);
            let borders = numbers(&self.conn, event.window, extents, kind);
            if let Ok(borders) = borders.try_into() {
                own.borders = Some(borders);
                if own.placed() {
                    return self.say(host, at, port::Event::Moved);
                }
            }
        } else if event.atom == atoms.XEN_DROPPED {
            self.files_property(host, at, event);
        }
        Ok(())
    }

    fn message<T: Render>(
        &mut self,
        host: &mut Host<T>,
        at: usize,
        event: &ClientMessageEvent,
    ) -> Result<(), String> {
        if event.format != 32 {
            return Ok(());
        }
        let data = event.data.as_data32();
        if event.type_ != self.atoms.WM_PROTOCOLS {
            self.files_message(host, at, event);
            return Ok(());
        }
        if data[0] == self.atoms.WM_DELETE_WINDOW {
            return self.say(host, at, port::Event::Close);
        }
        if data[0] == self.atoms._NET_WM_PING {
            // The window manager asked whether the window lives: the question goes back to the root as it came.
            let mut answer = *event;
            answer.window = self.root.root;
            let _ = self.conn.send_event(
                false,
                self.root.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                answer,
            );
        }
        Ok(())
    }

    /// One thing the server said. What it says of a window that is gone was already on its way.
    fn heard<T: Render>(&mut self, host: &mut Host<T>, event: Event) -> Result<(), String> {
        use xproto::NotifyMode;
        if self.dragged(host, &event)? || self.gave(host, &event) {
            return Ok(());
        }
        match &event {
            // The wheel is a button too.
            Event::XinputButtonPress(event) if (4..=7).contains(&event.detail) => {}
            Event::XinputButtonPress(_) | Event::XinputTouchBegin(_) => self.done_waiting(host),
            Event::ShapeNotify(event) => self.reshaped(event),
            _ => {}
        }
        // The keyboard goes to a window manager's own shortcut and comes back without having left the window.
        let passing = |mode: NotifyMode| matches!(mode, NotifyMode::GRAB | NotifyMode::UNGRAB);
        let id = match &event {
            Event::Expose(event) => event.window,
            Event::ConfigureNotify(event) => event.window,
            Event::ReparentNotify(event) => event.window,
            Event::MapNotify(event) => event.window,
            Event::UnmapNotify(event) => event.window,
            Event::ClientMessage(event) => event.window,
            Event::FocusIn(event) | Event::FocusOut(event) => event.event,
            Event::VisibilityNotify(event) => event.window,
            Event::SelectionNotify(event) => event.requestor,
            Event::PresentCompleteNotify(event) => event.window,
            Event::KeyPress(event) | Event::KeyRelease(event) => event.event,
            Event::XinputMotion(event)
            | Event::XinputButtonPress(event)
            | Event::XinputButtonRelease(event) => event.event,
            Event::XinputEnter(event) | Event::XinputLeave(event) => event.event,
            Event::XinputTouchBegin(event)
            | Event::XinputTouchUpdate(event)
            | Event::XinputTouchEnd(event) => event.event,
            _ => return self.heard_of_all(host, event),
        };
        let Some(at) = self.at(id) else {
            // This is only asked of a window that is not the program's where that is a frame around one of these.
            self.stirred |= matches!(event, Event::ConfigureNotify(_));
            return Ok(());
        };
        // An attached window has the keyboard through the one that stands alone, whichever the server gives it to.
        let seat = self.seat(at);
        // One that was put away is on the screen again once it is typed in: that may be all that is heard of it. The
        // pointer says nothing, for a server inside another system has it enter a window that was just put away.
        self.windows[seat].shown |= match &event {
            Event::FocusIn(event) => !passing(event.mode),
            Event::KeyPress(_) => true,
            _ => false,
        };
        match event {
            Event::Expose(event) if event.count == 0 => {
                self.windows[at].window.shared().redraw = true;
                Ok(())
            }
            // What the host asked for meanwhile is drawn in this turn of the loop.
            Event::PresentCompleteNotify(event) => {
                if event.kind == present::CompleteKind::PIXMAP {
                    let mut shared = self.windows[at].window.shared();
                    shared.given = None;
                    shared.completes = true;
                }
                Ok(())
            }
            Event::ConfigureNotify(event) => self.configured(host, at, &event),
            Event::ReparentNotify(event) => {
                let own = &mut self.windows[at];
                own.framed = event.parent != self.root.root;
                own.frame = None;
                Ok(())
            }
            Event::MapNotify(_) if at == seat => {
                let scale = self.scale;
                let own = &mut self.windows[at];
                own.shown = true;
                // From now on a place asked for it is that of whatever is around it.
                if std::mem::take(&mut own.still) {
                    let size = own.window.shared().size;
                    own.window.hint(size, scale, None);
                }
                Ok(())
            }
            Event::UnmapNotify(_) if at == seat => {
                // A window manager that keeps the two together puts away what is attached by itself.
                let kept = self.manager().places && self.windows[at].window.shared().visible;
                self.windows[at].shown &= kept;
                Ok(())
            }
            Event::ClientMessage(event) => self.message(host, at, &event),
            Event::FocusIn(event) if !passing(event.mode) => self.focus(host, seat),
            Event::FocusOut(event) if !passing(event.mode) => self.blur(host, seat),
            Event::VisibilityNotify(event) => self.say(
                host,
                at,
                port::Event::Occluded(event.state == xproto::Visibility::FULLY_OBSCURED),
            ),
            Event::SelectionNotify(event) => {
                self.files_selection(host, at, &event);
                Ok(())
            }
            Event::KeyPress(event) => self.key(host, seat, &event, true),
            Event::KeyRelease(event) => self.key(host, seat, &event, false),
            Event::XinputMotion(event) => self.moved(host, at, &event),
            Event::XinputButtonPress(event) => self.button(host, at, &event, true),
            Event::XinputButtonRelease(event) => self.button(host, at, &event, false),
            Event::XinputEnter(event) => {
                self.devices.rest(&*self.conn, event.sourceid);
                self.time = event.time;
                if self.is_held(event.mode) {
                    return Ok(());
                }
                self.lost(host, at, &event.buttons)?;
                let kind = self.devices.kind(event.sourceid).pointer();
                let kind = kind.unwrap_or(PointerKind::Mouse);
                self.over = Some((kind, (event.event_x, event.event_y)));
                self.say(
                    host,
                    at,
                    port::Event::PointerEntered {
                        kind,
                        position: place(event.event_x, event.event_y),
                    },
                )
            }
            Event::XinputLeave(event) if self.is_held(event.mode) => Ok(()),
            Event::XinputLeave(event) => {
                self.left(host, at, Some(place(event.event_x, event.event_y)))
            }
            Event::XinputTouchBegin(event) => self.touch(host, at, &event, Some(true)),
            Event::XinputTouchUpdate(event) => self.touch(host, at, &event, None),
            Event::XinputTouchEnd(event) => self.touch(host, at, &event, Some(false)),
            _ => Ok(()),
        }
    }

    /// Whether the mouse only passes a border while a button is down in one of the windows. It belongs to that one until
    /// it is let go, and is told of again then, wherever it is. The buttons such an event names say nothing: a server
    /// inside another system tells of a border with none down just before it tells that the last was let go.
    fn is_held(&self, mode: xinput::NotifyMode) -> bool {
        self.grip.is_some() && mode == xinput::NotifyMode::NORMAL
    }

    /// One thing the server said that is of no one window: the devices, the screens, the desktop's settings.
    fn heard_of_all<T: Render>(&mut self, host: &mut Host<T>, event: Event) -> Result<(), String> {
        match event {
            Event::PropertyNotify(event) => self.property(host, &event),
            Event::XkbStateNotify(event) if u16::from(event.device_id) == self.keys => {
                let mods = self.keyboard.modifiers(
                    u16::from(event.base_mods).into(),
                    u16::from(event.latched_mods).into(),
                    u16::from(event.locked_mods).into(),
                    u8::from(event.group).into(),
                );
                self.modifiers(host, mods)
            }
            Event::XkbNewKeyboardNotify(_) | Event::XkbMapNotify(_) => {
                self.layout();
                Ok(())
            }
            Event::XinputHierarchy(_) => {
                let atoms = self.atoms;
                self.devices
                    .read(&*self.conn, [atoms.pressure, atoms.tilt_x, atoms.tilt_y]);
                Ok(())
            }
            Event::RandrScreenChangeNotify(_) => {
                self.resettled(host, false)?;
                self.areas_changed(host)
            }
            Event::Error(error) => {
                log::debug!("the X server refused a request: {error:?}");
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

impl port::System for State {
    /// A window that is not seen is made and not shown: showing it is all that is left to do.
    fn open(
        &mut self,
        key: u32,
        options: &WindowOptions,
        decorated: bool,
        seen: bool,
        against: Option<port::Against>,
    ) -> Result<Win, String> {
        use port::Window as _;
        let scale = self.scale;
        let popup = options.kind == WindowKind::Popup;
        let over = against.and_then(|against| self.keyed(against.to));
        let (attached, size, position, managed) = match against {
            Some(against) => {
                let (attached, area, managed) = (self.attach(against))
                    .ok_or_else(|| failed("there is no window for another to stand against"))?;
                let corner = Position::Outer(area.corner);
                (Some(attached), area.size, Some(corner), managed)
            }
            None => {
                // One that is carried opens under the pointer, or where it was taken from.
                let returns = self.returns.iter().copied();
                let known = self.led().into_iter().chain(returns);
                let carried = known
                    .filter(|(one, _)| *one == key)
                    .map(|(_, at)| at)
                    .next();
                let asked = || {
                    options.position.or_else(|| {
                        let place = options.place.as_ref()?;
                        let told = screens::told_areas(&self.conn, self.root.root, &self.atoms);
                        place(Monitor {
                            position: Some(self.screen.position),
                            size: self.screen.size,
                            work_area: screens::free_part(self.screen.area(), &told),
                            scale: scale as f32,
                        })
                    })
                };
                let position = carried
                    .map(Position::Content)
                    .or_else(|| asked().map(Position::Outer));
                (None, physical(options.size, scale), position, !popup)
            }
        };
        let alone = attached.is_none();
        // An attached window appears once the one it stands against is there.
        let shown = seen && over.is_none_or(|over| self.windows[over].shown);
        let over = over.map(|over| self.windows[over].window.id());
        let kind = if !alone {
            self.attached_kind()
        } else if popup {
            self.atoms._NET_WM_WINDOW_TYPE_NOTIFICATION
        } else {
            self.atoms._NET_WM_WINDOW_TYPE_NORMAL
        };

        let clear = if options.transparent && self.composes() {
            self.clear()?
        } else {
            None
        };
        let manager = self.manager();
        let (conn, root, atoms) = (&self.conn, self.root.root, self.atoms);
        let (depth, visual) = clear.map_or(
            (self.root.root_depth, self.root.root_visual),
            |(visual, _)| (32, visual),
        );
        let mut made = CreateWindowAux::new()
            .event_mask(
                EventMask::EXPOSURE
                    | EventMask::STRUCTURE_NOTIFY
                    | EventMask::FOCUS_CHANGE
                    | EventMask::KEY_PRESS
                    | EventMask::KEY_RELEASE
                    | EventMask::VISIBILITY_CHANGE
                    | EventMask::PROPERTY_CHANGE,
            )
            // What was drawn stays at the top left while the window is resized, rather than being thrown away.
            .bit_gravity(xproto::Gravity::NORTH_WEST)
            .override_redirect(u32::from(!managed));
        if let Some((_, colours)) = clear {
            made = made.colormap(colours).border_pixel(0).background_pixel(0);
        }
        let id = conn.generate_id().map_err(failed)?;
        let corner = match position {
            Some(Position::Outer(corner) | Position::Content(corner)) => corner,
            None => (0, 0),
        };
        conn.create_window(
            depth,
            id,
            root,
            corner.0.clamp(i16::MIN.into(), i16::MAX.into()) as i16,
            corner.1.clamp(i16::MIN.into(), i16::MAX.into()) as i16,
            size.0 as u16,
            size.1 as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            visual,
            &made,
        )
        .map_err(failed)?;
        let window = Arc::new(Native {
            key,
            atoms,
            root,
            limits: Limits {
                min: options.min_size,
                max: options.max_size,
                resizable: options.resizable && alone,
            },
            attached: !alone,
            placed: manager.places || !manager.runs,
            clear: clear.is_some(),
            areas: self.areas.clone(),
            shared: Mutex::new(Shared {
                size,
                scale,
                position: None,
                corner: None,
                maximized: options.maximized && alone,
                fullscreen: false,
                minimized: false,
                tiled: Sides::default(),
                visible: shown,
                redraw: false,
                asked: false,
                given: None,
                completes: false,
                first: None,
                commands: Vec::new(),
                carried: Vec::new(),
            }),
            window: Owned::new(conn.clone(), self.renderers.clone(), id, visual)
                .ok_or_else(|| failed("the server named no window"))?,
        });

        // What the window is to the window manager.
        window.set_title(&options.title);
        let name = options.app_id.clone().unwrap_or_else(|| {
            std::env::args_os()
                .next()
                .and_then(|path| {
                    Some(
                        std::path::Path::new(&path)
                            .file_name()?
                            .to_string_lossy()
                            .into_owned(),
                    )
                })
                .unwrap_or_default()
        });
        // The name of the program twice: as this instance and as its class.
        let class = [name.as_bytes(), &[0], name.as_bytes(), &[0]].concat();
        conn.change_property8(
            PropMode::REPLACE,
            id,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            &class,
        )
        .map_err(failed)?;
        conn.change_property32(
            PropMode::REPLACE,
            id,
            atoms.WM_PROTOCOLS,
            AtomEnum::ATOM,
            &[atoms.WM_DELETE_WINDOW, atoms._NET_WM_PING],
        )
        .map_err(failed)?;
        // The window manager asks a window whether it lives, and offers to end the process named here when it
        // does not answer.
        conn.change_property32(
            PropMode::REPLACE,
            id,
            atoms._NET_WM_PID,
            AtomEnum::CARDINAL,
            &[std::process::id()],
        )
        .map_err(failed)?;
        conn.change_property8(
            PropMode::REPLACE,
            id,
            atoms.WM_CLIENT_MACHINE,
            AtomEnum::STRING,
            rustix::system::uname().nodename().to_bytes(),
        )
        .map_err(failed)?;
        carry::take_keyboard(conn, id, alone).map_err(failed)?;
        window.hint(size, scale, position);
        conn.change_property32(
            PropMode::REPLACE,
            id,
            atoms._NET_WM_WINDOW_TYPE,
            AtomEnum::ATOM,
            &[kind],
        )
        .map_err(failed)?;
        if !decorated {
            // The first number of five says which of the rest are meant. The third, zero, asks for no frame; the second,
            // that a person can do nothing with it by way of the window manager, which is so for an attached window.
            conn.change_property32(
                PropMode::REPLACE,
                id,
                atoms._MOTIF_WM_HINTS,
                atoms._MOTIF_WM_HINTS,
                &[if alone { 2 } else { 3 }, 0, 0, 0, 0],
            )
            .map_err(failed)?;
        }
        // Before the window is shown its state is a property the window manager reads; afterwards it is asked.
        let mut states = Vec::new();
        if let Some(over) = over {
            states.extend([
                atoms._NET_WM_STATE_SKIP_TASKBAR,
                atoms._NET_WM_STATE_SKIP_PAGER,
                atoms._KDE_NET_WM_STATE_SKIP_SWITCHER,
            ]);
            let (transient, window) = (AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW);
            conn.change_property32(PropMode::REPLACE, id, transient, window, &[over])
                .map_err(failed)?;
            // Whoever says how wide its own shadow is, if only that it has none, is given none by the window manager:
            // it would fall on the window beside it.
            conn.change_property32(
                PropMode::REPLACE,
                id,
                atoms._GTK_FRAME_EXTENTS,
                AtomEnum::CARDINAL,
                &[0; 4],
            )
            .map_err(failed)?;
        }
        if options.maximized && alone {
            states.extend([
                atoms._NET_WM_STATE_MAXIMIZED_HORZ,
                atoms._NET_WM_STATE_MAXIMIZED_VERT,
            ]);
        }
        if options.level == WindowLevel::AlwaysOnTop && alone {
            states.push(atoms._NET_WM_STATE_ABOVE);
        }
        if !states.is_empty() {
            conn.change_property32(
                PropMode::REPLACE,
                id,
                atoms._NET_WM_STATE,
                AtomEnum::ATOM,
                &states,
            )
            .map_err(failed)?;
        }
        conn.change_property32(
            PropMode::REPLACE,
            id,
            atoms.XdndAware,
            AtomEnum::ATOM,
            &[files::VERSION],
        )
        .map_err(failed)?;

        let pointer = XIEventMask::MOTION
            | XIEventMask::BUTTON_PRESS
            | XIEventMask::BUTTON_RELEASE
            | XIEventMask::ENTER
            | XIEventMask::LEAVE
            | XIEventMask::TOUCH_BEGIN
            | XIEventMask::TOUCH_UPDATE
            | XIEventMask::TOUCH_END;
        hear(conn, id, devices::MASTERS, pointer)?;
        // A server without this extension shows frames at once, and a driver then waits for none.
        if let Ok(Some(_)) = conn.extension_information(present::X11_EXTENSION_NAME) {
            let heard = conn.generate_id().map_err(failed)?;
            conn.present_select_input(heard, id, present::EventMask::COMPLETE_NOTIFY)
                .map_err(failed)?;
        }
        let at = self.windows.len();
        self.windows.push(Own {
            window: window.clone(),
            touches: Vec::new(),
            first: None,
            touched: (0, 0),
            origin: corner,
            borders: (!(alone && managed && decorated)).then_some([0; 4]),
            named: match position {
                Some(Position::Outer(at)) => Some(at),
                _ => None,
            },
            framed: false,
            frame: None,
            managed,
            shown: shown && !alone,
            attached,
            deaf: Vec::new(),
            aloof: false,
            still: matches!(position, Some(Position::Content(_))),
            files: files::Files::default(),
            editing: None,
        });
        if !alone && !managed {
            // It lies over the window it stands against, and not over all there is, before it is seen.
            self.put(at, attached::Area { corner, size });
        }
        self.settle_hearing();
        self.unasked();
        if options.fit_screen && alone {
            self.begin_first(at);
        }
        if shown {
            self.conn.map_window(id).map_err(failed)?;
        }
        // The renderer speaks of the window next, on another connection: the server has it by then.
        self.conn.sync().map_err(failed)?;
        Ok(window)
    }

    fn stand(&mut self, key: u32, against: port::Against) {
        // Where that is on the screen is seen to with everything else that moves.
        if let Some(at) = self.keyed(key)
            && let Some(attached) = &mut self.windows[at].attached
        {
            attached.against = against;
        }
    }

    fn hand_over(&mut self, wish: Wish) {
        self.let_forward(wish);
    }

    fn carry_window(&mut self, held: Option<(u32, (i32, i32))>) {
        self.lead(held);
    }

    fn close(&mut self, key: u32) {
        if let Some(at) = self.keyed(key) {
            self.keep_for_drag(at);
            self.windows.remove(at);
        }
        self.grip.take_if(|grip| grip.window == key);
        if self.focused == Some(key) {
            self.focused = None;
            self.down.clear();
            self.mods = Modifiers::default();
        }
        self.method(|method| method.close(key));
    }
}

/// Asks for what an input device does in a window.
fn hear(conn: &XCBConnection, window: u32, deviceid: u16, mask: XIEventMask) -> Result<(), String> {
    let mask = vec![mask];
    conn.xinput_xi_select_events(window, &[xinput::EventMask { deviceid, mask }])
        .map(drop)
        .map_err(failed)
}

/// Opens the window `options` describe and runs `app` in it, and in every window it names after that, until the last one
/// closes or the host fails.
pub(super) fn run<T: Render>(mut host: Host<T>) -> Result<(), String> {
    use port::System as _;
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    let (conn, number) = connect()?;
    let conn = Arc::new(conn);
    let (waker, mut woken) = Waker::new().map_err(failed)?;
    host.mount({
        let waker = waker.clone();
        move || waker.wake()
    });

    // The desktop answers while the window opens.
    let mut settings = portal::Settings::open();
    let mut state = State::new(conn.clone(), number)?;
    let first = if host.own.is_window() {
        let decorated = host.decorated();
        let own = &host.own;
        Some(state.open(own.key, &own.options, decorated, true, None)?)
    } else {
        None
    };
    // Nothing is painted before it is known, or not to be had in time.
    host.suit(settings.first())?;
    if let Some(win) = first {
        host.attach(win)?;
        host.sync_window();
        state.carry_out(&mut host);
    }

    loop {
        let mut next = conn.poll_for_event().map_err(failed)?;
        while let Some(event) = next {
            next = conn.poll_for_event().map_err(failed)?;
            host.more = next.is_some();
            state.heard(&mut host, event)?;
            if host.own.closing && host.sync_windows(Some(&mut state))? {
                return Ok(());
            }
        }
        // What moved takes along what is attached to it before anything is drawn.
        state.settle_first(&mut host)?;
        state.settle_attached(&mut host)?;
        state.follow_drag(&mut host);
        state.files_late(&mut host);
        host.catch_up()?;
        state.carry_out(&mut host);
        if host.sync_windows(Some(&mut state))? {
            return Ok(());
        }
        state.returns.clear();
        state.place_drag();
        state.settle_attached(&mut host)?;
        // Each window that is due is drawn once before anything else is, so that none waits for another that never
        // rests.
        let mut drew = false;
        for at in 0..state.windows.len() {
            if let Some(event) = state.windows[at].window.take_redraw() {
                state.say(&mut host, at, event)?;
                drew = true;
            }
        }
        if drew {
            continue;
        }
        let wait = host.idle()?;
        state.carry_out(&mut host);
        state.renderers.flush();
        conn.flush().map_err(failed)?;
        // An answer the host waited for may have brought events with it, which wait in the library, where no descriptor
        // shows them. So does a redraw the host's own turn asked for.
        if let Some(event) = conn.poll_for_event().map_err(failed)? {
            state.heard(&mut host, event)?;
            continue;
        }
        let mut late = None;
        let due = |own: &Own| {
            let shared = own.window.shared();
            let waits = shared.wants().then(|| shared.waits_until());
            late = late.into_iter().chain(waits.flatten()).min();
            shared.redraw || waits == Some(None)
        };
        if host.closing() || state.windows.iter().any(due) {
            continue;
        }
        // A key the input method holds is typed without it once it has kept the key too long.
        let held = state.method.as_ref().and_then(ibus::Method::deadline);
        let carried = state
            .carry_deadline()
            .into_iter()
            .chain(state.files_until());
        let sized = state.first_until();
        let first = held.into_iter().chain(late).chain(carried).chain(sized);
        let first = first.min();
        let sleep = timeout(wait, first, Instant::now()).map(|sleep| Timespec {
            tv_sec: sleep.as_secs() as i64,
            tv_nsec: sleep.subsec_nanos().into(),
        });
        // Nothing is due and what was drawn has been sent: the time to read what the keyboard needs only once a
        // key is pressed, so that it delays neither the first frame nor the first key.
        if sleep.is_none() && state.keyboard.cold() {
            state.keyboard.warm();
        }
        let from = {
            let (method, portal) = (state.method.as_ref().map(ibus::Method::fd), settings.fd());
            // As many places as there may be: sleeping allocates nothing. A spare one repeats the pipe and asks nothing
            // of it.
            let spare = || PollFd::new(&woken, PollFlags::empty());
            let mut fds = [
                PollFd::new(&*conn, PollFlags::IN),
                PollFd::new(&woken, PollFlags::IN),
                (method.as_ref()).map_or_else(spare, |fd| PollFd::new(fd, PollFlags::IN)),
                (portal.as_ref()).map_or_else(spare, |fd| PollFd::new(fd, PollFlags::IN)),
            ];
            match poll(&mut fds, sleep.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(error) => return Err(failed(error)),
            }
            fds.map(|fd| !fd.revents().is_empty())
        };
        let [_, from_application, from_method, from_portal] = from;
        if from_application && waker.answered(&mut woken) {
            host.woken();
        }
        if from_method || held.is_some() {
            state.composed(&mut host)?;
        }
        if from_portal && let Some(taste) = settings.heard() {
            host.suit(taste)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_is_as_dense_as_its_size_makes_it_in_twelfths_and_never_less_than_one() {
        // 1920 by 1080 on 24 inches is close to 96 to the inch.
        assert_eq!(density((1920, 1080), (531, 299)), 1.);
        // The same pixels on 13 inches are 1.75 times as dense.
        assert_eq!(density((1920, 1080), (294, 165)), 1.75);
        // A projector is coarser than 96 to the inch and still 1.
        assert_eq!(density((1024, 768), (2000, 1500)), 1.);
        assert_eq!(
            density((1920, 1080), (0, 0)),
            1.,
            "a screen that reports no size"
        );
        assert_eq!(
            density((1920, 1080), (1, 1)),
            1.,
            "a size nobody could read"
        );
    }

    #[test]
    fn a_size_is_rounded_to_pixels_the_protocol_can_carry() {
        assert_eq!(physical((980., 720.), 1.), (980, 720));
        assert_eq!(physical((980., 720.), 1.25), (1225, 900));
        assert_eq!(
            physical((333., 0.), 1.5),
            (500, 1),
            "a window is never empty"
        );
        assert_eq!(physical((60000., 10.), 2.), (65535, 20));
    }

    #[test]
    fn a_place_is_a_whole_part_and_a_fraction() {
        assert_eq!(place(3 << 16, (7 << 16) + (1 << 15)), (3., 7.5));
        assert_eq!(place(-(1 << 15), 0), (-0.5, 0.));
    }

    #[test]
    fn a_wheel_and_the_button_that_comes_up_hold_nothing() {
        assert!(!holds(&[0], 0));
        assert!(holds(&[1 << 1], 0));
        assert!(!holds(&[1 << 1], 1), "the only one comes up");
        assert!(holds(&[1 << 1 | 1 << 3], 1), "another stays down");
        assert!(!holds(&[1 << 4 | 1 << 7], 0), "a wheel that turns");
        assert!(holds(&[1 << 8], 0) && holds(&[0, 1], 0));
    }

    #[test]
    fn the_sides_of_one_half_of_a_screen_are_held() {
        let half = Sides {
            left: true,
            top: true,
            right: false,
            bottom: true,
        };
        // As Mutter says it of the left half: only the right side can be sized.
        assert_eq!(tiled(0b01_01_10_01), half);
        assert_eq!((tiled(0b10_10_10_10), tiled(0)), Default::default());
        assert!(half.any() && !half.all() && tiled(0xff).all());
    }

    #[test]
    fn an_edge_is_pulled_the_way_the_window_manager_numbers_it() {
        let edges = [
            ResizeEdge::NorthWest,
            ResizeEdge::North,
            ResizeEdge::NorthEast,
            ResizeEdge::East,
            ResizeEdge::SouthEast,
            ResizeEdge::South,
            ResizeEdge::SouthWest,
            ResizeEdge::West,
        ];
        assert_eq!(edges.map(direction), [0, 1, 2, 3, 4, 5, 6, 7]);
    }
}
