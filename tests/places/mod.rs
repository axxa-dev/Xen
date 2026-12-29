//! An application whose windows stand anywhere, and people elsewhere who are shown some of them: for the tests of what is
//! the same wherever a window stands.
#![allow(dead_code, reason = "every test uses a part of it")]
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
    rc::Rc,
    time::Duration,
};
use xen::{
    Act, Carry, CarryEnd, Cursor, Did, DragPhase, Editor, Event, FileHover, Headless, HoverPhase,
    Input, InputKind, KeyValue, Keystroke, Modifiers, NamedKey, Outlet, OutletFrame, OutletView,
    OutletWaker, OwnedKey, Painting, Paste, Pointer, PointerButton, Primitive, Pulled, Rect,
    Render, Scene, Scroll, WindowCommand, WindowOptions, WindowState, Windows,
};

/// What there is in a window, and the windows themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Id {
    Window(u8),
    Button,
    Knob,
    Field,
    List,
    Shelf,
    Palette,
}
pub use Id::Window;

/// Where a window stands, in the words of the application.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    Alone,
    Inside,
    Outlet,
    /// Attached to that one, there.
    Attached(u8, Rect),
}

/// What a scene shows of another window.
#[derive(Clone, Copy)]
pub enum Shows {
    Whole(u8, Rect),
    Again(u8, Rect),
}
pub use Shows::{Again, Whole};

/// What the application keeps for a window. The window of the run is number zero.
pub struct Part {
    pub at: At,
    pub ink: u32,
    pub shows: Vec<Shows>,
    /// Where a satellite of it stands, and what that one shows.
    pub palette: Option<(Rect, Shows)>,
    pub zoom: f32,
    /// Where its button is, if it has one.
    pub button: Option<Rect>,
    pub knob: bool,
    pub list: bool,
    pub shelf: bool,
    pub caption: bool,
    /// What it shows is there to be looked at, and nothing more.
    pub inert: bool,
    pub writes: bool,
    pub field: Editor,
    pub typing: bool,
    pub presses: usize,
    pub composed: usize,
    /// Whether somebody else than the person at this screen could see its last scene.
    pub away: bool,
    pub states: Vec<WindowState>,
    pub next: Option<Duration>,
}

pub const BUTTON: Rect = Rect::new(10., 10., 20., 10.);
pub const FIELD: Rect = Rect::new(10., 30., 50., 14.);
pub const KNOB: Rect = Rect::new(60., 0., 20., 20.);
/// Where the window stands that is shown in many places: it is 80 by 70 large.
pub const HOME: Rect = Rect::new(100., 20., 80., 70.);

impl Part {
    pub fn new(at: At, ink: u32) -> Self {
        Self {
            at,
            ink,
            shows: Vec::new(),
            palette: None,
            zoom: 1.,
            button: Some(BUTTON),
            knob: false,
            list: false,
            shelf: false,
            caption: false,
            inert: false,
            writes: false,
            field: Editor::new(InputKind::Text, ""),
            typing: false,
            presses: 0,
            composed: 0,
            away: false,
            states: Vec::new(),
            next: None,
        }
    }

    pub fn paint(&mut self, s: &mut Scene<Id>, bounds: Rect) {
        s.quad(bounds, 0., self.ink);
        if self.caption {
            s.window_drag(Rect::new(0., 0., bounds.w, 8.));
            s.window_resize(3.);
        }
        if self.list {
            s.on_scroll(bounds, Id::List);
        }
        if self.shelf {
            s.on_carry(bounds, Id::Shelf);
        }
        if let Some(at) = self.button {
            s.quad(at, 0., 0x00ff00);
            s.control(at, Id::Button);
            s.on_hover(at, Id::Button);
            s.cursor(at, Cursor::Pointer);
        }
        if self.knob {
            s.hit(KNOB, Id::Knob);
        }
        if self.writes {
            s.control(FIELD, Id::Field);
            self.field.paint(s, FIELD, 10., 0xffffff, 0, 0x4080ff);
        }
        for one in self.shows.clone() {
            match self.inert {
                true => s.inert(bounds, |s| show(s, one)),
                false => show(s, one),
            }
        }
    }
}

pub fn show(s: &mut Scene<Id>, one: Shows) {
    match one {
        Whole(id, area) => s.window(Window(id), area),
        Again(id, area) => s.mirror(Window(id), area),
    }
}

