//! Two applications of one person, in one process and through a real channel: what one lends, the other shows.
#![cfg(target_os = "linux")]
mod common;

use std::{
    io::{Read, Write},
    os::unix::net::UnixListener,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};
use xen::{
    Act, ButtonPhase, Changed, Cursor, Editor, Element, Event, Fill, Headless, HoverPhase,
    InputKind, KeyCode, KeyValue, Keystroke, Modifiers, NamedKey, Outlet, OutletFrame, OutletView,
    Outline, Picture, Pointer, PointerButton, Primitive, Rect, Redraw, Render, Role, Scene, Scroll,
    Shape, TouchPhase, WindowOptions, WindowState, Windows, clipboard,
};
use xen_lend::{
    Borrower, Ended, Friends, Id as Name, InMemory, Introduction, Lasts, Lender, Limits, LoanId,
    Meeting, News, Offer, Pairing, Patience, Question, Rights, Standing, Stranger, Topic, View,
    wire::{Reason, ToLender},
};

/// A directory of one test's own, that nobody else may enter.
struct Private(PathBuf);

impl Private {
    fn new() -> Self {
        use std::os::unix::fs::DirBuilderExt;
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("xen-lend-{}-{next}", std::process::id()));
        let mut directory = std::fs::DirBuilder::new();
        directory.mode(0o700).create(&path).unwrap();
        Self(path)
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn introduction(id: &str, name: &str) -> Introduction {
    Introduction {
        id: Name::new(id).unwrap(),
        name: xen_lend::Name::new(name).unwrap(),
    }
}

fn athena() -> Name {
    Name::new("dev.axxa.athena").unwrap()
}

/// Short enough for a test, and longer than a busy machine takes.
fn patience() -> Patience {
    let mut patience = Patience::default();
    patience.greeting = Duration::from_secs(5);
    patience.after_no = Duration::from_millis(300);
    patience
}

/// How long a no lasts where a test asks again meanwhile: longer than a busy machine takes to do so.
const NO: Duration = Duration::from_secs(3);

/// As [`patience`], with a no of [`NO`].
fn firm() -> Patience {
    let mut patience = patience();
    patience.after_no = NO;
    patience
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum There {
    Lent(LoanId),
    Moved(LoanId),
    Button,
    Rows,
    Canvas,
    Field,
}

/// What Athena lends: a button, rows that scroll, a canvas that takes every button, and a field.
#[derive(Default)]
struct Board {
    pressed: u32,
    field: Option<Editor>,
    /// Where it says the caret is, if that is not where it is.
    strays: Option<Rect>,
    heard: Vec<(There, Event)>,
    /// How many letters it has that are larger than the view, each of a size of its own.
    letters: usize,
    /// Drawings as large as the view.
    drawings: Vec<Shape>,
    icon: Option<Picture>,
}

const BUTTON: Rect = Rect::new(10., 10., 80., 30.);
const ROWS: Rect = Rect::new(10., 50., 80., 100.);
const CANVAS: Rect = Rect::new(100., 10., 90., 60.);
const FIELD: Rect = Rect::new(100., 80., 90., 20.);

impl Board {
    fn paint(&mut self, scene: &mut Scene<There>, bounds: Rect) {
        scene.quad(bounds, 0., 0x00ff_ffff);
        let ink = if scene.feedback.hovered == Some(There::Button) {
            0x00c0_2020
        } else {
            0x0020_2020 + 0x10 * self.pressed
        };
        scene.quad(BUTTON, 6., ink);
        scene.control(BUTTON, There::Button);
        scene.cursor(BUTTON, Cursor::Pointer);
        scene.quad(ROWS, 3., 0x0010_80c0);
        scene.on_scroll(ROWS, There::Rows);
        scene.quad(CANVAS, 0., 0x0080_c010);
        scene.on_buttons(CANVAS, There::Canvas);
        scene.on_hover(CANVAS, There::Canvas);
        scene.on_wheel(CANVAS, There::Canvas);
        scene.on_gesture(CANVAS, There::Canvas);
        if let Some(field) = &mut self.field {
            let written = field.text().chars().count() as f32;
            let caret = Rect::new(FIELD.x + 4. + 6. * written, FIELD.y + 3., 2., 14.);
            scene.quad(caret, 0., 0x0000_0000);
            field.set_caret(self.strays.unwrap_or(caret));
        }
        scene.control(FIELD, There::Field);
        for at in 0..self.letters {
            scene.label(0., 0., 400. + at as f32, false, 0, "a");
        }
        if let Some(icon) = &self.icon {
            icon.paint(scene, Rect::new(10., 160., 16., 16.));
        }
        for drawing in &self.drawings {
            scene.shape(bounds, drawing, 0x0080_80ff);
        }
    }
}

/// The application that lends.
struct Athena {
    lender: Lender,
    zoom: f32,
    /// What it calls the window of a loan. While it has no name for one, it names none.
    names: Option<fn(LoanId) -> There>,
    redraw: Option<Redraw>,
    news: Vec<News>,
    board: Board,
    /// The window at hand, and how often a lent one was composed.
    at: Option<There>,
    composed: usize,
    focused: bool,
    modifiers: Modifiers,
    keys: Vec<(String, bool)>,
    title: Option<String>,
}

impl Render for Athena {
    type Action = There;
    fn mounted(&mut self, redraw: Redraw) {
        self.redraw = Some(redraw.clone());
        self.lender.open(redraw).unwrap();
    }
    fn woken(&mut self) -> Changed<There> {
        let before = self.news.len();
        while let Some(news) = self.lender.news() {
            self.news.push(news);
        }
        if self.news.len() == before {
            Changed::Nothing
        } else {
            Changed::All
        }
    }
    fn windows(&self, windows: &mut Windows<There>) {
        if let Some(names) = self.names {
            self.lender.windows(windows, names);
        }
    }
    fn in_window(&mut self, window: Option<There>) {
        self.at = window;
    }
    fn ui_scale(&self, _: f32, _: f32) -> f32 {
        self.zoom
    }
    fn render(&mut self, scene: &mut Scene<There>, bounds: Rect) -> Option<Duration> {
        if self.at.is_some() {
            self.composed += 1;
            self.board.paint(scene, bounds);
        }
        None
    }
    fn event(&mut self, target: There, event: Event) -> bool {
        self.board.heard.push((target, event));
        match (target, event) {
            (There::Button, Event::Press) => self.board.pressed += 1,
            (There::Field, Event::Press) => {
                self.board.field = Some(Editor::new(InputKind::Text, ""));
            }
            (There::Canvas, Event::Hover { .. }) => return false,
            // None of them is carried anywhere: what goes down on them presses or scrolls.
            (_, Event::Drag(_)) => return false,
            _ => {}
        }
        true
    }
    fn editor(&mut self) -> Option<(There, &mut Editor)> {
        self.at?;
        Some((There::Field, self.board.field.as_mut()?))
    }
    fn key(&mut self, stroke: &Keystroke) -> bool {
        self.keys.push((format!("{:?}", stroke.key), true));
        if stroke.modifiers.control()
            && let KeyValue::Character(letter) = stroke.key
        {
            match letter {
                "c" => return clipboard::write("from athena"),
                "q" => {
                    self.title = Some("Board — 2 tasks".into());
                    return true;
                }
                _ => {}
            }
        }
        false
    }
    fn key_up(&mut self, stroke: &Keystroke) -> bool {
        self.keys.push((format!("{:?}", stroke.key), false));
        false
    }
    fn modifiers_changed(&mut self, modifiers: Modifiers) -> bool {
        self.modifiers = modifiers;
        false
    }
    fn focus_changed(&mut self, focused: bool) -> bool {
        self.focused = self.at.is_some() && focused;
        false
    }
    fn take_window_title(&mut self) -> Option<String> {
        self.at.and_then(|_| self.title.take())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Here {
    View,
    Own,
    Away,
    Beside,
    Apart,
}

/// Where Minerva shows the view: in its window, attached to that in a satellite, or in a window of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    Inside,
    Beside(Rect),
    Apart,
}

/// The application that borrows.
struct Minerva {
    borrower: Borrower,
    pairing: Option<Pairing>,
    view: Option<View>,
    at: At,
    /// The window at hand.
    window: Option<Here>,
    area: Rect,
    zoom: f32,
    /// How much larger the view is painted than it is, as while it opens.
    grown: f32,
    /// A window of its own that an outlet shows, to see what it paints there.
    away: Option<std::sync::Arc<std::sync::Mutex<usize>>>,
    composed: usize,
    own_presses: usize,
    own_keys: usize,
}

struct Beyond(std::sync::Arc<std::sync::Mutex<usize>>);

impl Outlet<Here> for Beyond {
    fn view(&mut self) -> Option<OutletView> {
        Some(OutletView {
            size: (300., 200.),
            scale: 1.,
        })
    }
    fn next(&mut self) -> Option<Act> {
        None
    }
    fn show(&mut self, frame: OutletFrame<'_, Here>) {
        *self.0.lock().unwrap() = frame.scene.primitives.len();
    }
}

impl Minerva {
    /// The view, if the window at hand is the one that has it.
    fn here(&mut self) -> Option<&mut View> {
        let has = (self.at == At::Apart).then_some(Here::Apart);
        self.view.as_mut().filter(|_| self.window == has)
    }
}

impl Render for Minerva {
    type Action = Here;
    fn mounted(&mut self, redraw: Redraw) {
        self.borrower.mounted(redraw);
    }
    fn woken(&mut self) -> Changed<Here> {
        let paired = self.pairing.as_mut().is_some_and(Pairing::woken);
        if paired || self.view.as_mut().is_some_and(View::woken) {
            Changed::All
        } else {
            Changed::Nothing
        }
    }
    fn windows(&self, windows: &mut Windows<Here>) {
        if let Some(seen) = &self.away {
            windows.through(Here::Away, |_| Box::new(Beyond(seen.clone())));
        }
        if self.at == At::Apart {
            windows.show(Here::Apart, || WindowOptions::default().size(300., 200.));
        }
    }
    fn in_window(&mut self, window: Option<Here>) {
        self.window = window;
    }
    fn ui_scale(&self, _: f32, _: f32) -> f32 {
        self.zoom
    }
    fn render(&mut self, scene: &mut Scene<Here>, bounds: Rect) -> Option<Duration> {
        self.composed += 1;
        scene.quad(bounds, 0., 0x0030_3030);
        scene.control(Rect::new(0., 0., 20., 20.), Here::Own);
        if let At::Beside(place) = self.at
            && self.window.is_none()
        {
            scene.satellite(Here::Beside, place, 0.);
            return None;
        }
        let (area, grown) = (self.area, self.grown);
        if let Some(view) = self.here() {
            if grown == 1. {
                view.paint(scene, area, Here::View);
            } else {
                let from = (area.x, area.y);
                scene.scale_about(from, grown, |scene| view.paint(scene, area, Here::View));
            }
        }
        None
    }
    fn render_satellite(
        &mut self,
        id: Here,
        scene: &mut Scene<Here>,
        bounds: Rect,
    ) -> Option<Duration> {
        assert_eq!(id, Here::Beside);
        if let Some(view) = &mut self.view {
            view.paint(scene, bounds, Here::View);
        }
        None
    }
    fn event(&mut self, target: Here, event: Event) -> bool {
        match (target, &mut self.view) {
            (Here::View, Some(view)) => view.event(&event),
            (Here::Own, _) => {
                self.own_presses += usize::from(event == Event::Press);
                event == Event::Press
            }
            _ => false,
        }
    }
    fn observe_press(&mut self, _: Pointer, point: (f32, f32), _: Duration) -> bool {
        if let Some(view) = self.here() {
            view.observe_press(point);
        }
        false
    }
    fn editor(&mut self) -> Option<(Here, &mut Editor)> {
        Some((Here::View, self.here()?.editor()?))
    }
    fn key(&mut self, stroke: &Keystroke) -> bool {
        if self.here().is_some_and(|view| view.key(stroke)) {
            return true;
        }
        self.own_keys += 1;
        false
    }
    fn key_up(&mut self, stroke: &Keystroke) -> bool {
        self.here().is_some_and(|view| view.key_up(stroke))
    }
    fn modifiers_changed(&mut self, modifiers: Modifiers) -> bool {
        if let Some(view) = self.here() {
            view.modifiers_changed(modifiers);
        }
        false
    }
    fn focus_changed(&mut self, focused: bool) -> bool {
        if let Some(view) = self.here() {
            view.focus_changed(focused);
        }
        false
    }
}

struct Both {
    athena: Headless<Athena>,
    minerva: Headless<Minerva>,
    place: Private,
}

fn lends(place: &Path, friends: Friends, patience: Patience) -> Athena {
    Athena {
        lender: Lender::new(friends)
            .offer(Offer::new("board").about_a_folder().about_a_text())
            .offer(Offer::new("shell").about_a_folder().runs_commands())
            .patience(patience)
            .at(place),
        zoom: 1.,
        names: Some(There::Lent),
        redraw: None,
        news: Vec::new(),
        board: Board::default(),
        at: None,
        composed: 0,
        focused: false,
        modifiers: Modifiers::default(),
        keys: Vec::new(),
        title: None,
    }
}

fn borrows(place: &Path, friends: Friends, patience: Patience) -> Minerva {
    Minerva {
        borrower: Borrower::new(friends).patience(patience).at(place),
        pairing: None,
        view: None,
        at: At::Inside,
        window: None,
        area: Rect::new(50., 40., 200., 160.),
        zoom: 1.,
        grown: 1.,
        away: None,
        composed: 0,
        own_presses: 0,
        own_keys: 0,
    }
}

fn friends(id: &str, name: &str) -> Friends {
    Friends::open(introduction(id, name), InMemory::default()).unwrap()
}

impl Both {
    /// Two that never met.
    fn strangers(patience: Patience) -> Self {
        Self::allowing(patience, Limits::default(), Limits::default())
    }

    /// The same, where Athena and Minerva allow each other this.
    fn allowing(patience: Patience, here: Limits, there: Limits) -> Self {
        let place = Private::new();
        let athena = friends("dev.axxa.athena", "Athena");
        let minerva = friends("dev.axxa.minerva", "Minerva");
        let mut athena = lends(&place.0, athena, patience.clone());
        athena.lender = athena.lender.limits(here);
        let mut minerva = borrows(&place.0, minerva, patience);
        minerva.borrower = minerva.borrower.limits(there);
        let athena = Headless::new(athena, 400, 300);
        let minerva = Headless::new(minerva, 400, 300);
        let mut both = Self {
            athena,
            minerva,
            place,
        };
        both.turn();
        both.minerva.focus(true);
        both
    }

    /// Two that are paired, as a person pairs them.
    fn paired(patience: Patience) -> Self {
        let mut both = Self::strangers(patience);
        both.pair();
        both
    }

    fn pair(&mut self) {
        let both = self;
        both.athena.app_mut().lender.pair(Duration::from_secs(60));
        both.call_to_pair();
        let (here, there) = both.meet();
        assert_eq!(here.digits, there.digits);
        both.minerva.app_mut().pairing.as_mut().unwrap().agree(true);
        both.athena.app_mut().lender.agree(there.digits, true);
        both.until(|_, minerva| {
            matches!(
                minerva.pairing.as_ref().unwrap().meeting(),
                Meeting::Paired(_)
            )
        });
        both.until(|athena, _| matches!(athena.news.last(), Some(News::Paired(_))));
        both.athena.app_mut().news.clear();
    }

    fn call_to_pair(&mut self) {
        let minerva = self.minerva.app_mut();
        let pairing = minerva.borrower.pair(&athena(), Duration::from_secs(5));
        minerva.pairing = Some(pairing);
    }

    /// Waits until both have digits to show: what Minerva is told, and what Athena is.
    #[track_caller]
    fn meet(&mut self) -> (Stranger, Stranger) {
        let here = self.wait(|_, minerva| match minerva.pairing.as_ref()?.meeting() {
            Meeting::Meets(stranger) => Some(stranger),
            _ => None,
        });
        let there = self.wait(|athena, _| match athena.news.last() {
            Some(News::Meets(stranger)) => Some(stranger.clone()),
            _ => None,
        });
        (here, there)
    }

    /// Another application that wants to be paired with Athena, and calls.
    fn stranger(&self, id: &str, name: &str) -> (Borrower, Pairing) {
        let borrower = Borrower::new(friends(id, name))
            .patience(patience())
            .at(&self.place.0);
        let pairing = borrower.pair(&athena(), Duration::from_secs(5));
        (borrower, pairing)
    }

    /// Waits until Athena shows somebody.
    #[track_caller]
    fn shown(&mut self) -> Stranger {
        self.wait(|athena, _| match athena.news.last() {
            Some(News::Meets(stranger)) => Some(stranger.clone()),
            _ => None,
        })
    }

    /// Gives each application the turn it wants.
    fn turn(&mut self) {
        if self.athena.needs_frame() {
            self.athena.frame();
        }
        if self.minerva.needs_frame() {
            self.minerva.frame();
        }
    }

    #[track_caller]
    fn wait<R>(&mut self, mut found: impl FnMut(&Athena, &Minerva) -> Option<R>) -> R {
        let late = Instant::now() + Duration::from_secs(10);
        loop {
            self.turn();
            if let Some(found) = found(self.athena.app(), self.minerva.app()) {
                return found;
            }
            assert!(
                Instant::now() < late,
                "it never came: {:?}, {:?}",
                self.athena.app().news,
                self.minerva.app().view
            );
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    #[track_caller]
    fn until(&mut self, mut it_is: impl FnMut(&Athena, &Minerva) -> bool) {
        self.wait(|athena, minerva| it_is(athena, minerva).then_some(()));
    }

    /// Goes on until nothing is under way any more.
    fn settle(&mut self) {
        let mut quiet = Instant::now();
        while quiet.elapsed() < Duration::from_millis(30) {
            if self.athena.needs_frame() || self.minerva.needs_frame() {
                quiet = Instant::now();
            }
            self.turn();
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    fn ask(&mut self, view: &str, about: Topic) {
        let minerva = self.minerva.app_mut();
        minerva.view = Some(minerva.borrower.ask(&athena(), view, about));
        self.minerva.frame();
    }

    /// Waits until the person is asked. What ended before may be told after the question.
    #[track_caller]
    fn question(&mut self) -> Question {
        self.wait(|athena, _| {
            let ends = |news: &&News| matches!(news, News::Withdrawn(_) | News::Ended(..));
            match athena.news.iter().rev().find(|news| !ends(news)) {
                Some(News::Asks(question)) => Some(question.clone()),
                _ => None,
            }
        })
    }

    fn standing(&self) -> Standing {
        self.minerva.app().view.as_ref().unwrap().standing().clone()
    }

    #[track_caller]
    fn ended(&mut self) -> Ended {
        self.wait(|_, minerva| match minerva.view.as_ref()?.standing() {
            Standing::Ended(why) => Some(why.clone()),
            _ => None,
        })
    }

    /// Asks for the board, and the person lets it be used.
    fn lent(rights: Rights) -> Self {
        let mut both = Self::paired(patience());
        both.ask("board", Topic::Nothing);
        both.agree(rights, Lasts::Once);
        both
    }

    #[track_caller]
    fn agree(&mut self, rights: Rights, lasts: Lasts) {
        let question = self.question();
        let lender = &mut self.athena.app_mut().lender;
        lender.lend(question.loan, rights, lasts).unwrap();
        self.shows();
    }

    /// Waits until the view is there.
    #[track_caller]
    fn shows(&mut self) {
        self.until(|athena, minerva| {
            athena.composed > 0 && minerva.view.as_ref().unwrap().standing() == &Standing::Shows
        });
        self.settle();
    }

    fn loan(&self) -> LoanId {
        self.athena.app().lender.loans()[0].id
    }

    /// What Minerva shows in the view's place, row by row.
    fn seen(&mut self) -> Vec<u32> {
        let area = self.minerva.app().area;
        self.minerva.frame();
        let pixels = self.minerva.pixels();
        let (x, y) = (area.x as usize, area.y as usize);
        (y..y + area.h as usize)
            .flat_map(|row| {
                let row = &pixels[row * 400 + x..];
                row[..area.w as usize].iter().copied()
            })
            .collect()
    }
}

fn at_home(pressed: u32) -> Vec<u32> {
    home((200, 160), pressed)
}

/// The board at home, in a window of its own.
fn home((width, height): (u32, u32), pressed: u32) -> Vec<u32> {
    struct Home(Board);
    impl Render for Home {
        type Action = There;
        fn render(&mut self, scene: &mut Scene<There>, bounds: Rect) -> Option<Duration> {
            self.0.paint(scene, bounds);
            None
        }
    }
    let board = Board {
        pressed,
        ..Board::default()
    };
    let mut home = Headless::new(Home(board), width, height);
    home.frame();
    home.pixels().to_vec()
}

fn control(letter: &str) -> Keystroke<'_> {
    Keystroke::new(KeyValue::Character(letter)).modifiers(Modifiers::CONTROL)
}

#[test]
fn a_person_pairs_two_applications_and_one_shows_a_view_of_the_other() {
    let mut both = Both::paired(patience());
    let known = both.minerva.app().borrower.friends().all();
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].name.as_str(), "Athena");
    assert_eq!(known[0].program, Some(std::env::current_exe().unwrap()));
    let folder = PathBuf::from("/home/somebody/Pictures");
    both.ask("board", Topic::Folder(folder.clone()));
    let question = both.question();
    assert_eq!(question.friend.name.as_str(), "Minerva");
    assert_eq!(
        (question.moved.clone(), question.may),
        (None, Rights::default())
    );
    assert_eq!(
        (question.view.as_str(), question.about.clone()),
        ("board", Topic::Folder(folder))
    );
    assert!(!question.runs_commands);
    both.until(|_, minerva| minerva.view.as_ref().unwrap().standing() == &Standing::Asks);
    // Nothing is composed for one that only asks, and it sees nothing.
    assert_eq!(both.athena.app().composed, 0);
    assert!(both.athena.app().lender.loans().is_empty());
    let nothing = both.seen();
    assert!(nothing.iter().all(|pixel| *pixel == nothing[0]));
    both.agree(Rights::ACT, Lasts::Once);
    assert_eq!(
        both.minerva.app().view.as_ref().unwrap().rights(),
        Rights::ACT
    );
    assert!(both.seen() == at_home(0), "it looks as it does at home");
    // Tools read whose it is.
    let group = both.minerva.find(Role::Group, "Athena").unwrap();
    assert_eq!(group.target, Some(Here::View));
    // Giving it back closes the window at home.
    assert_eq!(both.athena.windows().len(), 1);
    both.minerva.app_mut().view = None;
    both.until(|athena, _| matches!(athena.news.last(), Some(News::Ended(_, Reason::Done))));
    both.settle();
    assert!(both.athena.windows().is_empty());
}

#[test]
fn what_is_done_there_happens_at_home() {
    let mut both = Both::lent(Rights::ACT);
    // A pointer over the button looks as it does at home, and is told as the lender would.
    both.minerva.move_to(Pointer::Mouse, 50. + 20., 40. + 20.);
    both.settle();
    let view = both.athena.app().at;
    assert_eq!(view, None, "the window of the run is at hand again");
    assert_eq!(
        both.minerva.scene().cursor_at(70., 60.),
        Some(Cursor::Pointer)
    );
    both.minerva.click(50. + 20., 40. + 20.);
    both.until(|athena, _| athena.board.pressed == 1);
    both.settle();
    both.minerva.leave(Pointer::Mouse, 300., 5.);
    both.settle();
    assert!(both.seen() == at_home(1), "the press is seen in both");
    // A press on something else of Minerva's stays there.
    both.minerva.click(5., 5.);
    both.settle();
    assert_eq!(both.minerva.app().own_presses, 1);
    assert_eq!(both.athena.app().board.pressed, 1);
}

#[test]
fn a_canvas_there_is_given_every_button_where_it_was_pressed() {
    let mut both = Both::lent(Rights::ACT);
    both.athena.app_mut().board.heard.clear();
    let at = (50. + 120., 40. + 30.);
    let button = PointerButton::Middle;
    assert!(both.minerva.button(button, true, at.0, at.1));
    // It is held, and leaves the view.
    both.minerva.move_to(Pointer::Mouse, 390., 290.);
    both.minerva.button(button, false, 390., 290.);
    both.until(|athena, _| {
        let last = athena.board.heard.iter().rev();
        let mut buttons = last.filter_map(|(_, event)| match event {
            Event::Button(button) => Some(button.phase),
            _ => None,
        });
        buttons.next() == Some(ButtonPhase::Up)
    });
    let heard: Vec<_> = both.athena.app().board.heard.clone();
    let buttons: Vec<_> = heard
        .iter()
        .filter_map(|(target, event)| match event {
            Event::Button(input) => {
                assert_eq!((*target, input.button), (There::Canvas, button));
                Some((input.phase, input.point))
            }
            _ => None,
        })
        .collect();
    assert_eq!(buttons.first(), Some(&(ButtonPhase::Down, (120., 30.))));
    assert_eq!(buttons.last(), Some(&(ButtonPhase::Up, (340., 250.))));
    // The pointer that is outside by now is over nothing there.
    both.settle();
    let mut hovers = both.athena.app().board.heard.iter().rev();
    let last = hovers.find_map(|(_, event)| match event {
        Event::Hover { phase, .. } => Some(*phase),
        _ => None,
    });
    assert!(matches!(last, None | Some(HoverPhase::Leave)), "{last:?}");
}

/// One loan, and the person who has the view puts it where it is wanted.
#[test]
fn a_view_is_shown_in_the_window_beside_it_or_in_one_of_its_own_and_nobody_is_asked_again() {
    let written = |athena: &Athena| athena.board.field.as_ref().unwrap().text().to_owned();
    let opaque =
        |pixels: &[u32]| -> Vec<u32> { pixels.iter().map(|one| one | 0xff << 24).collect() };
    let mut both = Both::lent(Rights::ACT);
    let mut state = WindowState::new((400., 300.), 1.);
    (state.satellites, state.windows, state.focused) = (true, true, true);
    both.minerva.window(state);
    let loan = both.loan();

    // Attached to the right side of the window: the picture is the one that was there, before anything is sent for it.
    let place = Rect::new(400., 40., 200., 160.);
    both.minerva.app_mut().at = At::Beside(place);
    both.minerva.frame();
    let beside = |both: &mut Both| {
        both.minerva
            .satellite_pixels(Here::Beside)
            .unwrap()
            .to_vec()
    };
    assert!(beside(&mut both) == opaque(&at_home(0)));
    let window = both.minerva.pixels().to_vec();
    let own = |pixel: &u32| pixel & 0x00ff_ffff == 0x0030_3030;
    assert!(
        window.iter().all(own),
        "nothing of it is left in the window"
    );
    let group = both.minerva.find(Role::Group, "Athena").unwrap();
    assert_eq!((group.target, group.bounds), (Some(Here::View), place));

    // It is used there as anywhere: pressed, turned a wheel over, given every button, and typed in.
    both.minerva.move_to(Pointer::Mouse, 400. + 20., 40. + 20.);
    both.settle();
    let cursor = both.minerva.satellite(Here::Beside).unwrap();
    assert_eq!(cursor.cursor_at(420., 60.), Some(Cursor::Pointer));
    both.minerva.click(400. + 20., 40. + 20.);
    both.until(|athena, _| athena.board.pressed == 1);
    both.athena.app_mut().board.heard.clear();
    assert!(
        both.minerva
            .wheel_by(400. + 120., 40. + 30., (0., 3.), false)
    );
    let button = PointerButton::Middle;
    assert!(both.minerva.button(button, true, 400. + 120., 40. + 30.));
    both.minerva.button(button, false, 400. + 110., 40. + 25.);
    let heard = both.wait(|athena, _| {
        let heard = athena.board.heard.iter();
        let heard: Vec<_> = heard
            .filter_map(|(target, event)| match event {
                Event::Wheel { point, .. } => Some((*target, None, *point)),
                Event::Button(input) if input.phase != ButtonPhase::Move => {
                    Some((*target, Some(input.phase), input.point))
                }
                _ => None,
            })
            .collect();
        (heard.len() == 3).then_some(heard)
    });
    let canvas = |phase, at| (There::Canvas, phase, at);
    assert_eq!(
        heard,
        [
            canvas(None, (120., 30.)),
            canvas(Some(ButtonPhase::Down), (120., 30.)),
            canvas(Some(ButtonPhase::Up), (110., 25.)),
        ]
    );
    both.minerva.click(400. + 120., 40. + 90.);
    both.until(|athena, _| athena.board.field.is_some() && athena.focused);
    both.minerva.type_text("hi");
    both.until(|athena, _| written(athena) == "hi");
    // A press in the window itself takes the keyboard back.
    both.minerva.click(5., 5.);
    both.until(|athena, _| !athena.focused);
    assert_eq!(both.minerva.app().own_presses, 1);

    // It is composed for the size it has there.
    both.athena.app_mut().board.field = None;
    both.minerva.leave(Pointer::Mouse, 5., 5.);
    let place = Rect::new(400., 0., 240., 300.);
    both.minerva.app_mut().at = At::Beside(place);
    both.minerva.frame();
    both.settle();
    assert!(beside(&mut both) == opaque(&home((240, 300), 1)));

    // In a window of its own, and in the first one again.
    both.minerva.app_mut().at = At::Apart;
    both.minerva.frame();
    assert!(both.minerva.satellite(Here::Beside).is_none());
    assert!(both.minerva.turn_to(Some(Here::Apart)));
    both.minerva.focus(true);
    both.minerva.frame();
    both.settle();
    let apart = both.minerva.pixels().to_vec();
    let (rows, first) = (apart.chunks(300).skip(40).take(160), at_home(1));
    let area: Vec<u32> = rows.flat_map(|row| row[50..250].to_vec()).collect();
    assert!(area == first);
    both.minerva.click(50. + 20., 40. + 20.);
    both.until(|athena, _| athena.board.pressed == 2);
    both.minerva.leave(Pointer::Mouse, 299., 199.);
    both.minerva.app_mut().at = At::Inside;
    assert!(both.minerva.turn_to(None));
    both.minerva.frame();
    both.settle();
    assert!(both.seen() == at_home(2));
    assert_eq!(both.minerva.windows().len(), 0);

    let asked = |news: &&News| matches!(news, News::Asks(_));
    assert_eq!(both.athena.app().news.iter().filter(asked).count(), 1);
    assert_eq!(both.loan(), loan, "it is the same loan all the way");
}

#[test]
fn a_wheel_and_a_pinch_go_as_far_there_as_here() {
    let mut both = Both::lent(Rights::ACT);
    both.minerva.app_mut().zoom = 1.25;
    both.minerva.frame();
    both.settle();
    both.athena.app_mut().board.heard.clear();
    let at = (50. + 120. / 1.25, 40. + 30. / 1.25);
    both.minerva.move_to(Pointer::Mouse, at.0, at.1);
    assert!(both.minerva.wheel_by(at.0, at.1, (4., 8.), true));
    assert!(both.minerva.wheel_by(at.0, at.1, (0., 3.), false));
    let wheels = both.wait(|athena, _| {
        let heard = athena.board.heard.iter();
        let wheels: Vec<_> = heard
            .filter_map(|(target, event)| match event {
                Event::Wheel {
                    point,
                    delta,
                    precise,
                    ..
                } if *target == There::Canvas => Some((*point, *delta, *precise)),
                _ => None,
            })
            .collect();
        (wheels.len() == 2).then_some(wheels)
    });
    // It begins on a whole pixel, so a point can be half of one away.
    let near = |one: (f32, f32), other: (f32, f32)| {
        (one.0 - other.0).abs() <= 0.5 && (one.1 - other.1).abs() <= 0.5
    };
    assert!(near(wheels[0].0, (120., 30.)), "{wheels:?}");
    // The zoom is Minerva's: a pixel of the wheel is one on the screen in both.
    assert!(near(wheels[0].1, (5., 10.)) && wheels[0].2, "{wheels:?}");
    assert!(near(wheels[1].1, (0., 3.)) && !wheels[1].2, "{wheels:?}");
}

#[test]
fn a_finger_is_a_finger_there() {
    let mut both = Both::lent(Rights::ACT);
    both.athena.app_mut().board.heard.clear();
    // A tap presses.
    both.minerva.touch(7, TouchPhase::Start, 70., 60.);
    both.minerva.touch(7, TouchPhase::End, 70., 60.);
    both.until(|athena, _| athena.board.pressed == 1);
    // One that travels scrolls the rows.
    both.minerva.touch(8, TouchPhase::Start, 90., 160.);
    for step in 1..=6 {
        let y = 160. - 10. * step as f32;
        both.minerva.touch(8, TouchPhase::Move, 90., y);
        both.settle();
    }
    both.minerva.touch(8, TouchPhase::End, 90., 100.);
    both.until(|athena, _| {
        let mut heard = athena.board.heard.iter();
        heard.any(|(target, event)| *target == There::Rows && matches!(event, Event::Scroll(_)))
    });
}

#[test]
fn what_is_typed_there_is_written_at_home() {
    let mut both = Both::lent(Rights::ACT);
    // Without the keyboard it takes no key.
    both.minerva
        .key(Keystroke::new(KeyValue::Named(NamedKey::Enter)));
    assert_eq!(both.minerva.app().own_keys, 1);
    // A press gives it the keyboard, and the lender a field to write in.
    both.minerva.click(50. + 120., 40. + 90.);
    both.until(|athena, _| athena.board.field.is_some());
    both.settle();
    assert!(both.athena.app().focused);
    assert!(both.minerva.app().view.as_ref().unwrap().has_keyboard());
    both.minerva.type_text("h");
    both.minerva.key(
        Keystroke::new(KeyValue::Character("i"))
            .text("i")
            .code(KeyCode::KeyI),
    );
    both.minerva
        .key_up(Keystroke::new(KeyValue::Character("i")));
    let written = |athena: &Athena| athena.board.field.as_ref().unwrap().text().to_owned();
    both.until(|athena, _| written(athena) == "hi");
    // An input method is shown where the lender writes: the caret stands after two letters.
    let row = Rect::new(0., 0., 1., 14.);
    let editor = both.minerva.app_mut().editor().unwrap().1;
    assert_eq!(editor.reveal_y(row), 40. + 83.);
    // Every key is the lender's, with two exceptions: those the application keeps, and the one that leads out.
    both.minerva
        .key(Keystroke::new(KeyValue::Named(NamedKey::Tab)));
    both.until(|athena, _| athena.keys.iter().any(|(key, _)| key.contains("Tab")));
    let own = both.minerva.app().own_keys;
    let out = Keystroke::new(KeyValue::Named(NamedKey::Escape)).modifiers(Modifiers::SHIFT);
    both.minerva.key(out);
    assert!(!both.minerva.app().view.as_ref().unwrap().has_keyboard());
    both.until(|athena, _| !athena.focused);
    let escape = |(key, _): &(String, bool)| key.contains("Escape");
    assert!(!both.athena.app().keys.iter().any(escape));
    assert_eq!(both.minerva.app().own_keys, own, "it was for the view");
    both.minerva
        .key(Keystroke::new(KeyValue::Character("x")).text("x"));
    both.settle();
    assert_eq!(both.minerva.app().own_keys, own + 1);
    assert_eq!(written(both.athena.app()), "hi");
}

#[test]
fn an_input_method_is_shown_in_the_view_wherever_the_caret_is_said_to_be() {
    let mut both = Both::lent(Rights::ACT);
    both.minerva.click(50. + 120., 40. + 90.);
    both.until(|athena, _| athena.board.field.is_some());
    // The first is cut by the lower edge of the view, and nothing is seen of the others.
    for (y, seen) in [(155., 40. + 155.), (1e9, 0.), (-1e9, 0.)] {
        both.settle();
        both.athena.app_mut().board.strays = Some(Rect::new(1e9, y, 2., 14.));
        // It is composed again.
        both.minerva.type_text("a");
        both.settle();
        let editor = both.minerva.app_mut().editor().unwrap().1;
        assert_eq!(editor.reveal_y(Rect::new(0., 0., 1., 1.)), seen, "{y}");
    }
}

#[test]
fn the_keyboard_follows_presses_and_the_window() {
    let mut both = Both::lent(Rights::ACT);
    both.minerva.click(50. + 120., 40. + 90.);
    both.until(|athena, _| athena.focused);
    // The window of Minerva loses the keyboard, and gets it back.
    both.minerva.focus(false);
    both.until(|athena, _| !athena.focused);
    both.minerva.focus(true);
    both.until(|athena, _| athena.focused);
    both.minerva.click(5., 5.);
    both.until(|athena, _| !athena.focused);
    assert!(!both.minerva.app().view.as_ref().unwrap().has_keyboard());
}

#[test]
fn the_clipboard_is_reached_only_with_the_right_and_with_a_stroke() {
    let mut both = Both::lent(Rights::ACT);
    clipboard::write("a secret of the desktop");
    both.minerva.click(50. + 120., 40. + 90.);
    both.until(|athena, _| athena.board.field.is_some() && athena.focused);
    let written = |athena: &Athena| athena.board.field.as_ref().unwrap().text().to_owned();
    // It may use it and not paste.
    both.minerva.key(control("v"));
    both.minerva.type_text("a");
    both.until(|athena, _| written(athena) == "a");
    let loan = both.loan();
    let lender = &mut both.athena.app_mut().lender;
    lender.lend(loan, Rights::PASTE, Lasts::Once).unwrap();
    both.until(|_, minerva| minerva.view.as_ref().unwrap().rights().paste);
    both.minerva.key(control("v"));
    both.until(|athena, _| written(athena) == "aa secret of the desktop");
    // What is copied there is on the clipboard here, because a key asked for it.
    both.minerva.key(control("c"));
    both.until(|_, _| clipboard::read().as_deref() == Some("from athena"));
    // One that copies by itself reaches no clipboard: not its own desktop's, and not this one.
    clipboard::write("mine");
    both.minerva.key(control("q"));
    both.until(|_, minerva| minerva.view.as_ref().unwrap().title() == "Board — 2 tasks");
    both.settle();
    assert_eq!(clipboard::read().as_deref(), Some("mine"));
}

#[test]
fn a_view_that_may_only_be_seen_is_only_seen() {
    let mut both = Both::lent(Rights::SEE);
    assert!(both.seen() == at_home(0));
    both.athena.app_mut().board.heard.clear();
    both.minerva.click(50. + 20., 40. + 20.);
    both.minerva.move_to(Pointer::Mouse, 50. + 120., 40. + 30.);
    both.minerva.app_mut().view.as_mut().unwrap().focus(true);
    both.minerva.type_text("x");
    both.settle();
    assert_eq!(both.athena.app().board.pressed, 0);
    assert!(both.athena.app().board.heard.is_empty());
    assert!(both.athena.app().keys.is_empty() && !both.athena.app().focused);
    // The person lets it be used after all: what it wanted already is known at once.
    let loan = both.loan();
    let lender = &mut both.athena.app_mut().lender;
    lender.lend(loan, Rights::ACT, Lasts::Once).unwrap();
    both.until(|athena, _| athena.focused);
    both.minerva.click(50. + 20., 40. + 20.);
    both.until(|athena, _| athena.board.pressed == 1);
}

#[test]
fn a_no_is_a_no_for_a_while() {
    let mut both = Both::paired(firm());
    both.ask("board", Topic::Nothing);
    let question = both.question();
    both.athena.app_mut().lender.refuse(question.loan);
    assert_eq!(both.ended(), Ended::Refused);
    both.until(|athena, _| athena.news.last() == Some(&News::Withdrawn(question.loan)));
    // Asked again at once, nobody is bothered.
    both.athena.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::Refused);
    assert!(
        both.athena.app().news.is_empty(),
        "{:?}",
        both.athena.app().news
    );
    // After a while it is a question again.
    std::thread::sleep(NO);
    both.ask("board", Topic::Nothing);
    both.agree(Rights::SEE, Lasts::Once);
    assert!(both.seen() == at_home(0));
}

#[test]
fn a_question_that_is_dropped_asks_nobody_any_more() {
    let mut both = Both::paired(patience());
    both.ask("board", Topic::Nothing);
    let question = both.question();
    both.minerva.app_mut().view = None;
    both.until(|athena, _| athena.news.last() == Some(&News::Withdrawn(question.loan)));
    // An answer that comes too late is given to nobody.
    let lender = &mut both.athena.app_mut().lender;
    lender
        .lend(question.loan, Rights::PASTE, Lasts::Once)
        .unwrap();
    both.settle();
    assert!(both.athena.app().lender.loans().is_empty());
    assert!(both.athena.windows().is_empty());
}

#[test]
fn nobody_gets_what_is_not_offered() {
    let mut both = Both::paired(patience());
    for (view, about) in [
        ("vault", Topic::Nothing),
        ("board", Topic::Files(vec!["/etc/passwd".into()])),
        ("Board", Topic::Nothing),
        ("board", Topic::Folder("relative".into())),
    ] {
        both.ask(view, about.clone());
        assert_eq!(both.ended(), Ended::Unknown, "{view} {about:?}");
    }
    both.settle();
    assert!(
        both.athena.app().news.is_empty(),
        "{:?}",
        both.athena.app().news
    );
}

#[test]
fn one_that_is_not_paired_gets_nowhere() {
    let mut both = Both::strangers(patience());
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::NotPaired);
    // It says it is paired, and knows the key of the other. The other does not know it.
    let mut other = Both::paired(patience());
    let friend = other.athena.app().lender.friends().all()[0].key;
    other.athena.app().lender.friends().part(&friend).unwrap();
    other.ask("board", Topic::Nothing);
    assert_eq!(other.ended(), Ended::TurnedAway);
    other.settle();
    assert!(other.athena.app().news.is_empty());
}

#[test]
fn nobody_is_paired_unless_the_person_said_so_in_both() {
    // Nobody opened Athena for it.
    let mut both = Both::strangers(patience());
    let minerva = both.minerva.app_mut();
    minerva.pairing = Some(minerva.borrower.pair(&athena(), Duration::from_secs(2)));
    both.until(|_, minerva| {
        minerva.pairing.as_ref().unwrap().meeting() == Meeting::Unpaired(Ended::TurnedAway)
    });
    assert!(both.athena.app().news.is_empty());
    for (here, there) in [(true, false), (false, true), (false, false)] {
        both.athena.app_mut().lender.pair(Duration::from_secs(60));
        both.call_to_pair();
        let shown = both.meet().1.digits;
        both.athena.app_mut().lender.agree(shown, there);
        both.minerva.app_mut().pairing.as_mut().unwrap().agree(here);
        both.until(|_, minerva| {
            matches!(
                minerva.pairing.as_ref().unwrap().meeting(),
                Meeting::Unpaired(_)
            )
        });
        both.until(|athena, _| athena.news.last() == Some(&News::Unpaired));
        both.athena.app_mut().news.clear();
        assert!(both.athena.app().lender.friends().all().is_empty());
        assert!(both.minerva.app().borrower.friends().all().is_empty());
    }
}

#[test]
fn a_yes_is_for_the_digits_it_was_said_to() {
    let mut both = Both::strangers(patience());
    let lender = &mut both.athena.app_mut().lender;
    lender.pair(Duration::from_secs(60));
    // Somebody else is there first, and says yes at once.
    let (other, mut first) = both.stranger("dev.axxa.mallory", "Mallory");
    let before = both.shown();
    first.agree(true);
    both.until(|_, _| matches!(first.meeting(), Meeting::Meets(_)));
    // The person opens it again, for the one that is meant.
    let lender = &mut both.athena.app_mut().lender;
    lender.pair(Duration::from_secs(60));
    both.call_to_pair();
    both.until(|athena, _| {
        matches!(athena.news.last(), Some(News::Meets(one)) if one.digits != before.digits)
    });
    let (here, there) = both.meet();
    assert_eq!(here.digits, there.digits);
    // A yes to what was shown before is about nobody who is there now.
    let lender = &mut both.athena.app_mut().lender;
    lender.agree(before.digits, true);
    let minerva = both.minerva.app_mut().pairing.as_mut().unwrap();
    minerva.agree(true);
    both.settle();
    assert!(both.athena.app().lender.friends().all().is_empty());
    let lender = &mut both.athena.app_mut().lender;
    lender.agree(there.digits, true);
    both.until(|athena, _| matches!(athena.news.last(), Some(News::Paired(_))));
    let known = both.athena.app().lender.friends().all();
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].name.as_str(), "Minerva");
    both.until(|_, _| matches!(first.meeting(), Meeting::Unpaired(_)));
    assert!(other.friends().all().is_empty());
    // And nothing was said of it that could be taken for something about the other.
    assert!(!both.athena.app().news.contains(&News::Unpaired));
}

