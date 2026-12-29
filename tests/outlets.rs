//! Windows that an outlet shows in the desktop's place (D-0052), through the public window-free host.
#![cfg(not(target_os = "android"))]

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};
use xen::{
    Act, Changed, Cursor, Did, DragPhase, Editor, Event, Headless, Input, InputKind, KeyValue,
    Keystroke, Modifiers, NamedKey, Outlet, OutletFrame, OutletView, OutletWaker, OwnedKey,
    Painting, Paste, Pointer, PointerButton, Rect, Redraw, Render, ResizeEdge, Scene, Scroll,
    WindowCommand, WindowLevel, WindowOptions, WindowState, Windows, clipboard,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Id {
    Window(u8),
    Row(u32),
    List,
    Field,
    Behind,
    Grid,
}
use Id::Window;

/// What an outlet was told, as its other side sees it.
#[derive(Clone, Default)]
struct Told {
    number: u64,
    size: (f32, f32),
    scale: f32,
    texts: String,
    caret: Option<Rect>,
    /// Which field is written in, and whether it takes a password.
    field: (u32, bool),
    cursor: Cursor,
}

/// The other side of an outlet: a test looks, waits and does things here.
#[derive(Default)]
struct Far {
    view: Option<OutletView>,
    busy: bool,
    acts: VecDeque<Act>,
    shown: Vec<Told>,
    copied: Vec<String>,
    asked: Vec<WindowCommand>,
    pastes: Vec<Paste>,
    titles: Vec<String>,
    waker: Option<OutletWaker>,
    opened: usize,
    dropped: usize,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Far>>);

impl Shared {
    fn far(&self) -> std::sync::MutexGuard<'_, Far> {
        self.0.lock().unwrap()
    }
    fn wake(&self) {
        let waker = self.far().waker.clone();
        waker.expect("the window is open").wake();
    }
    fn look(&self, width: f32, height: f32, scale: f32) {
        self.far().view = Some(OutletView::new((width, height), scale));
        self.wake();
    }
    /// Does something to the frame that was shown last.
    fn act(&self, did: Did) {
        let frame = self.last().number;
        self.act_on(frame, did);
    }
    fn act_on(&self, frame: u64, did: Did) {
        self.far().acts.push_back(Act { frame, did });
        self.wake();
    }
    fn button(&self, frame: u64, pressed: bool, point: (f32, f32)) {
        self.act_on(
            frame,
            Did::Button {
                pointer: Pointer::Mouse,
                button: PointerButton::Primary,
                pressed,
                point,
            },
        );
    }
    fn click_on(&self, frame: u64, point: (f32, f32)) {
        self.button(frame, true, point);
        self.button(frame, false, point);
    }
    fn click(&self, point: (f32, f32)) {
        self.click_on(self.last().number, point);
    }
    fn key(&self, key: OwnedKey, text: Option<&str>) {
        for pressed in [true, false] {
            self.act(Did::Key {
                key: key.clone(),
                text: text.map(str::to_owned),
                code: None,
                repeat: false,
                pressed,
            });
        }
    }
    fn last(&self) -> Told {
        self.far().shown.last().cloned().expect("a frame was shown")
    }
    fn frames(&self) -> usize {
        self.far().shown.len()
    }
}

struct Line(Shared);

impl Drop for Line {
    fn drop(&mut self) {
        self.0.far().dropped += 1;
    }
}

impl Outlet<Id> for Line {
    fn view(&mut self) -> Option<OutletView> {
        self.0.far().view
    }
    fn ready(&mut self) -> bool {
        !self.0.far().busy
    }
    fn next(&mut self) -> Option<Act> {
        self.0.far().acts.pop_front()
    }
    fn show(&mut self, frame: OutletFrame<'_, Id>) {
        let mut painting = Painting::default();
        painting.take(frame.scene);
        self.0.far().shown.push(Told {
            number: frame.number,
            size: painting.size,
            scale: frame.scene.system_scale,
            texts: painting.text,
            caret: frame.caret,
            field: (frame.field, frame.secret),
            cursor: frame.cursor,
        });
    }
    fn titled(&mut self, title: &str) {
        self.0.far().titles.push(title.to_owned());
    }
    fn copied(&mut self, text: &str) -> bool {
        self.0.far().copied.push(text.to_owned());
        true
    }
    fn asked(&mut self, command: WindowCommand) {
        self.0.far().asked.push(command);
    }
    fn paste(&mut self, asked: Paste) {
        let mut far = self.0.far();
        far.pastes.push(asked);
        far.asked.push(match asked.primary {
            true => WindowCommand::PastePrimary,
            false => WindowCommand::Paste,
        });
    }
}

/// Where a window of the application is wanted.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Away,
    Desktop,
}

