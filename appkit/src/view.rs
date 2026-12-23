//! The view that fills the window and hears everything the system says of it.
//!
//! One Objective-C class is the content view, the window's delegate, the application's delegate and the client of
//! the input system: each of those is a set of messages AppKit sends, and all of them end in the same queue.

use crate::{
    Files, Held, Message, Mouse, MouseButton, Phase, Shape, Wait, date, drain, held_wait, hold,
    push,
};
use objc2::{
    AnyThread as _, DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationDelegate, NSApplicationTerminateReply, NSCursor, NSDragOperation,
    NSDraggingInfo, NSEvent, NSEventModifierFlags, NSEventPhase, NSPasteboard,
    NSPasteboardTypeFileURL, NSResponder, NSTextInputClient, NSTrackingArea, NSTrackingAreaOptions,
    NSView, NSWindow, NSWindowDelegate, NSWindowOcclusionState,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSAttributedStringKey, NSDate, NSNotFound, NSNotification,
    NSPoint, NSRange, NSRangePointer, NSRect, NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer,
    NSUInteger, NSURL,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
};

/// What the view keeps between two messages.
pub(crate) struct State {
    /// The text the input system is composing.
    marked: RefCell<String>,
    /// Whether a field has the keyboard: only then are keys handed to the input system.
    composing: Cell<bool>,
    /// Where that field's caret is, in the view.
    caret: Cell<NSRect>,
    /// Whether a key is with the input system right now.
    interpreting: Cell<bool>,
    /// What the input system inserted for the key it is interpreting.
    typed: RefCell<Option<String>>,
    /// Whether the input system took that key for a composition.
    took: Cell<bool>,
    cursor: RefCell<Retained<NSCursor>>,
    /// Whether the mouse is over the view.
    inside: Cell<bool>,
    /// Whether what is held over the view is files, and whether they would be taken where they are.
    files: Cell<bool>,
    accepts: Cell<bool>,
    /// What gives the handler its turn while the system holds the loop.
    timer: RefCell<Option<Retained<NSTimer>>>,
}

