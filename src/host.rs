use crate::input::{Command, Input as InputState, Point, PointerKind, pointer};
#[cfg(not(target_os = "android"))]
use crate::input::{logical_key, wheel};
use crate::{
    gpu::{Device, Gpu},
    *,
};
use std::{sync::Arc, time::Instant};

#[cfg(target_os = "android")]
mod android;
#[cfg(test)]
mod android_tests;
#[cfg(target_os = "macos")]
mod appkit;
#[cfg(any(target_os = "macos", all(test, not(target_os = "android"))))]
mod appkit_keys;
mod buttons;
#[cfg(not(target_os = "android"))]
mod carry;
#[cfg(not(target_os = "android"))]
pub(super) mod headless;
#[cfg(not(target_os = "android"))]
mod outlets;
#[cfg(not(target_os = "android"))]
mod port;
#[cfg(not(target_os = "android"))]
mod satellites;
mod sense;
#[cfg(not(target_os = "android"))]
mod stroke;
#[cfg(test)]
mod tests;
#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
mod unix;
#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
mod wayland;
#[cfg(windows)]
mod win32;
#[cfg(any(windows, all(test, not(target_os = "android"))))]
mod win32_keys;
#[cfg(not(target_os = "android"))]
mod windows;
#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
mod x11;
#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
mod xkb;
#[cfg(target_os = "android")]
pub(crate) type Win = Arc<android::Window>;
#[cfg(not(target_os = "android"))]
pub(crate) type Win = Arc<dyn port::Window>;

/// The display of a system on which every process has the same one.
#[cfg(any(windows, target_os = "macos", target_os = "android"))]
#[derive(Debug)]
pub(crate) struct OnlyDisplay;

#[cfg(any(windows, target_os = "macos", target_os = "android"))]
impl wgpu::rwh::HasDisplayHandle for OnlyDisplay {
    fn display_handle(&self) -> Result<wgpu::rwh::DisplayHandle<'_>, wgpu::rwh::HandleError> {
        #[cfg(windows)]
        let handle = wgpu::rwh::DisplayHandle::windows();
        #[cfg(target_os = "macos")]
        let handle = wgpu::rwh::DisplayHandle::appkit();
        #[cfg(target_os = "android")]
        let handle = wgpu::rwh::DisplayHandle::android();
        Ok(handle)
    }
}

#[cfg(any(test, target_os = "android"))]
fn android_ime<T, E: std::fmt::Display>(
    requested: bool,
    build: impl FnOnce() -> Result<T, E>,
) -> Result<Option<T>, String> {
    requested
        .then(build)
        .transpose()
        .map_err(|error| format!("Android text input bridge: {error}"))
}

#[cfg(any(test, target_os = "android"))]
enum AndroidEditor<'a> {
    Active(&'a Editor),
    Pending,
    Hide,
}

#[cfg(any(test, target_os = "android"))]
fn android_editor<'a, T: Render>(app: &'a mut T, scene: &Scene<T::Action>) -> AndroidEditor<'a> {
    match app.editor() {
        Some((_, editor)) => AndroidEditor::Active(editor),
        // Blur happens on Down, activation on Up. Hiding on an intervening
        // feedback frame lets the old IME hide dismiss the replacement field.
        None if scene.feedback.pressed.is_some() => AndroidEditor::Pending,
        None => AndroidEditor::Hide,
    }
}

enum Interaction<A> {
    Press(PointerKind, Point),
    Move(PointerKind, Point),
    Release(PointerKind, Point),
    Leave(PointerKind, Option<Point>),
    #[cfg(any(test, target_os = "android"))]
    AndroidWheel(Point, Point),
    Command(Command<A>),
}

// Only a consumed key has an effect. Android must acknowledge it before
// dispatching an input event, executing a command or presenting a frame.
enum KeyEffect<A> {
    Redraw,
    Input(A, Input),
    Command(Command<A>),
}

/// What a window owes after an event whose frame was put off.
#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum PutOff {
    Nothing,
    /// The frame.
    Frame,
    /// The frame, and the targets the next event looks for: the scene is older than what the application is.
    Targets,
}

#[derive(PartialEq, Eq)]
enum PendingScroll {
    None,
    Drag,
    #[cfg(not(target_os = "android"))]
    Wheel,
}

enum Surface {
    #[cfg(target_os = "android")]
    AndroidCpu(crate::android_cpu::AndroidCpu),
    #[cfg(not(target_os = "android"))]
    /// The last field is whether the buffer's top byte is an alpha the platform composites.
    Cpu(
        softbuffer::Surface<Arc<dyn port::Display>, Win>,
        crate::damage::History,
        bool,
    ),
    Gpu(Box<Gpu>),
    /// None: an outlet is given the scene.
    #[cfg(not(target_os = "android"))]
    Outlet,
}
/// What a redraw notification tells of where it came from (D-0039). A frame that changed no pixel keeps the
/// previous presentation only where the host can tell its own request from the system's need.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Provenance {
    /// A notification may be the system's or the answer to the host's own request, and nothing says which: every
    /// frame is presented (a Linux window that is neither X11 nor Wayland).
    #[default]
    Mixed,
    /// The host is told which frames the system needs, apart from the ones it asked for itself: Wayland reports
    /// the first as [`port::Event::Redraw`] and the second as [`port::Event::Requested`], and Android's loop
    /// says [`Repaint::owed`] for each event of the activity that needs the surface painted.
    #[cfg_attr(
        any(target_os = "windows", target_os = "macos"),
        allow(
            dead_code,
            reason = "these hosts are not told where a redraw came from"
        )
    )]
    Told,
    /// The host draws the frames an application asks for itself, apart from the system's notifications, so every
    /// notification is the system's (X11, Windows, macOS).
    #[cfg_attr(
        target_os = "android",
        allow(dead_code, reason = "Android's loop draws every frame itself")
    )]
    Local,
}

/// A prepared frame is compared with the previous *preparation*. It is safe to reuse it
/// only while that preparation still represents this window's last successful presentation.
#[derive(Default)]
struct Repaint {
    source: Provenance,
    pending: std::cell::Cell<bool>,
    always: bool,
    presented: Option<(u32, u32, f32)>,
}

impl Repaint {
    #[cfg(not(target_os = "android"))]
    fn window_event(&mut self, event: &port::Event) {
        // Never infer provenance from an outstanding application request. A system may fold
        // Expose and the answer to request_redraw into the very same notification.
        match event {
            port::Event::Redraw if self.source != Provenance::Mixed => self.presented = None,
            port::Event::Reshaped | port::Event::Occluded(_) => self.presented = None,
            _ => {}
        }
    }

    /// The system needs the surface painted, whatever the next frame changes.
    #[cfg(any(target_os = "android", test))]
    fn owed(&mut self) {
        self.presented = None;
    }

    fn present(
        &mut self,
        viewport: (u32, u32, f32),
        damage: crate::damage::Regions,
        submit: impl FnOnce(bool) -> Result<bool, String>,
    ) -> Result<(), String> {
        let full = self.presented != Some(viewport);
        if self.source != Provenance::Mixed && !self.always && !full && damage.is_empty() {
            return Ok(());
        }
        // A timeout, occlusion, fallback or failed acquisition must not bless these pixels.
        self.presented = None;
        if submit(full)? {
            self.presented = Some(viewport);
        }
        Ok(())
    }
}

struct Capture<A> {
    owner: PointerKind,
    target: A,
    drag: Drag,
}

#[cfg(not(target_os = "android"))]
struct Manual {
    now: Instant,
    /// Whether the application woke the host since the last frame.
    woken: Arc<std::sync::atomic::AtomicBool>,
}

/// What a window has of its own. The host works for one window at a time, the window at hand.
struct Own<A> {
    /// The platform's name for it. A name is never given to another window.
    #[cfg(not(target_os = "android"))]
    key: u32,
    /// The application's name for it; `None` is the window of the run (D-0050).
    #[cfg(not(target_os = "android"))]
    id: Option<A>,
    /// Whether a person sees it. One that is only made ready is composed and not presented.
    #[cfg(not(target_os = "android"))]
    seen: bool,
    #[cfg(not(target_os = "android"))]
    options: WindowOptions,
    #[cfg(not(target_os = "android"))]
    caption_press: Option<(Instant, Point)>,
    /// The pointer shape last given to the window.
    #[cfg(not(target_os = "android"))]
    cursor: Cursor,
    /// Whether the platform reported the window fully covered.
    #[cfg(not(target_os = "android"))]
    occluded: bool,
    /// Whether the person or the application asked for the window to close. The platform loop ends on it.
    #[cfg(not(target_os = "android"))]
    closing: bool,
    /// Whether the application accepted the last point files were held over.
    #[cfg(not(target_os = "android"))]
    files_wanted: bool,
    /// What the application was last told about the window.
    window: Option<WindowState>,
    senses: sense::Senses<A>,
    /// How a GPU renderer's frames reach the screen, on every platform.
    presentation: crate::Presentation,
    repaint: Repaint,
    active: Option<(Win, Surface)>,
    focused: Option<bool>,
    scene: Scene<A>,
    raster: Raster,
    input: InputState<A>,
    captured: Option<Capture<A>>,
    buttons: buttons::Buttons<A>,
    pending_scroll: PendingScroll,
    #[cfg(not(target_os = "android"))]
    ime_area: Option<Rect>,
    /// System scale of the frame being composed, for [`Scene::system_scale`].
    dpi: f32,
    due: Option<Instant>,
    /// An event asked for a frame and more events were waiting behind it: the frame is drawn after the last of them.
    #[cfg(not(target_os = "android"))]
    put_off: PutOff,
    /// The satellites of the window's last frame (D-0044), and where the window was last told they stand.
    #[cfg(not(target_os = "android"))]
    satellites: Vec<satellites::Satellite<A>>,
    #[cfg(not(target_os = "android"))]
    places: Vec<port::Place>,
    /// The name the next new satellite is given for the platform's side.
    #[cfg(not(target_os = "android"))]
    next_satellite: u32,
    /// The satellite whose scene and input stand in for the window's, with its bounds.
    #[cfg(not(target_os = "android"))]
    beside: Option<(A, Rect)>,
    /// The satellite the mouse or the pen is over: the pointer has the shape asked for there.
    #[cfg(not(target_os = "android"))]
    over: Option<u32>,
    /// What shows the window, if it is not the desktop (D-0052).
    #[cfg(not(target_os = "android"))]
    outlet: Option<outlets::Through<A>>,
}