#[test]
fn a_pairing_that_was_closed_pairs_nobody() {
    let mut both = Both::strangers(patience());
    let lender = &mut both.athena.app_mut().lender;
    lender.pair(Duration::from_secs(60));
    both.call_to_pair();
    let (_, there) = both.meet();
    let lender = &mut both.athena.app_mut().lender;
    lender.agree(there.digits, true);
    both.settle();
    // The person thinks better of it, before the yes in the other.
    both.athena.app_mut().lender.stop_pairing();
    both.until(|athena, _| athena.news.last() == Some(&News::Unpaired));
    let minerva = both.minerva.app_mut().pairing.as_mut().unwrap();
    minerva.agree(true);
    both.settle();
    assert!(both.athena.app().lender.friends().all().is_empty());
    assert!(!both.athena.app().lender.is_pairing());
}

#[test]
fn whoever_has_a_friends_identity_takes_its_place_and_the_person_is_told() {
    let mut both = Both::lent(Rights::ACT);
    let before = both.athena.app().lender.friends().all()[0].clone();
    for yes in [false, true] {
        let lender = &mut both.athena.app_mut().lender;
        lender.pair(Duration::from_secs(60));
        let (_, mut pairing) = both.stranger("dev.axxa.minerva", "Minerva 2");
        let stranger = both.shown();
        assert_eq!(stranger.replaces.as_ref(), Some(&before));
        both.until(|_, _| matches!(pairing.meeting(), Meeting::Meets(_)));
        pairing.agree(true);
        let lender = &mut both.athena.app_mut().lender;
        lender.agree(stranger.digits, yes);
        both.until(|athena, _| {
            matches!(
                athena.news.last(),
                Some(News::Paired(_) | News::Unpaired | News::Ended(..))
            )
        });
        if !yes {
            assert_eq!(both.standing(), Standing::Shows);
            let known = both.athena.app().lender.friends().all();
            assert_eq!(known, std::slice::from_ref(&before));
        }
    }
    // What the one that was there had is over, and it is a stranger now.
    assert_eq!(both.ended(), Ended::Over(Reason::Withdrawn));
    let known = both.athena.app().lender.friends().all();
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].name.as_str(), "Minerva 2");
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::TurnedAway);
    // One with an identity of its own takes nobody's place.
    let lender = &mut both.athena.app_mut().lender;
    lender.pair(Duration::from_secs(60));
    let (_, _pairing) = both.stranger("dev.axxa.another", "Another");
    assert_eq!(both.shown().replaces, None);
}

