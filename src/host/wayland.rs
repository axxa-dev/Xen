//! The host on Wayland (D-0041).
//!
//! One connection and one window. What the compositor says is turned into [`port::Event`]s and kept in a queue;
//! the loop hands them to the host one at a time, then sleeps on the connection, on the pipe an application wakes
//! it by and on the nearest deadline. At rest it sleeps without a deadline.
//!
//! A frame is paced by the compositor: the host's request to draw is answered when the callback of the previous
//! frame has arrived, so a window nobody sees is not drawn.
//!
//! Nothing redraws a Wayland surface but its client, so every frame is the host's own. One that carries
//! something the compositor waits for (an acknowledgement, a scale, the surface's regions) is reported as owed
//! and always presented; one that only the host asked for and that changes no pixel is not presented at all
//! (D-0039).

use super::{
    Host, Win, port,
    unix::{Waker, timeout},
    xkb,
};
use crate::{Cursor, Rect, Redraw, Render, ResizeEdge, WindowLevel, WindowOptions};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard},
    time::Instant,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalList, GlobalListContents, registry_queue_init},
    protocol::{
        wl_callback::{self, WlCallback},
        wl_compositor::WlCompositor,
        wl_output::{self, WlOutput},
        wl_region::WlRegion,
        wl_registry::{self, WlRegistry},
        wl_seat::WlSeat,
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
        activation::v1::client::{
            xdg_activation_token_v1::{self, XdgActivationTokenV1},
            xdg_activation_v1::XdgActivationV1,
        },
        decoration::zv1::client::{
            zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
            zxdg_toplevel_decoration_v1::{self, Mode, ZxdgToplevelDecorationV1},
        },
        shell::client::{
            xdg_surface::{self, XdgSurface},
            xdg_toplevel::{self, XdgToplevel},
            xdg_wm_base::{self, XdgWmBase},
        },
    },
};
use wgpu::rwh::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle};
use xen_wayland_handle::Surface;

mod cursor;
mod files;
mod frame;
mod satellites;
mod seat;
mod text;

/// Whether this session speaks Wayland: the compositor names its socket, or passed one already open.
pub(super) fn offered() -> bool {
    ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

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
    /// Ask for keyboard focus (`true`) or only for attention.
    Activate(bool),
    Size(u32, u32),
    /// The name a frame this host paints shows.
    Title(String),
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
    /// The compositor has said how it wants the window: nothing may be drawn before.
    configured: bool,
    /// A frame is wanted: by the host, or by what the compositor is owed.
    redraw: bool,
    /// The next frame carries something for the compositor: an acknowledgement, a scale, the surface's regions
    /// and viewport, the window's limits. It is presented even if it changes no pixel (D-0039).
    owed: bool,
    /// A frame was presented and the compositor has not said it is time for the next.
    frame: bool,
    /// The size of the window the compositor shows, nothing before the first frame, and the size of a frame it has
    /// been given and has not said it shows.
    shows: (u32, u32),
    given: Option<(u32, u32)>,
    /// The height of the title bar this host paints above the content.
    bar: u32,
    commands: Vec<Command>,
}

/// A toplevel behind the host's port.
#[derive(Debug)]
struct Native {
    toplevel: XdgToplevel,
    xdg: XdgSurface,
    viewport: Option<WpViewport>,
    fractional: Option<WpFractionalScaleV1>,
    decoration: Option<ZxdgToplevelDecorationV1>,
    queue: QueueHandle<State>,
    shared: Mutex<Shared>,
    /// The windows that stand against this one, where the compositor has what they take.
    satellites: Option<satellites::Satellites>,
    // Last: the role objects above are destroyed before the surface they were given.
    surface: Surface,
}

