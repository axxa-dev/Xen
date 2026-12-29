//! Windows that belong to another (D-0056), through the public window-free host.
#![cfg(not(target_os = "android"))]

use std::{
    cell::Cell,
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, Instant},
};
use xen::{
    Act, Carry, CarryEnd, CarryPhase, Cursor, Description, Did, DragPhase, Editor, Event,
    FileHover, Gestures, Headless, HoverPhase, Input, InputKind, KeyValue, Keystroke, Modifiers,
    NamedKey, Outlet, OutletFrame, OutletView, Painting, Pointer, PointerButton, Primitive, Pulled,
    Rect, Render, ResizeEdge, Role, Scene, Scroll, Stands, TouchPhase, Transform, WindowCommand,
    WindowOptions, WindowState, Windows,
};

/// What there is in a window, and the windows themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Id {
    Window(u8),
    Palette(u8),
    Button,
    Knob,
    Field,
    List,
    Shelf,
}
use Id::Window;

/// Where a window stands, in the words of the application.
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    Alone,
    /// Alone, and seen by nobody yet.
    Ready,
    Inside,
    Attached(Option<Id>, Rect),
}

/// What the application keeps for a window. The window of the run is number zero.
struct Part {
    at: At,
    ink: u32,
    /// The windows its scene shows, and where.
    shows: Vec<(u8, Rect)>,
    /// What lies over all of that.
    over: Option<Rect>,
    /// Where a satellite of it stands, and the window that one shows.
    palette: Option<(Rect, u8)>,
    zoom: f32,
    /// How large its scene is drawn by a group, and from where.
    group: Transform,
    modal: bool,
    caption: bool,
    border: f32,
    field: Editor,
    has_field: bool,
    typing: bool,
    shelf: bool,
    list: bool,
    composed: usize,
    presses: usize,
    states: Vec<WindowState>,
    next: Option<Duration>,
}

impl Part {
    fn new(at: At, ink: u32) -> Self {
        Self {
            at,
            ink,
            shows: Vec::new(),
            over: None,
            palette: None,
            zoom: 1.,
            group: Transform::default(),
            modal: false,
            caption: false,
            border: 0.,
            field: Editor::new(InputKind::Text, ""),
            has_field: false,
            typing: false,
            shelf: false,
            list: false,
            composed: 0,
            presses: 0,
            states: Vec::new(),
            next: None,
        }
    }
}

struct App {
    at: u8,
    parts: BTreeMap<u8, Part>,
    log: Vec<String>,
    described: Cell<usize>,
    /// What the application answers.
    takes_asks: bool,
    takes_bounds: bool,
    takes_files: Vec<u8>,
    carries: bool,
    /// It carries the window itself, and has one stand under the pointer.
    whole: bool,
    carried: Option<Id>,
    command: Option<(u8, WindowCommand)>,
    lent: Option<u8>,
    /// How much of the top of a window without a frame moves it.
    strip: Option<f32>,
}

/// Where the button, the knob and the field are in every window.
const BUTTON: Rect = Rect::new(10., 10., 30., 20.);
const FIELD: Rect = Rect::new(10., 40., 60., 20.);
const INSIDE: Rect = Rect::new(100., 20., 80., 70.);

impl App {
    fn new() -> Self {
        let mut parts = BTreeMap::new();
        parts.insert(0, Part::new(At::Alone, 0x101010));
        Self {
            at: 0,
            parts,
            log: Vec::new(),
            described: Cell::default(),
            takes_asks: false,
            takes_bounds: false,
            takes_files: Vec::new(),
            carries: false,
            whole: false,
            carried: None,
            command: None,
            lent: None,
            strip: None,
        }
    }

    /// One window inside the first.
    fn with_one() -> Self {
        let mut app = Self::new();
        app.parts.insert(1, Part::new(At::Inside, 0x203040));
        app.part(0).shows.push((1, INSIDE));
        app
    }

    fn part(&mut self, of: u8) -> &mut Part {
        self.parts.get_mut(&of).expect("a window there is")
    }

    fn here(&mut self) -> &mut Part {
        let at = self.at;
        self.part(at)
    }

    fn note(&mut self, what: impl std::fmt::Display) {
        self.log.push(format!("{}: {what}", self.at));
    }

    fn told(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    fn state(&self, of: u8) -> WindowState {
        *self.parts[&of].states.last().expect("it was told")
    }
}

fn paint(s: &mut Scene<Id>, part: &mut Part, bounds: Rect) {
    s.quad(bounds, 0., part.ink);
    if part.caption {
        s.window_drag(Rect::new(0., 0., bounds.w, 10.));
    }
    s.window_resize(part.border);
    if part.list {
        s.on_scroll(bounds, Id::List);
    }
    if part.shelf {
        s.on_carry(bounds, Id::Shelf);
    }
    let button = Description::new(Role::Button, BUTTON).name("Go");
    s.describe(button.target(Id::Button), |s| s.control(BUTTON, Id::Button));
    s.on_hover(BUTTON, Id::Button);
    s.cursor(BUTTON, Cursor::Pointer);
    if part.has_field {
        s.control(FIELD, Id::Field);
        part.field.paint(s, FIELD, 12., 0xffffff, 0, 0x4080ff);
    }
    for (id, at) in part.shows.clone() {
        s.window(Window(id), at);
    }
    if let Some(over) = part.over {
        s.quad(over, 0., 0xff0000);
        s.hit(over, Id::Knob);
    }
}

impl Render for App {
    type Action = Id;

    fn ui_scale(&self, _: f32, _: f32) -> f32 {
        self.parts[&self.at].zoom
    }

    fn windows(&self, windows: &mut Windows<Id>) {
        for (id, part) in self.parts.iter().filter(|(id, _)| **id != 0) {
            let options = || {
                self.described.set(self.described.get() + 1);
                WindowOptions::default()
                    .size(120., 80.)
                    .min_size(Some((40., 30.)))
                    .max_size(Some((300., 300.)))
            };
            match part.at {
                At::Alone => windows.show(Window(*id), options),
                At::Ready => windows.ready(Window(*id), options),
                At::Inside => windows.inside(Window(*id)),
                At::Attached(to, bounds) => {
                    windows.attached(Window(*id), to, bounds, options);
                }
            }
        }
    }

    fn in_window(&mut self, window: Option<Id>) {
        self.at = match window {
            None => 0,
            Some(Window(id)) => id,
            Some(other) => panic!("{other:?} is no window"),
        };
        assert!(self.parts.contains_key(&self.at), "it is gone");
    }

    fn render(&mut self, s: &mut Scene<Id>, bounds: Rect) -> Option<Duration> {
        let off = s.off_desktop;
        assert_eq!(off, self.lent.is_some() && self.at != 0);
        let part = self.here();
        part.composed += 1;
        let (group, modal) = (part.group, part.modal);
        s.transform(group, |s| paint(s, part, bounds));
        if modal {
            s.modal(|s| s.quad(bounds, 0., 0x010101));
        }
        if let Some((at, _)) = part.palette {
            s.satellite(Id::Palette(0), at, 0.);
        }
        part.next.take()
    }

    fn render_satellite(&mut self, _: Id, s: &mut Scene<Id>, at: Rect) -> Option<Duration> {
        s.quad(at, 0., 0x505050);
        if let Some((_, shows)) = self.here().palette {
            s.window(Window(shows), at.inset(5., 5.));
        }
        None
    }

    fn event(&mut self, target: Id, event: Event) -> bool {
        match event {
            Event::Press if target == Id::Button => {
                self.here().presses += 1;
                self.note("press");
            }
            Event::Press if target == Id::Field => self.here().typing = true,
            Event::Input(Input::Blur) => {
                self.here().typing = false;
                self.note("blur");
            }
            Event::Hover { phase, point } if phase != HoverPhase::Move => {
                self.note(format_args!("{phase:?} {point:?}"));
            }
            Event::Drag(drag) if target == Id::Knob => {
                self.note(format_args!("{:?} {:?}", drag.phase, drag.point));
                return drag.phase != DragPhase::Cancel;
            }
            Event::Scroll(Scroll::Lines(lines)) => self.note(format_args!("scroll {lines}")),
            Event::Carry { phase, point } => self.note(format_args!("{phase:?} {point:?}")),
            Event::Secondary { point } => self.note(format_args!("menu {point:?}")),
            _ => return false,
        }
        true
    }

    fn editor(&mut self) -> Option<(Id, &mut Editor)> {
        let part = self.here();
        part.typing.then_some((Id::Field, &mut part.field))
    }

    fn key(&mut self, key: &Keystroke) -> bool {
        if key.key == KeyValue::Named(NamedKey::F1) {
            self.note("help");
            return true;
        }
        false
    }

    fn focus_changed(&mut self, focused: bool) -> bool {
        self.note(if focused { "keyboard" } else { "no keyboard" });
        true
    }

    fn window_changed(&mut self, state: &WindowState) -> bool {
        self.here().states.push(*state);
        false
    }

    fn observe_press(&mut self, _: Pointer, point: (f32, f32), _: Duration) -> bool {
        self.note(format_args!("down {point:?}"));
        false
    }

    fn files_hovered(&mut self, hover: Option<FileHover>) -> bool {
        match hover {
            Some(hover) => self.note(format_args!("files {:?}", hover.point)),
            None => self.note("files left"),
        }
        self.takes_files.contains(&self.at)
    }