#[test]
fn whoever_is_replaced_while_the_application_borrows_loses_what_it_was_lent() {
    let mut both = Both::lent(Rights::ACT);
    // The application that lends borrows too, with the same friends. There is another with the identity of the one that
    // has a view of it, and the person has the two paired from this side.
    let again = friends("dev.axxa.minerva", "Minerva 2");
    let identity = again.own().id;
    let again = lends(&both.place.0, again, patience());
    let mut again = Headless::new(again, 400, 300);
    again.frame();
    again.app_mut().lender.pair(Duration::from_secs(60));
    let known = both.athena.app().lender.friends().clone();
    let borrower = Borrower::new(known.clone())
        .patience(patience())
        .at(&both.place.0);
    let mut pairing = borrower.pair(&identity, Duration::from_secs(5));
    let digits = both.wait(|_, _| {
        if again.needs_frame() {
            again.frame();
        }
        match again.app().news.last() {
            Some(News::Meets(stranger)) => Some(stranger.digits),
            _ => None,
        }
    });
    both.until(|_, _| matches!(pairing.meeting(), Meeting::Meets(_)));
    assert_eq!(both.standing(), Standing::Shows);
    pairing.agree(true);
    again.app_mut().lender.agree(digits, true);
    assert_eq!(both.ended(), Ended::Over(Reason::Withdrawn));
    both.until(|athena, _| {
        let last = athena.news.last();
        matches!(last, Some(News::Ended(_, Reason::Withdrawn)))
    });
    let known = known.all();
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].name.as_str(), "Minerva 2");
}

