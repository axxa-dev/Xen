use crate::input::{Command, Input as InputState, Point};
#[cfg(not(target_os = "android"))]
use crate::input::{logical_key, primary_pointer, wheel};
use crate::{gpu::Gpu, *};
use std::{sync::Arc, time::Instant};
use winit::event::PointerKind;
#[cfg(not(target_os = "android"))]
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ButtonSource, ElementState, KeyEvent, MouseButton, WindowEvent},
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
    stroke
}

enum Interaction<A> {
    Press(PointerKind, Point),
    Move(PointerKind, Point),
    Release(PointerKind, Point),
    Leave(PointerKind, Option<Point>),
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
    Cpu(softbuffer::Surface<Win, Win>, crate::damage::History),
    Gpu(Box<Gpu>),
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
    title: String,
    #[cfg(not(target_os = "android"))]
    caption_press: Option<(Instant, Point)>,
    plan: renderer::Plan,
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
    fn new(title: &str, preference: Renderer, app: T) -> Self {
        #[cfg(target_os = "android")]
        let _ = title; // The system obtains the Activity label from the manifest.
        let scene = Scene::default();
        Self {
            app,
            origin: scene.now(),
            #[cfg(not(target_os = "android"))]
            manual: None,
            #[cfg(not(target_os = "android"))]
            title: title.into(),
            #[cfg(not(target_os = "android"))]
            caption_press: None,
            plan: renderer::Plan::new(preference),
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
        let win: Win = Arc::from(
            el.create_window(
                WindowAttributes::default()
                    .with_title(&self.title)
                    .with_decorations(self.app.caption_height().is_none())
                    .with_surface_size(LogicalSize::new(980., 720.))
                    .with_min_surface_size(LogicalSize::new(340., 560.)),
            )
            .map_err(|e| e.to_string())?,
        );
        self.attach(win)
    }

    fn attach(&mut self, win: Win) -> Result<(), String> {
        let surface = loop {
            match self.plan.status.active {
                #[cfg(target_os = "android")]
                Backend::Software => break Surface::AndroidCpu(Default::default()),
                #[cfg(not(target_os = "android"))]
                Backend::Software => {
                    let cx = softbuffer::Context::new(win.clone()).map_err(|e| e.to_string())?;
                    break Surface::Cpu(
                        softbuffer::Surface::new(&cx, win.clone()).map_err(|e| e.to_string())?,
                        Default::default(),
                    );
                }
                b => match Gpu::new(win.clone(), b, self.plan.preference == Renderer::Auto) {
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
            win.request_redraw();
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

    fn reconcile_targets(&mut self) -> bool {
        self.input.reconcile(&self.scene);
        self.captured
            .as_ref()
            .is_some_and(|c| !self.scene.has_target(c.target))
            && self.cancel_capture()
    }

    fn detach(&mut self) {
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
            return None;
        }
        let dpi = win.scale_factor() as f32;
        let content = Rect::new(0., 0., w as f32, h as f32);
        #[cfg(target_os = "android")]
        let content = win.content(content);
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
        if self.input.kinetic.flying() {
            self.scene.request_frame_in(Duration::from_millis(8));
        }
        self.due = self
            .scene
            .next_frame()
            .and_then(|d| now.checked_add(d.max(Duration::from_millis(8))));
        // A layout change can move a control under a stationary mouse.
        cancelled || self.input.feedback(&self.scene) != feedback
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
        clock.lap();
        match surface {
            #[cfg(target_os = "android")]
            Surface::AndroidCpu(s) => s.draw(&win.native, &self.raster, w, h, scale, clock),
            #[cfg(not(target_os = "android"))]
            Surface::Cpu(s, history) => {
                s.resize(w.try_into().unwrap(), h.try_into().unwrap())
                    .map_err(|e| e.to_string())?;
                let mut buf = s.buffer_mut().map_err(|e| e.to_string())?;
                clock.lap();
                let regions = history.advance(self.raster.damage, buf.age(), w, h, scale);
                self.raster.software_regions(&mut buf, w, h, regions);
                clock.lap();
                win.pre_present_notify();
                // Expose requests can require a present even without scene changes.
                match regions.0.map(crate::damage::Damage::rect) {
                    [Some(a), Some(b)] => buf.present_with_damage(&[a, b]),
                    [Some(rect), None] | [None, Some(rect)] => buf.present_with_damage(&[rect]),
                    [None, None] => buf.present(),
                }
                .map_err(|e| e.to_string())?;
                clock.presented(false);
                Ok(())
            }
            Surface::Gpu(g) => match g.draw(&self.raster, w, h, clock) {
                Ok(()) => Ok(()),
                Err(error) => {
                    log::warn!("{:?} presentation failed: {error}", self.plan.status.active);
                    if !self.plan.advance(RendererFailure::Presentation) {
                        return Err(error);
                    }
                    let win = win.clone();
                    self.detach();
                    self.attach(win)
                }
            },
        }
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
    fn wheel(&mut self, delta: Scroll) -> bool {
        self.sync_targets();
        let Some(target) = self.input.hovered(&self.scene) else {
            return false;
        };
        self.input.cancel_press();
        self.refresh_feedback();
        // Clamp each step in order; opposite deltas do not cancel at a boundary.
        if self.app.event(target, Event::Scroll(delta)) {
            self.pending_scroll = PendingScroll::Wheel;
        }
        true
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
        if let Some(capture) = &mut self.captured
            && let Interaction::Move(_, pos) | Interaction::Release(_, pos) = event
        {
            let z = self.scene.ui_scale;
            let released = matches!(event, Interaction::Release(..));
            capture.drag.point = (pos.0 * z, pos.1 * z);
            capture.drag.phase = if released {
                DragPhase::End
            } else {
                DragPhase::Move
            };
            let handled = self.app.event(capture.target, Event::Drag(capture.drag));
            if released {
                self.captured = None;
            }
            return if handled { self.draw() } else { Ok(()) };
        }
        let cmd = match event {
            Interaction::Press(kind, pos) => {
                let under = self.scene.scroll_target(pos.0, pos.1);
                let stop = self.input.kinetic.begin(at, pos.1, under);
                match self.pending_scroll {
                    PendingScroll::Drag => self.draw()?,
                    #[cfg(not(target_os = "android"))]
                    PendingScroll::Wheel => self.sync_targets(),
                    PendingScroll::None => {}
                }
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
                if let Some((target, bounds)) = self.scene.target_with_bounds(pos.0, pos.1) {
                    let z = self.scene.ui_scale;
                    let drag = Drag {
                        phase: DragPhase::Start,
                        point: (pos.0 * z, pos.1 * z),
                        bounds: Rect::new(bounds.x * z, bounds.y * z, bounds.w * z, bounds.h * z),
                    };
                    if self.app.event(target, Event::Drag(drag)) {
                        self.captured = Some(Capture {
                            owner: kind,
                            target,
                            drag,
                        });
                        return self.draw();
                    }
                }
                self.input.press(&self.scene, kind, pos);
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
                        self.input.kinetic.moved(at, pos.1, a);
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
        if let Some((window, _)) = &self.active {
            window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, el: &dyn ActiveEventLoop) {
        // Only flush wheel input queued in this dispatch. Drag and animation
        // frames still follow the window's redraw notifications.
        if self.pending_scroll == PendingScroll::Wheel
            && let Err(e) = self.draw()
        {
            self.error.replace(Some(e));
            el.exit();
            return;
        }
        if let Some(t) = self.due
            && let Some((w, _)) = &self.active
        {
            if t > self.now() {
                el.set_control_flow(ControlFlow::WaitUntil(t));
                return;
            }
            self.due = None;
            w.request_redraw()
        }
        el.set_control_flow(ControlFlow::Wait)
    }
    fn window_event(&mut self, el: &dyn ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some((w, _)) = &self.active else { return };
        if w.id() != id {
            return;
        }
        let scale = w.scale_factor() as f32 * self.scene.ui_scale;
        let result = match event {
            WindowEvent::CloseRequested => return el.exit(),
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::SurfaceResized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                w.request_redraw();
                self.reset_input();
                return;
            }
            WindowEvent::Focused(focused) => {
                self.focus(focused);
                return;
            }
            // Desktop cancellation keeps the last point delivered to the drag target.
            WindowEvent::PointerLeft { kind, .. } => self.dispatch(Interaction::Leave(kind, None)),
            WindowEvent::PointerEntered {
                kind: PointerKind::Mouse,
                position,
                ..
            } => self.dispatch(Interaction::Move(
                PointerKind::Mouse,
                (position.x as f32 / scale, position.y as f32 / scale),
            )),
            WindowEvent::PointerMoved {
                position,
                primary: true,
                source,
                ..
            } => {
                let pos = (position.x as f32 / scale, position.y as f32 / scale);
                self.dispatch(Interaction::Move(source.into(), pos))
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let Some(delta) = wheel(delta, scale) else {
                    return;
                };
                if !self.wheel(delta) {
                    return;
                }
                return;
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.input.modifiers = modifiers(mods.state());
                if self.app.modifiers_changed(self.input.modifiers) {
                    w.request_redraw();
                }
                return;
            }
            WindowEvent::Ime(event) => {
                let Some((target, editor)) = self.app.editor() else {
                    return;
                };
                editor.ime(event);
                self.app.event(target, Event::Input(Input::Type));
                self.draw()
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => {
                let Some(cmd) = self.keyboard_input(&event) else {
                    return;
                };
                self.dispatch(Interaction::Command(cmd))
            }
            WindowEvent::PointerButton {
                position,
                state: ElementState::Pressed,
                button: ButtonSource::Mouse(MouseButton::Right),
                ..
            } => {
                if !self.secondary((position.x as f32 / scale, position.y as f32 / scale)) {
                    return;
                }
                self.draw()
            }
            WindowEvent::PointerButton {
                position,
                state,
                primary: true,
                button,
                ..
            } => {
                let Some(kind) = primary_pointer(button) else {
                    return;
                };
                let pos = (position.x as f32 / scale, position.y as f32 / scale);
                if state == ElementState::Pressed
                    && let Some(height) = self.app.caption_height()
                {
                    use winit::window::ResizeDirection::*;
                    let size = w.surface_size();
                    let (x, y) = pos;
                    let edge = |v: f32, n: u32| {
                        if v < 5. {
                            -1
                        } else if v >= n as f32 / scale - 5. {
                            1
                        } else {
                            0
                        }
                    };
                    let direction = match (edge(x, size.width), edge(y, size.height)) {
                        (-1, -1) => Some(NorthWest),
                        (1, -1) => Some(NorthEast),
                        (-1, 1) => Some(SouthWest),
                        (1, 1) => Some(SouthEast),
                        (-1, 0) => Some(West),
                        (1, 0) => Some(East),
                        (0, -1) => Some(North),
                        (0, 1) => Some(South),
                        _ => None,
                    };
                    if let Some(dir) = direction
                        && !w.is_maximized()
                    {
                        let _ = w.drag_resize_window(dir);
                        return;
                    }
                    if y < height && self.scene.target(x, y).is_none() {
                        let now = self.now();
                        if self.caption_press.take().is_some_and(|(t, (a, b))| {
                            now.saturating_duration_since(t) < Duration::from_millis(400)
                                && (x - a).hypot(y - b) < 5.
                        }) {
                            w.set_maximized(!w.is_maximized());
                        } else {
                            self.caption_press = Some((now, pos));
                            let _ = w.drag_window();
                        }
                        return;
                    }
                    self.caption_press = None;
                }
                self.dispatch(if state == ElementState::Pressed {
                    Interaction::Press(kind, pos)
                } else {
                    Interaction::Release(kind, pos)
                })
            }
            _ => return,
        };
        if let Some(command) = self.app.take_window_command()
            && let Some((win, _)) = &self.active
        {
            match command {
                WindowCommand::Minimize => win.set_minimized(true),
                WindowCommand::ToggleMaximize => win.set_maximized(!win.is_maximized()),
                WindowCommand::Close => el.exit(),
            }
        }
        if let Err(e) = result {
            self.error.replace(Some(e));
            el.exit();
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
    #[cfg(not(target_os = "android"))]
    let el = EventLoop::builder().build().map_err(|e| e.to_string())?;
    let host = Host::new(title, preference, app);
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
