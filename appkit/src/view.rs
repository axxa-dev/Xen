//! The view that fills the window and hears everything the system says of it.
//!
//! One Objective-C class is the content view, the window's delegate and the client of the input system: each of those
//! is a set of messages AppKit sends, and all of them end in the same queue, with the window they are about.

use crate::{
    Carried, Files, Held, Message, Mouse, MouseButton, Phase, Shape, Typed,
    attached::{self, Attached},
    carry, drain, push,
};
use objc2::{
    AnyThread as _, DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSAllRomanInputSourcesLocaleIdentifier, NSCursor, NSDragOperation, NSDraggingInfo, NSEvent,
    NSEventModifierFlags, NSEventPhase, NSPasteboard, NSPasteboardTypeFileURL, NSResponder,
    NSTextInputClient, NSTextInputContext, NSTrackingArea, NSTrackingAreaOptions, NSView, NSWindow,
    NSWindowDelegate, NSWindowOcclusionState,
};
use objc2_core_graphics::CGEvent;
use objc2_foundation::{
    NSArray, NSAttributedString, NSAttributedStringKey, NSNotFound, NSNotification, NSPoint,
    NSRange, NSRangePointer, NSRect, NSString, NSUInteger, NSURL,
};
use std::{
    cell::{Cell, OnceCell, RefCell},
    path::PathBuf,
};

// The system's own field for a password does the same while it has the keyboard. AppKit has no name for it.
#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    safe fn EnableSecureEventInput() -> i32;
    safe fn DisableSecureEventInput() -> i32;
}

/// What the view keeps between two messages.
pub(crate) struct State {
    /// What the window's owner calls it.
    key: u32,
    /// Whether its owner let go of it: nothing more is reported of it.
    gone: Cell<bool>,
    /// The text the input system is composing.
    marked: RefCell<String>,
    /// What is typed: only text and passwords are handed to the input system.
    typing: Cell<Typed>,
    /// What stands between the view and the input system while a password is typed, once one was.
    latin: OnceCell<Retained<NSTextInputContext>>,
    /// Whether the keys are kept from other programs on behalf of this view.
    guarded: Cell<bool>,
    /// Where that field's caret is, in the view.
    caret: Cell<NSRect>,
    /// Whether a key is with the input system right now.
    interpreting: Cell<bool>,
    /// What the input system inserted for the key it is interpreting.
    typed: RefCell<Option<String>>,
    /// Whether the input system took that key for a composition.
    took: Cell<bool>,
    cursor: RefCell<Retained<NSCursor>>,
    /// Whether the mouse is over the view, and whether the handler takes it to be: a press holds it there until it is
    /// let go.
    over: Cell<bool>,
    inside: Cell<bool>,
    /// The buttons that went down in the view and were not heard to come up, one bit each as the system numbers them.
    buttons: Cell<NSUInteger>,
    /// Where the corner of the view was on the screen as the first of them did, and where the mouse was last.
    grip: Cell<NSPoint>,
    mouse: Cell<NSPoint>,
    /// What is held over the view, if that is anything to it, and whether it would be taken where it is.
    dragged: Cell<Option<Dragged>>,
    accepts: Cell<bool>,
    /// How many of the layers in the view, the first ones, are of renderers that are gone.
    pub(crate) stale: Cell<usize>,
}

/// What can be held over the view.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Dragged {
    /// What this program carries.
    Ours,
    /// Files of another program's.
    Files,
}

/// The modifiers an event says are held.
pub(crate) fn held(flags: NSEventModifierFlags) -> Held {
    Held {
        shift: flags.contains(NSEventModifierFlags::Shift),
        control: flags.contains(NSEventModifierFlags::Control),
        option: flags.contains(NSEventModifierFlags::Option),
        command: flags.contains(NSEventModifierFlags::Command),
        caps: flags.contains(NSEventModifierFlags::CapsLock),
    }
}

