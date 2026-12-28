//! Something carried with the mouse, over the windows of the run and over other programs (D-0051, D-0055).
//!
//! It is one dragging session of the system's from beginning to end, also where only the windows of the run are to hear
//! of it. The system keeps the picture under the mouse, goes on when the window it began in is closed, and says once that
//! it is over. A session cannot be made from anything else on the way, nor be given up for anything else: following the
//! mouse here first and there in a session would be the same thing twice.
//!
//! The system starts the session as it is asked for the next event, and runs it from inside that question, with the
//! events it takes out of the same queue. What it shows other programs is a type with nothing in it, and beside that the
//! names of the forms they may be given.

use crate::{
    LOOP, Loop, Waiting, drain,
    pictures::picture,
    top,
    view::{View, on_screen},
};
use block2::StackBlock;
use objc2::{
    AnyThread as _, ClassType as _, DefinedClass as _, MainThreadMarker, MainThreadOnly,
    Message as _, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{
    NSApplication, NSDragOperation, NSDraggingContext, NSDraggingFormation, NSDraggingInfo,
    NSDraggingItem, NSDraggingItemEnumerationOptions, NSDraggingSession, NSDraggingSource, NSEvent,
    NSEventMask, NSEventModifierFlags, NSEventTrackingRunLoopMode, NSEventType, NSPasteboard,
    NSPasteboardItem, NSPasteboardItemDataProvider, NSPasteboardType, NSPasteboardTypeFileURL,
    NSPasteboardTypeString, NSPasteboardWriting, NSWindow,
};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSInteger, NSPoint, NSRect, NSSize, NSString, NSUInteger, NSURL,
    ns_string,
};
use std::{cell::Cell, path::PathBuf, ptr::NonNull, rc::Rc};

/// Something to be carried, for [`Window::carry`](crate::Window::carry). Lengths are in points.
#[derive(Clone, Copy, Debug)]
pub struct Carry<'a> {
    /// The size of the picture under the mouse.
    pub size: (f64, f64),
    /// The point of it that is under the mouse, from its top left corner.
    pub grip: (f64, f64),
    /// What it is to other programs, the best form first. Without any they are given nothing.
    pub forms: &'a [Form<'a>],
    /// Whether whoever it comes over may read it, and not only the one it is let go over.
    pub early: bool,
}

/// What another program can be given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form<'a> {
    /// Files, by absolute paths.
    Files(&'a [PathBuf]),
    /// A text.
    Text(&'a str),
}

/// What is carried, over a window of the run. Places are in points of the view.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(missing_docs)]
pub enum Carried {
    /// It is held here. [`Window::accept`](crate::Window::accept) answers whether it would be taken.
    Over { x: f64, y: f64 },
    /// It left without being let go.
    Left,
    /// It was let go here. [`Window::accept`](crate::Window::accept) answers whether it was taken.
    Dropped { x: f64, y: f64 },
}

/// What becomes of what is carried, wherever it is. Places are in points from the top left of the main screen.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(missing_docs)]
pub enum Session {
    /// The mouse went on with it: [`carried_at`] says where it is.
    Moved,
    /// It is over. This is said once for each [`Window::carry`](crate::Window::carry), also if it could not begin.
    Ended { x: f64, y: f64, end: End },
}

/// How it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// A window of the run took it.
    Taken,
    /// Another program did.
    Given,
    /// It was let go where nobody takes it.
    Left,
    /// It was not let go.
    Cancelled,
}

/// The name it is known by. Whose it is the system says: the name alone, from another program, is nothing.
fn name() -> &'static NSPasteboardType {
    ns_string!("dev.xen.carry")
}

/// What a view hears of: what is carried, and files.
pub(crate) fn heard() -> Retained<NSArray<NSPasteboardType>> {
    // SAFETY: a constant of the system's, alive for as long as the process.
    NSArray::from_slice(&[name(), unsafe { NSPasteboardTypeFileURL }])
}

/// Whether what is dragged was begun here.
pub(crate) fn is_ours(info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
    info.draggingSource()
        .is_some_and(|source| source.downcast_ref::<Source>().is_some())
}