/// A list of rows, a field, and what a press on a row does.
struct App {
    away: Shared,
    lent: Option<Place>,
    /// The window at hand, and how often each was composed: the one of the run and the lent one.
    at: Option<Id>,
    composed: [usize; 2],
    rows: Vec<u32>,
    pressed: Vec<(Option<Id>, u32)>,
    /// A press on a row takes it away.
    takes: bool,
    modal: bool,
    /// A layer lies over everything and lets nothing through.
    inert: bool,
    /// Something in the first row takes gestures.
    canvas: Option<Id>,
    gestures: Vec<(Id, Event)>,
    list: bool,
    scrolled: Vec<Scroll>,
    field: Editor,
    typing: bool,
    /// The window of the run has a field of its own.
    home_field: Editor,
    home_typing: bool,
    states: Vec<(Option<Id>, WindowState)>,
    focus: Vec<(Option<Id>, bool)>,
    drags: Vec<DragPhase>,
    drag: bool,
    copies: bool,
    command: Option<WindowCommand>,
    title: Option<String>,
    ends: bool,
    wide: Option<f32>,
    redraw: Option<Redraw>,
    delay: Option<Duration>,
    satellites: usize,
}

impl App {
    fn new(away: &Shared) -> Self {
        Self {
            away: away.clone(),
            lent: Some(Place::Away),
            at: None,
            composed: [0; 2],
            rows: (1..=4).collect(),
            pressed: Vec::new(),
            takes: false,
            modal: false,
            inert: false,
            canvas: None,
            gestures: Vec::new(),
            list: false,
            scrolled: Vec::new(),
            field: Editor::new(InputKind::Text, ""),
            typing: false,
            home_field: Editor::new(InputKind::Text, ""),
            home_typing: false,
            states: Vec::new(),
            focus: Vec::new(),
            drags: Vec::new(),
            drag: false,
            copies: false,
            command: None,
            title: None,
            ends: false,
            wide: None,
            redraw: None,
            delay: None,
            satellites: 0,
        }
    }

    fn state(&self) -> WindowState {
        self.states
            .iter()
            .rev()
            .find(|(id, _)| *id == Some(Window(1)))
            .expect("the lent window has a state")
            .1
    }

    fn is_lent(&self) -> bool {
        assert!(
            self.at.is_none() || self.lent.is_some(),
            "the host spoke of a window that is gone"
        );
        self.at.is_some()
    }
}

/// The place of the `at`th row.
fn row(at: usize) -> (f32, f32) {
    (50., 20. * at as f32 + 10.)
}

impl Render for App {
    type Action = Id;

    fn mounted(&mut self, redraw: Redraw) {
        self.redraw = Some(redraw);
    }

    fn woken(&mut self) -> Changed<Id> {
        if self.copies {
            clipboard::write("done meanwhile");
        }
        Changed::All
    }

    fn windows(&self, windows: &mut Windows<Id>) {
        match self.lent {
            Some(Place::Away) => windows.through(Window(1), |waker| {
                let mut far = self.away.far();
                far.opened += 1;
                far.waker = Some(waker);
                Box::new(Line(self.away.clone()))
            }),
            Some(Place::Desktop) => {
                windows.show(Window(1), || WindowOptions::new("Home").size(140., 90.));
            }
            None => {}
        }
    }

    fn in_window(&mut self, window: Option<Id>) {
        self.at = window;
    }

    fn window_changed(&mut self, state: &WindowState) -> bool {
        self.states.push((self.at, *state));
        false
    }

    fn focus_changed(&mut self, focused: bool) -> bool {
        self.focus.push((self.at, focused));
        true
    }

    fn ui_scale(&self, _width: f32, _height: f32) -> f32 {
        if self.at.is_some() {
            self.wide.unwrap_or(1.)
        } else {
            1.
        }
    }

    fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.at.and(self.command.take())
    }

    fn take_window_title(&mut self) -> Option<String> {
        self.at.and(self.title.take())
    }

    fn editor(&mut self) -> Option<(Id, &mut Editor)> {
        if self.is_lent() {
            self.typing.then_some((Id::Field, &mut self.field))
        } else {
            self.home_typing
                .then_some((Id::Field, &mut self.home_field))
        }
    }

    fn key(&mut self, stroke: &Keystroke) -> bool {
        if stroke.key == KeyValue::Named(NamedKey::F1) {
            return clipboard::write("from a key");
        }
        if stroke.key == KeyValue::Named(NamedKey::F2) {
            let read = clipboard::read();
            return self.pasted(&read.unwrap_or_default());
        }
        if stroke.key == KeyValue::Named(NamedKey::F3) {
            assert!(clipboard::read_files().is_none());
            assert!(!clipboard::has_files() && !clipboard::can_cut_files());
            assert!(!clipboard::write_files(&[std::env::temp_dir()], false));
            return true;
        }
        false
    }

    fn pasted(&mut self, text: &str) -> bool {
        self.field = Editor::new(InputKind::Text, text);
        true
    }

    fn event(&mut self, target: Id, event: Event) -> bool {
        let lent = self.is_lent();
        match (target, event) {
            (Id::Row(row), Event::Drag(drag)) if self.drag => {
                let _ = row;
                self.drags.push(drag.phase);
                true
            }
            (Id::Row(row), Event::Press) => {
                self.pressed.push((self.at, row));
                if self.takes {
                    self.rows.retain(|one| *one != row);
                }
                if self.copies {
                    clipboard::write("from a press");
                }
                if self.ends {
                    self.lent = None;
                }
                true
            }
            (Id::List, Event::Scroll(by)) => {
                self.scrolled.push(by);
                true
            }
            (id, event @ (Event::Pinch { .. } | Event::Rotate { .. })) => {
                self.gestures.push((id, event));
                true
            }
            (Id::Field, Event::Input(Input::Blur)) => {
                if lent {
                    self.typing = false;
                } else {
                    self.home_typing = false;
                }
                true
            }
            (Id::Field, Event::Input(_)) => true,
            _ => false,
        }
    }

    fn render(&mut self, scene: &mut Scene<Id>, bounds: Rect) -> Option<Duration> {
        let lent = self.is_lent();
        self.composed[usize::from(lent)] += 1;
        if !lent {
            if self.home_typing {
                let area = Rect::new(0., 0., bounds.w, 20.);
                self.home_field
                    .paint(scene, area, 14., 0xffffff, 0, 0x335577);
            }
            scene.control(Rect::new(0., 0., 10., 10.), Id::Row(100));
            return None;
        }
        if self.list {
            scene.on_scroll(bounds, Id::List);
        }
        for (at, id) in self.rows.iter().enumerate() {
            let area = Rect::new(0., 20. * at as f32, bounds.w, 20.);
            scene.label(2., area.y + 4., 12., false, 0xffffff, &format!("row {id}"));
            scene.control(area, Id::Row(*id));
            scene.cursor(area, Cursor::Pointer);
        }
        if self.typing {
            let area = Rect::new(0., bounds.h - 20., bounds.w, 20.);
            self.field.paint(scene, area, 14., 0xffffff, 0, 0x335577);
        }
        if let Some(id) = self.canvas {
            scene.on_gesture(Rect::new(0., 0., bounds.w, 20.), id);
        }
        if self.modal {
            scene.modal(|scene| scene.control(Rect::new(0., 0., 10., 5.), Id::Behind));
        }
        if self.inert {
            scene.inert(bounds, |scene| scene.veil(bounds, 0., 0, 0.5));
        }
        if self.satellites > 0 {
            scene.satellite(Id::Grid, Rect::new(bounds.w, 0., 40., 40.), [0.; 4]);
        }
        self.delay
    }

    fn render_satellite(
        &mut self,
        _id: Id,
        _scene: &mut Scene<Id>,
        _bounds: Rect,
    ) -> Option<Duration> {
        self.satellites += 1;
        None
    }
}

/// The application with its lent window open and nobody looking.
fn open() -> (Headless<App>, Shared) {
    let away = Shared::default();
    let mut host = Headless::new(App::new(&away), 200, 120);
    host.frame();
    assert_eq!(away.far().opened, 1);
    (host, away)
}

/// The same with somebody looking at `100` by `100`.
fn seen() -> (Headless<App>, Shared) {
    let (mut host, away) = open();
    away.look(100., 100., 1.);
    host.frame();
    assert_eq!(away.frames(), 1);
    (host, away)
}

#[test]
fn a_window_nobody_looks_at_is_composed_for_nobody() {
    let (mut host, away) = open();
    assert_eq!(host.app().composed, [1, 0]);
    assert!(
        host.app()
            .states
            .iter()
            .all(|(id, _)| *id != Some(Window(1))),
        "it has no size yet"
    );
    // The application asks for frames meanwhile: its own window has them.
    host.app().redraw.clone().unwrap().request();
    host.frame();
    assert_eq!(host.app().composed, [2, 0]);
    assert!(!host.needs_frame(), "nothing waits for whoever may come");

    away.look(120., 80., 1.5);
    assert!(host.needs_frame());
    host.frame();
    // `Headless::frame` always composes the window at hand.
    assert_eq!(host.app().composed, [3, 1]);
    let told = away.last();
    assert_eq!((told.number, told.size, told.scale), (1, (120., 80.), 1.5));
    assert_eq!(told.texts, "row 1row 2row 3row 4");
    let state = host.app().state();
    assert_eq!((state.size, state.scale), ((120., 80.), 1.5));
    assert!(state.visible && !state.focused);
    assert!(
        !(state.satellites || state.windows || state.carry),
        "what is the desktop's is not there"
    );

    away.far().view = None;
    away.wake();
    host.frame();
    assert!(!host.app().state().visible);
    host.app().redraw.clone().unwrap().request();
    host.frame();
    assert_eq!(away.frames(), 1);
    assert!(!host.needs_frame());
    // Whoever comes back sees what it is by then.
    host.app_mut().rows = vec![9];
    away.look(120., 80., 1.5);
    host.frame();
    assert_eq!((away.frames(), away.last().texts), (2, "row 9".to_owned()));
}

#[test]
fn a_size_no_window_can_have_is_nobody_looking() {
    let (mut host, away) = open();
    for (width, height, scale) in [
        (f32::NAN, 100., 1.),
        (100., f32::INFINITY, 1.),
        (100., 100., 0.),
        (100., 100., -1.),
        (0., 100., 1.),
        (100., 100., f32::NAN),
        (40_000., 100., 2.),
    ] {
        away.look(width, height, scale);
        host.frame();
        assert_eq!(away.frames(), 0, "{width} by {height} at {scale}");
    }
}