/// The modifiers an event says are held.
fn held(flags: NSEventModifierFlags) -> Held {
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

/// The files a pasteboard names; none when it holds something else.
fn listed(pasteboard: &NSPasteboard) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let Some(items) = pasteboard.pasteboardItems() else {
        return paths;
    };
    for item in items {
        // SAFETY: a constant of the system's, alive for as long as the process.
        let Some(address) = item.stringForType(unsafe { NSPasteboardTypeFileURL }) else {
            continue;
        };
        if let Some(path) = NSURL::URLWithString(&address).and_then(|url| url.path()) {
            paths.push(PathBuf::from(path.to_string()));
        }
    }
    paths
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

        /// The view paints through a layer the renderer fills: AppKit keeps no bitmap of its own for it.
        #[unsafe(method(wantsUpdateLayer))]
        fn layered(&self) -> bool {
            true
        }

        #[unsafe(method(updateLayer))]
        fn update(&self) {
            push(Message::Paint);
            self.done();
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn scaled(&self) {
            push(Message::Size);
            self.done();
        }

        #[unsafe(method(resetCursorRects))]
        fn cursors(&self) {
            self.addCursorRect_cursor(self.bounds(), &self.ivars().cursor.borrow());
        }

        #[unsafe(method(mouseEntered:))]
        fn entered(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(mouseExited:))]
        fn exited(&self, _event: &NSEvent) {
            if self.ivars().inside.replace(false) {
                push(Message::Mouse(Mouse::Leave));
                self.done();
            }
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_dragged(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_dragged(&self, event: &NSEvent) {
            self.moved(event);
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
            push(Message::Mouse(Mouse::Scroll {
                x: event.scrollingDeltaX(),
                y: event.scrollingDeltaY(),
                precise: event.hasPreciseScrollingDeltas(),
            }));
            self.done();
        }

        #[unsafe(method(magnifyWithEvent:))]
        fn magnified(&self, event: &NSEvent) {
            if let Some(phase) = phase(event.phase()) {
                push(Message::Pinch {
                    delta: event.magnification(),
                    phase,
                });
                self.done();
            }
        }

        #[unsafe(method(rotateWithEvent:))]
        fn rotated(&self, event: &NSEvent) {
            if let Some(phase) = phase(event.phase()) {
                push(Message::Rotate {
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
            if state.composing.get() {
                // The input system makes of the key what its layout and its method say: text, a composition,
                // or nothing but a command this view has no use for.
                state.interpreting.set(true);
                self.interpretKeyEvents(&NSArray::from_slice(&[event]));
                state.interpreting.set(false);
            }
            // A key that went into a composition is the input system's: what it made of it was reported.
            if !(composing || state.took.get()) {
                let typed = state.typed.take();
                push(Message::Key {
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
            push(Message::Key {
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
            push(Message::Modifier {
                code: event.keyCode(),
                held: held(event.modifierFlags()),
            });
            self.done();
        }

        /// The handler's turn while the system holds the loop.
        #[unsafe(method(xenTick:))]
        fn tick(&self, _timer: &NSTimer) {
            self.done();
        }

        #[unsafe(method(draggingEntered:))]
        fn files_entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            let state = self.ivars();
            state.files.set(!listed(&info.draggingPasteboard()).is_empty());
            self.files_held(info)
        }

        #[unsafe(method(draggingUpdated:))]
        fn files_moved(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            self.files_held(info)
        }

        #[unsafe(method(draggingExited:))]
        fn files_left(&self, _info: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            if self.ivars().files.replace(false) {
                push(Message::Files(Files::Left));
                self.done();
            }
        }

        #[unsafe(method(prepareForDragOperation:))]
        fn files_ready(&self, _info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            true
        }

        #[unsafe(method(performDragOperation:))]
        fn files_dropped(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            self.files_let_go(info)
        }
    }

    unsafe impl NSObjectProtocol for View {}

    unsafe impl NSWindowDelegate for View {
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self, _window: &NSWindow) -> bool {
            push(Message::Close);
            self.done();
            false
        }

        #[unsafe(method(windowDidResize:))]
        fn resized(&self, _notification: &NSNotification) {
            push(Message::Size);
            self.done();
        }

        #[unsafe(method(windowDidChangeBackingProperties:))]
        fn rescaled(&self, _notification: &NSNotification) {
            push(Message::Size);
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
            push(Message::Focus(true));
            self.done();
        }

        #[unsafe(method(windowDidResignKey:))]
        fn unfocused(&self, _notification: &NSNotification) {
            push(Message::Focus(false));
            self.done();
        }

        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn occluded(&self, _notification: &NSNotification) {
            if let Some(window) = self.window() {
                push(Message::Occluded(
                    !window
                        .occlusionState()
                        .contains(NSWindowOcclusionState::Visible),
                ));
                self.done();
            }
        }

        #[unsafe(method(windowWillStartLiveResize:))]
        fn resize_began(&self, _notification: &NSNotification) {
            self.hold(true);
        }

        #[unsafe(method(windowDidEndLiveResize:))]
        fn resize_ended(&self, _notification: &NSNotification) {
            self.hold(false);
        }
    }

    unsafe impl NSApplicationDelegate for View {
        /// The application's own Quit is a request to close: the handler decides, and its loop ends the run.
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_quit(&self, _application: &NSApplication) -> NSApplicationTerminateReply {
            push(Message::Close);
            self.done();
            NSApplicationTerminateReply::TerminateCancel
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
                push(Message::Settled(text));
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
            push(Message::Composing(text));
            if !state.interpreting.get() {
                self.done();
            }
        }

        #[unsafe(method(unmarkText))]
        fn unmark(&self) {
            let state = self.ivars();
            if !state.marked.replace(String::new()).is_empty() {
                state.took.set(true);
                push(Message::Composing(String::new()));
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
    pub(crate) fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(State {
            marked: RefCell::new(String::new()),
            composing: Cell::new(false),
            caret: Cell::new(frame),
            interpreting: Cell::new(false),
            typed: RefCell::new(None),
            took: Cell::new(false),
            cursor: RefCell::new(NSCursor::arrowCursor()),
            inside: Cell::new(false),
            files: Cell::new(false),
            accepts: Cell::new(false),
            timer: RefCell::new(None),
        });
        // SAFETY: the designated initializer of the superclass, on a view allocated a line above.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    /// Asks to hear of the mouse over the view, of files held over it and of the application's own Quit.
    pub(crate) fn listen(&self) {
        let mtm = self.mtm();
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
        // SAFETY: a constant of the system's, alive for as long as the process.
        self.registerForDraggedTypes(&NSArray::from_slice(&[unsafe { NSPasteboardTypeFileURL }]));
        NSApplication::sharedApplication(mtm).setDelegate(Some(ProtocolObject::from_ref(self)));
    }

    /// Hands over what is queued, and sets the timer that brings the handler's next turn while the system holds
    /// the loop.
    fn done(&self) {
        drain();
        let timer = self.ivars().timer.borrow();
        if let (Some(timer), Some(wait)) = (&*timer, held_wait()) {
            let at = match wait {
                Wait::Poll => NSDate::now(),
                Wait::Until(at) => date(at),
                Wait::Event | Wait::Quit => NSDate::distantFuture(),
            };
            timer.setFireDate(&at);
        }
    }

    /// The system took the loop for itself, or gave it back.
    fn hold(&self, held: bool) {
        hold(held);
        let state = self.ivars();
        if let Some(timer) = state.timer.take() {
            timer.invalidate();
        }
        if held {
            // SAFETY: the timer sends this view a message it answers, and is invalidated when the hold ends,
            // which is before the view goes.
            let timer = unsafe {
                NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                    1. / 60.,
                    self,
                    sel!(xenTick:),
                    None,
                    true,
                )
            };
            // SAFETY: a timer made a line above and a constant of the system's: in these modes a timer fires
            // while the system tracks the mouse.
            unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
            state.timer.replace(Some(timer));
        }
        self.done();
    }

    /// The window moved or changed state.
    fn changed(&self) {
        push(Message::Moved);
        self.done();
    }

    fn place(&self, event: &NSEvent) -> NSPoint {
        self.convertPoint_fromView(event.locationInWindow(), None)
    }

    fn moved(&self, event: &NSEvent) {
        let at = self.place(event);
        if !self.ivars().inside.replace(true) {
            push(Message::Mouse(Mouse::Enter { x: at.x, y: at.y }));
        }
        push(Message::Mouse(Mouse::Move { x: at.x, y: at.y }));
        self.done();
    }

    fn button(&self, event: &NSEvent, button: MouseButton, pressed: bool) {
        let at = self.place(event);
        push(Message::Mouse(Mouse::Button {
            button,
            pressed,
            x: at.x,
            y: at.y,
        }));
        self.done();
    }

    fn files_let_go(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
        let state = self.ivars();
        let paths = listed(&info.draggingPasteboard());
        if !state.files.replace(false) {
            return false;
        }
        // Files let go where the window would not take them have only left.
        let taken = state.accepts.get() && !paths.is_empty();
        if taken {
            let at = self.convertPoint_fromView(info.draggingLocation(), None);
            push(Message::Files(Files::Dropped {
                paths,
                x: at.x,
                y: at.y,
            }));
        } else {
            push(Message::Files(Files::Left));
        }
        self.done();
        taken
    }

    fn files_held(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
        let state = self.ivars();
        if !state.files.get() {
            return NSDragOperation::None;
        }
        let at = self.convertPoint_fromView(info.draggingLocation(), None);
        push(Message::Files(Files::Over { x: at.x, y: at.y }));
        // The report is handed over before the answer is read, unless the handler is running: then the answer
        // is the one for the place before, and the next report corrects it.
        self.done();
        if state.accepts.get() {
            NSDragOperation::Copy
        } else {
            NSDragOperation::None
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

    pub(crate) fn compose(&self, enabled: bool) {
        let state = self.ivars();
        if state.composing.replace(enabled) && !enabled {
            // What was being composed goes with the field that had it.
            if let Some(context) = self.inputContext() {
                context.discardMarkedText();
            }
            if !state.marked.replace(String::new()).is_empty() {
                push(Message::Composing(String::new()));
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

/// The button of an event the system reports as neither the left nor the right one.
fn other(event: &NSEvent) -> MouseButton {
    MouseButton::Other(event.buttonNumber().clamp(0, 0xffff) as u16)
}
