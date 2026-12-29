#![cfg(target_os = "macos")]
#![warn(missing_docs)]
//! AppKit windows and the loop that hears them (D-0041, D-0050).
//!
//! A view that hears the system is an Objective-C class, and declaring one is `unsafe`; so are a few calls AppKit
//! has no safe binding for. They live here, behind an interface that has none, so that the engine keeps
//! `#![forbid(unsafe_code)]`. This crate holds no engine logic and no policy: it decodes what the system reports
//! into [`Message`]s, each with the window it is of, and carries out what it is asked.
//!
//! The loop is this crate's own, one for all the windows: it takes each event from the application's queue and sends
//! it on, so it decides how long to sleep and nothing runs between two events that it did not start. A view never
//! calls the [`Handler`] while the handler runs. What the system reports is queued and handed over in order once the
//! handler is free, so a request the handler makes of a window from inside a report cannot re-enter it.
//!
//! The system runs loops of its own from inside an event it is sent: for as long as a person resizes a window by its
//! frame, holds a button of a title bar or has a menu open. The handler has its turn in those as well, each time one
//! is about to rest, and a timer ends the rest when the handler asked for it. A wake from another thread is heard
//! there like anywhere else. What is carried with the mouse goes on in such a loop, too, from the first moment to the last.
//!
//! Lengths and places are in points, the system's logical unit, with the origin at the top left.

mod application;
mod attached;
mod carry;
mod pasteboard;
mod pictures;
mod pulse;
mod view;

pub use application::let_forward;
pub use carry::{Carried, Carry, End, Form, Session, carried_at, paint_carried, show_carried};
pub use pasteboard::{
    has_files, has_image, read_files, read_image, read_text, write_files, write_image, write_text,
};
pub use pulse::Waker;

use application::Delegate;
use attached::Attached;
use objc2::{
    MainThreadMarker, MainThreadOnly, Message as _, available, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::AnyObject,
};
use objc2_app_kit::{
    NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSBackingStoreType, NSColor,
    NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSFloatingWindowLevel,
    NSNormalWindowLevel, NSRequestUserAttentionType, NSScreen, NSWindow, NSWindowButton,
    NSWindowStyleMask, NSWindowTabbingMode, NSWindowTitleVisibility,
};
use objc2_core_foundation::{CFRunLoop, kCFRunLoopDefaultMode};
use objc2_foundation::{
    NSArray, NSDate, NSDefaultRunLoopMode, NSIntersectionRect, NSMouseInRect, NSPoint, NSRect,
    NSSize, NSString,
};
use pulse::Pulse;
use raw_window_handle::{
    AppKitWindowHandle, DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle,
    RawWindowHandle, WindowHandle,
};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::VecDeque,
    ffi::c_void,
    mem::ManuallyDrop,
    path::PathBuf,
    ptr::NonNull,
    rc::Rc,
    time::{Duration, Instant},
};
use view::View;

/// The subtype of the event the loop posts to itself: a report was handed over while it slept, so the handler
/// is asked again how long the sleep may be.
const NUDGE: i16 = 0x5846;
/// The longest the handler waits for its turn while there are events, whoever takes them.
const HEARING: Duration = Duration::from_millis(8);
/// How long the system has to say what it started the application for, once it said that there is something.
const SAID: Duration = Duration::from_millis(500);
/// What a window and its view are made with, until they are given a size.
const AREA: NSRect = NSRect::new(NSPoint::new(0., 0.), NSSize::new(640., 480.));

/// What a window is from the moment it is made.
#[derive(Clone, Copy, Debug)]
pub struct Open<'a> {
    /// What its owner calls it. Every report of the window comes with it.
    pub key: u32,
    /// The name in the title bar and the window list.
    pub title: &'a str,
    /// Whether the system draws the title bar. A window without one keeps its shadow, its corners, its edges that
    /// resize and its place in the system's window management: only the bar's pixels go.
    pub framed: bool,
    /// Whether the person may resize it.
    pub resizable: bool,
    /// Whether what is behind the window shows where it paints nothing.
    pub transparent: bool,
    /// The window it is attached to, and where it stands there. It has that size then and no frame, whatever else is
    /// said here; it moves, is hidden and lies over other windows together with the other one, and is in no list.
    pub against: Option<(&'a Window, Place)>,
}

/// Where an attached window stands: how far its top left corner is from that of the other one's view, and its size.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(missing_docs)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The cursors every system has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Shape {
    Arrow,
    Hand,
    Beam,
    Open,
    Closed,
    No,
    Cross,
    Horizontal,
    Vertical,
    Falling,
    Rising,
}

/// A button of the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum MouseButton {
    Left,
    Right,
    /// By the number the system gives it: 2 is the middle button, 3 goes back, 4 goes forward.
    Other(u16),
}

/// What the mouse did. Places are in points of the view.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(missing_docs)]
pub enum Mouse {
    /// It came over the view.
    Enter {
        x: f64,
        y: f64,
    },
    Move {
        x: f64,
        y: f64,
    },
    /// It left the view.
    Leave,
    /// The system took it out of the hand that held a button over the view, as it does to show every window at once. The
    /// button is not heard to come up.
    Taken,
    Button {
        button: MouseButton,
        pressed: bool,
        x: f64,
        y: f64,
    },
    /// A wheel turned or a surface was stroked: away from the person and to the left are positive. `precise`
    /// travel is in points; any other is in lines.
    Scroll {
        x: f64,
        y: f64,
        precise: bool,
    },
}