/// Somebody elsewhere: what they see, do and have.
pub struct Seat {
    pub view: Cell<Option<OutletView>>,
    pub ready: Cell<bool>,
    pub acts: RefCell<VecDeque<Act>>,
    /// The number of the frame seen last, and its paint.
    pub seen: RefCell<(u64, Painting)>,
    pub caret: Cell<Option<Rect>>,
    pub cursor: Cell<Cursor>,
    /// Which field that caret is of, and whether files would be taken where they were held.
    pub field: Cell<u32>,
    pub takes: Cell<bool>,
    /// What it was asked, and what was copied and selected there.
    pub asked: RefCell<Vec<WindowCommand>>,
    pub copied: RefCell<Vec<String>>,
    pub selected: RefCell<Vec<String>>,
    /// What is on the clipboard there, and what is selected, if that can be pasted there: it answers at once.
    pub paste: RefCell<Option<String>>,
    pub primary: RefCell<Option<String>>,
    /// What each text is for that it was asked for.
    pub pastes: RefCell<Vec<Paste>>,
    pub waker: RefCell<Option<OutletWaker>>,
}

impl Seat {
    pub fn new(size: (f32, f32)) -> Rc<Self> {
        Rc::new(Self {
            view: Cell::new(Some(OutletView::new(size, 1.))),
            ready: Cell::new(true),
            acts: Default::default(),
            seen: Default::default(),
            caret: Default::default(),
            cursor: Default::default(),
            field: Default::default(),
            takes: Default::default(),
            asked: Default::default(),
            copied: Default::default(),
            selected: Default::default(),
            paste: Default::default(),
            primary: Default::default(),
            pastes: Default::default(),
            waker: Default::default(),
        })
    }

    pub fn wake(&self) {
        self.waker.borrow().as_ref().expect("it opened").wake();
    }

    pub fn frame(&self) -> u64 {
        self.seen.borrow().0
    }

    /// Does this to the frame it sees.
    pub fn act(&self, did: Did) {
        self.act_on(self.frame(), did);
    }

    pub fn act_on(&self, frame: u64, did: Did) {
        self.acts.borrow_mut().push_back(Act { frame, did });
        self.wake();
    }

    pub fn button(&self, pressed: bool, point: (f32, f32)) {
        self.act(button(pressed, point));
    }

    pub fn click(&self, point: (f32, f32)) {
        self.button(true, point);
        self.button(false, point);
    }

    pub fn moved(&self, point: (f32, f32)) {
        self.act(Did::Moved {
            pointer: Pointer::Mouse,
            point,
        });
    }

    pub fn typed(&self, letter: &str) {
        for pressed in [true, false] {
            self.act(Did::Key {
                key: OwnedKey::Character(letter.to_owned()),
                text: pressed.then(|| letter.to_owned()),
                code: None,
                repeat: false,
                pressed,
            });
        }
    }

    pub fn named(&self, key: NamedKey) {
        for pressed in [true, false] {
            self.act(Did::Key {
                key: OwnedKey::Named(key),
                text: None,
                code: None,
                repeat: false,
                pressed,
            });
        }
    }

    /// Every quad it sees of a window in this colour, in its own units.
    pub fn quads(&self, ink: u32) -> Vec<Rect> {
        let seen = self.seen.borrow();
        let mut map = xen::Transform::default();
        let mut found = Vec::new();
        for one in &seen.1.primitives {
            match one {
                Primitive::Transform(to) => map = *to,
                Primitive::Quad {
                    rect, color, clip, ..
                } if *color == ink => found.push(map.rect(rect.intersect(*clip))),
                _ => {}
            }
        }
        found
    }
}

pub fn button(pressed: bool, point: (f32, f32)) -> Did {
    Did::Button {
        pointer: Pointer::Mouse,
        button: PointerButton::Primary,
        pressed,
        point,
    }
}

pub struct Eye(pub Rc<Seat>);