    fn files_dropped(&mut self, paths: &[PathBuf], point: (f32, f32)) -> bool {
        self.note(format_args!("{} files at {point:?}", paths.len()));
        true
    }

    fn take_window_command(&mut self) -> Option<WindowCommand> {
        let at = self.at;
        self.command
            .take_if(|(of, _)| *of == at)
            .map(|(_, command)| command)
    }

    fn window_asked(&mut self, command: WindowCommand) -> bool {
        self.note(format_args!("asked {command:?}"));
        self.takes_asks
    }

    fn window_pulled(&mut self, pulled: Pulled) -> bool {
        let bounds = pulled.bounds;
        self.note(format_args!(
            "{:?} to {} {} {} {}{} at {} {}",
            pulled.phase,
            bounds.x,
            bounds.y,
            bounds.w,
            bounds.h,
            match pulled.edge {
                Some(edge) => format!(" by {edge:?}"),
                None => String::new(),
            },
            pulled.pointer.0,
            pulled.pointer.1,
        ));
        let at = self.at;
        if self.takes_bounds {
            match &mut self.part(at).at {
                At::Attached(_, to) => *to = bounds,
                _ => {
                    let around = self.parts.values_mut();
                    let mut shows = around.flat_map(|part| &mut part.shows);
                    shows.find(|(id, _)| *id == at).expect("shown").1 = bounds;
                }
            }
        }
        self.takes_bounds
    }

    fn take_carry(&mut self) -> Option<Carry> {
        std::mem::take(&mut self.carries).then(|| match self.whole {
            true => Carry::window(),
            false => Carry::new((20., 10.), (0., 0.)),
        })
    }

    fn carried_window(&self) -> Option<Id> {
        self.carried
    }

    fn carry_ended(&mut self, end: CarryEnd) -> bool {
        self.log.push(format!("{end:?}"));
        false
    }

    fn caption_height(&self) -> Option<f32> {
        self.strip
    }

