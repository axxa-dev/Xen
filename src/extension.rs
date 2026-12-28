//! Companions: packages that take part in a host run beside the application (D-0024).
//!
//! An extension of the engine is a crate. Most need nothing from the host: a component is an
//! [`Element`](crate::Element), a reader returns a [`Shape`](crate::Shape) or a [`Picture`](crate::Picture).
//! A package that has to see input before the application, paint under or over what the application paints, or
//! follow the frames of a run implements [`Extension`] and is attached with [`Extend::with`]. The host is not
//! told: the application with its companions is one [`Render`], on every host, the window-free one included.
use crate::{
    Changed, Editor, Event, FileHover, Gestures, Keystroke, Modifiers, Pulled, Rect, Redraw,
    Render, Renderer, RendererStatus, Scene, ScrollPhysics, Touch, TouchPhase, WindowCommand,
    WindowState, Windows,
};
use std::time::Duration;

/// A companion of one host run: a package that works beside the application without the application forwarding
/// anything to it.
///
/// Every hook has a default that does nothing, so a companion writes only what it needs. `A` is the application's
/// target identity. A companion that needs targets of its own is given their identities when it is built, like any
/// component (D-0005), and answers them in [`event`](Self::event) before the application sees them.
///
/// A companion owns no policy of the application: what it draws with, where, and whether it is attached at all
/// are the application's to say.
pub trait Extension<A: Copy + Eq> {
    /// Once per run, before the application's own [`Render::mounted`].
    fn mounted(&mut self, _redraw: Redraw) {}
    /// The host was woken with [`Redraw::request`]: what came meanwhile can be taken in, before the application does
    /// in [`Render::woken`]. Returns what changed; the default says that nothing did.
    fn woken(&mut self) -> Changed<A> {
        Changed::Nothing
    }
    /// Before the application composes a frame: what is painted here lies under everything the application
    /// paints, and targets registered here lie behind the application's.
    fn underlay(&mut self, _scene: &mut Scene<A>, _bounds: Rect) {}
    /// After the application composed a frame: what is painted here lies over it, and targets registered here
    /// take priority. Return a delay from frame start to ask for another frame, like [`Render::render`].
    fn overlay(&mut self, _scene: &mut Scene<A>, _bounds: Rect) -> Option<Duration> {
        None
    }
    /// Targeted input, before the application. Return `true` to consume it and request a frame; the
    /// application then never sees it. Answer only identities this companion registered.
    fn event(&mut self, _target: A, _event: &Event) -> bool {
        false
    }
    /// A key press, before the application, its editor and navigation. `true` consumes it and requests a frame.
    fn key(&mut self, _key: &Keystroke) -> bool {
        false
    }
    /// A key release, before the application. `true` consumes it and requests a frame.
    fn key_up(&mut self, _key: &Keystroke) -> bool {
        false
    }
    /// The held modifiers changed. The application is told as well; `true` requests a frame.
    fn modifiers_changed(&mut self, _mods: Modifiers) -> bool {
        false
    }
    /// One contact of a touch screen, before the application. Answering `true` to
    /// [`TouchPhase::Start`] takes the contact for its whole life: the application never hears of it. A contact
    /// left to the application is still reported here in its later phases, where the answer only requests a frame.
    fn touch(&mut self, _touch: &Touch) -> bool {
        false
    }
    /// The window gained or lost the keyboard. The application is told as well; `true` requests a frame.
    fn focus_changed(&mut self, _focused: bool) -> bool {
        false
    }
    /// The window's size, position, scale or state changed. The application is told as well; `true` requests
    /// a frame.
    fn window_changed(&mut self, _state: &WindowState) -> bool {
        false
    }
    /// What follows is about this window, until another is said ([`Render::in_window`]). The application is told as
    /// well, after the companion.
    fn in_window(&mut self, _window: Option<A>) {}
    /// The backend that draws the run was chosen or changed. The application is told as well.
    fn renderer_changed(&mut self, _status: &RendererStatus) {}
    /// A frame is about to be composed. Called before the application's [`Render::frame_started`].
    fn frame_started(&mut self) {}
    /// A draw attempt returned, even on failure or reuse. Called after [`Render::frame_finished`].
    fn frame_finished(&mut self) {}
}