#[test]
fn a_frame_waits_until_it_is_taken_and_shows_the_newest() {
    let (mut host, away) = seen();
    away.far().busy = true;
    for rows in 1..4 {
        host.app_mut().rows = (1..=rows).collect();
        host.app().redraw.clone().unwrap().request();
        host.frame();
    }
    assert_eq!(away.frames(), 1);
    assert!(!host.needs_frame(), "it is not composed to be thrown away");
    let composed = host.app().composed[1];
    away.far().busy = false;
    away.wake();
    host.frame();
    assert_eq!(
        (away.frames(), away.last().number, away.last().texts),
        (2, 2, "row 1row 2row 3".to_owned())
    );
    assert_eq!(host.app().composed[1], composed + 1);
    // Ready again with nothing to show is no reason for a frame.
    away.wake();
    host.frame();
    assert_eq!(away.frames(), 2);
}

#[test]
fn what_a_person_does_there_goes_the_way_of_every_input() {
    let (mut host, away) = seen();
    away.act(Did::Moved {
        pointer: Pointer::Mouse,
        point: row(1),
    });
    host.frame();
    assert_eq!(away.last().cursor, Cursor::Pointer);
    away.click(row(1));
    host.frame();
    assert_eq!(host.app().pressed, [(Some(Window(1)), 2)]);

    host.app_mut().list = true;
    host.app().redraw.clone().unwrap().request();
    host.frame();
    away.act(Did::Wheel {
        point: row(0),
        delta: (0., 2.),
        precise: false,
    });
    away.act(Did::Wheel {
        point: row(0),
        delta: (0., 30.),
        precise: true,
    });
    host.frame();
    assert_eq!(
        host.app().scrolled,
        [Scroll::Lines(2.), Scroll::Pixels(30.)]
    );

    host.app_mut().typing = true;
    away.act(Did::Focused(true));
    host.frame();
    assert_eq!(host.app().focus, [(Some(Window(1)), true)]);
    let caret = away.last().caret.expect("a field has the keyboard");
    assert!(caret.y >= 80. && caret.h > 0.);
    away.key(OwnedKey::Character("a".into()), Some("a"));
    away.act(Did::Composing("ni".into()));
    away.act(Did::Composed("你".into()));
    host.frame();
    assert_eq!(host.app().field.text(), "a你");
    assert_eq!(away.last().texts, "row 1row 2row 3row 4a你");

    // Held keys are what that person holds, and not what is held at the desktop.
    away.act(Did::Modifiers(Modifiers::CONTROL));
    away.key(OwnedKey::Character("a".into()), None);
    away.act(Did::Modifiers(Modifiers::default()));
    away.key(OwnedKey::Named(NamedKey::Backspace), None);
    host.frame();
    assert_eq!(host.app().field.text(), "", "all of it was selected");
}

#[test]
fn whoever_shows_a_window_is_told_that_its_field_takes_a_password() {
    let (mut host, away) = seen();
    assert_eq!(away.last().field, (0, false), "there is none");
    host.app_mut().typing = true;
    away.act(Did::Focused(true));
    let mut told = |kind, secret| {
        host.app_mut().field.kind = kind;
        host.app_mut().field.secret = secret;
        host.app().redraw.clone().unwrap().request();
        host.frame();
        away.last().field
    };
    let (text, no) = told(InputKind::Text, false);
    assert!(text > 0 && !no);
    // It is the same field, and nothing that was being composed is to go on in a password.
    let (password, yes) = told(InputKind::Password, false);
    assert!(password != text && yes);
    assert_eq!(told(InputKind::Password, false), (password, true));
    let (direct, no) = told(InputKind::Direct, false);
    assert!(direct != password && !no);
    // A terminal says when it is asked for one, and nobody else is heard on that.
    let (asked, yes) = told(InputKind::Direct, true);
    assert!(asked != direct && yes);
    assert!(!told(InputKind::Text, true).1);
}

#[test]
fn all_that_was_done_meanwhile_is_shown_by_one_frame() {
    let (mut host, away) = seen();
    host.app_mut().typing = true;
    for letter in ["o", "n", "e"] {
        away.key(OwnedKey::Character(letter.into()), Some(letter));
    }
    host.frame();
    assert_eq!(away.frames(), 2);
    assert!(away.last().texts.ends_with("one"));
}

#[test]
fn a_press_meets_what_the_person_saw() {
    let (mut host, away) = seen();
    let saw = away.last().number;
    // Another row comes to stand first, while the press is on its way.
    host.app_mut().rows = vec![7, 1, 2, 3, 4];
    host.app().redraw.clone().unwrap().request();
    host.frame();
    assert_eq!(away.last().number, saw + 1);
    away.click_on(saw, row(0));
    host.frame();
    assert_eq!(host.app().pressed, [(Some(Window(1)), 1)]);
    // Pressed again in the same picture, it is the same row again.
    away.click_on(saw, row(0));
    away.click_on(away.last().number, row(0));
    host.frame();
    let rows: Vec<_> = host.app().pressed.iter().map(|(_, row)| *row).collect();
    assert_eq!(rows, [1, 1, 7]);
}