    fn gestures(&self) -> Gestures {
        Gestures::default()
    }
}

/// The application on a desktop that can do all of it, after its first frame.
fn host(app: App) -> Headless<App> {
    let mut host = Headless::new(app, 200, 100);
    host.window(desktop((200., 100.)));
    host.frame();
    host.app_mut().told();
    host
}

fn desktop(size: (f32, f32)) -> WindowState {
    let mut state = WindowState::new(size, 1.);
    state.windows = true;
    state.attached = true;
    state.carry = true;
    state.carries_windows = true;
    state.satellites = true;
    state
}

fn pixel(host: &mut Headless<App>, x: usize, y: usize) -> u32 {
    host.pixels()[y * 200 + x]
}

#[test]
fn it_is_part_of_the_window_around_it_and_has_a_scene_of_its_own() {
    let mut host = host(App::with_one());
    assert_eq!(host.windows(), [(Window(1), true)]);
    assert_eq!(pixel(&mut host, 99, 50), 0x101010);
    assert_eq!(pixel(&mut host, 100, 50), 0x203040);
    assert_eq!(pixel(&mut host, 179, 89), 0x203040);
    assert_eq!(pixel(&mut host, 180, 89), 0x101010);
    let state = host.app().state(1);
    assert_eq!((state.size, state.stands), ((80., 70.), Stands::Inside));
    assert!(state.visible && state.position.is_none());
    // Whatever the desktop does with the one around it.
    assert!(state.outline && !host.app().state(0).outline);
    assert_eq!(
        host.app().described.get(),
        0,
        "there is nothing to describe"
    );
    // Its own scene and pixels are had with it at hand.
    assert!(host.turn_to(Some(Window(1))));
    assert_eq!(host.scene().controls().collect::<Vec<_>>(), [Id::Button]);
    assert_eq!(host.pixels().len(), 80 * 70);
    assert_eq!(host.pixels()[0], 0x203040);
}

#[test]
fn neither_scene_is_composed_for_what_changed_in_the_other() {
    let mut host = host(App::with_one());
    let composed = |host: &Headless<App>| {
        let of = |id| host.app().parts[&id].composed;
        (of(0), of(1))
    };
    let (outer, inner) = composed(&host);
    // What moves in it says so by its own deadline.
    host.app_mut().part(1).next = Some(Duration::from_millis(16));
    host.turn_to(Some(Window(1)));
    host.click(20., 20.);
    host.turn_to(None);
    assert!(host.needs_frame());
    host.frame();
    assert_eq!(composed(&host).1, inner + 1);
    host.advance(Duration::from_millis(16));
    assert!(host.needs_frame());
    host.frame();
    assert_eq!(composed(&host).1, inner + 2);
    // Nor is it, for a frame of the window around it.
    let before = composed(&host);
    host.app_mut().part(0).ink = 0x111111;
    host.frame();
    assert_eq!(composed(&host), (before.0 + 1, before.1));
    assert!(before.0 >= outer);
    assert!(!host.needs_frame(), "at rest nothing is");
}

#[test]
fn one_that_no_scene_shows_is_kept_and_not_composed() {
    let mut host = host(App::with_one());
    host.app_mut().part(0).shows.clear();
    host.frame();
    assert_eq!(host.windows(), [(Window(1), false)]);
    assert!(!host.app().state(1).visible);
    let composed = host.app().parts[&1].composed;
    host.app_mut().part(1).ink = 0x445566;
    host.turn_to(Some(Window(1)));
    host.click(20., 20.);
    assert_eq!(host.app().parts[&1].presses, 0, "it is nowhere");
    for _ in 0..3 {
        host.frame();
    }
    assert_eq!(host.app().parts[&1].composed, composed);
    host.turn_to(None);
    host.app_mut().part(0).shows.push((1, INSIDE));
    host.frame();
    assert_eq!(pixel(&mut host, 120, 80), 0x445566);
    assert!(host.app().state(1).visible);
}

#[test]
fn what_is_done_there_is_done_to_it_and_in_its_own_units() {
    let mut app = App::with_one();
    app.part(1).zoom = 2.;
    let mut host = host(app);
    // Its button is at twenty of the units around it, and twice as large.
    host.click(130., 50.);
    assert_eq!(
        host.app_mut().told(),
        ["1: Enter (15.0, 15.0)", "1: down (15.0, 15.0)", "1: press"]
    );
    assert_eq!(host.app().parts[&1].presses, 1);
    assert_eq!(host.app().parts[&0].presses, 0);
    host.click(20., 20.);
    assert_eq!(host.app().parts[&0].presses, 1);
    // A menu, too.
    host.app_mut().told();
    assert!(host.secondary_click(130., 50.));
    let told = host.app_mut().told();
    assert_eq!(told, ["0: Leave (20.0, 20.0)", "1: menu (15.0, 15.0)"]);
}

#[test]
fn a_pointer_goes_from_one_to_the_other() {
    let mut host = host(App::with_one());
    host.move_to(Pointer::Mouse, 20., 20.);
    host.move_to(Pointer::Mouse, 120., 40.);
    host.move_to(Pointer::Mouse, 150., 80.);
    host.move_to(Pointer::Mouse, 20., 20.);
    host.leave(Pointer::Mouse, 20., 20.);
    assert_eq!(
        host.app_mut().told(),
        [
            "0: Enter (20.0, 20.0)",
            "0: Leave (20.0, 20.0)",
            "1: Enter (20.0, 20.0)",
            "1: Leave (20.0, 20.0)",
            "0: Enter (20.0, 20.0)",
            "0: Leave (20.0, 20.0)",
        ]
    );
}

#[test]
fn a_pointer_that_is_down_belongs_to_the_window_it_went_down_in() {
    let mut app = App::with_one();
    app.part(1).over = Some(Rect::new(0., 0., 20., 20.));
    let mut host = host(app);
    host.press(Pointer::Mouse, 110., 30.);
    host.move_to(Pointer::Mouse, 10., 10.);
    // The window goes along with the pointer: that moves nothing under it.
    host.app_mut().part(0).shows[0].1 = Rect::new(0., 0., 80., 70.);
    host.frame();
    host.move_to(Pointer::Mouse, 12., 11.);
    host.release(Pointer::Mouse, 12., 11.);
    let told = host.app_mut().told();
    let told: Vec<_> = told.iter().filter(|one| !one.contains("down")).collect();
    assert_eq!(
        told,
        [
            "1: Start (10.0, 10.0)",
            "1: Move (-90.0, -10.0)",
            "1: Move (-88.0, -9.0)",
            "1: End (-88.0, -9.0)",
        ]
    );
    // It is over the window where it stands now.
    host.press(Pointer::Mouse, 12., 11.);
    host.release(Pointer::Mouse, 12., 11.);
    assert!(
        host.app_mut()
            .told()
            .contains(&"1: Start (12.0, 11.0)".to_owned())
    );
}

#[test]
fn what_lies_over_it_takes_the_pointer() {
    let mut app = App::with_one();
    app.part(0).over = Some(Rect::new(110., 30., 30., 30.));
    let mut host = host(app);
    host.click(120., 40.);
    assert_eq!(host.app().parts[&1].presses, 0);
    let told = host.app_mut().told();
    assert!(told.contains(&"0: Start (120.0, 40.0)".to_owned()));
    // The rest of it is reached.
    host.app_mut().part(0).over = Some(Rect::new(110., 30., 5., 5.));
    host.frame();
    host.click(130., 40.);
    assert_eq!(host.app().parts[&1].presses, 1);
}

#[test]
fn a_press_gives_the_keyboard_and_one_elsewhere_takes_it_back() {
    let mut app = App::with_one();
    app.part(0).has_field = true;
    app.part(1).has_field = true;
    let mut host = host(app);
    host.focus(true);
    assert_eq!(host.app_mut().told(), ["0: keyboard"]);
    host.click(130., 70.);
    let told = host.app_mut().told();
    assert_eq!(told[..2], ["0: no keyboard", "1: keyboard"]);
    host.frame();
    host.type_text("in");
    assert_eq!(host.app().parts[&1].field.text(), "in");
    let (outer, inner) = (host.app().state(0), host.app().state(1));
    assert_eq!((outer.focused, outer.active), (false, true));
    assert_eq!((inner.focused, inner.active), (true, true));
    // The field outside: the one inside is left, as by any press beside it.
    host.app_mut().told();
    host.click(30., 50.);
    assert_eq!(
        host.app_mut().told()[..3],
        ["1: blur", "1: no keyboard", "0: keyboard"]
    );
    host.frame();
    host.type_text("out");
    assert_eq!(host.app().parts[&0].field.text(), "out");
    assert_eq!(host.app().parts[&1].field.text(), "in");
    // The desktop's keyboard goes with the window that has it.
    host.click(130., 70.);
    host.app_mut().told();
    host.focus(false);
    assert_eq!(host.app_mut().told(), ["1: blur", "1: no keyboard"]);
    assert!(!host.app().state(0).active);
    host.focus(true);
    assert_eq!(host.app_mut().told(), ["1: keyboard"]);
}

#[test]
fn the_tab_key_goes_through_it() {
    let mut app = App::with_one();
    app.parts.insert(2, Part::new(At::Inside, 0x304050));
    app.part(0).shows.push((2, Rect::new(0., 0., 60., 60.)));
    let mut host = host(app);
    host.focus(true);
    let tab = Keystroke::new(KeyValue::Named(NamedKey::Tab));
    let focused = |host: &mut Headless<App>| {
        host.frame();
        let mut found = Vec::new();
        for id in [None, Some(Window(1)), Some(Window(2))] {
            host.turn_to(id);
            found.extend(host.scene().feedback.focused.map(|stop| (id, stop)));
        }
        host.turn_to(None);
        found
    };
    let own = (None, Id::Button);
    let first = (Some(Window(1)), Id::Button);
    let second = (Some(Window(2)), Id::Button);
    for expected in [own, first, second, own, first] {
        host.key(tab);
        let found = focused(&mut host);
        assert!(found.contains(&expected), "{found:?}");
        // What is outside shows which window has it, and no other stop.
        assert!(found.iter().filter(|(id, _)| id.is_some()).count() <= 1);
    }
    let back = tab.modifiers(Modifiers::SHIFT);
    for expected in [own, second, first, own] {
        host.key(back);
        let found = focused(&mut host);
        assert!(found.contains(&expected), "{found:?}");
    }
    // Enter activates the one that has it.
    host.key(tab);
    host.key(Keystroke::new(KeyValue::Named(NamedKey::Enter)));
    assert_eq!(host.app().parts[&1].presses, 1);
}

#[test]
fn a_person_goes_on_writing_in_it_as_they_take_the_window_around_it_by_its_frame() {
    // A caption is an area of the scene, or the strip that the application says it paints.
    for strip in [None, Some(10.)] {
        let mut app = App::with_one();
        app.part(0).caption = strip.is_none();
        app.strip = strip;
        app.part(0).border = 4.;
        app.part(1).has_field = true;
        let mut host = host(app);
        host.focus(true);
        host.click(130., 70.);
        host.frame();
        host.app_mut().told();
        // The caption moves it, and an edge sizes it.
        for (x, y) in [(150., 7.), (2., 60.)] {
            host.press(Pointer::Mouse, x, y);
            host.release(Pointer::Mouse, x, y);
            host.frame();
            let told = host.app_mut().told();
            assert!(!told.iter().any(|one| one.contains("keyboard")), "{told:?}");
            host.type_text("on ");
        }
        assert_eq!(host.app().parts[&1].field.text(), "on on ");
        // Beside the frame nobody moves anything.
        host.click(60., 80.);
        assert!(host.app_mut().told().contains(&"1: no keyboard".to_owned()));
    }
}

#[test]
fn a_window_that_did_not_say_how_it_is_hides_nothing_that_is_inside_it() {
    let mut host = Headless::new(App::with_one(), 200, 100);
    host.frame();
    assert!(host.app().state(1).visible);
    let mut state = desktop((200., 100.));
    state.visible = false;
    host.window(state);
    assert!(!host.app().state(1).visible);
}

/// A window of its own has a keyboard of its own on some systems, and there the one that is taken by its frame has it from
/// then on. So it is where they share one.
#[test]
fn what_is_attached_to_a_window_that_is_taken_by_its_frame_is_written_in_no_more() {
    let mut app = App::new();
    app.part(0).caption = true;
    let beside = Rect::new(200., 10., 80., 70.);
    app.parts
        .insert(1, Part::new(At::Attached(None, beside), 0x203040));
    app.part(1).has_field = true;
    let mut host = host(app);
    host.focus(true);
    host.turn_to(Some(Window(1)));
    host.click(30., 50.);
    assert!(host.app_mut().told().contains(&"1: keyboard".to_owned()));
    host.turn_to(None);
    host.press(Pointer::Mouse, 150., 7.);
    assert!(host.app_mut().told().contains(&"0: keyboard".to_owned()));
}

#[test]
fn a_press_in_a_satellite_takes_the_keyboard_only_for_a_window_that_one_shows() {
    let mut app = App::with_one();
    app.part(1).has_field = true;
    app.parts.insert(2, Part::new(At::Inside, 0x304050));
    app.part(0).palette = Some((Rect::new(200., 0., 90., 80.), 2));
    let mut host = host(app);
    host.focus(true);
    host.click(130., 70.);
    host.frame();
    host.app_mut().told();
    // The margin around what it shows is the satellite's own.
    host.click(202., 40.);
    let told = host.app_mut().told();
    assert!(!told.iter().any(|one| one.contains("keyboard")), "{told:?}");
    host.type_text("on");
    assert_eq!(host.app().parts[&1].field.text(), "on");
    host.click(230., 60.);
    assert!(host.app_mut().told().contains(&"2: keyboard".to_owned()));
}

#[test]
fn a_layer_over_it_takes_its_keyboard_and_gives_it_back() {
    let mut app = App::with_one();
    app.part(1).has_field = true;
    let mut host = host(app);
    host.focus(true);
    host.click(130., 70.);
    host.frame();
    host.type_text("a");
    host.app_mut().told();
    host.app_mut().part(0).modal = true;
    host.frame();
    assert!(host.app_mut().told().contains(&"0: keyboard".to_owned()));
    host.type_text("b");
    assert_eq!(host.app().parts[&1].field.text(), "a");
    host.app_mut().part(0).modal = false;
    host.frame();
    assert!(host.app_mut().told().contains(&"1: keyboard".to_owned()));
}

#[test]
fn a_wheel_it_has_no_use_for_scrolls_what_is_around_it() {
    let mut app = App::with_one();
    app.part(0).list = true;
    let mut host = host(app);
    host.wheel(150., 80., Scroll::Lines(1.));
    assert_eq!(host.app_mut().told(), ["0: scroll 1"]);
    host.app_mut().part(1).list = true;
    host.app_mut().part(1).ink = 1;
    host.turn_to(Some(Window(1)));
    host.click(20., 20.);
    host.turn_to(None);
    host.frame();
    host.app_mut().told();
    host.wheel(150., 80., Scroll::Lines(2.));
    assert!(host.wheel_by(150., 80., (0., 3.), false));
    assert_eq!(host.app_mut().told(), ["1: scroll 2", "1: scroll 3"]);
}

#[test]
fn a_finger_presses_in_it() {
    let mut host = host(App::with_one());
    assert!(!host.touch(3, TouchPhase::Start, 120., 40.));
    host.touch(3, TouchPhase::End, 120., 40.);
    assert_eq!(host.app().parts[&1].presses, 1);
}

#[test]
fn files_are_offered_to_it_before_what_is_around_it() {
    let paths = [PathBuf::from("/a"), PathBuf::from("/b")];
    let mut app = App::with_one();
    app.takes_files = vec![0];
    let mut host = host(app);
    assert!(host.files_hover(Some((150., 80.))));
    assert_eq!(
        host.app_mut().told(),
        ["1: files (50.0, 60.0)", "0: files (150.0, 80.0)"]
    );
    host.app_mut().takes_files = vec![0, 1];
    assert!(host.files_hover(Some((151., 80.))));
    assert_eq!(
        host.app_mut().told(),
        ["1: files (51.0, 60.0)", "0: files left"]
    );
    assert!(host.files_hover(Some((10., 80.))));
    assert_eq!(
        host.app_mut().told(),
        ["1: files left", "0: files (10.0, 80.0)"]
    );
    assert!(host.drop_files(&paths, 150., 80.));
    assert_eq!(
        host.app_mut().told().last().unwrap(),
        "1: 2 files at (50.0, 60.0)"
    );
    host.app_mut().takes_files = vec![0];
    assert!(host.drop_files(&paths, 150., 80.));
    assert_eq!(
        host.app_mut().told().last().unwrap(),
        "0: 2 files at (150.0, 80.0)"
    );
}

#[test]
fn what_is_carried_finds_a_place_in_it_or_around_it() {
    let mut app = App::with_one();
    app.part(0).shelf = true;
    app.part(0).over = Some(Rect::new(0., 80., 20., 20.));
    let mut host = host(app);
    host.press(Pointer::Mouse, 10., 90.);
    host.app_mut().carries = true;
    host.move_to(Pointer::Mouse, 40., 90.);
    host.app_mut().told();
    // It has no place for it: the one around it is asked.
    host.move_to(Pointer::Mouse, 150., 80.);
    assert_eq!(host.app_mut().told(), ["0: Over (150.0, 80.0)"]);
    host.app_mut().part(1).shelf = true;
    host.app_mut().part(1).next = Some(Duration::ZERO);
    host.app_mut().part(0).shows[0].1.w = 81.;
    host.frame();
    let phase = CarryPhase::Leave;
    assert_eq!(
        host.app_mut().told(),
        [
            format!("0: {phase:?} (150.0, 80.0)"),
            "1: Over (50.0, 60.0)".to_owned()
        ],
        "another place came to lie under a pointer at rest"
    );
    host.move_to(Pointer::Mouse, 50., 80.);
    host.move_to(Pointer::Mouse, 150., 80.);
    host.release(Pointer::Mouse, 150., 80.);
    assert_eq!(
        host.app_mut().told(),
        [
            "1: Leave (50.0, 60.0)",
            "0: Over (50.0, 80.0)",
            "0: Leave (50.0, 80.0)",
            "1: Over (50.0, 60.0)",
            "1: Over (50.0, 60.0)",
            "1: Drop (50.0, 60.0)",
            "Taken",
        ]
    );
}

#[test]
fn something_is_carried_out_of_it() {
    let mut app = App::with_one();
    app.part(0).shelf = true;
    app.part(1).over = Some(Rect::new(0., 0., 20., 20.));
    let mut host = host(app);
    host.press(Pointer::Mouse, 110., 30.);
    host.app_mut().carries = true;
    host.move_to(Pointer::Mouse, 130., 30.);
    host.app_mut().told();
    host.release(Pointer::Mouse, 20., 90.);
    let told = host.app_mut().told();
    assert_eq!(told.last().unwrap(), "Taken");
    assert!(told.contains(&"0: Drop (20.0, 90.0)".to_owned()));
    // The gesture in it is over: the next press is a new one.
    host.frame();
    host.click(130., 40.);
    assert_eq!(host.app().parts[&1].presses, 1);
}

#[test]
fn one_can_stand_in_another_that_stands_in_a_third() {
    let mut app = App::with_one();
    app.parts.insert(2, Part::new(At::Inside, 0x708090));
    app.part(1).shows.push((2, Rect::new(40., 0., 40., 40.)));
    app.part(2).has_field = true;
    let mut host = host(app);
    assert_eq!(pixel(&mut host, 141, 21), 0x708090);
    host.focus(true);
    host.click(155., 65. - 5.);
    host.click(152., 40.);
    assert_eq!(host.app().parts[&2].presses, 1);
    let states = [0, 1, 2].map(|id| host.app().state(id));
    assert_eq!(states.map(|state| state.active), [true; 3]);
    assert_eq!(states.map(|state| state.focused), [false, false, true]);
    // A frame of the innermost is one of the outermost, and of none between.
    host.frame();
    let composed = [0, 1, 2].map(|id| host.app().parts[&id].composed);
    host.click(152., 40.);
    host.frame();
    let after = [0, 1, 2].map(|id| host.app().parts[&id].composed);
    assert_eq!((after[1], after[2]), (composed[1], composed[2] + 1));
    // One that is taken from sight takes what is in it along.
    host.app_mut().part(0).shows.clear();
    host.frame();
    assert_eq!(host.windows(), [(Window(1), false), (Window(2), false)]);
    assert!(!host.app().state(2).visible);
}

#[test]
fn no_window_stands_in_itself() {
    let mut app = App::with_one();
    app.parts.insert(2, Part::new(At::Inside, 0x708090));
    app.part(1).shows.push((2, Rect::new(40., 0., 40., 40.)));
    app.part(2).shows.push((1, Rect::new(0., 0., 20., 20.)));
    app.part(2).shows.push((2, Rect::new(0., 0., 20., 20.)));
    let mut host = host(app);
    host.frame();
    assert_eq!(host.windows(), [(Window(1), true), (Window(2), true)]);
    assert_eq!(pixel(&mut host, 145, 25), 0x708090);
}

#[test]
fn a_satellite_can_show_one() {
    let mut app = App::with_one();
    app.part(0).shows.clear();
    app.part(0).palette = Some((Rect::new(200., 10., 90., 80.), 1));
    app.part(1).has_field = true;
    let mut host = host(app);
    assert_eq!(host.app().state(1).size, (80., 70.));
    let pixels = host.satellite_pixels(Id::Palette(0)).unwrap();
    assert_eq!(pixels[0], 0xff505050);
    assert_eq!(pixels[6 * 90 + 6], 0xff203040);
    host.focus(true);
    host.click(225., 35.);
    assert_eq!(host.app().parts[&1].presses, 1);
    host.click(225., 65.);
    host.frame();
    host.type_text("there");
    assert_eq!(host.app().parts[&1].field.text(), "there");
    // It is typed in no more once nobody sees it.
    host.app_mut().part(0).palette = None;
    host.frame();
    assert!(!host.app().state(1).visible);
    host.type_text("nowhere");
    assert_eq!(host.app().parts[&1].field.text(), "there");
}

#[test]
fn a_window_that_is_drawn_smaller_is_as_large_as_it_was() {
    for scale in [1., 0.5, 0.13, 0.005, 0.0001] {
        let mut app = App::with_one();
        app.part(0).group.scale = scale;
        let host = host(app);
        assert_eq!(host.app().state(1).size, (80., 70.), "at {scale}");
    }
}

#[test]
fn a_window_that_comes_under_a_pointer_at_rest_is_entered_without_a_move() {
    let mut app = App::with_one();
    app.parts.insert(2, Part::new(At::Inside, 0x708090));
    let mut host = host(app);
    host.move_to(Pointer::Mouse, 120., 40.);
    assert_eq!(host.app_mut().told(), ["1: Enter (20.0, 20.0)"]);
    let shown = |host: &mut Headless<App>, page: Option<u8>| {
        host.app_mut().part(0).shows = page.map(|page| (page, INSIDE)).into_iter().collect();
        host.frame();
        let told = host.app_mut().told();
        host.frame();
        assert_eq!(host.app_mut().told(), [""; 0], "once");
        told
    };
    let two = "2: Enter (20.0, 20.0)";
    assert_eq!(shown(&mut host, Some(2)), ["1: Leave (20.0, 20.0)", two]);
    assert_eq!(shown(&mut host, None), ["2: Leave (20.0, 20.0)"]);
    assert_eq!(shown(&mut host, Some(2)), [two]);
}

#[test]
fn nothing_moves_in_a_window_that_is_only_ready() {
    let mut app = App::new();
    app.parts.insert(1, Part::new(At::Ready, 0x203040));
    app.parts.insert(2, Part::new(At::Inside, 0x708090));
    app.part(1).shows.push((2, Rect::new(10., 10., 40., 40.)));
    app.part(2).next = Some(Duration::from_millis(10));
    let mut host = host(app);
    let composed = |host: &Headless<App>| host.app().parts[&2].composed;
    assert_eq!(composed(&host), 1);
    host.advance(Duration::from_secs(1));
    assert!(!host.needs_frame());
    host.frame();
    assert_eq!(composed(&host), 1, "nobody sees it");
    host.app_mut().part(1).at = At::Alone;
    host.frame();
    assert_eq!(composed(&host), 2, "it goes on");
}

#[test]
fn files_are_offered_to_what_is_seen_where_they_are() {
    let paths = [PathBuf::from("/a"), PathBuf::from("/b")];
    // The first has a window inside, from 100, 20 on. A satellite lies over part of both, and shows another.
    let mut app = App::with_one();
    app.parts.insert(2, Part::new(At::Inside, 0x708090));
    app.part(0).palette = Some((Rect::new(90., 10., 60., 50.), 2));
    app.takes_files = vec![0, 1, 2];
    let mut host = host(app);
    assert!(host.files_hover(Some((170., 80.))));
    assert_eq!(host.app_mut().told(), ["1: files (70.0, 60.0)"]);
    assert!(host.files_hover(Some((120., 30.))));
    assert_eq!(
        host.app_mut().told(),
        ["1: files left", "2: files (25.0, 15.0)"]
    );
    assert!(host.drop_files(&paths, 120., 30.));
    assert_eq!(
        host.app_mut().told().last().unwrap(),
        "2: 2 files at (25.0, 15.0)"
    );
    // What that one leaves is for the window the satellite stands against, and not for the one that is covered.
    host.app_mut().takes_files = vec![0, 1];
    assert!(host.drop_files(&paths, 121., 30.));
    assert_eq!(
        host.app_mut().told(),
        [
            "2: files (26.0, 15.0)",
            "0: files (121.0, 30.0)",
            "2: files left",
            "0: 2 files at (121.0, 30.0)"
        ]
    );
    assert!(host.drop_files(&paths, 120., 12.));
    assert_eq!(
        host.app_mut().told(),
        ["0: files (120.0, 12.0)", "0: 2 files at (120.0, 12.0)"]
    );
}

#[test]
fn it_is_shown_through_the_groups_and_zooms_around_it() {
    let mut app = App::with_one();
    app.part(0).zoom = 2.;
    app.part(0).group = Transform {
        scale: 0.5,
        translation: (0., 0.),
    };
    app.part(0).shows[0].1 = Rect::new(40., 20., 60., 40.);
    let mut host = host(app);
    // Sixty by forty units of twice the size, drawn half as large.
    let state = host.app().state(1);
    assert_eq!((state.size, state.scale), ((120., 80.), 0.5));
    assert_eq!(pixel(&mut host, 39, 30), 0x101010);
    assert_eq!(pixel(&mut host, 40, 30), 0x203040);
    assert_eq!(pixel(&mut host, 99, 59), 0x203040);
    assert_ne!(pixel(&mut host, 99, 60), 0x203040);
    host.click(25., 15.);
    assert_eq!(host.app().parts[&1].presses, 1);
}

/// Pulls at a point of a window's frame, by so much.
fn pull(host: &mut Headless<App>, from: (f32, f32), by: (f32, f32)) -> Vec<String> {
    host.press(Pointer::Mouse, from.0, from.1);
    assert!(
        !host.app().log.iter().any(|one| one.contains("asked")),
        "a press alone asks for nothing"
    );
    host.app_mut().told();
    host.move_to(Pointer::Mouse, from.0 + by.0, from.1 + by.1);
    host.release(Pointer::Mouse, from.0 + by.0, from.1 + by.1);
    host.app_mut().told()
}

#[test]
fn a_person_pulls_it_by_the_caption_it_paints() {
    let mut app = App::with_one();
    app.part(1).caption = true;
    let mut host = host(app);
    // Declined, the drag goes on as a question for where it would stand.
    assert_eq!(
        pull(&mut host, (150., 25.), (30., 10.)),
        [
            "1: asked Drag",
            "1: Start to 100 20 80 70 at 150 25",
            "1: Move to 130 30 80 70 at 180 35",
            "1: End to 130 30 80 70 at 180 35"
        ]
    );
    assert_eq!(host.app().parts[&0].shows[0].1, INSIDE);
    host.app_mut().takes_bounds = true;
    pull(&mut host, (150., 25.), (30., 10.));
    host.frame();
    assert_eq!(pixel(&mut host, 130, 30), 0x203040);
    // Taken, it is the application's from there on.
    host.app_mut().takes_asks = true;
    assert_eq!(pull(&mut host, (150., 35.), (-9., 9.)), ["1: asked Drag"]);
    // Twice in a place is what maximises a window, and asks that alone.
    host.advance(Duration::from_secs(2));
    host.click(150., 35.);
    host.click(150., 35.);
    assert_eq!(host.app_mut().told(), ["1: asked ToggleMaximize"]);
}

#[test]
fn it_is_carried_away_by_its_caption() {
    let mut app = App::with_one();
    app.part(1).caption = true;
    app.takes_asks = true;
    app.part(0).shelf = true;
    let mut host = host(app);
    host.press(Pointer::Mouse, 150., 25.);
    host.app_mut().carries = true;
    host.app_mut().told();
    // Whether the pointer moved is the application's business here: what counts is that it is down.
    host.move_to(Pointer::Mouse, 150., 45.);
    let told = host.app_mut().told();
    assert_eq!(told[0], "1: asked Drag");
    assert!(told[1].starts_with("0: Over"), "{told:?}");
    host.release(Pointer::Mouse, 20., 90.);
    assert_eq!(host.app_mut().told().last().unwrap(), "Taken");
}

#[test]
fn a_window_that_is_carried_stands_under_the_pointer_where_the_application_says_so() {
    let mut app = App::with_one();
    app.part(1).caption = true;
    app.takes_asks = true;
    app.whole = true;
    let mut host = host(app);
    host.press(Pointer::Mouse, 150., 25.);
    host.app_mut().carries = true;
    host.move_to(Pointer::Mouse, 150., 45.);
    // The picture is as large as the window it was taken from.
    assert_eq!(host.carried_window(), None);
    assert_eq!(host.carried_pixels().map(<[u32]>::len), Some(80 * 70));
    // One that is inside another cannot stand there. Named to stand alone it does, and opens there.
    host.app_mut().carried = Some(Window(1));
    host.frame();
    assert_eq!(host.carried_window(), None);
    host.app_mut().part(0).shows.clear();
    host.app_mut().part(1).at = At::Alone;
    host.frame();
    assert_eq!(host.carried_window(), Some(Window(1)));
    // Over a place that shows what would become of it there is the picture again.
    host.app_mut().part(1).at = At::Attached(None, Rect::new(200., 0., 60., 50.));
    host.frame();
    assert_eq!(host.carried_window(), None);
    host.app_mut().part(1).at = At::Alone;
    host.frame();
    assert_eq!(host.carried_window(), Some(Window(1)));
    host.app_mut().carried = None;
    host.frame();
    assert_eq!(host.carried_window(), None);
    host.app_mut().carried = Some(Window(1));
    host.frame();
    host.app_mut().told();
    host.let_go_outside(None);
    assert_eq!(host.app_mut().told(), ["Left { position: None }"]);
    host.frame();
    assert_eq!(host.carried_window(), None);
    assert_eq!(host.windows(), [(Window(1), true)]);
}

#[test]
fn a_window_that_was_typed_in_and_is_carried_is_typed_in_where_it_is_put() {
    let mut app = App::with_one();
    app.part(1).caption = true;
    app.takes_asks = true;
    app.whole = true;
    let mut host = host(app);
    host.focus(true);
    host.press(Pointer::Mouse, 150., 25.);
    assert!(host.app().state(1).focused);
    host.app_mut().carries = true;
    host.move_to(Pointer::Mouse, 150., 45.);
    host.app_mut().carried = Some(Window(1));
    host.app_mut().part(0).shows.clear();
    host.app_mut().part(1).at = At::Alone;
    host.frame();
    // However long it takes, it is not told that the keyboard is gone.
    host.app_mut().told();
    host.advance(Duration::from_secs(5));
    host.frame();
    assert!(host.app().state(1).focused);
    assert_eq!(host.app_mut().told(), [""; 0]);
    host.let_go_outside(None);
    let beside = Rect::new(200., 0., 60., 50.);
    host.app_mut().part(1).at = At::Attached(None, beside);
    host.app_mut().carried = None;
    host.frame();
    host.app_mut().told();
    host.key(Keystroke::new(KeyValue::Named(NamedKey::F1)));
    assert_eq!(host.app_mut().told(), ["1: help"]);
    assert!(host.app().state(1).focused);
}

#[test]
fn a_window_that_is_carried_past_another_twice_is_typed_in_beside_it_each_time() {
    let mut app = App::with_one();
    app.part(1).caption = true;
    app.takes_asks = true;
    app.whole = true;
    let mut host = host(app);
    host.focus(true);
    host.press(Pointer::Mouse, 150., 25.);
    host.app_mut().carries = true;
    host.move_to(Pointer::Mouse, 150., 45.);
    host.app_mut().carried = Some(Window(1));
    host.app_mut().part(0).shows.clear();
    for time in ["first", "second"] {
        host.app_mut().part(1).at = At::Alone;
        host.frame();
        // The desktop's keyboard stays with the other all along, and nobody says anything of it.
        assert!(host.app().state(0).focused, "away, the {time} time");
        host.app_mut().part(1).at = At::Attached(None, Rect::new(200., 0., 60., 50.));
        host.frame();
        let (outer, inner) = (host.app().state(0), host.app().state(1));
        assert!(!outer.focused && outer.active, "beside, the {time} time");
        assert!(inner.focused, "beside, the {time} time");
    }
}

#[test]
fn a_window_that_is_carried_is_no_place_to_put_it() {
    let mut app = App::with_one();
    app.part(1).caption = true;
    app.takes_asks = true;
    app.whole = true;
    for part in [0, 1] {
        app.part(part).shelf = true;
    }
    let mut host = host(app);
    host.press(Pointer::Mouse, 150., 25.);
    host.app_mut().carries = true;
    host.move_to(Pointer::Mouse, 150., 45.);
    // It already stands where it would, under the pointer: the window around it is asked, and goes on being asked.
    host.frame();
    host.app_mut().told();
    for x in [151., 152.] {
        host.move_to(Pointer::Mouse, x, 45.);
    }
    let told = host.app_mut().told();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told.iter().all(|one| one.starts_with("0: Over")),
        "{told:?}"
    );
}

