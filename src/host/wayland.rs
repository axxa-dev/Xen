//! The host on Wayland (D-0041).
//!
//! One connection and every window of the run on it. What the compositor says is turned into [`port::Event`]s and
//! kept in a queue, each with the window it is of; the loop hands them to the host one at a time, then sleeps on the
//! connection, on the pipe an application wakes it by and on the nearest deadline. At rest it sleeps without a
//! deadline.
//!
//! A frame is paced by the compositor, for each window apart: the host's request to draw is answered when the callback
//! of that window's previous frame has arrived, so a window nobody sees is not drawn, and holds up no other. What the
//! compositor waits for from such a window it is given without a frame.
//!
//! Nothing redraws a Wayland surface but its client, so every frame is the host's own. One that carries
//! something the compositor waits for (an acknowledgement, a scale, the surface's regions) is reported as owed
//! and always presented; one that only the host asked for and that changes no pixel is not presented at all
//! (D-0039).

use super::{
    Host, Win, port, portal,
    unix::{Waker, timeout},
    xkb,
};
use crate::{
    Cursor, Handover, Rect, Render, ResizeEdge, Sides, WindowLevel, WindowOptions, handover::Wish,
    input::PointerKind,
};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalList, GlobalListContents, registry_queue_init},
    protocol::{
        wl_callback::{self, WlCallback},
        wl_compositor::WlCompositor,
        wl_display::WlDisplay,
        wl_output::{self, WlOutput},
        wl_region::WlRegion,
        wl_registry::{self, WlRegistry},
        wl_seat::WlSeat,
        wl_shm::WlShm,
        wl_subcompositor::WlSubcompositor,
        wl_surface::{self, WlSurface},
    },
};
use wayland_protocols::{
    wp::{
        fractional_scale::v1::client::{
            wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
            wp_fractional_scale_v1::{self, WpFractionalScaleV1},
        },
        single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1,
        viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
    },
    xdg::{
        activation::v1::client::xdg_activation_v1::XdgActivationV1,
        decoration::zv1::client::{
            zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
            zxdg_toplevel_decoration_v1::{self, Mode, ZxdgToplevelDecorationV1},
        },
        shell::client::{
            xdg_surface::{self, XdgSurface},
            xdg_toplevel::{self, XdgToplevel},
            xdg_wm_base::{self, XdgWmBase},
        },
        xdg_output::zv1::client::{
            zxdg_output_manager_v1::ZxdgOutputManagerV1,
            zxdg_output_v1::{self, ZxdgOutputV1},
        },
    },
};
use xen_wayland_handle::Surface;

mod attached;
mod carry;
pub(super) mod clipboard;
mod cursor;
mod files;
mod frame;
mod front;
mod gives;
mod part;
mod pictures;
mod reach;
mod satellites;
mod seat;
mod text;