#[test]
fn what_is_no_longer_offered_is_not_pressed_whatever_was_seen() {
    let (mut host, away) = seen();
    let saw = away.last().number;
    host.app_mut().takes = true;
    // Both presses were on the first row. After the first it is gone, and the second takes no other.
    away.click_on(saw, row(0));
    away.click_on(saw, row(0));
    host.frame();
    assert_eq!(host.app().pressed.len(), 1);
    assert_eq!(host.app().rows, [2, 3, 4]);
    away.click_on(saw, row(0));
    host.frame();
    assert_eq!(host.app().rows, [2, 3, 4]);

    // A layer that takes everything else away takes it from an older picture too.
    let saw = away.last().number;
    host.app_mut().modal = true;
    host.app().redraw.clone().unwrap().request();
    host.frame();
    away.click_on(saw, row(1));
    host.frame();
    assert_eq!(host.app().rows, [2, 3, 4]);
    // The same if it was not even shown yet.
    host.app_mut().modal = false;
    host.app().redraw.clone().unwrap().request();
    host.frame();
    away.far().busy = true;
    host.app_mut().modal = true;
    host.app().redraw.clone().unwrap().request();
    host.frame();
    away.click(row(1));
    host.frame();
    assert_eq!(host.app().rows, [2, 3, 4]);
}

#[test]
fn a_picture_of_long_ago_or_never_shown_is_pressed_nowhere() {
    let (mut host, away) = seen();
    let first = away.last().number;
    for _ in 0..4 {
        host.app().redraw.clone().unwrap().request();
        host.frame();
    }
    assert_eq!(away.last().number, first + 4);
    for wrong in 0..4 {
        let last = away.last().number;
        let frame = [0, last - 4, last + 1, u64::MAX][wrong];
        away.click_on(frame, row(0));
        host.frame();
        assert_eq!(host.app().pressed, [], "frame {frame} after {last}");
    }
    away.click_on(away.last().number - 3, row(0));
    host.frame();
    assert_eq!(host.app().pressed.len(), 1);
}

#[test]
fn a_press_ends_whichever_picture_its_end_was_seen_in() {
    let (mut host, away) = seen();
    host.app_mut().drag = true;
    away.button(away.last().number, true, row(0));
    host.frame();
    // The button came up in a picture nobody has any more.
    away.button(0, false, row(2));
    host.frame();
    assert_eq!(host.app().drags, [DragPhase::Start, DragPhase::End]);

    host.app_mut().drag = false;
    away.button(away.last().number, true, row(0));
    away.button(0, false, row(0));
    host.frame();
    assert_eq!(
        host.app().pressed,
        [(Some(Window(1)), 1)],
        "the row that was pressed is still under it"
    );
}

#[test]
fn whoever_goes_holds_nothing_any_more() {
    let (mut host, away) = seen();
    host.app_mut().drag = true;
    away.act(Did::Focused(true));
    away.button(away.last().number, true, row(0));
    host.frame();
    away.far().view = None;
    away.wake();
    host.frame();
    assert_eq!(host.app().drags, [DragPhase::Start, DragPhase::Cancel]);
    assert_eq!(
        host.app().focus,
        [(Some(Window(1)), true), (Some(Window(1)), false)]
    );
}

#[test]
fn the_keyboard_there_is_not_the_one_at_the_desktop() {
    let (mut host, away) = seen();
    host.focus(true);
    host.app_mut().home_typing = true;
    host.app_mut().typing = true;
    host.frame();
    away.act(Did::Focused(true));
    away.key(OwnedKey::Character("x".into()), Some("x"));
    host.frame();
    assert_eq!(
        host.app().focus,
        [(None, true), (Some(Window(1)), true)],
        "the window at the desktop did not lose its own"
    );
    host.type_text("y");
    assert_eq!(host.app().home_field.text(), "y");
    assert_eq!(host.app().field.text(), "x");
    // And the other way round.
    host.focus(false);
    host.focus(true);
    host.frame();
    away.key(OwnedKey::Character("z".into()), Some("z"));
    host.frame();
    assert_eq!(host.app().field.text(), "xz");
}

#[test]
fn a_window_elsewhere_cannot_reach_files_even_during_a_key() {
    let (mut host, away) = seen();
    let paths = [std::env::temp_dir().join("here")];
    assert!(clipboard::write_files(&paths, true));
    away.click(row(0));
    away.key(OwnedKey::Named(NamedKey::F3), None);
    host.frame();
    assert!(away.far().asked.is_empty() && away.far().copied.is_empty());
    assert!(host.turn_to(Some(Window(1))));
    assert!(clipboard::read_files().is_none());
    assert!(!clipboard::write_files(&paths, false));
    assert!(host.turn_to(None));
    let files = clipboard::read_files().unwrap();
    assert_eq!(files.paths, paths);
    assert!(files.cut);
}