#[test]
fn a_window_that_nobody_shows_is_as_large_as_it_was() {
    let mut app = App::new();
    let beside = Rect::new(200., 0., 60., 50.);
    app.parts
        .insert(1, Part::new(At::Attached(None, beside), 1));
    let mut host = host(app);
    host.app_mut().part(1).at = At::Inside;
    host.frame();
    let state = host.app().state(1);
    assert_eq!((state.size, state.stands), ((60., 50.), Stands::Inside));
    assert!(!state.visible);
}

#[test]
fn a_desktop_that_cannot_have_a_window_there_has_the_picture() {
    let mut app = App::with_one();
    app.part(1).caption = true;
    app.takes_asks = true;
    app.whole = true;
    app.carried = Some(Window(1));
    let mut host = Headless::new(app, 200, 100);
    let mut state = desktop((200., 100.));
    state.carries_windows = false;
    host.window(state);
    host.frame();
    host.press(Pointer::Mouse, 150., 25.);
    host.app_mut().carries = true;
    host.move_to(Pointer::Mouse, 150., 45.);
    host.app_mut().part(0).shows.clear();
    host.app_mut().part(1).at = At::Alone;
    host.frame();
    assert_eq!(host.carried_window(), None);
    assert!(host.carried().is_some());
}

#[test]
fn it_is_sized_by_the_edges_it_asks_for() {
    let mut app = App::with_one();
    app.part(1).border = 4.;
    app.takes_bounds = true;
    let mut host = host(app);
    assert_eq!(
        pull(&mut host, (101., 50.), (-11., 40.)),
        [
            "1: Start to 100 20 80 70 by West at 101 50",
            "1: Move to 89 20 91 70 by West at 90 90",
            "1: End to 89 20 91 70 by West at 90 90"
        ]
    );
    host.frame();
    assert_eq!(host.app().state(1).size, (91., 70.));
    assert_eq!(
        pull(&mut host, (178., 88.), (10., -20.)),
        [
            "1: Start to 89 20 91 70 by SouthEast at 178 88",
            "1: Move to 89 20 101 50 by SouthEast at 188 68",
            "1: End to 89 20 101 50 by SouthEast at 188 68"
        ]
    );
    host.frame();
    // It never turns inside out.
    let told = pull(&mut host, (90., 40.), (300., 0.));
    assert_eq!(told[1], "1: Move to 189 20 1 50 by West at 390 40");
}

