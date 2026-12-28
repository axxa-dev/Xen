//! What is in a window can be a value of its own (D-0060): who hears what, through the public window-free host.
#![cfg(not(target_os = "android"))]

use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};
use xen::{
    Act, Carry, CarryEnd, Changed, Did, Editor, Event, FileHover, Gestures, Headless, Input,
    InputKind, KeyValue, Keystroke, Modifiers, NamedKey, Outlet, OutletFrame, OutletView, Paste,
    Pointer, Pulled, Rect, Redraw, Render, Scene, ScrollPhysics, Touch, TouchPhase, WindowCommand,
    WindowOptions, WindowState, Windows, clipboard,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Id {
    Page,
    Button,
    Field,
    List,
    Badge,
}

/// Where the window stands that has the page in it.
#[derive(Clone, Copy, PartialEq)]
enum At {
    Alone,
    Attached,
    Outlet,
}

type Log = Rc<RefCell<Vec<String>>>;

/// The application, or what is in its window: it notes what it hears, and says yes to what is in `takes`.
struct Voice {
    name: &'static str,
    log: Log,
    takes: Vec<&'static str>,
    /// What the application says is in the window.
    page: Option<Box<Voice>>,
    at: Option<Id>,
    stands: At,
    ink: u32,
    zoom: f32,
    gestures: Gestures,
    physics: Option<ScrollPhysics>,
    field: Option<Editor>,
    command: Option<WindowCommand>,
    title: Option<&'static str>,
    carries: bool,
    redraw: Option<Redraw>,
    news: Changed<Id>,
    /// Whether what is typed comes here, as the last frame of the window said, and that of its satellite.
    typed: (bool, bool),
}

const BUTTON: Rect = Rect::new(10., 10., 20., 10.);
const FIELD: Rect = Rect::new(10., 30., 60., 16.);
const LIST: Rect = Rect::new(80., 0., 60., 100.);

impl Voice {
    fn new(name: &'static str, log: &Log, ink: u32) -> Self {
        Self {
            name,
            log: log.clone(),
            takes: vec!["close_asked"],
            page: None,
            at: None,
            stands: At::Alone,
            ink,
            zoom: 1.,
            gestures: Gestures::default(),
            physics: Some(ScrollPhysics::default()),
            field: None,
            command: None,
            title: None,
            carries: false,
            redraw: None,
            news: Changed::Nothing,
            typed: (false, false),
        }
    }

    /// Notes it, and answers whether it takes it.
    fn hears(&self, hook: &'static str) -> bool {
        self.log.borrow_mut().push(format!("{} {hook}", self.name));
        self.takes.contains(&hook)
    }

    fn page(&mut self) -> &mut Voice {
        self.page.as_mut().expect("there is one")
    }
}

impl Render for Voice {
    type Action = Id;

    fn frame_started(&mut self) {
        self.hears("frame_started");
    }
    fn frame_finished(&mut self) {
        self.hears("frame_finished");
    }
    fn ui_scale(&self, _: f32, _: f32) -> f32 {
        self.zoom
    }
    fn event(&mut self, _: Id, event: Event) -> bool {
        match event {
            Event::Press => self.hears("press"),
            Event::Hold { .. } => self.hears("hold"),
            Event::Scroll(_) => {
                self.hears("scroll");
                true
            }
            Event::Input(Input::Type) => self.hears("input"),
            _ => false,
        }
    }
    fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.command.take()
    }
    fn take_window_title(&mut self) -> Option<String> {
        self.title.take().map(str::to_owned)
    }
    fn mounted(&mut self, redraw: Redraw) {
        self.hears("mounted");
        self.redraw = Some(redraw);
    }
    fn woken(&mut self) -> Changed<Id> {
        self.hears("woken");
        self.news
    }
    fn editor(&mut self) -> Option<(Id, &mut Editor)> {
        Some((Id::Field, self.field.as_mut()?))
    }
    fn key(&mut self, _: &Keystroke) -> bool {
        self.hears("key")
    }
    fn key_up(&mut self, _: &Keystroke) -> bool {
        self.hears("key_up")
    }
    fn pasted(&mut self, _: &str) -> bool {
        self.hears("pasted")
    }
    fn modifiers_changed(&mut self, _: Modifiers) -> bool {
        self.hears("modifiers_changed")
    }
    fn focus_changed(&mut self, _: bool) -> bool {
        self.hears("focus_changed")
    }
    fn window_changed(&mut self, _: &WindowState) -> bool {
        self.hears("window_changed")
    }
    fn windows(&self, windows: &mut Windows<Id>) {
        assert_eq!(self.name, "app", "where windows are is not a page's to say");
        let options = || WindowOptions::default().size(140., 100.);
        let there = Rect::new(200., 0., 140., 100.);
        match self.stands {
            At::Alone => windows.show(Id::Page, options),
            At::Attached => windows.attached(Id::Page, None, there, options),
            At::Outlet => {
                let log = self.log.clone();
                windows.through(Id::Page, |_| Box::new(Away(log, Vec::new())));
            }
        }
    }
    fn in_window(&mut self, window: Option<Id>) {
        assert_eq!(self.name, "app");
        self.at = window;
    }
    fn content(&mut self, window: Option<Id>) -> Option<&mut dyn Render<Action = Id>> {
        assert_eq!(self.name, "app");
        let page = self.page.as_mut().filter(|_| window == Some(Id::Page))?;
        Some(&mut **page)
    }
    fn close_asked(&mut self) -> bool {
        self.hears("close_asked")
    }
    fn window_asked(&mut self, _: WindowCommand) -> bool {
        self.hears("window_asked")
    }
    fn window_pulled(&mut self, _: Pulled) -> bool {
        self.hears("window_pulled")
    }
    fn observe_press(&mut self, _: Pointer, _: (f32, f32), _: Duration) -> bool {
        self.hears("observe_press")
    }
    fn touch(&mut self, touch: &Touch) -> bool {
        self.hears(match touch.phase {
            TouchPhase::Start => "touch",
            TouchPhase::Move => "touch moves",
            _ => "touch ends",
        })
    }
    fn files_hovered(&mut self, hover: Option<FileHover>) -> bool {
        self.hears(match hover {
            Some(hover) if hover.point.0 < 70. => "files left",
            Some(_) => "files right",
            None => "files gone",
        })
    }
    fn files_dropped(&mut self, _: &[PathBuf], _: (f32, f32)) -> bool {
        self.hears("files_dropped")
    }
    fn files_opened(&mut self, _: &[PathBuf]) -> Changed<Id> {
        self.hears("files_opened");
        self.news
    }
    fn gestures(&self) -> Gestures {
        self.gestures
    }
    fn scroll_physics(&self, _: Id) -> Option<ScrollPhysics> {
        self.physics
    }
    fn render(&mut self, s: &mut Scene<Id>, bounds: Rect) -> Option<Duration> {
        self.hears("render");
        self.typed.0 = s.feedback.window_focused;
        s.quad(bounds, 0., self.ink);
        s.control(BUTTON, Id::Button);
        s.on_hold(BUTTON, Id::Button);
        s.on_scroll(LIST, Id::List);
        s.satellite(Id::Badge, Rect::new(140., 0., 20., 20.), 0.);
        if let Some(field) = &mut self.field {
            field.paint(s, FIELD, 10., 0xffffff, 0, 0x4080ff);
        }
        None
    }
    fn render_satellite(&mut self, _: Id, s: &mut Scene<Id>, at: Rect) -> Option<Duration> {
        self.hears("render_satellite");
        self.typed.1 = s.feedback.window_focused;
        s.quad(at, 0., self.ink);
        None
    }
    fn take_carry(&mut self) -> Option<Carry> {
        std::mem::take(&mut self.carries).then(|| Carry::new((20., 10.), (0., 0.)))
    }
    fn render_carried(&mut self, _: &mut Scene<Id>, _: Rect) -> Option<Duration> {
        self.hears("render_carried");
        None
    }
    fn carried_window(&self) -> Option<Id> {
        assert_eq!(self.name, "app");
        None
    }
    fn carry_ended(&mut self, _: CarryEnd) -> bool {
        self.hears("carry_ended")
    }
}