/// Whether this session speaks Wayland: the compositor names its socket, or passed one already open.
pub(super) fn offered() -> bool {
    ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

/// How long what the compositor is owed waits for the next frame. It is time for one far sooner on any screen.
const LATE: Duration = Duration::from_millis(100);

/// Names a window in the events of its objects, by the host's key.
#[derive(Clone, Copy, Debug)]
struct Key(u32);

/// What the compositor said, in order, each with the key of the window it said it of.
type Reports = VecDeque<(u32, Report)>;

/// What the compositor said, kept until the host's turn.
enum Report {
    /// Something the port names that borrows nothing.
    Event(port::Event<'static>),
    /// A key, whose text is borrowed when the host is told.
    Key {
        stroke: xkb::Stroke,
        repeat: bool,
        pressed: bool,
    },
    /// Files held over the window.
    Files(files::Report),
    /// What the application carries, over the window or at its end.
    Carry(carry::Report),
    /// What the port names, over the satellite the host calls by this name.
    Satellite(u32, port::Event<'static>),
}

/// What the host asked of its window that takes the seat, the text input or the frame to do: carried out after
/// the host's turn, where those are at hand.
#[derive(Debug)]
enum Command {
    Ime(port::Ime),
    Cursor(Cursor),
    Drag,
    Resize(ResizeEdge),
    /// Come to the front, by the leave of another program if there is one.
    Focus(Option<Handover>),
    /// Only be marked as wanting to be looked at.
    Attention,
    Size(u32, u32),
    /// The name a frame this host paints shows.
    Title(String),
    /// Carry on with a pointer that is down as a drag, with this under it and this for other programs.
    Carry(PointerKind, Arc<carry::Icon>, Option<Arc<port::Gives>>),
}

/// The part of the window both the host and the connection touch.
#[derive(Debug)]
struct Shared {
    /// The surface, in logical units.
    size: (u32, u32),
    /// Physical pixels to one logical unit, in 120ths as the compositor counts them.
    scale: u32,
    maximized: bool,
    fullscreen: bool,
    /// Where it has neighbours, or the end of the screen.
    tiled: Sides,
    /// The compositor paints a frame around it.
    framed: bool,
    /// The compositor has said how it wants the window: nothing may be drawn before.
    configured: bool,
    /// A frame is wanted: by the host, or by what the compositor is owed.
    redraw: bool,
    /// Since when the next frame carries something for the compositor: an acknowledgement, a scale, the surface's
    /// regions and viewport, the window's limits. It is presented even if it changes no pixel (D-0039).
    owed: Option<Instant>,
    /// A frame was presented and the compositor has not said it is time for the next.
    frame: bool,
    /// The size of the window the compositor shows, nothing before the first frame, and the size of a frame it has
    /// been given and has not said it shows.
    shows: (u32, u32),
    given: Option<(u32, u32)>,
    /// The height of the title bar this host paints above the content.
    bar: u32,
    /// Whether the next commit puts the window or a part of it elsewhere.
    places: attached::Places,
    /// Something is attached to it, or was. From then on: how far the screen goes around it, and what the compositor is
    /// asked that by.
    holds: bool,
    reach: Option<Rect>,
    asked: Option<reach::Asked>,
    /// The window may have been moved since.
    strayed: bool,
    /// It was asked to be minimised, and the compositor has not said since that nobody works in it.
    leaves: bool,
    commands: Vec<Command>,
}

impl Shared {
    /// The size of the contents the compositor was given last, nothing before the first.
    fn contents(&self) -> (u32, u32) {
        self.given.unwrap_or(self.shows)
    }

    /// Asks for a frame the compositor is owed: what was just set on the surface, or acknowledged, takes effect
    /// with the next one, so that one is presented even if it changes no pixel.
    fn owe(&mut self) {
        self.redraw = true;
        self.owed.get_or_insert_with(Instant::now);
    }

    /// The next commit is about to be made, and brings all that was set.
    fn commits(&mut self) {
        self.given = Some(self.size);
        if self.places == attached::Places::Told {
            self.places = attached::Places::Committed;
        }
    }
}

/// A window behind the host's port.
#[derive(Debug)]
struct Native {
    /// The host's name for the window.
    key: u32,
    role: Role,
    viewport: Option<WpViewport>,
    fractional: Option<WpFractionalScaleV1>,
    queue: QueueHandle<State>,
    shared: Mutex<Shared>,
    /// The windows that stand against this one, where the compositor has what they take.
    satellites: Option<satellites::Satellites>,
    /// What shows something carried from this one, likewise.
    carrier: Option<carry::Carrier>,
    shm: Option<WlShm>,
    // Last: the role objects above are destroyed before the surface they were given.
    surface: Arc<Surface>,
}

/// What makes a surface a window.
#[derive(Debug)]
enum Role {
    /// It stands alone.
    Alone {
        toplevel: XdgToplevel,
        xdg: XdgSurface,
        decoration: Option<ZxdgToplevelDecorationV1>,
    },
    /// It is attached to another.
    Attached(attached::Attached),
}

impl Role {
    fn alone(
        services: &Services,
        key: u32,
        surface: &Surface,
        options: &WindowOptions,
        decorated: bool,
    ) -> Self {
        let queue = &services.queue;
        let xdg = services.wm.get_xdg_surface(surface.wl(), queue, Key(key));
        let toplevel = xdg.get_toplevel(queue, Key(key));
        toplevel.set_title(options.title.clone());
        if let Some(id) = &options.app_id {
            toplevel.set_app_id(id.clone());
        }
        if options.maximized {
            toplevel.set_maximized();
        }
        // Asked either way: a compositor that frames windows unasked is told when the application paints its own.
        let decoration = services.decorations.as_ref().map(|manager| {
            let decoration = manager.get_toplevel_decoration(&toplevel, queue, Key(key));
            decoration.set_mode(framed_by(decorated));
            decoration
        });
        Self::Alone {
            toplevel,
            xdg,
            decoration,
        }
    }
}

impl Native {
    fn toplevel(&self) -> Option<&XdgToplevel> {
        match &self.role {
            Role::Alone { toplevel, .. } => Some(toplevel),
            Role::Attached(_) => None,
        }
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn command(&self, command: Command) {
        self.shared().commands.push(command);
    }

    fn wl(&self) -> &WlSurface {
        self.surface.wl()
    }

    fn scale(&self) -> f64 {
        f64::from(self.shared().scale) / 120.
    }

    /// Whether the host asked to draw and the compositor is ready for a frame.
    fn redraw_due(&self) -> bool {
        let shared = self.shared();
        shared.redraw && shared.configured && !shared.frame
    }

    /// Takes the request to draw, when the compositor is ready for a frame. `Some(true)` when the compositor is
    /// owed the frame, whatever it shows; `Some(false)` when only the host asked for it.
    fn take_redraw(&self) -> Option<bool> {
        let mut shared = self.shared();
        (shared.redraw && shared.configured && !shared.frame).then(|| {
            shared.redraw = false;
            shared.owed.take().is_some()
        })
    }

    /// When the compositor is to have what it is owed without the frame that was to bring it. Weston and those made with
    /// wlroots never say that it is time for a frame of a window nobody sees, and one that is attached can lie over all
    /// of the window it belongs to.
    fn is_late(&self) -> Option<Instant> {
        // The picture that is there has the new size then, until there is another, and only a viewport gives it that.
        self.viewport.as_ref()?;
        let shared = self.shared();
        let since = shared.owed.filter(|_| shared.frame);
        since.map(|since| since + LATE)
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        self.shared().asked = None;
        if let Some(satellites) = &self.satellites {
            satellites.close();
        }
        if let Some(fractional) = &self.fractional {
            fractional.destroy();
        }
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
        match &self.role {
            Role::Alone {
                toplevel,
                xdg,
                decoration,
            } => {
                if let Some(decoration) = decoration {
                    decoration.destroy();
                }
                toplevel.destroy();
                xdg.destroy();
            }
            Role::Attached(attached) => attached.close(),
        }
    }
}

impl HasWindowHandle for Native {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.surface.window_handle()
    }
}

impl HasDisplayHandle for Native {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.surface.display_handle()
    }
}

/// Who is to frame a window: the compositor, or the window itself.
fn framed_by(compositor: bool) -> Mode {
    if compositor {
        Mode::ServerSide
    } else {
        Mode::ClientSide
    }
}

/// Physical pixels of a length in logical units, as the compositor rounds them.
fn physical(length: u32, scale: u32) -> u32 {
    ((f64::from(length) * f64::from(scale) / 120.).round() as u32).max(1)
}

impl port::Window for Native {
    fn display(&self) -> Arc<dyn port::Display> {
        Arc::new(self.surface.display())
    }

    fn surface_size(&self) -> (u32, u32) {
        let shared = self.shared();
        (
            physical(shared.size.0, shared.scale),
            physical(shared.size.1, shared.scale),
        )
    }

    fn scale_factor(&self) -> f64 {
        self.scale()
    }

    fn request_redraw(&self) {
        self.shared().redraw = true;
    }

    fn pre_present_notify(&self) {
        // A place that waited for this frame, because that has the size for it.
        self.tell_place(true);
        self.settle_parts();
        let mut shared = self.shared();
        if !shared.frame {
            shared.frame = true;
            self.wl().frame(&self.queue, Key(self.key));
        }
        shared.commits();
    }

    fn present_failed(&self) {
        self.shared().frame = false;
    }

    fn takes_frames(&self) -> bool {
        self.shared().configured
    }
    fn awaits(&self) -> bool {
        self.shared().frame
    }

    fn canvas(self: Arc<Self>, clear: bool) -> Result<Box<dyn port::Canvas>, String> {
        let mut canvas =
            pictures::Canvas::new(&self.surface, self.shm.as_ref(), &self.queue, clear)?;
        canvas.follows = self.shared().contents() != (0, 0);
        Ok(Box::new(canvas))
    }

    fn ime(&self, request: port::Ime) {
        self.command(Command::Ime(request));
    }

    fn set_cursor(&self, cursor: Cursor) {
        self.command(Command::Cursor(cursor));
    }

    fn set_title(&self, title: &str) {
        // What is attached to another is listed nowhere.
        if let Some(toplevel) = self.toplevel() {
            toplevel.set_title(title.to_owned());
            self.command(Command::Title(title.to_owned()));
        }
    }

    fn drag(&self) {
        self.command(Command::Drag);
    }

    fn drag_resize(&self, edge: ResizeEdge) {
        self.command(Command::Resize(edge));
    }

    fn is_maximized(&self) -> bool {
        self.shared().maximized
    }

    fn tiled(&self) -> Sides {
        self.shared().tiled
    }

    fn set_maximized(&self, maximized: bool) {
        match self.toplevel() {
            Some(toplevel) if maximized => toplevel.set_maximized(),
            Some(toplevel) => toplevel.unset_maximized(),
            None => {}
        }
    }

    /// The compositor places windows and does not say where.
    fn position(&self) -> Option<(i32, i32)> {
        None
    }

    /// The compositor does not say.
    fn is_minimized(&self) -> bool {
        false
    }

    fn is_fullscreen(&self) -> bool {
        self.shared().fullscreen
    }

    fn is_visible(&self) -> bool {
        true
    }

    fn minimize(&self) {
        if let Some(toplevel) = self.toplevel() {
            let mut shared = self.shared();
            (shared.asked, shared.strayed, shared.leaves) = (None, true, true);
            toplevel.set_minimized();
        }
    }

    fn set_fullscreen(&self, fullscreen: bool) {
        match self.toplevel() {
            Some(toplevel) if fullscreen => toplevel.set_fullscreen(None),
            Some(toplevel) => toplevel.unset_fullscreen(),
            None => {}
        }
    }

    /// A toplevel appears with its first frame, and cannot be hidden and shown again without losing its place: the
    /// request is not carried out.
    fn set_visible(&self, _: bool) {}

    fn focus(&self, by: Option<Handover>) {
        self.command(Command::Focus(by));
    }

    fn request_attention(&self) {
        self.command(Command::Attention);
    }

    fn request_size(&self, width: u32, height: u32) {
        self.command(Command::Size(width, height));
    }

    /// The compositor places windows.
    fn set_position(&self, _: i32, _: i32) {}

    /// The compositor stacks windows.
    fn set_level(&self, _: WindowLevel) {}

    fn takes_satellites(&self) -> bool {
        self.satellites.is_some()
    }

    fn takes_windows(&self) -> bool {
        true
    }

    fn reach(&self) -> Option<Rect> {
        self.shared().reach
    }

    fn takes_attached(&self) -> bool {
        true
    }

    /// A part of a window is given no keyboard, nor is a popup that takes no grab.
    fn has_keyboard(&self) -> bool {
        self.toplevel().is_some()
    }

    fn takes_carry(&self) -> bool {
        self.carrier.is_some()
    }

    fn carries_windows(&self) -> bool {
        self.carrier.as_ref().is_some_and(|carrier| carrier.moves)
    }

    fn carry(&self, held: port::Held) {
        if let Some(carrier) = &self.carrier {
            let scale = self.shared().scale;
            let icon = carrier.begin(&self.queue, &held, scale);
            self.command(Command::Carry(held.pointer, icon, held.gives));
        }
    }

    fn paint_carried(&self, size: (u32, u32), pixels: &[u32]) {
        if let Some(carrier) = &self.carrier {
            carrier.paint(&self.queue, size, pixels);
        }
    }

    fn place_satellites(&self, places: &[port::Place]) {
        if let Some(satellites) = &self.satellites {
            satellites.place(places);
            // What stands against a window about to become smaller is moved before it does. A part goes with its frame.
            if !satellites.are_parts(self) {
                self.settle();
            }
        }
    }

    fn paint_satellite(&self, key: u32, size: (u32, u32), pixels: &[u32]) {
        if let Some(satellites) = &self.satellites {
            let scale = self.shared().scale;
            satellites.paint(&self.queue, key, size, pixels, scale);
        }
    }

    fn settle_satellites(&self) {
        self.settle();
    }
}

/// A screen.
struct Output {
    name: u32,
    output: WlOutput,
    extent: Option<ZxdgOutputV1>,
    /// For a compositor that tells a surface its scale only by the screens it is on.
    scale: i32,
    /// Where it is on the desktop, in logical units. The compositor says each of the two alone when only that changed.
    corner: (i32, i32),
    size: Option<(u32, u32)>,
}

impl Output {
    /// Where it is, once that was said.
    fn area(&self) -> Option<port::Area> {
        self.size.map(|size| (self.corner, size))
    }
}

/// What a toplevel configure said, until the surface configure that makes it current.
#[derive(Clone, Copy, Default)]
struct Pending {
    size: Option<(u32, u32)>,
    maximized: bool,
    fullscreen: bool,
    suspended: bool,
    active: bool,
    /// Where it has neighbours, or the end of the screen. With all four it is to show nothing outside of itself.
    tiled: Sides,
}

/// What the compositor offers that a window is made with.
struct Services {
    queue: QueueHandle<State>,
    display: WlDisplay,
    compositor: WlCompositor,
    wm: XdgWmBase,
    shm: Option<WlShm>,
    subcompositor: Option<WlSubcompositor>,
    /// Says where the screens are.
    extents: Option<ZxdgOutputManagerV1>,
    viewporter: Option<WpViewporter>,
    scales: Option<WpFractionalScaleManagerV1>,
    decorations: Option<ZxdgDecorationManagerV1>,
    pixel: Option<WpSinglePixelBufferManagerV1>,
    activation: Option<XdgActivationV1>,
    /// Where what is attached to a window is a part of it.
    parts: part::Parts,
    /// The compositor measures a pointer from where a window is in the last frame it drew, and not from where it was
    /// put since. Mutter does.
    by_frame: bool,
    /// It lets the window come to the front that has the keyboard, and whoever that window gives leave ([`State::latest`]).
    by_focus: bool,
    /// From where it measures a mouse that is down in a window, as far as that is known before one moved.
    measures: seat::Measures,
    /// What the person chose for every program, as far as the frames this host paints go by it.
    taste: port::Taste,
}

impl Services {
    fn bind(
        connection: &Connection,
        globals: &GlobalList,
        queue: &QueueHandle<State>,
    ) -> Result<Self, String> {
        let missing = |what: &str| format!("Wayland: the compositor has no {what}");
        let has = |interface: &str| {
            globals.contents().with_list(|all| {
                let mut all = all.iter();
                all.any(|global| global.interface == interface)
            })
        };
        let subcompositor: Option<WlSubcompositor> = globals.bind(queue, 1..=1, ()).ok();
        let (parts, shell) = (part::Parts::of(has), has("gtk_shell1"));
        let measures = if parts != part::Parts::Never || shell {
            seat::Measures::Now
        } else if has("zcosmic_toplevel_info_v1") {
            seat::Measures::Over
        } else {
            seat::Measures::Down
        };
        Ok(Self {
            queue: queue.clone(),
            display: connection.display(),
            compositor: globals
                .bind(queue, 1..=6, ())
                .map_err(|_| missing("wl_compositor"))?,
            wm: globals
                .bind(queue, 1..=6, ())
                .map_err(|_| missing("xdg_wm_base"))?,
            shm: globals.bind(queue, 1..=1, ()).ok(),
            viewporter: globals.bind(queue, 1..=1, ()).ok(),
            scales: globals.bind(queue, 1..=1, ()).ok(),
            decorations: globals.bind(queue, 1..=1, ()).ok(),
            pixel: globals.bind(queue, 1..=1, ()).ok(),
            activation: globals.bind(queue, 1..=1, ()).ok(),
            parts: if subcompositor.is_some() {
                parts
            } else {
                part::Parts::Never
            },
            subcompositor,
            extents: globals.bind(queue, 1..=3, ()).ok(),
            by_frame: shell,
            by_focus: shell,
            measures,
            taste: port::Taste::default(),
        })
    }
}

/// What a window has of its own here.
struct Own {
    window: Arc<Native>,
    /// The frame this host paints, where the window is to have one and the compositor draws none.
    frame: Option<frame::Frame>,
    /// The window is to have a frame: the application paints no caption of its own. The compositor is asked for it as
    /// long as no part is attached to the window.
    decorated: bool,
    whole: bool,
    /// The frame changed hands, and the compositor has not sized the window since.
    reframed: bool,
    /// The application asked for the size it has, and the compositor for none since.
    wished: bool,
    resizable: bool,
    title: String,
    /// The least and the greatest content a person may give the window; zero is no limit.
    limits: ((i32, i32), (i32, i32)),
    /// The compositor shows the window as the one a person works in.
    active: bool,
    pending: Pending,
    /// The size the window takes where the compositor leaves it the choice.
    floating: (u32, u32),
    /// How large it may be to have room on its screen, as the compositor last said, and the least its content is made
    /// for that: until it took a size of its own for the first time (D-0066).
    room: Option<(u32, u32)>,
    fits: Option<(u32, u32)>,
    suspended: bool,
    /// The compositor tells the surface its scale itself; the screens are not consulted.
    told_scale: bool,
    /// The screens it is on, by their names.
    screens: Vec<u32>,
    transparent: bool,
    cursor: Cursor,
    /// The focused field, while the host has text input enabled.
    ime: Option<port::Field>,
}

impl Own {
    /// Opens a window, on its own or against another. It has no contents yet, so nobody sees it.
    fn new(
        services: &Services,
        devices: &seat::Devices,
        key: u32,
        options: &WindowOptions,
        decorated: bool,
        against: Option<(Arc<Native>, port::Place)>,
    ) -> Result<Self, String> {
        let queue = &services.queue;
        let surface = Surface::new(services.compositor.create_surface(queue, ()));
        let surface = Arc::new(surface.ok_or("Wayland: the connection closed")?);
        let size = match &against {
            Some((_, place)) => (place.width.max(1), place.height.max(1)),
            None => (
                (options.size.0.round() as u32).max(1),
                (options.size.1.round() as u32).max(1),
            ),
        };
        let limit = |size: Option<(f32, f32)>| {
            size.map_or((0, 0), |(width, height)| {
                (width.round() as i32, height.round() as i32)
            })
        };
        let limits = if options.resizable {
            (limit(options.min_size), limit(options.max_size))
        } else {
            let fixed = (size.0 as i32, size.1 as i32);
            (fixed, fixed)
        };
        let fit = options.fit_screen && against.is_none();
        let role = match against {
            Some((parent, place)) => {
                let attached = attached::Attached::new(services, surface.wl(), parent, place);
                Role::Attached(attached)
            }
            None => Role::alone(services, key, &surface, options, decorated),
        };
        // The compositor has nothing to say of how a part of a window is to be.
        let configured = matches!(&role, Role::Attached(attached) if attached.is_part());
        // Without the service the compositor frames nothing, and a window that is to have a frame gets this
        // host's from the start.
        let unframed = decorated && services.decorations.is_none();
        // A fractional scale is presented through a viewport: without both, the scale is a whole number.
        let viewport = services.viewporter.as_ref();
        let viewport = viewport.map(|one| one.get_viewport(surface.wl(), queue, ()));
        let scales = services.scales.as_ref().filter(|_| viewport.is_some());
        let fractional = scales.map(|one| one.get_fractional_scale(surface.wl(), queue, Key(key)));
        let scaled = fractional.is_some();
        let satellites = satellites::Satellites::new(services, key, scaled);
        let carrier = carry::Carrier::new(services, devices, scaled);
        if matches!(role, Role::Alone { .. }) {
            // The first commit carries no buffer: it asks the compositor how it wants the window.
            surface.wl().commit();
        }

        let window = Arc::new(Native {
            key,
            role,
            viewport,
            fractional,
            queue: queue.clone(),
            shared: Mutex::new(Shared {
                size,
                scale: 120,
                maximized: false,
                fullscreen: false,
                tiled: Sides::default(),
                framed: decorated,
                configured,
                redraw: false,
                owed: None,
                frame: false,
                shows: (0, 0),
                given: None,
                bar: 0,
                places: attached::Places::Same,
                holds: false,
                reach: None,
                asked: None,
                strayed: true,
                leaves: false,
                commands: Vec::new(),
            }),
            satellites,
            carrier,
            shm: services.shm.clone(),
            surface,
        });
        let mut own = Self {
            window,
            frame: None,
            decorated,
            whole: true,
            reframed: false,
            wished: false,
            resizable: options.resizable,
            title: options.title.clone(),
            limits,
            active: false,
            pending: Pending::default(),
            floating: size,
            room: None,
            fits: fit.then(|| {
                let (width, height) = options.min_size.unwrap_or_default();
                (width.round() as u32, height.round() as u32)
            }),
            suspended: false,
            told_scale: false,
            screens: Vec::new(),
            transparent: options.transparent,
            cursor: Cursor::Default,
            ime: None,
        };
        own.limit();
        own.framed(services, unframed);
        if configured {
            own.lay_out(services);
        }
        Ok(own)
    }

    fn report(&self, reports: &mut Reports, event: port::Event<'static>) {
        reports.push_back((self.window.key, Report::Event(event)));
    }

    /// The height of the bar this host paints above the content of a window that stands so.
    fn bar(&self, fullscreen: bool) -> u32 {
        if self.frame.is_some() && !fullscreen {
            frame::BAR
        } else {
            0
        }
    }

    /// Tells the compositor the least and the greatest window: the content's limits and the bar.
    fn limit(&self) {
        let Some(toplevel) = self.window.toplevel() else {
            return;
        };
        let bar = self.bar(false) as i32;
        let with_bar =
            |(width, height): (i32, i32)| (width, if height > 0 { height + bar } else { 0 });
        let (least, most) = (with_bar(self.limits.0), with_bar(self.limits.1));
        toplevel.set_min_size(least.0, least.1);
        toplevel.set_max_size(most.0, most.1);
    }

    /// Says whether the window is all there is of it, or parts are attached to it. A compositor that frames a window may
    /// cut away what that shows outside of the frame, as KWin does where the frame has round corners. So one with parts
    /// is framed by this host.
    fn is_whole(&mut self, whole: bool) {
        if std::mem::replace(&mut self.whole, whole) != whole
            && self.decorated
            && let Role::Alone {
                decoration: Some(decoration),
                ..
            } = &self.window.role
        {
            decoration.set_mode(framed_by(whole));
        }
    }

    /// Paints a frame from now on, or stops: `ours` when the compositor leaves the frame to the window.
    fn framed(&mut self, services: &Services, ours: bool) {
        let ours = ours && self.decorated;
        if ours == self.frame.is_some() {
            return;
        }
        self.frame = None;
        if ours && let Some(subcompositor) = &services.subcompositor {
            match frame::Frame::new(
                &services.compositor,
                subcompositor,
                services.viewporter.as_ref(),
                services.pixel.as_ref(),
                services.shm.as_ref(),
                &services.queue,
                self.window.wl(),
                self.window.fractional.is_some(),
                &self.title,
            ) {
                Ok(frame) => self.frame = Some(frame),
                // A window without a frame still works; a person moves it by the compositor's own means.
                Err(error) => log::warn!("{error}"),
            }
        }
        self.limit();
        if self.window.shared().configured {
            self.reframed = true;
            self.lay_out(services);
            self.window.shared().owe();
        }
    }

    /// Paints the frame's bar where it no longer shows what it should. A bar that cannot be painted is given up:
    /// the window goes on without a frame.
    fn paint_frame(&mut self, services: &Services) {
        if let Some(frame) = &mut self.frame
            && let Err(error) = frame.paint()
        {
            log::warn!("{error}");
            self.framed(services, false);
        }
    }

    /// The surface's regions and viewport for its current size, and the frame around it. They take effect with
    /// the next frame.
    fn lay_out(&mut self, services: &Services) {
        let (size, scale, maximized, fullscreen) = {
            let shared = self.window.shared();
            (
                shared.size,
                shared.scale,
                shared.maximized,
                shared.fullscreen,
            )
        };
        let (width, height) = size;
        if let Some(frame) = &mut self.frame {
            frame.lay_out(frame::Look {
                size,
                scale,
                maximized,
                fullscreen,
                active: self.active,
                resizable: self.resizable,
                dark: services.taste.dark == Some(true),
                buttons: services.taste.buttons,
            });
        }
        let bar = self.bar(fullscreen);
        {
            let mut shared = self.window.shared();
            (shared.bar, shared.framed) = (bar, self.decorated && self.frame.is_none());
        }
        if let Role::Alone { xdg, .. } = &self.window.role {
            // What the compositor counts as the window: the content and the bar, without the margins, and without the
            // parts that are attached to it.
            let bar = bar as i32;
            xdg.set_window_geometry(0, -bar, width as i32, height as i32 + bar);
        }
        if let Some(viewport) = &self.window.viewport {
            viewport.set_destination(width as i32, height as i32);
        }
        if !self.transparent {
            let region = services.compositor.create_region(&services.queue, ());
            region.add(0, 0, width as i32, height as i32);
            self.window.wl().set_opaque_region(Some(&region));
            region.destroy();
        }
    }

    /// Makes current what the compositor last asked of the window.
    fn configure(&mut self, services: &Services, reports: &mut Reports) {
        let asked = self.pending;
        let bar = self.bar(asked.fullscreen);
        let free = !(asked.maximized || asked.fullscreen);
        // Only the first configure counts, even when it brings no bounds or gives a size of its own.
        let fit = self.fits.take();
        if let Some((least, room)) = fit.zip(self.room) {
            let bar = self.bar(false);
            let (width, height) = self.floating;
            let outer = ((0, 0), (width, height.saturating_add(bar)));
            let (_, (width, height)) = port::fit(outer, (0, bar), least, ((0, 0), room));
            self.floating = (width, height.saturating_sub(bar).max(1));
            if !self.resizable {
                let fixed = (self.floating.0 as i32, self.floating.1 as i32);
                self.limits = (fixed, fixed);
                self.limit();
            }
        }
        // The compositor goes by the frame that is gone, and some by its borders too: the content keeps its size.
        let tile = asked.tiled.all();
        let keeps = std::mem::take(&mut self.reframed) && free && !tile;
        // The compositor sizes the window; the content is what the bar leaves of it.
        let told = (asked.size).map(|(width, height)| (width, height.saturating_sub(bar).max(1)));
        // The size of a picture it has is no wish of its own if the application asked for another one since: it has yet to
        // see that. Mutter says it again as it gives a window the keyboard, right after the first frame.
        let behind = self.wished && free && !tile && {
            let shared = self.window.shared();
            told.is_some_and(|told| told == shared.shows || shared.given == Some(told))
        };
        let told = told.filter(|_| !keeps && !behind);
        self.wished &= told.is_none();
        let size = told.unwrap_or(self.floating);
        self.active = asked.active;
        if free {
            self.floating = size;
        }
        self.window.agreed();
        let (first, changed) = {
            let mut shared = self.window.shared();
            shared.leaves &= asked.active;
            let changed = shared.size != size || shared.tiled != asked.tiled;
            let known = (!shared.configured, changed);
            // One that is attached and only moves shows what it shows: a commit is all that takes.
            let moves = self.window.toplevel().is_none() && known == (false, false);
            if moves && shared.contents() == size {
                return;
            }
            shared.configured = true;
            shared.size = size;
            shared.maximized = asked.maximized;
            shared.fullscreen = asked.fullscreen;
            shared.tiled = asked.tiled;
            // The acknowledgement is carried by the next frame, so one is always drawn and presented.
            shared.owe();
            known
        };
        self.lay_out(services);
        // The first window is given to the host only now. Of a later one that is to fit, it has not told a size yet.
        if (changed || fit.is_some()) && !(first && self.window.key == 0) {
            self.report(reports, port::Event::Reshaped);
        }
        if asked.suspended != self.suspended {
            self.suspended = asked.suspended;
            self.report(reports, port::Event::Occluded(asked.suspended));
        }
    }

    /// Takes a new scale, in 120ths.
    fn rescale(&mut self, services: &Services, reports: &mut Reports, scale: u32) {
        let scale = scale.max(1);
        {
            let mut shared = self.window.shared();
            if shared.scale == scale {
                return;
            }
            shared.scale = scale;
            shared.owe();
        }
        if self.window.fractional.is_none() {
            self.window.wl().set_buffer_scale((scale / 120) as i32);
        }
        if self.frame.is_some() {
            self.lay_out(services);
        }
        self.report(reports, port::Event::Reshaped);
    }

    /// The whole-number scale of the screens the surface is on, for a compositor that says nothing more direct.
    fn scale_from(&mut self, services: &Services, reports: &mut Reports, outputs: &[Output]) {
        if self.told_scale || self.window.fractional.is_some() {
            return;
        }
        let scale = outputs
            .iter()
            .filter(|output| self.screens.contains(&output.name))
            .map(|output| output.scale)
            .max();
        if let Some(scale) = scale {
            self.rescale(services, reports, scale.max(1) as u32 * 120);
        }
    }

    /// Gives the content the size the host asked for.
    fn resize(&mut self, services: &Services, reports: &mut Reports, size: (u32, u32)) {
        let changed = {
            let mut shared = self.window.shared();
            // A window the compositor has sized keeps that size.
            let free = !(shared.maximized || shared.fullscreen);
            let changed = free && shared.size != size;
            if changed {
                shared.size = size;
                shared.owe();
            }
            changed
        };
        if changed {
            self.floating = size;
            self.wished = true;
            self.lay_out(services);
            self.report(reports, port::Event::Reshaped);
        }
    }
}

/// Everything the connection's events are dispatched on.
struct State {
    services: Services,
    /// The windows that are open, in the order they opened.
    windows: Vec<Own>,
    reports: Reports,
    seats: Vec<seat::Seat>,
    devices: seat::Devices,
    /// The press in progress, and the latest thing a person did.
    pressed: Option<seat::Deed>,
    input: Option<seat::Deed>,
    outputs: Vec<Output>,
    cursors: cursor::Cursors,
    files: files::Files,
    /// The drag that carries what the application holds, how many there were, and what their names are made with.
    drag: Option<carry::Drag>,
    drags: u32,
    names: carry::Names,
    /// What was let go over another program last, for as long as that one reads it.
    given: Option<carry::Source>,
    /// The window that is to stand under the pointer in place of the picture, and the point of it that is there.
    follows: Option<(u32, (i32, i32))>,
    /// The tokens that were asked for and have not come.
    awaited: Vec<front::Awaited>,
}

impl State {
    fn new(
        connection: &Connection,
        globals: &GlobalList,
        queue: &QueueHandle<Self>,
    ) -> Result<Self, String> {
        Ok(Self {
            services: Services::bind(connection, globals, queue)?,
            windows: Vec::new(),
            reports: Reports::new(),
            seats: Vec::new(),
            devices: seat::Devices::bind(globals, queue),
            pressed: None,
            input: None,
            outputs: Vec::new(),
            cursors: cursor::Cursors::new(connection, globals, queue),
            files: files::Files::default(),
            drag: None,
            drags: 0,
            names: carry::Names::default(),
            given: None,
            follows: None,
            awaited: Vec::new(),
        })
    }

    /// The window the host calls `key`, with what its functions take.
    fn window(&mut self, key: u32) -> Option<(&mut Own, &Services, &mut Reports)> {
        let own = self.windows.iter_mut().find(|own| own.window.key == key)?;
        Some((own, &self.services, &mut self.reports))
    }

    /// Takes a seat or a screen the compositor announces, at the start or later.
    fn global(&mut self, registry: &WlRegistry, name: u32, interface: &str, version: u32) {
        let queue = &self.services.queue;
        if interface == WlSeat::interface().name {
            let seat = registry.bind(name, version.min(8), queue, name);
            self.seats
                .push(seat::Seat::new(name, seat, &self.devices, queue));
        } else if interface == WlOutput::interface().name && version >= 2 {
            let output = registry.bind(name, version.min(4), queue, name);
            let extents = self.services.extents.as_ref();
            self.outputs.push(Output {
                name,
                extent: extents.map(|extents| extents.get_xdg_output(&output, queue, name)),
                output,
                scale: 1,
                corner: (0, 0),
                size: None,
            });
        }
    }

    /// Takes up what the screens say: where they are, and their scale for the windows that are told theirs no other way.
    fn screens_changed(&mut self) {
        for own in &mut self.windows {
            own.window.strays();
            own.scale_from(&self.services, &mut self.reports, &self.outputs);
        }
    }

    /// Whether a window is to be drawn and the compositor is ready for a frame of it.
    fn redraw_due(&self) -> bool {
        self.windows.iter().any(|own| own.window.redraw_due())
    }

    /// When the first window is late with what it owes the compositor.
    fn next_late(&self) -> Option<Instant> {
        let late = |own: &Own| own.window.is_late();
        self.windows.iter().filter_map(late).min()
    }

    /// Gives the compositor what windows owe it that are late by now. Their pictures follow once it is time for them.
    fn settle_late(&mut self, now: Instant) {
        for at in 0..self.windows.len() {
            let window = self.windows[at].window.clone();
            if window.is_late().is_none_or(|until| until > now) {
                continue;
            }
            {
                let mut shared = window.shared();
                shared.owed = None;
                shared.commits();
            }
            window.wl().commit();
            self.shown(window.key);
        }
    }

    /// The compositor shows what the window was given last.
    fn shown(&mut self, key: u32) {
        let Some((own, ..)) = self.window(key) else {
            return;
        };
        let grown = {
            let mut shared = own.window.shared();
            let shows = shared.given.take().unwrap_or(shared.shows);
            std::mem::replace(&mut shared.shows, shows) != shows
        };
        // What stands against a window that became larger is moved now that the compositor shows it.
        if grown {
            own.window.strays();
            own.window.settle();
            self.settle_attached(key);
        }
    }

    /// Carries out what the host asked of its windows during its turn.
    fn carry_out(&mut self) {
        for at in 0..self.windows.len() {
            let window = self.windows[at].window.clone();
            let commands = std::mem::take(&mut window.shared().commands);
            for command in commands {
                self.obey(at, &window, command);
            }
        }
        self.ask_places();
    }

    /// Has the satellites of the window `key`, and of all that is attached to it, stand where they belong now that it
    /// stands otherwise. The compositor places those of a part from the corner of the whole window.
    fn settle_satellites(&self, key: u32) {
        for own in &self.windows {
            if own.window.line().any(|one| one.key == key) {
                own.window.settle();
            }
        }
    }

    /// Asks for what the windows attached to `key` still need of the compositor, now that it shows that one otherwise.
    fn settle_attached(&self, key: u32) {
        let to = |own: &&Own| own.window.parent().is_some_and(|parent| parent.key == key);
        for own in self.windows.iter().filter(to) {
            own.window.settle_stand();
        }
    }

    /// Has every window framed as it is to be, now that others are open.
    fn settle_frames(&mut self) {
        let parts = self
            .windows
            .iter()
            .filter(|own| own.window.whole().is_some());
        let parts: Vec<_> = parts.map(|own| own.window.known().0.key).collect();
        for own in &mut self.windows {
            own.is_whole(!parts.contains(&own.window.key));
        }
    }

    fn obey(&mut self, at: usize, window: &Arc<Native>, command: Command) {
        let own = &mut self.windows[at];
        match command {
            Command::Ime(request) => self.text_input(window.key, request),
            Command::Cursor(cursor) => {
                own.cursor = cursor;
                self.show_cursor(window.key);
            }
            Command::Drag => {
                if let Some((press, toplevel)) = self.press().zip(window.toplevel()) {
                    toplevel._move(&press.seat, press.serial);
                }
            }
            Command::Resize(edge) => {
                if let Some((press, toplevel)) = self.press().zip(window.toplevel()) {
                    toplevel.resize(&press.seat, press.serial, resize_edge(edge));
                }
            }
            Command::Focus(by) => self.come_forward(window, by),
            Command::Attention => self.mark(window),
            Command::Title(title) => {
                if let Some(frame) = &mut own.frame {
                    frame.set_title(&title);
                }
                own.title = title;
            }
            Command::Carry(pointer, icon, gives) => self.begin_drag(window, pointer, icon, gives),
            Command::Size(width, height) => own.resize(
                &self.services,
                &mut self.reports,
                (width.max(1), height.max(1)),
            ),
        }
    }
}

impl port::System for State {
    /// A window is seen once it has contents, so one that is only to be ready is opened as any other.
    fn open(
        &mut self,
        key: u32,
        options: &WindowOptions,
        decorated: bool,
        _: bool,
        against: Option<port::Against>,
    ) -> Result<Win, String> {
        let against = match against {
            Some(port::Against { to, place }) => {
                let parent = self.windows.iter().find(|own| own.window.key == to);
                let parent =
                    parent.ok_or("Wayland: a window is to stand against one that is gone")?;
                Some((parent.window.clone(), place))
            }
            None => None,
        };
        // Most likely it opens on the screen its parent is on, or the last one. The compositor says so if it does not,
        // and it is not drawn at the wrong scale first where it does.
        let near = against.as_ref().map(|(parent, _)| parent);
        let near = near.or_else(|| self.windows.last().map(|last| &last.window));
        let scale = near.map(|near| near.shared().scale);
        let (services, devices) = (&self.services, &self.devices);
        let mut own = Own::new(services, devices, key, options, decorated, against)?;
        if let Some(scale) = scale {
            own.rescale(services, &mut Reports::new(), scale);
        }
        own.window.settle_stand();
        let window = own.window.clone();
        self.windows.push(own);
        self.settle_frames();
        self.settle_reaches();
        // One that is carried is told so before it is seen, and appears under the pointer.
        self.settle_along();
        Ok(window)
    }

    fn carry_window(&mut self, held: Option<(u32, (i32, i32))>) {
        self.follows = held;
        self.settle_along();
    }

    fn stand(&mut self, key: u32, against: port::Against) {
        let place = against.place;
        let Some((own, services, reports)) = self.window(key) else {
            return;
        };
        // Of a popup the compositor says the size, with its answer.
        if own.window.whole().is_some() {
            own.resize(services, reports, (place.width.max(1), place.height.max(1)));
        }
        if !own.window.stand(place) {
            own.report(reports, port::Event::Dismissed);
        }
        self.settle_satellites(key);
    }

    fn hand_over(&mut self, wish: Wish) {
        self.let_forward(wish);
    }

    fn close(&mut self, key: u32) {
        // Another window may have been asked to come forward because of what was done in this one.
        self.carry_out();
        self.files.window_gone(key);
        self.drag_keeps(key);
        self.windows.retain(|own| own.window.key != key);
        self.settle_frames();
        self.settle_reaches();
    }
}

fn resize_edge(edge: ResizeEdge) -> xdg_toplevel::ResizeEdge {
    use xdg_toplevel::ResizeEdge as To;
    match edge {
        ResizeEdge::North => To::Top,
        ResizeEdge::South => To::Bottom,
        ResizeEdge::East => To::Right,
        ResizeEdge::West => To::Left,
        ResizeEdge::NorthEast => To::TopRight,
        ResizeEdge::NorthWest => To::TopLeft,
        ResizeEdge::SouthEast => To::BottomRight,
        ResizeEdge::SouthWest => To::BottomLeft,
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => state.global(registry, name, &interface, version),
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(at) = state.seats.iter().position(|seat| seat.name == name) {
                    let seat = state.seats.remove(at);
                    state.seat_gone(seat);
                }
                if let Some(at) = state.outputs.iter().position(|output| output.name == name) {
                    let gone = state.outputs.remove(at);
                    if let Some(extent) = gone.extent {
                        extent.destroy();
                    }
                    gone.output.release();
                    state.screens_changed();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<XdgWmBase, ()> for State {
    fn event(
        _: &mut Self,
        wm: &XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, Key> for State {
    fn event(
        state: &mut Self,
        xdg: &XdgSurface,
        event: xdg_surface::Event,
        key: &Key,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event
            && let Some((own, services, reports)) = state.window(key.0)
        {
            xdg.ack_configure(serial);
            own.configure(services, reports);
            own.window.strays();
            // The host may have named another place for it since.
            own.window.settle_stand();
            state.settle_forms(key.0);
        }
    }
}

impl Dispatch<XdgToplevel, Key> for State {
    fn event(
        state: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        key: &Key,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some((own, _, reports)) = state.window(key.0) else {
            return;
        };
        match event {
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => {
                let has = |wanted: xdg_toplevel::State| {
                    states
                        .chunks_exact(4)
                        .map(|bytes| u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
                        .any(|state| state == wanted as u32)
                };
                own.pending = Pending {
                    // Zero leaves the choice to the window.
                    size: (width > 0 && height > 0).then_some((width as u32, height as u32)),
                    maximized: has(xdg_toplevel::State::Maximized),
                    fullscreen: has(xdg_toplevel::State::Fullscreen),
                    suspended: has(xdg_toplevel::State::Suspended),
                    active: has(xdg_toplevel::State::Activated),
                    tiled: Sides::default(),
                };
                if !own.pending.maximized {
                    own.pending.tiled = Sides {
                        left: has(xdg_toplevel::State::TiledLeft),
                        top: has(xdg_toplevel::State::TiledTop),
                        right: has(xdg_toplevel::State::TiledRight),
                        bottom: has(xdg_toplevel::State::TiledBottom),
                    };
                }
            }
            // Zero is nobody's word.
            xdg_toplevel::Event::ConfigureBounds { width, height } => {
                own.room = (width > 0 && height > 0).then_some((width as u32, height as u32));
            }
            xdg_toplevel::Event::Close => own.report(reports, port::Event::Close),
            _ => {}
        }
    }
}

impl Dispatch<ZxdgToplevelDecorationV1, Key> for State {
    fn event(
        state: &mut Self,
        _: &ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        key: &Key,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // The compositor's answer: it frames the window, or leaves that to the window.
        if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = event
            && let Some((own, services, _)) = state.window(key.0)
        {
            own.framed(services, mode == WEnum::Value(Mode::ClientSide));
            state.settle_satellites(key.0);
        }
    }
}

impl Dispatch<WlSurface, ()> for State {
    fn event(
        state: &mut Self,
        surface: &WlSurface,
        event: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.carried_surface(surface, &event) {
            return;
        }
        let Some(own) = state
            .windows
            .iter_mut()
            .find(|own| own.window.wl() == surface)
        else {
            return;
        };
        match event {
            wl_surface::Event::Enter { output } => {
                if let Some(known) = state.outputs.iter().find(|known| known.output == output) {
                    own.screens.push(known.name);
                }
            }
            wl_surface::Event::Leave { output } => {
                if let Some(known) = state.outputs.iter().find(|known| known.output == output) {
                    own.screens.retain(|name| *name != known.name);
                }
            }
            wl_surface::Event::PreferredBufferScale { factor } => {
                own.told_scale = true;
                if own.window.fractional.is_none() {
                    let scale = factor.max(1) as u32 * 120;
                    own.rescale(&state.services, &mut state.reports, scale);
                }
                return;
            }
            _ => return,
        }
        own.window.strays();
        own.scale_from(&state.services, &mut state.reports, &state.outputs);
    }
}

impl Dispatch<WlOutput, u32> for State {
    fn event(
        state: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_output::Event::Scale { factor } => {
                if let Some(output) = state.outputs.iter_mut().find(|output| output.name == *name) {
                    output.scale = factor;
                }
            }
            wl_output::Event::Done => state.screens_changed(),
            _ => {}
        }
    }
}

impl Dispatch<ZxdgOutputV1, u32> for State {
    fn event(
        state: &mut Self,
        _: &ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(output) = state.outputs.iter_mut().find(|output| output.name == *name) else {
            return;
        };
        match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => output.corner = (x, y),
            zxdg_output_v1::Event::LogicalSize { width, height } => {
                output.size = Some((width.max(0) as u32, height.max(0) as u32));
            }
            _ => return,
        }
        state.screens_changed();
    }
}

impl Dispatch<WpFractionalScaleV1, Key> for State {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        key: &Key,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event
            && let Some((own, services, reports)) = state.window(key.0)
        {
            own.rescale(services, reports, scale);
        }
    }
}

impl Dispatch<WlCallback, Key> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        key: &Key,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event
            && let Some((own, ..)) = state.window(key.0)
        {
            own.window.shared().frame = false;
            own.window.is_seen();
            state.shown(key.0);
        }
    }
}

delegate_noop!(State: WlCompositor);
delegate_noop!(State: WlRegion);
delegate_noop!(State: WpViewporter);
delegate_noop!(State: WpViewport);
delegate_noop!(State: WpFractionalScaleManagerV1);
delegate_noop!(State: ZxdgDecorationManagerV1);
delegate_noop!(State: ZxdgOutputManagerV1);

/// Hands the host one thing the compositor said of the window `key`, and then lets the windows do what the host asked of
/// them. Nothing is said of a window that is gone, or going.
fn tell<T: Render>(
    host: &mut Host<T>,
    state: &mut State,
    key: u32,
    report: Report,
) -> Result<(), String> {
    let result = match report {
        // What ends does so for the application, whatever became of the window it was taken from.
        Report::Carry(report) => {
            state.carry_report(host, key, report);
            Ok(())
        }
        _ if !host.turn_to(key) => return Ok(()),
        Report::Event(event) => host.window_event(event),
        Report::Key {
            stroke,
            repeat,
            pressed,
        } => host.window_event(port::Event::Key {
            stroke: stroke.keystroke(repeat),
            pressed,
        }),
        Report::Files(report) => {
            state.files_report(host, report);
            Ok(())
        }
        Report::Satellite(key, event) => host.satellite_event(key, event),
    };
    host.after_event();
    state.carry_out();
    state.answer_drag(host.carry_wanted());
    result
}

fn failed(error: &dyn std::fmt::Display) -> String {
    format!("Wayland: {error}")
}

/// Opens the window `options` describe and runs `app` in it, and in every window it names after that, until the last one
/// closes or the host fails.
pub(super) fn run<T: Render>(mut host: Host<T>) -> Result<(), String> {
    use port::System;
    let connection = xen_wayland_handle::connect().map_err(|e| failed(&e))?;
    let (globals, mut queue): (_, EventQueue<State>) =
        registry_queue_init(&connection).map_err(|e| failed(&e))?;
    let (waker, mut woken) = Waker::new().map_err(|e| failed(&e))?;
    host.mount({
        let waker = waker.clone();
        move || waker.wake()
    });

    // The desktop answers while the window opens.
    let mut settings = portal::Settings::open();
    let mut state = State::new(&connection, &globals, &queue.handle())?;
    let _clipboard = clipboard::open(&connection, &state, waker.clone());
    let first = if host.own.is_window() {
        let decorated = host.decorated();
        let own = &host.own;
        Some(state.open(own.key, &own.options, decorated, true, None)?)
    } else {
        None
    };
    for global in globals.contents().clone_list() {
        state.global(
            globals.registry(),
            global.name,
            &global.interface,
            global.version,
        );
    }
    if first.is_some() {
        // Nothing may be drawn before the compositor has said how it wants the window.
        while !state.windows[0].window.shared().configured {
            queue
                .blocking_dispatch(&mut state)
                .map_err(|e| failed(&e))?;
        }
    }
    // Nor is anything painted before the desktop said what the person chose, or cannot in time.
    suit(settings.first(), &mut host, &mut state)?;
    if let Some(win) = first {
        host.attach(win)?;
        host.sync_window();
        state.carry_out();
    }

    loop {
        state.clipboard_turn();
        while let Some((key, report)) = state.reports.pop_front() {
            host.more = !state.reports.is_empty();
            tell(&mut host, &mut state, key, report)?;
            if host.own.closing && host.sync_windows(Some(&mut state))? {
                return Ok(());
            }
        }
        host.catch_up()?;
        state.carry_out();
        if host.sync_windows(Some(&mut state))? {
            return Ok(());
        }
        // Each window that is due is drawn once before anything else is, so that none waits for another that never
        // rests.
        let mut drew = false;
        // What is attached to a window opened after it. It is drawn first, so that a frame of the two shows both.
        for at in (0..state.windows.len()).rev() {
            let own = &mut state.windows[at];
            // The bar is painted before the content it stands over, and whenever the pointer changed it.
            own.paint_frame(&state.services);
            let Some(owed) = own.window.take_redraw() else {
                continue;
            };
            // Nothing redraws a Wayland surface but its client: a frame is the host's own unless the compositor
            // waits for what it carries.
            let event = if owed {
                port::Event::Redraw
            } else {
                port::Event::Requested
            };
            let key = own.window.key;
            tell(&mut host, &mut state, key, Report::Event(event))?;
            drew = true;
        }
        state.commit_places();
        if drew {
            continue;
        }
        let wait = host.idle()?;
        state.carry_out();
        // The host's turn may itself have asked to draw or to close: a frame that came due after the compositor's last
        // callback has no callback left to wake the loop for it.
        if !state.reports.is_empty() || state.redraw_due() || host.closing() {
            continue;
        }
        // A request to draw that waits for the compositor's callback is answered by that callback's arrival.
        let now = Instant::now();
        let first = state.next_repeat().into_iter().chain(state.files.until());
        let sleep = timeout(wait, first.chain(state.next_late()).min(), now);
        match queue.flush() {
            Ok(()) => {}
            Err(wayland_client::backend::WaylandError::Io(error))
                if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(failed(&error)),
        }
        // Nothing is due and what was drawn is on its way: the time to read what a keyboard needs only once a
        // key is pressed, so that it delays neither the first frame nor the first key.
        if sleep.is_none() {
            state.warm_keyboards();
        }
        // `None`: another reader of this connection, a renderer, already queued events for this loop.
        if let Some(guard) = queue.prepare_read() {
            use rustix::event::{PollFd, PollFlags, Timespec, poll};
            let incoming = state.files.incoming();
            let compositor = guard.connection_fd();
            let sleep = sleep.map(|sleep| Timespec {
                tv_sec: sleep.as_secs() as i64,
                tv_nsec: sleep.subsec_nanos().into(),
            });
            let from = {
                let portal = settings.fd();
                // As many places as there may be: sleeping allocates nothing. A spare one repeats the pipe and asks
                // nothing of it.
                let spare = || PollFd::new(&woken, PollFlags::empty());
                let mut fds = [
                    PollFd::new(&compositor, PollFlags::IN),
                    PollFd::new(&woken, PollFlags::IN),
                    (incoming.as_ref()).map_or_else(spare, |fd| PollFd::new(fd, PollFlags::IN)),
                    (portal.as_ref()).map_or_else(spare, |fd| PollFd::new(fd, PollFlags::IN)),
                ];
                match poll(&mut fds, sleep.as_ref()) {
                    Ok(_) | Err(rustix::io::Errno::INTR) => {}
                    Err(error) => return Err(failed(&error)),
                }
                fds.map(|fd| !fd.revents().is_empty())
            };
            let [from_compositor, from_application, from_files, from_portal] = from;
            if from_compositor {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(error))
                        if error.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(error) => return Err(failed(&error)),
                }
            } else {
                drop(guard);
            }
            if from_application && waker.answered(&mut woken) {
                host.woken();
            }
            let late = |until| until <= Instant::now();
            if from_files || state.files.until().is_some_and(late) {
                state.read_files();
            }
            if from_portal && let Some(taste) = settings.heard() {
                suit(taste, &mut host, &mut state)?;
            }
        }
        if state.windows.iter().any(|own| own.frame.is_some()) {
            // A second press on a bar is counted by the application's own measure of one.
            let gestures = host.app.gestures();
            let twice = (gestures.double_press, gestures.travel());
            for frame in state
                .windows
                .iter_mut()
                .filter_map(|own| own.frame.as_mut())
            {
                frame.caption.twice = twice;
            }
        }
        read_on(&mut queue, &mut state)?;
        state.settle_pointers();
        state.settle_reaches();
        state.repeat_keys(Instant::now());
        state.settle_late(Instant::now());
    }
}

/// Passes on what the person chose in the desktop: to the application, and to the frames this host paints.
fn suit<T: Render>(
    taste: port::Taste,
    host: &mut Host<T>,
    state: &mut State,
) -> Result<(), String> {
    state.services.taste = taste;
    for own in state.windows.iter_mut().filter(|own| own.frame.is_some()) {
        own.lay_out(&state.services);
    }
    host.suit(taste)
}

/// How many parts of what the compositor said are read before anything is drawn. It is read in parts of 4,096 bytes
/// (`xen_wayland_handle::connect`), and so much is some thousand events.
const PARTS: usize = 64;

/// Answers what was read, and whatever else the compositor has said by now. What came in one burst is seen in one
/// frame, and a compositor that has nowhere left to put what it says, as while another program asks this one without
/// end, need not wait for a frame: some end the connection then.
fn read_on(queue: &mut EventQueue<State>, state: &mut State) -> Result<(), String> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    for _ in 0..PARTS {
        queue.dispatch_pending(state).map_err(|e| failed(&e))?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let now = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let more = {
            let compositor = guard.connection_fd();
            let mut waits = [PollFd::new(&compositor, PollFlags::IN)];
            poll(&mut waits, Some(&now)).is_ok_and(|count| count > 0)
        };
        if !more {
            return Ok(());
        }
        match guard.read() {
            Ok(_) => {}
            Err(wayland_client::backend::WaylandError::Io(error))
                if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(failed(&error)),
        }
    }
    queue.dispatch_pending(state).map_err(|e| failed(&e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surface_is_as_many_pixels_as_the_compositor_rounds_it_to() {
        assert_eq!(physical(980, 120), 980);
        // The compositor counts a scale in 120ths: 150 is one and a quarter.
        assert_eq!(physical(980, 150), 1225);
        assert_eq!(
            physical(333, 180),
            500,
            "half a pixel rounds up, as the protocol says"
        );
        assert_eq!(physical(720, 240), 1440);
        assert_eq!(physical(0, 120), 1, "a surface is never empty");
    }
}