impl<A: Copy + Eq> Own<A> {
    fn new(options: WindowOptions) -> Self {
        let presentation = options.presentation;
        let repaint = Repaint {
            always: options.present_unchanged,
            ..Default::default()
        };
        // On Android the system sizes the one surface, and takes the Activity label from the manifest.
        #[cfg(target_os = "android")]
        drop(options);
        Self {
            #[cfg(not(target_os = "android"))]
            key: 0,
            #[cfg(not(target_os = "android"))]
            id: None,
            #[cfg(not(target_os = "android"))]
            seen: true,
            #[cfg(not(target_os = "android"))]
            options,
            #[cfg(not(target_os = "android"))]
            caption_press: None,
            #[cfg(not(target_os = "android"))]
            cursor: Cursor::Default,
            #[cfg(not(target_os = "android"))]
            occluded: false,
            #[cfg(not(target_os = "android"))]
            closing: false,
            #[cfg(not(target_os = "android"))]
            files_wanted: false,
            window: None,
            senses: Default::default(),
            presentation,
            repaint,
            active: None,
            focused: None,
            scene: Scene::default(),
            raster: Raster::new(),
            input: InputState::default(),
            captured: None,
            buttons: Default::default(),
            pending_scroll: PendingScroll::None,
            #[cfg(not(target_os = "android"))]
            ime_area: None,
            dpi: 1.,
            due: None,
            #[cfg(not(target_os = "android"))]
            put_off: PutOff::Nothing,
            #[cfg(not(target_os = "android"))]
            satellites: Vec::new(),
            #[cfg(not(target_os = "android"))]
            places: Vec::new(),
            #[cfg(not(target_os = "android"))]
            next_satellite: 0,
            #[cfg(not(target_os = "android"))]
            beside: None,
            #[cfg(not(target_os = "android"))]
            over: None,
            #[cfg(not(target_os = "android"))]
            outlet: None,
        }
    }
}

impl<A> Own<A> {
    /// Asks for a frame of this window. `manual` is a host whose frames are composed on demand.
    fn request_redraw(&self, manual: bool) {
        if manual {
            self.repaint.pending.set(true);
        } else if let Some((win, _)) = &self.active {
            if self.repaint.source == Provenance::Local {
                self.repaint.pending.set(true);
            } else {
                win.request_redraw();
            }
        }
    }
}

struct Host<T: Render> {
    app: T,
    origin: Instant,
    #[cfg(not(target_os = "android"))]
    manual: Option<Manual>,
    plan: renderer::Plan,
    /// The graphics device every window draws on: the first one opens it.
    device: Option<Device>,
    /// When a device that had worked was last replaced by another of the same renderer.
    renewed: Option<Instant>,
    /// What every window shows the software renderer's pixels through.
    #[cfg(not(target_os = "android"))]
    canvas: Option<softbuffer::Context<Arc<dyn port::Display>>>,
    #[cfg(target_os = "android")]
    ime: Option<xen_android_ime::Ime>,
    /// The window at hand.
    own: Box<Own<T::Action>>,
    /// The free windows that are not at hand (D-0050), or the first window while one of them is.
    #[cfg(not(target_os = "android"))]
    #[allow(
        clippy::vec_box,
        reason = "one of them and the window at hand exchange their boxes at every turn"
    )]
    others: Vec<Box<Own<T::Action>>>,
    /// What the application named last; kept for its memory.
    #[cfg(not(target_os = "android"))]
    named: std::cell::Cell<Vec<window::Named<T::Action>>>,
    /// The free windows that closed while the application still names them.
    #[cfg(not(target_os = "android"))]
    dismissed: Vec<T::Action>,
    #[cfg(not(target_os = "android"))]
    next_key: u32,
    /// Whether the platform opens free windows.
    #[cfg(not(target_os = "android"))]
    opens: bool,
    /// What the application carries over its windows (D-0051).
    #[cfg(not(target_os = "android"))]
    carrying: Option<carry::Carrying<T::Action>>,
    /// More that the platform heard waits behind the event the host is told of.
    #[cfg(not(target_os = "android"))]
    more: bool,
    /// Whether the application asked for a frame from outside of its hooks since the host last looked.
    #[cfg(not(target_os = "android"))]
    asked: Arc<std::sync::atomic::AtomicBool>,
    /// What ends the platform's sleep, for whom the host gave it to; and what keeps it, and what the application asks
    /// by, for as long as the host lives.
    #[cfg(not(target_os = "android"))]
    wake: std::sync::Weak<dyn Fn() + Send + Sync>,
    #[cfg(not(target_os = "android"))]
    wakers: Option<[Arc<dyn Fn() + Send + Sync>; 2]>,
}
impl<T: Render> Host<T> {
    fn new(options: WindowOptions, app: T) -> Self {
        let preference = options.renderer;
        let own = Box::new(Own::new(options));
        Self {
            app,
            origin: own.scene.now(),
            #[cfg(not(target_os = "android"))]
            manual: None,
            plan: renderer::Plan::new(preference),
            device: None,
            renewed: None,
            #[cfg(not(target_os = "android"))]
            canvas: None,
            #[cfg(target_os = "android")]
            ime: None,
            own,
            #[cfg(not(target_os = "android"))]
            others: Vec::new(),
            #[cfg(not(target_os = "android"))]
            named: Default::default(),
            #[cfg(not(target_os = "android"))]
            dismissed: Vec::new(),
            #[cfg(not(target_os = "android"))]
            next_key: 1,
            #[cfg(not(target_os = "android"))]
            opens: false,
            #[cfg(not(target_os = "android"))]
            carrying: None,
            #[cfg(not(target_os = "android"))]
            more: false,
            #[cfg(not(target_os = "android"))]
            asked: Default::default(),
            #[cfg(not(target_os = "android"))]
            wake: std::sync::Weak::<fn()>::new(),
            #[cfg(not(target_os = "android"))]
            wakers: None,
        }
    }

