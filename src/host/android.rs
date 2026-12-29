//! One native loop per Activity. Neither the window nor the input queue
//! survives for the entire lifetime of the application model.
use super::{Host, Interaction, KeyEffect};
use crate::{
    AndroidApp, Key, KeyValue, Render,
    input::{self, Command, PointerKind},
};
use android_activity::{
    InputStatus, MainEvent, PollEvent,
    input::{
        Axis, InputEvent, KeyAction, KeyEvent, KeyMapChar, Keycode, MotionAction, MotionEvent,
        ToolType,
    },
    ndk::native_window::NativeWindow,
};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

// wgpu keeps this owner until it has destroyed its surface. The Activity's
// own window reference is only valid between InitWindow and TerminateWindow.
#[derive(Debug)]
pub(crate) struct Window {
    pub(super) native: NativeWindow,
    app: AndroidApp,
    redraw: AtomicBool,
}

#[derive(Clone, Copy, PartialEq)]
struct Shape {
    size: (u32, u32),
    scale: f64,
    content: [i32; 4],
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.native.window_handle()
    }
}
impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::android())
    }
}
impl Window {
    pub(crate) fn display(&self) -> super::OnlyDisplay {
        super::OnlyDisplay
    }
    /// All that the place of a finger in it is measured by. The system says that a window is resized for every change of
    /// its attributes, and of its configuration for one that has nothing to do with either.
    fn shape(&self) -> Shape {
        let c = self.app.content_rect();
        Shape {
            size: self.surface_size(),
            scale: self.scale_factor(),
            content: [c.left, c.top, c.right, c.bottom],
        }
    }
    /// The surface in physical pixels.
    pub(super) fn surface_size(&self) -> (u32, u32) {
        (
            self.native.width().max(0) as u32,
            self.native.height().max(0) as u32,
        )
    }
    /// NativeActivity reports its content view in physical window pixels.
    /// The ANativeWindow itself can cover the status bar and the keyboard.
    pub(super) fn content(&self, full: crate::Rect) -> crate::Rect {
        let c = self.app.content_rect();
        let safe = crate::Rect::new(
            c.left as f32,
            c.top as f32,
            (c.right - c.left) as f32,
            (c.bottom - c.top) as f32,
        )
        .intersect(full);
        if safe.w > 0. && safe.h > 0. {
            safe
        } else {
            full
        }
    }
    pub(super) fn scale_factor(&self) -> f64 {
        self.app
            .config()
            .density()
            .filter(|dpi| *dpi > 0)
            .map_or(1., |dpi| dpi as f64 / 160.)
    }
    /// What the person chose for every program, or the application for itself, as its activity is configured.
    pub(super) fn dark(&self) -> Option<bool> {
        use android_activity::ndk::configuration::UiModeNight;
        match self.app.config().ui_mode_night() {
            UiModeNight::Yes => Some(true),
            UiModeNight::No => Some(false),
            _ => None,
        }
    }
    // All requests originate on the polling thread, including GPU retries.
    pub(crate) fn request_redraw(&self) {
        self.redraw.store(true, Ordering::Relaxed);
    }
    pub(super) fn clear_redraw(&self) {
        self.redraw.store(false, Ordering::Relaxed);
    }
}

fn key_character(
    app: &AndroidApp,
    event: &KeyEvent<'_>,
    accent: &mut Option<(i32, char)>,
) -> KeyMapChar {
    let device = event.device_id();
    if device == 0 {
        return KeyMapChar::None;
    }
    let Ok(map) = app.device_key_character_map(device) else {
        return KeyMapChar::None;
    };
    let Ok(value) = map.get(event.key_code(), event.meta_state()) else {
        return KeyMapChar::None;
    };
    // Key-up must neither consume a pending accent nor start another one.
    if event.action() == KeyAction::Down {
        match value {
            KeyMapChar::CombiningAccent(c) => *accent = Some((device, c)),
            KeyMapChar::Unicode(c) => {
                if let Some((id, dead)) = accent.take()
                    && id == device
                    && let Ok(Some(composed)) = map.get_dead_char(dead, c)
                {
                    return KeyMapChar::Unicode(composed);
                }
            }
            KeyMapChar::None => {}
        }
    }
    value
}

