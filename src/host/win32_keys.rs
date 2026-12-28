//! What a key of a Windows keyboard means (D-0041).
//!
//! The system reports a key as a scan code, a virtual key and the characters its layout typed. This turns the
//! three into the physical key, the logical value and the text a scene is told of. It asks the system nothing
//! itself, so it is tested on every platform.

use super::stroke::{Stroke, Value};
use crate::{KeyCode, Modifiers, NamedKey};

/// The virtual key of text another program sends as if it were typed.
const PACKET: u16 = 0xE7;

/// The keys that change what the others mean, as held when a key changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Held {
    pub(super) shift: bool,
    pub(super) left_control: bool,
    pub(super) right_control: bool,
    pub(super) left_alt: bool,
    pub(super) right_alt: bool,
    /// Either of the keys with the system's sign.
    pub(super) meta: bool,
    /// Whether Caps Lock is on.
    pub(super) caps: bool,
}

/// What the layout says a key prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Printed {
    /// Nothing: the key has no character on this layout.
    Nothing,
    /// These characters.
    Text(String),
    /// Nothing yet: the key begins a sequence that composes one character, with this accent when the layout
    /// names it.
    Dead(Option<char>),
}

/// The physical key a scan code names: the code of the first set, with `0xE000` added for a key of the extended
/// set. The layout has no say in it.
pub(super) fn physical(scan: u16) -> Option<KeyCode> {
    use KeyCode as To;
    const ROWS: [(u16, &[KeyCode]); 4] = [
        (
            0x02,
            &[
                To::Digit1,
                To::Digit2,
                To::Digit3,
                To::Digit4,
                To::Digit5,
                To::Digit6,
                To::Digit7,
                To::Digit8,
                To::Digit9,
                To::Digit0,
                To::Minus,
                To::Equal,
                To::Backspace,
                To::Tab,
                To::KeyQ,
                To::KeyW,
                To::KeyE,
                To::KeyR,
                To::KeyT,
                To::KeyY,
                To::KeyU,
                To::KeyI,
                To::KeyO,
                To::KeyP,
                To::BracketLeft,
                To::BracketRight,
                To::Enter,
                To::ControlLeft,
                To::KeyA,
                To::KeyS,
                To::KeyD,
                To::KeyF,
                To::KeyG,
                To::KeyH,
                To::KeyJ,
                To::KeyK,
                To::KeyL,
                To::Semicolon,
                To::Quote,
                To::Backquote,
                To::ShiftLeft,
                To::Backslash,
                To::KeyZ,
                To::KeyX,
                To::KeyC,
                To::KeyV,
                To::KeyB,
                To::KeyN,
                To::KeyM,
                To::Comma,
                To::Period,
                To::Slash,
                To::ShiftRight,
                To::NumpadMultiply,
                To::AltLeft,
                To::Space,
                To::CapsLock,
                To::F1,
                To::F2,
                To::F3,
                To::F4,
                To::F5,
                To::F6,
                To::F7,
                To::F8,
                To::F9,
                To::F10,
                // The key that sends this code without the extended mark is Pause; Num Lock sends it with the mark.
                To::Pause,
                To::ScrollLock,
                To::Numpad7,
                To::Numpad8,
                To::Numpad9,
                To::NumpadSubtract,
                To::Numpad4,
                To::Numpad5,
                To::Numpad6,
                To::NumpadAdd,
                To::Numpad1,
                To::Numpad2,
                To::Numpad3,
                To::Numpad0,
                To::NumpadDecimal,
                To::PrintScreen,
            ],
        ),
        (
            0x56,
            &[To::IntlBackslash, To::F11, To::F12, To::NumpadEqual],
        ),
        (
            0x64,
            &[
                To::F13,
                To::F14,
                To::F15,
                To::F16,
                To::F17,
                To::F18,
                To::F19,
                To::F20,
                To::F21,
                To::F22,
                To::F23,
            ],
        ),
        (0x70, &[To::KanaMode, To::Lang2, To::Lang1, To::IntlRo]),
    ];
    if scan == 0x01 {
        return Some(To::Escape);
    }
    for (first, row) in ROWS {
        if let Some(code) = scan
            .checked_sub(first)
            .and_then(|index| row.get(usize::from(index)))
        {
            return Some(*code);
        }
    }
    Some(match scan {
        0x76 => To::F24,
        0x77 => To::Lang4,
        0x78 => To::Lang3,
        0x79 => To::Convert,
        0x7B => To::NonConvert,
        0x7D => To::IntlYen,
        0x7E => To::NumpadComma,
        0xE010 => To::MediaTrackPrevious,
        0xE019 => To::MediaTrackNext,
        0xE01C => To::NumpadEnter,
        0xE01D => To::ControlRight,
        0xE020 => To::AudioVolumeMute,
        0xE021 => To::LaunchApp2,
        0xE022 => To::MediaPlayPause,
        0xE024 => To::MediaStop,
        0xE02E => To::AudioVolumeDown,
        0xE030 => To::AudioVolumeUp,
        0xE032 => To::BrowserHome,
        0xE035 => To::NumpadDivide,
        0xE037 => To::PrintScreen,
        0xE038 => To::AltRight,
        0xE045 => To::NumLock,
        0xE046 => To::Pause,
        0xE047 => To::Home,
        0xE048 => To::ArrowUp,
        0xE049 => To::PageUp,
        0xE04B => To::ArrowLeft,
        0xE04D => To::ArrowRight,
        0xE04F => To::End,
        0xE050 => To::ArrowDown,
        0xE051 => To::PageDown,
        0xE052 => To::Insert,
        0xE053 => To::Delete,
        0xE05B => To::MetaLeft,
        0xE05C => To::MetaRight,
        0xE05D => To::ContextMenu,
        0xE05E => To::Power,
        0xE05F => To::Sleep,
        0xE063 => To::WakeUp,
        0xE065 => To::BrowserSearch,
        0xE066 => To::BrowserFavorites,
        0xE067 => To::BrowserRefresh,
        0xE068 => To::BrowserStop,
        0xE069 => To::BrowserForward,
        0xE06A => To::BrowserBack,
        0xE06B => To::LaunchApp1,
        0xE06C => To::LaunchMail,
        0xE06D => To::MediaSelect,
        0xE0F1 => To::Lang2,
        0xE0F2 => To::Lang1,
        _ => return None,
    })
}

