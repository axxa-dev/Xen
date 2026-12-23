#![cfg(target_os = "macos")]
#![warn(missing_docs)]
//! An AppKit window and the loop that hears it (D-0041).
//!
//! A view that hears the system is an Objective-C class, and declaring one is `unsafe`; so are a few calls AppKit
//! has no safe binding for. They live here, behind an interface that has none, so that the engine keeps
//! `#![forbid(unsafe_code)]`. This crate holds no engine logic and no policy: it decodes what the system reports
//! into [`Message`]s and carries out what it is asked.
//!
//! The loop is this crate's own: it takes each event from the application's queue and sends it on, so it decides
//! how long to sleep and nothing runs between two events that it did not start. The view never calls the
//! [`Handler`] while the handler runs. What the system reports is queued and handed over in order once the
//! handler is free, so a request the handler makes of its window from inside a report cannot re-enter it. While
//! the system holds the loop (a resize by the frame), a timer gives the handler its turn.
//!
//! Lengths and places are in points, the system's logical unit, with the origin at the top left.

mod view;

use objc2::{
    MainThreadMarker, MainThreadOnly, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::AnyObject,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSEvent,
    NSEventMask, NSEventModifierFlags, NSEventType, NSFloatingWindowLevel, NSMenu, NSMenuItem,
    NSNormalWindowLevel, NSRequestUserAttentionType, NSScreen, NSWindow, NSWindowButton,
    NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSPoint, NSRect, NSSize, NSString};
use raw_window_handle::{
    AppKitWindowHandle, DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle,
    RawWindowHandle, WindowHandle,
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ffi::c_void,
    mem::ManuallyDrop,
    path::PathBuf,
    ptr::NonNull,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed},
    },
    time::Instant,
};
use view::View;

/// The subtype of the event another thread posts to ask the loop for its turn.
const WAKE: i16 = 0x5845;
/// The subtype of the event the loop posts to itself: a report was handed over while it slept, so the handler
/// is asked again how long the sleep may be.
const NUDGE: i16 = 0x5846;

/// What a window is from the moment it is made.
#[derive(Clone, Copy, Debug)]
pub struct Open<'a> {
    /// The name in the title bar and the window list.
    pub title: &'a str,
    /// Whether the system draws the title bar. A window without one keeps its shadow, its corners, its edges that
    /// resize and its place in the system's window management: only the bar's pixels go.
    pub framed: bool,
    /// Whether the person may resize it.
    pub resizable: bool,
    /// Whether what is behind the window shows where it paints nothing.
    pub transparent: bool,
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
    /// They are held here. [`Window::accept_files`] answers whether they would be taken.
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
    /// The person asked for the window to close, or for the application to quit.
    Close,
    /// The window is to be drawn.
    Paint,
    /// The view or its scale changed.
    Size,
    /// The window moved, or its state changed: minimized, zoomed, covering the screen.
    Moved,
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
    /// [`Waker::wake`] was called.
    Wake,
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

/// What hears a window.
pub trait Handler {
    /// Takes one report. Never called while it or [`idle`](Self::idle) runs.
    fn message(&mut self, message: Message);
    /// The handler's turn once every report was taken.
    fn idle(&mut self) -> Wait;
}

/// A screen, in points from the top left of the main one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    /// The top left corner.
    pub position: (f64, f64),
    /// The size.
    pub size: (f64, f64),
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

/// The application object, for the one call that other threads may make of it.
static APPLICATION: AtomicPtr<AnyObject> = AtomicPtr::new(std::ptr::null_mut());

/// Asks the loop for its turn, from any thread.
#[derive(Clone, Debug)]
pub struct Waker {
    woken: Arc<AtomicBool>,
}

impl Waker {
    /// Has the loop report [`Message::Wake`]. Calls before that report is taken are one.
    pub fn wake(&self) {
        if self.woken.swap(true, Relaxed) {
            return;
        }
        let application = APPLICATION.load(Relaxed);
        if application.is_null() {
            return;
        }
        autoreleasepool(|_| {
            if let Some(event) = event(WAKE) {
                // SAFETY: the application object lives as long as the process, and posting an event is the one
                // message AppKit documents as allowed from any thread.
                let _: () = unsafe { msg_send![application, postEvent: &*event, atStart: false] };
            }
        });
    }
}