fn pointer(tool: ToolType, id: i32) -> PointerKind {
    if tool == ToolType::Mouse {
        PointerKind::Mouse
    } else {
        // Finger, pen and tool-less injected contacts all have stable IDs.
        PointerKind::Touch(id as usize)
    }
}

impl<T: Render> Host<T> {
    fn motion(&self, event: &MotionEvent<'_>, scale: f32) -> Option<Interaction<T::Action>> {
        use MotionAction as M;
        let action = event.action();
        let owner = self.pointer_owner();
        let p = match action {
            M::Cancel | M::Outside => {
                return Some(Interaction::Leave(
                    owner.unwrap_or(PointerKind::Mouse),
                    None,
                ));
            }
            M::Down | M::Up | M::PointerUp => event.pointers().nth(event.pointer_index())?,
            M::Move => event
                .pointers()
                .find(|p| Some(pointer(p.tool_type(), p.pointer_id())) == owner)?,
            M::HoverEnter | M::HoverMove | M::HoverExit | M::Scroll => event.pointers().next()?,
            _ => return None, // A second finger never starts a new gesture.
        };
        let kind = pointer(p.tool_type(), p.pointer_id());
        let pos = (p.x() / scale, p.y() / scale);
        Some(match action {
            M::Down if kind != PointerKind::Mouse || event.button_state().primary() => {
                Interaction::Press(kind, pos)
            }
            M::Up | M::PointerUp if owner == Some(kind) => Interaction::Release(kind, pos),
            M::Move | M::HoverEnter | M::HoverMove => Interaction::Move(kind, pos),
            M::HoverExit => Interaction::Leave(kind, None),
            M::Scroll => Interaction::AndroidWheel(
                pos,
                (p.axis_value(Axis::Hscroll), p.axis_value(Axis::Vscroll)),
            ),
            _ => return None,
        })
    }

    /// Every contact of the event is a touch before the one pointer of `motion` is input: the application or a
    /// two-contact gesture may take it. Returns whether the contact `motion` follows was taken.
    fn contacts(&mut self, event: &MotionEvent<'_>, scale: f32) -> bool {
        use crate::TouchPhase;
        use MotionAction as M;
        let phase = match event.action() {
            M::Down | M::PointerDown => TouchPhase::Start,
            M::Up | M::PointerUp => TouchPhase::End,
            M::Move => TouchPhase::Move,
            M::Cancel => TouchPhase::Cancel,
            _ => return false,
        };
        let owner = self.pointer_owner();
        // A mouse is not a contact; a finger, a pen and an injected contact are.
        let contact =
            |p: &android_activity::input::Pointer<'_>| match pointer(p.tool_type(), p.pointer_id())
            {
                PointerKind::Touch(id) => Some((id, (p.x() / scale, p.y() / scale))),
                _ => None,
            };
        let changed = matches!(phase, TouchPhase::Start | TouchPhase::End)
            .then(|| event.pointers().nth(event.pointer_index()))
            .flatten();
        let all: Vec<_> = match &changed {
            Some(p) => contact(p).into_iter().collect(),
            None => event.pointers().filter_map(|p| contact(&p)).collect(),
        };
        self.touches(phase, &all, owner)
    }

    fn hardware_key(
        &mut self,
        app: &AndroidApp,
        event: &KeyEvent<'_>,
    ) -> Option<KeyEffect<T::Action>> {
        let code = event.key_code();
        let meta = event.meta_state().0;
        self.android_modifiers(input::android_modifiers(meta));
        // Back belongs to the Activity dispatcher; also handling it here can
        // pop twice. An active EditText owns the entire ordinary key stream.
        if self.ime.is_some() && (code == Keycode::Back || self.app.editor().is_some()) {
            return None;
        }
        let pressed = match event.action() {
            KeyAction::Down => true,
            KeyAction::Up => false,
            _ => return None, // Multiple and unknown actions are not transitions.
        };
        let value = key_character(app, event, &mut self.own.input.accent);
        let mut utf8 = [0; 4];
        let character = match value {
            KeyMapChar::Unicode(c) => Some(c),
            _ => None,
        };
        let mut stroke = input::android_keystroke(
            code.into(),
            meta,
            event.repeat_count(),
            character,
            &mut utf8,
        );
        if let KeyMapChar::CombiningAccent(c) = value {
            stroke.key = KeyValue::Dead(Some(c));
        }
        if !pressed {
            stroke.text = None;
        }
        let key = input::command_key(stroke.key, stroke.modifiers);
        self.route_key(&stroke, pressed, key)
    }