/// The named key a virtual key stands for, among those a scene knows. A key that only prints is not named.
/// `graph` says the layout's right Alt selects a third level, which is what that key is then.
pub(super) fn named(vkey: u16, scan: u16, graph: bool) -> Option<NamedKey> {
    use NamedKey as To;
    Some(match vkey {
        0x03 => To::Cancel,
        0x08 => To::Backspace,
        0x09 => To::Tab,
        0x0C => To::Clear,
        0x0D => To::Enter,
        0x10 | 0xA0 | 0xA1 => To::Shift,
        0x11 | 0xA2 | 0xA3 => To::Control,
        0x12 | 0xA5 if graph && scan == 0xE038 => To::AltGraph,
        0x12 | 0xA4 | 0xA5 => To::Alt,
        0x13 => To::Pause,
        0x14 => To::CapsLock,
        0x1B => To::Escape,
        0x21 => To::PageUp,
        0x22 => To::PageDown,
        0x23 => To::End,
        0x24 => To::Home,
        0x25 => To::ArrowLeft,
        0x26 => To::ArrowUp,
        0x27 => To::ArrowRight,
        0x28 => To::ArrowDown,
        0x29 => To::Select,
        0x2C => To::PrintScreen,
        0x2D => To::Insert,
        0x2E => To::Delete,
        0x2F => To::Help,
        0x5B | 0x5C => To::Meta,
        0x5D => To::ContextMenu,
        0x70..=0x87 => {
            const KEYS: [NamedKey; 24] = [
                To::F1,
                To::F2,
                To::F3,
                To::F4,
                To::F5,
                To::F6,
                To::F7,
                To::F8,
                To::F9,
                To::F10,
                To::F11,
                To::F12,
                To::F13,
                To::F14,
                To::F15,
                To::F16,
                To::F17,
                To::F18,
                To::F19,
                To::F20,
                To::F21,
                To::F22,
                To::F23,
                To::F24,
            ];
            KEYS[usize::from(vkey - 0x70)]
        }
        0x90 => To::NumLock,
        0x91 => To::ScrollLock,
        0xA6 => To::BrowserBack,
        0xA7 => To::BrowserForward,
        0xA8 => To::BrowserRefresh,
        0xA9 => To::BrowserStop,
        0xAA => To::BrowserSearch,
        0xAB => To::BrowserFavorites,
        0xAC => To::BrowserHome,
        0xAD => To::AudioVolumeMute,
        0xAE => To::AudioVolumeDown,
        0xAF => To::AudioVolumeUp,
        0xB0 => To::MediaTrackNext,
        0xB1 => To::MediaTrackPrevious,
        0xB2 => To::MediaStop,
        0xB3 => To::MediaPlayPause,
        0xF7 => To::CrSel,
        0xF8 => To::ExSel,
        0xF9 => To::EraseEof,
        0xFA => To::Play,
        _ => return None,
    })
}