#[test]
fn a_pull_that_loses_its_pointer_is_taken_back() {
    let mut app = App::with_one();
    app.part(1).caption = true;
    app.takes_bounds = true;
    let mut host = host(app);
    host.press(Pointer::Mouse, 150., 25.);
    host.move_to(Pointer::Mouse, 180., 35.);
    host.app_mut().told();
    host.leave(Pointer::Mouse, 180., 35.);
    assert_eq!(
        host.app_mut().told(),
        ["1: Cancel to 100 20 80 70 at 180 35"]
    );
    host.frame();
    assert_eq!(host.app().parts[&0].shows[0].1, INSIDE);
    // Escape does the same, whoever is typed in, and is told to nobody else. What is let go after it is nothing.
    host.press(Pointer::Mouse, 150., 25.);
    host.move_to(Pointer::Mouse, 180., 35.);
    host.app_mut().told();
    host.key(Keystroke::new(KeyValue::Named(NamedKey::Escape)));
    assert_eq!(
        host.app_mut().told(),
        ["1: Cancel to 100 20 80 70 at 180 35"]
    );
    host.move_to(Pointer::Mouse, 190., 35.);
    host.release(Pointer::Mouse, 190., 35.);
    assert_eq!(host.app_mut().told(), [""; 0]);
    host.frame();
    assert_eq!(host.app().parts[&0].shows[0].1, INSIDE);
    // One that only pressed and did not pull has nothing to take back.
    host.press(Pointer::Mouse, 150., 25.);
    host.app_mut().told();
    host.leave(Pointer::Mouse, 180., 35.);
    assert_eq!(host.app_mut().told(), [""; 0]);
}