    /// Tells the application that it runs. `wake` ends the platform's sleep, from any thread; it is called no more once
    /// the host is gone.
    #[cfg(not(target_os = "android"))]
    fn mount(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let (asked, end_sleep) = (self.asked.clone(), wake.clone());
        let ask: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            asked.store(true, std::sync::atomic::Ordering::Release);
            end_sleep();
        });
        let redraw = Redraw(Arc::downgrade(&ask));
        self.wake = Arc::downgrade(&wake);
        self.wakers = Some([wake, ask]);
        self.app.mounted(redraw);
    }

    /// Whether the scene at hand is the window's, and not a satellite's that stands in for it.
    fn in_window(&self) -> bool {
        #[cfg(not(target_os = "android"))]
        if self.own.beside.is_some() {
            return false;
        }
        true
    }

    /// The editor of the scene at hand: an editor belongs to the window, so a satellite has none.
    fn scene_editor(&mut self) -> Option<(T::Action, &mut Editor)> {
        if self.in_window() {
            self.app.editor()
        } else {
            None
        }
    }

    /// Has the application compose the scene at hand: the window's, or the one of the satellite that stands in.
    fn render_scene(&mut self, bounds: Rect) -> Option<Duration> {
        #[cfg(not(target_os = "android"))]
        if let Some((id, _)) = self.own.beside {
            return self.app.render_satellite(id, &mut self.own.scene, bounds);
        }
        self.app.render(&mut self.own.scene, bounds)
    }

    /// Gives the window at hand its place on the screen, and tells the application which renderer draws there.
    fn attach(&mut self, win: Win) -> Result<(), String> {
        self.surface(win)?;
        self.renderer_settled();
        Ok(())
    }

    /// Gives every window a surface of the renderer the plan has now: they share it, so they change it together.
    fn reattach(&mut self) -> Result<(), String> {
        self.device = None;
        self.renew()?;
        #[cfg(not(target_os = "android"))]
        self.renew_others()?;
        self.renderer_settled();
        Ok(())
    }

    /// A new surface for the window at hand, if it has one. Returns whether the renderer had to change for it.
    fn renew(&mut self) -> Result<bool, String> {
        let win = match &self.own.active {
            #[cfg(not(target_os = "android"))]
            Some((_, Surface::Outlet)) => return Ok(false),
            Some((win, _)) => win.clone(),
            None => return Ok(false),
        };
        self.detach();
        self.surface(win)
    }

    fn renderer_settled(&mut self) {
        log::info!(
            "renderer {:?} (preference {:?}, CPU adapter {}, failed {:?})",
            self.plan.status.active,
            self.plan.preference,
            self.plan.status.software_adapter,
            self.plan.status.failures
        );
        self.app.renderer_changed(self.plan.status.clone());
    }

    /// Draws the window at hand on the device of the run, which is opened if there is none for `backend`.
    fn on_device(&mut self, win: &Win, backend: Backend) -> Result<Gpu, (RendererFailure, String)> {
        self.device.take_if(|device| device.backend() != backend);
        let (device, surface) = match &mut self.device {
            Some(device) => {
                let surface = device.surface(win)?;
                (device, surface)
            }
            none => {
                let hardware_only = self.plan.preference == Renderer::Auto;
                let (device, surface) = Device::open(win, backend, hardware_only)?;
                (none.insert(device), surface)
            }
        };
        #[cfg(not(target_os = "android"))]
        let clear = self.own.options.transparent;
        // Android's surface is opaque whatever the swapchain offers.
        #[cfg(target_os = "android")]
        let clear = false;
        let presentation = self.own.presentation;
        let gpu = Gpu::new(device, win.clone(), surface, clear, presentation)?;
        self.plan.status.software_adapter = device.software_adapter;
        Ok(gpu)
    }

    /// Gives the window at hand a surface of the renderer in use, or of the first after it that can be had. Returns
    /// whether it had to be another.
    fn surface(&mut self, win: Win) -> Result<bool, String> {
        #[cfg(target_os = "linux")]
        {
            use wgpu::rwh::{HasWindowHandle, RawWindowHandle as Raw};
            self.own.repaint.source = match win.window_handle().map(|handle| handle.as_raw()) {
                Ok(Raw::Xlib(_) | Raw::Xcb(_)) => Provenance::Local,
                Ok(Raw::Wayland(_)) => Provenance::Told,
                _ => Provenance::Mixed,
            };
        }
        // A paint Windows or macOS asks for is never the answer to the host's request: the host asks for none.
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            self.own.repaint.source = Provenance::Local;
        }
        #[cfg(target_os = "android")]
        {
            self.own.repaint.source = Provenance::Told;
        }
        self.own.repaint.presented = None;
        let mut moved = false;
        let surface = loop {
            match self.plan.status.active {
                #[cfg(target_os = "android")]
                Backend::Software => break Surface::AndroidCpu(Default::default()),
                #[cfg(not(target_os = "android"))]
                Backend::Software => {
                    self.device = None;
                    // An X11 window opened transparent has an alpha visual, and the buffer's top byte is its
                    // alpha. Wayland's shared-memory buffer has no alpha here.
                    use wgpu::rwh::{HasWindowHandle, RawWindowHandle as Raw};
                    let alpha = self.own.options.transparent
                        && win.window_handle().is_ok_and(|handle| {
                            matches!(handle.as_raw(), Raw::Xlib(_) | Raw::Xcb(_))
                        });
                    let canvas = match &mut self.canvas {
                        Some(canvas) => canvas,
                        none => none.insert(
                            softbuffer::Context::new(win.display()).map_err(|e| e.to_string())?,
                        ),
                    };
                    break Surface::Cpu(
                        softbuffer::Surface::new(canvas, win.clone()).map_err(|e| e.to_string())?,
                        Default::default(),
                        alpha,
                    );
                }
                b => match self.on_device(&win, b) {
                    Ok(gpu) => break Surface::Gpu(Box::new(gpu)),
                    Err((reason, error)) => {
                        log::warn!("{b:?} renderer unavailable ({reason:?}): {error}");
                        if !self.plan.advance(reason) {
                            return Err(error);
                        }
                        moved = true;
                    }
                },
            }
        };
        win.request_redraw();
        self.own.active = Some((win, surface));
        Ok(moved)
    }

    fn pointer_owner(&self) -> Option<PointerKind> {
        self.own
            .captured
            .as_ref()
            .map(|c| c.owner)
            .or_else(|| self.own.buttons.owner())
            .or_else(|| self.own.input.owner())
    }

    fn cancel_capture(&mut self) -> bool {
        let Some(mut capture) = self.own.captured.take() else {
            return false;
        };
        capture.drag.phase = DragPhase::Cancel;
        self.app.event(capture.target, Event::Drag(capture.drag))
    }

    // One source of frame time, gesture timestamps and scheduling deadlines.
    fn now(&self) -> Instant {
        #[cfg(not(target_os = "android"))]
        if let Some(manual) = &self.manual {
            return manual.now;
        }
        Instant::now()
    }

    fn request_redraw(&self) {
        #[cfg(not(target_os = "android"))]
        let manual = self.manual.is_some();
        #[cfg(target_os = "android")]
        let manual = false;
        self.own.request_redraw(manual);
    }

    fn blur(&mut self, target: T::Action) {
        self.app.event(target, Event::Input(Input::Blur));
        self.request_redraw();
    }

    fn window_focus(&mut self, focused: bool) {
        // The first notification can be a loss. Surface and input resets
        // are not themselves focus transitions.
        if self.own.focused == Some(focused) {
            return;
        }
        self.own.focused = Some(focused);
        if !focused && let Some((target, _)) = self.app.editor() {
            self.blur(target);
        }
        if self.app.focus_changed(focused) {
            self.request_redraw();
        }
    }

    fn focus_lost(&mut self) {
        // Report blur and focus before cancelling any active drag.
        self.window_focus(false);
        #[cfg(target_os = "android")]
        self.android_modifiers(Modifiers::default());
        self.reset_input();
    }

    #[cfg(not(target_os = "android"))]
    fn focus(&mut self, focused: bool) {
        if focused {
            // Whoever is at an outlet has a keyboard of their own.
            if self.own.outlet.is_none() {
                self.take_focus_from_others();
            }
            self.window_focus(true);
        } else {
            self.focus_lost();
            self.refresh_feedback();
        }
    }

    fn reset_input(&mut self) {
        #[cfg(not(target_os = "android"))]
        self.release_satellites();
        let redraw = self.cancel_capture() || self.own.pending_scroll != PendingScroll::None;
        let redraw = self.cancel_senses() || redraw;
        let redraw = self.cancel_buttons() || redraw;
        if let Some((_, editor)) = self.app.editor() {
            editor.release_pointer();
        }
        // A resize does not release held keys. Android has no separate
        // modifier event to restore them after the gesture reset.
        #[cfg(target_os = "android")]
        let modifiers = self.own.input.modifiers;
        self.own.input = InputState::default();
        #[cfg(target_os = "android")]
        {
            self.own.input.modifiers = modifiers;
        }
        self.own.pending_scroll = PendingScroll::None;
        #[cfg(not(target_os = "android"))]
        {
            self.own.caption_press = None;
        }
        if redraw {
            self.request_redraw();
        }
    }

    /// Tells the application what its window became, once per change.
    fn report_window(&mut self, state: WindowState) {
        #[cfg(not(target_os = "android"))]
        {
            self.opens |= state.windows;
        }
        if self.own.window != Some(state) {
            self.own.window = Some(state);
            if self.app.window_changed(&state) {
                self.request_redraw();
            }
        }
    }
    fn reconcile_targets(&mut self) -> bool {
        // Whoever is at an outlet sees the frame later, and may still end a press in the one before.
        #[cfg(not(target_os = "android"))]
        let seen = self.own.outlet.is_none();
        #[cfg(target_os = "android")]
        let seen = true;
        self.own.input.reconcile(&self.own.scene, seen);
        let redraw = self.reconcile_buttons();
        let gone = self
            .own
            .captured
            .as_ref()
            .is_some_and(|c| !self.own.scene.has_target(c.target));
        gone && self.cancel_capture() || redraw
    }

    fn detach(&mut self) {
        self.own.repaint.presented = None;
        self.own.repaint.pending.set(false);
        self.own.active = None;
        // Its one window comes and goes with the activity, and takes the device along.
        #[cfg(target_os = "android")]
        {
            self.device = None;
        }
        #[cfg(not(target_os = "android"))]
        {
            self.own.ime_area = None;
        }
        self.reset_input();
        self.own.due = None;
    }
    fn compose(&mut self) -> Option<(u32, u32, f32, timing::Frame)> {
        let (win, _) = self.own.active.as_ref()?;
        #[cfg(target_os = "android")]
        win.clear_redraw();
        self.own.due = None;
        let (w, h) = win.surface_size();
        if w == 0 || h == 0 {
            self.own.repaint.presented = None;
            return None;
        }
        let dpi = win.scale_factor() as f32;
        let content = Rect::new(0., 0., w as f32, h as f32);
        #[cfg(target_os = "android")]
        let content = win.content(content);
        // Android has no window events of its own: the surface the frame is composed for is the window.
        #[cfg(target_os = "android")]
        {
            let mut state = WindowState::new((content.w / dpi, content.h / dpi), dpi);
            state.maximized = true;
            state.fullscreen = true;
            state.focused = self.own.focused.unwrap_or(false);
            self.report_window(state);
        }
        let now = self.now();
        let mut clock = timing::Frame::start(now);
        let (scale, corrective) = self.compose_content(content, dpi, now);
        #[cfg(not(target_os = "android"))]
        if self.own.put_off == PutOff::Targets {
            self.own.put_off = PutOff::Frame;
        }
        if corrective {
            self.request_redraw();
        }
        clock.lap();
        Some((w, h, scale, clock))
    }

    fn compose_content(&mut self, content: Rect, dpi: f32, now: Instant) -> (f32, bool) {
        let zoom = self.app.ui_scale(content.w / dpi, content.h / dpi);
        let zoom = if zoom.is_finite() {
            zoom.clamp(0.25, 4.)
        } else {
            1.
        };
        let scale = dpi * zoom;
        self.own.dpi = dpi;
        let bounds = Rect::new(
            content.x / scale,
            content.y / scale,
            content.w / scale,
            content.h / scale,
        );
        (scale, self.compose_scene(bounds, zoom, now))
    }

    /// Compose one frame without a window. Returns whether the completed map
    /// no longer matches the feedback this frame was painted with, so one
    /// corrective frame is due.
    fn compose_scene(&mut self, bounds: Rect, zoom: f32, now: Instant) -> bool {
        let feedback = self.own.input.feedback(&self.own.scene);
        #[cfg(not(target_os = "android"))]
        self.own.keep_interactions();
        self.own.scene.reset_at(bounds, now);
        self.own.scene.ui_scale = zoom;
        self.own.scene.system_scale = self.own.dpi;
        #[cfg(not(target_os = "android"))]
        {
            self.own.scene.off_desktop = self.own.outlet.is_some();
        }
        self.own.scene.feedback = feedback;
        self.own.input.kinetic.step(now, |target, dy| {
            self.app.event(target, Event::Scroll(Scroll::Pixels(dy)))
        });
        if let Some((_, editor)) = self.scene_editor() {
            editor.bounds = Rect::default();
            editor.unclipped = Rect::default();
        }
        if let Some(delay) = self.render_scene(bounds) {
            self.own.scene.request_frame_in(delay);
        }
        let cancelled = self.reconcile_targets();
        let cancelled = self.reconcile_senses() || cancelled;
        #[cfg(not(target_os = "android"))]
        let cancelled = self.reconcile_carry() || cancelled;
        if self.own.input.kinetic.flying() {
            self.own.scene.request_frame_in(Duration::from_millis(8));
        }
        let due = Self::frame_deadline(&self.own.scene);
        // A satellite is composed after the window and wakes the same loop.
        #[cfg(not(target_os = "android"))]
        let due = match self.own.beside {
            Some(_) => self.own.due.into_iter().chain(due).min(),
            None => due,
        };
        self.own.due = due;
        // A layout change can move a control under a stationary mouse.
        cancelled || self.own.input.feedback(&self.own.scene) != feedback
    }

    fn frame_deadline(scene: &Scene<T::Action>) -> Option<Instant> {
        scene
            .next_frame()
            .and_then(|delay| scene.now().checked_add(delay.max(Duration::from_millis(8))))
    }

    /// The whole frame, from composing to presenting, sits between the application's frame hooks.
    fn in_frame<R>(&mut self, draw: impl FnOnce(&mut Self) -> R) -> R {
        self.app.frame_started();
        let result = draw(self);
        self.app.frame_finished();
        result
    }

    fn draw(&mut self) -> Result<(), String> {
        #[cfg(not(target_os = "android"))]
        {
            self.hear_carry();
            if self.own.beside.is_none() {
                self.start_carry();
            }
        }
        #[cfg(not(target_os = "android"))]
        if self.manual.is_some() {
            // Input requests a frame; only Headless::frame actually composes it.
            self.request_redraw();
            return Ok(());
        }
        #[cfg(not(target_os = "android"))]
        if self.leaving() {
            return Ok(());
        }
        // The window's frame cannot be composed while a satellite stands in for it: it is asked for instead.
        #[cfg(not(target_os = "android"))]
        if self.own.beside.is_some() {
            self.sync_targets();
            self.request_redraw();
            return Ok(());
        }
        // One frame shows what all of them did. Drawn one by one, a mouse that reports a thousand times a second would
        // be shown ever further behind.
        #[cfg(not(target_os = "android"))]
        if self.more {
            self.own.put_off = PutOff::Targets;
            return Ok(());
        }
        self.own.repaint.pending.set(false);
        #[cfg(not(target_os = "android"))]
        if !self.outlet_takes() {
            return Ok(());
        }
        #[cfg(not(target_os = "android"))]
        if let Some((win, Surface::Gpu(gpu))) = &self.own.active
            && gpu.waits()
            && win.awaits()
        {
            // The frame is composed when the system is ready for it, of what the application is by then.
            win.request_redraw();
            self.own.due = None;
            self.own.put_off = PutOff::Targets;
            return Ok(());
        }
        #[cfg(not(target_os = "android"))]
        {
            self.own.put_off = PutOff::Nothing;
        }
        #[cfg(not(target_os = "android"))]
        if self.own.outlet.is_some() {
            self.in_frame(Self::draw_outlet);
            self.draw_carried();
            return Ok(());
        }
        let result = self.in_frame(Self::draw_frame);
        #[cfg(not(target_os = "android"))]
        self.draw_carried();
        result
    }

    fn draw_frame(&mut self) -> Result<(), String> {
        if let Some(preference) = self.app.take_renderer_change() {
            let plan = renderer::Plan::new(preference);
            let reuse = plan.status.active == self.plan.status.active
                && !(preference == Renderer::Auto && self.plan.status.software_adapter);
            if reuse {
                let cpu = self.plan.status.software_adapter;
                self.plan = plan;
                self.plan.status.software_adapter = cpu;
                self.app.renderer_changed(self.plan.status.clone());
            } else {
                self.plan = plan;
                self.reattach()?;
            }
        }
        #[cfg(target_os = "android")]
        if let Some(ime) = &self.ime
            && let Some((target, editor)) = self.app.editor()
            && let Some((input, dismissed)) = editor.poll(ime)
        {
            self.app.event(target, Event::Input(input));
            if dismissed {
                self.app.event(target, Event::Input(Input::Dismiss));
            }
        }
        self.own.pending_scroll = PendingScroll::None;
        let Some((w, h, scale, mut clock)) = self.compose() else {
            return Ok(());
        };
        // Made ready and not shown: all is done that needs no screen, and nothing moves in it meanwhile.
        #[cfg(not(target_os = "android"))]
        if !self.own.seen {
            self.own.raster.prepare(&self.own.scene, scale);
            self.own.due = None;
            return Ok(());
        }
        // Named by the frame just composed, they take effect with it.
        #[cfg(not(target_os = "android"))]
        self.draw_satellites(
            (w as f32 / self.own.dpi, h as f32 / self.own.dpi),
            self.own.dpi,
        );
        let Some((win, surface)) = &mut self.own.active else {
            return Ok(());
        };
        #[cfg(target_os = "android")]
        if let Some(ime) = &mut self.ime {
            ime.route_back(self.own.scene.key_target(crate::Key::Back).is_some())
                .map_err(|e| e.to_string())?;
            match android_editor(&mut self.app, &self.own.scene) {
                AndroidEditor::Active(editor) => editor.sync(ime, scale)?,
                AndroidEditor::Pending => {}
                AndroidEditor::Hide => ime.hide().map_err(|e| e.to_string())?,
            }
        }
        #[cfg(not(target_os = "android"))]
        {
            let area = caret(&mut self.app, self.own.scene.ui_scale);
            if area != self.own.ime_area {
                win.ime(match (area, self.own.ime_area) {
                    (Some(area), Some(_)) => port::Ime::Update(area),
                    (Some(area), None) => port::Ime::Enable(area),
                    (None, _) => port::Ime::Disable,
                });
                self.own.ime_area = area;
            }
        }
        let rows = match (surface as &Surface, &self.device) {
            (Surface::Gpu(_), Some(device)) => device.rows,
            _ => u32::MAX,
        };
        (self.own.raster).prepare_within(&self.own.scene, scale, rows);
        // A start-aligned label can first discover a pending face in preparation,
        // after composition has already chosen the next deadline.
        if self.own.scene.fonts_pending() {
            let due = Self::frame_deadline(&self.own.scene);
            self.own.due = self.own.due.into_iter().chain(due).min();
        }
        clock.lap();
        let result =
            self.own.repaint.present(
                (w, h, scale),
                self.own.raster.damage,
                |full| match surface {
                    #[cfg(target_os = "android")]
                    Surface::AndroidCpu(s) => {
                        // Android always posts; its native buffer owns the repair region.
                        let _ = full;
                        s.draw(&win.native, &self.own.raster, w, h, scale, clock)
                            .map(|()| true)
                    }
                    #[cfg(not(target_os = "android"))]
                    Surface::Cpu(s, history, alpha) => {
                        s.resize(w.try_into().unwrap(), h.try_into().unwrap())
                            .map_err(|e| e.to_string())?;
                        let mut buf = s.buffer_mut().map_err(|e| e.to_string())?;
                        clock.lap();
                        let regions =
                            history.advance(self.own.raster.damage, buf.age(), w, h, scale);
                        let regions = self.own.raster.replay_regions(regions, w, h);
                        self.own.raster.software_regions(&mut buf, w, h, regions);
                        if *alpha {
                            self.own.raster.cut(&mut buf, w, h, regions);
                        }
                        clock.lap();
                        win.pre_present_notify();
                        // X11 Expose can coincide with a tiny edit elsewhere. Transfer the whole
                        // retained buffer to the server even when we repainted only that edit.
                        match (full, regions.0.map(crate::damage::Damage::rect)) {
                            (true, _) => buf.present(),
                            (_, [Some(a), Some(b)]) => buf.present_with_damage(&[a, b]),
                            (_, [Some(rect), None] | [None, Some(rect)]) => {
                                buf.present_with_damage(&[rect])
                            }
                            (_, [None, None]) => buf.present(),
                        }
                        .map_err(|e| e.to_string())?;
                        clock.presented(false);
                        Ok(true)
                    }
                    Surface::Gpu(g) => {
                        let device = self.device.as_mut().expect("the device of the surface");
                        g.draw(device, &self.own.raster, w, h, clock)
                    }
                    #[cfg(not(target_os = "android"))]
                    Surface::Outlet => Ok(false),
                },
            );
        if let Err(error) = result {
            if !matches!(surface, Surface::Gpu(_)) {
                return Err(error);
            }
            log::warn!("{:?} presentation failed: {error}", self.plan.status.active);
            // A driver that was reset takes its devices along and gives another at once. One that never presented, or
            // fails again soon, is not asked again.
            let now = Instant::now();
            let proven = self.device.as_ref().is_some_and(|device| device.proven);
            let again = proven
                && self
                    .renewed
                    .is_none_or(|last| now.duration_since(last) > Duration::from_secs(10));
            if again {
                self.renewed = Some(now);
            } else if !self.plan.advance(RendererFailure::Presentation) {
                return Err(error);
            }
            self.reattach()?;
        }
        #[cfg(not(target_os = "android"))]
        if !self.own.places.is_empty()
            && let Some((win, _)) = &self.own.active
        {
            win.settle_satellites();
        }
        Ok(())
    }

    #[cfg(not(target_os = "android"))]
    fn sync_targets(&mut self) {
        if let Some((_, bounds)) = self.own.beside {
            return self.sync_satellite(bounds);
        }
        if self.manual.is_none() && self.own.pending_scroll != PendingScroll::None {
            // A second event may target a different row or nested viewport.
            // Refresh the map before the current input batch is presented.
            let _ = self.compose();
        }
    }

    #[cfg(not(target_os = "android"))]
    fn wheel(&mut self, delta: Point, precise: bool) -> bool {
        self.sync_targets();
        let Some(point) = self.own.input.mouse else {
            return false;
        };
        let handled = self.wheel_at(point, delta, precise);
        if handled {
            self.own.pending_scroll = PendingScroll::Wheel;
        }
        handled
    }

    // Both native routes offer raw travel first, then project it once onto the scroll region.
    fn wheel_at(&mut self, point: Point, delta: Point, precise: bool) -> bool {
        if let Some(target) = self.own.scene.wheel_target(point.0, point.1)
            && self.app.event(
                target,
                Event::Wheel {
                    point,
                    delta,
                    precise,
                    modifiers: self.own.input.modifiers,
                },
            )
        {
            self.own.input.cancel_press();
            self.refresh_feedback();
            return true;
        }
        // Let explicit horizontal wheel input and Shift+vertical wheel reach
        // horizontal controls, but never let a small cross-axis drift decide.
        let wanted = if self.own.input.modifiers.shift() && delta.0 == 0. {
            ScrollAxis::Horizontal
        } else {
            self.app.gestures().scroll_axis(delta)
        };
        let (id, axis, scale) = {
            let mut candidates = self.own.scene.scroll_regions_at(point.0, point.1);
            let Some(top) = candidates.next() else {
                return false;
            };
            if top.1 == wanted {
                top
            } else {
                // Only if there is no region for that direction do we project
                // onto the topmost region using its original wheel convention.
                candidates
                    .find(|(_, axis, _)| *axis == wanted)
                    .unwrap_or(top)
            }
        };
        let distance = if axis == ScrollAxis::Horizontal && delta.0 != 0. {
            delta.0
        } else {
            delta.1
        };
        if distance == 0. || !distance.is_finite() {
            return false;
        }
        let by = if precise {
            Scroll::Pixels(distance / scale)
        } else {
            Scroll::Lines(distance)
        };
        self.own.input.cancel_press();
        self.refresh_feedback();
        self.app.event(id, Event::Scroll(by))
    }
    /// A key as the platform reports it, with the modifiers this host knows to be held.
    #[cfg(not(target_os = "android"))]
    fn keyboard_input(&mut self, stroke: Keystroke, pressed: bool) -> Option<Command<T::Action>> {
        let stroke = stroke.modifiers(self.own.input.modifiers);
        self.key_input(&stroke, pressed, logical_key(&stroke))
    }

    #[cfg(not(target_os = "android"))]
    fn key_input(
        &mut self,
        stroke: &Keystroke,
        pressed: bool,
        key: Option<Key>,
    ) -> Option<Command<T::Action>> {
        if pressed {
            self.sync_targets();
        }
        let effect = self.route_key(stroke, pressed, key)?;
        self.finish_key(effect)
    }

    #[cfg(any(test, target_os = "android"))]
    fn android_modifiers(&mut self, mods: Modifiers) {
        if self.own.input.modifiers != mods {
            self.own.input.modifiers = mods;
            if self.app.modifiers_changed(mods) {
                self.request_redraw();
            }
        }
    }

    fn route_key(
        &mut self,
        stroke: &Keystroke,
        pressed: bool,
        key: Option<Key>,
    ) -> Option<KeyEffect<T::Action>> {
        if !pressed {
            return self.app.key_up(stroke).then_some(KeyEffect::Redraw);
        }
        if self.app.key(stroke) {
            return Some(KeyEffect::Redraw);
        }
        if let Some((target, editor)) = self.app.editor() {
            // A key hook may have activated a platform editor.
            #[cfg(target_os = "android")]
            if self.ime.is_some() {
                return None;
            }
            if let Some(input) = editor.key(stroke) {
                return Some(KeyEffect::Input(target, input));
            }
            // Only Tab may leave a focused editor for keyboard navigation.
            if stroke.key != KeyValue::Named(NamedKey::Tab) {
                return None;
            }
        }
        self.own
            .input
            .navigation(&self.own.scene, key?, stroke.repeat)
            .map(KeyEffect::Command)
    }

    fn finish_key(&mut self, effect: KeyEffect<T::Action>) -> Option<Command<T::Action>> {
        match effect {
            KeyEffect::Command(cmd) => return Some(cmd),
            KeyEffect::Input(target, input) => {
                self.app.event(target, Event::Input(input));
            }
            KeyEffect::Redraw => {}
        }
        self.request_redraw();
        None
    }

    fn refresh_feedback(&self) {
        if self.own.input.feedback(&self.own.scene) != self.own.scene.feedback {
            self.request_redraw();
        }
    }

    /// A button that neither presses nor asks for a menu: a region of `Scene::on_buttons` may take it, and the middle
    /// one pastes the primary selection into the focused field under it. Returns whether the frame changed at once.
    #[cfg(not(target_os = "android"))]
    fn other_button(
        &mut self,
        kind: PointerKind,
        button: PointerButton,
        pressed: bool,
        point: (f32, f32),
    ) -> bool {
        if self.button(kind, button, pressed, point)
            || !pressed
            || button != PointerButton::Middle
            || self.pointer_owner().is_some()
        {
            return false;
        }
        let Some((target, editor)) = self
            .scene_editor()
            .filter(|(_, editor)| editor.contains(point))
        else {
            return false;
        };
        if !editor.paste_primary(point) {
            return false;
        }
        self.app.event(target, Event::Input(Input::Type));
        true
    }

    /// A secondary press at `point` (scene units) goes to the target under it, unless a gesture holds the pointer.
    /// Returns whether the application took it.
    #[cfg(not(target_os = "android"))]
    fn secondary(&mut self, point: (f32, f32)) -> bool {
        if self.own.captured.is_some() || self.pointer_owner().is_some() {
            return false;
        }
        let Some(target) = self.own.scene.target(point.0, point.1) else {
            return false;
        };
        self.app.event(target, Event::Secondary { point })
    }

    fn dispatch(&mut self, event: Interaction<T::Action>) -> Result<(), String> {
        self.dispatch_at(event, self.now().saturating_duration_since(self.origin))
    }
    fn dispatch_at(&mut self, event: Interaction<T::Action>, at: Duration) -> Result<(), String> {
        match event {
            Interaction::Press(kind, pos)
                if self.button(kind, PointerButton::Primary, true, pos) =>
            {
                if self.app.observe_press(pointer(kind), pos, at) {
                    self.request_redraw();
                }
                return Ok(());
            }
            Interaction::Release(kind, pos)
                if self.button(kind, PointerButton::Primary, false, pos) =>
            {
                return Ok(());
            }
            Interaction::Move(kind, pos) if self.button_moved(kind, pos) => return Ok(()),
            Interaction::Leave(kind, _)
                if self.own.buttons.owner() == Some(kind) && self.cancel_buttons() =>
            {
                self.request_redraw();
            }
            _ => {}
        }
        // A hold belongs to one press: travel past the slop, the release or the departure of that pointer ends it
        // before the event is routed, and only a press that nothing captured arms the next one.
        let owner = self.pointer_owner();
        if owner.is_none() && matches!(event, Interaction::Press(..)) {
            self.own.input.tuning = self.app.gestures();
        }
        let pressed = match &event {
            Interaction::Press(kind, pos) if owner.is_none() => Some((*kind, *pos)),
            Interaction::Press(..) => None,
            Interaction::Move(kind, pos) => {
                self.hold_moved(*kind, *pos);
                None
            }
            Interaction::Release(kind, _) | Interaction::Leave(kind, _) => {
                if owner == Some(*kind) {
                    self.disarm_hold();
                }
                None
            }
            #[cfg(any(test, target_os = "android"))]
            Interaction::AndroidWheel(..) => {
                self.disarm_hold();
                None
            }
            Interaction::Command(_) => {
                self.disarm_hold();
                None
            }
        };
        let result = self.route_at(event, at);
        if let Some((kind, pos)) = pressed
            && self.own.captured.is_none()
            && self.own.input.owner() == Some(kind)
        {
            self.arm_hold(kind, pos);
        }
        if self.hover(self.own.input.mouse, true) {
            self.request_redraw();
        }
        // The down has already been routed, even if it hit nothing. Observing it
        // cannot change the offer, capture or hold decision for this gesture.
        if let Some((kind, pos)) = pressed
            && self.app.observe_press(pointer(kind), pos, at)
        {
            self.request_redraw();
        }
        result
    }
    fn route_at(&mut self, event: Interaction<T::Action>, at: Duration) -> Result<(), String> {
        if let Some(owner) = self.pointer_owner() {
            match event {
                Interaction::Press(..) => return Ok(()),
                Interaction::Move(kind, _)
                | Interaction::Release(kind, _)
                | Interaction::Leave(kind, _)
                    if kind != owner =>
                {
                    return Ok(());
                }
                _ => {}
            }
        }
        let mut started = false;
        if self.own.captured.is_none()
            && let Interaction::Move(kind, pos) | Interaction::Release(kind, pos) = event
            && let Some((target, drag)) = self.own.input.drag_offer(kind, pos)
            && self.app.event(target, Event::Drag(drag))
        {
            // Deliver the crossing update too, through the ordinary capture path.
            // On decline the original press is still intact for scroll and swipe.
            self.own.input.cancel_press();
            self.own.captured = Some(Capture {
                owner: kind,
                target,
                drag,
            });
            started = true;
        }
        if let Some(capture) = &mut self.own.captured
            && let Interaction::Move(_, pos) | Interaction::Release(_, pos) = event
        {
            let z = self.own.scene.ui_scale;
            let released = matches!(event, Interaction::Release(..));
            capture.drag.point = (pos.0 * z, pos.1 * z);
            capture.drag.time = at;
            capture.drag.phase = if released {
                DragPhase::End
            } else {
                DragPhase::Move
            };
            let handled = self.app.event(capture.target, Event::Drag(capture.drag));
            if released {
                // Captured motion bypasses Input::motion. Reconcile hover at
                // release, even if the pointer never moves again.
                if capture.owner == PointerKind::Mouse {
                    self.own.input.mouse = Some(pos);
                }
                self.own.captured = None;
            }
            return if handled || started {
                self.draw()
            } else {
                Ok(())
            };
        }
        let cmd = match event {
            Interaction::Press(kind, pos) => {
                match self.own.pending_scroll {
                    #[cfg(not(target_os = "android"))]
                    PendingScroll::Drag if self.more => self.sync_targets(),
                    PendingScroll::Drag => self.draw()?,
                    #[cfg(not(target_os = "android"))]
                    PendingScroll::Wheel => self.sync_targets(),
                    PendingScroll::None => {}
                }
                // Direction is not known yet. Record the time at zero travel,
                // and arrest a fling even through a strip over the moving page.
                let under = self
                    .own
                    .scene
                    .scroll_gestures_at(pos.0, pos.1)
                    .map(|(id, _, _)| id);
                let stop = self.own.input.kinetic.begin(at, 0., under);
                if stop && matches!(kind, PointerKind::Touch(_)) {
                    // A touch arrests a fling; it must not activate a control
                    // sliding under the finger. A subsequent drag still works.
                    self.own.input.press(&self.own.scene, kind, pos);
                    self.own.input.suppress_tap(true);
                    self.refresh_feedback();
                    return Ok(());
                }
                if self.in_window()
                    && let Some((target, editor)) = self.app.editor()
                {
                    if editor.contains(pos) {
                        editor.dragging = true;
                        // Android needs the pointer owner until Up, independent
                        // of any scroll region under the editor.
                        self.own.input.press(&self.own.scene, kind, pos);
                        self.own.input.suppress_tap(false);
                        editor.place_at(pos, false);
                        return self.draw();
                    }
                    self.blur(target);
                }
                let mut deferred = None;
                if let Some(hit) = self.own.scene.pointer_target(pointer(kind), pos.0, pos.1) {
                    let (target, bounds, policy) = (hit.action, hit.bounds, hit.offer);
                    let z = self.own.scene.ui_scale;
                    let drag = Drag {
                        phase: DragPhase::Start,
                        pointer: pointer(kind),
                        time: at,
                        point: (pos.0 * z, pos.1 * z),
                        bounds: Rect::new(bounds.x * z, bounds.y * z, bounds.w * z, bounds.h * z),
                    };
                    if policy != DragOffer::Any {
                        deferred = Some((policy, drag));
                    } else if self.app.event(target, Event::Drag(drag)) {
                        self.own.captured = Some(Capture {
                            owner: kind,
                            target,
                            drag,
                        });
                        return self.draw();
                    }
                }
                self.own.input.press(&self.own.scene, kind, pos);
                if let Some((policy, drag)) = deferred {
                    self.own.input.defer_drag(policy, drag);
                }
                self.refresh_feedback();
                return Ok(());
            }
            Interaction::Move(kind, pos) => {
                if let Some((_, editor)) = self.scene_editor().filter(|(_, e)| e.dragging) {
                    editor.place_at(pos, true);
                    return self.draw();
                }
                if let Some((a, delta)) = self.own.input.motion(kind, pos)
                    && self.app.event(a, Event::Scroll(delta))
                {
                    if matches!(kind, PointerKind::Touch(_)) {
                        self.own.input.record_scroll(at, a);
                    }
                    self.own.pending_scroll = PendingScroll::Drag;
                    self.request_redraw();
                } else {
                    self.refresh_feedback();
                }
                return Ok(());
            }
            Interaction::Leave(kind, pos) => {
                if let (Some(capture), Some((x, y))) = (&mut self.own.captured, pos) {
                    let z = self.own.scene.ui_scale;
                    capture.drag.point = (x * z, y * z);
                    capture.drag.time = at;
                }
                self.own.input.kinetic = Default::default();
                // Whatever it was doing, it is over nothing from here on.
                self.own.input.leave(kind);
                if self.cancel_capture() {
                    return self.draw();
                }
                if let Some((_, editor)) = self.scene_editor() {
                    editor.release_pointer();
                }
                self.refresh_feedback();
                return Ok(());
            }
            Interaction::Release(kind, pos) => {
                if let Some((_, editor)) = self.scene_editor().filter(|(_, e)| e.dragging) {
                    editor.release_pointer();
                    #[cfg(not(target_os = "android"))]
                    editor.offer_selection();
                    self.own.input.cancel_press();
                    return Ok(());
                }
                let swipe = self.own.input.swipe(kind, pos);
                if let Some((target, dx)) = swipe
                    && self.app.event(target, Event::Swipe { dx })
                {
                    self.own.input.cancel_press();
                    return self.draw();
                }
                if matches!(kind, PointerKind::Touch(_))
                    && swipe.is_none()
                    && self
                        .own
                        .input
                        .kinetic
                        .lift(at, self.now(), |target| self.app.scroll_physics(target))
                {
                    self.request_redraw();
                }
                let Some(action) = self.own.input.release(&self.own.scene, kind, pos) else {
                    self.refresh_feedback();
                    return Ok(());
                };
                Command::Activate(action)
            }
            #[cfg(any(test, target_os = "android"))]
            Interaction::AndroidWheel(point, (x, y)) => {
                // Android HSCROLL is positive right, VSCROLL is positive up.
                return if self.wheel_at(point, (x, -y), false) {
                    self.draw()
                } else {
                    Ok(())
                };
            }
            Interaction::Command(cmd) => cmd,
        };
        self.own.input.cancel_press();
        let handled = match cmd {
            Command::Focus(action) => {
                if let Some((target, _)) = self.app.editor() {
                    self.blur(target);
                }
                self.own.input.focus(action);
                self.refresh_feedback();
                return Ok(());
            }
            Command::Activate(a) => self.app.event(a, Event::Press),
            Command::Scroll(a, delta) => self.app.event(a, Event::Scroll(delta)),
        };
        if handled {
            self.draw()
        } else {
            self.refresh_feedback();
            Ok(())
        }
    }
}

