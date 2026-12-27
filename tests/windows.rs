//! Several windows of one application (D-0050), through the public window-free host.
#![cfg(not(target_os = "android"))]

use std::{cell::Cell, path::PathBuf, time::Duration};
use xen::{
    Changed, DragPhase, Editor, Event, Headless, Input, InputKind, KeyValue, Keystroke, NamedKey,
    Pointer, Rect, Redraw, Render, Scene, WindowOptions, WindowState, Windows,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Id {
    /// A free window.
    Window(u8),
    Button,
    Grip,
    Field,
    Palette,
}
use Id::Window;

/// What an application keeps for each of its windows.
struct Kept {
    id: Option<Id>,
    seen: bool,
    ink: u32,
    composed: usize,
    presses: usize,
    field: Option<Editor>,
    delay: Option<Duration>,
    palette: bool,
    focused: Option<bool>,
}

impl Kept {
    fn new(id: Option<Id>, seen: bool) -> Self {
        Self {
            id,
            seen,
            ink: 0x101010,
            composed: 0,
            presses: 0,
            field: None,
            delay: None,
            palette: false,
            focused: None,
        }
    }
}

struct App {
    windows: Vec<Kept>,
    /// The window at hand, as the host said last.
    at: Option<Id>,
    /// Every window the host said, in order.
    told: Vec<Option<Id>>,
    /// Whether a window may close, and whether the application then lets go of what it kept for it.
    lets_go: bool,
    forgets: bool,
    /// Whether the run goes on without a window.
    stays: bool,
    /// The window the next press ends.
    ends: Option<Id>,
    drags: Vec<(Option<Id>, DragPhase)>,
    focus: Vec<(Option<Id>, bool)>,
    described: Cell<usize>,
    asked: Cell<usize>,
    redraw: Option<Redraw>,
    /// How often a wake was taken in, and what it changed.
    woken: usize,
    changed: Changed<Id>,
}

impl App {
    fn new() -> Self {
        Self {
            windows: vec![Kept::new(None, true)],
            at: None,
            told: Vec::new(),
            lets_go: true,
            forgets: true,
            stays: false,
            ends: None,
            drags: Vec::new(),
            focus: Vec::new(),
            described: Cell::new(0),
            asked: Cell::new(0),
            redraw: None,
            woken: 0,
            changed: Changed::All,
        }
    }

    fn open(&mut self, at: u8, seen: bool) {
        self.windows.push(Kept::new(Some(Window(at)), seen));
    }

    fn forget(&mut self, id: Id) {
        self.windows.retain(|one| one.id != Some(id));
    }

    /// Panics for a window the application let go of: the host must not speak of one.
    fn here(&mut self) -> &mut Kept {
        let at = self.at;
        self.windows
            .iter_mut()
            .find(|one| one.id == at)
            .expect("the host spoke of a window that is gone")
    }

    fn of(&self, id: Option<Id>) -> &Kept {
        self.windows.iter().find(|one| one.id == id).unwrap()
    }
}

impl Render for App {
    type Action = Id;

    fn mounted(&mut self, redraw: Redraw) {
        self.redraw = Some(redraw);
    }

    fn woken(&mut self) -> Changed<Id> {
        self.woken += 1;
        self.changed
    }

    /// Each file gets a window of its own.
    fn files_opened(&mut self, paths: &[PathBuf]) -> Changed<Id> {
        for _ in paths {
            let number = self.windows.len() as u8;
            self.open(number, true);
        }
        Changed::Nothing
    }

    fn windows(&self, windows: &mut Windows<Id>) {
        self.asked.set(self.asked.get() + 1);
        if self.stays {
            windows.keep_running();
        }
        for one in &self.windows {
            let Some(id) = one.id else { continue };
            let options = || {
                self.described.set(self.described.get() + 1);
                WindowOptions::new("Free").size(120., 80.)
            };
            if one.seen {
                windows.show(id, options);
            } else {
                windows.ready(id, options);
            }
        }
    }

    fn in_window(&mut self, window: Option<Id>) {
        self.told.push(window);
        self.at = window;
    }

    fn close_asked(&mut self) -> bool {
        if self.lets_go
            && self.forgets
            && let Some(id) = self.at
        {
            self.forget(id);
        }
        self.lets_go
    }

    fn render(&mut self, s: &mut Scene<Id>, bounds: Rect) -> Option<Duration> {
        let one = self.here();
        one.composed += 1;
        s.quad(bounds, 0., one.ink);
        s.control(Rect::new(0., 0., 40., 20.), Id::Button);
        s.control(Rect::new(50., 0., 20., 20.), Id::Grip);
        s.label(4., 60., 14., false, 0xffffff, "Free windows");
        if let Some(field) = &mut one.field {
            s.control(Rect::new(0., 30., 80., 20.), Id::Field);
            field.paint(s, Rect::new(0., 30., 80., 20.), 14., 0xffffff, 0, 0x335577);
        }
        if one.palette {
            s.satellite(
                Id::Palette,
                Rect::new(bounds.w, 0., 30., 30.),
                [0., 0., 0., 0.],
            );
        }
        one.delay
    }

    fn render_satellite(&mut self, _: Id, s: &mut Scene<Id>, at: Rect) -> Option<Duration> {
        let ink = self.here().ink ^ 0xffffff;
        s.quad(at, 0., ink);
        s.control(at, Id::Button);
        None
    }

    fn event(&mut self, target: Id, event: Event) -> bool {
        match (target, event) {
            (Id::Button, Event::Press) => {
                self.here().presses += 1;
                if let Some(id) = self.ends.take() {
                    self.forget(id);
                }
                true
            }
            (Id::Grip, Event::Drag(drag)) => {
                self.drags.push((self.at, drag.phase));
                true
            }
            (Id::Field, Event::Input(Input::Blur)) => true,
            _ => false,
        }
    }

    fn editor(&mut self) -> Option<(Id, &mut Editor)> {
        self.here().field.as_mut().map(|field| (Id::Field, field))
    }

    fn focus_changed(&mut self, focused: bool) -> bool {
        self.focus.push((self.at, focused));
        self.here().focused = Some(focused);
        true
    }
}

/// The application on a desktop that opens free windows, after its first frame.
fn host(app: App) -> Headless<App> {
    let mut host = Headless::new(app, 200, 100);
    let mut state = WindowState::new((200., 100.), 1.);
    state.windows = true;
    host.window(state);
    host.frame();
    host
}

fn opened(app: App) -> Vec<(Id, bool)> {
    host(app).windows()
}

#[test]
fn a_named_window_opens_with_a_size_and_a_scene_of_its_own_and_closes_when_it_is_named_no_more() {
    let mut app = App::new();
    app.open(1, true);
    app.windows[1].ink = 0x203040;
    let mut host = host(app);
    assert_eq!(host.windows(), [(Window(1), true)]);
    assert_eq!(host.pixels().len(), 200 * 100);
    assert_eq!(host.pixels()[99], 0x101010);
    assert!(host.turn_to(Some(Window(1))));
    assert_eq!(host.pixels().len(), 120 * 80);
    assert_eq!(host.pixels()[119], 0x203040);

    host.app_mut().open(2, true);
    host.frame();
    assert_eq!(host.windows(), [(Window(1), true), (Window(2), true)]);
    host.app_mut().forget(Window(1));
    host.frame();
    assert_eq!(host.windows(), [(Window(2), true)]);
    assert!(!host.turn_to(Some(Window(1))), "it is gone");
    assert!(host.turn_to(None) && !host.is_over());
}

#[test]
fn a_window_is_described_once_however_often_it_is_named() {
    let mut app = App::new();
    app.open(1, true);
    let mut host = host(app);
    for _ in 0..5 {
        host.frame();
    }
    assert_eq!(host.app().described.get(), 1);
    assert!(host.app().asked.get() >= 6);
}

#[test]
fn a_wake_is_taken_in_once_and_composes_what_it_changed() {
    let mut app = App::new();
    app.open(1, true);
    app.open(2, true);
    let mut host = host(app);
    let all = [None, Some(Window(1)), Some(Window(2))];
    let mut wake = |changed| {
        let before = all.map(|id| host.app().of(id).composed);
        host.app_mut().changed = changed;
        let redraw = host.app().redraw.clone().unwrap();
        redraw.request();
        redraw.request();
        host.frame();
        let after = all.map(|id| host.app().of(id).composed);
        let mut composed = [0; 3];
        for (at, one) in composed.iter_mut().enumerate() {
            *one = after[at] - before[at];
        }
        (composed, host.app().woken)
    };
    // `Headless::frame` composes the window at hand whatever is asked.
    assert_eq!(wake(Changed::All), ([1, 1, 1], 1));
    assert_eq!(wake(Changed::Window(Some(Window(2)))), ([1, 0, 1], 2));
    assert_eq!(wake(Changed::Window(None)), ([1, 0, 0], 3));
    assert_eq!(wake(Changed::Nothing), ([1, 0, 0], 4));
    // A name nobody has is no window.
    assert_eq!(wake(Changed::Window(Some(Window(9)))), ([1, 0, 0], 5));
    host.frame();
    assert_eq!(host.app().woken, 5, "a frame is no wake");
    assert!(!host.needs_frame());
}

#[test]
fn two_that_took_in_the_same_wake_changed_what_either_did() {
    use Changed::{All, Nothing};
    let (one, two, home) = (
        Changed::Window(Some(1)),
        Changed::Window(Some(2)),
        Changed::Window(None),
    );
    for (first, second, both) in [
        (Nothing, Nothing, Nothing),
        (Nothing, one, one),
        (one, one, one),
        (one, two, All),
        (one, home, All),
        (All, Nothing, All),
        (two, All, All),
    ] {
        assert_eq!(first.and(second), both);
        assert_eq!(second.and(first), both);
    }
}

#[test]
fn an_application_with_one_window_is_never_told_which() {
    let mut host = host(App::new());
    host.click(5., 5.);
    host.key(Keystroke::new(KeyValue::Named(NamedKey::Tab)));
    host.focus(true);
    host.focus(false);
    host.app().redraw.as_ref().unwrap().request();
    host.frame();
    assert!(host.app().told.is_empty());
    assert_eq!(host.app().of(None).presses, 1);
}

#[test]
fn a_desktop_that_opens_no_windows_is_given_none() {
    let mut app = App::new();
    app.open(1, true);
    let mut host = Headless::new(app, 200, 100);
    host.window(WindowState::new((200., 100.), 1.));
    host.frame();
    assert!(host.windows().is_empty());
    assert_eq!(host.app().described.get(), 0);
    assert!(host.app().told.is_empty() && !host.is_over());
}

#[test]
fn input_reaches_the_window_it_was_given_to_and_no_other() {
    let mut app = App::new();
    app.open(1, true);
    app.windows[0].field = Some(Editor::new(InputKind::Text, "a"));
    app.windows[1].field = Some(Editor::new(InputKind::Text, "b"));
    let mut host = host(app);
    host.turn_to(Some(Window(1)));
    host.click(5., 5.);
    host.type_text("x");
    assert_eq!(host.app().of(Some(Window(1))).presses, 1);
    assert_eq!(host.app().of(None).presses, 0);
    let text = |host: &Headless<App>, id| {
        let field = host.app().of(id).field.as_ref().unwrap();
        field.text().to_owned()
    };
    assert_eq!(text(&host, Some(Window(1))), "bx");
    assert_eq!(text(&host, None), "a");
    host.turn_to(None);
    host.type_text("y");
    assert_eq!(text(&host, None), "ay");
}

#[test]
fn a_drag_one_window_holds_goes_on_whatever_happens_in_another() {
    let mut app = App::new();
    app.open(1, true);
    let mut host = host(app);
    host.press(Pointer::Mouse, 55., 5.);
    host.move_to(Pointer::Mouse, 90., 40.);
    host.turn_to(Some(Window(1)));
    host.click(5., 5.);
    host.frame();
    host.turn_to(None);
    host.release(Pointer::Mouse, 95., 45.);
    let phases: Vec<_> = host
        .app()
        .drags
        .iter()
        .map(|(at, phase)| (*at, *phase))
        .collect();
    assert_eq!(phases.first(), Some(&(None, DragPhase::Start)));
    assert_eq!(phases.last(), Some(&(None, DragPhase::End)));
    assert!(
        phases
            .iter()
            .all(|(at, phase)| at.is_none() && *phase != DragPhase::Cancel)
    );
    assert_eq!(host.app().of(Some(Window(1))).presses, 1);
}

#[test]
fn a_consumed_event_asks_for_a_frame_of_its_window_and_a_wake_for_one_of_each() {
    let mut app = App::new();
    app.open(1, true);
    app.open(2, true);
    let mut host = host(app);
    let composed = |host: &Headless<App>| {
        let app = host.app();
        [None, Some(Window(1)), Some(Window(2))].map(|id| app.of(id).composed)
    };
    let before = composed(&host);
    host.turn_to(Some(Window(1)));
    host.click(5., 5.);
    // The window at hand is composed by every frame; the others only when they want one.
    host.turn_to(Some(Window(2)));
    assert!(host.needs_frame());
    host.frame();
    let after = composed(&host);
    assert_eq!(after[0], before[0], "nothing asked for the first");
    assert!(after[1] > before[1] && after[2] > before[2]);
    assert!(!host.needs_frame());
    host.app().redraw.as_ref().unwrap().request();
    assert!(host.needs_frame());
    host.frame();
    let woken = composed(&host);
    assert!(
        (0..3).all(|at| woken[at] > after[at]),
        "{after:?} {woken:?}"
    );
}

#[test]
fn the_earliest_deadline_of_all_windows_is_the_hosts() {
    let mut app = App::new();
    app.open(1, true);
    app.windows[0].delay = Some(Duration::from_millis(500));
    app.windows[1].delay = Some(Duration::from_millis(90));
    let mut host = host(app);
    assert_eq!(host.frame(), Some(Duration::from_millis(90)));
    let before = host.app().of(Some(Window(1))).composed;
    host.advance(Duration::from_millis(89));
    assert!(!host.needs_frame());
    host.advance(Duration::from_millis(1));
    assert!(host.needs_frame());
    host.frame();
    assert_eq!(host.app().of(Some(Window(1))).composed, before + 1);
}

#[test]
fn a_window_loses_the_keyboard_before_another_gains_it() {
    let mut app = App::new();
    app.open(1, true);
    let mut host = host(app);
    host.focus(true);
    // The system may say the gain first, or never the loss.
    host.turn_to(Some(Window(1)));
    host.focus(true);
    host.turn_to(None);
    host.focus(false);
    let free = Some(Window(1));
    assert_eq!(
        host.app().focus,
        [(None, true), (None, false), (free, true)],
        "one keyboard, and between the two nobody has it"
    );
}

#[test]
fn the_person_closes_a_window_only_if_the_application_lets_it_go() {
    let mut app = App::new();
    app.open(1, true);
    app.lets_go = false;
    let mut host = host(app);
    host.turn_to(Some(Window(1)));
    assert!(!host.close());
    assert!(host.needs_frame(), "it may have something to ask");
    host.frame();
    assert_eq!(host.windows(), [(Window(1), true)]);
    host.app_mut().lets_go = true;
    assert!(host.close());
    host.frame();
    assert!(host.windows().is_empty() && !host.is_over());
}

#[test]
fn a_window_that_closed_and_is_still_named_opens_again_only_after_it_was_not() {
    let mut app = App::new();
    app.open(1, true);
    app.forgets = false;
    let mut host = host(app);
    host.turn_to(Some(Window(1)));
    assert!(host.close());
    for _ in 0..3 {
        host.frame();
        assert!(host.windows().is_empty(), "it does not come back");
    }
    host.app_mut().forget(Window(1));
    host.frame();
    host.app_mut().open(1, true);
    host.frame();
    assert_eq!(
        host.windows(),
        [(Window(1), true)],
        "the name is free again"
    );
}

#[test]
fn nothing_is_said_of_a_window_that_closed_not_even_what_ended_in_it() {
    let mut app = App::new();
    app.open(1, true);
    let mut host = host(app);
    host.turn_to(Some(Window(1)));
    host.press(Pointer::Mouse, 55., 5.);
    host.move_to(Pointer::Mouse, 90., 40.);
    // `App::here` panics if the host speaks of a window the application let go of.
    assert!(host.close());
    host.frame();
    host.app_mut().open(2, true);
    host.frame();
    host.turn_to(Some(Window(2)));
    host.press(Pointer::Mouse, 55., 5.);
    host.app_mut().forget(Window(2));
    host.frame();
    assert!(
        host.app()
            .drags
            .iter()
            .all(|(_, phase)| *phase != DragPhase::Cancel),
        "{:?}",
        host.app().drags
    );
}

#[test]
fn nothing_is_said_of_a_window_in_the_turn_that_ended_it() {
    let mut app = App::new();
    app.open(1, true);
    app.open(2, true);
    app.windows[1].field = Some(Editor::new(InputKind::Text, ""));
    let mut host = host(app);
    let free = Some(Window(1));
    assert!(host.turn_to(free));
    host.focus(true);
    // `App::here` panics if the host speaks of a window the application let go of. This press ends its own window,
    // and all that follows was on its way before the host closed it.
    host.app_mut().ends = free;
    host.click(5., 5.);
    host.move_to(Pointer::Mouse, 60., 5.);
    host.click(5., 5.);
    host.type_text("a");
    host.wheel_by(5., 5., (0., 30.), true);
    host.focus(false);
    host.window(WindowState::new((50., 50.), 1.));
    assert!(!host.turn_to(free), "there is no such window any more");
    host.frame();
    assert_eq!(host.windows(), [(Window(2), true)]);

    // One window may end another, which has not been told either.
    assert!(host.turn_to(None));
    host.app_mut().ends = Some(Window(2));
    host.click(5., 5.);
    assert!(!host.turn_to(Some(Window(2))));
    host.frame();
    assert!(host.windows().is_empty() && !host.is_over());
}

#[test]
fn closing_one_closes_no_other_and_the_run_ends_with_the_last() {
    let mut app = App::new();
    app.open(1, true);
    app.open(2, true);
    let mut host = host(app);
    assert!(host.close(), "the window of the run");
    host.frame();
    assert_eq!(host.windows(), [(Window(1), true), (Window(2), true)]);
    assert!(!host.is_over() && !host.turn_to(None));
    host.app_mut().forget(Window(1));
    host.frame();
    assert!(!host.is_over());
    host.app_mut().forget(Window(2));
    host.frame();
    assert!(host.is_over() && host.windows().is_empty());
}

#[test]
fn a_window_named_as_the_last_one_closes_keeps_the_run() {
    let mut host = host(App::new());
    host.app_mut().open(1, true);
    assert!(host.close());
    host.frame();
    assert!(!host.is_over());
    assert_eq!(host.windows(), [(Window(1), true)]);
    host.click(5., 5.);
    assert_eq!(host.app().of(Some(Window(1))).presses, 1);
}

#[test]
fn a_run_begins_without_a_window_and_goes_on_without_one_for_as_long_as_the_application_says() {
    let mut app = App::new();
    app.windows.clear();
    app.stays = true;
    let mut host = Headless::without_window(app);
    assert_eq!(host.frame(), None);
    host.app().redraw.as_ref().unwrap().request();
    host.frame();
    assert_eq!(host.app().woken, 1, "it hears what it waits for");
    assert!(!host.is_over() && host.windows().is_empty() && !host.needs_frame());
    assert!(!host.turn_to(None), "there is no window of the run");

    for _ in 0..2 {
        host.app_mut().open(1, true);
        host.frame();
        assert_eq!(host.windows(), [(Window(1), true)]);
        assert_eq!(host.pixels().len(), 120 * 80, "as large as it is described");
        host.focus(true);
        host.click(5., 5.);
        assert_eq!(host.app().of(Some(Window(1))).presses, 1);
        assert!(host.close());
        host.frame();
        assert!(host.windows().is_empty() && !host.is_over() && !host.needs_frame());
    }
    host.app_mut().stays = false;
    host.frame();
    assert!(host.is_over());
    assert!(!host.app().told.contains(&None), "{:?}", host.app().told);
}

#[test]
fn files_are_opened_with_a_run_that_has_no_window() {
    let mut app = App::new();
    app.windows.clear();
    app.stays = true;
    let mut host = Headless::without_window(app);
    host.frame();
    assert_eq!(host.windows(), []);
    host.open_files(&[PathBuf::from("/one"), PathBuf::from("/two")]);
    host.frame();
    assert_eq!(host.windows(), [(Window(0), true), (Window(1), true)]);
}

#[test]
fn a_run_without_a_window_is_over_if_none_is_named() {
    let mut app = App::new();
    app.windows.clear();
    let mut host = Headless::without_window(app);
    host.frame();
    assert!(host.is_over());
}

#[test]
fn a_run_goes_on_after_its_own_window_closed_if_the_application_says_so() {
    let mut app = App::new();
    app.stays = true;
    let mut host = host(app);
    assert!(host.close());
    host.frame();
    assert!(!host.is_over() && host.windows().is_empty() && !host.turn_to(None));
    host.app_mut().open(1, true);
    host.frame();
    assert_eq!(host.windows(), [(Window(1), true)]);
    host.app_mut().stays = false;
    host.app_mut().forget(Window(1));
    host.frame();
    assert!(host.is_over());
}

#[test]
fn a_ready_window_is_composed_once_shown_finished_and_keeps_the_run() {
    let mut app = App::new();
    app.open(1, false);
    app.windows[1].delay = Some(Duration::from_millis(10));
    let mut host = host(app);
    let free = Some(Window(1));
    assert_eq!(host.windows(), [(Window(1), false)]);
    assert_eq!(host.app().of(free).composed, 1);
    host.app().redraw.as_ref().unwrap().request();
    host.advance(Duration::from_secs(1));
    host.frame();
    assert_eq!(host.app().of(free).composed, 1, "nobody sees it");

    assert!(host.close(), "the window of the run");
    host.frame();
    assert!(!host.is_over(), "a ready window is a window");
    host.app_mut()
        .windows
        .iter_mut()
        .for_each(|one| one.seen = true);
    host.frame();
    assert_eq!(host.windows(), [(Window(1), true)]);
    assert!(host.app().of(free).composed > 1, "it moves again");
    host.app_mut()
        .windows
        .iter_mut()
        .for_each(|one| one.seen = false);
    host.frame();
    assert_eq!(host.windows(), [(Window(1), false)], "and is hidden again");
}

#[test]
fn a_name_given_twice_is_one_window() {
    let mut app = App::new();
    app.open(1, false);
    app.open(1, true);
    assert_eq!(opened(app), [(Window(1), true)]);
}

#[test]
fn a_satellite_stands_against_the_window_that_named_it() {
    let mut app = App::new();
    app.open(1, true);
    app.windows[1].palette = true;
    let mut host = host(app);
    assert!(host.satellite(Id::Palette).is_none());
    host.turn_to(Some(Window(1)));
    let mut state = WindowState::new((120., 80.), 1.);
    state.satellites = true;
    host.window(state);
    host.frame();
    assert!(host.satellite(Id::Palette).is_some());
    host.click(130., 10.);
    assert_eq!(host.app().of(Some(Window(1))).presses, 1);
    host.turn_to(None);
    assert!(host.satellite(Id::Palette).is_none());
}

#[test]
fn windows_show_the_pixels_each_would_show_alone() {
    let mut app = App::new();
    app.open(1, true);
    app.windows[1].ink = 0x405060;
    let mut host = host(app);
    host.turn_to(Some(Window(1)));
    let beside = host.pixels().to_vec();
    let mut alone = App::new();
    alone.windows[0].ink = 0x405060;
    let mut alone = Headless::new(alone, 120, 80);
    alone.frame();
    assert!(beside == alone.pixels());
}
