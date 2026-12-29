#![cfg(not(target_os = "android"))]
//! A companion attached with `Extend::with`: what it sees first, what it paints under and over, and that every
//! hook of `Render` still reaches the application through it.

use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};
use xen::{
    Carry, CarryEnd, Changed, DragPhase, Editor, Event, Extend, Extension, FileHover, Gestures,
    Headless, InputKind, KeyValue, Keystroke, Modifiers, NamedKey, Primitive, Pulled, Rect, Redraw,
    Render, Renderer, RendererStatus, Scene, ScrollPhysics, Touch, TouchPhase, WindowCommand,
    WindowOptions, WindowState, Windows,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Button,
    Field,
    Badge,
}

const UNDER: u32 = 0x10_0000;
const APP: u32 = 0x00_2000;
const OVER: u32 = 0x00_0030;

type Log = Rc<RefCell<Vec<&'static str>>>;

/// An application that overrides every hook of `Render` and writes down each one it is reached through.
struct App {
    log: Log,
    editor: Editor,
    deadline: Option<Duration>,
}
impl App {
    fn new(log: &Log) -> Self {
        Self {
            log: log.clone(),
            editor: Editor::new(InputKind::Text, ""),
            deadline: None,
        }
    }
    fn note(&self, hook: &'static str) {
        self.log.borrow_mut().push(hook);
    }
}
impl Render for App {
    type Action = Action;
    fn take_renderer_change(&mut self) -> Option<Renderer> {
        self.note("app take_renderer_change");
        None
    }
    fn renderer_changed(&mut self, _status: RendererStatus) {
        self.note("app renderer_changed");
    }
    fn frame_started(&mut self) {
        self.note("app frame_started");
    }
    fn frame_finished(&mut self) {
        self.note("app frame_finished");
    }
    fn ui_scale(&self, _width: f32, _height: f32) -> f32 {
        self.note("app ui_scale");
        1.
    }
    fn event(&mut self, target: Action, _event: Event) -> bool {
        self.note(match target {
            Action::Button => "app event button",
            Action::Field => "app event field",
            Action::Badge => "app event badge",
        });
        true
    }
    fn caption_height(&self) -> Option<f32> {
        self.note("app caption_height");
        None
    }
    fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.note("app take_window_command");
        None
    }
    fn take_focus(&mut self) -> Option<Option<Action>> {
        self.note("app take_focus");
        None
    }
    fn mounted(&mut self, _redraw: Redraw) {
        self.note("app mounted");
    }
    fn woken(&mut self) -> Changed<Action> {
        self.note("app woken");
        Changed::Window(None)
    }
    fn editor(&mut self) -> Option<(Action, &mut Editor)> {
        self.note("app editor");
        Some((Action::Field, &mut self.editor))
    }
    fn key(&mut self, _key: &Keystroke) -> bool {
        self.note("app key");
        true
    }
    fn key_up(&mut self, _key: &Keystroke) -> bool {
        self.note("app key_up");
        false
    }
    fn pasted(&mut self, _text: &str) -> bool {
        self.note("app pasted");
        true
    }
    fn modifiers_changed(&mut self, _mods: Modifiers) -> bool {
        self.note("app modifiers_changed");
        false
    }
    fn focus_changed(&mut self, _focused: bool) -> bool {
        self.note("app focus_changed");
        false
    }
    fn window_changed(&mut self, _state: &WindowState) -> bool {
        self.note("app window_changed");
        false
    }
    fn take_window_title(&mut self) -> Option<String> {
        self.note("app take_window_title");
        None
    }
    fn windows(&self, windows: &mut Windows<Action>) {
        self.note("app windows");
        windows.show(Action::Badge, WindowOptions::default);
    }
    fn in_window(&mut self, _window: Option<Action>) {
        self.note("app in_window");
    }
    fn content(&mut self, _window: Option<Action>) -> Option<&mut dyn Render<Action = Action>> {
        self.note("app content");
        None
    }
    fn close_asked(&mut self) -> bool {
        self.note("app close_asked");
        false
    }
    fn window_asked(&mut self, _: WindowCommand) -> bool {
        self.note("app window_asked");
        true
    }
    fn window_pulled(&mut self, _: Pulled) -> bool {
        self.note("app window_pulled");
        true
    }
    fn observe_press(&mut self, _: xen::Pointer, _: (f32, f32), _: Duration) -> bool {
        self.note("app observe_press");
        true
    }
    fn touch(&mut self, _touch: &Touch) -> bool {
        self.note("app touch");
        false
    }
    fn files_hovered(&mut self, hover: Option<FileHover>) -> bool {
        self.note("app files_hovered");
        hover.is_some()
    }
    fn files_dropped(&mut self, _paths: &[PathBuf], _point: (f32, f32)) -> bool {
        self.note("app files_dropped");
        true
    }
    fn files_opened(&mut self, _paths: &[PathBuf]) -> Changed<Action> {
        self.note("app files_opened");
        Changed::Window(None)
    }
    fn native_ime(&self) -> bool {
        self.note("app native_ime");
        false
    }
    fn gestures(&self) -> Gestures {
        self.note("app gestures");
        Gestures::default()
    }
    fn scroll_physics(&self, _target: Action) -> Option<ScrollPhysics> {
        self.note("app scroll_physics");
        None
    }
    fn render(&mut self, scene: &mut Scene<Action>, bounds: Rect) -> Option<Duration> {
        self.note("app render");
        scene.quad(bounds, 0., APP);
        scene.control(Rect::new(0., 0., 100., 40.), Action::Button);
        self.deadline
    }
    fn render_satellite(
        &mut self,
        _id: Action,
        _scene: &mut Scene<Action>,
        _bounds: Rect,
    ) -> Option<Duration> {
        self.note("app render_satellite");
        None
    }
    fn take_carry(&mut self) -> Option<Carry> {
        self.note("app take_carry");
        None
    }
    fn render_carried(&mut self, _: &mut Scene<Action>, _: Rect) -> Option<Duration> {
        self.note("app render_carried");
        None
    }
    fn carried_window(&self) -> Option<Action> {
        self.note("app carried_window");
        None
    }
    fn carry_ended(&mut self, _end: CarryEnd) -> bool {
        self.note("app carry_ended");
        false
    }
}