/// The caret of the field that is written in, in system logical units, where the application's zoom is `zoom`.
#[cfg(not(target_os = "android"))]
fn caret<T: Render>(app: &mut T, zoom: f32) -> Option<Rect> {
    let (_, editor) = app.editor()?;
    let caret = editor.caret();
    (caret.w > 0. && caret.h > 0.).then(|| {
        Rect::new(
            caret.x * zoom,
            caret.y * zoom,
            caret.w * zoom,
            caret.h * zoom,
        )
    })
}

/// The cursor that says which way an edge of the window moves.
#[cfg(not(target_os = "android"))]
fn edge_cursor(edge: ResizeEdge) -> Cursor {
    match edge {
        ResizeEdge::North | ResizeEdge::South => Cursor::ResizeVertical,
        ResizeEdge::East | ResizeEdge::West => Cursor::ResizeHorizontal,
        ResizeEdge::NorthWest | ResizeEdge::SouthEast => Cursor::ResizeFalling,
        ResizeEdge::NorthEast | ResizeEdge::SouthWest => Cursor::ResizeRising,
    }
}

#[cfg(not(target_os = "android"))]
impl<T: Render> Host<T> {
    /// The edge of an undecorated window a point is on, when the window can be resized from there: the border the
    /// scene asked for, or five units around a caption the application paints.
    fn resize_edge(&self, (x, y): Point) -> Option<ResizeEdge> {
        // A satellite has no edge that resizes the window.
        if self.own.beside.is_some() {
            return None;
        }
        let border = match self.own.scene.window_border() {
            asked if asked > 0. => asked,
            _ if self.app.caption_height().is_some() => 5.,
            _ => return None,
        };
        let state = self
            .own
            .window
            .filter(|state| self.own.options.resizable && !state.maximized && !state.fullscreen)?;
        let zoom = self.own.scene.ui_scale;
        let edge = |v: f32, extent: f32| {
            if v < border {
                -1
            } else if v >= extent / zoom - border {
                1
            } else {
                0
            }
        };
        Some(match (edge(x, state.size.0), edge(y, state.size.1)) {
            (-1, -1) => ResizeEdge::NorthWest,
            (1, -1) => ResizeEdge::NorthEast,
            (-1, 1) => ResizeEdge::SouthWest,
            (1, 1) => ResizeEdge::SouthEast,
            (-1, 0) => ResizeEdge::West,
            (1, 0) => ResizeEdge::East,
            (0, -1) => ResizeEdge::North,
            (0, 1) => ResizeEdge::South,
            _ => return None,
        })
    }