#[test]
fn what_is_shown_here_ends_when_the_two_are_parted_here() {
    let mut both = Both::lent(Rights::ACT);
    both.minerva.click(50. + 120., 40. + 90.);
    both.until(|athena, _| athena.focused);
    let known = both.minerva.app().borrower.friends().clone();
    both.athena.app_mut().keys.clear();
    known.part(&known.all()[0].key).unwrap();
    // Not a letter more goes there.
    both.minerva.key(control("s"));
    assert_eq!(both.ended(), Ended::NotPaired);
    both.until(|athena, _| matches!(athena.news.last(), Some(News::Ended(..))));
    assert_eq!(both.athena.app().keys, []);
    assert!(both.athena.app().lender.loans().is_empty());
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::NotPaired);
}

#[test]
fn what_is_taken_back_is_gone_at_once() {
    let mut both = Both::lent(Rights::PASTE);
    both.minerva.click(50. + 120., 40. + 90.);
    both.until(|athena, _| athena.focused);
    let friend = both.athena.app().lender.loans()[0].friend.key;
    // A button is down there meanwhile.
    both.minerva
        .button(PointerButton::Middle, true, 50. + 120., 40. + 30.);
    both.athena
        .app_mut()
        .lender
        .take_back(&friend, "board")
        .unwrap();
    assert_eq!(both.ended(), Ended::Over(Reason::Withdrawn));
    both.settle();
    assert!(both.athena.windows().is_empty() && both.athena.app().lender.loans().is_empty());
    // Not a pixel of it is left, and nothing done where it was goes anywhere.
    let nothing = both.seen();
    assert!(nothing.iter().all(|pixel| *pixel == nothing[0]));
    both.athena.app_mut().board.heard.clear();
    let keys = both.athena.app().keys.len();
    both.minerva
        .button(PointerButton::Middle, false, 50. + 120., 40. + 30.);
    both.minerva.click(50. + 20., 40. + 20.);
    both.minerva.type_text("x");
    both.settle();
    assert!(both.athena.app().board.heard.is_empty());
    assert_eq!(both.athena.app().keys.len(), keys);
}