impl Outlet<Id> for Eye {
    fn view(&mut self) -> Option<OutletView> {
        self.0.view.get()
    }
    fn ready(&mut self) -> bool {
        self.0.ready.get()
    }
    fn next(&mut self) -> Option<Act> {
        self.0.acts.borrow_mut().pop_front()
    }
    fn show(&mut self, frame: OutletFrame<'_, Id>) {
        let mut seen = self.0.seen.borrow_mut();
        seen.0 = frame.number;
        seen.1.take(frame.scene);
        self.0.caret.set(frame.caret);
        self.0.field.set(frame.field);
        self.0.cursor.set(frame.cursor);
        self.0.takes.set(frame.takes_files);
    }
    fn asked(&mut self, command: WindowCommand) {
        self.0.asked.borrow_mut().push(command);
    }
    fn paste(&mut self, asked: Paste) {
        let (command, text) = match asked.primary {
            false => (WindowCommand::Paste, &self.0.paste),
            true => (WindowCommand::PastePrimary, &self.0.primary),
        };
        self.0.asked.borrow_mut().push(command);
        self.0.pastes.borrow_mut().push(asked);
        if let Some(text) = text.borrow().clone() {
            self.0.act(Did::Pasted {
                text,
                asked: Some(asked),
            });
        }
    }
    fn copied(&mut self, text: &str) -> bool {
        self.0.copied.borrow_mut().push(text.to_owned());
        true
    }
    fn selected(&mut self, text: &str) -> bool {
        self.0.selected.borrow_mut().push(text.to_owned());
        true
    }
    fn has_primary(&self) -> bool {
        self.0.primary.borrow().is_some()
    }
}

pub struct App {
    pub at: u8,
    pub parts: BTreeMap<u8, Part>,
    pub seats: BTreeMap<u8, Rc<Seat>>,
    pub log: Vec<String>,
    pub carries: bool,
    pub takes_files: bool,
    pub command: Option<(u8, WindowCommand)>,
    /// What a press on the knob asks of the window.
    pub knob: Option<WindowCommand>,
    /// It does what it is asked for a window that belongs to another.
    pub obeys: bool,
}

impl App {
    pub fn new() -> Self {
        let mut parts = BTreeMap::new();
        parts.insert(0, Part::new(At::Alone, 0x101010));
        Self {
            at: 0,
            parts,
            seats: BTreeMap::new(),
            log: Vec::new(),
            carries: false,
            takes_files: false,
            command: None,
            knob: None,
            obeys: false,
        }
    }

    /// Window 1 stands in the first window, and two other people have it as well: window 2 shows it twice as large, and
    /// window 3 as large as it is, between two bars of fifteen.
    pub fn shared() -> Self {
        let mut app = Self::new();
        app.parts.insert(1, Part::new(At::Inside, 0x203040));
        app.part(1).writes = true;
        app.part(0).shows.push(Whole(1, HOME));
        app.lend(2, (160., 140.));
        app.lend(3, (80., 100.));
        app
    }

    /// Somebody elsewhere is given window 1, in a window of their own.
    pub fn lend(&mut self, id: u8, size: (f32, f32)) {
        let mut part = Part::new(At::Outlet, 0x505050);
        part.button = None;
        let whole = Rect::new(0., 0., size.0, size.1);
        part.shows.push(Again(1, whole));
        self.parts.insert(id, part);
        self.seats.insert(id, Seat::new(size));
    }

    pub fn part(&mut self, of: u8) -> &mut Part {
        self.parts.get_mut(&of).expect("a window there is")
    }

    pub fn here(&mut self) -> &mut Part {
        let at = self.at;
        self.part(at)
    }

    pub fn note(&mut self, what: impl std::fmt::Display) {
        self.log.push(format!("{}: {what}", self.at));
    }

    pub fn told(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    pub fn state(&self, of: u8) -> WindowState {
        *self.parts[&of].states.last().expect("it was told")
    }

    pub fn text(&self, of: u8) -> &str {
        self.parts[&of].field.text()
    }
}

impl Render for App {
    type Action = Id;

    fn ui_scale(&self, _: f32, _: f32) -> f32 {
        self.parts[&self.at].zoom
    }