    /// Whether a press belonged to the window's frame rather than to the scene: an edge resizes, a caption moves,
    /// and a second press in the same place maximises or restores.
    fn frame_press(&mut self, pos: Point) -> bool {
        // Nor a caption that moves it: an application that wants one answers a press with `WindowCommand::Drag`.
        // A window in an outlet has no frame.
        if self.own.beside.is_some() || self.own.outlet.is_some() {
            return false;
        }
        let Some(win) = self.own.active.as_ref().map(|(win, _)| win.clone()) else {
            return false;
        };
        if let Some(edge) = self.resize_edge(pos) {
            win.drag_resize(edge);
            return true;
        }
        let (x, y) = pos;
        let caption = self
            .app
            .caption_height()
            .is_some_and(|height| y < height && self.own.scene.target(x, y).is_none());
        if !caption && !self.own.scene.window_drag_at(x, y) {
            self.own.caption_press = None;
            return false;
        }
        let now = self.now();
        let tuning = self.app.gestures();
        if self.own.caption_press.take().is_some_and(|(t, (a, b))| {
            tuning
                .double_press
                .is_some_and(|within| now.saturating_duration_since(t) < within)
                && (x - a).hypot(y - b) <= tuning.travel()
        }) {
            if self.own.options.resizable {
                win.set_maximized(!win.is_maximized());
            }
        } else {
            self.own.caption_press = Some((now, pos));
            win.drag();
        }
        true
    }

