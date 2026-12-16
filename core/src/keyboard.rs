//! Layout-dependent keyboard data, distinct from navigation commands.

/// Held modifiers, independent of which side of the keyboard is used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers(u8);

impl Modifiers {
    /// Shift bit; combine modifier bits with `|`.
    pub const SHIFT: Self = Self(1);
    /// Control bit, independent of Shift, Alt and Meta.
    pub const CONTROL: Self = Self(2);
    /// Alt bit, without distinguishing the left and right keys.
    pub const ALT: Self = Self(4);
    /// Meta bit; the application decides whether Meta is its command modifier.
    pub const META: Self = Self(8);

    /// Whether Shift was held, possibly alongside other modifiers.
    pub const fn shift(self) -> bool {
        self.0 & Self::SHIFT.0 != 0
    }

    /// Whether Control was held, possibly alongside other modifiers.
    pub const fn control(self) -> bool {
        self.0 & Self::CONTROL.0 != 0
    }

    /// Whether Alt was held, possibly alongside other modifiers.
    pub const fn alt(self) -> bool {
        self.0 & Self::ALT.0 != 0
    }

    /// Whether Meta was held, possibly alongside other modifiers.
    pub const fn meta(self) -> bool {
        self.0 & Self::META.0 != 0
    }

    /// True when none of the four tracked modifiers was held.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl std::ops::BitOr for Modifiers {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

// The enum and platform translation share this one vocabulary.
/// Pass the scene’s named-key vocabulary to the host’s translation macro.
/// Applications match [`NamedKey`] rather than invoking this macro.
#[doc(hidden)]
#[doc(hidden)]
#[macro_export]
macro_rules! xen_named_keys {
    ($define:ident) => {
        $define! {
            Alt, AltGraph, CapsLock, Control, Fn, FnLock, Meta, NumLock, ScrollLock,
            Shift, Symbol, SymbolLock, Hyper, Super,
            Enter, Tab, ArrowDown, ArrowLeft, ArrowRight, ArrowUp, End, Home,
            PageDown, PageUp, GoBack, GoHome,
            Backspace, Clear, Copy, CrSel, Cut, Delete, EraseEof, ExSel, Insert,
            Paste, Redo, Undo, Again, Cancel, Find, Help, Select,
            Escape, ContextMenu, Pause, PrintScreen,
            F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12,
            F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24,
            F25, F26, F27, F28, F29, F30, F31, F32, F33, F34, F35,
            Eject, Play, MediaClose, MediaFastForward, MediaPause, MediaPlay,
            MediaPlayPause, MediaRecord, MediaRewind, MediaStop, MediaTrackNext,
            MediaTrackPrevious, AudioVolumeDown, AudioVolumeUp, AudioVolumeMute,
            MicrophoneVolumeMute, BrowserBack, BrowserFavorites, BrowserForward,
            BrowserHome, BrowserRefresh, BrowserSearch, BrowserStop,
        }
    };
}

macro_rules! define_named_keys {
    ($($name:ident,)*) => {
        /// A W3C UI Events key name. Space is a character, not a named key.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum NamedKey {
            $(#[doc = concat!("Logical `", stringify!($name), "` key, independent of physical position or side.")] $name,)*
        }
    };
}

xen_named_keys!(define_named_keys);

/// Logical value in the active keyboard layout, with modifiers applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyValue<'a> {
    /// A recognized non-character key from XEN’s named subset.
    Named(NamedKey),
    /// Layout-produced characters, including space, borrowed for this delivery.
    Character(&'a str),
    /// A dead key awaiting composition, with its accent if known.
    Dead(Option<char>),
    /// The platform supplied no logical value recognized by XEN.
    Unidentified,
}

/// A key press or release. The receiving hook distinguishes the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Keystroke<'a> {
    /// Layout-dependent value, distinct from the text the platform would insert.
    pub key: KeyValue<'a>,
    /// Text the key would insert, if translated by the platform.
    pub text: Option<&'a str>,
    /// Modifiers held when the key changed.
    pub modifiers: Modifiers,
    /// Whether this is an auto-repeat.
    pub repeat: bool,
}

impl<'a> Keystroke<'a> {
    /// Start a non-repeating stroke with no modifiers or translated text.
    pub const fn new(key: KeyValue<'a>) -> Self {
        Self {
            key,
            text: None,
            modifiers: Modifiers(0),
            repeat: false,
        }
    }

    /// Attach the translated insertion text without changing the logical key.
    pub const fn text(mut self, text: &'a str) -> Self {
        self.text = Some(text);
        self
    }

    /// Replace the complete set of held modifiers for this stroke.
    pub const fn modifiers(mut self, modifiers: Modifiers) -> Self {
        self.modifiers = modifiers;
        self
    }

    /// Mark auto-repeat with `true` or an initial press with `false`.
    pub const fn repeat(mut self, repeat: bool) -> Self {
        self.repeat = repeat;
        self
    }
}