    fn windows(&self, windows: &mut Windows<Id>) {
        for (id, part) in self.parts.iter().filter(|(id, _)| **id != 0) {
            match part.at {
                At::Alone => windows.show(Window(*id), || WindowOptions::default().size(80., 70.)),
                At::Inside => windows.inside(Window(*id)),
                At::Attached(to, bounds) => {
                    let to = (to != 0).then_some(Window(to));
                    windows.attached(Window(*id), to, bounds, WindowOptions::default);
                }
                At::Outlet => {
                    let seat = &self.seats[id];
                    windows.through(Window(*id), |waker| {
                        *seat.waker.borrow_mut() = Some(waker);
                        Box::new(Eye(seat.clone()))
                    });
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
        let away = s.off_desktop;
        let part = self.here();
        part.composed += 1;
        part.away = away;
        part.paint(s, bounds);
        if let Some((at, _)) = part.palette {
            s.satellite(Id::Palette, at, 0.);
        }
        part.next
    }

    fn render_satellite(&mut self, _: Id, s: &mut Scene<Id>, at: Rect) -> Option<Duration> {
        s.quad(at, 0., 0x606060);
        if let Some((_, shows)) = self.here().palette {
            show(s, shows);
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
            Event::Hover { phase, .. } if phase != HoverPhase::Move => {
                self.note(format_args!("{phase:?}"));
            }
            Event::Drag(drag) if target == Id::Knob => {
                self.note(format_args!("{:?} {:?}", drag.phase, drag.point));
                if drag.phase == DragPhase::Start {
                    self.command = self.knob.map(|command| (self.at, command));
                }
                return drag.phase != DragPhase::Cancel;
            }
            Event::Scroll(Scroll::Lines(lines)) => {
                self.here().ink += 1;
                self.note(format_args!("scroll {lines}"));
            }
            Event::Carry { phase, point } => self.note(format_args!("{phase:?} {point:?}")),
            _ => return false,
        }
        true
    }

    fn editor(&mut self) -> Option<(Id, &mut Editor)> {
        let part = self.here();
        part.typing.then_some((Id::Field, &mut part.field))
    }

    fn key(&mut self, key: &Keystroke) -> bool {
        let KeyValue::Character(letter) = key.key else {
            return false;
        };
        if key.modifiers.control() && letter == "g" {
            self.note("go");
            return true;
        }
        false
    }

    fn modifiers_changed(&mut self, held: Modifiers) -> bool {
        self.note(if held.control() {
            "control"
        } else {
            "no control"
        });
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

    fn pasted(&mut self, text: &str) -> bool {
        self.note(format_args!("pasted {text}"));
        true
    }

    fn window_asked(&mut self, command: WindowCommand) -> bool {
        self.note(format_args!("asked {command:?}"));
        self.obeys
    }

    fn window_pulled(&mut self, pulled: Pulled) -> bool {
        self.note(format_args!("pulled {:?}", pulled.phase));
        false
    }

    fn take_window_command(&mut self) -> Option<WindowCommand> {
        let at = self.at;
        let command = self.command.take_if(|(of, _)| *of == at);
        command.map(|(_, command)| command)
    }

    fn take_carry(&mut self) -> Option<Carry> {
        std::mem::take(&mut self.carries).then(|| Carry::new((20., 10.), (0., 0.)))
    }

    fn carry_ended(&mut self, end: CarryEnd) -> bool {
        self.log.push(format!("{end:?}"));
        false
    }

    fn files_hovered(&mut self, hover: Option<FileHover>) -> bool {
        match hover {
            Some(hover) => self.note(format_args!("files {:?}", hover.point)),
            None => self.note("files left"),
        }
        self.takes_files && self.at == 1
    }

    fn files_dropped(&mut self, paths: &[std::path::PathBuf], point: (f32, f32)) -> bool {
        self.note(format_args!("{} files at {point:?}", paths.len()));
        true
    }
}

/// The application on a desktop, once it asks for nothing any more.
pub fn host(app: App) -> Headless<App> {
    let mut host = Headless::new(app, 200, 100);
    let mut state = WindowState::new((200., 100.), 1.);
    (state.windows, state.carry, state.satellites) = (true, true, true);
    state.attached = true;
    host.window(state);
    settle(&mut host);
    host.app_mut().told();
    host
}

/// Frames until none is wanted. Returns how many it took.
pub fn settle(host: &mut Headless<App>) -> usize {
    host.frame();
    let mut frames = 1;
    while host.needs_frame() {
        host.frame();
        frames += 1;
        assert!(frames < 12, "it never rests");
    }
    frames
}

pub fn seat(host: &Headless<App>, of: u8) -> Rc<Seat> {
    host.app().seats[&of].clone()
}

pub fn pixel(host: &mut Headless<App>, x: usize, y: usize) -> u32 {
    host.pixels()[y * 200 + x] & 0xffffff
}

pub fn control(held: bool) -> Did {
    Did::Modifiers(if held {
        Modifiers::CONTROL
    } else {
        Modifiers::default()
    })
}