    /// The pointer shape the scene asks for under the mouse.
    fn cursor(&self) -> Cursor {
        self.own.input.mouse.map_or(Cursor::Default, |(x, y)| {
            self.resize_edge((x, y))
                .map(edge_cursor)
                .or_else(|| self.own.scene.cursor_at(x, y))
                .unwrap_or_default()
        })
    }

    /// Gives the window that pointer shape.
    fn sync_cursor(&mut self) {
        // Over a satellite the shape is that satellite's to say.
        if self.own.over.is_some() && self.own.beside.is_none() {
            return;
        }
        let cursor = self.cursor();
        if cursor == self.own.cursor {
            return;
        }
        if self.own.outlet.is_some() {
            // An outlet is told of it with a frame.
            self.request_redraw();
        } else if let Some((win, _)) = &self.own.active {
            self.own.cursor = cursor;
            win.set_cursor(cursor);
        }
    }

    /// Reads the window's state from the platform and tells the application when it changed. Some of these
    /// questions are a round trip to the display server, so this follows the events that can change the answer
    /// rather than every frame.
    fn sync_window(&mut self) {
        let Some((win, _)) = &self.own.active else {
            return;
        };
        let scale = win.scale_factor() as f32;
        let (width, height) = win.surface_size();
        let state = WindowState {
            size: (width as f32 / scale, height as f32 / scale),
            position: win.position(),
            scale,
            maximized: win.is_maximized(),
            minimized: win.is_minimized(),
            fullscreen: win.is_fullscreen(),
            focused: self.own.focused.unwrap_or(false),
            visible: !self.own.occluded && win.is_visible(),
            satellites: win.takes_satellites(),
            windows: win.takes_windows(),
            carry: win.takes_carry(),
        };
        self.report_window(state);
    }

