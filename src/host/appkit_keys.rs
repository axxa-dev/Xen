//! What a key of a Mac keyboard means (D-0041).
//!
//! The system reports a key as a number that names its place, the characters it types with every modifier
//! applied, and the characters it prints with Shift alone. This turns the three into the physical key, the
//! logical value and the text a scene is told of. It asks the system nothing itself, so it is tested on every
//! platform.

use super::stroke::{Stroke, Value};
use crate::{KeyCode, Modifiers, NamedKey};

/// The keys that change what the others mean, as held when a key changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Held {
    pub(super) shift: bool,
    pub(super) control: bool,
    pub(super) option: bool,
    pub(super) command: bool,
    /// Whether Caps Lock is on.
    pub(super) caps: bool,
}

/// The physical key the system's number names. The numbers are those of an ANSI keyboard, whatever the layout
/// prints on the keys.
pub(super) fn physical(code: u16) -> Option<KeyCode> {
    use KeyCode as To;
    const KEYS: [Option<KeyCode>; 0x7F] = [
        Some(To::KeyA),
        Some(To::KeyS),
        Some(To::KeyD),
        Some(To::KeyF),
        Some(To::KeyH),
        Some(To::KeyG),
        Some(To::KeyZ),
        Some(To::KeyX),
        Some(To::KeyC),
        Some(To::KeyV),
        Some(To::IntlBackslash),
        Some(To::KeyB),
        Some(To::KeyQ),
        Some(To::KeyW),
        Some(To::KeyE),
        Some(To::KeyR),
        // 0x10
        Some(To::KeyY),
        Some(To::KeyT),
        Some(To::Digit1),
        Some(To::Digit2),
        Some(To::Digit3),
        Some(To::Digit4),
        Some(To::Digit6),
        Some(To::Digit5),
        Some(To::Equal),
        Some(To::Digit9),
        Some(To::Digit7),
        Some(To::Minus),
        Some(To::Digit8),
        Some(To::Digit0),
        Some(To::BracketRight),
        Some(To::KeyO),
        // 0x20
        Some(To::KeyU),
        Some(To::BracketLeft),
        Some(To::KeyI),
        Some(To::KeyP),
        Some(To::Enter),
        Some(To::KeyL),
        Some(To::KeyJ),
        Some(To::Quote),
        Some(To::KeyK),
        Some(To::Semicolon),
        Some(To::Backslash),
        Some(To::Comma),
        Some(To::Slash),
        Some(To::KeyN),
        Some(To::KeyM),
        Some(To::Period),
        // 0x30
        Some(To::Tab),
        Some(To::Space),
        Some(To::Backquote),
        Some(To::Backspace),
        None,
        Some(To::Escape),
        Some(To::MetaRight),
        Some(To::MetaLeft),
        Some(To::ShiftLeft),
        Some(To::CapsLock),
        Some(To::AltLeft),
        Some(To::ControlLeft),
        Some(To::ShiftRight),
        Some(To::AltRight),
        Some(To::ControlRight),
        Some(To::Fn),
        // 0x40
        Some(To::F17),
        Some(To::NumpadDecimal),
        None,
        Some(To::NumpadMultiply),
        None,
        Some(To::NumpadAdd),
        None,
        Some(To::NumLock),
        Some(To::AudioVolumeUp),
        Some(To::AudioVolumeDown),
        Some(To::AudioVolumeMute),
        Some(To::NumpadDivide),
        Some(To::NumpadEnter),
        None,
        Some(To::NumpadSubtract),
        Some(To::F18),
        // 0x50
        Some(To::F19),
        Some(To::NumpadEqual),
        Some(To::Numpad0),
        Some(To::Numpad1),
        Some(To::Numpad2),
        Some(To::Numpad3),
        Some(To::Numpad4),
        Some(To::Numpad5),
        Some(To::Numpad6),
        Some(To::Numpad7),
        Some(To::F20),
        Some(To::Numpad8),
        Some(To::Numpad9),
        Some(To::IntlYen),
        Some(To::IntlRo),
        Some(To::NumpadComma),
        // 0x60
        Some(To::F5),
        Some(To::F6),
        Some(To::F7),
        Some(To::F3),
        Some(To::F8),
        Some(To::F9),
        Some(To::Lang2),
        Some(To::F11),
        Some(To::Lang1),
        Some(To::F13),
        Some(To::F16),
        Some(To::F14),
        None,
        Some(To::F10),
        Some(To::ContextMenu),
        Some(To::F12),
        // 0x70
        None,
        Some(To::F15),
        Some(To::Insert),
        Some(To::Home),
        Some(To::PageUp),
        Some(To::Delete),
        Some(To::F4),
        Some(To::End),
        Some(To::F2),
        Some(To::PageDown),
        Some(To::F1),
        Some(To::ArrowLeft),
        Some(To::ArrowRight),
        Some(To::ArrowDown),
        Some(To::ArrowUp),
    ];
    KEYS.get(usize::from(code)).copied().flatten()
}