impl Native {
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
            std::mem::take(&mut shared.owed)
        })
    }

    /// Asks for a frame the compositor is owed: what was just set on the surface, or acknowledged, takes effect
    /// with the next one, so that one is presented even if it changes no pixel.
    fn owe(&self) {
        let mut shared = self.shared();
        shared.redraw = true;
        shared.owed = true;
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        if let Some(satellites) = &self.satellites {
            satellites.close();
        }
        if let Some(decoration) = &self.decoration {
            decoration.destroy();
        }
        if let Some(fractional) = &self.fractional {
            fractional.destroy();
        }
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
        self.toplevel.destroy();
        self.xdg.destroy();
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

/// Physical pixels of a length in logical units, as the compositor rounds them.
fn physical(length: u32, scale: u32) -> u32 {
    ((f64::from(length) * f64::from(scale) / 120.).round() as u32).max(1)
}

impl port::Window for Native {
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
        let mut shared = self.shared();
        if !shared.frame {
            shared.frame = true;
            self.wl().frame(&self.queue, ());
        }
        shared.given = Some(shared.size);
    }

    fn ime(&self, request: port::Ime) {
        self.command(Command::Ime(request));
    }

    fn set_cursor(&self, cursor: Cursor) {
        self.command(Command::Cursor(cursor));
    }

    fn set_title(&self, title: &str) {
        self.toplevel.set_title(title.to_owned());
        self.command(Command::Title(title.to_owned()));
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

    fn set_maximized(&self, maximized: bool) {
        if maximized {
            self.toplevel.set_maximized();
        } else {
            self.toplevel.unset_maximized();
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
        self.toplevel.set_minimized();
    }

    fn set_fullscreen(&self, fullscreen: bool) {
        if fullscreen {
            self.toplevel.set_fullscreen(None);
        } else {
            self.toplevel.unset_fullscreen();
        }
    }

    /// A toplevel cannot be hidden and shown again without losing its place; the request is not carried out.
    fn set_visible(&self, _: bool) {}

    fn focus(&self) {
        self.command(Command::Activate(true));
    }

    fn request_attention(&self) {
        self.command(Command::Activate(false));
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

    fn place_satellites(&self, places: &[port::Place]) {
        if let Some(satellites) = &self.satellites {
            satellites.place(places);
            // What stands against a window about to become smaller is moved before it does.
            self.settle();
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

/// A screen, for a compositor that tells a surface its scale only by the screens it is on.
struct Output {
    name: u32,
    output: WlOutput,
    scale: i32,
    entered: bool,
}

/// What a toplevel configure said, until the surface configure that makes it current.
#[derive(Clone, Copy, Default)]
struct Pending {
    size: Option<(u32, u32)>,
    maximized: bool,
    fullscreen: bool,
    suspended: bool,
    active: bool,
}

/// Everything the connection's events are dispatched on.
struct State {
    queue: QueueHandle<State>,
    window: Arc<Native>,
    reports: VecDeque<Report>,
    compositor: WlCompositor,
    subcompositor: Option<WlSubcompositor>,
    viewporter: Option<WpViewporter>,
    pixel: Option<WpSinglePixelBufferManagerV1>,
    activation: Option<XdgActivationV1>,
    /// The frame this host paints, where the window is to have one and the compositor draws none.
    frame: Option<frame::Frame>,
    /// The window is to have a frame: the application paints no caption of its own.
    decorated: bool,
    resizable: bool,
    title: String,
    /// The least and the greatest content a person may give the window; zero is no limit.
    limits: ((i32, i32), (i32, i32)),
    /// The compositor shows the window as the one a person works in.
    active: bool,
    seats: Vec<seat::Seat>,
    devices: seat::Devices,
    /// The press in progress, by the seat and the serial the compositor knows it by.
    pressed: Option<(WlSeat, u32)>,
    /// The latest thing a person did, likewise.
    input: Option<(WlSeat, u32)>,
    outputs: Vec<Output>,
    pending: Pending,
    /// The size the window takes where the compositor leaves it the choice.
    floating: (u32, u32),
    suspended: bool,
    /// The compositor tells the surface its scale itself; the screens are not consulted.
    told_scale: bool,
    transparent: bool,
    cursors: cursor::Cursors,
    cursor: Cursor,
    /// The caret of the focused field, while the host has text input enabled.
    ime: Option<Rect>,
    files: files::Files,
}

impl State {
    fn new(
        connection: &Connection,
        globals: &GlobalList,
        queue: &QueueHandle<Self>,
        options: &WindowOptions,
        decorated: bool,
    ) -> Result<Self, String> {
        let missing = |what: &str| format!("Wayland: the compositor has no {what}");
        let compositor: WlCompositor = globals
            .bind(queue, 1..=6, ())
            .map_err(|_| missing("wl_compositor"))?;
        let wm: XdgWmBase = globals
            .bind(queue, 1..=6, ())
            .map_err(|_| missing("xdg_wm_base"))?;
        let viewporter: Option<WpViewporter> = globals.bind(queue, 1..=1, ()).ok();
        let scales: Option<WpFractionalScaleManagerV1> = globals.bind(queue, 1..=1, ()).ok();
        let decorations: Option<ZxdgDecorationManagerV1> = globals.bind(queue, 1..=1, ()).ok();

        let surface = Surface::new(compositor.create_surface(queue, ()))
            .ok_or("Wayland: the connection closed")?;
        let xdg = wm.get_xdg_surface(surface.wl(), queue, ());
        let toplevel = xdg.get_toplevel(queue, ());
        toplevel.set_title(options.title.clone());
        if let Some(id) = &options.app_id {
            toplevel.set_app_id(id.clone());
        }
        let size = (
            (options.size.0.round() as u32).max(1),
            (options.size.1.round() as u32).max(1),
        );
        let limit = |size: Option<(f32, f32)>| {
            size.map_or((0, 0), |(width, height)| {
                (width.round() as i32, height.round() as i32)
            })
        };
        let (least, most) = if options.resizable {
            (limit(options.min_size), limit(options.max_size))
        } else {
            let fixed = (size.0 as i32, size.1 as i32);
            (fixed, fixed)
        };
        if options.maximized {
            toplevel.set_maximized();
        }
        // Asked either way: a compositor that frames windows unasked is told when the application paints its own.
        let decoration = decorations.map(|manager| {
            let decoration = manager.get_toplevel_decoration(&toplevel, queue, ());
            decoration.set_mode(if decorated {
                Mode::ServerSide
            } else {
                Mode::ClientSide
            });
            decoration
        });
        // Without the service the compositor frames nothing, and a window that is to have a frame gets this
        // host's from the start.
        let unframed = decorated && decoration.is_none();
        // A fractional scale is presented through a viewport: without both, the scale is a whole number.
        let (fractional, viewport) = match (scales, &viewporter) {
            (Some(scales), Some(viewporter)) => (
                Some(scales.get_fractional_scale(surface.wl(), queue, ())),
                Some(viewporter.get_viewport(surface.wl(), queue, ())),
            ),
            _ => (None, None),
        };
        let satellites = satellites::Satellites::bind(
            globals,
            queue,
            &compositor,
            &wm,
            viewporter.as_ref(),
            viewport.is_some(),
        );
        // The first commit carries no buffer: it asks the compositor how it wants the window.
        surface.wl().commit();

        let window = Arc::new(Native {
            toplevel,
            xdg,
            viewport,
            fractional,
            decoration,
            queue: queue.clone(),
            shared: Mutex::new(Shared {
                size,
                scale: 120,
                maximized: false,
                fullscreen: false,
                configured: false,
                redraw: false,
                owed: false,
                frame: false,
                shows: (0, 0),
                given: None,
                bar: 0,
                commands: Vec::new(),
            }),
            satellites,
            surface,
        });
        let mut state = Self {
            queue: queue.clone(),
            window,
            reports: VecDeque::new(),
            compositor,
            subcompositor: globals.bind(queue, 1..=1, ()).ok(),
            viewporter,
            pixel: globals.bind(queue, 1..=1, ()).ok(),
            activation: globals.bind(queue, 1..=1, ()).ok(),
            frame: None,
            decorated,
            resizable: options.resizable,
            title: options.title.clone(),
            limits: (least, most),
            active: false,
            seats: Vec::new(),
            devices: seat::Devices::bind(globals, queue),
            pressed: None,
            input: None,
            outputs: Vec::new(),
            pending: Pending::default(),
            floating: size,
            suspended: false,
            told_scale: false,
            transparent: options.transparent,
            cursors: cursor::Cursors::new(connection, globals, queue),
            cursor: Cursor::Default,
            ime: None,
            files: files::Files::default(),
        };
        for global in globals.contents().clone_list() {
            state.global(
                globals.registry(),
                global.name,
                &global.interface,
                global.version,
            );
        }
        state.limit();
        state.framed(unframed);
        Ok(state)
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
        let bar = self.bar(false) as i32;
        let with_bar =
            |(width, height): (i32, i32)| (width, if height > 0 { height + bar } else { 0 });
        let (least, most) = (with_bar(self.limits.0), with_bar(self.limits.1));
        self.window.toplevel.set_min_size(least.0, least.1);
        self.window.toplevel.set_max_size(most.0, most.1);
    }

    /// Paints a frame from now on, or stops: `ours` when the compositor leaves the frame to the window.
    fn framed(&mut self, ours: bool) {
        let ours = ours && self.decorated;
        if ours == self.frame.is_some() {
            return;
        }
        self.frame = None;
        if ours && let Some(subcompositor) = &self.subcompositor {
            match frame::Frame::new(
                &self.compositor,
                subcompositor,
                self.viewporter.as_ref(),
                self.pixel.as_ref(),
                &self.queue,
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
            self.lay_out();
            self.window.owe();
        }
    }

    /// Paints the frame's bar where it no longer shows what it should. A bar that cannot be painted is given up:
    /// the window goes on without a frame.
    fn paint_frame(&mut self) {
        if let Some(frame) = &mut self.frame
            && let Err(error) = frame.paint()
        {
            log::warn!("{error}");
            self.framed(false);
        }
    }

    /// Takes a seat or a screen the compositor announces, at the start or later.
    fn global(&mut self, registry: &WlRegistry, name: u32, interface: &str, version: u32) {
        if interface == WlSeat::interface().name {
            let seat = registry.bind(name, version.min(8), &self.queue, name);
            self.seats
                .push(seat::Seat::new(name, seat, &self.devices, &self.queue));
        } else if interface == WlOutput::interface().name && version >= 2 {
            self.outputs.push(Output {
                name,
                output: registry.bind(name, version.min(4), &self.queue, name),
                scale: 1,
                entered: false,
            });
        }
    }

    fn report(&mut self, event: port::Event<'static>) {
        self.reports.push_back(Report::Event(event));
    }

    /// The surface's regions and viewport for its current size, and the frame around it. They take effect with
    /// the next frame.
    fn lay_out(&mut self) {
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
            });
            // What the compositor counts as the window: the content and the bar, without the margins.
            let bar = if fullscreen { 0 } else { frame::BAR as i32 };
            self.window.shared().bar = bar as u32;
            self.window
                .xdg
                .set_window_geometry(0, -bar, width as i32, height as i32 + bar);
        }
        if let Some(viewport) = &self.window.viewport {
            viewport.set_destination(width as i32, height as i32);
        }
        if !self.transparent {
            let region = self.compositor.create_region(&self.queue, ());
            region.add(0, 0, width as i32, height as i32);
            self.window.wl().set_opaque_region(Some(&region));
            region.destroy();
        }
    }

    /// Makes current what the compositor last asked of the toplevel.
    fn configure(&mut self) {
        let asked = self.pending;
        let bar = self.bar(asked.fullscreen);
        // The compositor sizes the window; the content is what the bar leaves of it.
        let size = asked
            .size
            .map(|(width, height)| (width, height.saturating_sub(bar).max(1)))
            .unwrap_or(self.floating);
        self.active = asked.active;
        if !(asked.maximized || asked.fullscreen) {
            self.floating = size;
        }
        let (first, resized) = {
            let mut shared = self.window.shared();
            let known = (!shared.configured, shared.size != size);
            shared.configured = true;
            shared.size = size;
            shared.maximized = asked.maximized;
            shared.fullscreen = asked.fullscreen;
            // The acknowledgement is carried by the next frame, so one is always drawn and presented.
            shared.redraw = true;
            shared.owed = true;
            known
        };
        self.lay_out();
        if resized && !first {
            self.report(port::Event::Reshaped);
        }
        if asked.suspended != self.suspended {
            self.suspended = asked.suspended;
            self.report(port::Event::Occluded(asked.suspended));
        }
    }

    /// Takes a new scale, in 120ths.
    fn rescale(&mut self, scale: u32) {
        let scale = scale.max(1);
        {
            let mut shared = self.window.shared();
            if shared.scale == scale {
                return;
            }
            shared.scale = scale;
            shared.redraw = true;
            shared.owed = true;
        }
        if self.window.fractional.is_none() {
            self.window.wl().set_buffer_scale((scale / 120) as i32);
        }
        if self.frame.is_some() {
            self.lay_out();
        }
        self.report(port::Event::Reshaped);
    }

    /// The whole-number scale of the screens the surface is on, for a compositor that says nothing more direct.
    fn scale_from_outputs(&mut self) {
        if self.told_scale || self.window.fractional.is_some() {
            return;
        }
        let scale = self
            .outputs
            .iter()
            .filter(|output| output.entered)
            .map(|output| output.scale)
            .max();
        if let Some(scale) = scale {
            self.rescale(scale.max(1) as u32 * 120);
        }
    }

    /// Carries out what the host asked of its window during its turn.
    fn carry_out(&mut self) {
        let commands = std::mem::take(&mut self.window.shared().commands);
        for command in commands {
            match command {
                Command::Ime(request) => self.text_input(request),
                Command::Cursor(cursor) => {
                    self.cursor = cursor;
                    self.show_cursor();
                }
                Command::Drag => {
                    if let Some((seat, serial)) = self.press() {
                        self.window.toplevel._move(&seat, serial);
                    }
                }
                Command::Resize(edge) => {
                    if let Some((seat, serial)) = self.press() {
                        self.window
                            .toplevel
                            .resize(&seat, serial, resize_edge(edge));
                    }
                }
                Command::Activate(focus) => self.activate(focus),
                Command::Title(title) => {
                    if let Some(frame) = &mut self.frame {
                        frame.set_title(&title);
                    }
                    self.title = title;
                }
                Command::Size(width, height) => {
                    let size = (width.max(1), height.max(1));
                    let changed = {
                        let mut shared = self.window.shared();
                        // A window the compositor has sized keeps that size.
                        let free = !(shared.maximized || shared.fullscreen);
                        let changed = free && shared.size != size;
                        if changed {
                            shared.size = size;
                            shared.redraw = true;
                            shared.owed = true;
                        }
                        changed
                    };
                    if changed {
                        self.floating = size;
                        self.lay_out();
                        self.report(port::Event::Reshaped);
                    }
                }
            }
        }
    }

    /// Asks the compositor to bring the window forward. It decides; with `focus` it is told which input the
    /// request follows, without which most compositors only mark the window.
    fn activate(&mut self, focus: bool) {
        let Some(activation) = &self.activation else {
            return;
        };
        let token = activation.get_activation_token(&self.queue, ());
        if focus && let Some((seat, serial)) = self.latest() {
            token.set_serial(serial, &seat);
        }
        token.set_surface(self.window.wl());
        token.commit();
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
                    state.outputs.remove(at).output.release();
                    state.scale_from_outputs();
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

impl Dispatch<XdgSurface, ()> for State {
    fn event(
        state: &mut Self,
        xdg: &XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            state.configure();
        }
    }
}

impl Dispatch<XdgToplevel, ()> for State {
    fn event(
        state: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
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
                state.pending = Pending {
                    // Zero leaves the choice to the window.
                    size: (width > 0 && height > 0).then_some((width as u32, height as u32)),
                    maximized: has(xdg_toplevel::State::Maximized),
                    fullscreen: has(xdg_toplevel::State::Fullscreen),
                    suspended: has(xdg_toplevel::State::Suspended),
                    active: has(xdg_toplevel::State::Activated),
                };
            }
            xdg_toplevel::Event::Close => state.report(port::Event::Close),
            _ => {}
        }
    }
}

impl Dispatch<ZxdgToplevelDecorationV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // The compositor's answer: it frames the window, or leaves that to the window.
        if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = event {
            state.framed(mode == WEnum::Value(Mode::ClientSide));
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
        if surface != state.window.wl() {
            return;
        }
        let entered = matches!(event, wl_surface::Event::Enter { .. });
        match event {
            wl_surface::Event::Enter { output } | wl_surface::Event::Leave { output } => {
                if let Some(known) = state
                    .outputs
                    .iter_mut()
                    .find(|known| known.output == output)
                {
                    known.entered = entered;
                }
                state.scale_from_outputs();
            }
            wl_surface::Event::PreferredBufferScale { factor } => {
                state.told_scale = true;
                if state.window.fractional.is_none() {
                    state.rescale(factor.max(1) as u32 * 120);
                }
            }
            _ => {}
        }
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
            wl_output::Event::Done => state.scale_from_outputs(),
            _ => {}
        }
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.rescale(scale);
        }
    }
}