    fn command(&mut self, command: WindowCommand) {
        let Some((win, _)) = &self.own.active else {
            return;
        };
        match command {
            WindowCommand::Minimize => win.minimize(),
            WindowCommand::ToggleMaximize => win.set_maximized(!win.is_maximized()),
            WindowCommand::Close => self.own.closing = true,
            WindowCommand::Maximize(maximized) => win.set_maximized(maximized),
            WindowCommand::Fullscreen(fullscreen) => win.set_fullscreen(fullscreen),
            WindowCommand::Visible(visible) => win.set_visible(visible),
            WindowCommand::Focus => win.focus(),
            WindowCommand::Attention => win.request_attention(),
            WindowCommand::Size(width, height) => win.request_size(width, height),
            WindowCommand::Position(x, y) => win.set_position(x, y),
            WindowCommand::Level(level) => win.set_level(level),
            WindowCommand::Drag => win.drag(),
            WindowCommand::Resize(edge) => win.drag_resize(edge),
        }
        win.request_redraw();
    }

    /// Asks the application whether files held at a point would be taken there, or tells it they left (`None`).
    fn files_hover(&mut self, at: Option<Point>) -> bool {
        let answer = self.app.files_hovered(at.map(FileHover::new));
        let wanted = at.is_some() && answer;
        // An accepted point is drawn, and so is the frame in which acceptance ends.
        if answer || self.own.files_wanted {
            self.request_redraw();
        }
        self.own.files_wanted = wanted;
        wanted
    }

    /// Ends a hover the application accepted with the paths that were dropped; a drop that named no local file is
    /// files that left.
    fn files_drop(&mut self, paths: &[std::path::PathBuf], point: Point) {
        if paths.is_empty() {
            self.files_hover(None);
            return;
        }
        self.own.files_wanted = false;
        self.app.files_dropped(paths, point);
        self.request_redraw();
    }

    /// Physical pixels to one scene unit: the system's scale times the application's zoom. `None` without a window.
    fn pointer_scale(&self) -> Option<f32> {
        let (win, _) = self.own.active.as_ref()?;
        Some(win.scale_factor() as f32 * self.own.scene.ui_scale)
    }

    /// Hears the outlets, and draws the windows whose frame was put off until every event at hand was heard.
    fn catch_up(&mut self) -> Result<(), String> {
        self.hear_outlets()?;
        self.more = false;
        let owes = |one: &Own<T::Action>| one.put_off != PutOff::Nothing;
        if owes(&self.own) {
            self.draw()?;
            self.after_event();
        }
        self.others(owes, |host| {
            host.draw()?;
            host.after_event();
            Ok(())
        })
    }