/// A companion that paints a quad under and a quad over, owns one target, and takes what it is told to take.
struct Companion {
    name: &'static str,
    log: Log,
    takes_escape: bool,
    takes_touch: bool,
    deadline: Option<Duration>,
}
impl Companion {
    fn new(name: &'static str, log: &Log) -> Self {
        Self {
            name,
            log: log.clone(),
            takes_escape: false,
            takes_touch: false,
            deadline: None,
        }
    }
    fn note(&self, hook: &'static str) {
        if self.name == "outer" {
            self.log.borrow_mut().push(match hook {
                "underlay" => "outer underlay",
                "overlay" => "outer overlay",
                "key" => "outer key",
                "frame_started" => "outer frame_started",
                "frame_finished" => "outer frame_finished",
                other => other,
            });
        } else {
            self.log.borrow_mut().push(hook);
        }
    }
}
impl Extension<Action> for Companion {
    fn mounted(&mut self, _redraw: Redraw) {
        self.note("mounted");
    }
    fn woken(&mut self) -> Changed<Action> {
        self.note("woken");
        Changed::Nothing
    }
    fn underlay(&mut self, scene: &mut Scene<Action>, bounds: Rect) {
        self.note("underlay");
        scene.quad(bounds, 0., UNDER);
    }
    fn overlay(&mut self, scene: &mut Scene<Action>, _bounds: Rect) -> Option<Duration> {
        self.note("overlay");
        let badge = Rect::new(60., 0., 40., 40.);
        scene.quad(badge, 0., OVER);
        scene.control(badge, Action::Badge);
        self.deadline
    }
    fn event(&mut self, target: Action, _event: &Event) -> bool {
        self.note("event");
        target == Action::Badge
    }
    fn key(&mut self, key: &Keystroke) -> bool {
        self.note("key");
        self.takes_escape && key.key == KeyValue::Named(NamedKey::Escape)
    }
    fn key_up(&mut self, _key: &Keystroke) -> bool {
        self.note("key_up");
        false
    }
    fn modifiers_changed(&mut self, _mods: Modifiers) -> bool {
        self.note("modifiers_changed");
        false
    }
    fn touch(&mut self, _touch: &Touch) -> bool {
        self.note("touch");
        self.takes_touch
    }
    fn focus_changed(&mut self, _focused: bool) -> bool {
        self.note("focus_changed");
        false
    }
    fn window_changed(&mut self, _state: &WindowState) -> bool {
        self.note("window_changed");
        false
    }
    fn in_window(&mut self, _window: Option<Action>) {
        self.note("in_window");
    }
    fn renderer_changed(&mut self, _status: &RendererStatus) {
        self.note("renderer_changed");
    }
    fn frame_started(&mut self) {
        self.note("frame_started");
    }
    fn frame_finished(&mut self) {
        self.note("frame_finished");
    }
}