/// The text of what the input system hands over, which is a string or a string with attributes.
fn text(string: &AnyObject) -> String {
    if let Some(attributed) = string.downcast_ref::<NSAttributedString>() {
        attributed.string().to_string()
    } else if let Some(plain) = string.downcast_ref::<NSString>() {
        plain.to_string()
    } else {
        String::new()
    }
}

fn phase(phase: NSEventPhase) -> Option<Phase> {
    Some(if phase.contains(NSEventPhase::Began) {
        Phase::Began
    } else if phase.contains(NSEventPhase::Changed) {
        Phase::Changed
    } else if phase.contains(NSEventPhase::Ended) {
        Phase::Ended
    } else if phase.contains(NSEventPhase::Cancelled) {
        Phase::Cancelled
    } else {
        return None;
    })
}

impl Dragged {
    /// The report that it is not over the view any more.
    fn left(self) -> Message {
        match self {
            Self::Ours => Message::Carried(Carried::Left),
            Self::Files => Message::Files(Files::Left),
        }
    }
}

/// Whether there are files on a pasteboard, by what it says of itself.
pub(crate) fn names_files(pasteboard: &NSPasteboard) -> bool {
    // SAFETY: a constant of the system's, alive for as long as the process.
    let files = unsafe { NSPasteboardTypeFileURL };
    let found = pasteboard.availableTypeFromArray(&NSArray::from_slice(&[files]));
    found.is_some()
}

/// The files a pasteboard names; none when it holds something else.
pub(crate) fn listed(pasteboard: &NSPasteboard) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let Some(items) = pasteboard.pasteboardItems() else {
        return paths;
    };
    for item in items {
        // SAFETY: a constant of the system's, alive for as long as the process.
        let Some(address) = item.stringForType(unsafe { NSPasteboardTypeFileURL }) else {
            continue;
        };
        paths.extend(NSURL::URLWithString(&address).and_then(|url| local(&url)));
    }
    paths
}

/// The file of this computer that an address names, if it does.
pub(crate) fn local(address: &NSURL) -> Option<PathBuf> {
    // The path of one on another computer would be that of a file here.
    let here = |host: Retained<NSString>| {
        host.is_empty() || host.to_string().eq_ignore_ascii_case("localhost")
    };
    let path = address.path()?;
    let local = address.isFileURL() && address.host().is_none_or(here);
    local.then(|| PathBuf::from(path.to_string()))
}

/// One of the cursors AppKit has and does not declare: the two diagonal arrows of a window's corners.
fn undeclared(name: Sel) -> Option<Retained<NSCursor>> {
    let class = objc2::class!(NSCursor);
    if !class.responds_to(name) {
        return None;
    }
    // SAFETY: the class answers the message, which like every cursor of its kind returns a cursor.
    unsafe { msg_send![class, performSelector: name] }
}

#[allow(
    deprecated,
    reason = "the cursors that replace the two straight arrows exist from macOS 15 on"
)]
fn cursor(shape: Shape) -> Retained<NSCursor> {
    match shape {
        Shape::Arrow => NSCursor::arrowCursor(),
        Shape::Hand => NSCursor::pointingHandCursor(),
        Shape::Beam => NSCursor::IBeamCursor(),
        Shape::Open => NSCursor::openHandCursor(),
        Shape::Closed => NSCursor::closedHandCursor(),
        Shape::No => NSCursor::operationNotAllowedCursor(),
        Shape::Cross => NSCursor::crosshairCursor(),
        Shape::Horizontal => NSCursor::resizeLeftRightCursor(),
        Shape::Vertical => NSCursor::resizeUpDownCursor(),
        Shape::Falling => undeclared(sel!(_windowResizeNorthWestSouthEastCursor))
            .unwrap_or_else(NSCursor::arrowCursor),
        Shape::Rising => undeclared(sel!(_windowResizeNorthEastSouthWestCursor))
            .unwrap_or_else(NSCursor::arrowCursor),
    }
}

