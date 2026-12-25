//! Windows that something other than the desktop shows (D-0052).
use crate::{
    Cursor, GesturePhase, KeyCode, KeyValue, Modifiers, NamedKey, Pointer, PointerButton, Rect,
    Scene, clipboard,
};
use std::{
    cell::{Cell, RefCell},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

/// Shows a window of the application in the desktop's place, and says what a person does there.
///
/// The window is named with [`Windows::through`](crate::Windows::through), like any other. It has its own scene, input,
/// focus and editor, and every hook of [`Render`](crate::Render) is called with it at hand. The outlet is dropped once
/// the application stops naming the window, and then nothing more is said of that window.
///
/// The host asks an outlet in its own turn and on its own thread: after the outlet woke it through its
/// [`OutletWaker`], and when the window is to be composed. Nothing here may wait.
pub trait Outlet<A> {
    /// How large the window is there now. `None` while nobody looks: nothing is composed then, whatever changes.
    fn view(&mut self) -> Option<OutletView>;

    /// Whether it takes a frame now. One that says no wakes the host once it does; the frame is composed then, of what
    /// the application is by then.
    fn ready(&mut self) -> bool {
        true
    }

    /// The next thing a person did there, in order, until there is none. An outlet that always has one is heard further
    /// after the other windows had their turn.
    fn next(&mut self) -> Option<Act>;

    /// A frame of the window was composed. Its paint can be kept as a [`Painting`](crate::Painting).
    fn show(&mut self, frame: OutletFrame<'_, A>);

    /// The application gave the window another title.
    fn titled(&mut self, _title: &str) {}

    /// Something was copied in the window, in answer to an [`Act`]. Returns whether it was taken. The desktop's
    /// clipboard is not told of it, and what is copied while nobody does anything is refused.
    fn copied(&mut self, _text: &str) -> bool {
        false
    }

    /// The text a paste in the window puts in, in answer to an [`Act`]. The desktop's clipboard is not read for it.
    fn pasted(&mut self) -> Option<String> {
        None
    }
}

/// How a window is seen in an [`Outlet`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutletView {
    /// Width and height in system logical units.
    pub size: (f32, f32),
    /// Physical pixels to one logical unit.
    pub scale: f32,
}

/// A frame of a window for its [`Outlet`].
#[non_exhaustive]
pub struct OutletFrame<'a, A> {
    /// Its number, one more than the frame before it.
    pub number: u64,
    /// What was composed.
    pub scene: &'a Scene<A>,
    /// The caret of the field that is written in, in system logical units: where an input method shows its candidates.
    /// `None` while no field is.
    pub caret: Option<Rect>,
    /// The shape of the pointer over the window.
    pub cursor: Cursor,
}

/// Wakes the host for one window: there is something to ask its [`Outlet`]. No window is composed only for that.
#[derive(Clone)]
pub struct OutletWaker {
    called: Arc<AtomicBool>,
    host: Weak<dyn Fn() + Send + Sync>,
}

impl OutletWaker {
    pub(crate) fn new(host: &Weak<dyn Fn() + Send + Sync>) -> Self {
        Self {
            called: Arc::default(),
            host: host.clone(),
        }
    }

    /// Has the host ask the outlet, in its next turn. May be called from any thread and at any time; it does nothing
    /// once the run is over.
    pub fn wake(&self) {
        // One that already waits to be asked is asked once.
        if !self.called.swap(true, Ordering::AcqRel)
            && let Some(host) = self.host.upgrade()
        {
            host();
        }
    }

    /// Whether the outlet waits to be asked.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn calls(&self) -> bool {
        self.called.load(Ordering::Acquire)
    }

    /// The outlet is asked now: what it has from here on is worth another call.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn answer(&self) {
        self.called.swap(false, Ordering::AcqRel);
    }
}

impl std::fmt::Debug for OutletWaker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OutletWaker")
    }
}

/// An outlet as the host and the clipboard have it.
pub(crate) struct Shown<A> {
    pub outlet: RefCell<Box<dyn Outlet<A>>>,
    #[cfg_attr(
        target_os = "android",
        allow(dead_code, reason = "the Android host opens no other window yet")
    )]
    pub waker: OutletWaker,
    /// Whether something a person did there is being done. What is copied and pasted meanwhile is that person's.
    pub acting: Cell<bool>,
}

