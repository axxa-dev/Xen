//! Two applications of one person, in one process and through a real channel: `home` lends, and `guest` shows it.
#![allow(dead_code, reason = "each of the tests uses a part of it")]

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use xen::{
    Act, Around, Changed, Cursor, Editor, Element, Event, FileHover, Headless, InputKind, KeyValue,
    Keystroke, Modifiers, NamedKey, Outlet, OutletFrame, OutletView, Picture, Primitive, Rect,
    Redraw, Render, Scene, Shape, WindowCommand, WindowOptions, WindowState, Windows, clipboard,
};
use xen_lend::{
    Borrower, Ended, Friends, Id, InMemory, Introduction, Lasts, Lender, Limits, LoanId, Meeting,
    Name, News, Offer, Pairing, Patience, Question, Rights, Standing, Stranger, Topic, View,
};

/// A directory of one test's own, that nobody else may enter.
pub struct Private(pub PathBuf);

impl Private {
    pub fn new() -> Self {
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

pub fn introduction(id: &str, name: &str) -> Introduction {
    Introduction {
        id: Id::new(id).unwrap(),
        name: Name::new(name).unwrap(),
    }
}

/// Who lends.
pub fn home() -> Id {
    Id::new("org.example.home").unwrap()
}

pub fn friends(id: &str, name: &str) -> Friends {
    Friends::open(introduction(id, name), InMemory::default()).unwrap()
}

/// Short enough for a test, and longer than a busy machine takes.
pub fn patience() -> Patience {
    let mut patience = Patience::default();
    patience.greeting = Duration::from_secs(5);
    patience.after_no = Duration::from_millis(300);
    patience
}

/// How long a no lasts where a test asks again meanwhile: longer than a busy machine takes to do so.
pub const NO: Duration = Duration::from_secs(3);

/// As [`patience`], with a no of [`NO`].
pub fn firm() -> Patience {
    let mut patience = patience();
    patience.after_no = NO;
    patience
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum There {
    Lent(LoanId),
    /// The same by another name.
    Moved(LoanId),
    /// The one window that every loan shows, where they share it.
    Shared,
    Button,
    Rows,
    Canvas,
    Field,
    /// A field besides that one.
    Other,
}

/// What a press on the button does, besides being counted.
#[derive(Clone, Debug, Default)]
pub enum Does {
    #[default]
    Nothing,
    /// Its window asks for this.
    Asks(WindowCommand),
    /// It says to whoever has the view that this was chosen in it.
    Chooses(Topic),
    /// It selects this.
    Selects(&'static str),
}

/// What is lent: a button, rows that scroll and take files, a canvas that takes every button, and two fields.
#[derive(Default)]
pub struct Board {
    pub pressed: u32,
    pub field: Option<Editor>,
    /// It is the other one that is written in.
    pub other: bool,
    /// Where it says the caret is, if that is not where it is.
    pub strays: Option<Rect>,
    pub heard: Vec<(There, Event)>,
    /// How many letters it has that are larger than the view, each of a size of its own.
    pub letters: usize,
    /// Drawings as large as the view.
    pub drawings: Vec<Shape>,
    pub icon: Option<Picture>,
}

const BUTTON: Rect = Rect::new(10., 10., 80., 30.);
const ROWS: Rect = Rect::new(10., 50., 80., 100.);
const CANVAS: Rect = Rect::new(100., 10., 90., 60.);
const FIELD: Rect = Rect::new(100., 80., 90., 20.);
const OTHER: Rect = Rect::new(100., 110., 90., 20.);

/// A point of each.
pub const ON_BUTTON: (f32, f32) = (20., 20.);
pub const ON_ROWS: (f32, f32) = (40., 120.);
pub const ON_CANVAS: (f32, f32) = (120., 30.);
pub const IN_FIELD: (f32, f32) = (120., 90.);
pub const IN_OTHER: (f32, f32) = (120., 120.);

impl Board {
    pub fn paint(&mut self, scene: &mut Scene<There>, bounds: Rect) {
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
            let at = if self.other { OTHER } else { FIELD };
            let caret = Rect::new(at.x + 4. + 6. * written, at.y + 3., 2., 14.);
            scene.quad(caret, 0., 0x0000_0000);
            field.set_caret(self.strays.unwrap_or(caret));
        }
        scene.control(FIELD, There::Field);
        scene.control(OTHER, There::Other);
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

    pub fn written(&self) -> &str {
        self.field.as_ref().map_or("", Editor::text)
    }
}

/// The application that lends.
pub struct Home {
    pub lender: Lender,
    pub zoom: f32,
    /// What it calls the window of a loan. While it has no name for one, it names none.
    pub names: Option<fn(LoanId) -> There>,
    /// It has the board in a window of its own on the desktop, and every loan shows that one.
    pub shares: bool,
    /// It goes on when none of its windows is left.
    pub stays: bool,
    pub redraw: Option<Redraw>,
    pub news: Vec<News>,
    pub board: Board,
    /// What a press on the button does.
    pub presses: Does,
    /// The window at hand, and how often one that shows the board was composed.
    pub at: Option<There>,
    pub composed: usize,
    pub focused: bool,
    pub modifiers: Modifiers,
    pub keys: Vec<(String, bool)>,
    pub title: Option<String>,
    pub command: Option<WindowCommand>,
    /// What it copies while it is composed, once and by itself.
    pub mutters: Option<&'static str>,
    /// The texts that were pasted into it, and the files that were let go over it.
    pub pasted: Vec<String>,
    pub dropped: Vec<(Vec<PathBuf>, (f32, f32))>,
    pub held: Option<(f32, f32)>,
    /// The colours around it, as its window says.
    pub around: Option<Around>,
}

impl Home {
    pub fn lends(place: &Path, friends: Friends, patience: Patience) -> Self {
        let mut lender = Lender::new(friends).patience(patience).at(place);
        lender.offers(vec![
            Offer::new("board").about_a_folder().about_a_text(),
            Offer::new("shell").about_a_folder().runs_commands(),
        ]);
        Self {
            lender,
            zoom: 1.,
            names: Some(There::Lent),
            shares: false,
            stays: false,
            redraw: None,
            news: Vec::new(),
            board: Board::default(),
            presses: Does::Nothing,
            at: None,
            composed: 0,
            focused: false,
            modifiers: Modifiers::default(),
            keys: Vec::new(),
            title: None,
            command: None,
            mutters: None,
            pasted: Vec::new(),
            dropped: Vec::new(),
            held: None,
            around: None,
        }
    }

    pub fn asks(&self) -> usize {
        let asks = |news: &&News| matches!(news, News::Asks(_));
        self.news.iter().filter(asks).count()
    }
}

impl Render for Home {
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
        if self.stays {
            windows.keep_running();
        }
        if self.shares {
            let options = || WindowOptions::default().min_size(None).size(200., 160.);
            windows.show(There::Shared, options);
        }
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
        match self.at {
            Some(There::Lent(_)) if self.shares => scene.mirror(There::Shared, bounds),
            Some(_) => {
                self.composed += 1;
                self.board.paint(scene, bounds);
                if let Some(text) = self.mutters.take() {
                    clipboard::write(text);
                }
            }
            None => {}
        }
        None
    }
    fn event(&mut self, target: There, event: Event) -> bool {
        self.board.heard.push((target, event));
        match (target, event) {
            (There::Button, Event::Press) => {
                self.board.pressed += 1;
                match self.presses.clone() {
                    Does::Nothing => {}
                    Does::Asks(command) => self.command = Some(command),
                    Does::Chooses(topic) => {
                        if let Some(loan) = self.lender.loans().first() {
                            self.lender.chose(loan.id, &topic);
                        }
                    }
                    Does::Selects(text) => drop(clipboard::write_primary(text)),
                }
            }
            (There::Field | There::Other, Event::Press) => {
                self.board.field = Some(Editor::new(InputKind::Text, ""));
                self.board.other = target == There::Other;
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
        let other = self.board.other;
        let id = if other { There::Other } else { There::Field };
        Some((id, self.board.field.as_mut()?))
    }
    fn key(&mut self, stroke: &Keystroke) -> bool {
        self.keys.push((format!("{:?}", stroke.key), true));
        if stroke.modifiers.control()
            && let KeyValue::Character(letter) = stroke.key
        {
            match letter {
                "c" => return clipboard::write("from home"),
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
    fn window_changed(&mut self, state: &WindowState) -> bool {
        self.around = state.around;
        false
    }
    fn pasted(&mut self, text: &str) -> bool {
        self.pasted.push(text.to_owned());
        false
    }
    fn files_hovered(&mut self, hover: Option<FileHover>) -> bool {
        self.held = hover.map(|hover| hover.point);
        self.held.is_some_and(|(x, y)| ROWS.contains(x, y))
    }
    fn files_dropped(&mut self, paths: &[PathBuf], point: (f32, f32)) -> bool {
        self.dropped.push((paths.to_vec(), point));
        false
    }
    fn take_window_title(&mut self) -> Option<String> {
        self.at.and_then(|_| self.title.take())
    }
    fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.at.and_then(|_| self.command.take())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Here {
    /// The window that has the view in it, and all that is done to the view.
    View,
    Own,
    Away,
}

/// Where the guest has the window of the view: in its own, attached to that one, or on its own. Or there is none, and the
/// view is what its own window shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    Inside,
    Beside(Rect),
    Apart,
    Itself,
}

/// The application that borrows.
pub struct Guest {
    pub borrower: Borrower,
    redraw: Option<Redraw>,
    changed: bool,
    pub pairing: Option<Pairing>,
    pub view: Option<View<Here>>,
    pub at: At,
    /// The window at hand.
    pub window: Option<Here>,
    pub area: Rect,
    pub zoom: f32,
    /// How much larger the view is painted than it is, as while it opens.
    pub grown: f32,
    /// Where its window shows the view once more.
    pub again: Option<Rect>,
    /// How many rectangles an outlet sees that shows the view as well.
    pub away: Option<Arc<Mutex<usize>>>,
    pub own_presses: usize,
    /// The keys it was given for itself, in its own window or because it wants them everywhere.
    pub own_keys: usize,
    /// How often there was something new of the view, and what its window asked for that is left to this application.
    pub told: usize,
    pub asked: Vec<WindowCommand>,
    pub files: usize,
}

struct Beyond(Arc<Mutex<usize>>);

impl Outlet<Here> for Beyond {
    fn view(&mut self) -> Option<OutletView> {
        Some(OutletView::new((300., 200.), 1.))
    }
    fn next(&mut self) -> Option<Act> {
        None
    }
    fn show(&mut self, frame: OutletFrame<'_, Here>) {
        let quad = |one: &&Primitive| matches!(one, Primitive::Quad { .. });
        *self.0.lock().unwrap() = frame.scene.primitives.iter().filter(quad).count();
    }
}

/// The ground of the guest's window.
pub const GROUND: u32 = 0x0030_3030;

impl Guest {
    pub fn borrows(place: &Path, friends: Friends, patience: Patience) -> Self {
        Self {
            borrower: Borrower::new(friends).patience(patience).at(place),
            redraw: None,
            changed: false,
            pairing: None,
            view: None,
            at: At::Inside,
            window: None,
            area: Rect::new(50., 40., 200., 160.),
            zoom: 1.,
            grown: 1.,
            again: None,
            away: None,
            own_presses: 0,
            own_keys: 0,
            told: 0,
            asked: Vec::new(),
            files: 0,
        }
    }

    pub fn ask(&mut self, view: &str, about: Topic) {
        self.put(self.borrower.ask(&home(), view, about, Here::View));
    }

    /// Asks through this one from now on.
    pub fn borrows_with(&mut self, mut borrower: Borrower) {
        borrower.mounted(self.redraw.clone().unwrap());
        self.borrower = borrower;
    }

    /// Has this view in the window from now on. That is news for the window, as anything else that is put in one.
    pub fn put(&mut self, view: View<Here>) {
        self.view = Some(view);
        self.changed = true;
        self.redraw.as_ref().unwrap().request();
    }

    pub fn view(&self) -> &View<Here> {
        self.view.as_ref().unwrap()
    }

    pub fn standing(&self) -> &Standing {
        self.view().standing()
    }
}

impl Render for Guest {
    type Action = Here;
    fn mounted(&mut self, redraw: Redraw) {
        self.redraw = Some(redraw.clone());
        self.borrower.mounted(redraw);
    }
    fn woken(&mut self) -> Changed<Here> {
        let changed = std::mem::take(&mut self.changed);
        let paired = self.pairing.as_mut().is_some_and(Pairing::woken);
        let news = self.view.as_mut().is_some_and(View::news);
        self.told += usize::from(news);
        if changed || paired || news {
            Changed::All
        } else {
            Changed::Nothing
        }
    }
    fn windows(&self, windows: &mut Windows<Here>) {
        if let Some(seen) = &self.away {
            windows.through(Here::Away, |_| Box::new(Beyond(seen.clone())));
        }
        if self.view.is_none() {
            return;
        }
        let options = || WindowOptions::default().min_size(None).size(200., 160.);
        match self.at {
            At::Inside => windows.inside(Here::View),
            At::Beside(place) => windows.attached(Here::View, None, place, options),
            At::Apart => windows.show(Here::View, options),
            At::Itself => {}
        }
    }
    fn content(&mut self, window: Option<Here>) -> Option<&mut dyn Render<Action = Here>> {
        let shows = (self.at != At::Itself).then_some(Here::View);
        (window == shows).then_some(self.view.as_mut()? as _)
    }
    fn in_window(&mut self, window: Option<Here>) {
        self.window = window;
    }
    fn ui_scale(&self, _: f32, _: f32) -> f32 {
        self.zoom
    }
    fn render(&mut self, scene: &mut Scene<Here>, bounds: Rect) -> Option<Duration> {
        scene.quad(bounds, 0., GROUND);
        if self.window == Some(Here::Away) {
            scene.mirror(Here::View, bounds);
            return None;
        }
        scene.control(Rect::new(0., 0., 20., 20.), Here::Own);
        let (area, grown) = (self.area, self.grown);
        if self.at == At::Inside {
            if grown == 1. {
                scene.window(Here::View, area);
            } else {
                let from = (area.x, area.y);
                scene.scale_about(from, grown, |scene| scene.window(Here::View, area));
            }
        }
        if let Some(again) = self.again {
            scene.mirror(Here::View, again);
        }
        None
    }
    fn event(&mut self, target: Here, event: Event) -> bool {
        self.own_presses += usize::from((target, event) == (Here::Own, Event::Press));
        target == Here::Own && event == Event::Press
    }
    fn key(&mut self, stroke: &Keystroke) -> bool {
        // One is for the application wherever it is pressed, and every other for whatever has the keyboard.
        let keeps = stroke.key == KeyValue::Named(NamedKey::Tab) && stroke.modifiers.control();
        self.own_keys += usize::from(keeps || self.window.is_none());
        keeps
    }
    fn window_asked(&mut self, command: WindowCommand) -> bool {
        self.asked.push(command);
        false
    }
    fn files_dropped(&mut self, paths: &[PathBuf], _: (f32, f32)) -> bool {
        self.files += paths.len();
        false
    }
}

/// What its desktop says of the guest's window: it can do everything there.
pub fn desktop() -> WindowState {
    let mut state = WindowState::new((400., 300.), 1.);
    (state.windows, state.attached, state.focused) = (true, true, true);
    state
}

pub struct Both {
    pub home: Headless<Home>,
    pub guest: Headless<Guest>,
    /// More who borrow.
    pub others: Vec<Headless<Guest>>,
    pub place: Private,
}

impl Both {
    /// Two that never met.
    pub fn strangers(patience: Patience) -> Self {
        Self::allowing(patience, Limits::default(), Limits::default())
    }

    /// The same, where home and guest allow each other this.
    pub fn allowing(patience: Patience, here: Limits, there: Limits) -> Self {
        let place = Private::new();
        let own = friends(home().as_str(), "Home");
        let mut home = Home::lends(&place.0, own, patience.clone());
        home.lender = home.lender.limits(here);
        let own = friends("org.example.guest", "Guest");
        let mut guest = Guest::borrows(&place.0, own, patience);
        guest.borrower = guest.borrower.limits(there);
        let mut both = Self {
            home: Headless::new(home, 400, 300),
            guest: Headless::new(guest, 400, 300),
            others: Vec::new(),
            place,
        };
        let mut state = WindowState::new((400., 300.), 1.);
        state.windows = true;
        both.home.window(state);
        both.turn();
        both.guest.window(desktop());
        both.guest.focus(true);
        both
    }

    /// Two that are paired, as a person pairs them.
    pub fn paired(patience: Patience) -> Self {
        let mut both = Self::strangers(patience);
        both.pair();
        both
    }

    pub fn pair(&mut self) {
        let both = self;
        both.home.app_mut().lender.pair(Duration::from_secs(60));
        both.call_to_pair();
        let (here, there) = both.meet();
        assert_eq!(here.digits, there.digits);
        both.guest.app_mut().pairing.as_mut().unwrap().agree(true);
        both.home.app_mut().lender.agree(there.digits, true);
        both.until(|_, guest| {
            matches!(
                guest.pairing.as_ref().unwrap().meeting(),
                Meeting::Paired(_)
            )
        });
        both.until(|home, _| matches!(home.news.last(), Some(News::Paired(_))));
        both.home.app_mut().news.clear();
    }

    pub fn call_to_pair(&mut self) {
        let guest = self.guest.app_mut();
        let pairing = guest.borrower.pair(&home(), Duration::from_secs(5));
        guest.pairing = Some(pairing);
    }

    /// Waits until both have digits to show: what the guest is told, and what home is.
    #[track_caller]
    pub fn meet(&mut self) -> (Stranger, Stranger) {
        let here = self.wait(|_, guest| match guest.pairing.as_ref()?.meeting() {
            Meeting::Meets(stranger) => Some(stranger),
            _ => None,
        });
        (here, self.shown())
    }

    /// Another application that wants to be paired with home, and calls.
    pub fn stranger(&self, id: &str, name: &str) -> (Borrower, Pairing) {
        let borrower = Borrower::new(friends(id, name))
            .patience(patience())
            .at(&self.place.0);
        let pairing = borrower.pair(&home(), Duration::from_secs(5));
        (borrower, pairing)
    }

    /// One more application that is paired with home and asked for the board, which the person lets it use.
    pub fn another(&mut self, id: &str, name: &str, rights: Rights) {
        let own = friends(id, name);
        let guest = Guest::borrows(&self.place.0, own, patience());
        let mut guest = Headless::new(guest, 400, 300);
        guest.frame();
        guest.window(desktop());
        guest.focus(true);
        self.others.push(guest);
        // It is the guest for as long as that takes.
        self.swap();
        self.pair();
        self.guest.app_mut().ask("board", Topic::Nothing);
        self.guest.frame();
        self.agree(rights, Lasts::Once);
        self.swap();
    }

    /// Has the last of the others be the guest, and the guest the last of the others.
    pub fn swap(&mut self) {
        let other = self.others.last_mut().unwrap();
        std::mem::swap(&mut self.guest, other);
    }

    /// Waits until home shows somebody.
    #[track_caller]
    pub fn shown(&mut self) -> Stranger {
        self.wait(|home, _| match home.news.last() {
            Some(News::Meets(stranger)) => Some(stranger.clone()),
            _ => None,
        })
    }

    /// Gives each application the turn it wants.
    pub fn turn(&mut self) {
        if self.home.needs_frame() {
            self.home.frame();
        }
        for guest in self.others.iter_mut().chain([&mut self.guest]) {
            if guest.needs_frame() {
                guest.frame();
            }
        }
    }

    #[track_caller]
    pub fn wait<R>(&mut self, mut found: impl FnMut(&Home, &Guest) -> Option<R>) -> R {
        let late = Instant::now() + Duration::from_secs(10);
        loop {
            self.turn();
            if let Some(found) = found(self.home.app(), self.guest.app()) {
                return found;
            }
            assert!(
                Instant::now() < late,
                "it never came: {:?}, {:?}",
                self.home.app().news,
                self.guest.app().view
            );
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    #[track_caller]
    pub fn until(&mut self, mut it_is: impl FnMut(&Home, &Guest) -> bool) {
        self.wait(|home, guest| it_is(home, guest).then_some(()));
    }

    /// Goes on until nothing is under way any more: for so long, and for so many turns, nobody wanted one. On a busy machine
    /// the threads that carry what is said wait for their time as this one does, and time alone says nothing of them.
    pub fn settle(&mut self) {
        let (mut quiet, mut turns) = (Instant::now(), 0);
        while turns < 100 || quiet.elapsed() < Duration::from_millis(30) {
            let mut guests = self.others.iter().chain([&self.guest]);
            let wants = self.home.needs_frame() || guests.any(Headless::needs_frame);
            drop(guests);
            turns += 1;
            if wants {
                (quiet, turns) = (Instant::now(), 0);
            }
            self.turn();
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    pub fn ask(&mut self, view: &str, about: Topic) {
        self.guest.app_mut().ask(view, about);
        self.guest.frame();
    }

    /// Waits until the person is asked. What ended before may be told after the question.
    #[track_caller]
    pub fn question(&mut self) -> Question {
        self.wait(|home, _| {
            let ends = |news: &&News| matches!(news, News::Withdrawn(_) | News::Ended(..));
            match home.news.iter().rev().find(|news| !ends(news)) {
                Some(News::Asks(question)) => Some(question.clone()),
                _ => None,
            }
        })
    }

    pub fn standing(&self) -> Standing {
        self.guest.app().standing().clone()
    }

    #[track_caller]
    pub fn ended(&mut self) -> Ended {
        self.wait(|_, guest| match guest.view.as_ref()?.standing() {
            Standing::Ended(why) => Some(why.clone()),
            _ => None,
        })
    }

    /// Asks for the board, and the person lets it be used.
    pub fn lent(rights: Rights) -> Self {
        let mut both = Self::paired(patience());
        both.ask("board", Topic::Nothing);
        both.agree(rights, Lasts::Once);
        both
    }

    #[track_caller]
    pub fn agree(&mut self, rights: Rights, lasts: Lasts) {
        let question = self.question();
        let lender = &mut self.home.app_mut().lender;
        lender.lend(question.loan, rights, lasts).unwrap();
        self.shows();
    }

    /// Gives the one loan there is other rights, and waits until the guest knows.
    #[track_caller]
    pub fn allow(&mut self, rights: Rights) {
        let loan = self.loan();
        let lender = &mut self.home.app_mut().lender;
        lender.lend(loan, rights, Lasts::Once).unwrap();
        self.until(|_, guest| guest.view().rights() == rights);
    }

    /// Waits until the view is there.
    #[track_caller]
    pub fn shows(&mut self) {
        self.until(|home, guest| home.composed > 0 && guest.standing() == &Standing::Shows);
        self.settle();
    }

    pub fn loan(&self) -> LoanId {
        self.home.app().lender.loans()[0].id
    }

    /// Where a point of the view is in the window of the guest.
    pub fn at(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let area = self.guest.app().area;
        (area.x + x, area.y + y)
    }

    /// Clicks there in the view.
    pub fn click(&mut self, point: (f32, f32)) {
        let (x, y) = self.at(point);
        self.guest.click(x, y);
    }

    /// Clicks in a field of the view, and waits until it is written in.
    #[track_caller]
    pub fn write_in(&mut self, field: (f32, f32)) {
        self.click(field);
        let other = field == IN_OTHER;
        self.until(|home, _| {
            home.focused && home.board.field.is_some() && home.board.other == other
        });
        self.settle();
    }

    /// Does something with the window of the view at hand, where points are its own.
    pub fn there<R>(&mut self, act: impl FnOnce(&mut Headless<Guest>) -> R) -> R {
        assert!(self.guest.turn_to(Some(Here::View)));
        let result = act(&mut self.guest);
        assert!(self.guest.turn_to(None));
        result
    }

    /// What the guest shows in the place of the view, row by row.
    pub fn seen(&mut self) -> Vec<u32> {
        let area = self.guest.app().area;
        self.guest.frame();
        part(self.guest.pixels(), 400, area)
    }
}

/// This part of a picture that is so wide.
pub fn part(pixels: &[u32], width: usize, area: Rect) -> Vec<u32> {
    let (x, y) = (area.x as usize, area.y as usize);
    (y..y + area.h as usize)
        .flat_map(|row| {
            let row = &pixels[row * width + x..];
            row[..area.w as usize].iter().copied()
        })
        .collect()
}

pub fn at_home(pressed: u32) -> Vec<u32> {
    composed((200, 160), pressed)
}

/// The board as it is composed at home, in a window of this size.
pub fn composed((width, height): (u32, u32), pressed: u32) -> Vec<u32> {
    struct Alone(Board);
    impl Render for Alone {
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
    let mut alone = Headless::new(Alone(board), width, height);
    alone.frame();
    alone.pixels().to_vec()
}

pub fn control(letter: &str) -> Keystroke<'_> {
    Keystroke::new(KeyValue::Character(letter)).modifiers(Modifiers::CONTROL)
}
