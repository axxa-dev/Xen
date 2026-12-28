//! Something carried from one window to another (D-0051), through the public window-free host.
#![cfg(not(target_os = "android"))]

use std::time::Duration;
use xen::{
    Carry, CarryEnd, CarryPhase, Content, Drag, DragPhase, Event, Headless, Pointer, Rect, Render,
    Scene, WindowOptions, WindowState, Windows,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Id {
    Window(u8),
    /// The thing that is carried, and a place to put it down.
    Tab,
    Shelf,
    Other,
    Palette,
}
use Id::{Shelf, Window};

const MOUSE: Pointer = Pointer::Mouse;
const TAB: (f32, f32) = (10., 10.);
const SHELF: Rect = Rect {
    x: 50.,
    y: 40.,
    w: 60.,
    h: 30.,
};
const ON_SHELF: (f32, f32) = (60., 50.);

/// What the application was told, and in which window.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Told {
    Drag(Option<Id>, DragPhase),
    Carry(Option<Id>, Id, CarryPhase, (f32, f32)),
    Ended(CarryEnd),
}

#[derive(Default)]
struct App {
    windows: Vec<Id>,
    at: Option<Id>,
    told: Vec<Told>,
    /// Asked of the host at its next question.
    carry: Option<Carry>,
    /// What other programs are given of the tab.
    contents: Vec<Content>,
    /// Whether the tab is handed over once it is dragged out of the window.
    leaves: bool,
    refuses: bool,
    shelf: Option<Id>,
    veiled: bool,
    palette: bool,
    /// The ink of the picture, how often it was painted, and when it wants to be again.
    ink: u32,
    painted: usize,
    delay: Option<Duration>,
}

impl App {
    fn new() -> Self {
        Self {
            windows: vec![Window(1)],
            leaves: true,
            shelf: Some(Shelf),
            ink: 0x336699,
            ..Self::default()
        }
    }

    /// What was told since the last time.
    fn news(&mut self) -> Vec<Told> {
        std::mem::take(&mut self.told)
    }
}

impl Render for App {
    type Action = Id;

    fn windows(&self, windows: &mut Windows<Id>) {
        for id in &self.windows {
            windows.show(*id, || WindowOptions::new("Free").size(120., 80.));
        }
    }

    fn in_window(&mut self, window: Option<Id>) {
        self.at = window;
    }

    fn render(&mut self, s: &mut Scene<Id>, bounds: Rect) -> Option<Duration> {
        s.quad(bounds, 0., 0x101010);
        s.control(Rect::new(0., 0., 20., 20.), Id::Tab);
        if let Some(shelf) = self.shelf {
            s.on_carry(SHELF, shelf);
        }
        if self.veiled {
            s.modal(|s| s.hit(bounds, Id::Tab));
        }
        if self.palette {
            s.satellite(
                Id::Palette,
                Rect::new(bounds.w, 0., 40., 40.),
                [0., 0., 0., 0.],
            );
        }
        None
    }

    fn render_satellite(&mut self, _: Id, s: &mut Scene<Id>, at: Rect) -> Option<Duration> {
        s.quad(at, 0., 0x404040);
        s.control(Rect::new(at.x, at.y, 20., 20.), Id::Tab);
        s.on_carry(at, Id::Other);
        None
    }

    fn event(&mut self, target: Id, event: Event) -> bool {
        match event {
            Event::Drag(Drag { phase, point, .. }) if target == Id::Tab => {
                self.told.push(Told::Drag(self.at, phase));
                if self.leaves && phase == DragPhase::Move && point.0 < 0. {
                    let mut carry = Carry::new((30., 20.), (4., 6.));
                    carry.contents.clone_from(&self.contents);
                    self.carry = Some(carry);
                }
                true
            }
            Event::Carry { phase, point } => {
                self.told.push(Told::Carry(self.at, target, phase, point));
                !self.refuses
            }
            _ => false,
        }
    }

    fn take_carry(&mut self) -> Option<Carry> {
        self.carry.take()
    }

    fn render_carried(&mut self, s: &mut Scene<Id>, bounds: Rect) -> Option<Duration> {
        self.painted += 1;
        assert_eq!(bounds, Rect::new(0., 0., 30., 20.));
        s.window_outline(6.);
        s.quad(bounds, 0., self.ink);
        self.delay
    }

    fn carry_ended(&mut self, end: CarryEnd) -> bool {
        self.told.push(Told::Ended(end));
        true
    }
}