/// What is typed into a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    /// Nothing but keys: the input system is kept out of their way.
    Keys,
    /// Text, which the input system composes.
    Text,
    /// A password. As into the system's own field for one, it is typed on a keyboard with Latin letters, and while the
    /// window has the keyboard no other program hears the keys.
    Password,
}

/// Where a gesture of two contacts on a touchpad is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Phase {
    Began,
    Changed,
    Ended,
    Cancelled,
}

/// The keys that change what the others mean.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(missing_docs)]
pub struct Held {
    pub shift: bool,
    pub control: bool,
    pub option: bool,
    pub command: bool,
    /// Whether Caps Lock is on.
    pub caps: bool,
}

/// Files held over the window. Places are in points of the view.
#[derive(Clone, Debug, PartialEq)]
#[allow(missing_docs)]
pub enum Files {
    /// They are held here. [`Window::accept`] answers whether they would be taken.
    Over {
        x: f64,
        y: f64,
    },
    /// They left without being dropped.
    Left,
    Dropped {
        paths: Vec<PathBuf>,
        x: f64,
        y: f64,
    },
}

/// What the system reports of a window.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// The person asked for the window to close.
    Close,
    /// The window is to be drawn.
    Paint,
    /// The view or its scale changed.
    Size,
    /// The window moved, or its state changed: minimized, zoomed, covering the screen.
    Moved,
    /// The person changed how the system looks: [`dark`] may say something else now.
    Settings,
    /// The window became wholly hidden, or stopped being so.
    Occluded(bool),
    /// The window took or lost the keyboard.
    Focus(bool),
    /// The mouse did something.
    Mouse(Mouse),
    /// Two contacts on a touchpad moved apart (positive) or together, by this share of the scale.
    Pinch {
        /// The change since the report before.
        delta: f64,
        /// Where in the gesture this report falls.
        phase: Phase,
    },
    /// Two contacts on a touchpad turned, by this many degrees counterclockwise.
    Rotate {
        /// The change since the report before.
        delta: f64,
        /// Where in the gesture this report falls.
        phase: Phase,
    },
    /// A key went down or came up.
    Key {
        /// The system's number for the key, which names its place on the keyboard.
        code: u16,
        /// Down, rather than up.
        pressed: bool,
        /// Whether the key was already down.
        repeat: bool,
        /// What the key typed: what the input system inserted for it, else what the layout prints for it with
        /// every modifier applied.
        text: String,
        /// What the layout prints for it with Shift applied and no other modifier.
        plain: String,
        /// The modifiers held as the key changed.
        held: Held,
    },
    /// One of the keys that change what the others mean went down or came up.
    Modifier {
        /// The system's number for the key.
        code: u16,
        /// The modifiers held after the change.
        held: Held,
    },
    /// The text being composed, in place of the one before it; empty when the composition ended.
    Composing(String),
    /// Text the input system settled on after composing it.
    Settled(String),
    /// Files are held over the window, left it or were dropped.
    Files(Files),
    /// The same of what was given to [`Window::carry`].
    Carried(Carried),
}

/// How long the loop may sleep once the system has nothing more to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// Not at all.
    Poll,
    /// Until this instant, or an event.
    Until(Instant),
    /// Until an event.
    Event,
    /// The loop ends.
    Quit,
}

/// What hears the windows of the loop. None of these is called while another of them runs.
pub trait Handler {
    /// Takes one report of the window its owner calls `key`. With `more`, others wait behind it, and what all of them
    /// come to can be shown together, in the [turn](Self::turn) that follows.
    fn message(&mut self, key: u32, message: Message, more: bool);
    /// What was given to [`Window::carry`] is somewhere else, or it is over.
    fn carried(&mut self, session: Session);
    /// [`Waker::wake`] was called.
    fn woken(&mut self);
    /// The person opened these files with the application from elsewhere: while it runs, or to start it. Those it was
    /// started for come before the first [turn](Self::turn).
    fn opened(&mut self, files: Vec<PathBuf>);
    /// The person asked the application to quit: by its menu, by the Dock, by signing out.
    fn quit(&mut self);
    /// The handler's turn once it took every report there was. With `true` it asks to hear first what the system has
    /// to say by now, and for another turn after that, before it [rests](Self::idle).
    fn turn(&mut self) -> bool;
    /// Every report was taken and the handler had its turn: what it does when nothing is said, and then how long the
    /// loop may sleep.
    fn idle(&mut self) -> Wait;
}

/// A part of the desktop in points: its top left corner, counted from that of the main screen, and its size.
pub type Area = ((f64, f64), (f64, f64));

/// A screen, in points from the top left of the main one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    /// The top left corner.
    pub position: (f64, f64),
    /// The size.
    pub size: (f64, f64),
    /// The corner and the size of what the menu bar and the Dock leave of it.
    pub free: Area,
    /// Physical pixels to a point.
    pub scale: f64,
}

/// A value of the main thread, kept where other threads may hold it and not reach it.
struct Main<T>(ManuallyDrop<T>);

// SAFETY: the value is reached only through `get`, which asks for the proof of being on the main thread, and is
// dropped only there: any other thread that drops the owner leaks it instead.
unsafe impl<T> Send for Main<T> {}
// SAFETY: as above; no other thread reads the value.
unsafe impl<T> Sync for Main<T> {}

impl<T> Main<T> {
    fn new(value: T, _: MainThreadMarker) -> Self {
        Self(ManuallyDrop::new(value))
    }

    fn get(&self, _: MainThreadMarker) -> &T {
        &self.0
    }
}

