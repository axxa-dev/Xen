//! Windows that something other than the desktop shows (D-0052).
use crate::{
    Cursor, GesturePhase, Handover, KeyCode, KeyValue, Modifiers, NamedKey, Pointer, PointerButton,
    Rect, Scene, WindowCommand, clipboard,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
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

    /// The window asks this of whoever shows it, as one on the desktop asks it of the system: the application did
    /// ([`Render::take_window_command`](crate::Render::take_window_command)), or a person who pressed the caption or an
    /// edge that the window paints itself. Every [`WindowCommand`] comes here but [`WindowCommand::Close`], which ends
    /// the window. Nothing has to be done, and nothing is waited for: what became of it is told as it always is, by
    /// [`view`](Self::view) and [`next`](Self::next). A wish to paste comes to [`paste`](Self::paste).
    fn asked(&mut self, _command: WindowCommand) {}

    /// Because of what a person did there, the window or one inside it wants the text on that person's clipboard:
    /// [`WindowCommand::Paste`] or [`WindowCommand::PastePrimary`]. Give it with a [`Did::Pasted`] that says what it
    /// answers, whenever it is there. Where there is none, or it is not given, nothing has to be said.
    fn paste(&mut self, _asked: Paste) {}

    /// Because of what a person did here, a window of this program is to come to the front of the desktop, or the program
    /// `to` is, by the number of its process. A desktop knows of what was done only in the program where it was: whoever
    /// shows this window there asks it with [`Redraw::hand_over`](crate::Redraw::hand_over), and `then` is called with
    /// what came. To drop it is to have none, which is the default: the window is then mostly only marked as wanting
    /// attention.
    fn hand_over(&mut self, _to: Option<u32>, _then: Box<dyn FnOnce(Option<Handover>) + Send>) {}

    /// Something was copied in the window, in answer to an [`Act`]. Returns whether it was taken. The desktop's
    /// clipboard is not told of it, and what is copied while nobody does anything is refused.
    fn copied(&mut self, _text: &str) -> bool {
        false
    }

    /// Text was selected in the window, in answer to an [`Act`]: whoever is there may paste it with the middle button.
    /// Returns whether it was taken. Asked only where [`has_primary`](Self::has_primary) says so.
    fn selected(&mut self, _text: &str) -> bool {
        false
    }

    /// Whether whoever is there has a [primary selection](crate::clipboard::has_primary) beside the clipboard.
    fn has_primary(&self) -> bool {
        false
    }
}

/// What a window asks an [`Outlet`] for when it wants to paste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Paste {
    /// It wants what was selected last ([`WindowCommand::PastePrimary`]), and not what was copied.
    pub primary: bool,
    /// The window that asked, by the host's name for it.
    pub(crate) window: u32,
}

/// How a window is seen in an [`Outlet`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct OutletView {
    /// Width and height in system logical units.
    pub size: (f32, f32),
    /// Physical pixels to one logical unit.
    pub scale: f32,
    /// The colours of what is around it there. The window reads them in its
    /// [`WindowState::around`](crate::WindowState::around).
    pub around: Option<Around>,
}

impl OutletView {
    /// A window of `size` system logical units at `scale` physical pixels to one of them.
    pub const fn new(size: (f32, f32), scale: f32) -> Self {
        Self {
            size,
            scale,
            around: None,
        }
    }
}

/// The colours of what a window is shown in, for one that wants to look like a part of it. As every colour of a scene
/// they are `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Around {
    /// What it lies on.
    pub ground: u32,
    /// The text on that.
    pub ink: u32,
    /// What stands out there: a link, a ring around the focus.
    pub accent: u32,
}

/// A frame of a window for its [`Outlet`].
#[non_exhaustive]
pub struct OutletFrame<'a, A> {
    /// Its number, one more than the frame before it.
    pub number: u64,
    /// What was composed.
    pub scene: &'a Scene<A>,
    /// The caret of the field that whoever is there writes in, in system logical units: where an input method shows its
    /// candidates. `None` while they write in none.
    pub caret: Option<Rect>,
    /// Which field that is: another number for another field, and zero for none. What an input method has not settled
    /// in one is not to go on in the next.
    pub field: u32,
    /// Whether that field takes a password, and the system of whoever is there is to be told so, as
    /// [`Editor::secret`](crate::Editor::secret) does. It has another number once it takes none any more.
    pub secret: bool,
    /// The shape of the pointer over the window.
    pub cursor: Cursor,
    /// Whether files would be taken where they were held over the window last ([`Did::FilesHeld`]).
    pub takes_files: bool,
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
    /// The window at hand, by the host's name for it.
    pub at_hand: Cell<u32>,
}

impl<A> Shown<A> {
    pub(crate) fn new(outlet: Box<dyn Outlet<A>>, waker: OutletWaker) -> Self {
        Self {
            outlet: outlet.into(),
            waker,
            acting: Cell::default(),
            at_hand: Cell::default(),
        }
    }

    /// The window called `from` asks this of whoever is there. It is that of the outlet, or one inside it.
    pub(crate) fn ask(&self, command: WindowCommand, from: u32) {
        let mut outlet = self.outlet.borrow_mut();
        let primary = command == WindowCommand::PastePrimary;
        if primary || command == WindowCommand::Paste {
            outlet.paste(Paste {
                primary,
                window: from,
            });
        } else {
            outlet.asked(command);
        }
    }
}

impl<A> clipboard::Aside for Shown<A> {
    fn ask(&self, primary: bool) -> bool {
        // An outlet that asks for its own clipboard is given nothing.
        let asks = self.acting.get() && self.outlet.try_borrow_mut().is_ok();
        if asks {
            let command = match primary {
                true => WindowCommand::PastePrimary,
                false => WindowCommand::Paste,
            };
            Self::ask(self, command, self.at_hand.get());
        }
        asks
    }
    fn write(&self, text: &str) -> bool {
        let outlet = self.outlet.try_borrow_mut();
        self.acting.get() && outlet.is_ok_and(|mut outlet| outlet.copied(text))
    }
    fn has_primary(&self) -> bool {
        self.outlet.try_borrow().is_ok_and(|one| one.has_primary())
    }
    fn write_primary(&self, text: &str) -> bool {
        let outlet = self.outlet.try_borrow_mut();
        self.acting.get()
            && outlet.is_ok_and(|mut outlet| outlet.has_primary() && outlet.selected(text))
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
    /// Text from the clipboard of whoever is there, or that was let go over the window: for the field that is written
    /// in, or for [`Render::pasted`](crate::Render::pasted).
    Pasted {
        /// The text.
        text: String,
        /// What it answers ([`Outlet::paste`]): it goes to the window that asked then, and nowhere if that has gone.
        /// What nobody asked for goes to the window that is typed in.
        asked: Option<Paste>,
    },
    /// Files are held over the window at this point, or are gone without having been let go. Whether they would be taken
    /// is told by [`OutletFrame::takes_files`].
    FilesHeld(Option<(f32, f32)>),
    /// Files were let go. They are the application's if it would take them at that point.
    FilesDropped {
        /// Where each is, on the machine of the application.
        paths: Vec<PathBuf>,
        /// Where the pointer is.
        point: (f32, f32),
    },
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