/// What the main thread's loop keeps.
struct Loop {
    queue: RefCell<VecDeque<Message>>,
    handler: RefCell<Option<Rc<RefCell<dyn Handler>>>>,
    /// Whether the system holds the loop.
    held: Cell<bool>,
    /// Whether the loop sleeps in the system, which may call the view from there.
    asleep: Cell<bool>,
    /// What the handler last said of its sleep while the system held the loop.
    wait: Cell<Option<Wait>>,
    quit: Cell<bool>,
    woken: RefCell<Option<Arc<AtomicBool>>>,
}

thread_local! {
    static LOOP: Loop = const {
        Loop {
            queue: RefCell::new(VecDeque::new()),
            handler: RefCell::new(None),
            held: Cell::new(false),
            asleep: Cell::new(false),
            wait: Cell::new(None),
            quit: Cell::new(false),
            woken: RefCell::new(None),
        }
    };
}

fn push(message: Message) {
    let _ = LOOP.try_with(|state| state.queue.borrow_mut().push_back(message));
}

/// Hands the handler what is queued, unless it is running: then the call that runs it hands it over. While the
/// system holds the loop the handler also takes its turn here, and says when it wants the next.
fn drain() {
    let _ = LOOP.try_with(|state| {
        let Some(handler) = state.handler.borrow().clone() else {
            return;
        };
        let Ok(mut handler) = handler.try_borrow_mut() else {
            return;
        };
        let mut handed = false;
        loop {
            let next = state.queue.borrow_mut().pop_front();
            let Some(message) = next else { break };
            handler.message(message);
            handed = true;
        }
        if state.held.get() {
            let wait = handler.idle();
            if wait == Wait::Quit {
                state.quit.set(true);
            }
            state.wait.set(Some(wait));
        } else if handed && state.asleep.get() {
            // The sleep was measured before this report: the loop wakes and asks the handler again.
            nudge();
        }
    });
}

/// An event of this crate's own, which carries nothing but its subtype.
fn event(subtype: i16) -> Option<Retained<NSEvent>> {
    NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
        NSEventType::ApplicationDefined,
        NSPoint::new(0., 0.),
        NSEventModifierFlags::empty(),
        0.,
        0,
        None,
        subtype,
        0,
        0,
    )
}

/// Wakes the loop from the main thread.
fn nudge() {
    if let (Some(mtm), Some(event)) = (MainThreadMarker::new(), event(NUDGE)) {
        NSApplication::sharedApplication(mtm).postEvent_atStart(&event, true);
    }
}

/// Says the system holds the loop, or let go of it.
fn hold(held: bool) {
    let _ = LOOP.try_with(|state| {
        state.held.set(held);
        state.wait.set(None);
    });
}

/// When the handler wants its next turn while the system holds the loop.
fn held_wait() -> Option<Wait> {
    LOOP.try_with(|state| state.wait.get()).ok().flatten()
}

/// The date an instant is, as the system counts.
fn date(at: Instant) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSinceNow(at.saturating_duration_since(Instant::now()).as_secs_f64())
}