#[test]
fn no_right_at_all_is_the_end_of_it() {
    let mut both = Both::lent(Rights::PASTE);
    let loan = both.loan();
    let lender = &mut both.athena.app_mut().lender;
    lender.lend(loan, Rights::default(), Lasts::Once).unwrap();
    assert_eq!(both.ended(), Ended::Over(Reason::Withdrawn));
    both.settle();
    assert!(both.athena.windows().is_empty());
    // Of what was allowed for good, nothing is left either.
    both.athena.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::UntilTakenBack);
    let loan = both.loan();
    let lender = &mut both.athena.app_mut().lender;
    lender
        .lend(loan, Rights::default(), Lasts::UntilTakenBack)
        .unwrap();
    assert_eq!(both.ended(), Ended::Over(Reason::Withdrawn));
    assert_eq!(both.athena.app().lender.friends().all()[0].rights, []);
    both.athena.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    let question = both.question();
    assert_eq!(question.may, Rights::default());
    // To a question it is a no.
    let lender = &mut both.athena.app_mut().lender;
    lender
        .lend(question.loan, Rights::default(), Lasts::Once)
        .unwrap();
    assert_eq!(both.ended(), Ended::Refused);
}

/// Keeps nothing while it is told that there is no room.
#[derive(Clone, Default)]
struct Full(std::sync::Arc<std::sync::Mutex<(Option<Vec<u8>>, bool)>>);

impl xen_lend::Keeper for Full {
    fn load(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        Ok(self.0.lock().unwrap().0.clone())
    }
    fn keep(&mut self, what: &[u8]) -> std::io::Result<()> {
        let mut kept = self.0.lock().unwrap();
        if kept.1 {
            return Err(std::io::Error::other("no room"));
        }
        kept.0 = Some(what.to_vec());
        Ok(())
    }
}

#[test]
fn what_is_taken_back_is_not_allowed_again_by_what_was_kept() {
    let full = Full::default();
    let own = || introduction("dev.axxa.athena", "Athena");
    let open = || Friends::open(own(), full.clone()).unwrap();
    let mut both = Both::strangers(patience());
    both.athena.app_mut().lender.close();
    let athena = lends(&both.place.0, open(), patience());
    both.athena = Headless::new(athena, 400, 300);
    both.turn();
    both.pair();
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::UntilTakenBack);
    let friend = both.athena.app().lender.friends().all()[0].key;
    // There is no room to write it down. It ends all the same, and is a question from here on.
    full.0.lock().unwrap().1 = true;
    let lender = &mut both.athena.app_mut().lender;
    assert!(lender.take_back(&friend, "board").is_err());
    assert_eq!(both.ended(), Ended::Over(Reason::Withdrawn));
    both.athena.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    assert_eq!(both.question().may, Rights::default());
    // It is lent, and the application is told that the person will be asked again.
    let question = both.question();
    let lender = &mut both.athena.app_mut().lender;
    let kept = lender.lend(question.loan, Rights::PASTE, Lasts::UntilTakenBack);
    assert!(kept.is_err());
    both.shows();
    full.0.lock().unwrap().1 = false;
    let lender = &mut both.athena.app_mut().lender;
    lender
        .lend(question.loan, Rights::PASTE, Lasts::UntilTakenBack)
        .unwrap();
    both.minerva.app_mut().view = None;
    both.settle();
    // The application runs a second time, and there the person takes it back.
    let mut second = Lender::new(open());
    second.take_back(&friend, "board").unwrap();
    both.athena.app_mut().lender.close();
    let redraw = both.athena.app().redraw.clone().unwrap();
    both.athena.app_mut().lender.open(redraw).unwrap();
    both.athena.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    assert_eq!(both.question().may, Rights::default());
    second.friends().part(&friend).unwrap();
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::TurnedAway);
}