#[test]
fn a_window_that_is_pulled_goes_out_to_a_side_and_in_again_in_one_movement() {
    let mut app = App::with_one();
    app.part(1).caption = true;
    let mut host = host(app);
    host.press(Pointer::Mouse, 150., 25.);
    host.move_to(Pointer::Mouse, 180., 35.);
    host.app_mut().told();

    // Out of the scene and against a side of the window it is held through, and further out with the pointer.
    let shown = std::mem::take(&mut host.app_mut().part(0).shows);
    host.app_mut().part(1).at = At::Attached(None, Rect::new(200., 30., 80., 70.));
    host.frame();
    assert_eq!(host.app().state(1).stands, Stands::Attached);
    host.move_to(Pointer::Mouse, 260., 45.);
    let told = host.app_mut().told();
    assert_eq!(told, ["1: Move to 210 40 80 70 at 260 45"]);

    // In again, though no scene shows it at first.
    host.app_mut().part(1).at = At::Inside;
    host.frame();
    host.move_to(Pointer::Mouse, 190., 35.);
    let told = host.app_mut().told();
    assert_eq!(told, ["1: Move to 140 30 80 70 at 190 35"]);
    host.app_mut().part(0).shows = shown;
    host.frame();
    assert_eq!(host.app().state(1).stands, Stands::Inside);
    host.release(Pointer::Mouse, 170., 30.);
    let told = host.app_mut().told();
    assert_eq!(told, ["1: End to 120 25 80 70 at 170 30"]);

    // It is over: the pointer is nobody's, and can take hold of it again.
    host.move_to(Pointer::Mouse, 150., 25.);
    assert_eq!(host.app_mut().told(), [""; 0]);
    let told = pull(&mut host, (150., 25.), (20., 0.));
    let again = "1: End to 120 20 80 70 at 170 25";
    assert_eq!(told.last().map(String::as_str), Some(again));
}

#[test]
fn a_pull_that_loses_its_pointer_is_taken_back_wherever_the_window_went() {
    let mut app = App::with_one();
    app.part(1).caption = true;
    let mut host = host(app);
    host.press(Pointer::Mouse, 150., 25.);
    host.move_to(Pointer::Mouse, 180., 35.);
    host.app_mut().part(0).shows.clear();
    host.app_mut().part(1).at = At::Attached(None, Rect::new(200., 30., 80., 70.));
    host.frame();
    host.app_mut().told();
    host.key(Keystroke::new(KeyValue::Named(NamedKey::Escape)));
    let told = host.app_mut().told();
    assert_eq!(told, ["1: Cancel to 100 20 80 70 at 180 35"]);
    host.move_to(Pointer::Mouse, 190., 35.);
    host.release(Pointer::Mouse, 190., 35.);
    assert_eq!(host.app_mut().told(), [""; 0]);
}

#[test]
fn a_window_that_goes_to_another_while_it_is_pulled_hears_no_more_of_the_pull() {
    let place = Rect::new(80., 0., 60., 50.);
    for (at, within) in [
        (At::Alone, false),
        (At::Attached(Some(Window(2)), place), false),
        (At::Inside, true),
    ] {
        let mut app = App::with_one();
        app.part(1).caption = true;
        app.parts.insert(2, Part::new(At::Alone, 0x708090));
        let mut host = host(app);
        host.press(Pointer::Mouse, 150., 25.);
        host.move_to(Pointer::Mouse, 180., 35.);
        host.app_mut().told();
        host.app_mut().part(0).shows.clear();
        host.app_mut().part(1).at = at;
        if within {
            host.app_mut().part(2).shows.push((1, INSIDE));
        }
        for shows in [Some(Window(2)), None] {
            host.turn_to(shows);
            host.frame();
        }
        host.move_to(Pointer::Mouse, 190., 35.);
        host.release(Pointer::Mouse, 190., 35.);
        let told = host.app_mut().told();
        let pulled = |one: &&String| one.contains(" to ");
        assert_eq!(told.iter().find(pulled), None, "{at:?}: {told:?}");
    }
}

#[test]
fn its_commands_are_asked_of_the_application() {
    let mut app = App::with_one();
    app.takes_asks = true;
    let mut host = host(app);
    host.app_mut().command = Some((1, WindowCommand::Maximize(true)));
    host.frame();
    assert_eq!(host.app_mut().told(), ["1: asked Maximize(true)"]);
    host.app_mut().command = Some((1, WindowCommand::Size(10, 20)));
    host.frame();
    assert_eq!(host.app_mut().told(), ["1: asked Size(10, 20)"]);
    host.focus(true);
    host.app_mut().told();
    host.app_mut().command = Some((1, WindowCommand::Focus));
    host.frame();
    assert_eq!(host.app_mut().told(), ["0: no keyboard", "1: keyboard"]);
    host.app_mut().command = Some((1, WindowCommand::Close));
    host.frame();
    host.frame();
    assert!(host.windows().is_empty());
    assert!(host.app_mut().told().contains(&"0: keyboard".to_owned()));
    // It is not there again before it was named no more.
    let part = host.app_mut().parts.remove(&1).unwrap();
    host.frame();
    host.app_mut().parts.insert(1, part);
    host.frame();
    host.frame();
    assert_eq!(host.windows(), [(Window(1), true)]);
}

#[test]
fn the_same_window_goes_from_place_to_place_and_is_typed_in_all_the_way() {
    let mut app = App::with_one();
    app.part(1).has_field = true;
    app.parts.insert(2, Part::new(At::Alone, 0x708090));
    let mut host = host(app);
    host.focus(true);
    host.click(130., 70.);
    host.frame();
    host.type_text("a");
    host.app_mut().told();
    // Another place in the same window.
    host.app_mut().part(0).shows[0].1 = Rect::new(0., 0., 150., 90.);
    host.frame();
    host.type_text("b");
    assert_eq!(host.app_mut().told(), [""; 0]);
    // On its own: the desktop gives the keyboard to a window that opens.
    host.app_mut().part(0).shows.clear();
    host.app_mut().part(1).at = At::Alone;
    host.frame();
    assert_eq!(host.app().described.get(), 2);
    host.turn_to(Some(Window(1)));
    host.focus(true);
    host.type_text("c");
    // Into the other window.
    host.app_mut().part(1).at = At::Inside;
    let there = Rect::new(0., 0., 100., 80.);
    host.app_mut().part(2).shows.push((1, there));
    host.turn_to(Some(Window(2)));
    host.frame();
    host.focus(true);
    host.type_text("d");
    let told = host.app_mut().told();
    assert!(!told.iter().any(|one| one == "1: blur"), "{told:?}");
    assert!(!told.iter().any(|one| one == "1: no keyboard"), "{told:?}");
    assert_eq!(host.app().parts[&1].field.text(), "abcd");
    // Attached to the first one, and back inside.
    host.app_mut().part(2).shows.clear();
    host.app_mut().part(1).at = At::Attached(None, Rect::new(200., 0., 100., 80.));
    host.frame();
    host.turn_to(None);
    host.focus(true);
    host.type_text("e");
    assert_eq!(host.app().parts[&1].field.text(), "abcde");
    assert_eq!(host.app().state(1).stands, Stands::Attached);
    host.app_mut().part(1).at = At::Inside;
    host.app_mut().part(0).shows.push((1, INSIDE));
    host.frame();
    host.frame();
    host.type_text("f");
    assert_eq!(host.app().parts[&1].field.text(), "abcdef");
    let told = host.app_mut().told();
    assert!(!told.iter().any(|one| one == "1: blur"), "{told:?}");
}

