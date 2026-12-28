//! Leave to come to the front goes from the program a person is using to another one (D-0061).
#![cfg(not(target_os = "android"))]

use std::{cell::RefCell, rc::Rc, sync::mpsc, time::Duration};
use xen::*;

/// Somebody elsewhere who has a window of the application.
#[derive(Default)]
struct There {
    acts: RefCell<Vec<Act>>,
    /// For which programs it was asked for leave, and what it says.
    asked: RefCell<Vec<Option<u32>>>,
    gives: RefCell<Option<Handover>>,
    waker: RefCell<Option<OutletWaker>>,
}

struct Eye(Rc<There>);

impl Outlet<u8> for Eye {
    fn view(&mut self) -> Option<OutletView> {
        Some(OutletView::new((40., 40.), 1.))
    }
    fn next(&mut self) -> Option<Act> {
        self.0.acts.borrow_mut().pop()
    }
    fn show(&mut self, _: OutletFrame<'_, u8>) {}
    fn hand_over(&mut self, to: Option<u32>, then: Box<dyn FnOnce(Option<Handover>) + Send>) {
        self.0.asked.borrow_mut().push(to);
        // One that has none to give need not say so.
        if let Some(leave) = self.0.gives.borrow().clone() {
            then(Some(leave));
        }
    }
}

struct App {
    redraw: Option<Redraw>,
    there: Rc<There>,
    tell: mpsc::Sender<Option<Handover>>,
    came: mpsc::Receiver<Option<Handover>>,
}

impl App {
    fn new() -> Self {
        let (tell, came) = mpsc::channel();
        Self {
            redraw: None,
            there: Rc::default(),
            tell,
            came,
        }
    }

    fn hand_over(&self, to: Option<u32>) {
        let tell = self.tell.clone();
        let then = move |leave| tell.send(leave).expect("the test runs");
        self.redraw.as_ref().unwrap().hand_over(to, then);
    }
}

impl Render for App {
    type Action = u8;
    fn mounted(&mut self, redraw: Redraw) {
        self.redraw = Some(redraw);
    }
    fn windows(&self, windows: &mut Windows<u8>) {
        let there = self.there.clone();
        windows.through(1, move |waker| {
            *there.waker.borrow_mut() = Some(waker);
            Box::new(Eye(there))
        });
    }
    fn render(&mut self, scene: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
        scene.control(bounds, 0);
        None
    }
}

fn click(host: &mut Headless<App>) {
    host.press(Pointer::Mouse, 5., 5.);
    host.release(Pointer::Mouse, 5., 5.);
}

fn leave(text: &str) -> Handover {
    Handover::from_text(text).unwrap()
}

/// What came for whoever asked last, once the host had its turn.
fn came(host: &mut Headless<App>) -> Option<Handover> {
    assert!(host.needs_frame(), "asking wakes the host");
    host.frame();
    let came = host.app().came.try_recv();
    came.expect("an answer comes whatever happens")
}

#[test]
fn there_is_leave_once_a_person_did_something_here() {
    let mut host = Headless::new(App::new(), 40, 40);
    host.frame();
    host.app().hand_over(None);
    assert_eq!(came(&mut host), None);
    click(&mut host);
    host.frame();
    host.app().hand_over(Some(7));
    assert!(came(&mut host).is_some());
}

#[test]
fn what_another_program_gave_is_used_once_and_is_soon_too_old() {
    let mut host = Headless::new(App::new(), 40, 40);
    host.frame();
    assert_eq!(host.handed(), None);
    let redraw = host.app().redraw.clone().unwrap();
    redraw.handed(leave("first"));
    redraw.handed(leave("second"));
    assert_eq!(host.handed(), Some(leave("second")));
    assert_eq!(host.handed(), None);
    redraw.handed(leave("late"));
    host.frame();
    host.advance(Duration::from_secs(10));
    assert_eq!(host.handed(), None);
}

/// A window with a page inside, which asks for the focus once.
#[derive(Default)]
struct Page {
    redraw: Option<Redraw>,
    at_hand: bool,
    asks: bool,
}

impl Render for Page {
    type Action = u8;
    fn mounted(&mut self, redraw: Redraw) {
        self.redraw = Some(redraw);
    }
    fn windows(&self, windows: &mut Windows<u8>) {
        windows.inside(1);
    }
    fn in_window(&mut self, window: Option<u8>) {
        self.at_hand = window.is_some();
    }
    fn take_window_command(&mut self) -> Option<WindowCommand> {
        let asks = self.at_hand && std::mem::take(&mut self.asks);
        asks.then_some(WindowCommand::Focus)
    }
    fn render(&mut self, scene: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
        if !self.at_hand {
            scene.window(1, bounds);
        }
        None
    }
}

#[test]
fn what_another_program_gave_brings_the_window_of_a_page_to_the_front() {
    let mut host = Headless::new(Page::default(), 40, 40);
    host.frame();
    let redraw = host.app().redraw.clone().unwrap();
    redraw.handed(leave("for the page"));
    host.app_mut().asks = true;
    host.frame();
    assert_eq!(host.handed(), None, "it was used");
}

#[test]
fn whoever_is_at_an_outlet_is_asked_for_what_was_done_there() {
    let mut host = Headless::new(App::new(), 40, 40);
    host.frame();
    let there = host.app().there.clone();
    let done = |pressed| Act {
        frame: 1,
        did: Did::Button {
            pointer: Pointer::Mouse,
            button: PointerButton::Primary,
            pressed,
            point: (5., 5.),
        },
    };
    *there.acts.borrow_mut() = vec![done(false), done(true)];
    there.waker.borrow().as_ref().unwrap().wake();
    host.frame();
    // It gives none, and says nothing.
    host.app().hand_over(Some(7));
    assert_eq!(came(&mut host), None);
    *there.gives.borrow_mut() = Some(leave("theirs"));
    host.app().hand_over(None);
    assert_eq!(came(&mut host), Some(leave("theirs")));
    assert_eq!(*there.asked.borrow(), [Some(7), None]);
    // Now it was done here.
    click(&mut host);
    host.frame();
    host.app().hand_over(None);
    assert_ne!(came(&mut host), Some(leave("theirs")));
    assert_eq!(there.asked.borrow().len(), 2);
}

#[test]
fn a_run_that_is_over_gives_no_leave() {
    let mut host = Headless::new(App::new(), 40, 40);
    host.frame();
    let (tell, came) = mpsc::channel();
    let redraw = host.app().redraw.clone().unwrap();
    let ask = || {
        let tell = tell.clone();
        redraw.hand_over(None, move |leave| tell.send(leave).unwrap());
    };
    // One that was asked for and not looked at any more is answered as well.
    click(&mut host);
    ask();
    assert!(came.try_recv().is_err());
    drop(host);
    assert_eq!(came.try_recv(), Ok(None));
    ask();
    assert_eq!(came.try_recv(), Ok(None));
    redraw.handed(leave("nobody"));
}