/// The named key a key is, among those a scene knows. A key that only prints is not named.
pub(super) fn named(code: u16) -> Option<NamedKey> {
    use NamedKey as To;
    Some(match code {
        0x24 | 0x4C => To::Enter,
        0x30 => To::Tab,
        0x33 => To::Backspace,
        0x35 => To::Escape,
        0x36 | 0x37 => To::Meta,
        0x38 | 0x3C => To::Shift,
        0x39 => To::CapsLock,
        0x3A | 0x3D => To::Alt,
        0x3B | 0x3E => To::Control,
        0x3F => To::Fn,
        0x47 => To::Clear,
        0x48 => To::AudioVolumeUp,
        0x49 => To::AudioVolumeDown,
        0x4A => To::AudioVolumeMute,
        0x6E => To::ContextMenu,
        0x72 => To::Help,
        0x73 => To::Home,
        0x74 => To::PageUp,
        0x75 => To::Delete,
        0x77 => To::End,
        0x79 => To::PageDown,
        0x7B => To::ArrowLeft,
        0x7C => To::ArrowRight,
        0x7D => To::ArrowDown,
        0x7E => To::ArrowUp,
        0x7A => To::F1,
        0x78 => To::F2,
        0x63 => To::F3,
        0x76 => To::F4,
        0x60 => To::F5,
        0x61 => To::F6,
        0x62 => To::F7,
        0x64 => To::F8,
        0x65 => To::F9,
        0x6D => To::F10,
        0x67 => To::F11,
        0x6F => To::F12,
        0x69 => To::F13,
        0x6B => To::F14,
        0x71 => To::F15,
        0x6A => To::F16,
        0x40 => To::F17,
        0x4F => To::F18,
        0x50 => To::F19,
        0x5A => To::F20,
        _ => return None,
    })
}

/// The modifiers a scene is told of: Option is its Alt and Command its Meta.
pub(super) fn modifiers(held: Held) -> Modifiers {
    let mut mods = Modifiers::default();
    for (down, flag) in [
        (held.shift, Modifiers::SHIFT),
        (held.control, Modifiers::CONTROL),
        (held.option, Modifiers::ALT),
        (held.command, Modifiers::META),
    ] {
        if down {
            mods = mods | flag;
        }
    }
    mods
}

/// Whether one of the keys that change what the others mean is down after a change of it, given the modifiers
/// then held and the keys of its kind that were down before. Two keys share each modifier, and the system says
/// only whether either is held.
pub(super) fn modifier(code: u16, held: Held, down: &mut Vec<u16>) -> Option<bool> {
    let (either, pair) = match code {
        0x38 | 0x3C => (held.shift, [0x38, 0x3C]),
        0x3B | 0x3E => (held.control, [0x3B, 0x3E]),
        0x3A | 0x3D => (held.option, [0x3A, 0x3D]),
        0x36 | 0x37 => (held.command, [0x36, 0x37]),
        // The lock is a state rather than a key held: it goes down as it turns on and comes up as it turns off.
        0x39 => return Some(held.caps),
        _ => return None,
    };
    let was = down.contains(&code);
    down.retain(|key| !pair.contains(key) || (either && *key != code));
    let pressed = either && !was;
    if pressed {
        down.push(code);
    }
    Some(pressed)
}

/// Whether text is something a person reads: not a control character, and not one of the private characters
/// the system types for a key that has no text (an arrow, a function key).
fn readable(text: &str) -> bool {
    !text.is_empty()
        && !text
            .chars()
            .any(|c| c.is_control() || ('\u{F700}'..='\u{F8FF}').contains(&c))
}