/// Runs the loop of the application until `handler` asks to quit, and gives the handler back. Call it on the
/// main thread, the one that made the window.
pub fn run<H: Handler + 'static>(handler: H) -> H {
    let handler = Rc::new(RefCell::new(handler));
    LOOP.with(|state| {
        let shared: Rc<RefCell<dyn Handler>> = handler.clone();
        state.handler.replace(Some(shared));
        state.quit.set(false);
    });
    if let Some(mtm) = MainThreadMarker::new() {
        let application = NSApplication::sharedApplication(mtm);
        let mut wait = Wait::Poll;
        while wait != Wait::Quit {
            // What AppKit made for one turn of the loop is released with it.
            wait = autoreleasepool(|_| {
                let until = match wait {
                    Wait::Until(at) => date(at),
                    Wait::Event => NSDate::distantFuture(),
                    Wait::Poll | Wait::Quit => NSDate::distantPast(),
                };
                let mut until = Some(until);
                // The first event is waited for as the handler said; every one already there follows it.
                loop {
                    let first = until.is_some();
                    LOOP.with(|state| state.asleep.set(first));
                    let event = application.nextEventMatchingMask_untilDate_inMode_dequeue(
                        NSEventMask::Any,
                        until
                            .take()
                            .or_else(|| Some(NSDate::distantPast()))
                            .as_deref(),
                        // SAFETY: a constant of the system's, alive for as long as the process.
                        unsafe { NSDefaultRunLoopMode },
                        true,
                    );
                    LOOP.with(|state| state.asleep.set(false));
                    let Some(event) = event else { break };
                    sent(&application, &event);
                }
                drain();
                if LOOP.with(|state| state.quit.get()) {
                    return Wait::Quit;
                }
                let wait = handler.borrow_mut().idle();
                // What the handler asked of its window in its turn may have been reported meanwhile.
                if wait != Wait::Quit && LOOP.with(|state| !state.queue.borrow().is_empty()) {
                    return Wait::Poll;
                }
                wait
            });
        }
    }
    LOOP.with(|state| {
        state.handler.replace(None);
        state.queue.borrow_mut().clear();
        state.held.set(false);
    });
    match Rc::try_unwrap(handler) {
        Ok(handler) => handler.into_inner(),
        // The loop's own reference was just dropped, and the view holds one only while it runs.
        Err(_) => unreachable!("the handler is still shared after its loop ended"),
    }
}