#[test]
fn an_application_of_another_day_is_none_that_turns_away() {
    let mut both = Both::paired(patience());
    both.athena.app_mut().lender.close();
    // It speaks the next version of the handshake, and says so to whoever knocks with this one.
    let door = both.place.0.join("xen-lend/dev.axxa.athena.door");
    let door = UnixListener::bind(door).unwrap();
    let stands = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut caller, _) = door.accept().unwrap();
            caller.read_exact(&mut [0; 10]).unwrap();
            caller.write_all(b"xen-lend\x02").unwrap();
        }
    });
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::Over(Reason::Version));
    // To be paired it knocks once, and not until it is let in.
    both.call_to_pair();
    let met = both.wait(|_, minerva| match minerva.pairing.as_ref()?.meeting() {
        Meeting::Unpaired(why) => Some(why),
        _ => None,
    });
    assert_eq!(met, Ended::Over(Reason::Version));
    stands.join().unwrap();
}

#[test]
fn a_lender_says_nothing_the_borrower_does_not_allow_and_the_loan_goes_on() {
    let few = Limits {
        name: 5,
        paste: 4,
        label: 3,
        ..Limits::default()
    };
    let mut both = Both::allowing(patience(), Limits::default(), few);
    both.pair();
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::Once);
    clipboard::write("mine");
    both.minerva.click(50. + 120., 40. + 90.);
    both.until(|athena, _| athena.board.field.is_some() && athena.focused);
    // It calls itself more than there is room for.
    both.minerva.key(control("q"));
    both.until(|_, minerva| minerva.view.as_ref().unwrap().title() == "Board");
    // Half of what was copied is something else: it does not cross at all.
    both.minerva.key(control("c"));
    both.minerva.type_text("b");
    both.until(|athena, _| athena.board.field.as_ref().unwrap().text() == "b");
    both.settle();
    assert_eq!(clipboard::read().as_deref(), Some("mine"));
    assert_eq!(both.standing(), Standing::Shows);
}

#[test]
fn a_borrower_says_nothing_the_lender_does_not_allow_and_the_loan_goes_on() {
    let few = Limits {
        text: 4,
        paste: 8,
        side: 190.,
        ..Limits::default()
    };
    let mut both = Both::allowing(patience(), few, Limits::default());
    both.pair();
    both.ask("board", Topic::Nothing);
    both.agree(Rights::PASTE, Lasts::Once);
    // The view is asked for before that is known. It is as wide as it may be, and the rest of its place is as it was.
    let seen = both.seen();
    let ground = 0x0030_3030;
    let row = &seen[150 * 200..151 * 200];
    assert!(row[..189].iter().all(|pixel| *pixel != ground));
    assert!(row[189..].iter().all(|pixel| *pixel == ground));
    clipboard::write("a secret of the desktop");
    both.minerva.click(50. + 120., 40. + 90.);
    both.until(|athena, _| athena.board.field.is_some() && athena.focused);
    let written = |athena: &Athena| athena.board.field.as_ref().unwrap().text().to_owned();
    // What is pasted or typed is something else if it is cut: what is too long does not cross at all.
    both.minerva.key(control("v"));
    for text in ["more", "a word that is longer"] {
        both.minerva
            .key(Keystroke::new(KeyValue::Character(text)).text(text));
    }
    both.minerva.type_text("b");
    both.until(|athena, _| written(athena) == "moreb");
    clipboard::write("a secret");
    both.minerva.key(control("v"));
    both.until(|athena, _| written(athena) == "moreba secret");
    // A button that is let go of further away than anything may lie is let go of all the same.
    let button = PointerButton::Middle;
    both.minerva.button(button, true, 50. + 120., 40. + 30.);
    both.minerva.button(button, false, 390., 290.);
    let end = both.wait(|athena, _| {
        let mut heard = athena.board.heard.iter();
        heard.find_map(|(_, event)| match event {
            Event::Button(input) if input.phase == ButtonPhase::Up => Some(input.point),
            _ => None,
        })
    });
    assert_eq!(end, (190., 190.));
    assert_eq!(both.standing(), Standing::Shows);
}

/// Everything a person does with a view, where Athena and Minerva allow each other this. Returns how it stands then.
fn is_used(here: Limits, there: Limits) -> Standing {
    let mut both = Both::allowing(patience(), here, there);
    both.pair();
    both.ask("board", Topic::Text("a word".into()));
    let over = |standing: &Standing| matches!(standing, Standing::Ended(_));
    let stands = |minerva: &Minerva| minerva.view.as_ref().unwrap().standing().clone();
    both.until(|athena, minerva| {
        matches!(athena.news.last(), Some(News::Asks(_))) || over(&stands(minerva))
    });
    if let Some(News::Asks(question)) = both.athena.app().news.last() {
        let loan = question.loan;
        let lender = &mut both.athena.app_mut().lender;
        lender.lend(loan, Rights::PASTE, Lasts::Once).unwrap();
    }
    both.until(|_, minerva| stands(minerva) == Standing::Shows || over(&stands(minerva)));
    both.settle();
    clipboard::write("something else");
    for (x, y) in [(20., 20.), (150., 30.), (120., 90.)] {
        both.minerva.click(50. + x, 40. + y);
    }
    both.minerva.wheel(50. + 20., 40. + 90., Scroll::Lines(3.));
    both.minerva.type_text("a word and");
    for letter in ["v", "c", "q"] {
        both.minerva.key(control(letter));
    }
    for grown in [2., 1.25, 1.] {
        both.minerva.app_mut().grown = grown;
        both.minerva.frame();
        both.turn();
    }
    both.settle();
    let standing = both.standing();
    // Whoever lends knows as well whether it is over.
    let loans = both.athena.app().lender.loans().len();
    assert_eq!(loans, usize::from(!over(&standing)), "{standing:?}");
    standing
}

#[test]
fn whatever_a_limit_is_a_view_is_shown_or_both_are_told_why_not() {
    let set_to = |number: u8, most: u64| {
        let hello = common::hello([number].into_iter(), most);
        match ToLender::read(&hello, &Limits::default()) {
            Ok(ToLender::Hello { limits, .. }) => limits,
            other => panic!("{other:?}"),
        }
    };
    // Without these there is no question and no picture: a message, the name of the view, the text it is about, pieces
    // and the time they take. Whatever else is not allowed is left out or not said, and ends nothing.
    let needed = [1, 3, 7, 9, 25];
    let goes_through = |number: u8| {
        for most in [0, 1, u64::MAX] {
            let (usual, odd) = (Limits::default(), set_to(number, most));
            for (here, there) in [(&odd, &usual), (&usual, &odd)] {
                let standing = is_used(here.clone(), there.clone());
                let own = here == &usual;
                let may_end = most < 2 && needed.contains(&number);
                let fine = match standing {
                    Standing::Shows => true,
                    // Both have a word for it: nobody takes the other for one that is broken.
                    Standing::Ended(Ended::Over(Reason::TooMuch)) => may_end,
                    // Whoever does not allow itself to ask did not.
                    Standing::Ended(Ended::Unknown) => may_end && own,
                    _ => false,
                };
                let whose = if own { "there" } else { "here" };
                assert!(fine, "limit {number} is {most} {whose}: {standing:?}");
            }
        }
    };
    std::thread::scope(|scope| {
        common::LIMITS.for_each(|number| drop(scope.spawn(move || goes_through(number))));
    });
}

#[test]
fn a_view_that_goes_from_screen_to_screen_is_shown_on_each() {
    let mut both = Both::lent(Rights::SEE);
    let before = both.athena.app().composed;
    for at in 0..600 {
        // Every frame is on another one. The lender has a turn now and then, and what it composed is on its way while
        // the view is somewhere else already.
        both.minerva.app_mut().grown = [1., 2., 1.25, 2., 1., 1.5, 1.75][at % 7];
        both.minerva.frame();
        if at % 5 < 2 {
            both.turn();
        }
        std::thread::sleep(Duration::from_micros(at as u64 % 4 * 100));
    }
    let composed = both.athena.app().composed - before;
    assert!(composed > 20, "only {composed} pictures were made");
    both.minerva.app_mut().grown = 1.;
    both.minerva.frame();
    both.settle();
    assert_eq!(both.standing(), Standing::Shows);
    assert!(both.seen() == at_home(0));
}

#[test]
fn a_picture_is_not_drawn_where_it_would_take_more_than_it_may() {
    let mut both = Both::lent(Rights::SEE);
    both.athena.app_mut().board.letters = 100;
    both.minerva.app_mut().grown = 0.25;
    both.minerva.frame();
    both.settle();
    let letters = |both: &Both| {
        let all = both.minerva.scene().primitives.iter();
        all.filter(|one| matches!(one, Primitive::Text { .. }))
            .count()
    };
    assert_eq!(letters(&both), 100);
    // The view grows, and the lender is silent. Each letter would have a mask sixteen times as large.
    both.minerva.app_mut().grown = 1.;
    for _ in 0..3 {
        both.minerva.frame();
        assert_eq!(letters(&both), 0);
    }
    assert_eq!(both.standing(), Standing::Shows);
    // It answers with as many as there is room for then.
    both.settle();
    let fits = letters(&both);
    assert!((1..100).contains(&fits), "{fits} letters");
}

#[test]
fn what_nobody_saw_is_not_pressed() {
    let mut both = Both::lent(Rights::ACT);
    both.athena.app_mut().board.letters = 100;
    both.minerva.app_mut().grown = 0.25;
    both.minerva.frame();
    both.settle();
    let has = |both: &Both| both.minerva.app().view.as_ref().unwrap().has_picture();
    assert!(has(&both));
    both.minerva.app_mut().grown = 1.;
    both.minerva.frame();
    // The application is told that there is nothing to see, and that it may say so.
    assert!(!has(&both));
    let next = both.minerva.scene().next_frame();
    assert!(next.is_some_and(|delay| delay.is_zero()), "{next:?}");
    // A press where the button will be, once there is one again.
    both.minerva.click(50. + 20., 40. + 20.);
    both.until(|athena, _| {
        let mut heard = athena.board.heard.iter();
        heard.any(|(target, _)| *target == There::Button) || athena.focused
    });
    both.settle();
    assert_eq!(both.athena.app().board.pressed, 0);
    assert!(has(&both));
    both.minerva.click(50. + 20., 40. + 20.);
    both.until(|athena, _| athena.board.pressed == 1);
}