#[test]
fn who_writes_inside_a_window_goes_on_wherever_that_one_goes() {
    let beside = Rect::new(200., 10., 80., 70.);
    // One that was pressed, and one that asks for the keyboard in the very turn in which the other goes.
    for asks in [false, true] {
        let mut app = App::new();
        app.parts
            .insert(1, Part::new(At::Attached(None, beside), 0x203040));
        app.parts.insert(2, Part::new(At::Inside, 0x304050));
        app.part(1).shows.push((2, Rect::new(0., 0., 80., 70.)));
        app.part(2).has_field = true;
        let mut host = host(app);
        host.frame();
        host.focus(true);
        if asks {
            host.app_mut().part(2).typing = true;
            host.app_mut().command = Some((2, WindowCommand::Focus));
        } else {
            host.turn_to(Some(Window(1)));
            host.click(30., 50.);
            host.frame();
        }
        // On its own: the desktop gives the keyboard to a window that opens.
        host.app_mut().part(1).at = At::Alone;
        host.frame();
        host.turn_to(Some(Window(1)));
        host.window(desktop((120., 80.)));
        host.focus(true);
        host.type_text("a");
        assert_eq!(host.app().parts[&2].field.text(), "a", "asked: {asks}");
        let (around, inside) = (host.app().state(1), host.app().state(2));
        assert_eq!((around.focused, around.active), (false, true));
        assert_eq!((inside.focused, inside.active), (true, true));
        // Attached again, and then inside the first one.
        host.app_mut().told();
        host.app_mut().part(1).at = At::Attached(None, beside);
        host.frame();
        host.turn_to(None);
        host.focus(true);
        host.type_text("b");
        host.app_mut().part(1).at = At::Inside;
        host.app_mut().part(0).shows.push((1, INSIDE));
        host.frame();
        host.frame();
        host.type_text("c");
        assert_eq!(host.app().parts[&2].field.text(), "abc", "asked: {asks}");
        let told = host.app_mut().told();
        let lost = |one: &String| one == "2: blur" || one == "2: no keyboard";
        assert!(!told.iter().any(lost), "{told:?}");
    }
}

#[test]
fn one_that_went_away_with_the_keyboard_is_told_when_that_does_not_come_after_it() {
    let mut app = App::with_one();
    app.part(1).has_field = true;
    let mut host = host(app);
    host.focus(true);
    host.click(130., 70.);
    host.app_mut().part(0).shows.clear();
    host.app_mut().part(1).at = At::Alone;
    host.frame();
    host.app_mut().told();
    host.advance(Duration::from_secs(1));
    assert!(host.needs_frame());
    host.frame();
    let told = host.app_mut().told();
    assert_eq!(told[..2], ["1: blur", "1: no keyboard"]);
}

#[test]
fn an_attached_window_stands_against_its_parent_for_as_long_as_it_can() {
    let mut app = App::new();
    let beside = Rect::new(200., 30., 60., 50.);
    app.parts
        .insert(1, Part::new(At::Attached(None, beside), 1));
    app.parts.insert(
        2,
        Part::new(
            At::Attached(Some(Window(1)), Rect::new(0., 50., 60., 30.)),
            2,
        ),
    );
    let mut host = host(app);
    assert_eq!(host.windows(), [(Window(1), true), (Window(2), true)]);
    assert_eq!(host.app().state(1).size, (60., 50.));
    assert!(host.app().state(1).visible);
    assert_eq!(host.app().described.get(), 2);
    // A press in it gives it the keyboard of its parent.
    host.focus(true);
    host.turn_to(Some(Window(2)));
    host.click(20., 20.);
    assert_eq!(host.app().parts[&2].presses, 1);
    assert!(host.app().state(2).focused && host.app().state(0).active);
    // One that touches nothing is not seen, and what is attached to it is not either.
    host.app_mut().part(1).at = At::Attached(None, Rect::new(201., 30., 60., 50.));
    host.turn_to(None);
    host.frame();
    assert_eq!(host.windows(), [(Window(1), false), (Window(2), false)]);
    assert!(host.app().state(0).focused, "its keyboard came back");
    // A unit of a side is enough.
    host.app_mut().part(1).at = At::Attached(None, Rect::new(200., 99., 60., 50.));
    host.frame();
    assert_eq!(host.windows(), [(Window(1), true), (Window(2), true)]);
    host.app_mut().part(1).at = At::Attached(None, Rect::new(200., 100., 60., 50.));
    host.frame();
    assert_eq!(host.windows()[0], (Window(1), false), "a corner is not");
}

#[test]
fn a_child_becomes_the_parent_of_what_was_its_own() {
    let mut app = App::new();
    let beside = Rect::new(200., 0., 60., 50.);
    app.parts.insert(1, Part::new(At::Alone, 1));
    app.parts.insert(
        2,
        Part::new(
            At::Attached(Some(Window(1)), Rect::new(120., 0., 50., 50.)),
            2,
        ),
    );
    let mut host = host(app);
    assert_eq!(host.windows(), [(Window(1), true), (Window(2), true)]);
    // The two change places.
    host.app_mut().part(2).at = At::Alone;
    host.app_mut().part(1).at = At::Attached(Some(Window(2)), Rect::new(120., 0., 50., 50.));
    host.frame();
    assert_eq!(host.windows(), [(Window(1), true), (Window(2), true)]);
    assert_eq!(host.app().state(1).stands, Stands::Attached);
    // Each other's parent is nobody's.
    host.app_mut().part(2).at = At::Attached(Some(Window(1)), beside);
    host.frame();
    assert_eq!(host.windows(), [(Window(1), false), (Window(2), false)]);
}

#[test]
fn what_is_attached_to_a_part_of_a_window_stands_beside_that_part() {
    let mut app = App::with_one();
    app.parts.insert(
        2,
        Part::new(
            At::Attached(Some(Window(1)), Rect::new(80., 0., 60., 50.)),
            2,
        ),
    );
    let mut host = host(app);
    // The part it belongs to is composed with the first frame.
    host.frame();
    assert_eq!(host.windows(), [(Window(1), true), (Window(2), true)]);
    // Taken from sight, it takes that along.
    host.app_mut().part(0).shows.clear();
    host.frame();
    host.frame();
    assert_eq!(host.windows(), [(Window(1), false), (Window(2), false)]);
}

#[test]
fn a_run_ends_with_its_last_window_that_stands_alone() {
    let mut app = App::with_one();
    let beside = Rect::new(200., 0., 60., 50.);
    app.parts
        .insert(2, Part::new(At::Attached(None, beside), 2));
    let mut host = host(app);
    assert!(host.close());
    host.frame();
    assert!(host.is_over());
}

#[test]
fn an_attached_window_is_sized_within_its_limits() {
    let mut app = App::new();
    app.takes_bounds = true;
    let beside = Rect::new(200., 0., 100., 50.);
    app.parts
        .insert(1, Part::new(At::Attached(None, beside), 1));
    app.part(1).border = 5.;
    let mut host = host(app);
    host.turn_to(Some(Window(1)));
    assert_eq!(
        pull(&mut host, (98., 25.), (30., 0.)),
        [
            "1: Start to 200 0 100 50 by East at 298 25",
            "1: Move to 200 0 130 50 by East at 328 25",
            "1: End to 200 0 130 50 by East at 328 25"
        ]
    );
    host.frame();
    assert_eq!(host.app().state(1).size, (130., 50.));
    let told = pull(&mut host, (128., 25.), (-500., 0.));
    assert_eq!(
        told[1], "1: Move to 200 0 40 50 by East at -172 25",
        "the least it was described with"
    );
}

#[test]
fn the_side_an_attached_window_stands_at_its_parent_with_is_no_edge() {
    let sides = [
        (Rect::new(200., 0., 60., 50.), (2., 25.), ResizeEdge::West),
        (Rect::new(-60., 0., 60., 50.), (58., 25.), ResizeEdge::East),
        (Rect::new(20., 100., 60., 50.), (30., 2.), ResizeEdge::North),
        (
            Rect::new(20., -50., 60., 50.),
            (30., 48.),
            ResizeEdge::South,
        ),
    ];
    for (beside, held, edge) in sides {
        let mut app = App::new();
        app.parts
            .insert(1, Part::new(At::Attached(None, beside), 1));
        app.part(1).border = 5.;
        let mut host = host(app);
        for (attached, at) in sides.map(|(_, at, _)| (at != held, at)) {
            host.turn_to(Some(Window(1)));
            let told = pull(&mut host, at, (7., 7.));
            let by = told.iter().any(|line| line.contains(" by "));
            assert_eq!(by, attached, "held by the {edge:?} side: {told:?}");
        }
        // Lying over its parent it is free on every side.
        host.app_mut().part(1).at = At::Attached(None, Rect::new(40., 20., 60., 50.));
        host.frame();
        host.turn_to(Some(Window(1)));
        let told = pull(&mut host, held, (7., 7.));
        assert!(told[0].contains(&format!(" by {edge:?} ")), "{told:?}");
    }
}