impl<T> Drop for Main<T> {
    fn drop(&mut self) {
        if MainThreadMarker::new().is_some() {
            // SAFETY: dropped once, here, on the thread the value belongs to.
            unsafe { ManuallyDrop::drop(&mut self.0) };
        }
    }
}

/// What waits for the handler to be free.
enum Waiting {
    /// A report of a window, by its view and what its owner calls it, and whether others wait behind it.
    Report(usize, u32, Message, bool),
    /// Of what is carried, wherever that is.
    Carried(Session),
    /// Another thread asked for the loop's turn.
    Wake,
    /// The person opened files with the application.
    Open(Vec<PathBuf>),
    /// The person asked the application to quit.
    Quit,
}

/// How far the start of the application is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Launch {
    /// The system did not say yet that it is over.
    Going,
    /// It is, and what the application was started for is said until then.
    For(Instant),
    /// Nothing more is to be said of it.
    Over,
}

/// What the main thread's loop keeps.
struct Loop {
    waker: RefCell<Option<Waker>>,
    /// What hears of the application: its own Quit, and files that are opened with it.
    delegate: RefCell<Option<Retained<Delegate>>>,
    launch: Cell<Launch>,
    /// Whether a window of the run was shown so far.
    shown: Cell<bool>,
    queue: RefCell<VecDeque<Waiting>>,
    handler: RefCell<Option<Rc<RefCell<dyn Handler>>>>,
    /// The windows whose owner let go of them, and what was carried. The system may still be in the middle of what a person
    /// does to one.
    closed: RefCell<Vec<Box<dyn Any>>>,
    /// What is carried, and whether that is why the system has the thread.
    carried: RefCell<Option<carry::Held>>,
    dragging: Cell<bool>,
    pulse: RefCell<Option<Pulse>>,
    /// Whether this crate asks for an event, and whether it sleeps until there is one. The system may call the views
    /// from there, and may run a loop of its own there as well.
    hearing: Cell<bool>,
    asleep: Cell<bool>,
    /// Whether it did so since.
    held: Cell<bool>,
    /// Whether an event that ends the sleep is on its way.
    nudged: Cell<bool>,
    /// Whether others wait in the queue behind the event at hand.
    more: Cell<bool>,
    /// Since when the handler waits for its turn, unless the loop sleeps.
    since: Cell<Option<Instant>>,
    quit: Cell<bool>,
}

thread_local! {
    static LOOP: Loop = const {
        Loop {
            waker: RefCell::new(None),
            delegate: RefCell::new(None),
            launch: Cell::new(Launch::Going),
            shown: Cell::new(false),
            queue: RefCell::new(VecDeque::new()),
            handler: RefCell::new(None),
            closed: RefCell::new(Vec::new()),
            carried: RefCell::new(None),
            dragging: Cell::new(false),
            pulse: RefCell::new(None),
            hearing: Cell::new(false),
            asleep: Cell::new(false),
            held: Cell::new(false),
            nudged: Cell::new(false),
            more: Cell::new(false),
            since: Cell::new(None),
            quit: Cell::new(false),
        }
    };
}

impl Loop {
    /// Whether the run loop that runs now is this crate's own. Those the system runs meanwhile, to follow the mouse or a
    /// menu, are in another mode, but for the one it carries something in.
    fn own(&self) -> bool {
        // SAFETY: a constant of the system's, alive for as long as the process.
        let ours = unsafe { kCFRunLoopDefaultMode };
        let mode = CFRunLoop::main().and_then(|main| main.current_mode());
        self.hearing.get()
            && !self.dragging.get()
            && match mode {
                Some(mode) => Some(&*mode) == ours,
                // None runs while the system hands on what another program asks of the application.
                None => !self.held.get(),
            }
    }

    /// Whether the loop sleeps, and wakes for an event.
    fn sleeps(&self) -> bool {
        self.asleep.get() && self.own()
    }

    /// The system runs a loop of its own from now on.
    fn taken(&self) {
        self.held.set(true);
        // What is heard there has nothing of this crate's behind it.
        self.more.set(false);
        self.since
            .set(self.since.get().or_else(|| Some(Instant::now())));
    }

    /// Whether something waits for the handler.
    fn waits(&self) -> bool {
        !self.queue.borrow().is_empty()
    }

    /// Whether a report of a window does.
    fn reports(&self) -> bool {
        let report = |one: &Waiting| matches!(one, Waiting::Report(..));
        self.queue.borrow().iter().any(report)
    }

    /// Hands the handler all that waits for it. Returns whether anything did.
    fn deliver(&self, handler: &mut dyn Handler) -> bool {
        let mut any = false;
        loop {
            let next = self.queue.borrow_mut().pop_front();
            match next {
                Some(Waiting::Report(_, key, message, more)) => handler.message(key, message, more),
                Some(Waiting::Carried(session)) => handler.carried(session),
                Some(Waiting::Wake) => handler.woken(),
                Some(Waiting::Open(files)) => handler.opened(files),
                Some(Waiting::Quit) => handler.quit(),
                None => return any,
            }
            any = true;
        }
    }

    /// Does something with the handler, unless it is running or done.
    fn hand(&self, act: impl FnOnce(&mut dyn Handler)) {
        let Some(handler) = self.handler.borrow().clone() else {
            return;
        };
        if let Ok(mut handler) = handler.try_borrow_mut()
            && !self.quit.get()
        {
            act(&mut *handler);
        }
    }

