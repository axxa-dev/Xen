use crate::input::{Command, Input as InputState, Point, pointer};
#[cfg(not(target_os = "android"))]
use crate::input::{logical_key, primary_pointer, wheel};
use crate::{gpu::Gpu, *};
use std::{sync::Arc, time::Instant};
use winit::event::PointerKind;
#[cfg(not(target_os = "android"))]
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ButtonSource, ElementState, KeyEvent, MouseButton, PointerSource, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::ModifiersState,
    window::{Window, WindowAttributes, WindowId},
};

#[cfg(target_os = "android")]
mod android;
#[cfg(test)]
mod android_tests;
#[cfg(not(target_os = "android"))]
pub(super) mod headless;
mod sense;
#[cfg(test)]
mod tests;
#[cfg(target_os = "android")]
pub(crate) type Win = Arc<android::Window>;
#[cfg(not(target_os = "android"))]
pub(crate) type Win = Arc<dyn Window>;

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

#[cfg(not(target_os = "android"))]
fn modifiers(state: ModifiersState) -> Modifiers {
    let mut mods = Modifiers::default();
    for (held, flag) in [
        (state.shift_key(), Modifiers::SHIFT),
        (state.control_key(), Modifiers::CONTROL),
        (state.alt_key(), Modifiers::ALT),
        (state.meta_key(), Modifiers::META),
    ] {
        if held {
            mods = mods | flag;
        }
    }
    mods
}

#[cfg(not(target_os = "android"))]
fn keystroke(event: &KeyEvent, modifiers: Modifiers) -> Keystroke<'_> {
    use winit::keyboard::{Key as WinitKey, NamedKey as WinitNamedKey};

    let key = match &event.logical_key {
        WinitKey::Named(named) => {
            macro_rules! translate {
                ($($name:ident,)*) => {
                    #[expect(deprecated, reason = "Hyper and Super are distinct legacy UI Events keys")]
                    match named {
                        $(WinitNamedKey::$name => KeyValue::Named(NamedKey::$name),)*
                        _ => KeyValue::Unidentified,
                    }
                };
            }
            xen_scene::xen_named_keys!(translate)
        }
        WinitKey::Character(text) => KeyValue::Character(text),
        WinitKey::Dead(c) => KeyValue::Dead(*c),
        WinitKey::Unidentified(_) => KeyValue::Unidentified,
    };
    let mut stroke = Keystroke::new(key)
        .modifiers(modifiers)
        .repeat(event.repeat);
    stroke.text = event.text.as_deref();
    stroke.code = match event.physical_key {
        winit::keyboard::PhysicalKey::Code(code) => {
            macro_rules! translate {
                ($($name:ident,)*) => {
                    #[expect(deprecated, reason = "Hyper, Super and Turbo are distinct legacy UI Events codes")]
                    match code {
                        $(winit::keyboard::KeyCode::$name => Some(KeyCode::$name),)*
                        _ => None,
                    }
                };
            }
            xen_scene::xen_key_codes!(translate)
        }
        winit::keyboard::PhysicalKey::Unidentified(_) => None,
    };
    stroke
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
    Cpu(softbuffer::Surface<Win, Win>, crate::damage::History, bool),
    Gpu(Box<Gpu>),
}
/// A prepared frame is compared with the previous *preparation*. It is safe to reuse it
/// only while that preparation still represents this window's last successful presentation.
#[derive(Default)]
struct Repaint {
    /// X11 alone dispatches application work separately, without bypassing frame callbacks.
    local: bool,
    pending: std::cell::Cell<bool>,
    always: bool,
    presented: Option<(u32, u32, f32)>,
}

impl Repaint {
    #[cfg(not(target_os = "android"))]
    fn window_event(&mut self, event: &WindowEvent) {
        // Never infer provenance from an outstanding application request. winit folds
        // Expose and request_redraw into the very same notification.
        match event {
            WindowEvent::RedrawRequested if self.local => self.presented = None,
            WindowEvent::SurfaceResized(_)
            | WindowEvent::ScaleFactorChanged { .. }
            | WindowEvent::Occluded(_) => self.presented = None,
            _ => {}
        }
    }

