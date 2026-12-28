//! Who hears what the host says of the window at hand: the application, and the value that it says is in that window
//! (D-0060).
//!
//! Every hook the host calls goes through here, so that nothing else knows there are two. What is about the run, and
//! where windows are, is the application's alone. What a window shows, and what is done to that, is its content's. A hook
//! that is added to [`Render`] is given its place here, and its line in `tests/content.rs`.
#[cfg(not(target_os = "android"))]
use crate::{Carry, CarryEnd, FileHover, Pulled, Windows};
use crate::{
    Changed, Editor, Event, Gestures, Keystroke, Modifiers, Pointer, Rect, Redraw, Render,
    Renderer, RendererStatus, Scene, ScrollPhysics, Touch, WindowCommand, WindowState,
    extension::Contacts,
};
use std::time::Duration;

/// The application, and what is in the window at hand.
pub(super) struct Both<T: Render> {
    pub itself: T,
    at: Option<T::Action>,
    /// The contacts that the application took for itself.
    contacts: Contacts,
    /// The windows over which files are held that the application would take, and not what is in them.
    #[cfg(not(target_os = "android"))]
    files: Vec<Option<T::Action>>,
    /// The window in whose content something was done last: what that begins to carry is its own.
    #[cfg(not(target_os = "android"))]
    done_in: Option<Option<T::Action>>,
    /// The window whose content carries something.
    #[cfg(not(target_os = "android"))]
    carries: Option<Option<T::Action>>,
}

/// What a content says of `what` it leaves to the application by saying the default.
fn or_the_applications<V: Default + PartialEq>(content: V, application: impl FnOnce() -> V) -> V {
    if content == V::default() {
        application()
    } else {
        content
    }
}

impl<T: Render> Both<T> {
    pub fn new(itself: T) -> Self {
        Self {
            itself,
            at: None,
            contacts: Contacts::default(),
            #[cfg(not(target_os = "android"))]
            files: Vec::new(),
            #[cfg(not(target_os = "android"))]
            done_in: None,
            #[cfg(not(target_os = "android"))]
            carries: None,
        }
    }

    fn content(&mut self) -> Option<&mut dyn Render<Action = T::Action>> {
        self.itself.content(self.at)
    }

    // ---- The run, and where its windows are: the application's

    pub fn mounted(&mut self, redraw: Redraw) {
        self.itself.mounted(redraw);
    }
    pub fn take_renderer_change(&mut self) -> Option<Renderer> {
        self.itself.take_renderer_change()
    }
    pub fn renderer_changed(&mut self, status: RendererStatus) {
        self.itself.renderer_changed(status);
    }
    pub fn frame_started(&mut self) {
        self.itself.frame_started();
    }
    pub fn frame_finished(&mut self) {
        self.itself.frame_finished();
    }
    #[cfg(not(target_os = "android"))]
    pub fn files_opened(&mut self, paths: &[std::path::PathBuf]) -> Changed<T::Action> {
        self.itself.files_opened(paths)
    }
    #[cfg(target_os = "android")]
    pub fn native_ime(&self) -> bool {
        self.itself.native_ime()
    }
    #[cfg(not(target_os = "android"))]
    pub fn windows(&self, windows: &mut Windows<T::Action>) {
        self.itself.windows(windows);
    }
    #[cfg(not(target_os = "android"))]
    pub fn in_window(&mut self, window: Option<T::Action>) {
        self.at = window;
        self.itself.in_window(window);
    }
    #[cfg(not(target_os = "android"))]
    pub fn window_asked(&mut self, command: WindowCommand) -> bool {
        self.itself.window_asked(command)
    }
    #[cfg(not(target_os = "android"))]
    pub fn window_pulled(&mut self, pulled: Pulled) -> bool {
        self.itself.window_pulled(pulled)
    }
    #[cfg(not(target_os = "android"))]
    pub fn carried_window(&self) -> Option<T::Action> {
        self.itself.carried_window()
    }

    // ---- Both hear of it