fn log() -> Log {
    Rc::new(RefCell::new(Vec::new()))
}
fn taken(log: &Log) -> Vec<&'static str> {
    std::mem::take(&mut *log.borrow_mut())
}
fn quads(scene: &Scene<Action>) -> Vec<u32> {
    scene
        .primitives
        .iter()
        .filter_map(|primitive| match primitive {
            Primitive::Quad { color, .. } => Some(*color),
            _ => None,
        })
        .collect()
}

#[test]
fn a_companion_paints_under_and_over_the_application_and_its_target_wins() {
    let log = log();
    let mut host = Headless::new(
        App::new(&log).with(Companion::new("companion", &log)),
        200,
        100,
    );
    host.frame();
    assert_eq!(quads(host.scene()), [UNDER, APP, OVER]);
    assert_eq!(host.pixels()[10 * 200 + 10] & 0xff_ffff, APP);
    assert_eq!(host.pixels()[10 * 200 + 80] & 0xff_ffff, OVER);
    taken(&log);
    // The badge lies over the application's button: the companion answers it and the application never hears.
    host.click(80., 20.);
    let seen = taken(&log);
    assert!(seen.contains(&"app observe_press"), "{seen:?}");
    assert!(seen.contains(&"event"), "{seen:?}");
    assert!(
        !seen.contains(&"app event badge") && !seen.contains(&"app event button"),
        "{seen:?}"
    );
    // Beside the badge the press is the application's: the companion is asked first and declines.
    host.click(20., 20.);
    let seen = taken(&log);
    let asked = seen.iter().position(|hook| *hook == "event");
    let answered = seen.iter().position(|hook| *hook == "app event button");
    assert!(asked.is_some() && asked < answered, "{seen:?}");
}

#[test]
fn a_key_a_companion_takes_never_reaches_the_application() {
    let log = log();
    let mut companion = Companion::new("companion", &log);
    companion.takes_escape = true;
    let mut host = Headless::new(App::new(&log).with(companion), 200, 100);
    host.frame();
    taken(&log);
    host.key(Keystroke::new(KeyValue::Named(NamedKey::Escape)));
    let seen = taken(&log);
    assert!(
        seen.contains(&"key") && !seen.contains(&"app key"),
        "{seen:?}"
    );
    host.key(Keystroke::new(KeyValue::Character("a")));
    let seen = taken(&log);
    let companion = seen.iter().position(|hook| *hook == "key");
    let app = seen.iter().position(|hook| *hook == "app key");
    assert!(companion.is_some() && companion < app, "{seen:?}");
}

