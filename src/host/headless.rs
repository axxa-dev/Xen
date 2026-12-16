use super::{Host, Interaction, Manual, PendingScroll};
use crate::{
    Backend, Described, KeyValue, Keystroke, Rect, Redraw, Render, Renderer, Role, Scene, Scroll,
    input::command_key,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use winit::event::{FingerId, PointerKind};

/// A pointer supplied to [`Headless`], available on non-Android targets only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
    /// The primary mouse button and its cursor.
    Mouse,
    /// A touch contact. Keep its identifier stable until release or cancellation.
    Touch(usize),
}

impl Pointer {
    fn kind(self) -> PointerKind {
        match self {
            Self::Mouse => PointerKind::Mouse,
            Self::Touch(id) => PointerKind::Touch(FingerId::from_raw(id)),
        }
    }
}

/// A window-free host with virtual time and on-demand software pixels.
/// Available on non-Android targets only. Input uses logical scene coordinates
/// and the last completed interaction map. Only [`Self::frame`] composes a scene;
/// only [`Self::advance`] advances time. No surface or platform IME is created.
pub struct Headless<T: Render> {
    host: Host<T>,
    size: (u32, u32),
    scale: f32,
    pending_pixels: Option<(u32, u32, f32)>,
    pixels: Vec<u32>,
    // Redraw holds a weak reference; stop receiving requests when the host drops.
    _wake: Arc<dyn Fn() + Send + Sync>,
}

impl<T: Render> Headless<T> {
    /// Mount the application once in a physical-pixel viewport at system scale 1.
    /// Call [`Self::frame`] before sending input to the initial scene.
    pub fn new(app: T, width: u32, height: u32) -> Self {
        let mut host = Host::new("", Renderer::Exact(Backend::Software), app);
        let requested = Arc::new(AtomicBool::new(true));
        host.manual = Some(Manual {
            now: host.origin,
            requested: requested.clone(),
        });
        let wake: Arc<dyn Fn() + Send + Sync> =
            Arc::new(move || requested.store(true, Ordering::Release));
        host.app.mounted(Redraw(Arc::downgrade(&wake)));
        Self {
            host,
            size: (width, height),
            scale: 1.,
            pending_pixels: None,
            pixels: Vec::new(),
            _wake: wake,
        }
    }

    /// Set the system scale independently of [`Render::ui_scale`].
    /// Panics if the scale is not positive and finite.
    pub fn with_scale(mut self, scale: f32) -> Self {
        assert!(scale.is_finite() && scale > 0., "invalid system scale");
        self.scale = scale;
        self.host.request_redraw();
        self
    }

    /// Inspect the application, including changes made by input handlers.
    pub fn app(&self) -> &T {
        &self.host.app
    }

    /// Mutate application state without implicitly composing a frame.
    pub fn app_mut(&mut self) -> &mut T {
        &mut self.host.app
    }

    /// Inspect the last composed scene. It is empty before the first frame.
    pub fn scene(&self) -> &Scene<T::Action> {
        &self.host.scene
    }

    /// Whether input, a redraw request or an elapsed deadline calls for a frame.
    pub fn needs_frame(&self) -> bool {
        let manual = self.host.manual.as_ref().unwrap();
        manual.requested.load(Ordering::Acquire)
            || self.host.pending_scroll != PendingScroll::None
            || self.host.due.is_some_and(|due| due <= manual.now)
    }

    /// Advance the virtual clock without delivering events or composing frames.
    /// Panics if the resulting instant is not representable.
    pub fn advance(&mut self, duration: Duration) {
        self.host.manual.as_mut().unwrap().now += duration;
    }

    /// Compose at the current virtual time, including at most one corrective frame
    /// for changed feedback. Return the delay to the next scheduled deadline.
    /// Immediate redraw requests remain observable through [`Self::needs_frame`].
    pub fn frame(&mut self) -> Option<Duration> {
        let manual = self.host.manual.as_ref().unwrap();
        manual.requested.swap(false, Ordering::AcqRel);
        let now = self.host.now();
        let (width, height) = self.size;
        let content = Rect::new(0., 0., width as f32, height as f32);
        self.host.pending_scroll = PendingScroll::None;
        for pass in 0..2 {
            let (scale, corrective) = self
                .host
                .in_frame(|host| host.compose_content(content, self.scale, now));
            self.pending_pixels = Some((width, height, scale));
            if !corrective {
                break;
            }
            if pass == 1 {
                self.host.request_redraw();
            }
        }
        self.host.due.map(|due| due.saturating_duration_since(now))
    }