/// The application on a desktop that opens free windows and lets things be carried between them.
fn host(app: App) -> Headless<App> {
    let mut host = Headless::new(app, 200, 100);
    let mut state = WindowState::new((200., 100.), 1.);
    (state.windows, state.carry, state.satellites) = (true, true, true);
    host.window(state);
    for id in host.app().windows.clone() {
        host.frame();
        assert!(host.turn_to(Some(id)));
        host.window(state);
    }
    host.turn_to(None);
    host.frame();
    host
}

/// The tab of the window at hand, dragged out at its left side: from here on it is carried.
fn taken(app: App) -> Headless<App> {
    let mut host = host(app);
    host.press(MOUSE, TAB.0, TAB.1);
    host.move_to(MOUSE, 40., 10.);
    host.move_to(MOUSE, -5., 10.);
    assert!(host.carried().is_some());
    host.app_mut().news();
    host
}

#[test]
fn the_place_under_it_is_told_in_whichever_window_and_the_end_is_told_once() {
    let mut host = host(App::new());
    host.press(MOUSE, TAB.0, TAB.1);
    host.move_to(MOUSE, 40., 10.);
    host.move_to(MOUSE, -5., 10.);
    let free = Some(Window(1));
    host.turn_to(free);
    host.move_to(MOUSE, 20., 50.);
    host.move_to(MOUSE, ON_SHELF.0, ON_SHELF.1);
    host.move_to(MOUSE, 61., 50.);
    host.move_to(MOUSE, 20., 50.);
    host.move_to(MOUSE, ON_SHELF.0, ON_SHELF.1);
    host.release(MOUSE, ON_SHELF.0, ON_SHELF.1);
    let carry = |phase, x| Told::Carry(free, Shelf, phase, (x, 50.));
    assert_eq!(
        host.app_mut().news(),
        [
            Told::Drag(None, DragPhase::Start),
            Told::Drag(None, DragPhase::Move),
            Told::Drag(None, DragPhase::Move),
            // The element that had the gesture hears neither an end nor a cancellation.
            carry(CarryPhase::Over, 60.),
            carry(CarryPhase::Over, 61.),
            carry(CarryPhase::Leave, 61.),
            carry(CarryPhase::Over, 60.),
            // The place is asked once more as the person lets go.
            carry(CarryPhase::Over, 60.),
            carry(CarryPhase::Drop, 60.),
            Told::Ended(CarryEnd::Taken),
        ]
    );
    assert!(host.carried().is_none());
    // The pointer presses again.
    host.click(TAB.0, TAB.1);
    assert_eq!(
        host.app_mut().news(),
        [
            Told::Drag(free, DragPhase::Start),
            Told::Drag(free, DragPhase::End)
        ]
    );
}

#[test]
fn a_place_that_would_not_have_it_gets_nothing() {
    let mut app = App::new();
    app.refuses = true;
    let mut host = taken(app);
    host.release(MOUSE, ON_SHELF.0, ON_SHELF.1);
    assert_eq!(
        host.app_mut().news(),
        [
            Told::Carry(None, Shelf, CarryPhase::Over, ON_SHELF),
            Told::Carry(None, Shelf, CarryPhase::Leave, ON_SHELF),
            Told::Ended(CarryEnd::Left { position: None }),
        ]
    );
}

#[test]
fn every_way_it_ends_is_told_once_after_the_place_it_was_over() {
    let left = CarryEnd::Left {
        position: Some((900, 40)),
    };
    for end in [left, CarryEnd::Cancelled] {
        let mut host = taken(App::new());
        host.turn_to(Some(Window(1)));
        host.move_to(MOUSE, ON_SHELF.0, ON_SHELF.1);
        let finish = |host: &mut Headless<App>| match end {
            CarryEnd::Left { position } => host.let_go_outside(position),
            _ => host.cancel_carry(),
        };
        finish(&mut host);
        finish(&mut host);
        assert_eq!(
            host.app_mut().news(),
            [
                Told::Carry(Some(Window(1)), Shelf, CarryPhase::Over, ON_SHELF),
                Told::Carry(Some(Window(1)), Shelf, CarryPhase::Leave, ON_SHELF),
                Told::Ended(end),
            ]
        );
        assert!(host.needs_frame(), "the application asked for one");
    }
}

/// A path another program could find. One without a drive is none on Windows.
fn absolute(path: &str) -> String {
    format!("{}{path}", if cfg!(windows) { "C:" } else { "" })
}