#[test]
fn a_contact_a_companion_takes_at_its_start_is_never_told_to_the_application() {
    let log = log();
    let mut companion = Companion::new("companion", &log);
    companion.takes_touch = true;
    let mut host = Headless::new(App::new(&log).with(companion), 200, 100);
    host.frame();
    taken(&log);
    assert!(host.touch(7, TouchPhase::Start, 20., 20.));
    host.touch(7, TouchPhase::Move, 30., 20.);
    host.touch(7, TouchPhase::End, 30., 20.);
    let seen = taken(&log);
    assert_eq!(
        seen.iter().filter(|hook| **hook == "touch").count(),
        3,
        "{seen:?}"
    );
    assert!(!seen.contains(&"app touch"), "{seen:?}");
    // The identity is reused by the next contact, which the companion now leaves alone: both are told every phase.
    host.app_mut().extension_mut().takes_touch = false;
    host.touch(7, TouchPhase::Start, 20., 20.);
    host.touch(7, TouchPhase::Move, 30., 20.);
    host.touch(7, TouchPhase::End, 30., 20.);
    let seen = taken(&log);
    assert_eq!(
        seen.iter().filter(|hook| **hook == "touch").count(),
        3,
        "{seen:?}"
    );
    assert_eq!(
        seen.iter().filter(|hook| **hook == "app touch").count(),
        3,
        "{seen:?}"
    );
}

#[test]
fn companions_nest_with_the_outer_one_first_at_input_and_last_at_paint() {
    let log = log();
    let app = App::new(&log)
        .with(Companion::new("inner", &log))
        .with(Companion::new("outer", &log));
    let mut host = Headless::new(app, 200, 100);
    taken(&log);
    host.frame();
    let seen = taken(&log);
    let order: Vec<_> = seen
        .iter()
        .copied()
        .filter(|hook| {
            matches!(
                *hook,
                "outer underlay" | "underlay" | "app render" | "overlay" | "outer overlay"
            )
        })
        .collect();
    assert_eq!(
        order,
        [
            "outer underlay",
            "underlay",
            "app render",
            "overlay",
            "outer overlay"
        ]
    );
    let started: Vec<_> = seen
        .iter()
        .copied()
        .filter(|hook| hook.ends_with("frame_started") || hook.ends_with("frame_finished"))
        .collect();
    assert_eq!(
        started,
        [
            "outer frame_started",
            "frame_started",
            "app frame_started",
            "app frame_finished",
            "frame_finished",
            "outer frame_finished"
        ]
    );
    host.key(Keystroke::new(KeyValue::Character("a")));
    let seen = taken(&log);
    let keys: Vec<_> = seen
        .iter()
        .copied()
        .filter(|hook| hook.ends_with("key"))
        .collect();
    assert_eq!(keys, ["outer key", "key", "app key"]);
}

#[test]
fn the_earlier_of_the_two_deadlines_asks_for_the_next_frame() {
    let log = log();
    let mut companion = Companion::new("companion", &log);
    companion.deadline = Some(Duration::from_millis(40));
    let mut host = Headless::new(App::new(&log).with(companion), 200, 100);
    assert_eq!(host.frame(), Some(Duration::from_millis(40)));
    host.app_mut().deadline = Some(Duration::from_millis(15));
    assert_eq!(host.frame(), Some(Duration::from_millis(15)));
    host.app_mut().extension_mut().deadline = None;
    assert_eq!(host.frame(), Some(Duration::from_millis(15)));
}