    fn drain(&mut self, app: &AndroidApp, resumed: bool) -> Result<(), String> {
        // Acquire even while suspended: this reattaches Android's input queue.
        let mut events = app.input_events_iter().map_err(|e| e.to_string())?;
        loop {
            let scale = self
                .own
                .active
                .as_ref()
                .filter(|_| resumed)
                .map(|(win, _)| win.scale_factor() as f32 * self.own.scene.ui_scale);
            let mut pending = None;
            let mut pending_key = None;
            let mut time = Duration::ZERO;
            if !events.next(|event| {
                let Some(scale) = scale else {
                    return InputStatus::Unhandled;
                };
                match event {
                    InputEvent::MotionEvent(m) => {
                        time = Duration::from_nanos(m.event_time().max(0) as u64);
                        pending = self.motion(m, scale);
                        if let Some(Interaction::Press(_, pos)) = &pending {
                            let has_ime = self.ime.is_some();
                            self.own.input.native_touch = self
                                .app
                                .editor()
                                .is_some_and(|(_, editor)| editor.native_touch(*pos, has_ime));
                        }
                        // The Android field must receive the whole stream, not
                        // just Down. Its own cursor, handles and long-press menu
                        // use the platform font, selection and composing spans.
                        if self.own.input.native_touch {
                            pending = None;
                            self.own.input.kinetic = Default::default();
                            if matches!(
                                m.action(),
                                MotionAction::Up | MotionAction::Cancel | MotionAction::Outside
                            ) {
                                self.own.input.native_touch = false;
                            }
                            return InputStatus::Unhandled;
                        }
                        if self.contacts(m, scale) {
                            pending = None;
                        }
                    }
                    InputEvent::KeyEvent(k) => {
                        pending_key = self.hardware_key(app, k);
                        if pending_key.is_none() {
                            return InputStatus::Unhandled;
                        }
                    }
                    _ => return InputStatus::Unhandled,
                }
                InputStatus::Handled
            }) {
                break;
            }
            // next has now called finishEvent. Never wait for I/O or a swap
            // inside an Android input acknowledgement.
            if let Some(effect) = pending_key {
                pending = self.finish_key(effect).map(Interaction::Command);
            }
            if let Some(event) = pending {
                self.dispatch_at(event, time)?;
            }
        }
        Ok(())
    }

    fn wait(&self) -> Option<Duration> {
        let (win, _) = self.own.active.as_ref()?;
        if win.redraw.load(Ordering::Relaxed) {
            return Some(Duration::ZERO);
        }
        // The native looper takes signed, integral milliseconds. Round up to
        // avoid spinning through the last fraction, and don't wrap to -1.
        let due = [self.own.due, self.own.senses.hold_due()]
            .into_iter()
            .flatten()
            .min()?;
        let ns = due.saturating_duration_since(self.now()).as_nanos();
        Some(Duration::from_millis(
            ns.div_ceil(1_000_000).min(i32::MAX as u128) as u64,
        ))
    }
}