/// Sends one event on, or takes it for the loop's own.
fn sent(application: &NSApplication, event: &NSEvent) {
    let kind = event.r#type();
    if kind == NSEventType::ApplicationDefined {
        match event.subtype().0 {
            WAKE => {
                let _ = LOOP.try_with(|state| {
                    if let Some(woken) = &*state.woken.borrow() {
                        woken.store(false, Relaxed);
                    }
                });
                push(Message::Wake);
                return;
            }
            // Its arrival is its work: the loop is awake.
            NUDGE => return,
            _ => {}
        }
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

/// A window, owned: it is closed when its last owner lets go on the main thread.
pub struct Window {
    window: Main<Retained<NSWindow>>,
    view: Main<Retained<View>>,
    /// The view, as a renderer is given it.
    handle: usize,
    woken: Arc<AtomicBool>,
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

/// The menu every application has: the items that hide it and the one that quits it.
fn menu(application: &NSApplication, mtm: MainThreadMarker) {
    let bar = NSMenu::new(mtm);
    let item = NSMenuItem::new(mtm);
    let items = NSMenu::new(mtm);
    let add = |title: &str, action: objc2::runtime::Sel, key: &str, with: NSEventModifierFlags| {
        // SAFETY: the action is a message of the application object, which is where an item without a target
        // sends it.
        let entry = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(action),
                &NSString::from_str(key),
            )
        };
        entry.setKeyEquivalentModifierMask(with);
        items.addItem(&entry);
    };
    let command = NSEventModifierFlags::Command;
    add("Hide", objc2::sel!(hide:), "h", command);
    add(
        "Hide Others",
        objc2::sel!(hideOtherApplications:),
        "h",
        command | NSEventModifierFlags::Option,
    );
    add("Show All", objc2::sel!(unhideAllApplications:), "", command);
    items.addItem(&NSMenuItem::separatorItem(mtm));
    add("Quit", objc2::sel!(terminate:), "q", command);
    item.setSubmenu(Some(&items));
    bar.addItem(&item);
    application.setMainMenu(Some(&bar));
}

impl Window {
    /// Makes a window, hidden, with no size asked of it yet. `None` on any thread but the main one, the only
    /// one AppKit serves.
    pub fn open(open: &Open) -> Option<Arc<Self>> {
        let mtm = MainThreadMarker::new()?;
        let application = NSApplication::sharedApplication(mtm);
        if APPLICATION.load(Relaxed).is_null() {
            APPLICATION.store(Retained::as_ptr(&application).cast_mut().cast(), Relaxed);
            // A program that is not a bundle is still an application with windows and a place in the Dock.
            application.setActivationPolicy(NSApplicationActivationPolicy::Regular);
            menu(&application, mtm);
            application.finishLaunching();
        }
        let mut style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable;
        if open.resizable {
            style |= NSWindowStyleMask::Resizable;
        }
        if !open.framed {
            style |= NSWindowStyleMask::FullSizeContentView;
        }
        let area = NSRect::new(NSPoint::new(0., 0.), NSSize::new(640., 480.));
        // SAFETY: the window is made on the main thread and never released by AppKit itself (below).
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                area,
                style,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        window.setTitle(&NSString::from_str(open.title));
        window.setAcceptsMouseMovedEvents(true);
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
        if open.transparent {
            window.setOpaque(false);
            window.setBackgroundColor(Some(&NSColor::clearColor()));
        }
        let woken = Arc::new(AtomicBool::new(false));
        LOOP.with(|state| state.woken.replace(Some(woken.clone())));
        let view = View::new(mtm, area);
        window.setContentView(Some(&view));
        window.makeFirstResponder(Some(&view));
        // SAFETY: the view is the window's delegate for as long as the window has it as its content, and the
        // owner below keeps both.
        unsafe {
            let delegate: &AnyObject = &view;
            let _: () = msg_send![&*window, setDelegate: delegate];
        }
        view.listen();
        Some(Arc::new(Self {
            handle: Retained::as_ptr(&view) as usize,
            window: Main::new(window, mtm),
            view: Main::new(view, mtm),
            woken,
        }))
    }

    /// The window and its view, on the main thread.
    fn parts(&self) -> Option<(&NSWindow, &View, MainThreadMarker)> {
        let mtm = MainThreadMarker::new()?;
        Some((self.window.get(mtm), self.view.get(mtm), mtm))
    }

    /// What wakes the loop.
    pub fn waker(&self) -> Waker {
        Waker {
            woken: self.woken.clone(),
        }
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
        self.parts().map_or((0., 0.), |(window, _, mtm)| {
            let frame = window.frame();
            (
                frame.origin.x,
                top(mtm) - frame.origin.y - frame.size.height,
            )
        })
    }

    /// The screen the window is on, or the main one while it is on none.
    pub fn screen(&self) -> Option<Screen> {
        let (window, _, mtm) = self.parts()?;
        let screen = window.screen().or_else(|| NSScreen::mainScreen(mtm))?;
        let frame = screen.frame();
        Some(Screen {
            position: (
                frame.origin.x,
                top(mtm) - frame.origin.y - frame.size.height,
            ),
            size: (frame.size.width, frame.size.height),
            scale: screen.backingScaleFactor(),
        })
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

    /// Shows the window, taking the keyboard or leaving it where it is, or hides it.
    pub fn show(&self, visible: bool, active: bool) {
        let Some((window, _, mtm)) = self.parts() else {
            return;
        };
        match (visible, active) {
            (false, _) => window.orderOut(None),
            (true, false) => window.orderFrontRegardless(),
            (true, true) => {
                window.makeKeyAndOrderFront(None);
                activate(mtm);
            }
        }
    }

    /// Whether the window fills what the system lets a window fill.
    pub fn is_zoomed(&self) -> bool {
        self.parts().is_some_and(|(window, ..)| window.isZoomed())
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

    /// Brings the application and the window to the front and gives the window the keyboard.
    pub fn focus(&self) {
        if let Some((window, _, mtm)) = self.parts() {
            window.makeKeyAndOrderFront(None);
            activate(mtm);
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

    /// Lets the input system compose for this window, or keeps it out of the way of the keys.
    pub fn compose(&self, enabled: bool) {
        if let Some((_, view, _)) = self.parts() {
            view.compose(enabled);
        }
    }

    /// Tells the input system where the caret is, in points of the view: it places what it shows beside that
    /// rectangle.
    pub fn caret(&self, x: f64, y: f64, width: f64, height: f64) {
        if let Some((_, view, _)) = self.parts() {
            view.caret(NSRect::new(NSPoint::new(x, y), NSSize::new(width, height)));
        }
    }

    /// Answers whether the files last reported over the window would be taken there.
    pub fn accept_files(&self, accepted: bool) {
        if let Some((_, view, _)) = self.parts() {
            view.accept(accepted);
        }
    }
}

/// Brings the application to the front.
fn activate(mtm: MainThreadMarker) {
    #[allow(
        deprecated,
        reason = "the request without this flag is refused to a program that is not a bundle"
    )]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
}

impl Drop for Window {
    fn drop(&mut self) {
        if let Some((window, ..)) = self.parts() {
            window.close();
        }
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