    /// The handler's turn while the system has the thread, and how long the system's loop may rest after it.
    fn turn(&self) {
        // What AppKit made for the handler is not kept for as long as the system holds the loop.
        self.hand(|handler| autoreleasepool(|_| self.turn_of(handler)));
    }

    fn turn_of(&self, handler: &mut dyn Handler) {
        self.deliver(handler);
        handler.turn();
        self.deliver(handler);
        let wait = handler.idle();
        self.quit.set(wait == Wait::Quit);
        self.since.set(Some(Instant::now()));
        if let Some(pulse) = &*self.pulse.borrow() {
            pulse.after(match wait {
                Wait::Quit => None,
                // What its turn led to was reported meanwhile.
                _ if self.waits() => Some(Duration::ZERO),
                Wait::Poll => Some(Duration::ZERO),
                Wait::Until(at) => Some(at.saturating_duration_since(Instant::now())),
                Wait::Event => None,
            });
        }
    }

    /// Ends the sleep of the loop from within it.
    fn nudge(&self) {
        if self.nudged.replace(true) {
            return;
        }
        let nudge = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::ApplicationDefined,
            NSPoint::new(0., 0.),
            NSEventModifierFlags::empty(),
            0.,
            0,
            None,
            NUDGE,
            0,
            0,
        );
        if let (Some(mtm), Some(nudge)) = (MainThreadMarker::new(), nudge) {
            NSApplication::sharedApplication(mtm).postEvent_atStart(&nudge, true);
        }
    }

    /// The next event in the queue, waited for until this date, and whether it is taken out of the queue.
    fn next(
        &self,
        application: &NSApplication,
        until: &NSDate,
        taken: bool,
    ) -> Option<Retained<NSEvent>> {
        self.begin();
        self.hearing.set(true);
        let event = application.nextEventMatchingMask_untilDate_inMode_dequeue(
            NSEventMask::Any,
            Some(until),
            // SAFETY: a constant of the system's, alive for as long as the process.
            unsafe { NSDefaultRunLoopMode },
            taken,
        );
        self.hearing.set(false);
        if taken {
            // The nudge is out of the queue, wherever it was asked for, or it does no harm if there is another.
            self.nudged.set(false);
        }
        event
    }

    /// Sends on the events there are, after a sleep until the first of them for as long as the handler said.
    fn hear(&self, application: &NSApplication, wait: Wait) {
        let until = match wait {
            Wait::Until(at) => date(at),
            Wait::Event => NSDate::distantFuture(),
            Wait::Poll | Wait::Quit => NSDate::distantPast(),
        };
        self.since.set(None);
        self.asleep.set(true);
        let mut event = self.next(application, &until, true);
        self.asleep.set(false);
        self.held.set(false);
        let began = Instant::now();
        self.since.set(Some(began));
        while let Some(at_hand) = event {
            // One that waits is only looked at: the system may ask for it itself, to learn what the one at hand becomes.
            let more = self
                .next(application, &NSDate::distantPast(), false)
                .is_some();
            self.more.set(more);
            sent(application, &at_hand);
            self.more.set(false);
            // What came while the last one was answered waits for the handler's turn, and so does what comes faster
            // than it is answered: input that never rests in one window keeps no other waiting.
            if !more || began.elapsed() > HEARING {
                break;
            }
            event = self.next(application, &NSDate::distantPast(), true);
        }
        // The thread is back, and nothing of the system's rests until the handler's turn any more.
        if let Some(pulse) = &*self.pulse.borrow() {
            pulse.after(None);
        }
    }

    /// Lets go of what closed. The system must not be doing anything with it.
    fn bury(&self) {
        let closed = self.closed.take();
        if !closed.is_empty() {
            // What they were made of goes now, not once the sleep that follows is over.
            autoreleasepool(|_| drop(closed));
        }
    }
}

/// Hands the handler what waits for it, unless it is running: then the call that runs it hands it over.
fn drain() {
    let _ = LOOP.try_with(|state| {
        state.hand(|handler| {
            let handed = state.deliver(handler);
            if state.sleeps() {
                // The sleep was measured before this report: the loop wakes and asks the handler again.
                if handed {
                    state.nudge();
                }
            } else if state
                .since
                .get()
                .is_some_and(|since| since.elapsed() > HEARING)
            {
                // The system keeps the thread, in a loop that never rests or without one.
                autoreleasepool(|_| state.turn_of(handler));
            }
        });
    });
}

/// Keeps a report of a window until the handler is free.
fn push(view: usize, key: u32, message: Message) {
    let _ = LOOP.try_with(|state| {
        let report = Waiting::Report(view, key, message, state.more.get());
        state.queue.borrow_mut().push_back(report);
    });
}

/// The date an instant is, as the system counts.
fn date(at: Instant) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSinceNow(at.saturating_duration_since(Instant::now()).as_secs_f64())
}

/// What wakes the loop, which may have no window yet and may not run yet. `None` on any thread but the main one, the
/// only one AppKit serves.
pub fn waker() -> Option<Waker> {
    MainThreadMarker::new()?;
    LOOP.with(|state| {
        let mut kept = state.waker.borrow_mut();
        if kept.is_none() {
            *kept = Waker::new();
        }
        kept.clone()
    })
}

/// Whether the person chose in the system's settings that programs are dark. `None` on any thread but the first.
pub fn dark() -> Option<bool> {
    let application = NSApplication::sharedApplication(MainThreadMarker::new()?);
    // SAFETY: constants of the system's, alive for as long as the process.
    let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    let looks = NSArray::from_slice(&[light, dark]);
    let nearest = application.effectiveAppearance();
    let nearest = nearest.bestMatchFromAppearancesWithNames(&looks)?;
    Some(&*nearest == dark)
}