    /// Rasterize the last completed scene on demand. The slice uses the row-major
    /// pixel format of [`crate::Raster::software`] and is empty before the first frame.
    pub fn pixels(&mut self) -> &[u32] {
        if let Some((width, height, scale)) = self.pending_pixels.take() {
            let len = (width as usize)
                .checked_mul(height as usize)
                .expect("viewport too large");
            self.pixels.resize(len, 0);
            self.host.raster.prepare(&self.host.scene, scale);
            self.host.raster.software(&mut self.pixels, width, height);
        }
        &self.pixels
    }

    /// Set the next frame's physical size and cancel any active gesture.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.size = (width, height);
        self.host.reset_input();
        self.host.request_redraw();
    }

    fn dispatch(&mut self, event: Interaction<T::Action>) {
        self.host
            .dispatch(event)
            .expect("manual input never presents a surface");
    }

    /// Begin a pointer gesture at a logical scene position.
    pub fn press(&mut self, pointer: Pointer, x: f32, y: f32) {
        self.dispatch(Interaction::Press(pointer.kind(), (x, y)));
    }

    /// Move the pointer, updating hover or the current gesture.
    pub fn move_to(&mut self, pointer: Pointer, x: f32, y: f32) {
        self.dispatch(Interaction::Move(pointer.kind(), (x, y)));
    }

    /// Release the pointer at a logical scene position.
    pub fn release(&mut self, pointer: Pointer, x: f32, y: f32) {
        self.dispatch(Interaction::Release(pointer.kind(), (x, y)));
    }

    /// Report a pointer leaving the view at its last known logical position.
    pub fn leave(&mut self, pointer: Pointer, x: f32, y: f32) {
        self.dispatch(Interaction::Leave(pointer.kind(), Some((x, y))));
    }

    /// Deliver a wheel step to the scroll target at the supplied position.
    pub fn wheel(&mut self, x: f32, y: f32, delta: Scroll) {
        self.host.input.mouse = Some((x, y));
        self.host.wheel(delta);
    }

    fn stroke(&mut self, stroke: Keystroke<'_>, pressed: bool) {
        let command = command_key(stroke.key, stroke.modifiers);
        if let Some(cmd) = self.host.key_input(&stroke, pressed, command) {
            self.dispatch(Interaction::Command(cmd));
        }
    }

    /// Route a key press through the application, active editor and navigation.
    pub fn key(&mut self, stroke: Keystroke<'_>) {
        self.stroke(stroke, true);
    }

    /// Deliver a key release to [`Render::key_up`] without repeating the press.
    pub fn key_up(&mut self, stroke: Keystroke<'_>) {
        self.stroke(stroke, false);
    }

    /// Send one text-bearing press and release per character, without IME pre-edit.
    pub fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            let mut utf8 = [0; 4];
            let value = ch.encode_utf8(&mut utf8);
            let stroke = Keystroke::new(KeyValue::Character(value)).text(value);
            self.key(stroke);
            self.key_up(stroke);
        }
    }

    /// Report keyboard focus gain or loss for the host, not an individual control.
    pub fn focus(&mut self, focused: bool) {
        self.host.focus(focused);
    }

    /// Send a primary mouse press and release at the same logical position.
    pub fn click(&mut self, x: f32, y: f32) {
        self.press(Pointer::Mouse, x, y);
        self.release(Pointer::Mouse, x, y);
    }

    /// Send a secondary (right) mouse press at a logical scene position: the gesture that opens a context menu.
    /// Returns whether the target took it.
    pub fn secondary_click(&mut self, x: f32, y: f32) -> bool {
        let taken = self.host.secondary((x, y));
        if taken {
            self.host.request_redraw();
        }
        taken
    }

    /// Find the topmost unblocked description with exactly this role and name.
    pub fn find(&self, role: Role, name: &str) -> Option<Described<T::Action>> {
        let scene = self.scene();
        scene
            .described()
            .iter()
            .rev()
            .find(|region| !region.blocked && region.role == role && scene.name(region) == name)
            .copied()
    }

    /// Click the center of the visible named region. Return false if absent,
    /// blocked or covered at that point by a different pointer target.
    pub fn click_on(&mut self, role: Role, name: &str) -> bool {
        let Some(region) = self.find(role, name) else {
            return false;
        };
        let r = region.bounds;
        let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        let Some(hit) = self.scene().target(x, y) else {
            return false;
        };
        if region.target.is_some_and(|expected| expected != hit) {
            return false;
        }
        self.click(x, y);
        true
    }
}