    pub fn woken(&mut self) -> Changed<T::Action> {
        self.itself.woken()
    }
    /// What came for the content of this window is taken in by it. Returns whether that looks other than before.
    pub fn woken_in(&mut self, window: Option<T::Action>) -> bool {
        let content = self.itself.content(window);
        content.is_some_and(|content| content.woken() != Changed::Nothing)
    }
    pub fn modifiers_changed(&mut self, held: Modifiers) -> bool {
        let content = self.content().map(|one| one.modifiers_changed(held));
        self.itself.modifiers_changed(held) || content == Some(true)
    }
    pub fn focus_changed(&mut self, focused: bool) -> bool {
        let content = self.content().map(|one| one.focus_changed(focused));
        self.itself.focus_changed(focused) || content == Some(true)
    }
    pub fn window_changed(&mut self, state: &WindowState) -> bool {
        let content = self.content().map(|one| one.window_changed(state));
        self.itself.window_changed(state) || content == Some(true)
    }
    pub fn observe_press(&mut self, pointer: Pointer, point: (f32, f32), time: Duration) -> bool {
        let content = self.content();
        let content = content.map(|one| one.observe_press(pointer, point, time));
        self.itself.observe_press(pointer, point, time) || content == Some(true)
    }
    pub fn key_up(&mut self, key: &Keystroke) -> bool {
        let content = self.content().map(|one| one.key_up(key));
        self.itself.key_up(key) || content == Some(true)
    }
    /// It closes if neither has something to ask first.
    #[cfg(not(target_os = "android"))]
    pub fn close_asked(&mut self) -> bool {
        self.content().is_none_or(|one| one.close_asked()) && self.itself.close_asked()
    }

    // ---- The application is asked first, for what it takes in every window

    pub fn key(&mut self, key: &Keystroke) -> bool {
        self.itself.key(key) || self.content().is_some_and(|one| one.key(key))
    }
    pub fn touch(&mut self, touch: &Touch) -> bool {
        let (itself, at) = (&mut self.itself, self.at);
        self.contacts.route(touch, |first| match first {
            true => itself.touch(touch),
            false => itself.content(at).is_some_and(|one| one.touch(touch)),
        })
    }

    // ---- The content is asked first, and what it leaves is the application's

    pub fn event(&mut self, target: T::Action, event: Event) -> bool {
        if let Some(content) = self.itself.content(self.at) {
            #[cfg(not(target_os = "android"))]
            {
                self.done_in = Some(self.at);
            }
            if content.event(target, event) {
                return true;
            }
        }
        self.itself.event(target, event)
    }
    pub fn take_window_command(&mut self) -> Option<WindowCommand> {
        let content = self.content().and_then(|one| one.take_window_command());
        content.or_else(|| self.itself.take_window_command())
    }
    pub fn take_focus(&mut self) -> Option<Option<T::Action>> {
        let content = self.content().and_then(|one| one.take_focus());
        content.or_else(|| self.itself.take_focus())
    }
    #[cfg(not(target_os = "android"))]
    pub fn take_window_title(&mut self) -> Option<String> {
        let content = self.content().and_then(|one| one.take_window_title());
        content.or_else(|| self.itself.take_window_title())
    }
    #[cfg(not(target_os = "android"))]
    pub fn files_hovered(&mut self, hover: Option<FileHover>) -> bool {
        let at = self.at;
        let held = self.files.iter().position(|one| *one == at);
        let held = held.map(|held| self.files.swap_remove(held)).is_some();
        let content = self.content().map(|one| one.files_hovered(hover));
        let Some(content) = content else {
            return self.itself.files_hovered(hover);
        };
        // What it takes the application is not asked for, and hears that it is gone from there.
        if content && hover.is_some() {
            if held {
                self.itself.files_hovered(None);
            }
            return true;
        }
        let taken = self.itself.files_hovered(hover);
        if taken && hover.is_some() {
            self.files.push(at);
        }
        taken || content
    }
    #[cfg(not(target_os = "android"))]
    pub fn files_dropped(&mut self, paths: &[std::path::PathBuf], point: (f32, f32)) -> bool {
        let at = self.at;
        if let Some(held) = self.files.iter().position(|one| *one == at) {
            self.files.swap_remove(held);
            return self.itself.files_dropped(paths, point);
        }
        match self.itself.content(at) {
            Some(content) => content.files_dropped(paths, point),
            None => self.itself.files_dropped(paths, point),
        }
    }
    pub fn gestures(&mut self) -> Gestures {
        let content = self.content().map(|one| one.gestures());
        or_the_applications(content.unwrap_or_default(), || self.itself.gestures())
    }
    pub fn scroll_physics(&mut self, target: T::Action) -> Option<ScrollPhysics> {
        let of_itself = Some(ScrollPhysics::default());
        let content = self.content();
        let content = content.map_or(of_itself, |one| one.scroll_physics(target));
        if content == of_itself {
            return self.itself.scroll_physics(target);
        }
        content
    }
    /// What each of them zooms, it zooms of what the other did.
    pub fn ui_scale(&mut self, width: f32, height: f32) -> f32 {
        let content = self.content().map(|one| one.ui_scale(width, height));
        self.itself.ui_scale(width, height) * content.unwrap_or(1.)
    }