#[test]
fn a_view_between_two_pixels_is_as_large_for_one_side_as_for_the_other() {
    // Two bytes of masks for each pixel of the view, and nothing else: two drawings as large as it, to the last byte.
    let tight = Limits {
        masks: 0,
        ..Limits::default()
    };
    let mut both = Both::allowing(patience(), tight.clone(), tight);
    both.pair();
    both.minerva.resize(1500, 1200);
    let ring = Outline::new().circle(50., 50., 40.);
    let drawing = |_| {
        let shape = Shape::builder(Rect::new(0., 0., 100., 100.));
        shape.fill(&ring, Fill::EvenOdd).build()
    };
    both.athena.app_mut().board.drawings = (0..3).map(drawing).collect();
    both.minerva.app_mut().area = Rect::new(0., 0., 600., 600.);
    both.ask("board", Topic::Nothing);
    both.agree(Rights::SEE, Lasts::Once);
    for (size, zoom, grown, there) in [
        ((600., 600.), 1., 1., 1.),
        ((700.3, 533.49), 1., 1.25, 1.),
        ((612.7, 580.5), 1.25, 1., 1.25),
        ((533.3, 501.1), 0.9, 1.5, 1.25),
        ((733.4, 700.6), 1., 1.1, 0.8),
    ] {
        let minerva = both.minerva.app_mut();
        minerva.area = Rect::new(10.3, 20.7, size.0, size.1);
        (minerva.zoom, minerva.grown) = (zoom, grown);
        both.athena.app_mut().zoom = there;
        both.minerva.frame();
        // The masks of what is shown, once it is what was made for this place.
        let whole = |length: f32| (length * zoom * grown).round() as u32;
        let mask = (whole(size.0), whole(size.1));
        let late = Instant::now() + Duration::from_secs(10);
        loop {
            both.turn();
            let pieces = both.minerva.scene().primitives.iter();
            let masks: Vec<_> = pieces
                .filter_map(|one| match one {
                    Primitive::Glyphs { glyphs, .. } => Some(glyphs.masks()[0].0.size()),
                    _ => None,
                })
                .collect();
            if masks == [mask, mask] {
                break;
            }
            let what = format!("{size:?}, enlarged by {zoom}, {grown} and there by {there}");
            assert_eq!(both.standing(), Standing::Shows, "{what}");
            assert!(Instant::now() < late, "{what}: {masks:?} and not {mask:?}");
        }
    }
}

#[test]
fn a_loan_ends_with_its_window() {
    let icon = Picture::rgba(8, 8, vec![200; 8 * 8 * 4]).unwrap();
    // The window that opens for it again knows nothing of what crossed: pixels were sent a second time then, or a
    // picture had a number the other side had asked with already, and neither said another word.
    for icon in [Some(icon), None] {
        for (between, after) in [
            // The application is locked for one round, or calls it something else from then on.
            (None, There::Lent as fn(LoanId) -> There),
            (Some(There::Moved as fn(LoanId) -> There), There::Moved),
        ] {
            let mut both = Both::paired(patience());
            both.athena.app_mut().board.icon.clone_from(&icon);
            both.ask("board", Topic::Nothing);
            both.agree(Rights::ACT, Lasts::Once);
            let loan = both.loan();
            both.athena.app_mut().names = between;
            both.athena.frame();
            both.athena.app_mut().names = Some(after);
            both.athena.frame();
            assert_eq!(both.ended(), Ended::Over(Reason::Gone));
            let gone = News::Ended(loan, Reason::Gone);
            both.until(|athena, _| athena.news.last() == Some(&gone));
            both.settle();
            assert!(both.athena.windows().is_empty());
            // It can be asked for again.
            both.ask("board", Topic::Nothing);
            both.agree(Rights::ACT, Lasts::Once);
            assert!(both.standing() == Standing::Shows);
        }
    }
}

#[test]
fn a_door_that_was_taken_away_can_be_opened_again() {
    let mut both = Both::lent(Rights::ACT);
    assert!(both.athena.app().lender.is_open());
    let door = both.place.0.join("xen-lend/dev.axxa.athena.door");
    std::fs::rename(&door, both.place.0.join("elsewhere")).unwrap();
    assert!(!both.athena.app().lender.is_open());
    let view = both.minerva.app_mut().view.take();
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::NotThere);
    let redraw = both.athena.app().redraw.clone().unwrap();
    both.athena.app_mut().lender.open(redraw).unwrap();
    assert!(both.athena.app().lender.is_open());
    // What was lent went on, and whoever calls is heard.
    both.minerva.app_mut().view = view;
    both.minerva.frame();
    both.settle();
    assert_eq!(both.standing(), Standing::Shows);
    both.minerva.click(50. + 20., 40. + 20.);
    both.until(|athena, _| athena.board.pressed == 1);
    both.athena.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    both.question();
}

#[test]
fn whoever_closes_the_application_that_lends_closes_what_it_lends() {
    let mut both = Both::lent(Rights::ACT);
    assert!(both.athena.close());
    both.athena.frame();
    assert!(both.athena.is_over());
    let nothing = Headless::new(
        lends(
            &both.place.0,
            friends("dev.axxa.other", "Other"),
            patience(),
        ),
        400,
        300,
    );
    drop(std::mem::replace(&mut both.athena, nothing));
    assert_eq!(both.ended(), Ended::Over(Reason::Quit));
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::NotThere);
}

#[test]
fn what_is_covered_is_not_seen_by_asking_again() {
    let mut both = Both::paired(patience());
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::WhileBothRun);
    let first = both.loan();
    both.athena.app_mut().lender.cover(first, true);
    let first = both.minerva.app_mut().view.take();
    both.ask("board", Topic::Text("again".into()));
    both.until(|_, minerva| minerva.view.as_ref().unwrap().standing() == &Standing::Covered);
    both.settle();
    let nothing = both.seen();
    assert!(nothing.iter().all(|pixel| *pixel == nothing[0]));
    let loans = both.athena.app().lender.loans();
    assert_eq!(loans.len(), 2);
    assert!(loans.iter().all(|loan| loan.covered), "{loans:?}");
    let news = both.athena.app().news.last().cloned();
    assert_eq!(news, Some(News::Lends(loans[1].clone())));
    both.minerva.click(50. + 20., 40. + 20.);
    both.settle();
    assert_eq!(both.athena.app().board.pressed, 0);
    both.minerva.leave(Pointer::Mouse, 300., 5.);
    // The person shows this one.
    both.athena.app_mut().lender.cover(loans[1].id, false);
    both.shows();
    assert!(both.seen() == at_home(0));
    let covered = both.athena.app().lender.loans();
    let covered: Vec<_> = covered.iter().map(|loan| loan.covered).collect();
    assert_eq!(covered, [true, false]);
    // Nor by giving it back first: one that was covered as it ended is covered as it begins.
    drop(first);
    both.minerva.app_mut().view = None;
    both.until(|athena, _| athena.lender.loans().is_empty());
    let is_covered = |_: &Athena, minerva: &Minerva| {
        minerva.view.as_ref().unwrap().standing() == &Standing::Covered
    };
    for _ in 0..2 {
        both.ask("board", Topic::Nothing);
        both.until(is_covered);
        both.until(|athena, _| athena.lender.loans().len() == 1);
        assert!(both.athena.app().lender.loans()[0].covered);
        both.minerva.app_mut().view = None;
        both.until(|athena, _| athena.lender.loans().is_empty());
    }
    both.ask("board", Topic::Nothing);
    both.until(is_covered);
    both.until(|athena, _| athena.lender.loans().len() == 1);
    let loan = both.loan();
    both.athena.app_mut().lender.cover(loan, false);
    both.shows();
    // Once the person has shown it, it is seen again.
    both.minerva.app_mut().view = None;
    both.until(|athena, _| athena.lender.loans().is_empty());
    both.ask("board", Topic::Nothing);
    both.shows();
    assert!(both.seen() == at_home(0));
    // One that is asked about can be covered before it is answered, and says so with the answer.
    both.athena.app_mut().news.clear();
    both.minerva.app_mut().view = None;
    both.settle();
    both.ask("shell", Topic::Nothing);
    let question = both.question();
    let lender = &mut both.athena.app_mut().lender;
    lender.cover(question.loan, true);
    lender
        .lend(question.loan, Rights::SEE, Lasts::Once)
        .unwrap();
    both.until(is_covered);
    both.until(|athena, _| athena.lender.loans().len() == 1);
    assert!(both.athena.app().lender.loans()[0].covered);
}

#[test]
fn a_no_answers_every_question_about_the_same() {
    let mut both = Both::paired(patience());
    let views: Vec<_> = (0..3)
        .map(|_| {
            let minerva = both.minerva.app();
            minerva.borrower.ask(&athena(), "board", Topic::Nothing)
        })
        .collect();
    let mut views = views;
    both.ask("shell", Topic::Nothing);
    both.until(|athena, _| {
        let asks = |news: &&News| matches!(news, News::Asks(_));
        athena.news.iter().filter(asks).count() == 4
    });
    let about_the_board = |news: &News| match news {
        News::Asks(question) if question.view == "board" => Some(question.loan),
        _ => None,
    };
    let one = both.athena.app().news.iter().find_map(about_the_board);
    both.athena.app_mut().lender.refuse(one.unwrap());
    both.until(|_, _| {
        views.iter_mut().all(|view| {
            view.woken();
            view.standing() == &Standing::Ended(Ended::Refused)
        })
    });
    // The other question is another one.
    both.until(|_, minerva| minerva.view.as_ref().unwrap().standing() == &Standing::Asks);
    both.until(|athena, _| {
        let withdrawn = |news: &&News| matches!(news, News::Withdrawn(_));
        athena.news.iter().filter(withdrawn).count() == 3
    });
}

#[test]
fn a_view_of_a_size_nobody_has_shows_nothing_and_goes_on() {
    let mut both = Both::lent(Rights::ACT);
    let area = both.minerva.app().area;
    both.minerva.app_mut().area = Rect::new(area.x, area.y, 30_000., 30_000.);
    both.minerva.frame();
    both.settle();
    assert_eq!(both.standing(), Standing::Shows);
    both.minerva.app_mut().area = area;
    both.minerva.frame();
    both.settle();
    assert!(both.seen() == at_home(0));
}