/// Somebody elsewhere who has the window.
struct Away(Log, Vec<Act>);

impl Outlet<Id> for Away {
    fn view(&mut self) -> Option<OutletView> {
        Some(OutletView::new((140., 100.), 1.))
    }
    fn next(&mut self) -> Option<Act> {
        self.1.pop()
    }
    fn show(&mut self, _: OutletFrame<'_, Id>) {}
    fn titled(&mut self, title: &str) {
        self.0.borrow_mut().push(format!("titled {title}"));
    }
    fn asked(&mut self, command: WindowCommand) {
        self.0.borrow_mut().push(format!("asked {command:?}"));
    }
    fn paste(&mut self, asked: Paste) {
        self.0.borrow_mut().push("asked Paste".into());
        let did = Did::Pasted {
            text: "theirs".into(),
            asked: Some(asked),
        };
        self.1.push(Act { frame: 0, did });
    }
}

struct Test {
    host: Headless<Voice>,
    log: Log,
}

impl Test {
    /// The application with a page in its second window, which is at hand.
    fn new(stands: At) -> Self {
        let log = Log::default();
        let mut app = Voice::new("app", &log, 0x101010);
        app.stands = stands;
        app.page = Some(Box::new(Voice::new("page", &log, 0x203040)));
        let mut host = Headless::new(app, 200, 100);
        let mut state = WindowState::new((200., 100.), 1.);
        (state.windows, state.attached) = (true, true);
        (state.carry, state.satellites) = (true, true);
        host.window(state);
        host.frame();
        assert!(host.turn_to(Some(Id::Page)));
        if stands == At::Alone {
            state.size = (140., 100.);
            host.window(state);
        }
        while host.needs_frame() {
            host.frame();
        }
        log.borrow_mut().clear();
        Self { host, log }
    }

