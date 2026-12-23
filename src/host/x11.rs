//! The host on X11 (D-0041).
//!
//! One connection and one window. What the server says is turned into [`port::Event`]s and handed to the host in
//! the order it arrived; then the loop sleeps on the connection, on the pipe an application wakes it by and on
//! the nearest deadline. At rest it sleeps without a deadline.
//!
//! The server paces nothing. Pixels it lost and a redraw the host asked of its window are answered alike, at the
//! end of the turn they arrived in; the frames an application asks for are drawn by the host itself, which is how
//! it can tell them apart (D-0039).

use super::{
    Host, Win, port,
    unix::{Waker, names, timeout},
    xkb,
};
use crate::{
    Cursor, Modifiers, Monitor, PointerButton, Rect, Redraw, Render, ResizeEdge, WindowKind,
    WindowLevel, WindowOptions,
    editor::Composition,
    input::{Point, PointerKind, Wheel},
};
use kbvm::xkb::x11::KbvmX11Ext as _;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::Instant,
};
use wgpu::rwh::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection as _,
    properties::{WmHints, WmSizeHints, WmSizeHintsSpecification},
    protocol::{
        Event,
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
    xcb_ffi::XCBConnection,
};
use xen_x11_handle::Window as Owned;

mod devices;
mod files;
mod ibus;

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
        _NET_WM_STATE_ABOVE,
        _NET_WM_STATE_DEMANDS_ATTENTION,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_NORMAL,
        _NET_WM_WINDOW_TYPE_NOTIFICATION,
        _NET_WM_MOVERESIZE,
        _NET_ACTIVE_WINDOW,
        _NET_FRAME_EXTENTS,
        XdndAware,
        XdndEnter,
        XdndPosition,
        XdndStatus,
        XdndLeave,
        XdndDrop,
        XdndFinished,
        XdndSelection,
        XdndActionCopy,
        XdndTypeList,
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
    /// The outer corner on the screen, once the server has said where the window is.
    position: Option<(i32, i32)>,
    maximized: bool,
    fullscreen: bool,
    minimized: bool,
    /// Shown, as far as this window asked.
    visible: bool,
    /// The host asked to draw, or the server lost pixels.
    redraw: bool,
    /// Where the pointer last was on the screen and which pointer it is: what the window manager is told when it
    /// is to move or resize the window by the press in progress.
    pointer: (i32, i32),
    device: u16,
    /// When the person last did something, as the server counts time.
    time: u32,
    commands: Vec<Command>,
}