/// Whether a button of the mouse is held now that keeps a session going. The system looks at the first three.
fn is_held() -> bool {
    const BUTTONS: NSUInteger = 0b111;
    NSEvent::pressedMouseButtons() & BUTTONS != 0
}

/// What other programs can be given.
struct Offer {
    /// The forms of each thing on the pasteboard: one for every file, with the text beside the first.
    items: Vec<Vec<(&'static NSPasteboardType, Retained<NSString>)>>,
    /// Whether it is given to whoever asks, from the beginning or since a program took it.
    open: Cell<bool>,
}

impl Offer {
    fn new(carry: &Carry) -> Self {
        // SAFETY: constants of the system's, alive for as long as the process.
        let (file, text) = unsafe { (NSPasteboardTypeFileURL, NSPasteboardTypeString) };
        let mut items = vec![Vec::new()];
        for form in carry.forms {
            match form {
                Form::Files(files) => {
                    let urls = files.iter().filter_map(|path| {
                        let path = NSString::from_str(path.to_str()?);
                        NSURL::fileURLWithPath(&path).absoluteString()
                    });
                    for (at, url) in urls.enumerate() {
                        if at == items.len() {
                            items.push(Vec::new());
                        }
                        items[at].push((file, url));
                    }
                }
                Form::Text(words) => items[0].push((text, NSString::from_str(words))),
            }
        }
        Self {
            items,
            open: Cell::new(carry.early),
        }
    }

