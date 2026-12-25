//! Numbers for the names the engine has: keys, pointer shapes, roles.
//!
//! The engine may add a name anywhere in its lists, and two applications are built with different ones. So the numbers
//! are this package's own. One that was given out never changes and is not given again; a new name takes the next.
use xen::{Cursor, KeyCode, NamedKey, Role};

macro_rules! numbered {
    ($(#[$doc:meta])* $to:ident, $from:ident, $kind:ident, $number:ty { $($n:literal $name:ident,)* }) => {
        $(#[$doc])*
        pub(crate) fn $to(value: $kind) -> $number {
            match value {
                $($kind::$name => $n,)*
                _ => 0,
            }
        }
        /// The other way round. `None` for a number that was never given out.
        pub(crate) fn $from(number: $number) -> Option<$kind> {
            match number {
                $($n => Some($kind::$name),)*
                _ => None,
            }
        }
    };
}

numbered! {
    /// The number of a key with a name; zero for one that has none yet, which crosses as a key without a meaning.
    named, named_of, NamedKey, u16 {
        1 Alt, 2 AltGraph, 3 CapsLock, 4 Control, 5 Fn, 6 FnLock, 7 Meta, 8 NumLock, 9 ScrollLock, 10 Shift,
        11 Symbol, 12 SymbolLock, 13 Hyper, 14 Super, 15 Enter, 16 Tab, 17 ArrowDown, 18 ArrowLeft, 19 ArrowRight,
        20 ArrowUp, 21 End, 22 Home, 23 PageDown, 24 PageUp, 25 GoBack, 26 GoHome, 27 Backspace, 28 Clear, 29 Copy,
        30 CrSel, 31 Cut, 32 Delete, 33 EraseEof, 34 ExSel, 35 Insert, 36 Paste, 37 Redo, 38 Undo, 39 Again,
        40 Cancel, 41 Find, 42 Help, 43 Select, 44 Escape, 45 ContextMenu, 46 Pause, 47 PrintScreen, 48 F1, 49 F2,
        50 F3, 51 F4, 52 F5, 53 F6, 54 F7, 55 F8, 56 F9, 57 F10, 58 F11, 59 F12, 60 F13, 61 F14, 62 F15, 63 F16,
        64 F17, 65 F18, 66 F19, 67 F20, 68 F21, 69 F22, 70 F23, 71 F24, 72 F25, 73 F26, 74 F27, 75 F28, 76 F29,
        77 F30, 78 F31, 79 F32, 80 F33, 81 F34, 82 F35, 83 Eject, 84 Play, 85 MediaClose, 86 MediaFastForward,
        87 MediaPause, 88 MediaPlay, 89 MediaPlayPause, 90 MediaRecord, 91 MediaRewind, 92 MediaStop,
        93 MediaTrackNext, 94 MediaTrackPrevious, 95 AudioVolumeDown, 96 AudioVolumeUp, 97 AudioVolumeMute,
        98 MicrophoneVolumeMute, 99 BrowserBack, 100 BrowserFavorites, 101 BrowserForward, 102 BrowserHome,
        103 BrowserRefresh, 104 BrowserSearch, 105 BrowserStop,
    }
}

numbered! {
    /// The number of a place on the keyboard; zero for one that has none yet, which crosses as an unknown place.
    code, code_of, KeyCode, u16 {
        1 Backquote, 2 Backslash, 3 BracketLeft, 4 BracketRight, 5 Comma, 6 Digit0, 7 Digit1, 8 Digit2, 9 Digit3,
        10 Digit4, 11 Digit5, 12 Digit6, 13 Digit7, 14 Digit8, 15 Digit9, 16 Equal, 17 IntlBackslash, 18 IntlRo,
        19 IntlYen, 20 KeyA, 21 KeyB, 22 KeyC, 23 KeyD, 24 KeyE, 25 KeyF, 26 KeyG, 27 KeyH, 28 KeyI, 29 KeyJ,
        30 KeyK, 31 KeyL, 32 KeyM, 33 KeyN, 34 KeyO, 35 KeyP, 36 KeyQ, 37 KeyR, 38 KeyS, 39 KeyT, 40 KeyU,
        41 KeyV, 42 KeyW, 43 KeyX, 44 KeyY, 45 KeyZ, 46 Minus, 47 Period, 48 Quote, 49 Semicolon, 50 Slash,
        51 AltLeft, 52 AltRight, 53 Backspace, 54 CapsLock, 55 ContextMenu, 56 ControlLeft, 57 ControlRight,
        58 Enter, 59 MetaLeft, 60 MetaRight, 61 ShiftLeft, 62 ShiftRight, 63 Space, 64 Tab, 65 Convert,
        66 KanaMode, 67 Lang1, 68 Lang2, 69 Lang3, 70 Lang4, 71 Lang5, 72 NonConvert, 73 Delete, 74 End, 75 Help,
        76 Home, 77 Insert, 78 PageDown, 79 PageUp, 80 ArrowDown, 81 ArrowLeft, 82 ArrowRight, 83 ArrowUp,
        84 NumLock, 85 Numpad0, 86 Numpad1, 87 Numpad2, 88 Numpad3, 89 Numpad4, 90 Numpad5, 91 Numpad6,
        92 Numpad7, 93 Numpad8, 94 Numpad9, 95 NumpadAdd, 96 NumpadBackspace, 97 NumpadClear,
        98 NumpadClearEntry, 99 NumpadComma, 100 NumpadDecimal, 101 NumpadDivide, 102 NumpadEnter,
        103 NumpadEqual, 104 NumpadHash, 105 NumpadMemoryAdd, 106 NumpadMemoryClear, 107 NumpadMemoryRecall,
        108 NumpadMemoryStore, 109 NumpadMemorySubtract, 110 NumpadMultiply, 111 NumpadParenLeft,
        112 NumpadParenRight, 113 NumpadStar, 114 NumpadSubtract, 115 Escape, 116 Fn, 117 FnLock,
        118 PrintScreen, 119 ScrollLock, 120 Pause, 121 BrowserBack, 122 BrowserFavorites, 123 BrowserForward,
        124 BrowserHome, 125 BrowserRefresh, 126 BrowserSearch, 127 BrowserStop, 128 Eject, 129 LaunchApp1,
        130 LaunchApp2, 131 LaunchMail, 132 MediaPlayPause, 133 MediaSelect, 134 MediaStop, 135 MediaTrackNext,
        136 MediaTrackPrevious, 137 Power, 138 Sleep, 139 AudioVolumeDown, 140 AudioVolumeMute,
        141 AudioVolumeUp, 142 WakeUp, 143 Hyper, 144 Super, 145 Turbo, 146 Abort, 147 Resume, 148 Suspend,
        149 Again, 150 Copy, 151 Cut, 152 Find, 153 Open, 154 Paste, 155 Props, 156 Select, 157 Undo,
        158 Hiragana, 159 Katakana, 160 F1, 161 F2, 162 F3, 163 F4, 164 F5, 165 F6, 166 F7, 167 F8, 168 F9,
        169 F10, 170 F11, 171 F12, 172 F13, 173 F14, 174 F15, 175 F16, 176 F17, 177 F18, 178 F19, 179 F20,
        180 F21, 181 F22, 182 F23, 183 F24,
    }
}

numbered! {
    /// The number of a pointer shape; zero for one that has none yet, which crosses as the arrow.
    cursor, cursor_of, Cursor, u8 {
        1 Default, 2 Pointer, 3 Text, 4 Grab, 5 Grabbing, 6 Move, 7 NotAllowed, 8 Crosshair, 9 Wait, 10 Progress,
        11 Help, 12 ResizeHorizontal, 13 ResizeVertical, 14 ResizeFalling, 15 ResizeRising,
    }
}

numbered! {
    /// The number of a role; zero for one that has none yet, which crosses as a group.
    role, role_of, Role, u8 {
        1 Button, 2 Link, 3 Switch, 4 Slider, 5 Tab, 6 TextField, 7 List, 8 ListItem, 9 Dialog, 10 Text, 11 Image,
        12 Group,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    macro_rules! list {
        ($($name:ident,)*) => { &[$(Kind::$name),*] };
    }

    #[test]
    fn every_key_of_the_engine_has_a_number_of_its_own_and_comes_back_from_it() {
        // A key the engine gained fails here until it is given the next number.
        let named_keys: &[NamedKey] = {
            use NamedKey as Kind;
            xen::xen_named_keys!(list)
        };
        let codes: &[KeyCode] = {
            use KeyCode as Kind;
            xen::xen_key_codes!(list)
        };
        for key in named_keys {
            assert_eq!(named_of(named(*key)), Some(*key), "{key:?}");
        }
        for key in codes {
            assert_eq!(code_of(code(*key)), Some(*key), "{key:?}");
        }
        assert_eq!((named_of(0), code_of(0)), (None, None));
    }

    #[test]
    fn a_number_that_was_given_out_stays_what_it_was() {
        // The first and the last of each list as they were when it was written.
        assert_eq!(
            [
                named(NamedKey::Alt),
                named(NamedKey::Enter),
                named(NamedKey::F1),
                named(NamedKey::BrowserStop),
                code(KeyCode::Backquote),
                code(KeyCode::KeyA),
                code(KeyCode::Escape),
                code(KeyCode::F24),
            ],
            [1, 15, 48, 105, 1, 20, 115, 183]
        );
        assert_eq!(
            [
                cursor(Cursor::Default),
                cursor(Cursor::ResizeRising),
                role(Role::Button),
                role(Role::Group),
            ],
            [1, 15, 1, 12]
        );
    }
}