/// A window behind the host's port.
#[derive(Debug)]
struct Native {
    atoms: Atoms,
    root: u32,
    limits: Limits,
    shared: Mutex<Shared>,
    // Last: nothing above is said to the server after the window is gone.
    window: Owned,
}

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

    /// Takes the request to draw.
    fn take_redraw(&self) -> bool {
        std::mem::take(&mut self.shared().redraw)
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

    /// Hands the press in progress to the window manager, to move the window or to resize it by an edge.
    fn manage(&self, direction: u32) {
        let (pointer, device) = {
            let shared = self.shared();
            (shared.pointer, shared.device)
        };
        // The press holds the pointer for this window until it is let go; the window manager cannot take it.
        let _ = self.conn().xinput_xi_ungrab_device(CURRENT_TIME, device);
        let _ = self.conn().ungrab_pointer(CURRENT_TIME);
        self.to_root(
            self.atoms._NET_WM_MOVERESIZE,
            [pointer.0 as u32, pointer.1 as u32, direction, 1, 1],
        );
    }

    /// Tells the window manager the sizes the window may take, and where it was asked to stand.
    fn hint(&self, size: (u32, u32), scale: f64, position: Option<(i32, i32)>) {
        let sized = |(width, height): (u32, u32)| (width as i32, height as i32);
        let mut hints = WmSizeHints::new();
        hints.position = position.map(|(x, y)| (WmSizeHintsSpecification::UserSpecified, x, y));
        if self.limits.resizable {
            hints.min_size = self.limits.min.map(|min| sized(physical(min, scale)));
            hints.max_size = self.limits.max.map(|max| sized(physical(max, scale)));
        } else {
            hints.min_size = Some(sized(size));
            hints.max_size = Some(sized(size));
        }
        let _ = hints.set_normal_hints(self.conn(), self.id());
    }

    /// The names in a property of the window that lists some.
    fn listed(&self, property: u32, kind: impl Into<u32>) -> Vec<u32> {
        self.conn()
            .get_property(false, self.id(), property, kind.into(), 0, 64)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .and_then(|reply| reply.value32().map(Iterator::collect))
            .unwrap_or_default()
    }

    /// Reads how the window manager holds the window. `true` when that changed.
    fn read_state(&self) -> bool {
        let atoms = &self.atoms;
        let states = self.listed(atoms._NET_WM_STATE, AtomEnum::ATOM);
        let has = |state: u32| states.contains(&state);
        // The older convention: 3 is a window shown as its icon.
        let iconic = self.listed(atoms.WM_STATE, atoms.WM_STATE).first() == Some(&3);
        let now = (
            has(atoms._NET_WM_STATE_MAXIMIZED_HORZ) && has(atoms._NET_WM_STATE_MAXIMIZED_VERT),
            has(atoms._NET_WM_STATE_FULLSCREEN),
            has(atoms._NET_WM_STATE_HIDDEN) || iconic,
        );
        let mut shared = self.shared();
        let before = (shared.maximized, shared.fullscreen, shared.minimized);
        (shared.maximized, shared.fullscreen, shared.minimized) = now;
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
    fn surface_size(&self) -> (u32, u32) {
        self.shared().size
    }

    fn scale_factor(&self) -> f64 {
        self.shared().scale
    }

    fn request_redraw(&self) {
        self.shared().redraw = true;
    }

    /// The server paces no frames.
    fn pre_present_notify(&self) {}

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
        self.manage(MOVE);
    }

    fn drag_resize(&self, edge: ResizeEdge) {
        self.manage(direction(edge));
    }

    fn is_maximized(&self) -> bool {
        self.shared().maximized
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
        // 3 is a window shown as its icon.
        self.to_root(self.atoms.WM_CHANGE_STATE, [3, 0, 0, 0, 0]);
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

    fn focus(&self) {
        let time = self.shared().time;
        self.to_root(self.atoms._NET_ACTIVE_WINDOW, [1, time, 0, 0, 0]);
    }

    /// The window manager marks the window until the person comes to it.
    fn request_attention(&self) {
        self.state(true, self.atoms._NET_WM_STATE_DEMANDS_ATTENTION, NONE);
    }

    fn request_size(&self, width: u32, height: u32) {
        let (scale, position) = {
            let shared = self.shared();
            (shared.scale, shared.position)
        };
        let size = physical((width as f32, height as f32), scale);
        if !self.limits.resizable {
            // A window of one size is told so by its limits, which would refuse the new one.
            self.hint(size, scale, position);
        }
        let _ = self.conn().configure_window(
            self.id(),
            &ConfigureWindowAux::new().width(size.0).height(size.1),
        );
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

/// The screen a window opens on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Screen {
    position: (i32, i32),
    /// In physical pixels.
    size: (u32, u32),
    millimetres: (u32, u32),
}

/// The screen the desktop calls its first, or else any that shows something, or else all of them as one.
fn screen(conn: &XCBConnection, root: &xproto::Screen) -> Screen {
    let found = || {
        let first = conn
            .randr_get_output_primary(root.root)
            .ok()?
            .reply()
            .ok()?
            .output;
        let all = conn
            .randr_get_screen_resources_current(root.root)
            .ok()?
            .reply()
            .ok()?;
        std::iter::once(first)
            .chain(all.outputs.iter().copied())
            .filter(|output| *output != NONE)
            .find_map(|output| {
                let output = conn
                    .randr_get_output_info(output, all.config_timestamp)
                    .ok()?
                    .reply()
                    .ok()?;
                if output.crtc == NONE {
                    return None;
                }
                let shown = conn
                    .randr_get_crtc_info(output.crtc, all.config_timestamp)
                    .ok()?
                    .reply()
                    .ok()?;
                Some(Screen {
                    position: (shown.x.into(), shown.y.into()),
                    size: (shown.width.into(), shown.height.into()),
                    millimetres: (output.mm_width, output.mm_height),
                })
            })
    };
    found().unwrap_or(Screen {
        position: (0, 0),
        size: (root.width_in_pixels.into(), root.height_in_pixels.into()),
        millimetres: (
            root.width_in_millimeters.into(),
            root.height_in_millimeters.into(),
        ),
    })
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

/// The connection, the window and what the loop keeps between two things the server says.
struct State {
    conn: Arc<XCBConnection>,
    window: Arc<Native>,
    atoms: Atoms,
    id: u32,
    root: xproto::Screen,
    number: usize,
    keyboard: xkb::Keyboard,
    /// The server's name for the keyboard a person types on.
    keys: u16,
    /// The keys that are down, by the server's numbers: one that goes down again repeats.
    down: Vec<u8>,
    focused: bool,
    /// The modifiers the host was last told.
    mods: Modifiers,
    devices: devices::Devices,
    /// Where the mouse was last said to be, as the server counts it: a report that moves nothing is not passed on.
    mouse: Option<(i32, i32)>,
    /// The contacts on the window, and the one the system follows.
    touches: Vec<u32>,
    first: Option<u32>,
    /// The corner of the surface on the screen, and the left and top of the frame the window manager put around it.
    origin: (i32, i32),
    frame: (i32, i32),
    /// The cursor theme, and the shapes loaded from it.
    theme: Option<x11rb::cursor::Handle>,
    shapes: HashMap<Cursor, u32>,
    files: files::Files,
    /// The caret of the field that has focus, in logical units of the surface; `None` while no field has.
    editing: Option<Rect>,
    /// The desktop's input method, once a field needed it and it answered.
    method: Option<ibus::Method>,
}

impl State {
    fn new(
        conn: Arc<XCBConnection>,
        number: usize,
        options: &WindowOptions,
        decorated: bool,
    ) -> Result<Self, String> {
        fn failed(error: impl std::fmt::Display) -> String {
            format!("X11: {error}")
        }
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

        let settings = resource_manager::new_from_default(&*conn).map_err(failed)?;
        let monitor = screen(&conn, &root);
        let scale = scale(&settings, &monitor);
        let size = physical(options.size, scale);
        let position = options.position.or_else(|| {
            (options.place.as_ref()?)(Monitor {
                position: Some(monitor.position),
                size: monitor.size,
                scale: scale as f32,
            })
        });
        let popup = options.kind == WindowKind::Popup;

        // A window that shows what is behind it needs a visual with alpha, and colours of its own to go with it.
        let alpha = options
            .transparent
            .then(|| {
                root.allowed_depths
                    .iter()
                    .filter(|depth| depth.depth == 32)
                    .flat_map(|depth| &depth.visuals)
                    .find(|visual| visual.class == xproto::VisualClass::TRUE_COLOR)
            })
            .flatten();
        let (depth, visual) = alpha.map_or((root.root_depth, root.root_visual), |visual| {
            (32, visual.visual_id)
        });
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
            .override_redirect(u32::from(popup));
        if visual != root.root_visual {
            let colours = conn.generate_id().map_err(failed)?;
            conn.create_colormap(xproto::ColormapAlloc::NONE, colours, root.root, visual)
                .map_err(failed)?;
            made = made.colormap(colours).border_pixel(0).background_pixel(0);
        }
        let id = conn.generate_id().map_err(failed)?;
        let corner = position.unwrap_or((0, 0));
        conn.create_window(
            depth,
            id,
            root.root,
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
            atoms,
            root: root.root,
            limits: Limits {
                min: options.min_size,
                max: options.max_size,
                resizable: options.resizable,
            },
            shared: Mutex::new(Shared {
                size,
                scale,
                position: None,
                maximized: options.maximized,
                fullscreen: false,
                minimized: false,
                visible: true,
                redraw: false,
                pointer: (0, 0),
                device: 2,
                time: CURRENT_TIME,
                commands: Vec::new(),
            }),
            window: Owned::new(conn.clone(), id, visual, number)
                .ok_or_else(|| failed("the server named no window"))?,
        });

        // What the window is to the window manager.
        use port::Window as _;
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
        let mut hints = WmHints::new();
        hints.input = Some(true);
        hints.set(&*conn, id).map_err(failed)?;
        window.hint(size, scale, position);
        let kind = if popup {
            atoms._NET_WM_WINDOW_TYPE_NOTIFICATION
        } else {
            atoms._NET_WM_WINDOW_TYPE_NORMAL
        };
        conn.change_property32(
            PropMode::REPLACE,
            id,
            atoms._NET_WM_WINDOW_TYPE,
            AtomEnum::ATOM,
            &[kind],
        )
        .map_err(failed)?;
        if !decorated {
            // The second number of five says which of the rest are meant; the third, zero, asks for no frame.
            conn.change_property32(
                PropMode::REPLACE,
                id,
                atoms._MOTIF_WM_HINTS,
                atoms._MOTIF_WM_HINTS,
                &[2, 0, 0, 0, 0],
            )
            .map_err(failed)?;
        }
        // Before the window is shown its state is a property the window manager reads; afterwards it is asked.
        let mut states = Vec::new();
        if options.maximized {
            states.extend([
                atoms._NET_WM_STATE_MAXIMIZED_HORZ,
                atoms._NET_WM_STATE_MAXIMIZED_VERT,
            ]);
        }
        if options.level == WindowLevel::AlwaysOnTop {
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
        let select = |window, deviceid, mask| {
            conn.xinput_xi_select_events(
                window,
                &[xinput::EventMask {
                    deviceid,
                    mask: vec![mask],
                }],
            )
            .map(drop)
            .map_err(failed)
        };
        select(id, devices::MASTERS, pointer)?;
        // A device that comes or goes, and the desktop's settings, are said on the root.
        select(root.root, devices::ALL, XIEventMask::HIERARCHY)?;
        conn.change_window_attributes(
            root.root,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )
        .map_err(failed)?;
        // A server without this extension has one screen that never changes.
        let _ = conn.randr_select_input(root.root, randr::NotifyMask::SCREEN_CHANGE);
        conn.map_window(id).map_err(failed)?;
        conn.flush().map_err(failed)?;

        let mut state = Self {
            theme: None,
            shapes: HashMap::new(),
            conn,
            window,
            atoms,
            id,
            root,
            number,
            keyboard: xkb::Keyboard::new(),
            keys,
            down: Vec::new(),
            focused: false,
            mods: Modifiers::default(),
            devices: devices::Devices::default(),
            mouse: None,
            touches: Vec::new(),
            first: None,
            origin: corner,
            frame: (0, 0),
            files: files::Files::default(),
            editing: None,
            method: None,
        };
        state.settled(&settings);
        state.layout();
        state
            .devices
            .read(&*state.conn, [atoms.pressure, atoms.tilt_x, atoms.tilt_y]);
        Ok(state)
    }

    /// Hands the host one thing the server said, and then lets the window do what the host asked of it.
    fn say<T: Render>(&mut self, host: &mut Host<T>, event: port::Event) -> Result<(), String> {
        let result = host.window_event(event);
        host.after_event();
        self.carry_out();
        result
    }

    /// Carries out what the host asked of its window during its turn.
    fn carry_out(&mut self) {
        let commands = std::mem::take(&mut self.window.shared().commands);
        for command in commands {
            match command {
                Command::Cursor(cursor) => self.cursor(cursor),
                Command::Ime(request) => self.ime(request),
            }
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

    /// A field took focus, moved its caret or lost focus. The input method is looked for when the first field
    /// needs it, and again by a later field while none answered.
    fn ime(&mut self, request: port::Ime) {
        let (port::Ime::Enable(area) | port::Ime::Update(area)) = request else {
            if self.editing.take().is_some() {
                self.method(|method| method.focus(false));
            }
            return;
        };
        if self.editing.replace(area).is_none() {
            if self.method.is_none() {
                self.method = ibus::Method::open();
            }
            if self.focused {
                self.method(|method| method.focus(true));
            }
        }
        // The input method shows its candidates beside the caret, which it is told in pixels of the screen.
        let scale = self.window.shared().scale;
        let pixels = |length: f32| (f64::from(length) * scale).round() as i32;
        let caret = (
            self.origin.0 + pixels(area.x),
            self.origin.1 + pixels(area.y),
            pixels(area.w),
            pixels(area.h),
        );
        self.method(|method| method.caret(caret));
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
        for said in said {
            match said {
                ibus::Said::Commit(text) => self.say(
                    host,
                    port::Event::Composition(Some(Composition::Commit(text))),
                )?,
                ibus::Said::Preedit(text) => self.say(
                    host,
                    port::Event::Composition(Some(Composition::Preedit(text))),
                )?,
                // A key the input method was offered and has no use for.
                ibus::Said::Key { code, pressed } => {
                    let change = if pressed {
                        xkb::Change::Press
                    } else {
                        xkb::Change::Release
                    };
                    let stroke = self.keyboard.key(code, change);
                    self.say(
                        host,
                        port::Event::Key {
                            stroke: stroke.keystroke(false),
                            pressed,
                        },
                    )?;
                }
            }
        }
        if !alive {
            // What it was composing went with it.
            self.say(host, port::Event::Composition(Some(Composition::Disabled)))?;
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

    fn cursor(&mut self, cursor: Cursor) {
        let Some(theme) = &self.theme else { return };
        let conn = &*self.conn;
        // A theme without the shape leaves the one the window had.
        let shape = *self.shapes.entry(cursor).or_insert_with(|| {
            names(cursor)
                .iter()
                .filter_map(|name| theme.load_cursor(conn, name).ok())
                .find(|shape| *shape != NONE)
                .unwrap_or(NONE)
        });
        let _ =
            conn.change_window_attributes(self.id, &ChangeWindowAttributesAux::new().cursor(shape));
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

    /// Tells the host the modifiers held, when they changed and the window has the keyboard.
    fn modifiers<T: Render>(&mut self, host: &mut Host<T>, mods: Modifiers) -> Result<(), String> {
        if !self.focused || mods == self.mods {
            return Ok(());
        }
        self.mods = mods;
        self.say(host, port::Event::Modifiers(mods))
    }

    fn focus<T: Render>(&mut self, host: &mut Host<T>, focused: bool) -> Result<(), String> {
        if self.focused == focused {
            return Ok(());
        }
        let editing = self.editing.is_some();
        if focused {
            self.focused = true;
            if editing {
                self.method(|method| method.focus(true));
            }
            self.say(host, port::Event::Focused(true))?;
            let held = self.keyboard.held();
            self.modifiers(host, held)
        } else {
            // A key held while the keyboard goes elsewhere comes up there.
            self.down.clear();
            if editing {
                self.method(|method| method.focus(false));
            }
            self.modifiers(host, Modifiers::default())?;
            self.focused = false;
            self.say(host, port::Event::Focused(false))
        }
    }

    fn key<T: Render>(
        &mut self,
        host: &mut Host<T>,
        event: &xproto::KeyPressEvent,
        pressed: bool,
    ) -> Result<(), String> {
        self.window.shared().time = event.time;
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
        if self.editing.is_some()
            && let Some(method) = &mut self.method
        {
            let symbol = self.keyboard.symbol(key);
            let state = u32::from(u16::from(event.state));
            let taken = method.key(symbol, key, state, pressed);
            if taken.is_none() {
                // It is gone: typing goes on without it.
                self.method = None;
                self.say(host, port::Event::Composition(Some(Composition::Disabled)))?;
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
            port::Event::Key {
                stroke: stroke.keystroke(change == xkb::Change::Repeat),
                pressed,
            },
        )
    }

    /// Notes when and where on the screen the pointer was last heard of.
    fn noted(&self, event: &xinput::ButtonPressEvent) {
        let mut shared = self.window.shared();
        shared.time = event.time;
        shared.pointer = (event.root_x >> 16, event.root_y >> 16);
        shared.device = event.deviceid;
    }

    fn moved<T: Render>(
        &mut self,
        host: &mut Host<T>,
        event: &xinput::ButtonPressEvent,
    ) -> Result<(), String> {
        let Some(kind) = self.devices.kind(event.sourceid).pointer() else {
            return Ok(());
        };
        self.noted(event);
        let at = (event.event_x, event.event_y);
        if self.mouse != Some(at) {
            self.mouse = Some(at);
            self.say(
                host,
                port::Event::PointerMoved {
                    kind,
                    position: place(at.0, at.1),
                    primary: true,
                },
            )?;
        }
        match self
            .devices
            .scrolled(event.sourceid, &event.valuator_mask, &event.axisvalues)
        {
            Some(travel) => self.say(host, port::Event::Wheel(travel)),
            None => Ok(()),
        }
    }

    fn button<T: Render>(
        &mut self,
        host: &mut Host<T>,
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
        self.noted(event);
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
                return self.say(host, port::Event::Wheel(travel));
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
        self.say(
            host,
            port::Event::Button {
                button,
                pressed,
                position: place(event.event_x, event.event_y),
                primary: true,
            },
        )
    }

    /// A contact on a touch surface: it comes over the window as it goes down, and leaves as it lifts.
    fn touch<T: Render>(
        &mut self,
        host: &mut Host<T>,
        event: &xinput::TouchBeginEvent,
        pressed: Option<bool>,
    ) -> Result<(), String> {
        let id = event.detail;
        let kind = PointerKind::Touch(id as usize);
        let position = place(event.event_x, event.event_y);
        self.window.shared().time = event.time;
        if pressed == Some(true) {
            if self.touches.is_empty() {
                self.first = Some(id);
            }
            self.touches.push(id);
            self.say(host, port::Event::PointerEntered { kind, position })?;
        }
        let primary = self.first == Some(id);
        let Some(pressed) = pressed else {
            return self.say(
                host,
                port::Event::PointerMoved {
                    kind,
                    position,
                    primary,
                },
            );
        };
        self.say(
            host,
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
        self.touches.retain(|touch| *touch != id);
        if primary {
            self.first = None;
        }
        self.say(
            host,
            port::Event::PointerLeft {
                kind,
                position: Some(position),
            },
        )
    }

    /// Takes where the window is, and says so when its outer corner moved.
    fn placed(&mut self) -> bool {
        let position = Some((self.origin.0 - self.frame.0, self.origin.1 - self.frame.1));
        let mut shared = self.window.shared();
        std::mem::replace(&mut shared.position, position) != position
    }

    fn configured<T: Render>(
        &mut self,
        host: &mut Host<T>,
        event: &xproto::ConfigureNotifyEvent,
    ) -> Result<(), String> {
        let size = (u32::from(event.width), u32::from(event.height));
        // The window manager says where the window is on the screen; the server, where it is in its frame.
        self.origin = if event.response_type & 0x80 != 0 {
            (event.x.into(), event.y.into())
        } else {
            self.conn
                .translate_coordinates(self.id, self.root.root, 0, 0)
                .ok()
                .and_then(|cookie| cookie.reply().ok())
                .map_or(self.origin, |on| (on.dst_x.into(), on.dst_y.into()))
        };
        let reshaped = std::mem::replace(&mut self.window.shared().size, size) != size;
        let moved = self.placed();
        if reshaped {
            self.say(host, port::Event::Reshaped)?;
        }
        if moved {
            self.say(host, port::Event::Moved)?;
        }
        Ok(())
    }

    /// The desktop's settings or its screens changed: the scale may have, and the cursor theme.
    fn resettled<T: Render>(&mut self, host: &mut Host<T>, themed: bool) -> Result<(), String> {
        let Ok(settings) = resource_manager::new_from_default(&*self.conn) else {
            return Ok(());
        };
        if themed {
            self.settled(&settings);
        }
        let scale = scale(&settings, &screen(&self.conn, &self.root));
        let (size, position) = {
            let mut shared = self.window.shared();
            if shared.scale == scale {
                return Ok(());
            }
            shared.scale = scale;
            (shared.size, shared.position)
        };
        self.window.hint(size, scale, position);
        self.say(host, port::Event::Reshaped)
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
            return Ok(());
        }
        if event.window != self.id {
            return Ok(());
        }
        // How the window stands among the others is told like a move: the host reads its window again.
        if event.atom == atoms._NET_WM_STATE || event.atom == atoms.WM_STATE {
            if self.window.read_state() {
                return self.say(host, port::Event::Moved);
            }
        } else if event.atom == atoms._NET_FRAME_EXTENTS {
            // Left, right, top, bottom.
            let frame = self
                .window
                .listed(atoms._NET_FRAME_EXTENTS, AtomEnum::CARDINAL);
            if let [left, _, top, _] = frame[..] {
                self.frame = (left as i32, top as i32);
                if self.placed() {
                    return self.say(host, port::Event::Moved);
                }
            }
        } else if event.atom == atoms.XEN_DROPPED {
            self.files_property(host, event);
        }
        Ok(())
    }

    fn message<T: Render>(
        &mut self,
        host: &mut Host<T>,
        event: &ClientMessageEvent,
    ) -> Result<(), String> {
        if event.format != 32 {
            return Ok(());
        }
        let data = event.data.as_data32();
        if event.type_ != self.atoms.WM_PROTOCOLS {
            self.files_message(host, event);
            return Ok(());
        }
        if data[0] == self.atoms.WM_DELETE_WINDOW {
            return self.say(host, port::Event::Close);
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

    /// One thing the server said.
    fn heard<T: Render>(&mut self, host: &mut Host<T>, event: Event) -> Result<(), String> {
        use xproto::NotifyMode;
        let id = self.id;
        // The keyboard goes to a window manager's own shortcut and comes back without having left the window.
        let passing = |mode: NotifyMode| matches!(mode, NotifyMode::GRAB | NotifyMode::UNGRAB);
        match event {
            Event::Expose(event) if event.window == id && event.count == 0 => {
                self.window.shared().redraw = true;
                Ok(())
            }
            Event::ConfigureNotify(event) if event.window == id => self.configured(host, &event),
            Event::ClientMessage(event) if event.window == id => self.message(host, &event),
            Event::FocusIn(event) if event.event == id && !passing(event.mode) => {
                self.focus(host, true)
            }
            Event::FocusOut(event) if event.event == id && !passing(event.mode) => {
                self.focus(host, false)
            }
            Event::VisibilityNotify(event) if event.window == id => self.say(
                host,
                port::Event::Occluded(event.state == xproto::Visibility::FULLY_OBSCURED),
            ),
            Event::PropertyNotify(event) => self.property(host, &event),
            Event::SelectionNotify(event) if event.requestor == id => {
                self.files_selection(host, &event);
                Ok(())
            }
            Event::KeyPress(event) if event.event == id => self.key(host, &event, true),
            Event::KeyRelease(event) if event.event == id => self.key(host, &event, false),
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
            Event::XinputMotion(event) if event.event == id => self.moved(host, &event),
            Event::XinputButtonPress(event) if event.event == id => self.button(host, &event, true),
            Event::XinputButtonRelease(event) if event.event == id => {
                self.button(host, &event, false)
            }
            Event::XinputEnter(event) if event.event == id => {
                self.devices.rest(&*self.conn, event.sourceid);
                self.mouse = Some((event.event_x, event.event_y));
                self.window.shared().time = event.time;
                self.say(
                    host,
                    port::Event::PointerEntered {
                        kind: PointerKind::Mouse,
                        position: place(event.event_x, event.event_y),
                    },
                )
            }
            Event::XinputLeave(event) if event.event == id => {
                self.mouse = None;
                self.say(
                    host,
                    port::Event::PointerLeft {
                        kind: PointerKind::Mouse,
                        position: Some(place(event.event_x, event.event_y)),
                    },
                )
            }
            Event::XinputTouchBegin(event) if event.event == id => {
                self.touch(host, &event, Some(true))
            }
            Event::XinputTouchUpdate(event) if event.event == id => self.touch(host, &event, None),
            Event::XinputTouchEnd(event) if event.event == id => {
                self.touch(host, &event, Some(false))
            }
            Event::XinputHierarchy(_) => {
                let atoms = self.atoms;
                self.devices
                    .read(&*self.conn, [atoms.pressure, atoms.tilt_x, atoms.tilt_y]);
                Ok(())
            }
            Event::RandrScreenChangeNotify(_) => self.resettled(host, false),
            Event::Error(error) => {
                log::debug!("the X server refused a request: {error:?}");
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/// Opens the window `options` describe and runs `app` in it until the window closes or the host fails.
pub(super) fn run<T: Render + 'static>(options: WindowOptions, app: T) -> Result<(), String> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    let failed = |error: &dyn std::fmt::Display| format!("X11: {error}");
    let (conn, number) = XCBConnection::connect(None).map_err(|e| failed(&e))?;
    let conn = Arc::new(conn);
    let mut host = Host::new(options, app);
    let (waker, mut woken) = Waker::new().map_err(|e| failed(&e))?;
    let wake: Arc<dyn Fn() + Send + Sync> = {
        let waker = waker.clone();
        Arc::new(move || waker.wake())
    };
    host.app.mounted(Redraw(Arc::downgrade(&wake)));

    let decorated = host
        .options
        .decorations
        .unwrap_or_else(|| host.app.caption_height().is_none());
    let mut state = State::new(conn.clone(), number, &host.options, decorated)?;
    let win: Win = state.window.clone();
    host.attach(win)?;
    host.sync_window();
    state.carry_out();

    loop {
        while let Some(event) = conn.poll_for_event().map_err(|e| failed(&e))? {
            state.heard(&mut host, event)?;
            if host.closing {
                return Ok(());
            }
        }
        if state.window.take_redraw() {
            state.say(&mut host, port::Event::Redraw)?;
            if host.closing {
                return Ok(());
            }
            continue;
        }
        let wait = host.idle()?;
        state.carry_out();
        if host.closing {
            return Ok(());
        }
        conn.flush().map_err(|e| failed(&e))?;
        // A renderer reads this connection too, and what it read beyond its own answers waits in the library,
        // where no descriptor shows it. So does a redraw the host's own turn asked for.
        if let Some(event) = conn.poll_for_event().map_err(|e| failed(&e))? {
            state.heard(&mut host, event)?;
            if host.closing {
                return Ok(());
            }
            continue;
        }
        if state.window.shared().redraw {
            continue;
        }
        // A key the input method holds is typed without it once it has kept the key too long.
        let held = state.method.as_ref().and_then(ibus::Method::deadline);
        let sleep = timeout(wait, held, Instant::now()).map(|sleep| Timespec {
            tv_sec: sleep.as_secs() as i64,
            tv_nsec: sleep.subsec_nanos().into(),
        });
        // Nothing is due and what was drawn has been sent: the time to read what the keyboard needs only once a
        // key is pressed, so that it delays neither the first frame nor the first key.
        if sleep.is_none() && state.keyboard.cold() {
            state.keyboard.warm();
        }
        let (from_application, from_method) = {
            // Three places and a count: sleeping allocates nothing. The spare place repeats the pipe and asks
            // nothing of it.
            let method = state.method.as_ref().map(ibus::Method::fd);
            let mut fds = [
                PollFd::new(&*conn, PollFlags::IN),
                PollFd::new(&woken, PollFlags::IN),
                match &method {
                    Some(method) => PollFd::new(method, PollFlags::IN),
                    None => PollFd::new(&woken, PollFlags::empty()),
                },
            ];
            let count = if method.is_some() { 3 } else { 2 };
            match poll(&mut fds[..count], sleep.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(error) => return Err(failed(&error)),
            }
            let ready = |fd: &PollFd<'_>| !fd.revents().is_empty();
            (ready(&fds[1]), count == 3 && ready(&fds[2]))
        };
        if from_application {
            waker.answered(&mut woken);
            host.request_redraw();
        }
        if from_method || held.is_some() {
            state.composed(&mut host)?;
            if host.closing {
                return Ok(());
            }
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