/// A file, and the same as a text.
fn file_and_text() -> Vec<Content> {
    vec![
        Content::Files(vec![absolute("/tmp/a b.txt").into()]),
        Content::Text("a b.txt".into()),
    ]
}

#[test]
fn another_program_is_given_what_the_application_named_and_nothing_else() {
    // Unless the application says so nothing leaves it, and it is let go over nothing.
    let mut host = taken(App::new());
    host.turn_to(Some(Window(1)));
    host.move_to(MOUSE, ON_SHELF.0, ON_SHELF.1);
    assert_eq!(host.give(), []);
    let left = |end| {
        let shelf = |phase| Told::Carry(Some(Window(1)), Shelf, phase, ON_SHELF);
        [
            shelf(CarryPhase::Over),
            shelf(CarryPhase::Leave),
            Told::Ended(end),
        ]
    };
    let nowhere = CarryEnd::Left { position: None };
    assert_eq!(host.app_mut().news(), left(nowhere));

    let mut app = App::new();
    app.contents = file_and_text();
    let mut host = taken(app);
    host.turn_to(Some(Window(1)));
    host.move_to(MOUSE, ON_SHELF.0, ON_SHELF.1);
    assert_eq!(host.give(), file_and_text());
    assert_eq!(host.app_mut().news(), left(CarryEnd::Given));
    assert!(host.carried().is_none() && host.needs_frame());
    // It was given once, and is over.
    assert_eq!(host.give(), []);
    assert_eq!(host.app_mut().news(), []);
}

#[test]
fn the_applications_own_windows_are_never_given_it() {
    let mut app = App::new();
    app.contents = file_and_text();
    let mut host = taken(app);
    host.release(MOUSE, ON_SHELF.0, ON_SHELF.1);
    assert_eq!(
        host.app_mut().news(),
        [
            Told::Carry(None, Shelf, CarryPhase::Over, ON_SHELF),
            Told::Carry(None, Shelf, CarryPhase::Drop, ON_SHELF),
            Told::Ended(CarryEnd::Taken),
        ]
    );
    assert_eq!(host.give(), []);
}

#[test]
fn what_names_no_file_another_program_could_find_stays_here() {
    let files = |files: &[&str]| Content::Files(files.iter().map(Into::into).collect());
    let (there, broken) = (absolute("/tmp/a"), absolute("/tmp/b\0/etc/passwd"));
    let mut app = App::new();
    app.contents = vec![
        files(&["notes.txt", "", &there, &broken, "../up"]),
        files(&["only/here"]),
        Content::Text(String::new()),
        Content::Files(Vec::new()),
    ];
    let mut host = taken(app);
    assert_eq!(host.give(), [files(&[&there])]);
    assert_eq!(host.app_mut().news(), [Told::Ended(CarryEnd::Given)]);
}

#[test]
fn it_begins_only_under_a_pointer_that_is_down_and_where_the_desktop_can() {
    let over = [Told::Ended(CarryEnd::Cancelled)];
    let mut free = host(App::new());
    free.app_mut().carry = Some(Carry::new((30., 20.), (0., 0.)));
    free.move_to(MOUSE, 150., 50.);
    assert_eq!(free.app_mut().news(), over, "no pointer is down");
    assert!(free.carried().is_none());

    // One thing is carried at a time, and the first goes on.
    let mut busy = taken(App::new());
    busy.app_mut().carry = Some(Carry::new((30., 20.), (0., 0.)));
    busy.move_to(MOUSE, 20., 50.);
    assert_eq!(busy.app_mut().news(), over);
    assert!(busy.carried().is_some());

    let mut plain = Headless::new(App::new(), 200, 100);
    plain.window(WindowState::new((200., 100.), 1.));
    plain.frame();
    plain.press(MOUSE, TAB.0, TAB.1);
    plain.move_to(MOUSE, -5., 10.);
    assert!(plain.carried().is_none());
    // Its drag goes on: there is nothing to put back.
    plain.release(MOUSE, 30., 10.);
    assert_eq!(
        plain.app_mut().news(),
        [
            Told::Drag(None, DragPhase::Start),
            Told::Drag(None, DragPhase::Move),
            Told::Ended(CarryEnd::Cancelled),
            Told::Drag(None, DragPhase::End),
        ]
    );
}