#[test]
fn every_hook_of_the_application_is_reached_through_a_companion() {
    let log = log();
    let mut app = App::new(&log).with(Companion::new("companion", &log));
    let mut scene = Scene::default();
    let bounds = Rect::new(0., 0., 200., 100.);
    scene.reset(bounds);
    let key = Keystroke::new(KeyValue::Character("a"));
    let touch = Touch::new(1, TouchPhase::Start, (1., 1.), Duration::ZERO);
    // The list every hook added to `Render` joins: one call each, straight on the wrapper.
    app.take_renderer_change();
    app.renderer_changed(RendererStatus {
        active: xen::Backend::Software,
        software_adapter: false,
        failures: Vec::new(),
    });
    app.frame_started();
    app.frame_finished();
    app.ui_scale(200., 100.);
    app.event(Action::Button, Event::Press);
    app.caption_height();
    app.take_window_command();
    app.take_focus();
    app.editor();
    app.key(&key);
    app.key_up(&key);
    app.pasted("text");
    app.modifiers_changed(Modifiers::SHIFT);
    app.focus_changed(true);
    app.window_changed(&WindowState::new((200., 100.), 1.));
    app.take_window_title();
    assert!(app.content(None).is_none());
    app.close_asked();
    app.window_asked(WindowCommand::Drag);
    app.window_pulled(Pulled::new(Rect::default(), (0., 0.), DragPhase::End));
    assert!(app.observe_press(xen::Pointer::Mouse, (1., 1.), Duration::ZERO));
    app.touch(&touch);
    app.files_hovered(None);
    app.files_dropped(&[], (0., 0.));
    assert_eq!(app.files_opened(&[]), Changed::Window(None));
    app.native_ime();
    app.gestures();
    app.scroll_physics(Action::Button);
    app.render(&mut scene, bounds);
    app.render_satellite(Action::Badge, &mut scene, bounds);
    app.take_carry();
    app.render_carried(&mut scene, bounds);
    app.carried_window();
    app.carry_ended(CarryEnd::Cancelled);
    assert_eq!(
        app.woken(),
        Changed::Window(None),
        "the application's answer stands where the companion has none"
    );
    let seen = taken(&log);
    for hook in [
        "take_renderer_change",
        "renderer_changed",
        "frame_started",
        "frame_finished",
        "ui_scale",
        "event button",
        "caption_height",
        "take_window_command",
        "take_focus",
        "editor",
        "key",
        "key_up",
        "pasted",
        "modifiers_changed",
        "focus_changed",
        "window_changed",
        "take_window_title",
        "content",
        "close_asked",
        "window_asked",
        "window_pulled",
        "observe_press",
        "touch",
        "files_hovered",
        "files_dropped",
        "files_opened",
        "native_ime",
        "gestures",
        "scroll_physics",
        "render",
        "render_satellite",
        "take_carry",
        "render_carried",
        "carried_window",
        "carry_ended",
        "woken",
    ] {
        let wanted = format!("app {hook}");
        assert!(
            seen.iter().any(|seen| *seen == wanted),
            "{hook} did not reach the application"
        );
    }
    assert!(
        seen.contains(&"renderer_changed"),
        "the companion was not told the backend"
    );
    assert!(seen.contains(&"woken"), "nor that the host was woken");
    // `mounted` is told by a host, and so is which window is at hand once there are several.
    let mut host = Headless::new(
        App::new(&log).with(Companion::new("companion", &log)),
        200,
        100,
    );
    let mut state = WindowState::new((200., 100.), 1.);
    state.windows = true;
    host.window(state);
    host.frame();
    let seen = taken(&log);
    assert!(seen.contains(&"app windows"));
    let companion = seen.iter().position(|hook| *hook == "in_window");
    let application = seen.iter().position(|hook| *hook == "app in_window");
    assert!(companion.is_some() && companion < application, "{seen:?}");
    let companion = seen.iter().position(|hook| *hook == "mounted");
    let application = seen.iter().position(|hook| *hook == "app mounted");
    assert!(companion.is_some() && companion < application, "{seen:?}");
    let (application, companion) = app.into_parts();
    assert_eq!((application.deadline, companion.name), (None, "companion"));
}