define_class!(
    // SAFETY: `NSView` asks nothing of a subclass but to be used on the main thread, which the kind below says;
    // the class has no `Drop`.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "XenView"]
    #[ivars = State]
    pub(crate) struct View;

    impl View {
        /// The origin is the top left corner, as everywhere else in the engine.
        #[unsafe(method(isFlipped))]
        fn flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn responds(&self) -> bool {
            true
        }

        /// The press that brings the window to the front is also a press on what is under it.
        #[unsafe(method(acceptsFirstMouse:))]
        fn first_press(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        /// A password has a context of its own. The system gives a person's layout back as a context that wants Latin
        /// letters goes out of use, and not as one takes that wish back.
        #[unsafe(method_id(inputContext))]
        fn context(&self) -> Option<Retained<NSTextInputContext>> {
            match self.ivars().typing.get() {
                Typed::Password => Some(self.latin()),
                // SAFETY: the superclass answers with the one it makes for a client of the input system.
                _ => unsafe { msg_send![super(self), inputContext] },
            }
        }

        /// The view paints through a layer the renderer fills: AppKit keeps no bitmap of its own for it.
        #[unsafe(method(wantsUpdateLayer))]
        fn layered(&self) -> bool {
            true
        }

        #[unsafe(method(updateLayer))]
        fn update(&self) {
            self.push(Message::Paint);
            self.done();
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn scaled(&self) {
            self.push(Message::Size);
            self.done();
        }

        /// The system asks this of a view that comes into its window as well.
        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn relit(&self) {
            self.push(Message::Settings);
            self.done();
        }

        #[unsafe(method(resetCursorRects))]
        fn cursors(&self) {
            self.addCursorRect_cursor(self.bounds(), &self.ivars().cursor.borrow());
        }

        #[unsafe(method(mouseEntered:))]
        fn entered(&self, event: &NSEvent) {
            self.ivars().over.set(true);
            self.moved(event);
        }

        #[unsafe(method(mouseExited:))]
        fn exited(&self, event: &NSEvent) {
            let state = self.ivars();
            state.over.set(false);
            if !self.holds() {
                self.left();
            } else if !self.went() && self.under(event) {
                // A hand that holds a button takes the mouse out of the view and keeps it, or the window goes from under
                // it. This one is over the view all the same: the system has it, and shows every window at once.
                self.taken();
            }
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            // This is said of a mouse no button of which is held. One that was let go unheard is not held for good.
            if self.holds() {
                self.taken();
            }
            self.ivars().over.set(true);
            self.moved(event);
        }

        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, event: &NSEvent) {
            self.pulled(event);
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_dragged(&self, event: &NSEvent) {
            self.pulled(event);
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_dragged(&self, event: &NSEvent) {
            self.pulled(event);
        }

        #[unsafe(method(mouseDown:))]
        fn down(&self, event: &NSEvent) {
            self.button(event, MouseButton::Left, true);
        }

        #[unsafe(method(mouseUp:))]
        fn up(&self, event: &NSEvent) {
            self.button(event, MouseButton::Left, false);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_down(&self, event: &NSEvent) {
            self.button(event, MouseButton::Right, true);
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_up(&self, event: &NSEvent) {
            self.button(event, MouseButton::Right, false);
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_down(&self, event: &NSEvent) {
            self.button(event, other(event), true);
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_up(&self, event: &NSEvent) {
            self.button(event, other(event), false);
        }

        #[unsafe(method(scrollWheel:))]
        fn scrolled(&self, event: &NSEvent) {
            self.push(Message::Mouse(Mouse::Scroll {
                x: event.scrollingDeltaX(),
                y: event.scrollingDeltaY(),
                precise: event.hasPreciseScrollingDeltas(),
            }));
            self.done();
        }

        #[unsafe(method(magnifyWithEvent:))]
        fn magnified(&self, event: &NSEvent) {
            if let Some(phase) = phase(event.phase()) {
                self.push(Message::Pinch {
                    delta: event.magnification(),
                    phase,
                });
                self.done();
            }
        }

        #[unsafe(method(rotateWithEvent:))]
        fn rotated(&self, event: &NSEvent) {
            if let Some(phase) = phase(event.phase()) {
                self.push(Message::Rotate {
                    delta: f64::from(event.rotation()),
                    phase,
                });
                self.done();
            }
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let state = self.ivars();
            let composing = !state.marked.borrow().is_empty();
            state.typed.replace(None);
            state.took.set(false);
            if state.typing.get() != Typed::Keys {
                // The input system makes of the key what its layout and its method say: text, a composition,
                // or nothing but a command this view has no use for.
                state.interpreting.set(true);
                self.interpretKeyEvents(&NSArray::from_slice(&[event]));
                state.interpreting.set(false);
            }
            // A key that went into a composition is the input system's: what it made of it was reported.
            if !(composing || state.took.get()) {
                let typed = state.typed.take();
                self.push(Message::Key {
                    code: event.keyCode(),
                    pressed: true,
                    repeat: event.isARepeat(),
                    text: typed
                        .or_else(|| event.characters().map(|text| text.to_string()))
                        .unwrap_or_default(),
                    plain: event
                        .charactersIgnoringModifiers()
                        .map(|text| text.to_string())
                        .unwrap_or_default(),
                    held: held(event.modifierFlags()),
                });
            }
            self.done();
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            self.push(Message::Key {
                code: event.keyCode(),
                pressed: false,
                repeat: false,
                text: String::new(),
                plain: event
                    .charactersIgnoringModifiers()
                    .map(|text| text.to_string())
                    .unwrap_or_default(),
                held: held(event.modifierFlags()),
            });
            self.done();
        }

        #[unsafe(method(flagsChanged:))]
        fn flags(&self, event: &NSEvent) {
            self.push(Message::Modifier {
                code: event.keyCode(),
                held: held(event.modifierFlags()),
            });
            self.done();
        }

        #[unsafe(method(draggingEntered:))]
        fn drag_entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            // Files are not read before they are let go: a program may give them to nobody until then.
            self.ivars().dragged.set(if carry::is_ours(info) {
                Some(Dragged::Ours)
            } else {
                names_files(&info.draggingPasteboard()).then_some(Dragged::Files)
            });
            self.drag_held(info)
        }

        #[unsafe(method(draggingUpdated:))]
        fn drag_moved(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            self.drag_held(info)
        }

        /// The system would ask again and again while the mouse rests. It asks once more as it is let go.
        #[unsafe(method(wantsPeriodicDraggingUpdates))]
        fn asked_again(&self) -> bool {
            false
        }

        #[unsafe(method(draggingExited:))]
        fn drag_left(&self, _info: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            if let Some(dragged) = self.ivars().dragged.take() {
                self.push(dragged.left());
                self.done();
            }
        }

        #[unsafe(method(prepareForDragOperation:))]
        fn drag_ready(&self, _info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            true
        }

        #[unsafe(method(performDragOperation:))]
        fn drag_dropped(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            self.drag_let_go(info)
        }
    }

    unsafe impl NSObjectProtocol for View {}

    unsafe impl NSWindowDelegate for View {
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self, _window: &NSWindow) -> bool {
            self.push(Message::Close);
            self.done();
            false
        }

        #[unsafe(method(windowDidResize:))]
        fn resized(&self, _notification: &NSNotification) {
            if let Some(window) = self.window() {
                attached::settle(&window);
            }
            self.push(Message::Size);
            self.done();
        }

        #[unsafe(method(windowDidChangeBackingProperties:))]
        fn rescaled(&self, _notification: &NSNotification) {
            self.push(Message::Size);
            self.done();
        }

        #[unsafe(method(windowDidMove:))]
        fn window_moved(&self, _notification: &NSNotification) {
            self.changed();
        }

        #[unsafe(method(windowDidMiniaturize:))]
        fn minimized(&self, _notification: &NSNotification) {
            self.changed();
        }

        #[unsafe(method(windowDidDeminiaturize:))]
        fn restored(&self, _notification: &NSNotification) {
            self.changed();
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn covered(&self, _notification: &NSNotification) {
            self.changed();
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn uncovered(&self, _notification: &NSNotification) {
            self.changed();
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn focused(&self, _notification: &NSNotification) {
            // The title bar that is lit is the main window's: of one that is attached, the one it belongs to.
            if let Some(one) = self.window().as_deref().and_then(Attached::of) {
                one.root().makeMainWindow();
            }
            self.guard(true);
            self.push(Message::Focus(true));
            self.done();
        }

        #[unsafe(method(windowDidResignKey:))]
        fn unfocused(&self, _notification: &NSNotification) {
            self.guard(false);
            self.push(Message::Focus(false));
            self.done();
        }

        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn occluded(&self, _notification: &NSNotification) {
            if let Some(window) = self.window() {
                self.push(Message::Occluded(
                    !window
                        .occlusionState()
                        .contains(NSWindowOcclusionState::Visible),
                ));
                self.done();
            }
        }
    }

    unsafe impl NSTextInputClient for View {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert(&self, string: &AnyObject, _replaced: NSRange) {
            let state = self.ivars();
            let text = text(string);
            let composed = !state.marked.borrow().is_empty();
            if composed || !state.interpreting.get() {
                // Text settled on after composing, or text the system inserts on its own (the character
                // palette, dictation).
                state.marked.borrow_mut().clear();
                state.took.set(true);
                self.push(Message::Settled(text));
                if !state.interpreting.get() {
                    self.done();
                }
            } else {
                state.typed.replace(Some(text));
            }
        }

        /// A key that types nothing is a command by the system's reckoning. The handler hears the key itself.
        #[unsafe(method(doCommandBySelector:))]
        fn command(&self, _selector: Sel) {}

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn mark(&self, string: &AnyObject, _selected: NSRange, _replaced: NSRange) {
            let state = self.ivars();
            let text = text(string);
            state.took.set(true);
            state.marked.replace(text.clone());
            self.push(Message::Composing(text));
            if !state.interpreting.get() {
                self.done();
            }
        }

        #[unsafe(method(unmarkText))]
        fn unmark(&self) {
            let state = self.ivars();
            if !state.marked.replace(String::new()).is_empty() {
                state.took.set(true);
                self.push(Message::Composing(String::new()));
                if !state.interpreting.get() {
                    self.done();
                }
            }
        }

        #[unsafe(method(selectedRange))]
        fn selected(&self) -> NSRange {
            NSRange::new(NSNotFound as NSUInteger, 0)
        }

        #[unsafe(method(markedRange))]
        fn marked(&self) -> NSRange {
            match self.ivars().marked.borrow().encode_utf16().count() {
                0 => NSRange::new(NSNotFound as NSUInteger, 0),
                length => NSRange::new(0, length),
            }
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked(&self) -> bool {
            !self.ivars().marked.borrow().is_empty()
        }

        /// The field's text stays with the application: the input system is given none of it.
        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn substring(
            &self,
            _range: NSRange,
            _actual: NSRangePointer,
        ) -> Option<Retained<NSAttributedString>> {
            None
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn attributes(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::new()
        }

        /// Where the input system shows its candidates: beside the caret, on the screen.
        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect(&self, _range: NSRange, _actual: NSRangePointer) -> NSRect {
            let caret = self.convertRect_toView(self.ivars().caret.get(), None);
            self.window()
                .map_or(caret, |window| window.convertRectToScreen(caret))
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn index(&self, _point: NSPoint) -> NSUInteger {
            NSNotFound as NSUInteger
        }
    }
);

impl View {
    pub(crate) fn new(mtm: MainThreadMarker, frame: NSRect, key: u32) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(State {
            key,
            gone: Cell::new(false),
            marked: RefCell::new(String::new()),
            typing: Cell::new(Typed::Keys),
            latin: OnceCell::new(),
            guarded: Cell::new(false),
            caret: Cell::new(frame),
            interpreting: Cell::new(false),
            typed: RefCell::new(None),
            took: Cell::new(false),
            cursor: RefCell::new(NSCursor::arrowCursor()),
            over: Cell::new(false),
            inside: Cell::new(false),
            buttons: Cell::new(0),
            grip: Cell::new(frame.origin),
            mouse: Cell::new(frame.origin),
            dragged: Cell::new(None),
            accepts: Cell::new(false),
            stale: Cell::new(0),
        });
        // SAFETY: the designated initializer of the superclass, on a view allocated a line above.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    /// Asks to hear of the mouse over the view, and of what is dragged over it.
    pub(crate) fn listen(&self) {
        // SAFETY: the area names this view as its owner, and the view keeps the area: neither outlives the
        // other's use of it.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                self.bounds(),
                NSTrackingAreaOptions::MouseEnteredAndExited
                    | NSTrackingAreaOptions::MouseMoved
                    | NSTrackingAreaOptions::ActiveAlways
                    | NSTrackingAreaOptions::InVisibleRect,
                Some(self),
                None,
            )
        };
        self.addTrackingArea(&area);
        self.registerForDraggedTypes(&carry::heard());
    }

    /// The window's owner lets go of it.
    pub(crate) fn leave(&self) {
        self.ivars().gone.set(true);
        self.compose(Typed::Keys);
    }

    /// Keeps a report until the handler is free.
    fn push(&self, message: Message) {
        let state = self.ivars();
        if !state.gone.get() {
            push(std::ptr::from_ref(self) as usize, state.key, message);
        }
    }

    /// Hands over what is queued.
    fn done(&self) {
        drain();
    }

    /// What a window shows, if it is one of these.
    pub(crate) fn of(window: &NSWindow) -> Option<Retained<Self>> {
        window.contentView()?.downcast().ok()
    }

    /// The window moved or changed state, or the screens did.
    pub(crate) fn changed(&self) {
        self.push(Message::Moved);
        self.done();
    }

    /// Where the corner of the view is on the screen.
    fn corner(&self) -> NSPoint {
        self.window()
            .map_or(NSPoint::new(0., 0.), |window| attached::corner(&window))
    }

    /// Whether the window stands somewhere else than it did as a button went down in the view.
    fn went(&self) -> bool {
        self.corner() != self.ivars().grip.get()
    }

    /// Where the mouse was in the view at this event. While a button is held it is counted from where the window stood
    /// as that went down: one that is moved by the mouse in it would feed back into the measure.
    fn place(&self, event: &NSEvent) -> NSPoint {
        let from = if self.holds() {
            self.ivars().grip.get()
        } else {
            self.corner()
        };
        let at = on_screen(event);
        self.ivars().mouse.set(at);
        NSPoint::new(at.x - from.x, from.y - at.y)
    }

    /// Where the mouse was on the screen when the view last heard of it.
    pub(crate) fn mouse(&self) -> NSPoint {
        self.ivars().mouse.get()
    }

    fn moved(&self, event: &NSEvent) {
        let at = self.place(event);
        let state = self.ivars();
        if !state.inside.replace(true) {
            // The shape it had last may be another window's.
            state.cursor.borrow().set();
            self.push(Message::Mouse(Mouse::Enter { x: at.x, y: at.y }));
        }
        self.push(Message::Mouse(Mouse::Move { x: at.x, y: at.y }));
        self.done();
    }

    /// The mouse moved with a button held that went down in the view.
    fn pulled(&self, event: &NSEvent) {
        // One that is not the view's any more has carried something, or was taken by the system. Nothing is said of it until
        // it comes up.
        if self.holds() {
            self.moved(event);
        }
    }

    /// Whether a button that went down in the view is still held: until it is let go, the mouse is this view's, wherever
    /// it goes.
    fn holds(&self) -> bool {
        self.ivars().buttons.get() != 0
    }

    /// Gives up what is held in the view, for something to be carried with it. Returns whether there was anything. The
    /// handler asked for that, and is told nothing.
    pub(crate) fn hand_over(&self) -> bool {
        let state = self.ivars();
        state.inside.set(false);
        state.buttons.take() != 0
    }

    /// Whether the mouse was over the view at this event, with no other window in front of it there.
    fn under(&self, event: &NSEvent) -> bool {
        let Some(window) = self.window() else {
            return false;
        };
        let place = on_screen(event);
        self.mouse_inRect(self.place(event), self.bounds())
            && NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(place, 0, self.mtm())
                == window.windowNumber()
    }

    /// The system has the mouse, and what was held in the view with it.
    fn taken(&self) {
        let state = self.ivars();
        state.buttons.set(0);
        if state.inside.replace(false) {
            self.push(Message::Mouse(Mouse::Taken));
            self.done();
        }
    }

    /// The mouse is somewhere else.
    fn left(&self) {
        if self.ivars().inside.replace(false) {
            // The system puts the arrow back where the window with the keyboard ends, and for no other.
            if !self.window().is_some_and(|window| window.isKeyWindow()) {
                NSCursor::arrowCursor().set();
            }
            self.push(Message::Mouse(Mouse::Leave));
            self.done();
        }
    }

    fn button(&self, event: &NSEvent, button: MouseButton, pressed: bool) {
        let state = self.ivars();
        let bit = match button {
            MouseButton::Left => 1,
            MouseButton::Right => 2,
            MouseButton::Other(n) => 1 << n.min(63),
        };
        let held = state.buttons.get();
        if !pressed && held & bit == 0 {
            // The system took it from the hand before, and the handler knows.
            return;
        }
        if held == 0 {
            state.grip.set(self.corner());
        }
        let at = self.place(event);
        state
            .buttons
            .set(if pressed { held | bit } else { held & !bit });
        self.push(Message::Mouse(Mouse::Button {
            button,
            pressed,
            x: at.x,
            y: at.y,
        }));
        self.done();
        // It went away while it was held, or the window did, and may be back.
        if !self.holds() && (self.went() || !state.over.get()) {
            let under = self.under(event);
            state.over.set(under);
            if !under {
                self.left();
            } else if self.went() {
                self.moved(event);
            }
        }
    }

    fn drag_let_go(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
        let state = self.ivars();
        let Some(dragged) = state.dragged.take() else {
            return false;
        };
        let at = self.convertPoint_fromView(info.draggingLocation(), None);
        let (x, y) = (at.x, at.y);
        // Files let go where the window would not take them have only left.
        let paths = match dragged {
            Dragged::Files if state.accepts.get() => listed(&info.draggingPasteboard()),
            _ => Vec::new(),
        };
        let taken = !paths.is_empty();
        self.push(match dragged {
            Dragged::Ours => Message::Carried(Carried::Dropped { x, y }),
            Dragged::Files if taken => Message::Files(Files::Dropped { paths, x, y }),
            Dragged::Files => dragged.left(),
        });
        self.done();
        if dragged == Dragged::Files {
            return taken;
        }
        let taken = state.accepts.get();
        if taken {
            carry::take();
        }
        taken
    }

    fn drag_held(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
        let state = self.ivars();
        let Some(dragged) = state.dragged.get() else {
            return NSDragOperation::None;
        };
        let at = self.convertPoint_fromView(info.draggingLocation(), None);
        let (x, y) = (at.x, at.y);
        self.push(match dragged {
            Dragged::Ours => Message::Carried(Carried::Over { x, y }),
            Dragged::Files => Message::Files(Files::Over { x, y }),
        });
        // The report is handed over before the answer is read, unless the handler is running: then the answer
        // is the one for the place before, and the next report corrects it.
        self.done();
        match dragged {
            _ if !state.accepts.get() => NSDragOperation::None,
            Dragged::Ours => NSDragOperation::Move,
            Dragged::Files => NSDragOperation::Copy,
        }
    }

    /// Takes the cursor to show, and says whether it is another than before.
    pub(crate) fn set_cursor(&self, shape: Shape) -> bool {
        let new = cursor(shape);
        let old = self.ivars().cursor.replace(new.clone());
        if old == new {
            return false;
        }
        if self.ivars().inside.get() {
            new.set();
        }
        true
    }

    /// The context a password is typed in: what another script made of one would not be seen.
    fn latin(&self) -> Retained<NSTextInputContext> {
        let made = self.ivars().latin.get_or_init(|| {
            let context = NSTextInputContext::initWithClient(
                NSTextInputContext::alloc(self.mtm()),
                ProtocolObject::from_ref(self),
            );
            // SAFETY: a constant of the framework.
            let latin = unsafe { NSAllRomanInputSourcesLocaleIdentifier };
            context.setAllowedInputSourceLocales(Some(&NSArray::from_slice(&[latin])));
            context
        });
        made.clone()
    }

    pub(crate) fn compose(&self, typed: Typed) {
        let state = self.ivars();
        let before = state.typing.get();
        if before == typed {
            return;
        }
        if before != Typed::Keys {
            // What was being composed goes with the field that had it.
            if let Some(context) = self.inputContext() {
                context.discardMarkedText();
            }
            if !state.marked.replace(String::new()).is_empty() {
                self.push(Message::Composing(String::new()));
            }
        }
        // The system takes up another context only as the keyboard comes to a view.
        let other = (before == Typed::Password) != (typed == Typed::Password);
        let window = self.window().filter(|window| {
            let first: Option<Retained<NSResponder>> = window.firstResponder();
            other && first.is_some_and(|first| std::ptr::eq(&*first, self as &NSResponder))
        });
        if let Some(window) = &window {
            window.makeFirstResponder(None);
        }
        state.typing.set(typed);
        if let Some(window) = &window {
            window.makeFirstResponder(Some(self));
        }
        self.guard(self.window().is_some_and(|window| window.isKeyWindow()));
    }

    /// Keeps the keys from other programs while a password is typed here. The system does so until it was told as often to
    /// stop as to begin, whichever program is in front by then: so not for longer than the window has the keyboard.
    fn guard(&self, has_keyboard: bool) {
        let state = self.ivars();
        let guards = has_keyboard && state.typing.get() == Typed::Password;
        if state.guarded.replace(guards) != guards {
            if guards {
                EnableSecureEventInput();
            } else {
                DisableSecureEventInput();
            }
        }
    }

    pub(crate) fn caret(&self, caret: NSRect) {
        self.ivars().caret.set(caret);
        if let Some(context) = self.inputContext() {
            context.invalidateCharacterCoordinates();
        }
    }

    pub(crate) fn accept(&self, accepted: bool) {
        self.ivars().accepts.set(accepted);
    }
}

/// Where the mouse was on the screen at an event of it. The place in a window that the event names is counted from where
/// that stood as it was made, and the window may have moved since.
pub(crate) fn on_screen(event: &NSEvent) -> NSPoint {
    event
        .CGEvent()
        .map_or_else(NSEvent::mouseLocation, |event| {
            CGEvent::unflipped_location(Some(&event))
        })
}

/// The button of an event the system reports as neither the left nor the right one.
fn other(event: &NSEvent) -> MouseButton {
    MouseButton::Other(event.buttonNumber().clamp(0, 0xffff) as u16)
}
