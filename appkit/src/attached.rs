//! Windows that are attached to another (D-0056): children of it to the system, which moves, hides, shows and stacks them
//! with their parent. Here is what the system leaves open: that one has the keyboard without a frame, that the title bar
//! which is lit stays its parent's, and that it is at its place to the point.

use crate::Place;
use objc2::{
    DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
};
use objc2_app_kit::{
    NSBackingStoreType, NSResponder, NSScreen, NSWindow, NSWindowCollectionBehavior,
    NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_foundation::{NSObject, NSPoint, NSRect, NSSize};
use std::cell::Cell;

/// What the system does not keep for a window that belongs to another.
pub(crate) struct State {
    /// The window it is attached to, also before it is seen.
    parent: Retained<NSWindow>,
    place: Cell<Place>,
}

define_class!(
    // SAFETY: `NSWindow` asks nothing of a subclass but to be used on the main thread, which the kind below says; the
    // class has no `Drop`.
    #[unsafe(super(NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "XenAttached"]
    #[ivars = State]
    pub(crate) struct Attached;

    impl Attached {
        /// A window without a frame has the keyboard only if its class says so.
        #[unsafe(method(canBecomeKeyWindow))]
        fn takes_keyboard(&self) -> bool {
            true
        }

        /// The title bar of the main window is lit, and this one has none.
        #[unsafe(method(canBecomeMainWindow))]
        fn leads(&self) -> bool {
            false
        }

        /// The system would push it from under the menu bar, and away from its parent.
        #[unsafe(method(constrainFrameRect:toScreen:))]
        fn constrained(&self, frame: NSRect, _screen: Option<&NSScreen>) -> NSRect {
            frame
        }
    }
);

impl Attached {
    /// Makes a window that is to stand there against `parent`. It is not seen yet.
    pub(crate) fn new(parent: &NSWindow, place: Place, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(State {
            parent: objc2::Message::retain(parent),
            place: Cell::new(place),
        });
        // SAFETY: the designated initializer of the superclass, on a window allocated a line above.
        let this: Retained<Self> = unsafe {
            msg_send![
                super(this),
                initWithContentRect: frame(corner(parent), place),
                styleMask: NSWindowStyleMask::Borderless,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        };
        // It is a part of its parent wherever the system lists windows or goes through them.
        this.setExcludedFromWindowsMenu(true);
        this.setCollectionBehavior(
            NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        this
    }

    /// The same window, if it is one of these.
    pub(crate) fn of(window: &NSWindow) -> Option<&Self> {
        window.downcast_ref()
    }

    /// Has it stand there from now on.
    pub(crate) fn stand(&self, place: Place) {
        self.ivars().place.set(place);
        self.settle();
    }

    /// Has the system keep it with its parent: from now on it is seen when that one is.
    pub(crate) fn join(&self) {
        // The parent may have moved since the place was taken.
        self.settle();
        // SAFETY: a parent is there before what is attached to it, so no window is its own parent's.
        unsafe {
            self.ivars()
                .parent
                .addChildWindow_ordered(self, NSWindowOrderingMode::Above);
        }
    }

    /// Puts it to its place, as its parent stands now.
    fn settle(&self) {
        let state = self.ivars();
        let frame = frame(corner(&state.parent), state.place.get());
        let old = self.frame();
        if old.size != frame.size {
            // Whoever draws it hears of the size before a picture is asked for.
            self.setFrame_display(frame, false);
        } else if old.origin != frame.origin {
            self.setFrameOrigin(frame.origin);
        }
    }

    /// The window at the end of the line of those it belongs to, which stands alone.
    pub(crate) fn root(&self) -> Retained<NSWindow> {
        let mut root = self.ivars().parent.clone();
        while let Some(one) = Self::of(&root) {
            root = one.ivars().parent.clone();
        }
        root
    }
}

/// The part of the screen what a window shows is on, which the system counts from the bottom left.
pub(crate) fn content(window: &NSWindow) -> NSRect {
    window.contentView().map_or(window.frame(), |view| {
        window.convertRectToScreen(view.frame())
    })
}

/// Where the top left corner of that is.
pub(crate) fn corner(window: &NSWindow) -> NSPoint {
    let NSRect { origin, size } = content(window);
    NSPoint::new(origin.x, origin.y + size.height)
}

/// The frame of a window at a place from that corner.
fn frame(corner: NSPoint, place: Place) -> NSRect {
    NSRect::new(
        NSPoint::new(corner.x + place.x, corner.y - place.y - place.height),
        NSSize::new(place.width, place.height),
    )
}

/// Puts what is attached to a window to its place again. The system takes it along as the window moves, and leaves it
/// behind as the window changes its size.
pub(crate) fn settle(parent: &NSWindow) {
    for child in parent.childWindows().iter().flatten() {
        if let Some(one) = Attached::of(&child) {
            one.settle();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_counted_down_from_the_corner_and_a_frame_up_from_the_floor() {
        let at = |x, y| {
            let (width, height) = (160., 140.);
            let place = Place {
                x,
                y,
                width,
                height,
            };
            let frame = frame(NSPoint::new(500., 700.), place);
            assert_eq!(frame.size, NSSize::new(width, height));
            (frame.origin.x, frame.origin.y)
        };
        assert_eq!(at(360., 40.), (860., 520.), "beside it");
        assert_eq!(at(60., -140.), (560., 700.), "above it");
        assert_eq!(at(-160., 0.), (340., 560.), "at its left");
    }
}