    /// What goes on the pasteboard. Of each form there is the name, and whoever wants the form itself has to ask.
    fn written(self: &Rc<Self>, mtm: MainThreadMarker) -> Vec<Retained<NSPasteboardItem>> {
        let item = |(at, forms): (usize, &Vec<_>)| {
            let item = NSPasteboardItem::new();
            if !forms.is_empty() {
                let answers = Answers::alloc(mtm).set_ivars((self.clone(), at));
                // SAFETY: the plain initializer of the superclass.
                let answers: Retained<Answers> = unsafe { msg_send![super(answers), init] };
                let kinds: Vec<_> = forms.iter().map(|(kind, _)| *kind).collect();
                let answers = ProtocolObject::from_ref(&*answers);
                item.setDataProvider_forTypes(answers, &NSArray::from_slice(&kinds));
            }
            if at == 0 {
                item.setData_forType(&NSData::new(), name());
            }
            item
        };
        self.items.iter().enumerate().map(item).collect()
    }
}

define_class!(
    /// Answers the questions for one of the things on the pasteboard.
    // SAFETY: `NSObject` asks nothing of a subclass, and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "XenAnswers"]
    #[ivars = (Rc<Offer>, usize)]
    struct Answers;

    unsafe impl NSObjectProtocol for Answers {}

    unsafe impl NSPasteboardItemDataProvider for Answers {
        /// Who asks is not said. While it is held, that is somebody it only passes.
        #[unsafe(method(pasteboard:item:provideDataForType:))]
        fn asked(
            &self,
            pasteboard: Option<&NSPasteboard>,
            item: &NSPasteboardItem,
            kind: &NSPasteboardType,
        ) {
            let (offer, at) = self.ivars();
            if offer.open.get() || !is_held() {
                let forms = &offer.items[*at];
                if let Some((_, form)) = forms.iter().find(|(name, _)| **name == *kind) {
                    item.setString_forType(form, kind);
                }
            } else if let Some(pasteboard) = pasteboard {
                // A question is asked once: answered with nothing, that would be the answer for whoever comes after.
                let items = offer.written(self.mtm());
                let items: Vec<&ProtocolObject<dyn NSPasteboardWriting>> =
                    items.iter().map(|item| ProtocolObject::from_ref(&**item)).collect();
                pasteboard.clearContents();
                pasteboard.writeObjects(&NSArray::from_slice(&items));
            }
        }
    }
);

define_class!(
    /// What the system tells of the session.
    // SAFETY: `NSObject` asks nothing of a subclass, and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "XenSource"]
    #[ivars = Rc<Offer>]
    struct Source;

    unsafe impl NSObjectProtocol for Source {}

    unsafe impl NSDraggingSource for Source {
        /// Other programs are given a copy, and nothing where there is nothing for them.
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn allowed(
            &self,
            _session: &NSDraggingSession,
            context: NSDraggingContext,
        ) -> NSDragOperation {
            if context == NSDraggingContext::WithinApplication {
                NSDragOperation::Move
            } else if self.ivars().items[0].is_empty() {
                NSDragOperation::None
            } else {
                NSDragOperation::Copy
            }
        }

        /// The keys that are held would take the one thing that is allowed away.
        #[unsafe(method(ignoreModifierKeysForDraggingSession:))]
        fn ignores_keys(&self, _session: &NSDraggingSession) -> bool {
            true
        }

        #[unsafe(method(draggingSession:willBeginAtPoint:))]
        fn begins(&self, _session: &NSDraggingSession, at: NSPoint) {
            let _ = LOOP.try_with(|state| {
                state.dragging.set(true);
                state.taken();
            });
            self.goes(at);
        }

        #[unsafe(method(draggingSession:movedToPoint:))]
        fn moved(&self, _session: &NSDraggingSession, at: NSPoint) {
            self.goes(at);
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, session: &NSDraggingSession, at: NSPoint, operation: NSDragOperation) {
            // The key that ended it may be heard so late that the button is up by now.
            let by_key = || {
                let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
                event.is_some_and(|event| event.r#type() == NSEventType::KeyDown)
            };
            let taken = LOOP.try_with(|state| {
                state.dragging.set(false);
                let over = state.carried.take()?;
                let taken = over.taken;
                // The system may still be busy with what says this.
                state.closed.borrow_mut().push(Box::new(over));
                Some(taken)
            });
            let end = if matches!(taken, Ok(Some(true))) {
                End::Taken
            } else if operation != NSDragOperation::None {
                End::Given
            } else if is_held() || by_key() {
                End::Cancelled
            } else {
                End::Left
            };
            if end == End::Given {
                // It is read when the one that took it gets to it.
                self.ivars().open.set(true);
            } else {
                // Any program can look at what lies there.
                session.draggingPasteboard().clearContents();
            }
            let (x, y) = place(released(at, self.mtm()), self.mtm());
            tell(Session::Ended { x, y, end });
        }
    }
);

/// Where the button came up, of a session that ended here. The system looks at the buttons as they are now, and ends it at
/// a move from before that if one still waited: then the event that says so follows in the queue, or is on its way.
fn released(at: NSPoint, mtm: MainThreadMarker) -> NSPoint {
    let up = NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp | NSEventMask::OtherMouseUp;
    let application = NSApplication::sharedApplication(mtm);
    let at_hand = application.currentEvent().map(|event| event.r#type());
    if at_hand.is_some_and(|kind| up.contains(NSEventMask::from_type(kind))) {
        return at;
    }
    let next = application.nextEventMatchingMask_untilDate_inMode_dequeue(
        up,
        None,
        // SAFETY: a constant of the system's, alive for as long as the process.
        unsafe { NSEventTrackingRunLoopMode },
        false,
    );
    next.map_or_else(NSEvent::mouseLocation, |event| on_screen(&event))
}

impl Source {
    fn goes(&self, at: NSPoint) {
        let _ = LOOP.try_with(|state| {
            if let Some(carried) = &mut *state.carried.borrow_mut() {
                carried.at = at;
            }
        });
        tell(Session::Moved);
    }
}

/// A place of the system's, from the top left of the main screen.
fn place(at: NSPoint, mtm: MainThreadMarker) -> (f64, f64) {
    (at.x, top(mtm) - at.y)
}

/// Hands this to the handler, or keeps it until that is free.
fn tell(session: Session) {
    let _ = LOOP.try_with(|state| {
        state
            .queue
            .borrow_mut()
            .push_back(Waiting::Carried(session));
    });
    drain();
}

/// What is carried, from when that was asked for until the system is done with it.
pub(crate) struct Held {
    /// Where it began. The window may close at any moment, and stays for the system until this is over.
    window: Retained<NSWindow>,
    view: Retained<View>,
    source: Retained<Source>,
    size: NSSize,
    grip: NSPoint,
    picture: Option<CFRetained<CGImage>>,
    /// Whether there is nothing to be seen in the place of the picture.
    hidden: bool,
    /// Where the mouse is with it, as the system counts places.
    at: NSPoint,
    /// `None` until the system was asked for one.
    session: Option<Retained<NSDraggingSession>>,
    /// Whether it was let go over a window of the run that took it.
    taken: bool,
}

impl Loop {
    /// Has the system begin what was asked for, right before it is asked for an event. In the middle of an answer to one,
    /// or of what the handler does, it could start before a button that came up is heard of, and wait for that for good.
    pub(crate) fn begin(&self) {
        let asked = |held: &Held| {
            let (window, view) = (held.window.clone(), held.view.clone());
            (window, view, held.source.clone(), held.at)
        };
        let asked = self
            .carried
            .borrow()
            .as_ref()
            .filter(|held| held.session.is_none())
            .map(asked);
        let Some((window, view, source, at)) = asked else {
            return;
        };
        let session = view
            .hand_over()
            .then(|| self.session(&window, &view, &source, at))
            .flatten();
        if session.is_none() {
            self.carried.replace(None);
            let (x, y) = place(at, view.mtm());
            let end = End::Cancelled;
            let ended = Waiting::Carried(Session::Ended { x, y, end });
            self.queue.borrow_mut().push_back(ended);
            self.nudge();
        }
        if let Some(held) = &mut *self.carried.borrow_mut() {
            held.session = session;
        }
        self.show();
    }

    /// Has the system show the picture as it is now.
    fn show(&self) {
        let shown = |held: &Held| {
            let picture = held.picture.clone().filter(|_| !held.hidden);
            Some((held.session.clone()?, picture))
        };
        let Some((session, picture)) = self.carried.borrow().as_ref().and_then(shown) else {
            return;
        };
        let shows = StackBlock::new(|item: NonNull<NSDraggingItem>, at: NSInteger, _| {
            if at == 0 {
                // SAFETY: the system hands over an item that is there for as long as this runs.
                let item = unsafe { item.as_ref() };
                let picture = picture.as_deref().map(AsRef::as_ref);
                // SAFETY: an image is one of the things an item can show.
                unsafe { item.setDraggingFrame_contents(item.draggingFrame(), picture) };
            }
        });
        // SAFETY: what is on the pasteboard are items of this class, and there are no further options.
        unsafe {
            session.enumerateDraggingItemsWithOptions_forView_classes_searchOptions_usingBlock(
                NSDraggingItemEnumerationOptions::empty(),
                None,
                &NSArray::from_slice(&[NSPasteboardItem::class()]),
                &NSDictionary::new(),
                &shows,
            );
        }
    }

    /// Asks the system for a session from this view on. It has one at a time.
    fn session(
        &self,
        window: &NSWindow,
        view: &View,
        source: &Source,
        at: NSPoint,
    ) -> Option<Retained<NSDraggingSession>> {
        let here = window.convertPointFromScreen(at);
        let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            NSEventType::LeftMouseDragged,
            here,
            NSEventModifierFlags::empty(),
            0.,
            window.windowNumber(),
            None,
            0,
            1,
            1.,
        )?;
        let frame = {
            let held = self.carried.borrow();
            let held = held.as_ref()?;
            let here = view.convertPoint_fromView(here, None);
            NSRect::new(
                NSPoint::new(here.x - held.grip.x, here.y - held.grip.y),
                held.size,
            )
        };
        let items: Vec<_> = source
            .ivars()
            .written(view.mtm())
            .iter()
            .map(|item| {
                let item = ProtocolObject::from_ref(&**item);
                let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), item);
                item.setDraggingFrame(frame);
                item
            })
            .collect();
        let source: &ProtocolObject<dyn NSDraggingSource> = ProtocolObject::from_ref(source);
        // SAFETY: the message takes these three. It returns nothing where there is a session already, which its declaration
        // does not say.
        let session: Option<Retained<NSDraggingSession>> = unsafe {
            msg_send![
                view,
                beginDraggingSessionWithItems: &*NSArray::from_retained_slice(&items),
                event: &*event,
                source: source,
            ]
        };
        let session = session?;
        // It is over as it is let go, and not once a picture has flown back.
        session.setAnimatesToStartingPositionsOnCancelOrFail(false);
        session.setDraggingFormation(NSDraggingFormation::None);
        Some(session)
    }
}

