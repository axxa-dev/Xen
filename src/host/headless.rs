use super::{Host, Interaction, Manual, Own, PendingScroll};
use crate::input::{PointerKind, kind};
use crate::{
    Backend, CarryEnd, Content, Described, KeyValue, Keystroke, Pointer, PointerButton, Rect,
    Render, Renderer, Role, Scene, Scroll, TouchPhase, WindowOptions, WindowState,
    input::{Command, command_key},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// What a window has where there is no screen.
struct Screen {
    size: (u32, u32),
    scale: f32,
    pending_pixels: Option<(u32, u32, f32)>,
    pixels: Vec<u32>,
    /// The surface each pointer is over, the window or a satellite, and whether it is down there.
    pointers: Vec<(PointerKind, Option<u32>, bool)>,
}

impl Screen {
    fn new(size: (u32, u32), scale: f32) -> Self {
        Self {
            size,
            scale,
            pending_pixels: None,
            pixels: Vec::new(),
            pointers: Vec::new(),
        }
    }
}

/// A window-free host with virtual time and on-demand software pixels.
/// Available on non-Android targets only. Input uses logical scene coordinates
/// and the last completed interaction map. Only [`Self::frame`] composes a scene;
/// only [`Self::advance`] advances time. No surface or platform IME is created.
///
/// An application with several windows ([`Render::windows`]) has them here once a state with
/// [`WindowState::windows`] was reported with [`Self::window`]. They open and close in [`Self::frame`], and every other
/// method is about the one at hand: the window of the run until [`Self::turn_to`] says another. One that an
/// [`Outlet`](crate::Outlet) shows needs no such state. In [`Self::frame`] its outlet is heard before anything is
/// composed, says how large the window is, and is given its frames.
pub struct Headless<T: Render> {
    host: Host<T>,
    /// The screen of the window at hand, and the host's key of that window.
    screen: Screen,
    at: u32,
    screens: Vec<(u32, Screen)>,
    over: bool,
}

/// Whether a frame of this window is wanted at `now`.
fn wants_frame<A: Copy + Eq>(one: &Own<A>, now: Instant) -> bool {
    one.stirs(now)
        || one.scene.fonts_pending()
        || one.pending_scroll != PendingScroll::None
        || one.outlet_calls()
}

impl<T: Render> Headless<T> {
    /// Mount the application once in a physical-pixel viewport at system scale 1.
    /// Call [`Self::frame`] before sending input to the initial scene.
    pub fn new(app: T, width: u32, height: u32) -> Self {
        // A test's clipboard is its own: nothing it copies reaches the desktop, and nothing on the desktop reaches it.
        crate::clipboard::in_memory();
        let options = WindowOptions::default().renderer(Renderer::Exact(Backend::Software));
        let mut host = Host::new(options, app);
        let woken = Arc::new(AtomicBool::new(false));
        host.manual = Some(Manual {
            now: host.origin,
            woken: woken.clone(),
        });
        host.request_redraw();
        host.mount(move || woken.store(true, Ordering::Release));
        Self {
            host,
            screen: Screen::new((width, height), 1.),
            at: 0,
            screens: Vec::new(),
            over: false,
        }
    }

    /// Set the system scale independently of [`Render::ui_scale`].
    /// Panics if the scale is not positive and finite.
    pub fn with_scale(mut self, scale: f32) -> Self {
        assert!(scale.is_finite() && scale > 0., "invalid system scale");
        self.screen.scale = scale;
        self.host.request_redraw();
        self
    }

    /// Turn to a free window by the application's name for it, or to the window of the run (`None`): input, frames,
    /// the scene and the pixels are that one's from now on. Returns whether there is such a window.
    pub fn turn_to(&mut self, window: Option<T::Action>) -> bool {
        let named = |one: &&Own<T::Action>| one.id == window && !one.closing;
        let Some(key) = self.host.all().find(named).map(|one| one.key) else {
            return false;
        };
        let turned = self.host.turn_to(key);
        self.face();
        turned
    }

    /// The free windows that are open, in the order they opened, each with whether it is seen or only made ready.
    pub fn windows(&self) -> Vec<(T::Action, bool)> {
        let mut open: Vec<_> = self
            .host
            .all()
            .filter(|one| !one.closing)
            .filter_map(|one| Some((one.key, (one.id?, one.seen))))
            .collect();
        open.sort_unstable_by_key(|(key, _)| *key);
        open.into_iter().map(|(_, window)| window).collect()
    }

    /// Close the window at hand as the person does with the system's own button. Returns whether the application let
    /// it go ([`Render::close_asked`]); it is gone after the next [`Self::frame`].
    pub fn close(&mut self) -> bool {
        self.host.close_asked();
        self.host.own.closing
    }

    /// Whether the last window closed and a run would have ended.
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Takes up the screen of the window the host has at hand. One that is new gets the size it asked for.
    fn face(&mut self) {
        let own = &self.host.own;
        if own.key == self.at {
            return;
        }
        let known = self.screens.iter().position(|(key, _)| *key == own.key);
        let screen = match known {
            Some(at) => self.screens.swap_remove(at).1,
            None => {
                let scale = self.screen.scale;
                let (width, height) = own.options.size;
                let physical = |length: f32| (length * scale).round().max(1.) as u32;
                Screen::new((physical(width), physical(height)), scale)
            }
        };
        let last = std::mem::replace(&mut self.screen, screen);
        self.screens
            .push((std::mem::replace(&mut self.at, own.key), last));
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
        &self.host.own.scene
    }

    /// Whether input, a redraw request or an elapsed deadline calls for a frame.
    /// With several windows, whether one of them wants a frame.
    pub fn needs_frame(&self) -> bool {
        let manual = self.host.manual.as_ref().unwrap();
        manual.woken.load(Ordering::Acquire)
            || self.host.all().any(|one| wants_frame(one, manual.now))
            || self.host.carried_due().is_some_and(|due| due <= manual.now)
    }

    /// Advance the virtual clock without delivering events or composing frames.
    /// Panics if the resulting instant is not representable.
    pub fn advance(&mut self, duration: Duration) {
        self.host.manual.as_mut().unwrap().now += duration;
    }

    /// Compose at the current virtual time, including at most one corrective frame
    /// for changed feedback. Return the delay to the next scheduled deadline.
    /// Immediate redraw requests remain observable through [`Self::needs_frame`].
    /// A press that has rested for [`Gestures::hold`](crate::Gestures::hold) of virtual time becomes its
    /// [`Event::Hold`](crate::Event::Hold) here, before the scene is composed.
    ///
    /// With several windows, those the application names are opened and the others closed first. Then the one at hand is
    /// composed, and each of the rest that wants a frame.
    pub fn frame(&mut self) -> Option<Duration> {
        // What the application hears first may name a window.
        let manual = self.host.manual.as_ref().unwrap();
        if manual.woken.swap(false, Ordering::AcqRel) {
            self.host.woken();
        }
        self.host
            .catch_up()
            .expect("manual input never presents a surface");
        let over = self.host.sync_windows(None);
        self.over = over.expect("windows without a screen open at once");
        if self.over {
            return None;
        }
        self.screens
            .retain(|(key, _)| self.host.others.iter().any(|one| one.key == *key));
        self.face();
        let now = self.host.now();
        self.compose();
        let back = self.at;
        let others = self.host.others.iter();
        let wanting: Vec<_> = others
            .filter(|one| wants_frame(one, now))
            .map(|one| one.key)
            .collect();
        for key in wanting {
            if self.host.turn_to(key) {
                self.face();
                self.compose();
            }
        }
        self.host.turn_to(back);
        self.face();
        self.host.draw_carried();
        let due = self.host.all().filter_map(Own::next_due);
        let due = due.chain(self.host.carried_due()).min();
        due.map(|due| due.saturating_duration_since(now))
    }

    /// Composes the window at hand.
    fn compose(&mut self) {
        self.host.poll_holds();
        self.host.own.repaint.pending.set(false);
        if self.host.own.outlet.is_some() {
            return self.compose_outlet();
        }
        let now = self.host.now();
        let (width, height) = self.screen.size;
        let content = Rect::new(0., 0., width as f32, height as f32);
        self.host.own.pending_scroll = PendingScroll::None;
        for pass in 0..2 {
            let system = self.screen.scale;
            let (scale, corrective) = self.host.in_frame(|host| {
                let (scale, corrective) = host.compose_content(content, system, now);
                host.name_satellites((content.w / system, content.h / system));
                (scale, host.compose_satellites(now) || corrective)
            });
            self.screen.pending_pixels = Some((width, height, scale));
            if !corrective {
                break;
            }
            if pass == 1 {
                self.host.request_redraw();
            }
        }
        if !self.host.own.seen {
            self.host.own.due = None;
        }
    }

    /// Composes the window at hand for its outlet, if that takes a frame.
    fn compose_outlet(&mut self) {
        if !self.host.outlet_takes() {
            return;
        }
        self.host.in_frame(Host::draw_outlet);
        let own = &self.host.own;
        if let Some((win, _)) = &own.active {
            let (width, height) = win.surface_size();
            self.screen.size = (width, height);
            self.screen.scale = own.dpi;
            self.screen.pending_pixels = Some((width, height, own.dpi * own.scene.ui_scale));
        }
    }

    /// Rasterize the last completed scene on demand. The slice uses the row-major
    /// pixel format of [`crate::Raster::software`] and is empty before the first frame.
    pub fn pixels(&mut self) -> &[u32] {
        let screen = &mut self.screen;
        if let Some((width, height, scale)) = screen.pending_pixels.take() {
            let len = (width as usize)
                .checked_mul(height as usize)
                .expect("viewport too large");
            screen.pixels.resize(len, 0);
            self.host.own.raster.prepare(&self.host.own.scene, scale);
            self.host
                .own
                .raster
                .software(&mut screen.pixels, width, height);
        }
        &self.screen.pixels
    }

    /// Set the next frame's physical size and cancel any active gesture.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.screen.size = (width, height);
        self.host.reset_input();
        self.host.request_redraw();
    }

    /// Does `act` where a desktop would deliver: in the window, or in the satellite the host calls `surface`.
    /// Nothing is delivered to one that is gone.
    fn on<R>(&mut self, surface: Option<u32>, act: impl FnOnce(&mut Host<T>) -> R) -> Option<R> {
        if self.host.leaving() {
            return None;
        }
        let Some(key) = surface else {
            return Some(act(&mut self.host));
        };
        let at = self.host.satellite_by_key(key)?;
        Some(self.host.beside(at, act))
    }

    /// The topmost satellite at a point, or the window.
    fn surface(&self, point: (f32, f32)) -> Option<u32> {
        let at = self.host.satellite_at(point)?;
        Some(self.host.satellite_key(at))
    }

    /// Delivers what a pointer did as a desktop does: to the surface under it, and while it is down to the one it
    /// went down on. Leaving one surface for another is told to the first.
    fn dispatch(&mut self, event: Interaction<T::Action>) {
        if self.host.leaving() {
            return;
        }
        if self.host.carrying.is_some() {
            self.carry(event);
        } else {
            self.route(event);
        }
        self.host.take_carry();
    }

    /// While something is carried the pointer is the system's: it presses nothing, and only what it is over is told.
    fn carry(&mut self, event: Interaction<T::Action>) {
        match event {
            Interaction::Press(..) => {}
            Interaction::Move(_, point) => {
                self.host.carry_over(self.surface(point), point);
            }
            Interaction::Release(_, point) => {
                let end = if self.host.carry_drop(self.surface(point), point) {
                    CarryEnd::Taken
                } else {
                    CarryEnd::Left { position: None }
                };
                self.end_carry(end);
            }
            Interaction::Leave(..) => self.host.carry_left(),
            other => self.route(other),
        }
    }

    fn end_carry(&mut self, end: CarryEnd) {
        // The pointer that was down when it began has come up meanwhile.
        self.screen.pointers.clear();
        for (_, screen) in &mut self.screens {
            screen.pointers.clear();
        }
        self.host.carry_end(end);
    }

    /// Let go of what is carried where the application has no window. `position` is the place on the desktop, from a
    /// system that tells ([`CarryEnd::Left`]). Moving and releasing the pointer in the window at hand are what carries
    /// something over it and puts it down ([`Render::take_carry`]); a desktop that can carry is one whose
    /// [`WindowState::carry`] was reported true with [`Self::window`].
    pub fn let_go_outside(&mut self, position: Option<(i32, i32)>) {
        self.end_carry(CarryEnd::Left { position });
    }

    /// Let go of what is carried over a window of another program that takes whatever it can have, and return what that
    /// one is given ([`Carry::contents`](crate::Carry::contents)). Where that is nothing, it is let go as over the
    /// desktop.
    pub fn give(&mut self) -> Vec<Content> {
        let gives = self.host.carried_gives();
        self.end_carry(match gives {
            Some(_) => CarryEnd::Given,
            None => CarryEnd::Left { position: None },
        });
        gives.map_or(Vec::new(), |gives| gives.contents.clone())
    }

    /// End carrying as Escape does, or a system that takes the pointer.
    pub fn cancel_carry(&mut self) {
        self.end_carry(CarryEnd::Cancelled);
    }

    /// The last composed scene of the picture under the pointer, or `None` while nothing is carried.
    pub fn carried(&self) -> Option<&Scene<T::Action>> {
        self.host.carried_scene()
    }

    /// Rasterize that picture as it was last composed: [`Carry::size`](crate::Carry::size) in physical pixels, row by
    /// row, as premultiplied `0xAARRGGBB` that is clear outside the outline it asked for.
    pub fn carried_pixels(&mut self) -> Option<&[u32]> {
        self.host.carried_pixels()
    }

    fn route(&mut self, event: Interaction<T::Action>) {
        let deliver = |host: &mut Host<T>, event| {
            host.dispatch(event)
                .expect("manual input never presents a surface");
        };
        let (kind, point) = match &event {
            Interaction::Press(kind, point)
            | Interaction::Move(kind, point)
            | Interaction::Release(kind, point) => (*kind, Some(*point)),
            Interaction::Leave(kind, _) => (*kind, None),
            _ => return deliver(&mut self.host, event),
        };
        let known = self
            .screen
            .pointers
            .iter()
            .position(|(known, ..)| *known == kind);
        let last = known.map(|at| self.screen.pointers.swap_remove(at));
        let Some(point) = point else {
            self.on(last.and_then(|(_, surface, _)| surface), |host| {
                deliver(host, event);
            });
            return;
        };
        let under = self.surface(point);
        let surface = match last {
            Some((_, surface, true)) => surface,
            Some((_, surface, false)) if surface != under => {
                self.on(surface, |host| {
                    deliver(host, Interaction::Leave(kind, None));
                });
                under
            }
            _ => under,
        };
        let released = matches!(event, Interaction::Release(..));
        let down = !released
            && (matches!(event, Interaction::Press(..)) || last.is_some_and(|(.., down)| down));
        self.on(surface, |host| deliver(host, event));
        if released && matches!(kind, PointerKind::Touch(_)) {
            return;
        }
        self.screen.pointers.push((kind, surface, down));
        // Let go over another surface, the pointer is over that one now.
        if released && surface != under {
            self.route(Interaction::Move(kind, point));
        }
    }

    /// Begin a pointer gesture at a logical scene position.
    pub fn press(&mut self, pointer: Pointer, x: f32, y: f32) {
        self.dispatch(Interaction::Press(kind(pointer), (x, y)));
    }

    /// Move the pointer, updating hover or the current gesture.
    pub fn move_to(&mut self, pointer: Pointer, x: f32, y: f32) {
        self.dispatch(Interaction::Move(kind(pointer), (x, y)));
    }

    /// Release the pointer at a logical scene position.
    pub fn release(&mut self, pointer: Pointer, x: f32, y: f32) {
        self.dispatch(Interaction::Release(kind(pointer), (x, y)));
    }

    /// Report a pointer leaving the view at its last known logical position.
    pub fn leave(&mut self, pointer: Pointer, x: f32, y: f32) {
        self.dispatch(Interaction::Leave(kind(pointer), Some((x, y))));
    }

    /// Turn the wheel over a logical position: a region registered with [`Scene::on_wheel`] is offered a
    /// vertical [`Event::Wheel`](crate::Event::Wheel) for a line or pixel scroll, and what it declines (or any
    /// other scroll) goes to the scroll region under the pointer.
    pub fn wheel(&mut self, x: f32, y: f32, delta: Scroll) {
        self.on(self.surface((x, y)), |host| {
            host.own.input.mouse = Some((x, y));
            match delta {
                Scroll::Lines(lines) => {
                    host.wheel((0., lines), false);
                }
                Scroll::Pixels(pixels) => {
                    host.wheel((0., pixels), true);
                }
                _ => {
                    if let Some(target) = host.own.scene.scroll_target(x, y) {
                        host.dispatch(Interaction::Command(Command::Scroll(target, delta)))
                            .expect("manual input never presents a surface");
                    }
                }
            }
        });
    }

    /// Turn the wheel on both axes over a logical position, as a mouse (`precise` false, `delta` in notches) or
    /// a touchpad (`precise` true, `delta` in logical pixels) does; positive is right and down. Returns whether
    /// anything took it: a wheel region first, then the innermost matching axis.
    /// Without a vertical region, a vertical wheel can still move a horizontal one.
    pub fn wheel_by(&mut self, x: f32, y: f32, delta: (f32, f32), precise: bool) -> bool {
        self.on(self.surface((x, y)), |host| {
            host.own.input.mouse = Some((x, y));
            host.wheel(delta, precise)
        })
        .unwrap_or(false)
    }

    /// Report one contact of a touch screen at a logical position. The application's
    /// [`Render::touch`] and two-contact gestures see it first; a contact neither takes goes on as the press,
    /// motion, release or departure of [`Pointer::Touch`]. Returns whether the contact was taken.
    pub fn touch(&mut self, id: usize, phase: TouchPhase, x: f32, y: f32) -> bool {
        let kind = PointerKind::Touch(id);
        if phase == TouchPhase::Start {
            let surface = self.surface((x, y));
            self.screen.pointers.retain(|(known, ..)| *known != kind);
            self.screen.pointers.push((kind, surface, true));
        }
        let known = self
            .screen
            .pointers
            .iter()
            .find(|(known, ..)| *known == kind);
        let surface = known.and_then(|(_, surface, _)| *surface);
        let taken = self
            .on(surface, |host| host.touch(id, phase, (x, y)))
            .unwrap_or(false);
        if !taken {
            let pointer = Pointer::Touch(id);
            match phase {
                TouchPhase::Start => self.press(pointer, x, y),
                TouchPhase::Move => self.move_to(pointer, x, y),
                TouchPhase::End => self.release(pointer, x, y),
                TouchPhase::Cancel => self.leave(pointer, x, y),
            }
        } else if matches!(phase, TouchPhase::End | TouchPhase::Cancel) {
            self.screen.pointers.retain(|(known, ..)| *known != kind);
        }
        taken
    }

    /// Hold files over a logical position, or take them away without dropping (`None`). Returns whether the
    /// application would take a drop there.
    pub fn files_hover(&mut self, at: Option<(f32, f32)>) -> bool {
        if self.host.leaving() {
            return false;
        }
        // Files are the window's: over a satellite they have left it.
        let at = at.filter(|point| self.surface(*point).is_none());
        self.host.files_hover(at)
    }

    /// Drop files at a logical position: the application is asked about the point as for a hover, and receives
    /// the paths only if it accepts it. Returns whether it did.
    pub fn drop_files(&mut self, paths: &[std::path::PathBuf], x: f32, y: f32) -> bool {
        let taken = self.files_hover(Some((x, y)));
        if taken {
            self.host.files_drop(paths, (x, y));
        } else {
            self.host.files_hover(None);
        }
        taken
    }

    /// Tell the application its window changed, as a desktop does after a resize, a move or a change of focus.
    /// The viewport itself changes only through [`Self::resize`].
    pub fn window(&mut self, state: WindowState) {
        if !self.host.leaving() {
            self.host.report_window(state);
        }
    }

    fn stroke(&mut self, stroke: Keystroke<'_>, pressed: bool) {
        if self.host.leaving() {
            return;
        }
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
        if !self.host.leaving() {
            self.host.focus(focused);
        }
    }

    /// Send a primary mouse press and release at the same logical position.
    pub fn click(&mut self, x: f32, y: f32) {
        self.press(Pointer::Mouse, x, y);
        self.release(Pointer::Mouse, x, y);
    }

    /// Press or release any button of the mouse at a logical scene position, for the regions of
    /// [`Scene::on_buttons`]. The primary button also does everything [`Self::press`] and [`Self::release`] do, and a
    /// secondary down that no such region takes asks for a menu. Returns whether something took it; for the primary
    /// button, whether a region holds the mouse.
    pub fn button(&mut self, button: PointerButton, pressed: bool, x: f32, y: f32) -> bool {
        if button == PointerButton::Primary {
            if pressed {
                self.press(Pointer::Mouse, x, y);
            } else {
                self.release(Pointer::Mouse, x, y);
            }
            return self.host.own.buttons.owner().is_some()
                || self.host.satellite_with_buttons().is_some();
        }
        // What holds the mouse keeps it, wherever the point is.
        let surface = if self.host.own.buttons.owner().is_some() {
            None
        } else if let Some(at) = self.host.satellite_with_buttons() {
            Some(self.host.satellite_key(at))
        } else {
            self.surface((x, y))
        };
        let taken = self
            .on(surface, |host| {
                let held = host.own.buttons.owner().is_some();
                match button {
                    PointerButton::Secondary => {
                        host.button(PointerKind::Mouse, button, pressed, (x, y))
                            || pressed && host.secondary((x, y))
                    }
                    _ => {
                        host.other_button(PointerKind::Mouse, button, pressed, (x, y))
                            || held
                            || host.own.buttons.owner().is_some()
                    }
                }
            })
            .unwrap_or(false);
        if taken {
            self.host.request_redraw();
        }
        taken
    }

    /// Send a secondary (right) mouse press at a logical scene position: the gesture that opens a context menu.
    /// Returns whether the target took it.
    pub fn secondary_click(&mut self, x: f32, y: f32) -> bool {
        let taken = self.button(PointerButton::Secondary, true, x, y);
        self.button(PointerButton::Secondary, false, x, y);
        taken
    }

    /// Find the topmost unblocked description with exactly this role and name.
    /// The satellites are looked through first, from the topmost down.
    pub fn find(&self, role: Role, name: &str) -> Option<Described<T::Action>> {
        let satellites = (0..self.host.own.satellites.len())
            .rev()
            .map(|at| self.host.satellite_scene(at));
        satellites.chain([self.scene()]).find_map(|scene| {
            scene
                .described()
                .iter()
                .rev()
                .find(|region| !region.blocked && region.role == role && scene.name(region) == name)
                .copied()
        })
    }

    /// The last composed scene of the satellite `id` (D-0044), or `None` when the last frame showed none by that
    /// name. A desktop that shows satellites is one whose [`WindowState::satellites`] was reported true with
    /// [`Self::window`]. Its coordinates are the window's, and so are the points of every input method here: a
    /// pointer goes to the topmost surface under it.
    pub fn satellite(&self, id: T::Action) -> Option<&Scene<T::Action>> {
        let at = self.host.satellite_named(id)?;
        Some(self.host.satellite_scene(at))
    }

    /// Rasterize the satellite `id` as it was last composed: its own size in physical pixels, row by row, as
    /// premultiplied `0xAARRGGBB` that is clear outside its corners.
    pub fn satellite_pixels(&mut self, id: T::Action) -> Option<&[u32]> {
        let at = self.host.satellite_named(id)?;
        Some(self.host.satellite_pixels(at, self.screen.scale))
    }

    /// Click the center of the visible named region. Return false if absent,
    /// blocked or covered at that point by a different pointer target.
    pub fn click_on(&mut self, role: Role, name: &str) -> bool {
        let Some(region) = self.find(role, name) else {
            return false;
        };
        let r = region.bounds;
        let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        let scene = match self.host.satellite_at((x, y)) {
            Some(at) => self.host.satellite_scene(at),
            None => self.scene(),
        };
        let Some(hit) = scene.target(x, y) else {
            return false;
        };
        if region.target.is_some_and(|expected| expected != hit) {
            return false;
        }
        self.click(x, y);
        true
    }
}