    fn present(
        &mut self,
        viewport: (u32, u32, f32),
        damage: crate::damage::Regions,
        submit: impl FnOnce(bool) -> Result<bool, String>,
    ) -> Result<(), String> {
        let full = self.presented != Some(viewport);
        if self.local && !self.always && !full && damage.is_empty() {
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
    requested: Arc<std::sync::atomic::AtomicBool>,
}

struct Host<T: Render> {
    app: T,
    origin: Instant,
    #[cfg(not(target_os = "android"))]
    manual: Option<Manual>,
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
    /// Files held over the window, from their arrival to their drop or departure.
    #[cfg(not(target_os = "android"))]
    files: Option<FileDrag>,
    /// Whether the application accepted the last point files were held over.
    #[cfg(not(target_os = "android"))]
    files_wanted: bool,
    /// What the application was last told about the window.
    window: Option<WindowState>,
    /// Whether this host last asked for the window to be maximized: the answer on macOS for a window the
    /// system cannot be asked about (see [`maximized`]).
    #[cfg(target_os = "macos")]
    zoomed: std::cell::Cell<bool>,
    senses: sense::Senses<T::Action>,
    plan: renderer::Plan,
    /// How a GPU renderer's frames reach the screen, on every platform.
    presentation: crate::Presentation,
    repaint: Repaint,
    active: Option<(Win, Surface)>,
    focused: Option<bool>,
    scene: Scene<T::Action>,
    raster: Raster,
    input: InputState<T::Action>,
    captured: Option<Capture<T::Action>>,
    pending_scroll: PendingScroll,
    #[cfg(target_os = "android")]
    ime: Option<xen_android_ime::Ime>,
    #[cfg(not(target_os = "android"))]
    ime_area: Option<Rect>,
    /// System scale of the frame being composed, for [`Scene::system_scale`].
    dpi: f32,
    due: Option<Instant>,
    #[cfg(not(target_os = "android"))]
    error: std::rc::Rc<std::cell::RefCell<Option<String>>>,
}
impl<T: Render> Host<T> {
    fn new(options: WindowOptions, app: T) -> Self {
        let preference = options.renderer;
        let presentation = options.presentation;
        let repaint = Repaint {
            always: options.present_unchanged,
            ..Default::default()
        };
        // Android has one surface the system sizes, and takes the Activity label from the manifest.
        #[cfg(target_os = "android")]
        drop(options);
        let scene = Scene::default();
        Self {
            app,
            origin: scene.now(),
            #[cfg(not(target_os = "android"))]
            manual: None,
            #[cfg(not(target_os = "android"))]
            options,
            #[cfg(not(target_os = "android"))]
            caption_press: None,
            #[cfg(not(target_os = "android"))]
            cursor: Cursor::Default,
            #[cfg(not(target_os = "android"))]
            occluded: false,
            #[cfg(not(target_os = "android"))]
            files: None,
            #[cfg(not(target_os = "android"))]
            files_wanted: false,
            window: None,
            #[cfg(target_os = "macos")]
            zoomed: std::cell::Cell::new(false),
            senses: Default::default(),
            plan: renderer::Plan::new(preference),
            presentation,
            repaint,
            active: None,
            focused: None,
            scene,
            raster: Raster::new(),
            input: InputState::default(),
            captured: None,
            #[cfg(target_os = "android")]
            ime: None,
            #[cfg(not(target_os = "android"))]
            ime_area: None,
            dpi: 1.,
            pending_scroll: PendingScroll::None,
            due: None,
            #[cfg(not(target_os = "android"))]
            error: Default::default(),
        }
    }

    #[cfg(not(target_os = "android"))]
    fn open(&mut self, el: &dyn ActiveEventLoop) -> Result<(), String> {
        use winit::{dpi::PhysicalPosition, monitor::MonitorHandle};
        let options = &self.options;
        let mut attributes = WindowAttributes::default()
            .with_title(&options.title)
            .with_decorations(
                options
                    .decorations
                    .unwrap_or_else(|| self.app.caption_height().is_none()),
            )
            .with_surface_size(LogicalSize::new(options.size.0, options.size.1))
            .with_transparent(options.transparent)
            .with_resizable(options.resizable)
            .with_maximized(options.maximized)
            .with_active(options.kind == WindowKind::Normal)
            .with_window_level(window_level(options.level));
        if let Some((width, height)) = options.min_size {
            attributes = attributes.with_min_surface_size(LogicalSize::new(width, height));
        }
        if let Some((width, height)) = options.max_size {
            attributes = attributes.with_max_surface_size(LogicalSize::new(width, height));
        }
        let position = options.position.or_else(|| {
            let place = options.place.as_ref()?;
            let monitor: MonitorHandle = el
                .primary_monitor()
                .or_else(|| el.available_monitors().next())?;
            let size = monitor.current_video_mode()?.size();
            place(Monitor {
                position: monitor.position().map(|p| (p.x, p.y)),
                size: (size.width, size.height),
                scale: monitor.scale_factor() as f32,
            })
        });
        if let Some((x, y)) = position {
            attributes = attributes.with_position(PhysicalPosition::new(x, y));
        }
        #[cfg(all(unix, not(target_vendor = "apple")))]
        {
            use winit::platform::{
                wayland::{ActiveEventLoopExtWayland, WindowAttributesWayland},
                x11::{WindowAttributesX11, WindowType},
            };
            if el.is_wayland() {
                if let Some(id) = &options.app_id {
                    attributes = attributes.with_platform_attributes(Box::new(
                        WindowAttributesWayland::default().with_name(id, id),
                    ));
                }
            } else {
                let mut x11 = WindowAttributesX11::default();
                if let Some(id) = &options.app_id {
                    x11 = x11.with_name(id, id);
                }
                if options.kind == WindowKind::Popup {
                    x11 = x11
                        .with_override_redirect(true)
                        .with_x11_window_type(vec![WindowType::Notification]);
                }
                attributes = attributes.with_platform_attributes(Box::new(x11));
            }
        }
        let win: Win = Arc::from(el.create_window(attributes).map_err(|e| e.to_string())?);
        self.attach(win)?;
        self.sync_window();
        Ok(())
    }

    fn attach(&mut self, win: Win) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle as Raw};
            self.repaint.local = win
                .window_handle()
                .is_ok_and(|handle| matches!(handle.as_raw(), Raw::Xlib(_) | Raw::Xcb(_)));
        }
        self.repaint.presented = None;
        let surface = loop {
            match self.plan.status.active {
                #[cfg(target_os = "android")]
                Backend::Software => break Surface::AndroidCpu(Default::default()),
                #[cfg(not(target_os = "android"))]
                Backend::Software => {
                    let cx = softbuffer::Context::new(win.clone()).map_err(|e| e.to_string())?;
                    // An X11 window opened transparent has an alpha visual, and the buffer's top byte is its
                    // alpha. Wayland's shared-memory buffer has no alpha here.
                    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle as Raw};
                    let alpha = self.options.transparent
                        && win.window_handle().is_ok_and(|handle| {
                            matches!(handle.as_raw(), Raw::Xlib(_) | Raw::Xcb(_))
                        });
                    break Surface::Cpu(
                        softbuffer::Surface::new(&cx, win.clone()).map_err(|e| e.to_string())?,
                        Default::default(),
                        alpha,
                    );
                }
                b => match Gpu::new(
                    win.clone(),
                    b,
                    self.plan.preference == Renderer::Auto,
                    {
                        #[cfg(not(target_os = "android"))]
                        let clear = self.options.transparent;
                        // Android's surface is opaque whatever the swapchain offers.
                        #[cfg(target_os = "android")]
                        let clear = false;
                        clear
                    },
                    self.presentation,
                ) {
                    Ok(gpu) => {
                        self.plan.status.software_adapter = gpu.software_adapter;
                        break Surface::Gpu(Box::new(gpu));
                    }
                    Err((reason, error)) => {
                        log::warn!("{b:?} renderer unavailable ({reason:?}): {error}");
                        if !self.plan.advance(reason) {
                            return Err(error);
                        }
                    }
                },
            }
        };
        log::info!(
            "renderer {:?} (preference {:?}, CPU adapter {}, failed {:?})",
            self.plan.status.active,
            self.plan.preference,
            self.plan.status.software_adapter,
            self.plan.status.failures
        );
        self.app.renderer_changed(self.plan.status.clone());
        win.request_redraw();
        self.active = Some((win, surface));
        Ok(())
    }

    fn pointer_owner(&self) -> Option<PointerKind> {
        self.captured
            .as_ref()
            .map(|c| c.owner)
            .or_else(|| self.input.owner())
    }

    fn cancel_capture(&mut self) -> bool {
        let Some(mut capture) = self.captured.take() else {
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
        if let Some(manual) = &self.manual {
            manual
                .requested
                .store(true, std::sync::atomic::Ordering::Release);
            return;
        }
        if let Some((win, _)) = &self.active {
            if self.repaint.local {
                self.repaint.pending.set(true);
            } else {
                win.request_redraw();
            }
        }
    }

    fn blur(&mut self, target: T::Action) {
        self.app.event(target, Event::Input(Input::Blur));
        self.request_redraw();
    }

    fn window_focus(&mut self, focused: bool) {
        // The first notification can be a loss. Surface and input resets
        // are not themselves focus transitions.
        if self.focused == Some(focused) {
            return;
        }
        self.focused = Some(focused);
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
            self.window_focus(true);
        } else {
            self.focus_lost();
            self.refresh_feedback();
        }
    }

    fn reset_input(&mut self) {
        let redraw = self.cancel_capture() || self.pending_scroll != PendingScroll::None;
        let redraw = self.cancel_senses() || redraw;
        if let Some((_, editor)) = self.app.editor() {
            editor.release_pointer();
        }
        // A resize does not release held keys. Android has no separate
        // modifier event to restore them after the gesture reset.
        #[cfg(target_os = "android")]
        let modifiers = self.input.modifiers;
        self.input = InputState::default();
        #[cfg(target_os = "android")]
        {
            self.input.modifiers = modifiers;
        }
        self.pending_scroll = PendingScroll::None;
        #[cfg(not(target_os = "android"))]
        {
            self.caption_press = None;
        }
        if redraw {
            self.request_redraw();
        }
    }

    /// Tells the application what its window became, once per change.
    fn report_window(&mut self, state: WindowState) {
        if self.window != Some(state) {
            self.window = Some(state);
            if self.app.window_changed(&state) {
                self.request_redraw();
            }
        }
    }
    fn reconcile_targets(&mut self) -> bool {
        self.input.reconcile(&self.scene);
        self.captured
            .as_ref()
            .is_some_and(|c| !self.scene.has_target(c.target))
            && self.cancel_capture()
    }

    fn detach(&mut self) {
        self.repaint.presented = None;
        self.repaint.pending.set(false);
        self.active = None;
        #[cfg(not(target_os = "android"))]
        {
            self.ime_area = None;
        }
        self.reset_input();
        self.due = None;
    }
    fn compose(&mut self) -> Option<(u32, u32, f32, timing::Frame)> {
        let (win, _) = self.active.as_ref()?;
        #[cfg(target_os = "android")]
        win.clear_redraw();
        self.due = None;
        let size = win.surface_size();
        let (w, h) = (size.width, size.height);
        if w == 0 || h == 0 {
            self.repaint.presented = None;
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
            state.focused = self.focused.unwrap_or(false);
            self.report_window(state);
        }
        let now = self.now();
        let mut clock = timing::Frame::start(now);
        let (scale, corrective) = self.compose_content(content, dpi, now);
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
        self.dpi = dpi;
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
        let feedback = self.input.feedback(&self.scene);
        self.scene.reset_at(bounds, now);
        self.scene.ui_scale = zoom;
        self.scene.system_scale = self.dpi;
        self.scene.feedback = feedback;
        self.input.kinetic.step(now, |target, dy| {
            self.app.event(target, Event::Scroll(Scroll::Pixels(dy)))
        });
        if let Some((_, editor)) = self.app.editor() {
            editor.bounds = Rect::default();
            editor.unclipped = Rect::default();
        }
        if let Some(delay) = self.app.render(&mut self.scene, bounds) {
            self.scene.request_frame_in(delay);
        }
        let cancelled = self.reconcile_targets();
        let cancelled = self.reconcile_senses() || cancelled;
        if self.input.kinetic.flying() {
            self.scene.request_frame_in(Duration::from_millis(8));
        }
        self.due = Self::frame_deadline(&self.scene);
        // A layout change can move a control under a stationary mouse.
        cancelled || self.input.feedback(&self.scene) != feedback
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
        if self.manual.is_some() {
            // Input requests a frame; only Headless::frame actually composes it.
            self.request_redraw();
            return Ok(());
        }
        self.repaint.pending.set(false);
        self.in_frame(Self::draw_frame)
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
                if let Some((win, _)) = &self.active {
                    let win = win.clone();
                    self.detach();
                    self.attach(win)?;
                }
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
        self.pending_scroll = PendingScroll::None;
        let Some((w, h, scale, mut clock)) = self.compose() else {
            return Ok(());
        };
        let Some((win, surface)) = &mut self.active else {
            return Ok(());
        };
        #[cfg(target_os = "android")]
        if let Some(ime) = &mut self.ime {
            ime.route_back(self.scene.key_target(crate::Key::Back).is_some())
                .map_err(|e| e.to_string())?;
            match android_editor(&mut self.app, &self.scene) {
                AndroidEditor::Active(editor) => editor.sync(ime, scale)?,
                AndroidEditor::Pending => {}
                AndroidEditor::Hide => ime.hide().map_err(|e| e.to_string())?,
            }
        }
        #[cfg(not(target_os = "android"))]
        {
            use winit::{
                dpi::LogicalPosition,
                window::{ImeCapabilities, ImeEnableRequest, ImeRequest, ImeRequestData},
            };
            let area = self
                .app
                .editor()
                .map(|(_, editor)| editor.caret())
                .filter(|r| r.w > 0. && r.h > 0.)
                .map(|r| {
                    let z = self.scene.ui_scale;
                    Rect::new(r.x * z, r.y * z, r.w * z, r.h * z)
                });
            if area != self.ime_area {
                let request = if let Some(r) = area {
                    let data = ImeRequestData::default().with_cursor_area(
                        LogicalPosition::new(r.x, r.y).into(),
                        LogicalSize::new(r.w, r.h).into(),
                    );
                    if self.ime_area.is_some() {
                        ImeRequest::Update(data)
                    } else {
                        ImeRequest::Enable(
                            ImeEnableRequest::new(ImeCapabilities::new().with_cursor_area(), data)
                                .expect("cursor area supplied"),
                        )
                    }
                } else {
                    ImeRequest::Disable
                };
                let _ = win.request_ime_update(request);
                self.ime_area = area;
            }
        }
        self.raster.prepare(&self.scene, scale);
        // A start-aligned label can first discover a pending face in preparation,
        // after composition has already chosen the next deadline.
        if self.scene.fonts_pending() {
            self.due = Self::frame_deadline(&self.scene);
        }
        clock.lap();
        let result =
            self.repaint
                .present((w, h, scale), self.raster.damage, |full| match surface {
                    #[cfg(target_os = "android")]
                    Surface::AndroidCpu(s) => {
                        // Android always posts; its native buffer owns the repair region.
                        let _ = full;
                        s.draw(&win.native, &self.raster, w, h, scale, clock)
                            .map(|()| true)
                    }
                    #[cfg(not(target_os = "android"))]
                    Surface::Cpu(s, history, alpha) => {
                        s.resize(w.try_into().unwrap(), h.try_into().unwrap())
                            .map_err(|e| e.to_string())?;
                        let mut buf = s.buffer_mut().map_err(|e| e.to_string())?;
                        clock.lap();
                        let regions = history.advance(self.raster.damage, buf.age(), w, h, scale);
                        let regions = self.raster.replay_regions(regions, w, h);
                        self.raster.software_regions(&mut buf, w, h, regions);
                        if *alpha {
                            self.raster.cut(&mut buf, w, h, regions);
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
                    Surface::Gpu(g) => g.draw(&self.raster, w, h, clock),
                });
        if let Err(error) = result {
            if !matches!(surface, Surface::Gpu(_)) {
                return Err(error);
            }
            log::warn!("{:?} presentation failed: {error}", self.plan.status.active);
            if !self.plan.advance(RendererFailure::Presentation) {
                return Err(error);
            }
            let win = win.clone();
            self.detach();
            self.attach(win)?;
        }
        Ok(())
    }

    #[cfg(not(target_os = "android"))]
    fn sync_targets(&mut self) {
        if self.manual.is_none() && self.pending_scroll != PendingScroll::None {
            // A second event may target a different row or nested viewport.
            // Refresh the map before the current input batch is presented.
            let _ = self.compose();
        }
    }

    #[cfg(not(target_os = "android"))]
    fn wheel(&mut self, delta: Point, precise: bool) -> bool {
        self.sync_targets();
        let Some(point) = self.input.mouse else {
            return false;
        };
        let handled = self.wheel_at(point, delta, precise);
        if handled {
            self.pending_scroll = PendingScroll::Wheel;
        }
        handled
    }

    // Both native routes offer raw travel first, then project it once onto the scroll region.
    fn wheel_at(&mut self, point: Point, delta: Point, precise: bool) -> bool {
        if let Some(target) = self.scene.wheel_target(point.0, point.1)
            && self.app.event(
                target,
                Event::Wheel {
                    point,
                    delta,
                    precise,
                    modifiers: self.input.modifiers,
                },
            )
        {
            self.input.cancel_press();
            self.refresh_feedback();
            return true;
        }
        // Let explicit horizontal wheel input and Shift+vertical wheel reach
        // horizontal controls, but never let a small cross-axis drift decide.
        let wanted = if self.input.modifiers.shift() && delta.0 == 0. {
            ScrollAxis::Horizontal
        } else {
            self.app.gestures().scroll_axis(delta)
        };
        let (id, axis, scale) = {
            let mut candidates = self.scene.scroll_regions_at(point.0, point.1);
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
        self.input.cancel_press();
        self.refresh_feedback();
        self.app.event(id, Event::Scroll(by))
    }
    #[cfg(not(target_os = "android"))]
    fn keyboard_input(&mut self, event: &KeyEvent) -> Option<Command<T::Action>> {
        let stroke = keystroke(event, self.input.modifiers);
        self.key_input(
            &stroke,
            event.state.is_pressed(),
            logical_key(&stroke, event.physical_key),
        )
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
        if self.input.modifiers != mods {
            self.input.modifiers = mods;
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
        self.input
            .navigation(&self.scene, key?, stroke.repeat)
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
        if self.input.feedback(&self.scene) != self.scene.feedback {
            self.request_redraw();
        }
    }

    /// A secondary press at `point` (scene units) goes to the target under it, unless a gesture holds the pointer.
    /// Returns whether the application took it.
    #[cfg(not(target_os = "android"))]
    fn secondary(&mut self, point: (f32, f32)) -> bool {
        if self.captured.is_some() || self.pointer_owner().is_some() {
            return false;
        }
        let Some(target) = self.scene.target(point.0, point.1) else {
            return false;
        };
        self.app.event(target, Event::Secondary { point })
    }

    fn dispatch(&mut self, event: Interaction<T::Action>) -> Result<(), String> {
        self.dispatch_at(event, self.now().saturating_duration_since(self.origin))
    }
    fn dispatch_at(&mut self, event: Interaction<T::Action>, at: Duration) -> Result<(), String> {
        // A hold belongs to one press: travel past the slop, the release or the departure of that pointer ends it
        // before the event is routed, and only a press that nothing captured arms the next one.
        let owner = self.pointer_owner();
        if owner.is_none() && matches!(event, Interaction::Press(..)) {
            self.input.tuning = self.app.gestures();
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
            && self.captured.is_none()
            && self.input.owner() == Some(kind)
        {
            self.arm_hold(kind, pos);
        }
        if self.hover(self.input.mouse, true) {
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
        if self.captured.is_none()
            && let Interaction::Move(kind, pos) | Interaction::Release(kind, pos) = event
            && let Some((target, drag)) = self.input.drag_offer(kind, pos)
            && self.app.event(target, Event::Drag(drag))
        {
            // Deliver the crossing update too, through the ordinary capture path.
            // On decline the original press is still intact for scroll and swipe.
            self.input.cancel_press();
            self.captured = Some(Capture {
                owner: kind,
                target,
                drag,
            });
            started = true;
        }
        if let Some(capture) = &mut self.captured
            && let Interaction::Move(_, pos) | Interaction::Release(_, pos) = event
        {
            let z = self.scene.ui_scale;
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
                    self.input.mouse = Some(pos);
                }
                self.captured = None;
            }
            return if handled || started {
                self.draw()
            } else {
                Ok(())
            };
        }
        let cmd = match event {
            Interaction::Press(kind, pos) => {
                match self.pending_scroll {
                    PendingScroll::Drag => self.draw()?,
                    #[cfg(not(target_os = "android"))]
                    PendingScroll::Wheel => self.sync_targets(),
                    PendingScroll::None => {}
                }
                // Direction is not known yet. Record the time at zero travel,
                // and arrest a fling even through a strip over the moving page.
                let under = self
                    .scene
                    .scroll_gestures_at(pos.0, pos.1)
                    .map(|(id, _, _)| id);
                let stop = self.input.kinetic.begin(at, 0., under);
                if stop && matches!(kind, PointerKind::Touch(_)) {
                    // A touch arrests a fling; it must not activate a control
                    // sliding under the finger. A subsequent drag still works.
                    self.input.press(&self.scene, kind, pos);
                    self.input.suppress_tap(true);
                    self.refresh_feedback();
                    return Ok(());
                }
                if let Some((target, editor)) = self.app.editor() {
                    if editor.contains(pos) {
                        editor.dragging = true;
                        // Android needs the pointer owner until Up, independent
                        // of any scroll region under the editor.
                        self.input.press(&self.scene, kind, pos);
                        self.input.suppress_tap(false);
                        editor.place_at(pos, false);
                        return self.draw();
                    }
                    self.blur(target);
                }
                let mut deferred = None;
                if let Some(hit) = self.scene.pointer_target(pointer(kind), pos.0, pos.1) {
                    let (target, bounds, policy) = (hit.action, hit.bounds, hit.offer);
                    let z = self.scene.ui_scale;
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
                        self.captured = Some(Capture {
                            owner: kind,
                            target,
                            drag,
                        });
                        return self.draw();
                    }
                }
                self.input.press(&self.scene, kind, pos);
                if let Some((policy, drag)) = deferred {
                    self.input.defer_drag(policy, drag);
                }
                self.refresh_feedback();
                return Ok(());
            }
            Interaction::Move(kind, pos) => {
                if let Some((_, editor)) = self.app.editor().filter(|(_, e)| e.dragging) {
                    editor.place_at(pos, true);
                    return self.draw();
                }
                if let Some((a, delta)) = self.input.motion(kind, pos)
                    && self.app.event(a, Event::Scroll(delta))
                {
                    if matches!(kind, PointerKind::Touch(_)) {
                        self.input.record_scroll(at, a);
                    }
                    self.pending_scroll = PendingScroll::Drag;
                    self.request_redraw();
                } else {
                    self.refresh_feedback();
                }
                return Ok(());
            }
            Interaction::Leave(kind, pos) => {
                if let (Some(capture), Some((x, y))) = (&mut self.captured, pos) {
                    let z = self.scene.ui_scale;
                    capture.drag.point = (x * z, y * z);
                    capture.drag.time = at;
                }
                self.input.kinetic = Default::default();
                if self.cancel_capture() {
                    return self.draw();
                }
                if let Some((_, editor)) = self.app.editor() {
                    editor.release_pointer();
                }
                self.input.leave(kind);
                self.refresh_feedback();
                return Ok(());
            }
            Interaction::Release(kind, pos) => {
                if let Some((_, editor)) = self.app.editor().filter(|(_, e)| e.dragging) {
                    editor.release_pointer();
                    self.input.cancel_press();
                    return Ok(());
                }
                let swipe = self.input.swipe(kind, pos);
                if let Some((target, dx)) = swipe
                    && self.app.event(target, Event::Swipe { dx })
                {
                    self.input.cancel_press();
                    return self.draw();
                }
                if matches!(kind, PointerKind::Touch(_))
                    && swipe.is_none()
                    && self
                        .input
                        .kinetic
                        .lift(at, self.now(), |target| self.app.scroll_physics(target))
                {
                    self.request_redraw();
                }
                let Some(action) = self.input.release(&self.scene, kind, pos) else {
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
        self.input.cancel_press();
        let handled = match cmd {
            Command::Focus(action) => {
                if let Some((target, _)) = self.app.editor() {
                    self.blur(target);
                }
                self.input.focus(action);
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

/// Files held over the window: the transfer the platform names them by, where they are, and the read a drop began.
#[cfg(not(target_os = "android"))]
struct FileDrag {
    id: winit::data_transfer::DataTransferId,
    point: Point,
    fetch: Option<winit::event_loop::AsyncRequestSerial>,
}

#[cfg(not(target_os = "android"))]
fn window_level(level: WindowLevel) -> winit::window::WindowLevel {
    match level {
        WindowLevel::Normal => winit::window::WindowLevel::Normal,
        WindowLevel::AlwaysOnTop => winit::window::WindowLevel::AlwaysOnTop,
    }
}

#[cfg(not(target_os = "android"))]
fn resize_direction(edge: ResizeEdge) -> winit::window::ResizeDirection {
    use winit::window::ResizeDirection as To;
    match edge {
        ResizeEdge::North => To::North,
        ResizeEdge::South => To::South,
        ResizeEdge::East => To::East,
        ResizeEdge::West => To::West,
        ResizeEdge::NorthEast => To::NorthEast,
        ResizeEdge::NorthWest => To::NorthWest,
        ResizeEdge::SouthEast => To::SouthEast,
        ResizeEdge::SouthWest => To::SouthWest,
    }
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
fn cursor_icon(cursor: Cursor) -> winit::cursor::CursorIcon {
    use winit::cursor::CursorIcon as To;
    match cursor {
        Cursor::Pointer => To::Pointer,
        Cursor::Text => To::Text,
        Cursor::Grab => To::Grab,
        Cursor::Grabbing => To::Grabbing,
        Cursor::Move => To::Move,
        Cursor::NotAllowed => To::NotAllowed,
        Cursor::Crosshair => To::Crosshair,
        Cursor::Wait => To::Wait,
        Cursor::Progress => To::Progress,
        Cursor::Help => To::Help,
        Cursor::ResizeHorizontal => To::EwResize,
        Cursor::ResizeVertical => To::NsResize,
        Cursor::ResizeFalling => To::NwseResize,
        Cursor::ResizeRising => To::NeswResize,
        // `Default`, and a shape a later scene names that this host does not know yet.
        _ => To::Default,
    }
}

#[cfg(not(target_os = "android"))]
impl<T: Render> Host<T> {
    /// The edge of an undecorated window a point is on, when the window can be resized from there: the border the
    /// scene asked for, or five units around a caption the application paints.
    fn resize_edge(&self, (x, y): Point) -> Option<ResizeEdge> {
        let border = match self.scene.window_border() {
            asked if asked > 0. => asked,
            _ if self.app.caption_height().is_some() => 5.,
            _ => return None,
        };
        let state = self
            .window
            .filter(|state| self.options.resizable && !state.maximized && !state.fullscreen)?;
        let zoom = self.scene.ui_scale;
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
        let Some(win) = self.active.as_ref().map(|(win, _)| win.clone()) else {
            return false;
        };
        if let Some(edge) = self.resize_edge(pos) {
            let _ = win.drag_resize_window(resize_direction(edge));
            return true;
        }
        let (x, y) = pos;
        let caption = self
            .app
            .caption_height()
            .is_some_and(|height| y < height && self.scene.target(x, y).is_none());
        if !caption && !self.scene.window_drag_at(x, y) {
            self.caption_press = None;
            return false;
        }
        let now = self.now();
        let tuning = self.app.gestures();
        if self.caption_press.take().is_some_and(|(t, (a, b))| {
            tuning
                .double_press
                .is_some_and(|within| now.saturating_duration_since(t) < within)
                && (x - a).hypot(y - b) <= tuning.travel()
        }) {
            if self.options.resizable {
                self.set_maximized(&win, !self.maximized(&win));
            }
        } else {
            self.caption_press = Some((now, pos));
            let _ = win.drag_window();
        }
        true
    }

    /// Gives the window the pointer shape the scene asks for under the mouse.
    fn sync_cursor(&mut self) {
        let cursor = self.input.mouse.map_or(Cursor::Default, |(x, y)| {
            self.resize_edge((x, y))
                .map(edge_cursor)
                .or_else(|| self.scene.cursor_at(x, y))
                .unwrap_or_default()
        });
        if cursor != self.cursor
            && let Some((win, _)) = &self.active
        {
            self.cursor = cursor;
            win.set_cursor(cursor_icon(cursor).into());
        }
    }

    /// Reads the window's state from the platform and tells the application when it changed. Some of these
    /// questions are a round trip to the display server, so this follows the events that can change the answer
    /// rather than every frame.
    /// Whether the window is maximized. On macOS the system answers only for a window with a title bar and a
    /// resizable frame; for any other, winit gives the window both for a moment, which resizes it and reports
    /// the resize. Asked from the handler of that report, the question would be asked for ever and the window
    /// would never be drawn. There the answer is what this host last asked for.
    fn maximized(&self, win: &Win) -> bool {
        #[cfg(target_os = "macos")]
        if !(win.is_decorated() && win.is_resizable()) {
            return self.zoomed.get();
        }
        win.is_maximized()
    }

    fn set_maximized(&self, win: &Win, maximized: bool) {
        #[cfg(target_os = "macos")]
        self.zoomed.set(maximized);
        win.set_maximized(maximized);
    }

    fn sync_window(&mut self) {
        let Some((win, _)) = &self.active else { return };
        let scale = win.scale_factor() as f32;
        let size = win.surface_size();
        let state = WindowState {
            size: (size.width as f32 / scale, size.height as f32 / scale),
            position: win.outer_position().ok().map(|p| (p.x, p.y)),
            scale,
            maximized: self.maximized(win),
            minimized: win.is_minimized().unwrap_or(false),
            fullscreen: win.fullscreen().is_some(),
            focused: self.focused.unwrap_or(false),
            visible: !self.occluded && win.is_visible().unwrap_or(true),
        };
        self.report_window(state);
    }

    fn command(&mut self, el: &dyn ActiveEventLoop, command: WindowCommand) {
        use winit::{dpi::PhysicalPosition, monitor::Fullscreen, window::UserAttentionType};
        let Some((win, _)) = &self.active else { return };
        match command {
            WindowCommand::Minimize => win.set_minimized(true),
            WindowCommand::ToggleMaximize => self.set_maximized(win, !self.maximized(win)),
            WindowCommand::Close => el.exit(),
            WindowCommand::Maximize(maximized) => self.set_maximized(win, maximized),
            WindowCommand::Fullscreen(fullscreen) => {
                win.set_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None)));
            }
            WindowCommand::Visible(visible) => win.set_visible(visible),
            WindowCommand::Focus => win.focus_window(),
            WindowCommand::Attention => {
                win.request_user_attention(Some(UserAttentionType::Informational));
            }
            WindowCommand::Size(width, height) => {
                let _ = win.request_surface_size(LogicalSize::new(width, height).into());
            }
            WindowCommand::Position(x, y) => {
                win.set_outer_position(PhysicalPosition::new(x, y).into());
            }
            WindowCommand::Level(level) => win.set_window_level(window_level(level)),
            WindowCommand::Drag => {
                let _ = win.drag_window();
            }
            WindowCommand::Resize(edge) => {
                let _ = win.drag_resize_window(resize_direction(edge));
            }
        }
        win.request_redraw();
    }

    /// Asks the application whether files held at a point would be taken there, or tells it they left (`None`).
    fn files_hover(&mut self, at: Option<Point>) -> bool {
        let answer = self.app.files_hovered(at.map(FileHover::new));
        let wanted = at.is_some() && answer;
        // An accepted point is drawn, and so is the frame in which acceptance ends.
        if answer || self.files_wanted {
            self.request_redraw();
        }
        self.files_wanted = wanted;
        wanted
    }

    /// Ends a hover the application accepted with the paths that were dropped; a drop that named no local file is
    /// files that left.
    fn files_drop(&mut self, paths: &[std::path::PathBuf], point: Point) {
        if paths.is_empty() {
            self.files_hover(None);
            return;
        }
        self.files_wanted = false;
        self.app.files_dropped(paths, point);
        self.request_redraw();
    }

    fn files_at(&mut self, el: &dyn ActiveEventLoop, point: Point) {
        use winit::event_loop::DndAction;
        let Some(files) = &mut self.files else { return };
        files.point = point;
        let id = files.id;
        let actions: &[DndAction] = if self.files_hover(Some(point)) {
            &[DndAction::Copy]
        } else {
            &[]
        };
        let _ = el.set_valid_dnd_actions(id, actions);
    }

    /// Files dragged over the window. The platform names them only after the drop, by a read that answers later:
    /// until then the application is asked about the point alone, and a drop it did not accept is never read.
    fn file_event(&mut self, el: &dyn ActiveEventLoop, event: WindowEvent, scale: f32) {
        use winit::data_transfer::TypeHint;
        let at = |p: winit::dpi::PhysicalPosition<f64>| (p.x as f32 / scale, p.y as f32 / scale);
        let ours = |files: &Option<FileDrag>, id| {
            files
                .as_ref()
                .is_some_and(|files| files.id == id && files.fetch.is_none())
        };
        match event {
            WindowEvent::DragEntered { id, position } => {
                if self.files.take().is_some() {
                    self.files_hover(None);
                }
                if !el
                    .data_transfer(id)
                    .is_ok_and(|data| data.has_type(&TypeHint::UriList))
                {
                    let _ = el.set_valid_dnd_actions(id, &[]);
                    return;
                }
                self.files = Some(FileDrag {
                    id,
                    point: (0., 0.),
                    fetch: None,
                });
                if let Some(position) = position {
                    self.files_at(el, at(position));
                }
            }
            WindowEvent::DragPosition { id, position, .. } if ours(&self.files, id) => {
                self.files_at(el, at(position));
            }
            WindowEvent::DragDropped { id, .. } if ours(&self.files, id) => {
                let fetch = self
                    .files_wanted
                    .then(|| el.fetch_data_transfer(id, &TypeHint::UriList).ok())
                    .flatten();
                match (&mut self.files, fetch) {
                    (Some(files), Some(serial)) => files.fetch = Some(serial),
                    _ => {
                        self.files = None;
                        self.files_hover(None);
                    }
                }
            }
            WindowEvent::DragLeft { id } if ours(&self.files, id) => {
                self.files = None;
                self.files_hover(None);
            }
            WindowEvent::DataTransferReceived { id, serial, value }
                if self
                    .files
                    .as_ref()
                    .is_some_and(|files| files.id == id && files.fetch == Some(serial)) =>
            {
                let uris = match value.try_as_uris() {
                    // The rest of the list is still arriving; the platform sends this event again.
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return,
                    answer => answer.unwrap_or_default(),
                };
                let point = self.files.take().map_or((0., 0.), |files| files.point);
                let paths: Vec<_> = uris.iter().filter_map(|uri| file_uri_path(uri)).collect();
                self.files_drop(&paths, point);
            }
            _ => {}
        }
    }

    fn window_input(&mut self, el: &dyn ActiveEventLoop, event: WindowEvent) -> Result<(), String> {
        self.repaint.window_event(&event);
        let Some(w) = self.active.as_ref().map(|(w, _)| w.clone()) else {
            return Ok(());
        };
        let scale = w.scale_factor() as f32 * self.scene.ui_scale;
        let at = |p: winit::dpi::PhysicalPosition<f64>| (p.x as f32 / scale, p.y as f32 / scale);
        // Every contact is a touch before it is a pointer: the application or a two-contact gesture may take it,
        // and then it presses, scrolls and drags nothing.
        let taken = match &event {
            WindowEvent::PointerButton {
                position,
                state,
                button: ButtonSource::Touch { finger_id, .. },
                ..
            } => {
                let phase = if state.is_pressed() {
                    TouchPhase::Start
                } else {
                    TouchPhase::End
                };
                self.touch(finger_id.into_raw(), phase, at(*position))
            }
            WindowEvent::PointerMoved {
                position,
                source: PointerSource::Touch { finger_id, .. },
                ..
            } => self.touch(finger_id.into_raw(), TouchPhase::Move, at(*position)),
            // A contact that leaves while it is still down was taken away by the platform.
            WindowEvent::PointerLeft {
                kind: PointerKind::Touch(finger),
                position,
                ..
            } => {
                let id = finger.into_raw();
                self.touch_place(id).is_some_and(|last| {
                    self.touch(id, TouchPhase::Cancel, position.map_or(last, at))
                })
            }
            _ => false,
        };
        if taken {
            return Ok(());
        }
        match event {
            WindowEvent::CloseRequested => {
                el.exit();
                Ok(())
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::SurfaceResized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                w.request_redraw();
                self.reset_input();
                self.sync_window();
                Ok(())
            }
            WindowEvent::Moved(_) => {
                self.sync_window();
                Ok(())
            }
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
                if !occluded {
                    w.request_redraw();
                }
                self.sync_window();
                Ok(())
            }
            WindowEvent::Focused(focused) => {
                self.focus(focused);
                self.sync_window();
                Ok(())
            }
            // Desktop cancellation keeps the last point delivered to the drag target.
            WindowEvent::PointerLeft { kind, .. } => self.dispatch(Interaction::Leave(kind, None)),
            WindowEvent::PointerEntered {
                kind: PointerKind::Mouse,
                position,
                ..
            } => self.dispatch(Interaction::Move(PointerKind::Mouse, at(position))),
            WindowEvent::PointerMoved {
                position,
                primary: true,
                source,
                ..
            } => self.dispatch(Interaction::Move(source.into(), at(position))),
            WindowEvent::MouseWheel { delta, .. } => {
                if let Some((travel, precise)) = wheel(delta, scale) {
                    self.wheel(travel, precise);
                }
                Ok(())
            }
            WindowEvent::PinchGesture { delta, phase, .. } => {
                if self.pad_gesture(false, gesture_phase(phase), delta as f32) {
                    self.request_redraw();
                }
                Ok(())
            }
            // The platform counts degrees anticlockwise; a scene turns clockwise, in radians.
            WindowEvent::RotationGesture { delta, phase, .. } => {
                if self.pad_gesture(true, gesture_phase(phase), -delta.to_radians()) {
                    self.request_redraw();
                }
                Ok(())
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.input.modifiers = modifiers(mods.state());
                if self.app.modifiers_changed(self.input.modifiers) {
                    self.request_redraw();
                }
                Ok(())
            }
            WindowEvent::Ime(event) => {
                let Some((target, editor)) = self.app.editor() else {
                    return Ok(());
                };
                editor.ime(event);
                self.app.event(target, Event::Input(Input::Type));
                self.draw()
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => match self.keyboard_input(&event) {
                Some(cmd) => self.dispatch(Interaction::Command(cmd)),
                None => Ok(()),
            },
            WindowEvent::PointerButton {
                position,
                state: ElementState::Pressed,
                button: ButtonSource::Mouse(MouseButton::Right),
                ..
            } => {
                if self.secondary(at(position)) {
                    self.draw()
                } else {
                    Ok(())
                }
            }
            WindowEvent::PointerButton {
                position,
                state,
                primary: true,
                button,
                ..
            } => {
                let Some(kind) = primary_pointer(button) else {
                    return Ok(());
                };
                let pos = at(position);
                if state == ElementState::Pressed {
                    if self.frame_press(pos) {
                        return Ok(());
                    }
                    self.dispatch(Interaction::Press(kind, pos))
                } else {
                    self.dispatch(Interaction::Release(kind, pos))
                }
            }
            event @ (WindowEvent::DragEntered { .. }
            | WindowEvent::DragPosition { .. }
            | WindowEvent::DragDropped { .. }
            | WindowEvent::DragLeft { .. }
            | WindowEvent::DataTransferReceived { .. }) => {
                self.file_event(el, event, scale);
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

#[cfg(not(target_os = "android"))]
fn gesture_phase(phase: winit::event::TouchPhase) -> GesturePhase {
    match phase {
        winit::event::TouchPhase::Started => GesturePhase::Start,
        winit::event::TouchPhase::Moved => GesturePhase::Update,
        winit::event::TouchPhase::Ended => GesturePhase::End,
        winit::event::TouchPhase::Cancelled => GesturePhase::Cancel,
    }
}

#[cfg(not(target_os = "android"))]
impl<T: Render> ApplicationHandler for Host<T> {
    fn can_create_surfaces(&mut self, el: &dyn ActiveEventLoop) {
        if self.active.is_none()
            && let Err(e) = self.open(el)
        {
            self.error.replace(Some(e));
            el.exit();
        }
    }
    fn destroy_surfaces(&mut self, _: &dyn ActiveEventLoop) {
        self.detach();
    }
    fn proxy_wake_up(&mut self, _: &dyn ActiveEventLoop) {
        self.request_redraw();
    }
    fn about_to_wait(&mut self, el: &dyn ActiveEventLoop) {
        // X11 delivers all queued Exposes before this point. Only work not already
        // consumed by a real RedrawRequested remains. Other systems retain native pacing.
        // A timer wake is already our turn to draw. Do not send an elapsed deadline
        // through a second event-loop iteration before starting the animation frame.
        let local = self.repaint.pending.get()
            || (self.repaint.local && self.due.is_some_and(|due| due <= self.now()));
        if (local || self.pending_scroll == PendingScroll::Wheel)
            && let Err(e) = self.draw()
        {
            self.error.replace(Some(e));
            el.exit();
            return;
        }
        if local {
            self.sync_after_event(el);
        }
        // A press that rested long enough becomes a hold here, where no input is waiting to contradict it.
        if self.poll_hold()
            && let Err(e) = self.draw()
        {
            self.error.replace(Some(e));
            el.exit();
            return;
        }
        if !self.repaint.local
            && self.due.is_some_and(|due| due <= self.now())
            && self.active.is_some()
        {
            self.due = None;
            self.request_redraw();
        }
        let next = [self.due, self.hold_due()].into_iter().flatten().min();
        el.set_control_flow(match next {
            _ if self.repaint.pending.get() => ControlFlow::Poll,
            Some(at) if self.active.is_some() => ControlFlow::WaitUntil(at),
            _ => ControlFlow::Wait,
        });
    }
    fn window_event(&mut self, el: &dyn ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.active.as_ref().is_none_or(|(w, _)| w.id() != id) {
            return;
        }
        let result = self.window_input(el, event);
        self.sync_after_event(el);
        if let Err(e) = result {
            self.error.replace(Some(e));
            el.exit();
        }
    }
}

#[cfg(not(target_os = "android"))]
impl<T: Render> Host<T> {
    fn sync_after_event(&mut self, el: &dyn ActiveEventLoop) {
        self.sync_cursor();
        // A frame may ask for several things of its window; an application that never stops asking is not let
        // to hold the loop.
        let mut commanded = false;
        for _ in 0..8 {
            let Some(command) = self.app.take_window_command() else {
                break;
            };
            self.command(el, command);
            commanded = true;
        }
        if let Some(title) = self.app.take_window_title()
            && let Some((win, _)) = &self.active
        {
            win.set_title(&title);
        }
        if commanded {
            self.sync_window();
        }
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
    #[cfg(not(target_os = "android"))]
    let el = EventLoop::builder().build().map_err(|e| e.to_string())?;
    let host = Host::new(options, app);
    #[cfg(target_os = "android")]
    {
        android::run(host, android)
    }
    #[cfg(not(target_os = "android"))]
    {
        let mut host = host;
        let error = host.error.clone();
        let proxy = el.create_proxy();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || proxy.wake_up());
        host.app.mounted(Redraw(Arc::downgrade(&wake)));
        el.run_app(Box::new(host)).map_err(|e| e.to_string())?;
        error.take().map_or(Ok(()), Err)
    }
}