#[test]
fn what_is_copied_and_pasted_there_stays_there() {
    let (mut host, away) = seen();
    assert!(clipboard::write("of the desktop"));
    host.app_mut().copies = true;
    away.click(row(0));
    away.key(OwnedKey::Named(NamedKey::F1), None);
    host.frame();
    assert_eq!(away.far().copied, ["from a press", "from a key"]);
    assert_eq!(clipboard::read().as_deref(), Some("of the desktop"));

    away.key(OwnedKey::Named(NamedKey::F2), None);
    host.frame();
    assert_eq!(
        host.app().field.text(),
        "",
        "the desktop's clipboard is not read for it"
    );
    // They are asked for theirs, and it comes when it comes.
    assert_eq!(away.far().asked, [WindowCommand::Paste]);
    let asked = away.far().pastes.pop();
    assert!(asked.is_some());
    away.act(Did::Pasted {
        text: "of the other side".into(),
        asked,
    });
    host.frame();
    assert_eq!(host.app().field.text(), "of the other side");

    // At hand and with nobody doing anything, it reaches neither.
    assert!(host.turn_to(Some(Window(1))));
    assert_eq!(clipboard::read(), None);
    assert!(!clipboard::write("behind a back"));
    assert!(!clipboard::has_primary() && !clipboard::write_primary("selected"));
    assert_eq!(away.far().copied.len(), 2);
    assert_eq!(away.far().asked.len(), 1);
    assert!(host.turn_to(None));
    assert_eq!(clipboard::read().as_deref(), Some("of the desktop"));
    assert!(host.turn_to(Some(Window(1))));
    drop(host);
    assert_eq!(clipboard::read().as_deref(), Some("of the desktop"));
}

#[test]
fn every_host_of_a_thread_has_the_clipboard_of_its_own_window() {
    let (mut host, away) = seen();
    assert!(host.turn_to(Some(Window(1))));
    // Another application, whose window is on this desktop.
    let mut other = Headless::new(App::new(&Shared::default()), 200, 120);
    other.app_mut().copies = true;
    other.app().redraw.clone().unwrap().request();
    other.frame();
    assert!(away.far().copied.is_empty(), "{:?}", away.far().copied);
    assert_eq!(clipboard::read().as_deref(), Some("done meanwhile"));
    // And the first has that of its outlet again.
    host.frame();
    assert_eq!(clipboard::read(), None);
}

#[test]
fn a_pointer_that_moves_there_composes_no_other_window() {
    let (mut host, away) = seen();
    let before = host.app().composed;
    for at in 0..5 {
        away.act(Did::Moved {
            pointer: Pointer::Mouse,
            point: (at as f32 * 10., 5.),
        });
        host.frame();
    }
    let after = host.app().composed;
    // `Headless::frame` composes the window at hand by itself, once each time.
    assert_eq!(after[0], before[0] + 5);
    assert!(
        after[1] <= before[1] + 2,
        "the row under it is lit once: {after:?}"
    );
    // The application itself asks for all of them.
    host.app().redraw.clone().unwrap().request();
    host.frame();
    assert_eq!(host.app().composed, [after[0] + 1, after[1] + 1]);
}

#[test]
fn a_window_is_shown_elsewhere_by_naming_it_so() {
    let (mut host, away) = seen();
    let mut desktop = WindowState::new((200., 120.), 1.);
    desktop.windows = true;
    host.window(desktop);
    host.app_mut().typing = true;
    away.key(OwnedKey::Character("k".into()), Some("k"));
    host.frame();

    host.app_mut().lent = Some(Place::Desktop);
    host.frame();
    assert_eq!(away.far().dropped, 1, "nobody is shown it there any more");
    assert_eq!(host.windows(), [(Window(1), true)]);
    assert!(host.turn_to(Some(Window(1))));
    host.frame();
    let mut painting = Painting::default();
    painting.take(host.scene());
    assert_eq!(painting.size, (140., 90.), "the size it opens with there");
    assert_eq!(
        host.app().field.text(),
        "k",
        "what the application has is its own"
    );
    host.click(row(0).0, row(0).1);
    assert_eq!(host.app().pressed.len(), 1);
    assert!(host.turn_to(None));

    host.app_mut().lent = Some(Place::Away);
    host.frame();
    assert_eq!(away.far().opened, 2);
    assert_eq!(away.far().dropped, 1);
    let told = away.last();
    assert_eq!((told.number, told.size), (1, (100., 100.)));
    away.click(row(1));
    host.frame();
    assert_eq!(host.app().pressed.last(), Some(&(Some(Window(1)), 2)));
}

#[test]
fn of_a_window_that_ends_nothing_more_is_said() {
    let (mut host, away) = seen();
    host.app_mut().ends = true;
    let frame = away.last().number;
    // `App::is_lent` panics if any of what follows the first press is told.
    away.click_on(frame, row(0));
    away.click_on(frame, row(1));
    away.act(Did::Focused(true));
    away.key(OwnedKey::Named(NamedKey::F1), None);
    host.frame();
    assert_eq!(host.app().pressed.len(), 1);
    assert_eq!(away.far().dropped, 1);
    assert_eq!(host.windows(), []);
    away.wake();
    host.frame();
    assert_eq!(away.frames(), 1);
}

#[test]
fn a_run_is_over_with_its_last_window_on_the_desktop() {
    // Somebody elsewhere looks on, and nobody here could see it or close it any more.
    let (mut host, away) = seen();
    assert!(host.close());
    host.frame();
    assert!(host.is_over());
    away.act(Did::Focused(true));
    drop(host);
    assert_eq!(away.far().dropped, 1);
    // One that the application moves to the desktop in the same turn is one to go on with.
    let (mut host, away) = seen();
    let mut desktop = WindowState::new((200., 120.), 1.);
    desktop.windows = true;
    host.window(desktop);
    host.app_mut().lent = Some(Place::Desktop);
    assert!(host.close());
    host.frame();
    assert!(!host.is_over());
    assert_eq!(host.windows(), [(Window(1), true)]);
    assert_eq!(away.far().dropped, 1);
    assert!(host.turn_to(Some(Window(1))) && host.close());
    host.frame();
    assert!(host.is_over());
}