#[test]
fn an_edge_that_sizes_a_window_lies_above_what_is_inside_it() {
    let mut app = App::new();
    let around = Rect::new(40., 20., 100., 60.);
    app.parts
        .insert(1, Part::new(At::Attached(None, around), 1));
    // What is inside it fills it, and has a button under the edge as well.
    app.parts.insert(2, Part::new(At::Inside, 2));
    app.part(1).border = 15.;
    app.part(1).shows.push((2, Rect::new(0., 0., 100., 60.)));
    let mut host = host(app);
    host.frame();
    host.turn_to(Some(Window(1)));
    host.app_mut().told();
    host.move_to(Pointer::Mouse, 30., 20.);
    host.move_to(Pointer::Mouse, 12., 20.);
    assert_eq!(
        host.app_mut().told(),
        ["2: Enter (30.0, 20.0)", "2: Leave (30.0, 20.0)"],
        "and nothing below it is entered"
    );
    assert_eq!(
        pull(&mut host, (12., 20.), (-20., 0.))[1],
        "1: Move to 20 20 120 60 by West at 32 40"
    );
    for pointer in [Pointer::Touch(1), Pointer::Pen] {
        host.press(pointer, 12., 20.);
        host.release(pointer, 12., 20.);
        assert_eq!(host.app().parts[&2].presses, 0, "{pointer:?}");
        host.app_mut().told();
    }
    // What went down inside stays there, and over the edge it is let go of.
    host.press(Pointer::Mouse, 17., 20.);
    host.move_to(Pointer::Mouse, 12., 20.);
    host.app_mut().told();
    host.release(Pointer::Mouse, 12., 20.);
    assert_eq!(
        host.app_mut().told(),
        ["2: press", "2: Leave (12.0, 20.0)"],
        "it is a press of the button, and the pointer is at the edge then"
    );
    // The edge comes to a pointer at rest, and goes from it.
    host.move_to(Pointer::Mouse, 30., 20.);
    host.app_mut().told();
    host.app_mut().part(1).border = 35.;
    host.frame();
    assert_eq!(host.app_mut().told(), ["2: Leave (30.0, 20.0)"]);
    host.app_mut().part(1).border = 15.;
    host.frame();
    assert_eq!(host.app_mut().told(), ["2: Enter (30.0, 20.0)"]);
    // The wheel and what is dropped have no use for an edge.
    host.move_to(Pointer::Mouse, 12., 20.);
    host.app_mut().told();
    host.app_mut().part(2).list = true;
    host.frame();
    host.wheel(12., 20., Scroll::Lines(1.));
    assert_eq!(host.app_mut().told(), ["2: scroll 1"]);
}

#[test]
fn a_window_takes_the_keyboard_back_from_one_that_belongs_to_it() {
    for at in [
        At::Inside,
        At::Attached(None, Rect::new(200., 0., 60., 50.)),
    ] {
        let mut app = App::with_one();
        app.part(1).at = at;
        let mut host = host(app);
        host.focus(true);
        assert!(host.turn_to(Some(Window(1))));
        host.focus(true);
        host.app_mut().told();
        // The system gives it to the window it knows, and nobody asked for it to go anywhere else.
        host.turn_to(None);
        host.focus(true);
        assert_eq!(host.app_mut().told(), Vec::<String>::new());
        host.command(WindowCommand::Focus);
        assert_eq!(
            host.app_mut().told(),
            ["1: no keyboard", "0: keyboard"],
            "{at:?}"
        );
    }
}

#[test]
fn a_host_that_attaches_nothing_leaves_a_window_what_it_is() {
    let mut app = App::with_one();
    app.parts.insert(
        2,
        Part::new(At::Attached(None, Rect::new(200., 0., 60., 50.)), 2),
    );
    let mut host = Headless::new(app, 200, 100);
    host.frame();
    assert_eq!(host.windows(), [(Window(1), true)]);
    host.app_mut().part(1).at = At::Alone;
    host.frame();
    assert_eq!(host.windows(), [(Window(1), true)]);
    assert_eq!(host.app().state(1).stands, Stands::Inside);
}

#[test]
fn it_is_found_by_what_it_describes() {
    let mut host = host(App::with_one());
    let found = host.find(Role::Button, "Go").unwrap();
    assert_eq!(found.bounds, Rect::new(110., 30., 30., 20.));
    assert!(host.click_on(Role::Button, "Go"));
    assert_eq!(host.app().parts[&1].presses, 1);
}

/// Somebody elsewhere who looks at a window.
struct Eye {
    acts: std::rc::Rc<std::cell::RefCell<Vec<Act>>>,
    seen: std::rc::Rc<std::cell::RefCell<(u64, Painting)>>,
}

impl Outlet<Id> for Eye {
    fn view(&mut self) -> Option<OutletView> {
        Some(OutletView::new((200., 100.), 1.))
    }
    fn next(&mut self) -> Option<Act> {
        let mut acts = self.acts.borrow_mut();
        (!acts.is_empty()).then(|| acts.remove(0))
    }
    fn show(&mut self, frame: OutletFrame<'_, Id>) {
        let mut seen = self.seen.borrow_mut();
        seen.0 = frame.number;
        seen.1.take(frame.scene);
    }
}

/// An application that lends a window with another inside it.
struct Lends {
    app: App,
    acts: std::rc::Rc<std::cell::RefCell<Vec<Act>>>,
    seen: std::rc::Rc<std::cell::RefCell<(u64, Painting)>>,
    waker: std::rc::Rc<std::cell::RefCell<Option<xen::OutletWaker>>>,
}

impl Render for Lends {
    type Action = Id;
    fn windows(&self, windows: &mut Windows<Id>) {
        windows.through(Window(1), |waker| {
            *self.waker.borrow_mut() = Some(waker);
            Box::new(Eye {
                acts: self.acts.clone(),
                seen: self.seen.clone(),
            })
        });
        windows.inside(Window(2));
    }
    fn in_window(&mut self, window: Option<Id>) {
        self.app.in_window(window);
    }
    fn render(&mut self, s: &mut Scene<Id>, bounds: Rect) -> Option<Duration> {
        self.app.render(s, bounds)
    }
    fn event(&mut self, target: Id, event: Event) -> bool {
        self.app.event(target, event)
    }
    fn window_changed(&mut self, state: &WindowState) -> bool {
        self.app.window_changed(state)
    }
}

#[test]
fn whoever_is_shown_a_window_is_shown_what_stands_in_it() {
    let mut app = App::with_one();
    app.lent = Some(1);
    app.part(0).shows.clear();
    app.parts.insert(2, Part::new(At::Inside, 0x708090));
    app.part(1).shows.push((2, INSIDE));
    let lends = Lends {
        app,
        acts: Default::default(),
        seen: Default::default(),
        waker: Default::default(),
    };
    let (acts, seen, waker) = (lends.acts.clone(), lends.seen.clone(), lends.waker.clone());
    let mut host = Headless::new(lends, 200, 100);
    host.frame();
    host.frame();
    let inks = || {
        let seen = seen.borrow();
        let ink = |one: &Primitive| match one {
            Primitive::Quad { color, .. } => Some(*color),
            _ => None,
        };
        seen.1.primitives.iter().filter_map(ink).collect::<Vec<_>>()
    };
    assert_eq!(inks(), [0x203040, 0x708090]);
    // It is read there as well.
    let named = |name: &str| {
        let seen = seen.borrow();
        let regions = seen.1.regions.iter().filter(|one| one.name == name);
        regions.map(|one| one.bounds).collect::<Vec<_>>()
    };
    assert_eq!(named("Go"), [BUTTON, Rect::new(110., 30., 30., 20.)]);
    let press = |pressed| Act {
        frame: seen.borrow().0,
        did: Did::Button {
            pointer: Pointer::Mouse,
            button: PointerButton::Primary,
            pressed,
            point: (120., 40.),
        },
    };
    let both = [press(true), press(false)];
    acts.borrow_mut().extend(both);
    waker.borrow().as_ref().unwrap().wake();
    host.frame();
    assert_eq!(host.app().app.parts[&2].presses, 1);
    let state = host.app().app.state(2);
    assert!(!state.carry && !state.satellites && !state.attached);
}

#[test]
fn a_frame_of_it_costs_the_window_around_it_no_scene() {
    // Not a measure, only the shape of one: many frames of the one inside, and the time is not that of the other.
    let mut app = App::with_one();
    app.part(1).next = Some(Duration::from_millis(10));
    let mut host = host(app);
    let (outer, start) = (host.app().parts[&0].composed, Instant::now());
    for _ in 0..50 {
        host.app_mut().part(1).next = Some(Duration::from_millis(10));
        host.advance(Duration::from_millis(10));
        host.frame();
    }
    assert!(start.elapsed() < Duration::from_secs(5));
    // The window at hand is composed with every frame a test asks for.
    assert_eq!(host.app().parts[&0].composed, outer + 50);
    host.turn_to(Some(Window(1)));
    assert!(host.app().parts[&1].composed >= 50);
}