/// An application with one companion attached: itself a [`Render`], so it runs on every host and takes further
/// companions. Made by [`Extend::with`].
///
/// It dereferences to the application, so code and tests that reach the application through a host
/// ([`Headless::app_mut`](crate::Headless::app_mut)) read the same with or without companions.
///
/// A companion paints in the windows that the application composes itself. What is in a window as a value of its own
/// ([`Render::content`]) is not painted over; keys and contacts there are offered to the companion first, as everywhere.
pub struct Extended<T, E> {
    app: T,
    extension: E,
    /// The contacts the companion took at their start, so that the application never hears of them.
    taken: Contacts,
}

/// Which contacts the first of two took. That one is offered each as it starts, and hears of all; the second hears of
/// those that the first left.
#[derive(Default)]
pub(crate) struct Contacts(Vec<usize>);

impl Contacts {
    /// Has `tell` tell of it: the first if it is given true, and else the second. Both answer as [`Render::touch`] does.
    pub fn route(&mut self, touch: &Touch, mut tell: impl FnMut(bool) -> bool) -> bool {
        let known = self.0.iter().position(|id| *id == touch.id);
        if touch.phase == TouchPhase::Start {
            // An identity is reused after its contact ended; a start is always a new contact.
            if let Some(at) = known {
                self.0.swap_remove(at);
            }
            if tell(true) {
                self.0.push(touch.id);
                return true;
            }
            return tell(false);
        }
        if let Some(at) = known {
            if matches!(touch.phase, TouchPhase::End | TouchPhase::Cancel) {
                self.0.swap_remove(at);
            }
            return tell(true);
        }
        let first = tell(true);
        tell(false) || first
    }
}

impl<T, E> Extended<T, E> {
    /// The companion attached by this wrapper.
    pub fn extension(&self) -> &E {
        &self.extension
    }
    /// The companion attached by this wrapper, to change it between frames.
    pub fn extension_mut(&mut self) -> &mut E {
        &mut self.extension
    }
    /// Give the application and the companion back.
    pub fn into_parts(self) -> (T, E) {
        (self.app, self.extension)
    }
}

impl<T, E> std::ops::Deref for Extended<T, E> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.app
    }
}
impl<T, E> std::ops::DerefMut for Extended<T, E> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.app
    }
}

/// Attach companions to an application. Implemented for every [`Render`].
pub trait Extend: Render + Sized {
    /// Attach `extension` to this application for the run.
    ///
    /// Companions nest: in `app.with(a).with(b)`, `b` is the outer one. It sees input first, paints its underlay
    /// first (under `a`'s) and its overlay last (over `a`'s).
    fn with<E: Extension<Self::Action>>(self, extension: E) -> Extended<Self, E> {
        Extended {
            app: self,
            extension,
            taken: Contacts::default(),
        }
    }
}
impl<T: Render> Extend for T {}

/// The earlier of two optional delays.
fn sooner(a: Option<Duration>, b: Option<Duration>) -> Option<Duration> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