#[test]
fn what_lies_under_a_shield_is_not_pressed_by_somebody_who_saw_it_before() {
    let (mut host, away) = seen();
    let saw = away.last().number;
    host.app_mut().inert = true;
    host.app().redraw.clone().unwrap().request();
    host.frame();
    assert_eq!(away.last().number, saw + 1);
    away.click_on(saw, row(0));
    away.click(row(0));
    host.frame();
    assert!(host.app().pressed.is_empty(), "{:?}", host.app().pressed);
    host.app_mut().inert = false;
    host.app().redraw.clone().unwrap().request();
    host.frame();
    away.click_on(saw, row(0));
    host.frame();
    assert_eq!(host.app().pressed, [(Some(Window(1)), 1)]);
}

#[test]
fn a_gesture_meets_what_the_person_saw() {
    use xen::GesturePhase::{End, Start, Update};
    let (mut host, away) = seen();
    let paint = |host: &mut Headless<App>, canvas: Option<Id>| {
        host.app_mut().canvas = canvas;
        host.app().redraw.clone().unwrap().request();
        host.frame();
    };
    paint(&mut host, Some(Id::Grid));
    let saw = away.last().number;
    away.act(Did::Moved {
        pointer: Pointer::Mouse,
        point: row(0),
    });
    let told = |host: &mut Headless<App>, frame: u64| {
        for (change, phase) in [(0., Start), (0.5, Update), (0., End)] {
            away.act_on(frame, Did::Pinched(change, phase));
            away.act_on(frame, Did::Turned(change, phase));
        }
        host.frame();
        let told = std::mem::take(&mut host.app_mut().gestures);
        told.into_iter().map(|(id, _)| id).collect::<Vec<_>>()
    };
    assert_eq!(told(&mut host, saw), [Id::Grid; 6]);
    // Something else takes its place: whoever does it to the old picture does it to nothing.
    paint(&mut host, Some(Id::Behind));
    assert_eq!(told(&mut host, saw), []);
    assert_eq!(told(&mut host, away.last().number), [Id::Behind; 6]);
    // So does one that names a picture nobody was shown.
    assert_eq!(told(&mut host, away.last().number + 1), []);
    // It was gone for a moment, and is there again. After four pictures nobody looks for it any more.
    for (more, meets) in [(0, true), (2, false)] {
        paint(&mut host, Some(Id::Grid));
        let saw = away.last().number;
        paint(&mut host, Some(Id::Behind));
        for _ in 0..=more {
            paint(&mut host, Some(Id::Grid));
        }
        assert_eq!(away.last().number, saw + 2 + more);
        assert_eq!(told(&mut host, saw).len(), if meets { 6 } else { 0 });
    }
    // One that has begun goes on and ends, whatever the picture is by then.
    let last = away.last().number;
    away.act_on(last, Did::Pinched(0., Start));
    host.frame();
    paint(&mut host, Some(Id::Behind));
    away.act_on(last, Did::Pinched(1., Update));
    away.act_on(0, Did::Pinched(0., End));
    host.frame();
    let gestures = std::mem::take(&mut host.app_mut().gestures);
    assert!(
        matches!(
            gestures[..],
            [
                (Id::Grid, _),
                (Id::Grid, Event::Pinch { scale: 2., .. }),
                (Id::Grid, Event::Pinch { phase: End, .. })
            ]
        ),
        "{gestures:?}"
    );
}

#[test]
fn it_closes_by_its_own_command_and_asks_the_outlet_for_every_other() {
    let (mut host, away) = seen();
    let commands = [
        WindowCommand::Minimize,
        WindowCommand::ToggleMaximize,
        WindowCommand::Maximize(true),
        WindowCommand::Size(500, 500),
        WindowCommand::Position(1, 1),
        WindowCommand::Fullscreen(true),
        WindowCommand::Visible(false),
        WindowCommand::Level(WindowLevel::AlwaysOnTop),
        WindowCommand::Attention,
        WindowCommand::Focus,
        WindowCommand::Drag,
        WindowCommand::Resize(ResizeEdge::East),
        WindowCommand::Paste,
        WindowCommand::PastePrimary,
    ];
    for command in commands {
        host.app_mut().command = Some(command);
        away.act(Did::Moved {
            pointer: Pointer::Mouse,
            point: (1., 1.),
        });
        host.frame();
        assert_eq!(host.app().command, None);
        assert_eq!(std::mem::take(&mut away.far().asked), [command]);
        // Whether anything comes of it is the outlet's to say.
        let state = host.app().state();
        assert!(!(state.maximized || state.fullscreen) && state.visible);
        assert_eq!(state.size, (100., 100.));
    }
    // It is asked also if nobody does anything there.
    host.app_mut().command = Some(WindowCommand::Attention);
    host.frame();
    host.frame();
    assert_eq!(
        std::mem::take(&mut away.far().asked),
        [WindowCommand::Attention]
    );
    host.app_mut().title = Some("Another".into());
    host.app_mut().command = Some(WindowCommand::Close);
    away.act(Did::Moved {
        pointer: Pointer::Mouse,
        point: (2., 1.),
    });
    host.frame();
    assert_eq!(away.far().titles, ["Another"]);
    assert!(away.far().asked.is_empty());
    assert_eq!(away.far().dropped, 1);
    // Closed while it is still named, it stays closed until it is not.
    host.frame();
    assert_eq!(away.far().opened, 1);
    host.app_mut().lent = None;
    host.frame();
    host.app_mut().lent = Some(Place::Away);
    host.frame();
    assert_eq!(away.far().opened, 2);
}