pub(super) fn run<T: Render>(mut host: Host<T>, app: AndroidApp) -> Result<(), String> {
    let pending = Arc::new(AtomicBool::new(false));
    let requested = pending.clone();
    let waker = app.create_waker();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        if !requested.swap(true, Ordering::Release) {
            waker.wake();
        }
    });
    // The system has one window for each program, and starts and shows programs itself.
    let redraw = crate::Redraw {
        wake: Arc::downgrade(&wake),
        desk: std::sync::Weak::new(),
    };
    host.app.mounted(redraw.clone());
    // The text bridge wakes the loop too, and what it has is taken with a frame.
    let written = Arc::new(AtomicBool::new(false));
    host.ime = super::android_ime(host.app.native_ime(), || {
        let written = written.clone();
        xen_android_ime::Ime::new(&app, move || {
            written.store(true, Ordering::Release);
            redraw.request();
        })
    })?;
    let mut resumed = false;
    let mut shape = None;
    loop {
        let timeout = if resumed { host.wait() } else { None };
        let mut result = Ok(());
        let mut destroyed = false;
        app.poll_events(timeout, |poll| {
            let PollEvent::Main(event) = poll else { return };
            match event {
                MainEvent::Destroy => {
                    host.detach();
                    destroyed = true;
                }
                MainEvent::TerminateWindow { .. } => host.detach(),
                MainEvent::InitWindow { .. } => {
                    host.detach();
                    result = match app.native_window() {
                        Some(native) => host.attach(Arc::new(Window {
                            native,
                            app: app.clone(),
                            redraw: AtomicBool::new(false),
                        })),
                        None => Err("InitWindow without a native surface".into()),
                    };
                }
                MainEvent::GainedFocus => host.window_focus(true),
                MainEvent::Pause | MainEvent::Stop => {
                    resumed = false;
                    host.focus_lost();
                    host.own.due = None;
                }
                MainEvent::LostFocus => {
                    host.focus_lost();
                    host.refresh_feedback();
                }
                MainEvent::Resume { .. }
                | MainEvent::WindowResized { .. }
                | MainEvent::ConfigChanged { .. }
                | MainEvent::ContentRectChanged { .. } => {
                    let resumes = matches!(event, MainEvent::Resume { .. });
                    resumed |= resumes;
                    // A finger that is down goes on in a window that is what it was.
                    let now = host.own.active.as_ref().map(|(win, _)| win.shape());
                    if std::mem::replace(&mut shape, now) != now || resumes {
                        host.reset_input();
                    }
                    host.own.repaint.owed();
                    if let Some((win, _)) = &host.own.active {
                        win.request_redraw();
                    }
                }
                MainEvent::RedrawNeeded { .. } => {
                    // Kept for the frame after a resume when the activity is not resumed now.
                    host.own.repaint.owed();
                    if resumed {
                        result = host.draw();
                    }
                }
                MainEvent::InputAvailable => result = host.drain(&app, resumed),
                _ => {}
            }
        });
        result?;
        if destroyed {
            // NativeActivity.onDestroy waits for android_main to return.
            return Ok(());
        }
        // Never dispatch from the Java UI thread. Re-resolve the target after
        // each transition so a second Back cannot invoke an obsolete control.
        let backs = host.ime.as_ref().map_or(0, xen_android_ime::Ime::take_back);
        if resumed && host.own.active.is_some() {
            for _ in 0..backs {
                if let Some(action) = host.own.scene.key_target(Key::Back) {
                    host.dispatch(Interaction::Command(Command::Activate(action)))?;
                }
            }
            host.settle_focus();
            match host.app.take_window_command() {
                Some(crate::WindowCommand::Close) => {
                    if let Some(ime) = &host.ime {
                        ime.finish().map_err(|e| e.to_string())?;
                    }
                }
                Some(crate::WindowCommand::Paste) => {
                    host.put_in(&crate::clipboard::read().unwrap_or_default());
                }
                _ => {}
            }
        }
        // A paused or detached surface is repainted by Resume / InitWindow.
        let woken = pending.swap(false, Ordering::Acquire) && {
            let application = host.app.woken() != crate::Changed::Nothing;
            host.app.woken_in(None) || application
        };
        if (written.swap(false, Ordering::Acquire) || woken)
            && resumed
            && let Some((window, _)) = &host.own.active
        {
            window.request_redraw();
        }
        // A press that rested long enough becomes a hold here, between events.
        if resumed
            && host.poll_hold()
            && let Some((window, _)) = &host.own.active
        {
            window.request_redraw();
        }
        if resumed && host.wait() == Some(Duration::ZERO) {
            host.draw()?;
        }
    }
}