// Every hook of `Render` is forwarded here by hand. A hook added to `Render` and not to this block would reach
// the application's default instead of the application: `tests/extension.rs` holds the list to account.
impl<T: Render, E: Extension<T::Action>> Render for Extended<T, E> {
    type Action = T::Action;
    fn take_renderer_change(&mut self) -> Option<Renderer> {
        self.app.take_renderer_change()
    }
    fn renderer_changed(&mut self, status: RendererStatus) {
        self.extension.renderer_changed(&status);
        self.app.renderer_changed(status);
    }
    fn frame_started(&mut self) {
        self.extension.frame_started();
        self.app.frame_started();
    }
    fn frame_finished(&mut self) {
        self.app.frame_finished();
        self.extension.frame_finished();
    }
    fn ui_scale(&self, width: f32, height: f32) -> f32 {
        self.app.ui_scale(width, height)
    }
    fn event(&mut self, target: Self::Action, event: Event) -> bool {
        self.extension.event(target, &event) || self.app.event(target, event)
    }
    fn caption_height(&self) -> Option<f32> {
        self.app.caption_height()
    }
    fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.app.take_window_command()
    }
    fn take_focus(&mut self) -> Option<Option<Self::Action>> {
        self.app.take_focus()
    }
    fn mounted(&mut self, redraw: Redraw) {
        self.extension.mounted(redraw.clone());
        self.app.mounted(redraw);
    }
    fn woken(&mut self) -> Changed<Self::Action> {
        let companion = self.extension.woken();
        self.app.woken().and(companion)
    }
    fn editor(&mut self) -> Option<(Self::Action, &mut Editor)> {
        self.app.editor()
    }
    fn key(&mut self, key: &Keystroke) -> bool {
        self.extension.key(key) || self.app.key(key)
    }
    fn key_up(&mut self, key: &Keystroke) -> bool {
        self.extension.key_up(key) || self.app.key_up(key)
    }
    fn pasted(&mut self, text: &str) -> bool {
        self.app.pasted(text)
    }
    fn modifiers_changed(&mut self, mods: Modifiers) -> bool {
        let companion = self.extension.modifiers_changed(mods);
        self.app.modifiers_changed(mods) || companion
    }
    fn focus_changed(&mut self, focused: bool) -> bool {
        let companion = self.extension.focus_changed(focused);
        self.app.focus_changed(focused) || companion
    }
    fn window_changed(&mut self, state: &WindowState) -> bool {
        let companion = self.extension.window_changed(state);
        self.app.window_changed(state) || companion
    }
    fn take_window_title(&mut self) -> Option<String> {
        self.app.take_window_title()
    }
    fn windows(&self, windows: &mut Windows<Self::Action>) {
        self.app.windows(windows);
    }
    fn in_window(&mut self, window: Option<Self::Action>) {
        self.extension.in_window(window);
        self.app.in_window(window);
    }
    fn content(
        &mut self,
        window: Option<Self::Action>,
    ) -> Option<&mut dyn Render<Action = Self::Action>> {
        self.app.content(window)
    }
    fn close_asked(&mut self) -> bool {
        self.app.close_asked()
    }
    fn window_asked(&mut self, command: WindowCommand) -> bool {
        self.app.window_asked(command)
    }
    fn window_pulled(&mut self, pulled: Pulled) -> bool {
        self.app.window_pulled(pulled)
    }
    fn observe_press(
        &mut self,
        pointer: crate::Pointer,
        point: (f32, f32),
        time: Duration,
    ) -> bool {
        self.app.observe_press(pointer, point, time)
    }
    fn touch(&mut self, touch: &Touch) -> bool {
        let (extension, app) = (&mut self.extension, &mut self.app);
        self.taken.route(touch, |first| match first {
            true => extension.touch(touch),
            false => app.touch(touch),
        })
    }
    fn files_hovered(&mut self, hover: Option<FileHover>) -> bool {
        self.app.files_hovered(hover)
    }
    fn files_dropped(&mut self, paths: &[std::path::PathBuf], point: (f32, f32)) -> bool {
        self.app.files_dropped(paths, point)
    }
    fn files_opened(&mut self, paths: &[std::path::PathBuf]) -> Changed<Self::Action> {
        self.app.files_opened(paths)
    }
    fn native_ime(&self) -> bool {
        self.app.native_ime()
    }
    fn gestures(&self) -> Gestures {
        self.app.gestures()
    }
    fn scroll_physics(&self, target: Self::Action) -> Option<ScrollPhysics> {
        self.app.scroll_physics(target)
    }
    fn render(&mut self, scene: &mut Scene<Self::Action>, bounds: Rect) -> Option<Duration> {
        self.extension.underlay(scene, bounds);
        let app = self.app.render(scene, bounds);
        sooner(app, self.extension.overlay(scene, bounds))
    }
    fn take_carry(&mut self) -> Option<crate::Carry> {
        self.app.take_carry()
    }
    fn render_carried(
        &mut self,
        scene: &mut Scene<Self::Action>,
        bounds: Rect,
    ) -> Option<Duration> {
        self.app.render_carried(scene, bounds)
    }
    fn carried_window(&self) -> Option<Self::Action> {
        self.app.carried_window()
    }
    fn carry_ended(&mut self, end: crate::CarryEnd) -> bool {
        self.app.carry_ended(end)
    }
    fn render_satellite(
        &mut self,
        id: Self::Action,
        scene: &mut Scene<Self::Action>,
        bounds: Rect,
    ) -> Option<Duration> {
        self.app.render_satellite(id, scene, bounds)
    }
}