impl Dispatch<WlCallback, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            let grown = {
                let mut shared = state.window.shared();
                shared.frame = false;
                let shows = shared.given.take().unwrap_or(shared.shows);
                std::mem::replace(&mut shared.shows, shows) != shows
            };
            // What stands against a window that became larger is moved now that the compositor shows it.
            if grown {
                state.window.settle();
            }
        }
    }
}

impl Dispatch<XdgActivationTokenV1, ()> for State {
    fn event(
        state: &mut Self,
        token: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token: granted } = event {
            if let Some(activation) = &state.activation {
                activation.activate(granted, state.window.wl());
            }
            token.destroy();
        }
    }
}

delegate_noop!(State: WlCompositor);
delegate_noop!(State: WlRegion);
delegate_noop!(State: WpViewporter);
delegate_noop!(State: WpViewport);
delegate_noop!(State: WpFractionalScaleManagerV1);
delegate_noop!(State: ZxdgDecorationManagerV1);
delegate_noop!(State: XdgActivationV1);

/// Hands the host one thing the compositor said, and then lets the window do what the host asked of it.
fn tell<T: Render>(host: &mut Host<T>, state: &mut State, report: Report) -> Result<(), String> {
    let result = match report {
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
    result
}

/// Opens the window `options` describe and runs `app` in it until the window closes or the host fails.
pub(super) fn run<T: Render + 'static>(options: WindowOptions, app: T) -> Result<(), String> {
    let failed = |error: &dyn std::fmt::Display| format!("Wayland: {error}");
    let connection = Connection::connect_to_env().map_err(|e| failed(&e))?;
    let (globals, mut queue): (_, EventQueue<State>) =
        registry_queue_init(&connection).map_err(|e| failed(&e))?;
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
    let mut state = State::new(
        &connection,
        &globals,
        &queue.handle(),
        &host.options,
        decorated,
    )?;
    // Nothing may be drawn before the compositor has said how it wants the window.
    while !state.window.shared().configured {
        queue
            .blocking_dispatch(&mut state)
            .map_err(|e| failed(&e))?;
    }
    let win: Win = state.window.clone();
    host.attach(win)?;
    host.sync_window();
    state.carry_out();

    loop {
        while let Some(report) = state.reports.pop_front() {
            tell(&mut host, &mut state, report)?;
            if host.closing {
                return Ok(());
            }
        }
        // The bar is painted before the content it stands over, and whenever the pointer changed it.
        state.paint_frame();
        if let Some(owed) = state.window.take_redraw() {
            // Nothing redraws a Wayland surface but its client: a frame is the host's own unless the compositor
            // waits for what it carries.
            let event = if owed {
                port::Event::Redraw
            } else {
                port::Event::Requested
            };
            tell(&mut host, &mut state, Report::Event(event))?;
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
        // The host's turn may itself have asked to draw: a frame that came due after the compositor's last
        // callback has no callback left to wake the loop for it.
        if !state.reports.is_empty() || state.window.redraw_due() {
            continue;
        }
        // A request to draw that waits for the compositor's callback is answered by that callback's arrival.
        let now = Instant::now();
        let sleep = timeout(wait, state.next_repeat(), now);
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
            let (from_compositor, from_application, from_files) = {
                // Three places and a count: sleeping allocates nothing. The spare place repeats the pipe and
                // asks nothing of it.
                let mut fds = [
                    PollFd::new(&compositor, PollFlags::IN),
                    PollFd::new(&woken, PollFlags::IN),
                    match &incoming {
                        Some(incoming) => PollFd::new(incoming, PollFlags::IN),
                        None => PollFd::new(&woken, PollFlags::empty()),
                    },
                ];
                let count = if incoming.is_some() { 3 } else { 2 };
                match poll(&mut fds[..count], sleep.as_ref()) {
                    Ok(_) | Err(rustix::io::Errno::INTR) => {}
                    Err(error) => return Err(failed(&error)),
                }
                let ready = |fd: &PollFd<'_>| !fd.revents().is_empty();
                (ready(&fds[0]), ready(&fds[1]), count == 3 && ready(&fds[2]))
            };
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
            if from_application {
                waker.answered(&mut woken);
                host.request_redraw();
            }
            if from_files {
                state.read_files();
            }
        }
        if let Some(frame) = &mut state.frame {
            // A second press on the bar is counted by the application's own measure of one.
            let gestures = host.app.gestures();
            frame.caption.twice = (gestures.double_press, gestures.travel());
        }
        queue.dispatch_pending(&mut state).map_err(|e| failed(&e))?;
        state.settle_pointers();
        state.repeat_keys(Instant::now());
    }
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