#[test]
fn a_covered_view_shows_nothing_and_takes_nothing() {
    let mut both = Both::lent(Rights::ACT);
    both.minerva.click(50. + 120., 40. + 90.);
    both.until(|athena, _| athena.focused && athena.board.field.is_some());
    let loan = both.loan();
    both.athena.app_mut().lender.cover(loan, true);
    both.until(|_, minerva| minerva.view.as_ref().unwrap().standing() == &Standing::Covered);
    both.settle();
    let nothing = both.seen();
    assert!(nothing.iter().all(|pixel| *pixel == nothing[0]));
    assert!(!both.athena.app().focused);
    let (composed, keys) = (both.athena.app().composed, both.athena.app().keys.len());
    both.athena.app_mut().board.heard.clear();
    both.minerva.type_text("a password");
    both.minerva.click(50. + 20., 40. + 20.);
    both.settle();
    assert!(both.athena.app().board.heard.is_empty());
    assert_eq!(both.athena.app().keys.len(), keys);
    assert_eq!(both.athena.app().composed, composed, "nobody looks");
    assert_eq!(
        both.minerva.app().own_keys,
        0,
        "nor is it typed into the application that shows it"
    );
    // It is as it was once it is uncovered, and has the keyboard again.
    both.athena.app_mut().lender.cover(loan, false);
    both.until(|athena, _| athena.focused);
    both.settle();
    both.minerva.type_text("b");
    both.until(|athena, _| athena.board.field.as_ref().unwrap().text() == "b");
    // The same when it ends while the person types. The keyboard is the application's again once the person says so.
    both.athena.app_mut().lender.end(loan);
    both.ended();
    both.minerva.type_text("c");
    both.minerva
        .key_up(Keystroke::new(KeyValue::Named(NamedKey::Enter)));
    assert_eq!(both.minerva.app().own_keys, 0);
    both.minerva.click(5., 5.);
    both.minerva.type_text("d");
    assert_eq!(both.minerva.app().own_keys, 1);
}

#[test]
fn what_was_allowed_for_good_is_not_asked_again_and_commands_are() {
    let mut both = Both::paired(patience());
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::UntilTakenBack);
    both.minerva.app_mut().view = None;
    both.settle();
    both.athena.app_mut().news.clear();
    both.athena.app_mut().composed = 0;
    both.ask("board", Topic::Text("another".into()));
    both.shows();
    let news = &both.athena.app().news;
    assert!(
        matches!(&news[..], [News::Lends(loan)] if loan.rights == Rights::ACT),
        "{news:?}"
    );
    both.minerva.app_mut().view = None;
    both.settle();
    // One that runs commands is seen again without a question, and to use it the person is asked at every start.
    both.athena.app_mut().news.clear();
    both.ask("shell", Topic::Nothing);
    assert!(both.question().runs_commands);
    both.agree(Rights::ACT, Lasts::UntilTakenBack);
    let kept = both.athena.app().lender.friends().all()[0].rights.clone();
    assert_eq!(
        kept,
        [
            ("board".to_owned(), Rights::ACT),
            ("shell".to_owned(), Rights::SEE)
        ]
    );
    both.minerva.app_mut().view = None;
    both.settle();
    both.athena.app_mut().news.clear();
    // The same two still run.
    both.ask("shell", Topic::Nothing);
    both.until(|_, minerva| minerva.view.as_ref().unwrap().rights() == Rights::ACT);
    // Athena is started anew with what it kept.
    let kept = both.athena.app().lender.friends().clone();
    both.athena.app_mut().lender.close();
    both.ended();
    both.athena = Headless::new(lends(&both.place.0, kept, patience()), 400, 300);
    both.turn();
    both.ask("shell", Topic::Nothing);
    let question = both.question();
    assert_eq!((question.may, question.runs_commands), (Rights::SEE, true));
    both.shows();
    assert_eq!(
        both.minerva.app().view.as_ref().unwrap().rights(),
        Rights::SEE
    );
}

#[test]
fn another_program_with_the_key_has_none_of_its_rights() {
    let mut both = Both::paired(patience());
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::UntilTakenBack);
    both.minerva.app_mut().view = None;
    both.settle();
    // What was paired with Athena was another program than the one that calls now, and Athena was started anew.
    let friends = both.athena.app().lender.friends().clone();
    both.athena.app_mut().lender.close();
    let athena = lends(&both.place.0, friends.clone(), patience());
    both.athena = Headless::new(athena, 400, 300);
    both.turn();
    let friend = friends.all()[0].clone();
    let before = Some(PathBuf::from("/usr/bin/minerva-of-before"));
    friends.accept(&friend.key, before.clone()).unwrap();
    assert_eq!(friends.all()[0].rights, [], "they were another program's");
    both.athena.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    let question = both.question();
    assert_eq!(question.moved, Some(friend.program.clone()));
    assert_eq!(question.may, Rights::default());
    both.agree(Rights::ACT, Lasts::UntilTakenBack);
    assert_eq!(friends.all()[0].program, friend.program);
    both.minerva.app_mut().view = None;
    both.settle();
    // And one that lends from another place is not even asked.
    let friends = both.minerva.app().borrower.friends().clone();
    let lender = friends.all()[0].clone();
    friends.accept(&lender.key, before).unwrap();
    both.athena.app_mut().news.clear();
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::Moved(lender.program.clone()));
    both.settle();
    assert!(both.athena.app().news.is_empty());
    friends.accept(&lender.key, lender.program).unwrap();
    both.ask("board", Topic::Nothing);
    both.shows();
}

#[test]
fn one_that_hangs_is_late_and_one_that_ends_is_gone() {
    let mut both = Both::lent(Rights::ACT);
    // What changes nothing is answered too, a little later.
    both.minerva.move_to(Pointer::Mouse, 50. + 195., 40. + 150.);
    both.settle();
    std::thread::sleep(Duration::from_millis(150));
    both.settle();
    both.minerva.advance(Duration::from_secs(5));
    both.minerva.frame();
    assert_eq!(both.standing(), Standing::Shows);
    // Athena does nothing for a while.
    both.minerva.click(50. + 20., 40. + 20.);
    both.minerva.frame();
    both.minerva.advance(Duration::from_millis(499));
    both.minerva.frame();
    assert_eq!(both.standing(), Standing::Shows);
    both.minerva.advance(Duration::from_millis(2));
    both.minerva.frame();
    assert_eq!(both.standing(), Standing::Late);
    let last = both.seen();
    assert!(last == at_home(0), "the last picture stays");
    // It goes on, and all that was done is done.
    both.until(|_, minerva| minerva.view.as_ref().unwrap().standing() == &Standing::Shows);
    both.until(|athena, _| athena.board.pressed == 1);
    both.athena.app_mut().lender.close();
    assert_eq!(both.ended(), Ended::Over(Reason::Quit));
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::NotThere);
}

#[test]
fn a_view_that_no_frame_paints_composes_nothing() {
    let mut both = Both::lent(Rights::ACT);
    both.minerva.app_mut().area = Rect::new(500., 40., 200., 160.);
    both.minerva.frame();
    both.settle();
    let composed = both.athena.app().composed;
    for pressed in 1..4 {
        both.athena.app_mut().board.pressed = pressed;
        let window = both.athena.windows()[0].0;
        both.athena.turn_to(Some(window));
        both.athena.frame();
        both.settle();
    }
    assert_eq!(both.athena.app().composed, composed);
    both.minerva.app_mut().area = Rect::new(50., 40., 200., 160.);
    both.minerva.frame();
    both.settle();
    assert!(both.seen() == at_home(3), "it is what it is now");
}

#[test]
fn a_lent_view_is_not_lent_on() {
    let mut both = Both::lent(Rights::ACT);
    let state = WindowState::new((400., 300.), 1.);
    both.minerva.window(state);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(0));
    both.minerva.app_mut().away = Some(seen.clone());
    both.minerva.frame();
    both.minerva.frame();
    both.settle();
    assert_eq!(
        *seen.lock().unwrap(),
        1,
        "the ground, and nothing of the view"
    );
}

#[test]
fn it_is_composed_for_the_place_it_has() {
    let mut both = Both::lent(Rights::ACT);
    both.minerva.app_mut().area = Rect::new(50.3, 40.4, 120., 90.);
    both.minerva.frame();
    both.settle();
    let window = both.athena.windows()[0].0;
    both.athena.turn_to(Some(window));
    assert_eq!(both.athena.pixels().len(), 120 * 90);
    both.athena.turn_to(None);
    // It begins on a whole pixel: what is shown is what was composed, moved and nothing else.
    assert!(both.seen() == home((120, 90), 0));
}

#[test]
fn whoever_only_knocks_keeps_nobody_out() {
    let mut both = Both::paired(patience());
    let door = both.place.0.join("xen-lend/dev.axxa.athena.door");
    let silent: Vec<_> = (0..40)
        .map(|_| std::os::unix::net::UnixStream::connect(&door).unwrap())
        .collect();
    let since = Instant::now();
    both.ask("board", Topic::Nothing);
    both.agree(Rights::SEE, Lasts::Once);
    assert!(
        since.elapsed() < patience().greeting,
        "nobody waited for them"
    );
    drop(silent);
}

#[test]
fn one_friend_does_not_flood_the_person_with_questions() {
    let mut both = Both::paired(firm());
    let minerva = both.minerva.app();
    let asked: Vec<_> = (0..7)
        .map(|_| minerva.borrower.ask(&athena(), "board", Topic::Nothing))
        .collect();
    let mut asked = asked;
    both.until(|_, _| {
        for view in &mut asked {
            view.woken();
        }
        let mut waits = asked.iter().map(View::standing);
        !waits.any(|standing| *standing == Standing::Calls)
    });
    let refused = Standing::Ended(Ended::Refused);
    let refused = asked.iter().filter(|view| *view.standing() == refused);
    assert_eq!(refused.count(), 3);
    both.settle();
    let questions = both.athena.app().news.iter();
    let questions = questions.filter(|news| matches!(news, News::Asks(_)));
    assert_eq!(questions.count(), 4);
    // Whoever takes a question back can ask another.
    asked.clear();
    both.until(|athena, _| {
        let withdrawn = athena.news.iter();
        let withdrawn = withdrawn.filter(|news| matches!(news, News::Withdrawn(_)));
        withdrawn.count() == 4
    });
    both.athena.app_mut().news.clear();
    // But not at once: a question that comes and goes is no less of a nuisance.
    both.ask("board", Topic::Nothing);
    assert_eq!(both.ended(), Ended::Refused);
    std::thread::sleep(NO);
    both.ask("board", Topic::Nothing);
    both.agree(Rights::SEE, Lasts::Once);
}

#[test]
fn a_view_that_was_prepared_is_there_in_the_first_frame_that_paints_it() {
    let mut both = Both::paired(patience());
    both.ask("board", Topic::Nothing);
    both.agree(Rights::ACT, Lasts::UntilTakenBack);
    both.minerva.app_mut().view = None;
    both.minerva.frame();
    both.settle();
    both.athena.app_mut().composed = 0;
    // It is asked for ahead, and no frame paints it.
    let minerva = both.minerva.app_mut();
    let mut view = minerva.borrower.ask(&athena(), "board", Topic::Nothing);
    view.prepare((200., 160.), 1.);
    both.until(|_, _| {
        view.woken();
        view.has_picture()
    });
    let window = both.athena.windows()[0].0;
    both.athena.turn_to(Some(window));
    for pressed in 1..4 {
        both.athena.app_mut().board.pressed = pressed;
        both.athena.frame();
        both.settle();
    }
    both.athena.turn_to(None);
    let composed = both.athena.app().composed;
    assert_eq!(composed, 1, "once, and no more until it is seen");
    both.minerva.app_mut().view = Some(view);
    assert!(both.seen() == at_home(0));
    both.settle();
    assert!(both.seen() == at_home(3));
}