/// What a run leaves in the thread. It goes however the run ends, the handler first: by the end of the thread, what a
/// handler needs to let go of its windows may be gone.
struct Run<'a> {
    state: &'a Loop,
    application: &'a NSApplication,
}

impl Drop for Run<'_> {
    fn drop(&mut self) {
        let Self { state, application } = self;
        state.handler.replace(None);
        state.shown.set(false);
        state.pulse.replace(None);
        state.queue.borrow_mut().clear();
        state.carried.replace(None);
        state.bury();
        if let Some(waker) = state.waker.take() {
            waker.deafen();
        }
        application.setDelegate(None);
        state.delegate.replace(None);
    }
}

/// Runs the loop of the application's windows until `handler` asks to quit, and gives the handler back. Call it on the
/// main thread, the one that made the windows.
pub fn run<H: Handler + 'static>(handler: H) -> H {
    let Some(mtm) = MainThreadMarker::new() else {
        return handler;
    };
    let application = application::ready(mtm);
    let handler = Rc::new(RefCell::new(handler));
    LOOP.with(|state| {
        let shared: Rc<RefCell<dyn Handler>> = handler.clone();
        state.handler.replace(Some(shared));
        let _run = Run {
            state,
            application: &application,
        };
        state.quit.set(false);
        state.held.set(false);
        state.pulse.replace(Pulse::new());
        let mut wait = Wait::Poll;
        while wait != Wait::Quit {
            // What AppKit made for one turn of the loop is released with it.
            wait = autoreleasepool(|_| {
                state.bury();
                state.hear(&application, wait);
                state.deliver(&mut *handler.borrow_mut());
                if state.quit.get() {
                    return Wait::Quit;
                }
                // What the application was started for is told before it is asked for its windows.
                match state.launch.get() {
                    // The system says so as it is first asked for an event, unless there is one: a wake is.
                    Launch::Going if !application::launched() => return Wait::Event,
                    Launch::For(until) if Instant::now() < until => return Wait::Until(until),
                    _ => state.launch.set(Launch::Over),
                }
                let again = handler.borrow_mut().turn();
                // What the handler asks of its windows in its turn may be reported before the turn is over. It is taken
                // now: the system shows what became of them as it is next asked for events, and what they are drawn with
                // is to be there by then. A wake keeps the loop from nothing: one that comes in every turn would do so
                // for good.
                let reported = state.reports();
                if reported {
                    state.deliver(&mut *handler.borrow_mut());
                }
                if again || reported {
                    return Wait::Poll;
                }
                let wait = handler.borrow_mut().idle();
                if wait != Wait::Quit && state.waits() {
                    return Wait::Poll;
                }
                wait
            });
        }
    });
    match Rc::try_unwrap(handler) {
        Ok(handler) => handler.into_inner(),
        // The loop's own reference was just dropped, and a view holds one only while it runs.
        Err(_) => unreachable!("the handler is still shared after its loop ended"),
    }
}

/// The modifiers held now, whichever window has the keyboard.
pub fn held() -> Held {
    view::held(NSEvent::modifierFlags_class())
}

/// Sends one event on, or takes it for the loop's own.
fn sent(application: &NSApplication, event: &NSEvent) {
    let kind = event.r#type();
    // Its arrival is its work: the loop is awake.
    if kind == NSEventType::ApplicationDefined && event.subtype().0 == NUDGE {
        return;
    }
    // The system does not send a key's release on while Command is held: the window that has the keyboard is
    // told directly, so a key that went down is always heard to come up.
    if kind == NSEventType::KeyUp
        && event
            .modifierFlags()
            .contains(NSEventModifierFlags::Command)
        && let Some(window) = application.keyWindow()
    {
        window.sendEvent(event);
        return;
    }
    application.sendEvent(event);
}

/// A window, owned: it is closed when it is dropped, on the main thread, and nothing more is reported of it.
pub struct Window {
    window: Main<Retained<NSWindow>>,
    view: Main<Retained<View>>,
    /// The view, as a renderer is given it.
    handle: usize,
}

impl std::fmt::Debug for Window {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Window")
            .field("view", &self.handle)
            .finish()
    }
}

/// The height of the main screen, from whose top places are counted.
fn top(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm)
        .firstObject()
        .map_or(0., |screen| screen.frame().size.height)
}

/// The top left corner of a part of the desktop, counted from there, and its size.
fn from_top(area: NSRect, mtm: MainThreadMarker) -> Area {
    let (corner, size) = (area.origin, area.size);
    let y = top(mtm) - corner.y - size.height;
    ((corner.x, y), (size.width, size.height))
}

/// What the system says of a screen.
fn told(screen: &NSScreen, mtm: MainThreadMarker) -> Screen {
    let (position, size) = from_top(screen.frame(), mtm);
    Screen {
        position,
        size,
        free: from_top(screen.visibleFrame(), mtm),
        scale: screen.backingScaleFactor(),
    }
}

/// Physical pixels to a point on the screen that has this place, counted from the top left of the main one.
pub fn scale_at(x: f64, y: f64) -> Option<f64> {
    let mtm = MainThreadMarker::new()?;
    let at = NSPoint::new(x, top(mtm) - y);
    let screens = NSScreen::screens(mtm);
    let there = screens
        .iter()
        .find(|screen| NSMouseInRect(at, screen.frame(), false));
    there.map(|screen| screen.backingScaleFactor())
}