/// Whether text is something a person reads, rather than a control character.
pub(super) fn printable(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control)
}

/// The modifiers a scene is told of. On a layout whose right Alt selects a third level, the system reports that
/// key as Control and Alt together: neither is held then, unless its other key is.
pub(super) fn modifiers(held: Held, graph: bool) -> Modifiers {
    let graph = graph && held.right_alt;
    let mut mods = Modifiers::default();
    for (down, flag) in [
        (held.shift, Modifiers::SHIFT),
        (
            held.right_control || (held.left_control && !graph),
            Modifiers::CONTROL,
        ),
        (held.left_alt || (held.right_alt && !graph), Modifiers::ALT),
        (held.meta, Modifiers::META),
    ] {
        if down {
            mods = mods | flag;
        }
    }
    mods
}

/// What a key message means. `ask` is the layout: what a key prints with Shift, Caps Lock and the third level as
/// given, and nothing else held.
pub(super) fn key(
    vkey: u16,
    scan: u16,
    typed: String,
    dead: Option<char>,
    held: Held,
    graph: bool,
    ask: impl Fn(bool, bool, bool) -> Printed,
) -> Stroke {
    let third = graph && held.right_alt;
    let mods = modifiers(held, graph);
    let plain = !mods.control() && !mods.alt();
    // Text sent as if it were typed has no key. Its release says nothing, and the host is not told of it.
    if vkey == PACKET {
        return Stroke {
            key: if printable(&typed) {
                Value::Character(typed.clone())
            } else {
                Value::Unidentified
            },
            text: (!typed.is_empty()).then_some(typed),
            code: None,
        };
    }
    let code = physical(scan);
    let name = named(vkey, scan, graph);
    let printed = || match ask(held.shift, held.caps, third) {
        Printed::Text(text) if printable(&text) => Value::Character(text),
        Printed::Dead(accent) => Value::Dead(accent),
        _ => Value::Unidentified,
    };
    let key = match (name, dead) {
        (Some(name), _) => Value::Named(name),
        (None, Some(accent)) => Value::Dead(Some(accent).filter(|accent| !accent.is_control())),
        // What was typed is the key, when nothing but the layout shaped it.
        (None, None) if plain && printable(&typed) => Value::Character(typed.clone()),
        (None, None) => printed(),
    };
    // With Control held the system types a control character in place of the letter. The text is the letter, as
    // it is on every other system: a shortcut reads it, and the host types none of it while Control is held.
    let text = if typed.is_empty() {
        None
    } else if name.is_none() && !printable(&typed) {
        match &key {
            Value::Character(text) => Some(text.clone()),
            _ => None,
        }
    } else {
        Some(typed)
    };
    Stroke { key, text, code }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nothing(_: bool, _: bool, _: bool) -> Printed {
        Printed::Nothing
    }

    #[test]
    fn a_scan_code_names_the_key_at_its_place_whatever_the_layout() {
        assert_eq!(physical(0x01), Some(KeyCode::Escape));
        assert_eq!(physical(0x10), Some(KeyCode::KeyQ));
        assert_eq!(physical(0x1E), Some(KeyCode::KeyA));
        assert_eq!(physical(0x2C), Some(KeyCode::KeyZ));
        assert_eq!(physical(0x39), Some(KeyCode::Space));
        assert_eq!(physical(0x44), Some(KeyCode::F10));
        assert_eq!(physical(0x53), Some(KeyCode::NumpadDecimal));
        assert_eq!(physical(0x58), Some(KeyCode::F12));
        assert_eq!(physical(0x6E), Some(KeyCode::F23));
        // The same code is two keys, told apart by the extended mark.
        assert_eq!(physical(0x1C), Some(KeyCode::Enter));
        assert_eq!(physical(0xE01C), Some(KeyCode::NumpadEnter));
        assert_eq!(physical(0x45), Some(KeyCode::Pause));
        assert_eq!(physical(0xE045), Some(KeyCode::NumLock));
        assert_eq!(physical(0x47), Some(KeyCode::Numpad7));
        assert_eq!(physical(0xE047), Some(KeyCode::Home));
        assert_eq!(physical(0x55), None);
        assert_eq!(physical(0xE0FF), None);
    }

    #[test]
    fn a_letter_is_what_the_layout_typed() {
        let held = Held {
            shift: true,
            ..Held::default()
        };
        let stroke = key(0x41, 0x1E, "A".into(), None, held, false, nothing);
        assert_eq!(stroke.key, Value::Character("A".into()));
        assert_eq!(stroke.text.as_deref(), Some("A"));
        assert_eq!(stroke.code, Some(KeyCode::KeyA));
    }

    #[test]
    fn control_leaves_the_letter_a_letter() {
        let held = Held {
            left_control: true,
            ..Held::default()
        };
        // The system types the control character; the layout, asked without Control, prints the letter.
        let stroke = key(0x41, 0x1E, "\u{1}".into(), None, held, false, |_, _, _| {
            Printed::Text("a".into())
        });
        assert_eq!(stroke.key, Value::Character("a".into()));
        assert_eq!(stroke.text.as_deref(), Some("a"));
        assert_eq!(modifiers(held, false), Modifiers::CONTROL);
    }

    #[test]
    fn a_named_key_keeps_its_name_and_the_text_the_system_typed() {
        let stroke = key(
            0x0D,
            0x1C,
            "\r".into(),
            None,
            Held::default(),
            false,
            nothing,
        );
        assert_eq!(stroke.key, Value::Named(NamedKey::Enter));
        assert_eq!(stroke.text.as_deref(), Some("\r"));
        let stroke = stroke_up(0x25, 0xE04B);
        assert_eq!(stroke.key, Value::Named(NamedKey::ArrowLeft));
        assert_eq!(stroke.text, None);
        assert_eq!(stroke.code, Some(KeyCode::ArrowLeft));
    }

    fn stroke_up(vkey: u16, scan: u16) -> Stroke {
        key(
            vkey,
            scan,
            String::new(),
            None,
            Held::default(),
            false,
            nothing,
        )
    }

    #[test]
    fn the_third_level_is_neither_control_nor_alt() {
        // What the system reports for the right Alt of a layout that has a third level.
        let held = Held {
            left_control: true,
            right_alt: true,
            ..Held::default()
        };
        assert_eq!(modifiers(held, true), Modifiers::default());
        assert_eq!(modifiers(held, false), Modifiers::CONTROL | Modifiers::ALT);
        let stroke = key(0x45, 0x12, "€".into(), None, held, true, nothing);
        assert_eq!(stroke.key, Value::Character("€".into()));
        assert_eq!(stroke.text.as_deref(), Some("€"));
        // The key itself says what it is on such a layout, and only there.
        assert_eq!(named(0x12, 0xE038, true), Some(NamedKey::AltGraph));
        assert_eq!(named(0x12, 0xE038, false), Some(NamedKey::Alt));
        assert_eq!(named(0x12, 0x38, true), Some(NamedKey::Alt));
        // The Control of the other hand is still Control.
        let both = Held {
            right_control: true,
            ..held
        };
        assert_eq!(modifiers(both, true), Modifiers::CONTROL);
    }

    #[test]
    fn a_key_that_begins_a_sequence_types_nothing_and_names_its_accent() {
        let stroke = key(
            0xDE,
            0x28,
            String::new(),
            Some('´'),
            Held::default(),
            false,
            nothing,
        );
        assert_eq!(stroke.key, Value::Dead(Some('´')));
        assert_eq!(stroke.text, None);
        // The key after it types what the two compose.
        let stroke = key(
            0x45,
            0x12,
            "é".into(),
            None,
            Held::default(),
            false,
            nothing,
        );
        assert_eq!(stroke.key, Value::Character("é".into()));
        assert_eq!(stroke.text.as_deref(), Some("é"));
    }

    #[test]
    fn a_key_held_with_alt_is_what_the_layout_prints_without_it() {
        let held = Held {
            left_alt: true,
            ..Held::default()
        };
        // Nothing typed: the layout is asked, and says the key begins a sequence.
        let dead = key(0xDE, 0x28, String::new(), None, held, false, |_, _, _| {
            Printed::Dead(Some('^'))
        });
        assert_eq!(dead.key, Value::Dead(Some('^')));
        assert_eq!(dead.text, None);
        // The letter the system typed with Alt is still text; the host types none of it while Alt is held.
        let letter = key(0x41, 0x1E, "a".into(), None, held, false, |shift, _, _| {
            Printed::Text(if shift { "A" } else { "a" }.into())
        });
        assert_eq!(letter.key, Value::Character("a".into()));
        assert_eq!(letter.text.as_deref(), Some("a"));
        assert_eq!(modifiers(held, false), Modifiers::ALT);
    }

    #[test]
    fn text_sent_as_if_typed_has_no_key() {
        let stroke = key(
            PACKET,
            0,
            "😀".into(),
            None,
            Held::default(),
            false,
            nothing,
        );
        assert_eq!(stroke.key, Value::Character("😀".into()));
        assert_eq!(stroke.text.as_deref(), Some("😀"));
        assert_eq!(stroke.code, None);
    }
}