    /// What is heard while that is done.
    fn hears(&mut self, does: impl FnOnce(&mut Headless<Voice>)) -> Vec<String> {
        self.log.borrow_mut().clear();
        does(&mut self.host);
        self.log.take()
    }

    fn app(&mut self) -> &mut Voice {
        self.host.app_mut()
    }

    fn page(&mut self) -> &mut Voice {
        self.app().page()
    }

    /// The application, or the page, takes these from now on.
    fn takes(&mut self, app: &[&'static str], page: &[&'static str]) {
        self.app().takes = app.to_vec();
        self.page().takes = page.to_vec();
    }
}

const IN_BUTTON: (f32, f32) = (15., 15.);

#[test]
fn the_content_is_what_the_window_shows() {
    let mut test = Test::new(At::Alone);
    let frame = test.hears(|host| {
        host.frame();
    });
    assert_eq!(
        frame,
        [
            "app frame_started",
            "page render",
            "page render_satellite",
            "app frame_finished"
        ]
    );
    assert_eq!(test.host.pixels()[0] & 0xffffff, 0x203040);
    // Each zooms what the other did.
    test.app().zoom = 1.5;
    test.page().zoom = 2.;
    test.host.frame();
    assert_eq!(test.host.scene().ui_scale, 3.);

    // Another state of the application, and it is composed by that itself, as its own window is.
    let page = test.app().page.take();
    let heard = test.hears(|host| {
        host.frame();
    });
    assert!(heard.contains(&"app render".to_owned()), "{heard:?}");
    assert_eq!(test.host.pixels()[0] & 0xffffff, 0x101010);
    test.app().page = page;
    test.host.frame();
    assert_eq!(test.host.pixels()[0] & 0xffffff, 0x203040);
}

#[test]
fn what_the_content_leaves_of_an_event_is_the_applications() {
    let mut test = Test::new(At::Alone);
    let press = |host: &mut Headless<Voice>| host.click(IN_BUTTON.0, IN_BUTTON.1);
    let pressed = |heard: Vec<String>| -> Vec<String> {
        let wanted = |one: &String| one.ends_with(" press") || one.ends_with("observe_press");
        heard.into_iter().filter(wanted).collect()
    };
    let both = ["page observe_press", "app observe_press"];
    let heard = pressed(test.hears(press));
    assert_eq!(heard[..2], both);
    assert_eq!(heard[2..], ["page press", "app press"]);
    test.takes(&[], &["press"]);
    assert_eq!(pressed(test.hears(press))[2..], ["page press"]);
}

#[test]
fn the_application_has_keys_before_the_content() {
    let mut test = Test::new(At::Alone);
    let key = |host: &mut Headless<Voice>| host.key(Keystroke::new(KeyValue::Named(NamedKey::F1)));
    assert_eq!(test.hears(key), ["app key", "page key"]);
    test.takes(&["key"], &["key"]);
    assert_eq!(test.hears(key), ["app key"]);
    // Whoever has it down hears that it came up.
    let up =
        |host: &mut Headless<Voice>| host.key_up(Keystroke::new(KeyValue::Named(NamedKey::F1)));
    assert_eq!(test.hears(up), ["page key_up", "app key_up"]);
}

#[test]
fn a_contact_the_application_took_is_none_of_the_contents() {
    let mut test = Test::new(At::Alone);
    let through = |host: &mut Headless<Voice>| {
        host.touch(1, TouchPhase::Start, 5., 90.);
        host.touch(1, TouchPhase::Move, 6., 90.);
        host.touch(1, TouchPhase::End, 6., 90.);
    };
    let of_touch = |heard: Vec<String>| -> Vec<String> {
        heard
            .into_iter()
            .filter(|one| one.contains("touch"))
            .collect()
    };
    assert_eq!(
        of_touch(test.hears(through)),
        [
            "app touch",
            "page touch",
            "app touch moves",
            "page touch moves",
            "app touch ends",
            "page touch ends"
        ]
    );
    test.takes(&["touch"], &[]);
    assert_eq!(
        of_touch(test.hears(through)),
        ["app touch", "app touch moves", "app touch ends"]
    );
}

#[test]
fn the_field_and_what_is_pasted_are_the_contents() {
    let mut test = Test::new(At::Attached);
    // The application has a field in its own window, and none in this one.
    test.app().field = Some(Editor::new(InputKind::Text, ""));
    assert!(clipboard::write("mine"));
    test.takes(&[], &["pasted"]);
    test.page().command = Some(WindowCommand::Paste);
    let heard = test.hears(|host| {
        host.frame();
    });
    assert!(heard.contains(&"page pasted".to_owned()), "{heard:?}");
    test.page().field = Some(Editor::new(InputKind::Text, ""));
    let heard = test.hears(|host| {
        host.type_text("ab");
        host.command(WindowCommand::Paste);
    });
    assert!(!heard.contains(&"page pasted".to_owned()), "{heard:?}");
    let written = test.page().field.as_ref().unwrap().text();
    assert_eq!(written, "abmine");
    assert_eq!(test.app().field.as_ref().unwrap().text(), "");
}

#[test]
fn both_hear_what_became_of_the_window() {
    let mut test = Test::new(At::Alone);
    let heard = test.hears(|host| host.focus(true));
    assert_eq!(heard[..2], ["page focus_changed", "app focus_changed"]);
    let mut state = WindowState::new((150., 100.), 1.);
    state.windows = true;
    assert_eq!(
        test.hears(|host| host.window(state)),
        ["page window_changed", "app window_changed"]
    );
}

#[test]
fn a_content_that_comes_later_knows_whether_its_window_has_the_keyboard() {
    let mut test = Test::new(At::Alone);
    test.app().page = None;
    test.host.focus(true);
    // Nothing changes for the window as a page comes, nor as another one takes its place.
    for _ in 0..2 {
        let page = Voice::new("page", &test.log.clone(), 0x203040);
        test.app().page = Some(Box::new(page));
        let heard = test.hears(|host| {
            host.frame();
        });
        assert!(!heard.contains(&"page focus_changed".to_owned()));
        assert_eq!(test.page().typed, (true, true));
    }
    // It goes, and what is painted by it is painted again.
    while test.host.needs_frame() {
        test.host.frame();
    }
    test.host.focus(false);
    assert!(test.host.needs_frame());
    test.host.frame();
    assert_eq!(test.page().typed, (false, false));
}

#[test]
fn it_closes_if_neither_says_no() {
    let mut test = Test::new(At::Alone);
    let close = |host: &mut Headless<Voice>| {
        host.close();
    };
    test.takes(&["close_asked"], &[]);
    assert_eq!(test.hears(close), ["page close_asked"]);
    test.takes(&[], &["close_asked"]);
    assert_eq!(test.hears(close), ["page close_asked", "app close_asked"]);
    test.host.frame();
    assert_eq!(test.host.windows().len(), 1);
    test.takes(&["close_asked"], &["close_asked"]);
    test.hears(close);
    test.host.frame();
    assert_eq!(test.host.windows().len(), 0);
}

#[test]
fn where_the_window_goes_is_the_applications_to_say() {
    let mut test = Test::new(At::Attached);
    test.page().command = Some(WindowCommand::Maximize(true));
    let heard = test.hears(|host| {
        host.frame();
    });
    let asked = |one: &&String| one.contains("window_asked");
    assert_eq!(
        heard.iter().filter(asked).collect::<Vec<_>>(),
        ["app window_asked"]
    );
    // In an outlet that one is asked, and told of the title: the content's before the application's.
    let mut test = Test::new(At::Outlet);
    test.app().title = Some("of the application");
    test.page().title = Some("of the page");
    test.app().command = Some(WindowCommand::Attention);
    test.page().command = Some(WindowCommand::Paste);
    test.takes(&[], &["pasted"]);
    let heard = test.hears(|host| {
        host.frame();
        host.frame();
    });
    let told =
        |one: &&String| one.contains("asked") || one.contains("titled") || one.contains("pasted");
    let told: Vec<_> = heard.iter().filter(told).collect();
    assert_eq!(
        told,
        [
            "asked Paste",
            "asked Attention",
            "titled of the page",
            "titled of the application"
        ]
    );
}

#[test]
fn a_window_is_called_what_it_was_wherever_it_goes() {
    let mut test = Test::new(At::Attached);
    test.page().title = Some("of the page");
    test.hears(|host| {
        host.frame();
    });
    assert_eq!(test.page().title, None);
    let goes = |test: &mut Test, stands| {
        test.app().stands = stands;
        let heard = test.hears(|host| {
            host.frame();
            host.frame();
        });
        let mut heard = heard.into_iter();
        heard.find(|one| one.starts_with("titled"))
    };
    let title = Some("titled of the page".to_owned());
    assert_eq!(goes(&mut test, At::Outlet), title);
    // Closed there, and the same window again.
    assert_eq!(goes(&mut test, At::Attached), None);
    assert_eq!(goes(&mut test, At::Outlet), title);
}

#[test]
fn files_go_to_the_content_or_else_to_the_application() {
    let mut test = Test::new(At::Alone);
    let files = [PathBuf::from("/one")];
    // The page takes them on its left, and the application anywhere.
    test.takes(&["files left", "files right"], &["files left"]);
    let of_files = |heard: Vec<String>| -> Vec<String> {
        heard
            .into_iter()
            .filter(|one| one.contains("files"))
            .collect()
    };
    let heard = test.hears(|host| {
        assert!(host.files_hover(Some((100., 50.))));
        assert!(host.files_hover(Some((10., 50.))));
        assert!(host.files_hover(Some((100., 50.))));
        host.files_hover(None);
    });
    assert_eq!(
        of_files(heard),
        [
            "page files right",
            "app files right",
            "page files left",
            "app files gone",
            "page files right",
            "app files right",
            "page files gone",
            "app files gone"
        ]
    );
    let heard = test.hears(|host| {
        assert!(host.drop_files(&files, 10., 50.));
        assert!(host.drop_files(&files, 100., 50.));
    });
    assert_eq!(
        of_files(heard),
        [
            "page files left",
            "page files_dropped",
            "page files right",
            "app files right",
            "app files_dropped"
        ]
    );
}

#[test]
fn files_opened_from_elsewhere_are_the_applications_alone() {
    let mut test = Test::new(At::Alone);
    let mut opens = |news| {
        test.app().news = news;
        test.hears(|host| {
            host.open_files(&[PathBuf::from("/one")]);
            host.turn_to(None);
            host.frame();
        })
    };
    // It says which window looks different for it: here the one with the page in it, or none.
    let heard = opens(Changed::Window(Some(Id::Page)));
    assert_eq!(heard[0], "app files_opened");
    assert!(heard.contains(&"page render".to_owned()), "{heard:?}");
    let heard = opens(Changed::Nothing);
    assert_eq!(heard[0], "app files_opened");
    assert!(
        !heard.iter().any(|one| one.starts_with("page")),
        "{heard:?}"
    );
}

#[test]
fn a_wake_is_heard_by_both_and_composes_what_changed() {
    let mut test = Test::new(At::Alone);
    let redraw = test.app().redraw.clone().unwrap();
    let heard = test.hears(|host| {
        redraw.request();
        host.turn_to(None);
        host.frame();
    });
    // The window at hand is composed with every call, and the page's was not: nobody said it changed.
    let woken = |heard: &[String]| -> Vec<String> {
        let wanted = |one: &&String| one.ends_with("woken") || one.ends_with("page render");
        heard.iter().filter(wanted).cloned().collect()
    };
    assert_eq!(woken(&heard), ["app woken", "page woken"]);
    // The content answers for its own window, whatever it calls that.
    test.page().news = Changed::All;
    let heard = test.hears(|host| {
        redraw.request();
        host.frame();
    });
    assert_eq!(woken(&heard), ["app woken", "page woken", "page render"]);
}

#[test]
fn measures_of_the_content_hold_where_it_has_any() {
    let holds = |app: u64, page: u64, after: u64| {
        let mut test = Test::new(At::Alone);
        let after = Duration::from_millis(after);
        for (voice, hold) in [(false, app), (true, page)] {
            let hold = Duration::from_millis(hold);
            let voice = if voice { test.page() } else { test.app() };
            if !hold.is_zero() {
                voice.gestures.hold = hold;
            }
            voice.takes.push("hold");
        }
        test.host.press(Pointer::Mouse, IN_BUTTON.0, IN_BUTTON.1);
        let heard = test.hears(|host| {
            host.advance(after);
            host.frame();
        });
        heard.contains(&"page hold".to_owned())
    };
    assert!(!holds(0, 0, 100));
    assert!(
        holds(100, 0, 100),
        "the application's, where the page has none"
    );
    assert!(holds(0, 100, 100));
    assert!(!holds(50, 200, 100), "the page's, where it has one");

    // A touch that is let go in motion scrolls on, unless one of them says that nothing does.
    let flies = |app: bool, page: bool| {
        let mut test = Test::new(At::Alone);
        let physics = |flies: bool| flies.then(ScrollPhysics::default);
        test.app().physics = physics(app);
        test.page().physics = physics(page);
        let finger = Pointer::Touch(1);
        test.host.press(finger, 100., 90.);
        for y in [70., 50., 30., 10.] {
            test.host.advance(Duration::from_millis(8));
            test.host.move_to(finger, 100., y);
        }
        test.host.release(finger, 100., 10.);
        let heard = test.hears(|host| {
            for _ in 0..4 {
                host.advance(Duration::from_millis(16));
                host.frame();
            }
        });
        heard.contains(&"page scroll".to_owned())
    };
    assert!(flies(true, true));
    assert!(!flies(false, true) && !flies(true, false));
}

#[test]
fn whoever_begins_to_carry_something_hears_what_becomes_of_it() {
    for (of, other) in [("page", "app"), ("app", "page")] {
        let mut test = Test::new(At::Alone);
        test.takes(&["press"], &["press"]);
        match of {
            "page" => test.page().carries = true,
            _ => test.app().carries = true,
        }
        let heard = test.hears(|host| {
            host.press(Pointer::Mouse, IN_BUTTON.0, IN_BUTTON.1);
            host.move_to(Pointer::Mouse, 40., 15.);
            host.release(Pointer::Mouse, 40., 15.);
        });
        assert!(heard.contains(&format!("{of} render_carried")), "{heard:?}");
        assert!(heard.contains(&format!("{of} carry_ended")), "{heard:?}");
        assert!(!heard.contains(&format!("{other} carry_ended")));
    }
}