    /// One thing the platform reports of the window. The platform follows it with [`after_event`](Self::after_event).
    fn window_event(&mut self, event: port::Event) -> Result<(), String> {
        use port::Button;
        // A pointer that only moves is measured from where it went down. Everything else looks for a target, which the
        // events before it may have moved.
        if self.own.put_off == PutOff::Targets
            && self.own.beside.is_none()
            && !matches!(event, port::Event::PointerMoved { .. })
        {
            let _ = self.compose();
        }
        self.own.repaint.window_event(&event);
        let Some(w) = self.own.active.as_ref().map(|(w, _)| w.clone()) else {
            return Ok(());
        };
        let scale = w.scale_factor() as f32 * self.own.scene.ui_scale;
        let at = |(x, y): Point| (x / scale, y / scale);
        // Every contact is a touch before it is a pointer: the application or a two-contact gesture may take it,
        // and then it presses, scrolls and drags nothing.
        let taken = match &event {
            port::Event::Button {
                button: Button::Contact(PointerKind::Touch(id)),
                pressed,
                position,
                ..
            } => {
                let phase = if *pressed {
                    TouchPhase::Start
                } else {
                    TouchPhase::End
                };
                self.touch(*id, phase, at(*position))
            }
            port::Event::PointerMoved {
                kind: PointerKind::Touch(id),
                position,
                ..
            } => self.touch(*id, TouchPhase::Move, at(*position)),
            // A contact that leaves while it is still down was taken away by the platform.
            port::Event::PointerLeft {
                kind: PointerKind::Touch(id),
                position,
            } => self
                .touch_place(*id)
                .is_some_and(|last| self.touch(*id, TouchPhase::Cancel, position.map_or(last, at))),
            _ => false,
        };
        if taken {
            return Ok(());
        }
        match event {
            port::Event::Close => {
                self.close_asked();
                Ok(())
            }
            port::Event::Redraw | port::Event::Requested => self.draw(),
            port::Event::Reshaped => {
                w.request_redraw();
                self.reset_input();
                self.sync_window();
                Ok(())
            }
            port::Event::Moved => {
                self.sync_window();
                Ok(())
            }
            port::Event::Occluded(occluded) => {
                self.own.occluded = occluded;
                if !occluded {
                    w.request_redraw();
                }
                self.sync_window();
                Ok(())
            }
            port::Event::Focused(focused) => {
                self.focus(focused);
                self.sync_window();
                Ok(())
            }
            // Desktop cancellation keeps the last point delivered to the drag target.
            port::Event::PointerLeft { kind, .. } => self.dispatch(Interaction::Leave(kind, None)),
            port::Event::PointerEntered {
                kind: PointerKind::Mouse,
                position,
            } => self.dispatch(Interaction::Move(PointerKind::Mouse, at(position))),
            port::Event::PointerMoved {
                kind,
                position,
                primary: true,
            } => self.dispatch(Interaction::Move(kind, at(position))),
            port::Event::Wheel(delta) => {
                let (travel, precise) = wheel(delta, scale);
                self.wheel(travel, precise);
                Ok(())
            }
            port::Event::Pinch { delta, phase } => {
                if self.pad_gesture(false, phase, delta) {
                    self.request_redraw();
                }
                Ok(())
            }
            port::Event::Rotation { delta, phase } => {
                if self.pad_gesture(true, phase, delta) {
                    self.request_redraw();
                }
                Ok(())
            }
            port::Event::Modifiers(mods) => {
                self.own.input.modifiers = mods;
                if self.app.modifiers_changed(mods) {
                    self.request_redraw();
                }
                Ok(())
            }
            port::Event::Composition(change) => {
                let Some((target, editor)) = self.app.editor() else {
                    return Ok(());
                };
                if let Some(change) = change {
                    editor.ime(change);
                }
                self.app.event(target, Event::Input(Input::Type));
                self.draw()
            }
            port::Event::Key { stroke, pressed } => match self.keyboard_input(stroke, pressed) {
                Some(cmd) => self.dispatch(Interaction::Command(cmd)),
                None => Ok(()),
            },
            port::Event::Button {
                button: Button::Secondary(kind),
                pressed,
                position,
                ..
            } => {
                let pos = at(position);
                if !self.button(kind, PointerButton::Secondary, pressed, pos)
                    && pressed
                    && self.secondary(pos)
                {
                    self.draw()
                } else {
                    Ok(())
                }
            }
            port::Event::Button {
                button: Button::Other(kind, button),
                pressed,
                position,
                ..
            } => {
                if self.other_button(kind, button, pressed, at(position)) {
                    self.draw()
                } else {
                    Ok(())
                }
            }
            port::Event::Button {
                button: Button::Contact(kind),
                pressed,
                position,
                primary: true,
            } => {
                let pos = at(position);
                if pressed {
                    if self.frame_press(pos) {
                        return Ok(());
                    }
                    self.dispatch(Interaction::Press(kind, pos))
                } else {
                    self.dispatch(Interaction::Release(kind, pos))
                }
            }
            // A pointer that is not the one the system follows.
            port::Event::PointerEntered { .. }
            | port::Event::PointerMoved { .. }
            | port::Event::Button { .. } => Ok(()),
        }
    }
}

#[cfg(not(target_os = "android"))]
impl<T: Render> Host<T> {
    /// What follows every event the platform delivered: the cursor, and what the application asked of its window.
    fn after_event(&mut self) {
        self.sync_cursor();
        self.take_orders();
        self.take_carry();
    }

    /// Does what the application asked of the window at hand.
    fn take_orders(&mut self) {
        if self.leaving() {
            return;
        }
        // A frame may ask for several things of its window; an application that never stops asking is not let
        // to hold the loop.
        let mut commanded = false;
        for _ in 0..8 {
            let Some(command) = self.app.take_window_command() else {
                break;
            };
            self.command(command);
            commanded = true;
        }
        if let Some(title) = self.app.take_window_title() {
            if let Some(outlet) = &self.own.outlet {
                outlet.titled(&title);
            } else if let Some((win, _)) = &self.own.active {
                win.set_title(&title);
            }
        }
        if commanded {
            self.sync_window();
        }
    }

    /// Offers every hold whose time has come, in the window and in its satellites. Returns whether the application
    /// took one.
    fn poll_holds(&mut self) -> bool {
        let taken = self.poll_hold();
        self.poll_satellite_holds() || taken
    }

    /// The host's turn once the platform has nothing more to deliver: the work no event asked for, then how long
    /// the loop may sleep.
    fn idle(&mut self) -> Result<port::Wait, String> {
        self.idle_here()?;
        let now = self.now();
        if self.carried_due().is_some_and(|due| due <= now) {
            self.draw_carried();
        }
        let wait = self.idle_others()?;
        let carried = self
            .carried_due()
            .map_or(port::Wait::Event, port::Wait::Until);
        Ok(wait.sooner(carried))
    }

    /// The part of the window at hand in it.
    fn idle_here(&mut self) -> Result<(), String> {
        // X11, Windows and macOS deliver all their own notifications before this point. Only work not already
        // consumed by a real redraw remains. Elsewhere a request goes to the system, which answers it.
        // A timer wake is already our turn to draw. Do not send an elapsed deadline
        // through a second event-loop iteration before starting the animation frame.
        let local = self.own.repaint.pending.get()
            || (self.own.repaint.source == Provenance::Local
                && self.own.due.is_some_and(|due| due <= self.now()));
        if local || self.own.pending_scroll == PendingScroll::Wheel {
            self.draw()?;
        }
        if local {
            self.after_event();
        }
        // A press that rested long enough becomes a hold here, where no input is waiting to contradict it.
        if self.poll_holds() {
            self.draw()?;
        }
        if self.own.repaint.source != Provenance::Local
            && self.own.due.is_some_and(|due| due <= self.now())
            && self.own.active.is_some()
        {
            self.own.due = None;
            self.request_redraw();
        }
        Ok(())
    }
}
/// Run the application with exactly `backend`, returning an error rather than falling back.
/// On Android, pass the activity handle supplied to the native entry point.
/// If [`Render::native_ime`] requests a bridge, an error creating it ends the run
/// before the first surface is attached.
pub fn run<T: Render + 'static>(
    title: &str,
    backend: Backend,
    app: T,
    #[cfg(target_os = "android")] android: AndroidApp,
) -> Result<(), String> {
    run_with_renderer(
        title,
        Renderer::Exact(backend),
        app,
        #[cfg(target_os = "android")]
        android,
    )
}
/// Start one event loop. Switching renderer only replaces the presentation surface.
/// The preference determines which failures allow fallback. An unrecovered host or
/// renderer error ends the run with `Err`.
pub fn run_with_renderer<T: Render + 'static>(
    title: &str,
    preference: Renderer,
    app: T,
    #[cfg(target_os = "android")] android: AndroidApp,
) -> Result<(), String> {
    run_with_options(
        WindowOptions::new(title).renderer(preference),
        app,
        #[cfg(target_os = "android")]
        android,
    )
}
/// Start one event loop with a window opened as `options` say: its size and limits, where it stands, whether the
/// system frames it, and the renderer preference. [`run`] and [`run_with_renderer`] are this with the default
/// window. An unrecovered host or renderer error ends the run with `Err`.
pub fn run_with_options<T: Render + 'static>(
    options: WindowOptions,
    app: T,
    #[cfg(target_os = "android")] android: AndroidApp,
) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        android::run(Host::new(options, app), android)
    }
    #[cfg(not(target_os = "android"))]
    {
        // Each system is served by this crate's own host (D-0041).
        #[cfg(windows)]
        {
            win32::run(options, app)
        }
        #[cfg(target_os = "macos")]
        {
            appkit::run(options, app)
        }
        // A session that offers Wayland is a Wayland session, whatever else it also offers.
        #[cfg(all(unix, not(target_vendor = "apple")))]
        {
            if wayland::offered() {
                wayland::run(options, app)
            } else if x11::offered() {
                x11::run(options, app)
            } else {
                Err("no window system: neither WAYLAND_DISPLAY nor DISPLAY names one".to_owned())
            }
        }
        #[cfg(not(any(windows, target_os = "macos", all(unix, not(target_vendor = "apple")))))]
        {
            let _ = (options, app);
            Err("this system has no host".to_owned())
        }
    }
}