/// What a key message means: `typed` is what the key types with every modifier applied, `plain` what it prints
/// with Shift alone.
pub(super) fn key(code: u16, typed: String, plain: String, held: Held) -> Stroke {
    let name = named(code);
    let key = match name {
        Some(name) => Value::Named(name),
        // With Control held the system types a control character in place of the letter: the key is still the
        // letter.
        None if readable(&typed) && !held.control => Value::Character(typed.clone()),
        None if readable(&plain) => Value::Character(plain.clone()),
        None => Value::Unidentified,
    };
    let text = if readable(&typed) && !held.control {
        Some(typed)
    } else if name.is_some() {
        // Enter, Tab and their like type a control character every system agrees on; an arrow types nothing.
        Some(typed).filter(|typed| {
            !typed.is_empty()
                && !typed
                    .chars()
                    .any(|c| ('\u{F700}'..='\u{F8FF}').contains(&c))
        })
    } else {
        // The letter, as on every other system: a shortcut reads it, and the host types none of it while
        // Control is held.
        Some(plain).filter(|plain| readable(plain))
    };
    Stroke {
        key,
        text,
        code: physical(code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_names_the_key_at_its_place_whatever_the_layout() {
        assert_eq!(physical(0x00), Some(KeyCode::KeyA));
        assert_eq!(physical(0x0C), Some(KeyCode::KeyQ));
        assert_eq!(physical(0x06), Some(KeyCode::KeyZ));
        assert_eq!(physical(0x17), Some(KeyCode::Digit5));
        assert_eq!(physical(0x16), Some(KeyCode::Digit6));
        assert_eq!(physical(0x24), Some(KeyCode::Enter));
        assert_eq!(physical(0x31), Some(KeyCode::Space));
        assert_eq!(physical(0x33), Some(KeyCode::Backspace));
        assert_eq!(physical(0x4C), Some(KeyCode::NumpadEnter));
        assert_eq!(physical(0x52), Some(KeyCode::Numpad0));
        assert_eq!(physical(0x5C), Some(KeyCode::Numpad9));
        assert_eq!(physical(0x7A), Some(KeyCode::F1));
        assert_eq!(physical(0x6F), Some(KeyCode::F12));
        assert_eq!(physical(0x7B), Some(KeyCode::ArrowLeft));
        assert_eq!(physical(0x7E), Some(KeyCode::ArrowUp));
        assert_eq!(physical(0x34), None);
        assert_eq!(physical(0x7F), None);
        assert_eq!(physical(0x200), None);
    }

    #[test]
    fn a_letter_is_what_the_layout_typed() {
        let held = Held {
            shift: true,
            ..Held::default()
        };
        let stroke = key(0x00, "A".into(), "A".into(), held);
        assert_eq!(stroke.key, Value::Character("A".into()));
        assert_eq!(stroke.text.as_deref(), Some("A"));
        assert_eq!(stroke.code, Some(KeyCode::KeyA));
        // Option reaches the layout's third level: the key is what that level prints.
        let held = Held {
            option: true,
            ..Held::default()
        };
        let stroke = key(0x00, "å".into(), "a".into(), held);
        assert_eq!(stroke.key, Value::Character("å".into()));
        assert_eq!(stroke.text.as_deref(), Some("å"));
        assert_eq!(modifiers(held), Modifiers::ALT);
    }

    #[test]
    fn control_and_command_leave_the_letter_a_letter() {
        let held = Held {
            control: true,
            ..Held::default()
        };
        let stroke = key(0x00, "\u{1}".into(), "a".into(), held);
        assert_eq!(stroke.key, Value::Character("a".into()));
        assert_eq!(stroke.text.as_deref(), Some("a"));
        assert_eq!(modifiers(held), Modifiers::CONTROL);
        let held = Held {
            command: true,
            ..Held::default()
        };
        let stroke = key(0x08, "c".into(), "c".into(), held);
        assert_eq!(stroke.key, Value::Character("c".into()));
        assert_eq!(stroke.code, Some(KeyCode::KeyC));
        assert_eq!(modifiers(held), Modifiers::META);
    }

    #[test]
    fn a_named_key_keeps_its_name_and_types_no_private_character() {
        let enter = key(0x24, "\r".into(), "\r".into(), Held::default());
        assert_eq!(enter.key, Value::Named(NamedKey::Enter));
        assert_eq!(enter.text.as_deref(), Some("\r"));
        let arrow = key(0x7B, "\u{F702}".into(), "\u{F702}".into(), Held::default());
        assert_eq!(arrow.key, Value::Named(NamedKey::ArrowLeft));
        assert_eq!(arrow.text, None);
        assert_eq!(arrow.code, Some(KeyCode::ArrowLeft));
        let up = key(0x7B, String::new(), "\u{F702}".into(), Held::default());
        assert_eq!(up.key, Value::Named(NamedKey::ArrowLeft));
        assert_eq!(up.text, None);
    }

    #[test]
    fn each_of_two_keys_that_share_a_modifier_goes_down_and_comes_up() {
        let mut down = Vec::new();
        let shift = Held {
            shift: true,
            ..Held::default()
        };
        assert_eq!(modifier(0x38, shift, &mut down), Some(true));
        assert_eq!(modifier(0x3C, shift, &mut down), Some(true));
        // One of the two comes up: the modifier is still held.
        assert_eq!(modifier(0x38, shift, &mut down), Some(false));
        assert_eq!(down, [0x3C]);
        assert_eq!(modifier(0x3C, Held::default(), &mut down), Some(false));
        assert!(down.is_empty());
        // The lock goes down as it turns on.
        let caps = Held {
            caps: true,
            ..Held::default()
        };
        assert_eq!(modifier(0x39, caps, &mut down), Some(true));
        assert_eq!(modifier(0x39, Held::default(), &mut down), Some(false));
        assert_eq!(modifier(0x00, Held::default(), &mut down), None);
    }
}