    // ---- What the window shows: the content's, and the application's where there is none

    pub fn render(&mut self, scene: &mut Scene<T::Action>, bounds: Rect) -> Option<Duration> {
        match self.itself.content(self.at) {
            Some(content) => content.render(scene, bounds),
            None => self.itself.render(scene, bounds),
        }
    }
    #[cfg(not(target_os = "android"))]
    pub fn render_satellite(
        &mut self,
        id: T::Action,
        scene: &mut Scene<T::Action>,
        bounds: Rect,
    ) -> Option<Duration> {
        match self.itself.content(self.at) {
            Some(content) => content.render_satellite(id, scene, bounds),
            None => self.itself.render_satellite(id, scene, bounds),
        }
    }
    #[cfg(not(target_os = "android"))]
    pub fn caption_height(&mut self) -> Option<f32> {
        match self.itself.content(self.at) {
            Some(content) => content.caption_height(),
            None => self.itself.caption_height(),
        }
    }
    pub fn editor(&mut self) -> Option<(T::Action, &mut Editor)> {
        if self.content().is_some() {
            return self.itself.content(self.at)?.editor();
        }
        self.itself.editor()
    }
    pub fn pasted(&mut self, text: &str) -> bool {
        match self.itself.content(self.at) {
            Some(content) => content.pasted(text),
            None => self.itself.pasted(text),
        }
    }

    // ---- Carrying: whoever began it

    #[cfg(not(target_os = "android"))]
    pub fn take_carry(&mut self) -> Option<Carry> {
        if let Some(window) = self.done_in.take() {
            let content = self.itself.content(window);
            if let Some(carry) = content.and_then(|content| content.take_carry()) {
                self.carries = Some(window);
                return Some(carry);
            }
        }
        let carry = self.itself.take_carry();
        if carry.is_some() {
            self.carries = None;
        }
        carry
    }
    #[cfg(not(target_os = "android"))]
    pub fn render_carried(
        &mut self,
        scene: &mut Scene<T::Action>,
        bounds: Rect,
    ) -> Option<Duration> {
        let content = self.carries.and_then(|window| self.itself.content(window));
        match content {
            Some(content) => content.render_carried(scene, bounds),
            None => self.itself.render_carried(scene, bounds),
        }
    }
    #[cfg(not(target_os = "android"))]
    pub fn carry_ended(&mut self, end: CarryEnd) -> bool {
        match self.carries.take() {
            // If that one is gone nobody is told: it is about something that the application did not begin.
            Some(window) => {
                let content = self.itself.content(window);
                content.is_some_and(|content| content.carry_ended(end))
            }
            None => self.itself.carry_ended(end),
        }
    }
}