/// Asks for something to be carried from `view` on. What comes of it is told to the handler.
pub(crate) fn carry(window: &NSWindow, view: &View, carry: &Carry, mtm: MainThreadMarker) {
    let offer = Rc::new(Offer::new(carry));
    let source = Source::alloc(mtm).set_ivars(offer);
    // SAFETY: the plain initializer of the superclass.
    let source: Retained<Source> = unsafe { msg_send![super(source), init] };
    let at = view.mouse();
    let held = Held {
        window: window.retain(),
        view: view.retain(),
        source,
        size: NSSize::new(carry.size.0, carry.size.1),
        grip: NSPoint::new(carry.grip.0, carry.grip.1),
        picture: None,
        hidden: false,
        at,
        session: None,
        taken: false,
    };
    let _ = LOOP.try_with(|state| {
        let mut carried = state.carried.borrow_mut();
        if carried.is_none() {
            *carried = Some(held);
        } else {
            let (x, y) = place(at, mtm);
            let end = End::Cancelled;
            let ended = Waiting::Carried(Session::Ended { x, y, end });
            state.queue.borrow_mut().push_back(ended);
        }
    });
}

/// A window of the run took what was let go over it.
pub(crate) fn take() {
    let _ = LOOP.try_with(|state| {
        if let Some(held) = &mut *state.carried.borrow_mut() {
            held.taken = true;
        }
    });
}