#[test]
fn a_satellite_takes_it_and_gives_it_in_the_coordinates_of_its_window() {
    let mut app = App::new();
    app.palette = true;
    let mut host = taken(app);
    host.move_to(MOUSE, 210., 5.);
    host.release(MOUSE, 211., 5.);
    let carry = |phase, x| Told::Carry(None, Id::Other, phase, (x, 5.));
    assert_eq!(
        host.app_mut().news(),
        [
            carry(CarryPhase::Over, 210.),
            carry(CarryPhase::Over, 211.),
            carry(CarryPhase::Drop, 211.),
            Told::Ended(CarryEnd::Taken),
        ]
    );
    // Pressed on the satellite, and carried on from there.
    host.frame();
    host.press(MOUSE, 210., 5.);
    host.app_mut().carry = Some(Carry::new((30., 20.), (0., 0.)));
    host.move_to(MOUSE, 205., 5.);
    assert!(host.carried().is_some());
    host.move_to(MOUSE, ON_SHELF.0, ON_SHELF.1);
    let told = host.app_mut().news();
    assert!(
        told.iter()
            .all(|one| !matches!(one, Told::Drag(_, DragPhase::Cancel | DragPhase::End))),
        "{told:?}"
    );
    assert_eq!(
        told.last(),
        Some(&Told::Carry(None, Shelf, CarryPhase::Over, ON_SHELF))
    );
}

#[test]
fn a_frame_that_changes_the_place_under_a_resting_pointer_says_so() {
    let mut host = taken(App::new());
    host.move_to(MOUSE, ON_SHELF.0, ON_SHELF.1);
    host.app_mut().news();
    let carry = |id, phase| Told::Carry(None, id, phase, ON_SHELF);
    host.app_mut().shelf = Some(Id::Other);
    host.frame();
    assert_eq!(
        host.app_mut().news(),
        [
            carry(Shelf, CarryPhase::Leave),
            carry(Id::Other, CarryPhase::Over)
        ]
    );
    // What covers a place shields it from what is carried as from a press.
    host.app_mut().veiled = true;
    host.frame();
    assert_eq!(host.app_mut().news(), [carry(Id::Other, CarryPhase::Leave)]);
    host.release(MOUSE, ON_SHELF.0, ON_SHELF.1);
    assert_eq!(
        host.app_mut().news(),
        [Told::Ended(CarryEnd::Left { position: None })]
    );
}

#[test]
fn a_window_that_closes_under_it_or_behind_it_ends_nothing() {
    let mut app = App::new();
    app.windows.push(Window(2));
    let mut host = taken(app);
    let (first, second) = (Some(Window(1)), Some(Window(2)));
    host.turn_to(first);
    host.move_to(MOUSE, ON_SHELF.0, ON_SHELF.1);
    host.app_mut().news();
    // The one under the pointer: nothing more is said of it.
    host.app_mut().windows.remove(0);
    host.frame();
    assert_eq!(host.app_mut().news(), []);
    // The one it was taken from.
    host.turn_to(None);
    assert!(host.close());
    host.frame();
    assert!(host.carried().is_some());
    assert!(host.turn_to(second));
    host.release(MOUSE, ON_SHELF.0, ON_SHELF.1);
    assert_eq!(
        host.app_mut().news(),
        [
            Told::Carry(second, Shelf, CarryPhase::Over, ON_SHELF),
            Told::Carry(second, Shelf, CarryPhase::Drop, ON_SHELF),
            Told::Ended(CarryEnd::Taken),
        ]
    );
}

#[test]
fn the_picture_is_painted_as_it_begins_with_every_frame_and_at_its_own_deadline() {
    let mut app = App::new();
    app.delay = Some(Duration::from_millis(40));
    let mut host = taken(app);
    assert_eq!(host.app().painted, 1);
    let pixels = host.carried_pixels().unwrap().to_vec();
    assert_eq!(pixels.len(), 30 * 20);
    assert_eq!(pixels[0], 0, "cut to the outline it asked for");
    assert_eq!(pixels[10 * 30 + 15], 0xff336699);

    host.app_mut().ink = 0x884422;
    host.app_mut().delay = None;
    host.advance(Duration::from_millis(39));
    host.frame();
    assert!(host.app().painted >= 2, "with a frame of a window");
    assert_eq!(host.carried_pixels().unwrap()[10 * 30 + 15], 0xff884422);

    host.app_mut().delay = Some(Duration::from_millis(40));
    assert_eq!(host.frame(), Some(Duration::from_millis(40)));
    assert!(!host.needs_frame());
    host.advance(Duration::from_millis(40));
    assert!(host.needs_frame(), "its own deadline");
    host.cancel_carry();
    assert!(host.carried_pixels().is_none());
}