/// Makes a window that stands alone, as `open` describes it.
fn alone(open: &Open, mtm: MainThreadMarker) -> Retained<NSWindow> {
    let mut style =
        NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable;
    if open.resizable {
        style |= NSWindowStyleMask::Resizable;
    }
    if !open.framed {
        style |= NSWindowStyleMask::FullSizeContentView;
    }
    // SAFETY: the window is made on the main thread, and its owner has AppKit never release it itself.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            AREA,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // Two windows of a program are two windows, whatever the desktop makes of documents.
    window.setTabbingMode(NSWindowTabbingMode::Disallowed);
    if !open.framed {
        // The bar is still there for the system, which is what keeps the shadow, the corners and the edges;
        // it shows nothing and moves nothing, so the view under it hears every press.
        window.setTitlebarAppearsTransparent(true);
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        window.setMovable(false);
        for button in [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(button) = window.standardWindowButton(button) {
                button.setHidden(true);
            }
        }
    }
    window
}

impl Window {
    /// Makes a window, hidden, with no size asked of it yet unless it is attached. `None` on any thread but the main
    /// one, the only one AppKit serves.
    pub fn open(open: &Open) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        application::ready(mtm);
        let window = match open.against {
            Some((to, place)) => Attached::new(to.window.get(mtm), place, mtm).into_super(),
            None => alone(open, mtm),
        };
        // SAFETY: the owner below keeps the window for as long as anything is asked of it.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&NSString::from_str(open.title));
        if open.transparent {
            window.setOpaque(false);
            window.setBackgroundColor(Some(&NSColor::clearColor()));
        }
        let view = View::new(mtm, AREA, open.key);
        window.setContentView(Some(&view));
        window.makeFirstResponder(Some(&view));
        // SAFETY: the view is the window's delegate for as long as the window has it as its content, and the
        // owner below keeps both.
        unsafe {
            let delegate: &AnyObject = &view;
            let _: () = msg_send![&*window, setDelegate: delegate];
        }
        view.listen();
        Some(Self {
            handle: Retained::as_ptr(&view) as usize,
            window: Main::new(window, mtm),
            view: Main::new(view, mtm),
        })
    }

    /// The window and its view, on the main thread.
    fn parts(&self) -> Option<(&NSWindow, &View, MainThreadMarker)> {
        let mtm = MainThreadMarker::new()?;
        Some((self.window.get(mtm), self.view.get(mtm), mtm))
    }

    /// Physical pixels to a point on the screen the window is on.
    pub fn scale(&self) -> f64 {
        self.parts()
            .map_or(1., |(window, ..)| window.backingScaleFactor())
    }

    /// The size of the view.
    pub fn size(&self) -> (f64, f64) {
        self.parts().map_or((0., 0.), |(_, view, _)| {
            let size = view.frame().size;
            (size.width, size.height)
        })
    }

    /// The outer top left corner.
    pub fn position(&self) -> (f64, f64) {
        self.outer().0
    }

    /// That corner, and the size with the frame.
    pub fn outer(&self) -> Area {
        let parts = self.parts();
        parts.map_or_else(Default::default, |(window, _, mtm)| {
            from_top(window.frame(), mtm)
        })
    }

    /// The corner and the size of the view.
    pub fn content(&self) -> Area {
        let parts = self.parts();
        parts.map_or_else(Default::default, |(window, _, mtm)| {
            from_top(attached::content(window), mtm)
        })
    }

    /// What the menu bar and the Dock leave of each screen that can show something of the window: the corner and the
    /// size. It is its own screen alone where each has spaces of its own.
    pub fn work_areas(&self) -> Vec<Area> {
        let Some((window, _, mtm)) = self.parts() else {
            return Vec::new();
        };
        let screens: Vec<_> = if NSScreen::screensHaveSeparateSpaces(mtm) {
            window.screen().into_iter().collect()
        } else {
            NSScreen::screens(mtm).to_vec()
        };
        let free = screens.iter().map(|one| from_top(one.visibleFrame(), mtm));
        free.collect()
    }

    /// The screen the window is on, or the main one while it is on none.
    pub fn screen(&self) -> Option<Screen> {
        let (window, _, mtm) = self.parts()?;
        let screen = window.screen().or_else(|| NSScreen::mainScreen(mtm))?;
        Some(told(&screen, mtm))
    }

    /// The screen most of the window will be on once it is shown. Before that the system need not say which one it is on.
    pub fn lands_on(&self) -> Option<Screen> {
        let (window, _, mtm) = self.parts()?;
        let frame = window.frame();
        let part = |screen: &NSScreen| {
            let size = NSIntersectionRect(frame, screen.frame()).size;
            size.width * size.height
        };
        let screens = NSScreen::screens(mtm).to_vec();
        // The main one is the first, and the last of those that have as much as any is found.
        let screens = screens.iter().rev();
        let most = screens.max_by(|one, other| part(one).total_cmp(&part(other)))?;
        Some(told(most, mtm))
    }

    /// How many pictures a second that screen shows at most, where the system says.
    pub fn refresh(&self) -> Option<f64> {
        let (window, _, mtm) = self.parts()?;
        let screen = window.screen().or_else(|| NSScreen::mainScreen(mtm))?;
        // An older system has no answer to it.
        if !available!(macos = 12.0) {
            return None;
        }
        let most = screen.maximumFramesPerSecond();
        (most > 0).then_some(most as f64)
    }

    /// Gives the view this size, keeping the window's top left corner where it is.
    pub fn resize(&self, width: f64, height: f64) {
        let Some((window, ..)) = self.parts() else {
            return;
        };
        let old = window.frame();
        let new = window.frameRectForContentRect(NSRect::new(
            NSPoint::new(0., 0.),
            NSSize::new(width, height),
        ));
        window.setFrame_display(
            NSRect::new(
                NSPoint::new(
                    old.origin.x,
                    old.origin.y + old.size.height - new.size.height,
                ),
                new.size,
            ),
            true,
        );
    }

    /// Moves the outer top left corner.
    pub fn move_to(&self, x: f64, y: f64) {
        if let Some((window, _, mtm)) = self.parts() {
            window.setFrameTopLeftPoint(NSPoint::new(x, top(mtm) - y));
        }
    }

    /// Puts the window in the middle of its screen, a little above the centre, as the system places a window
    /// that was given no place.
    pub fn center(&self) {
        if let Some((window, ..)) = self.parts() {
            window.center();
        }
    }

    /// Puts the window where the system puts one that opens beside `other`: a little to the right of it and below, so
    /// that both title bars are seen.
    pub fn cascade(&self, other: &Self) {
        if let (Some((window, ..)), Some((other, ..))) = (self.parts(), other.parts()) {
            let frame = other.frame();
            let corner = NSPoint::new(frame.origin.x, frame.origin.y + frame.size.height);
            // Put over the other one, it says where the next would go.
            let beside = window.cascadeTopLeftFromPoint(corner);
            window.cascadeTopLeftFromPoint(beside);
        }
    }

    /// The least and the most the view may be while the person resizes the window.
    pub fn limit(&self, least: Option<(f64, f64)>, most: Option<(f64, f64)>) {
        let Some((window, ..)) = self.parts() else {
            return;
        };
        let (width, height) = least.unwrap_or((1., 1.));
        window.setContentMinSize(NSSize::new(width, height));
        let (width, height) = most.unwrap_or((f64::from(f32::MAX), f64::from(f32::MAX)));
        window.setContentMaxSize(NSSize::new(width, height));
    }

    /// Shows the window, taking the keyboard or leaving it where it is, or hides it. One that is attached is seen once
    /// the other one is. The first window of a run comes to the front: the system does not say who started the program, and
    /// whoever did waits for it.
    pub fn show(&self, visible: bool, active: bool) {
        let Some((window, _, mtm)) = self.parts() else {
            return;
        };
        let attached = Attached::of(window);
        if let Some(one) = attached.filter(|_| visible) {
            one.join();
        }
        let first = visible && LOOP.with(|state| !state.shown.replace(true));
        match (visible, active) {
            (false, _) => application::withdraw(window, mtm, || window.orderOut(None)),
            (true, true) => self.focus(first),
            (true, false) if attached.is_some() => {}
            (true, false) => window.orderFrontRegardless(),
        }
    }

    /// Has an attached window stand there from now on, against the same one.
    pub fn stand(&self, place: Place) {
        if let Some(one) = self.parts().and_then(|(window, ..)| Attached::of(window)) {
            one.stand(place);
        }
    }

    /// Whether the window fills what the system lets a window fill.
    pub fn is_zoomed(&self) -> bool {
        // The system says so of every window without a frame.
        self.parts()
            .is_some_and(|(window, ..)| window.isZoomed() && Attached::of(window).is_none())
    }

    /// Fills the screen as the system's zoom does, or returns to the size before.
    pub fn zoom(&self, zoomed: bool) {
        if let Some((window, ..)) = self.parts()
            && window.isZoomed() != zoomed
        {
            window.zoom(None);
        }
    }

    /// Whether the window is in the Dock only.
    pub fn is_minimized(&self) -> bool {
        self.parts()
            .is_some_and(|(window, ..)| window.isMiniaturized())
    }

    /// Sends the window to the Dock.
    pub fn minimize(&self) {
        if let Some((window, ..)) = self.parts() {
            window.miniaturize(None);
        }
    }

    /// Whether the window is shown.
    pub fn is_visible(&self) -> bool {
        self.parts().is_some_and(|(window, ..)| window.isVisible())
    }

    /// Whether the window covers its screen in a space of its own.
    pub fn is_fullscreen(&self) -> bool {
        self.parts()
            .is_some_and(|(window, ..)| window.styleMask().contains(NSWindowStyleMask::FullScreen))
    }

    /// Covers the screen in a space of its own, or returns to the desktop.
    pub fn set_fullscreen(&self, fullscreen: bool) {
        if let Some((window, ..)) = self.parts()
            && window.styleMask().contains(NSWindowStyleMask::FullScreen) != fullscreen
        {
            window.toggleFullScreen(None);
        }
    }

    /// Keeps the window above ordinary ones, or among them.
    pub fn set_floating(&self, floating: bool) {
        if let Some((window, ..)) = self.parts() {
            window.setLevel(if floating {
                NSFloatingWindowLevel
            } else {
                NSNormalWindowLevel
            });
        }
    }

    /// Gives the window the keyboard, and has it come to the front with its application. The system lets the program come
    /// that the person uses, or did something in last, also by a shortcut. With `leave`, which another program
    /// [gave](let_forward), it comes whatever the system says: of a program that is not a bundle that knows of no leave.
    pub fn focus(&self, leave: bool) {
        if let Some((window, _, mtm)) = self.parts() {
            // From the Dock one that is attached comes with the window it belongs to, and not without it.
            if let Some(one) = Attached::of(window) {
                one.root().orderFront(None);
            }
            if window.isMiniaturized() {
                window.deminiaturize(None);
            }
            window.makeKeyAndOrderFront(None);
            application::activate(mtm, leave);
        }
    }

    /// Has the application's icon in the Dock ask for the person's attention, once.
    pub fn attention(&self) {
        if let Some(mtm) = MainThreadMarker::new() {
            NSApplication::sharedApplication(mtm)
                .requestUserAttention(NSRequestUserAttentionType::InformationalRequest);
        }
    }

    /// Names the window.
    pub fn set_title(&self, title: &str) {
        if let Some((window, ..)) = self.parts() {
            window.setTitle(&NSString::from_str(title));
        }
    }

    /// The cursor shown while the mouse is over the view.
    pub fn set_cursor(&self, shape: Shape) {
        if let Some((window, view, _)) = self.parts()
            && view.set_cursor(shape)
        {
            window.invalidateCursorRectsForView(view);
        }
    }

    /// Lets the system move the window with the press in progress.
    pub fn drag(&self) {
        if let Some((window, _, mtm)) = self.parts()
            && let Some(event) = NSApplication::sharedApplication(mtm).currentEvent()
            // It may be a press in another window, or none.
            && event.window(mtm).is_some_and(|of| *of == *window)
        {
            window.performWindowDragWithEvent(&event);
        }
    }

    /// Has the system report [`Message::Paint`].
    pub fn redraw(&self) {
        if let Some((_, view, _)) = self.parts() {
            view.setNeedsDisplay(true);
        }
    }

    /// The window shows what [`Self::show_pixels`] is given from now on. What drew there before is gone, and goes from
    /// sight with the first picture.
    pub fn take_pixels(&self) {
        if let Some((_, view, _)) = self.parts() {
            view.take_pictures();
        }
    }

    /// Shows a picture of the whole view: `size` physical pixels, `0xAARRGGBB` and premultiplied. The alpha counts in a
    /// window that can be seen through.
    pub fn show_pixels(&self, size: (u32, u32), pixels: &[u32]) {
        if let Some((window, view, _)) = self.parts() {
            view.show_picture(size, pixels, !window.isOpaque());
        }
    }

    /// Lets go of all that was drawn in the view before what draws there now, which is seen in its place.
    pub fn covered(&self) {
        if let Some((_, view, _)) = self.parts() {
            view.show_last();
        }
    }

    /// Says what is typed into this window from now on.
    pub fn compose(&self, typed: Typed) {
        if let Some((_, view, _)) = self.parts() {
            view.compose(typed);
        }
    }

    /// Tells the input system where the caret is, in points of the view: it places what it shows beside that
    /// rectangle.
    pub fn caret(&self, x: f64, y: f64, width: f64, height: f64) {
        if let Some((_, view, _)) = self.parts() {
            view.caret(NSRect::new(NSPoint::new(x, y), NSSize::new(width, height)));
        }
    }

    /// Answers whether what was last reported over the window would be taken there, or was as it was let go.
    pub fn accept(&self, accepted: bool) {
        if let Some((_, view, _)) = self.parts() {
            view.accept(accepted);
        }
    }

    /// Has the system carry something with the press in progress in this window, which hears no more of that. The
    /// handler hears where it is and [how it ended](Session), also if it could not begin. It goes on without the window.
    pub fn carry(&self, carry: &Carry) {
        if let Some((window, view, mtm)) = self.parts() {
            carry::carry(window, view, carry, mtm);
        }
    }

    /// Moves the window so that this point of its view is at that place, from the top left of the main screen.
    pub fn hold(&self, grip: (f64, f64), at: (f64, f64)) {
        if let Some((window, _, mtm)) = self.parts() {
            let (corner, frame) = (attached::corner(window), window.frame());
            window.setFrameOrigin(NSPoint::new(
                at.0 - grip.0 + frame.origin.x - corner.x,
                top(mtm) - at.1 + grip.1 + frame.origin.y - corner.y,
            ));
        }
    }

    /// Whether the mouse, and what is carried with it, is over the window, or goes through to what is under it.
    pub fn let_through(&self, through: bool) {
        // What was never set is the system's to decide: it lets the mouse through where a window shows nothing.
        if let Some((window, ..)) = self.parts()
            && window.ignoresMouseEvents() != through
        {
            window.setIgnoresMouseEvents(through);
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let Some((window, view, mtm)) = self.parts() else {
            return;
        };
        view.leave();
        window.setDelegate(None);
        application::withdraw(window, mtm, || window.close());
        let _ = LOOP.try_with(|state| {
            // What was heard of it and not taken yet goes too: its owner may call the next window by the same key.
            let of_this =
                |waiting: &Waiting| matches!(waiting, Waiting::Report(view, ..) if *view == self.handle);
            state.queue.borrow_mut().retain(|waiting| !of_this(waiting));
            // It may close from inside something the system does with it. The loop lets go of it once that is over.
            if state.handler.borrow().is_some() {
                let kept = (window.retain(), view.retain());
                state.closed.borrow_mut().push(Box::new(kept));
            }
        });
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let view = NonNull::new(self.handle as *mut c_void).ok_or(HandleError::Unavailable)?;
        // SAFETY: the view exists for as long as `self`, which the handle borrows.
        Ok(unsafe {
            WindowHandle::borrow_raw(RawWindowHandle::AppKit(AppKitWindowHandle::new(view)))
        })
    }
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::appkit())
    }
}