/// Changes what is seen under the mouse, if anything is carried.
fn change(act: impl FnOnce(&mut Held)) {
    if MainThreadMarker::new().is_some() {
        LOOP.with(|state| {
            state.carried.borrow_mut().as_mut().map(act);
            state.show();
        });
    }
}

/// Shows this under the mouse from now on: `size` physical pixels, premultiplied `0xAARRGGBB`.
pub fn paint_carried(size: (u32, u32), pixels: &[u32]) {
    change(|held| held.picture = picture(size, pixels, true));
}

/// Has the picture seen under the mouse, or nothing.
pub fn show_carried(seen: bool) {
    change(|held| held.hidden = !seen);
}

/// Where the mouse is with what is carried, in points from the top left of the main screen.
pub fn carried_at() -> Option<(f64, f64)> {
    let mtm = MainThreadMarker::new()?;
    LOOP.with(|state| {
        state
            .carried
            .borrow()
            .as_ref()
            .map(|held| place(held.at, mtm))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_file_is_a_thing_of_its_own_and_a_text_lies_beside_the_first() {
        let files = ["/tmp/a b.txt", "/tmp/c.txt"].map(PathBuf::from);
        let forms = [Form::Files(&files), Form::Text("words")];
        let offer = |forms| {
            let offer = Offer::new(&Carry {
                size: (1., 1.),
                grip: (0., 0.),
                forms,
                early: false,
            });
            let said = |item: &Vec<(_, Retained<NSString>)>| -> Vec<String> {
                item.iter().map(|(_, form)| form.to_string()).collect()
            };
            offer.items.iter().map(said).collect::<Vec<_>>()
        };
        assert_eq!(
            offer(&forms),
            [
                vec!["file:///tmp/a%20b.txt", "words"],
                vec!["file:///tmp/c.txt"],
            ]
        );
        assert_eq!(offer(&forms[1..]), [["words"]]);
        assert_eq!(offer(&[]), [Vec::<String>::new()], "one that says nothing");
    }
}