#[test]
fn a_place_no_window_has_is_nothing_done() {
    let (mut host, away) = seen();
    let far = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30];
    for wrong in far {
        for point in [(wrong, 10.), (10., wrong)] {
            away.act(Did::Moved {
                pointer: Pointer::Mouse,
                point,
            });
            away.click(point);
            away.act(Did::Wheel {
                point: row(0),
                delta: point,
                precise: true,
            });
        }
        away.act(Did::Pinched(wrong, xen::GesturePhase::Start));
        away.act(Did::Turned(wrong, xen::GesturePhase::Start));
    }
    // A finger has no second button.
    away.act(Did::Button {
        pointer: Pointer::Touch(1),
        button: PointerButton::Secondary,
        pressed: true,
        point: row(0),
    });
    host.frame();
    assert!(host.app().pressed.is_empty() && host.app().scrolled.is_empty());
    away.click(row(0));
    host.frame();
    assert_eq!(host.app().pressed.len(), 1);
}

#[test]
fn an_outlet_that_never_rests_leaves_the_others_their_turn() {
    let (mut host, away) = seen();
    for at in 0..1000 {
        away.act(Did::Moved {
            pointer: Pointer::Mouse,
            point: (at as f32 / 10., 5.),
        });
    }
    host.frame();
    let left = away.far().acts.len();
    assert!(left > 0 && left < 1000, "{left} are left after one turn");
    assert!(host.needs_frame(), "and are not forgotten");
    let mut turns = 0;
    while !away.far().acts.is_empty() {
        host.frame();
        turns += 1;
        assert!(turns < 100);
    }
}

#[test]
fn time_runs_there_as_everywhere() {
    let (mut host, away) = seen();
    host.app_mut().delay = Some(Duration::from_millis(100));
    host.app().redraw.clone().unwrap().request();
    assert_eq!(host.frame(), Some(Duration::from_millis(100)));
    let (frames, composed) = (away.frames(), host.app().composed[1]);
    host.advance(Duration::from_millis(99));
    assert!(!host.needs_frame());
    host.advance(Duration::from_millis(1));
    assert!(host.needs_frame());
    // It is composed anew, and says again when it is due, whichever window is at hand.
    assert_eq!(host.frame(), Some(Duration::from_millis(100)));
    assert_eq!(away.frames(), frames + 1);
    assert_eq!(host.app().composed[1], composed + 1);
    // Nobody looks: the clock is not looked at either.
    away.far().view = None;
    away.wake();
    host.frame();
    assert_eq!(host.frame(), None);
}

#[test]
fn the_applications_zoom_is_the_windows_own() {
    let (mut host, away) = seen();
    let saw = away.last().number;
    host.app_mut().wide = Some(2.);
    host.app().redraw.clone().unwrap().request();
    host.frame();
    assert_eq!(away.last().size, (50., 50.));
    // At twice the size the first row is where the first two were.
    away.click((50., 30.));
    // In the picture before, the second row was there.
    away.click_on(saw, (50., 30.));
    host.frame();
    let rows: Vec<_> = host.app().pressed.iter().map(|(_, row)| *row).collect();
    assert_eq!(rows, [1, 2]);
}

#[test]
fn a_satellite_is_the_desktops() {
    let (mut host, away) = seen();
    host.app_mut().satellites = 1;
    host.app().redraw.clone().unwrap().request();
    host.frame();
    assert_eq!(host.app().satellites, 1, "none was composed");
    assert_eq!(away.frames(), 2);
}

#[test]
fn a_contact_presses_and_the_second_does_not() {
    let (mut host, away) = seen();
    let touch = |id, pressed, point| {
        away.act(Did::Button {
            pointer: Pointer::Touch(id),
            button: PointerButton::Primary,
            pressed,
            point,
        });
    };
    touch(3, true, row(0));
    touch(4, true, row(1));
    touch(4, false, row(1));
    touch(3, false, row(0));
    host.frame();
    assert_eq!(host.app().pressed, [(Some(Window(1)), 1)]);
    touch(4, true, row(2));
    touch(4, false, row(2));
    host.frame();
    assert_eq!(host.app().pressed.len(), 2, "and then it is the first");
}

#[test]
fn an_outlet_outlives_its_run_without_harm() {
    let (host, away) = seen();
    drop(host);
    assert_eq!(away.far().dropped, 1);
    away.far().acts.push_back(Act {
        frame: 1,
        did: Did::Focused(true),
    });
    away.wake();
}