impl<A> clipboard::Aside for Shown<A> {
    fn read(&self) -> Option<String> {
        let mut outlet = self.outlet.try_borrow_mut().ok()?;
        self.acting.get().then(|| outlet.pasted()).flatten()
    }
    fn write(&self, text: &str) -> bool {
        let outlet = self.outlet.try_borrow_mut();
        self.acting.get() && outlet.is_ok_and(|mut outlet| outlet.copied(text))
    }
}

/// One thing a person did in a window an [`Outlet`] shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Act {
    /// The number of the frame that person saw ([`OutletFrame::number`]). A press, a turn of the wheel and a gesture
    /// meet what was at the point in that frame, if the application still offers it, and nothing if it does not or if
    /// the frame is older than the last four. A pointer that moves, a key and text meet what is there now.
    pub frame: u64,
    /// What it was.
    pub did: Did,
}

/// What a person can do to a window. Points are in system logical units, from the corner of the window.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Did {
    /// The window took the keyboard, or lost it. Keys mean nothing to one that has not.
    Focused(bool),
    /// Other modifiers are held.
    Modifiers(Modifiers),
    /// A mouse or a pen came over the window or moved there, or a contact that is down moved.
    Moved {
        /// Which.
        pointer: Pointer,
        /// Where it is.
        point: (f32, f32),
    },
    /// It left the window, or the system took it away.
    Left {
        /// Which.
        pointer: Pointer,
    },
    /// A button went down or came up. A contact and the tip of a pen are the [primary](PointerButton::Primary) one.
    Button {
        /// Of which pointer.
        pointer: Pointer,
        /// Which.
        button: PointerButton,
        /// Down, rather than up.
        pressed: bool,
        /// Where the pointer is.
        point: (f32, f32),
    },
    /// A wheel turned, or fingers moved on a touchpad.
    Wheel {
        /// Where the pointer is.
        point: (f32, f32),
        /// Notches, or logical units if `precise`: positive to the right and down, the way the content is asked to
        /// advance, as in [`Event::Wheel`](crate::Event::Wheel).
        delta: (f32, f32),
        /// Fingers, rather than a wheel with notches.
        precise: bool,
    },
    /// Two contacts on a touchpad moved apart (positive) or together, by this change of scale.
    Pinched(f32, GesturePhase),
    /// Two contacts on a touchpad turned clockwise, by this many radians.
    Turned(f32, GesturePhase),
    /// A key went down or came up. The modifiers are the ones last told.
    Key {
        /// What it means on that person's layout.
        key: OwnedKey,
        /// The text it types.
        text: Option<String>,
        /// Where it is on the keyboard.
        code: Option<KeyCode>,
        /// It is held and counted again.
        repeat: bool,
        /// Down, rather than up.
        pressed: bool,
    },
    /// An input method shows this text while it is not settled; empty is none.
    Composing(String),
    /// An input method settled on this text.
    Composed(String),
}

/// A [`KeyValue`] that has its text.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OwnedKey {
    /// A key with a name.
    Named(NamedKey),
    /// What the layout makes of it.
    Character(String),
    /// The beginning of a letter with an accent, by that accent if it is known.
    Dead(Option<char>),
    /// None of these.
    Unidentified,
}

impl OwnedKey {
    /// The value as a hook is given it.
    pub fn value(&self) -> KeyValue<'_> {
        match self {
            Self::Named(name) => KeyValue::Named(*name),
            Self::Character(text) => KeyValue::Character(text),
            Self::Dead(accent) => KeyValue::Dead(*accent),
            Self::Unidentified => KeyValue::Unidentified,
        }
    }
}

impl From<KeyValue<'_>> for OwnedKey {
    fn from(value: KeyValue<'_>) -> Self {
        match value {
            KeyValue::Named(name) => Self::Named(name),
            KeyValue::Character(text) => Self::Character(text.to_owned()),
            KeyValue::Dead(accent) => Self::Dead(accent),
            KeyValue::Unidentified => Self::Unidentified,
        }
    }
}
