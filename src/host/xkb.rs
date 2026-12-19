//! A keyboard that follows the XKB model, as a Linux host hears of it (D-0041).
//!
//! The windowing system supplies a keymap and the state of the modifiers. This turns a key into what the layout
//! makes of it: the logical value, the text, the physical position. A sequence that composes one character (a dead
//! key, the Compose key) is followed here, from the table of the person's locale.

pub(super) use super::stroke::Stroke;
use super::stroke::Value;
use crate::{KeyCode, Modifiers, NamedKey};
use kbvm::{
    Components, GroupIndex, Keycode, Keysym, ModifierMask,
    lookup::LookupTable,
    syms,
    xkb::{
        Context,
        compose::{ComposeTable, FeedResult, State},
        diagnostic::WriteToLog,
    },
};

/// How a key changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    /// It went down.
    Press,
    /// It is still down and the system counts it again.
    Repeat,
    /// It came up.
    Release,
}

/// Where a sequence of keys that composes one character stands after a press.
enum Step {
    Composing,
    Composed(Option<String>),
    Cancelled,
}

struct Compose {
    table: ComposeTable,
    state: State,
}
impl Compose {
    fn new(table: ComposeTable) -> Self {
        Self {
            state: table.create_state(),
            table,
        }
    }
}

/// The layout and the modifiers of one keyboard.
///
/// Reading a layout from text and reading the table of sequences take milliseconds, and nothing needs either
/// before a key is pressed. Both are put off: a host reads them when it has nothing to do ([`Self::warm`]), and
/// a key that arrives before then reads them itself.
pub(super) struct Keyboard {
    context: Context,
    /// The layout as the system last described it in text, until it is read.
    described: Option<Vec<u8>>,
    table: Option<LookupTable>,
    state: Components,
    /// `None` until the table of the person's locale has been looked for; then the table, if there is one.
    compose: Option<Option<Compose>>,
}

impl Keyboard {
    /// A keyboard without a layout yet, composing by the table of the person's locale.
    pub(super) fn new() -> Self {
        Self {
            context: Context::default(),
            described: None,
            table: None,
            state: Components::default(),
            compose: None,
        }
    }

    /// A keyboard that composes by `table` instead of looking for the one of the person's locale.
    #[cfg(test)]
    fn with(context: Context, table: Option<ComposeTable>) -> Self {
        Self {
            context,
            compose: Some(table.map(Compose::new)),
            ..Self::new()
        }
    }

    /// Takes the layout the system describes, in the text format of XKB. One that turns out unreadable leaves
    /// no layout: keys still arrive, by position alone.
    pub(super) fn keymap(&mut self, text: Vec<u8>) {
        self.table = None;
        self.described = Some(text);
    }

    /// Takes a layout the system holds in its own form, already read.
    pub(super) fn layout(&mut self, keymap: &kbvm::xkb::Keymap) {
        self.described = None;
        self.table = Some(keymap.to_builder().build_lookup_table());
    }

    /// Forgets the layout: the system has none for this keyboard.
    pub(super) fn clear(&mut self) {
        self.described = None;
        self.table = None;
    }

    /// Whether [`Self::warm`] has anything left to read.
    pub(super) fn cold(&self) -> bool {
        self.described.is_some() || self.compose.is_none()
    }

    /// Reads what was put off: the layout last described in text, and once the table of sequences.
    pub(super) fn warm(&mut self) {
        if let Some(text) = self.described.take() {
            let end = text
                .iter()
                .rposition(|byte| *byte != 0)
                .map_or(0, |i| i + 1);
            self.table = match self
                .context
                .keymap_from_bytes(WriteToLog, None, &text[..end])
            {
                Ok(keymap) => Some(keymap.to_builder().build_lookup_table()),
                Err(error) => {
                    log::warn!("keymap refused: {}", error.with_code());
                    None
                }
            };
        }
        if self.compose.is_none() {
            let table = self.context.compose_table_builder().build(WriteToLog);
            self.compose = Some(table.map(Compose::new));
        }
    }

    /// Takes the modifiers and the layout group the system reports, and says which modifiers are held.
    pub(super) fn modifiers(
        &mut self,
        pressed: u32,
        latched: u32,
        locked: u32,
        group: u32,
    ) -> Modifiers {
        self.state.mods_pressed = ModifierMask(pressed);
        self.state.mods_latched = ModifierMask(latched);
        self.state.mods_locked = ModifierMask(locked);
        self.state.group_locked = GroupIndex(group);
        self.state.update_effective();
        self.held()
    }

    /// The modifiers held, by the names the host uses.
    pub(super) fn held(&self) -> Modifiers {
        let mut mods = Modifiers::default();
        for (mask, flag) in [
            (ModifierMask::SHIFT, Modifiers::SHIFT),
            (ModifierMask::CONTROL, Modifiers::CONTROL),
            (ModifierMask::ALT, Modifiers::ALT),
            (ModifierMask::SUPER, Modifiers::META),
        ] {
            if self.state.mods.contains(mask) {
                mods = mods | flag;
            }
        }
        mods
    }

    /// Whether the layout wants `key` counted again while it is held. `key` is the kernel's number for it.
    pub(super) fn repeats(&mut self, key: u32) -> bool {
        self.warm();
        self.table
            .as_ref()
            .is_some_and(|table| table.repeats(Keycode::from_evdev(key)))
    }

    /// The one symbol `key` prints now, with Caps Lock applied and Control left alone: a shortcut reads the
    /// letter the layout prints, and the text is that letter rather than a control character. `None` without
    /// a layout.
    fn printed(&self, key: u32) -> Option<Keysym> {
        let mut symbols = self
            .table
            .as_ref()?
            .lookup(self.state.group, self.state.mods, Keycode::from_evdev(key))
            .with_ctrl_transform(false)
            .with_ctrl_fallback(false)
            .into_iter();
        Some(match (symbols.next(), symbols.next()) {
            (Some(only), None) => only.keysym(),
            _ => Keysym(0),
        })
    }

    /// The number of the symbol `key` prints now, as an input method is told of a key; 0 for none.
    pub(super) fn symbol(&mut self, key: u32) -> u32 {
        self.warm();
        self.printed(key).map_or(0, |keysym| keysym.0)
    }

    /// What `key`, the kernel's number for it, means now. Only a first press moves a composing sequence.
    pub(super) fn key(&mut self, key: u32, change: Change) -> Stroke {
        self.warm();
        let code = physical(key);
        let Some(keysym) = self.printed(key) else {
            return Stroke {
                key: Value::Unidentified,
                text: None,
                code,
            };
        };
        let step = match self.compose.as_mut().and_then(Option::as_mut) {
            Some(compose) if change == Change::Press => compose
                .table
                .feed(&mut compose.state, keysym)
                .map(|result| match result {
                    FeedResult::Pending => Step::Composing,
                    FeedResult::Aborted => Step::Cancelled,
                    FeedResult::Composed { string, keysym } => Step::Composed(
                        string
                            .map(str::to_owned)
                            .or_else(|| keysym.and_then(Keysym::char).map(String::from)),
                    ),
                }),
            _ => None,
        };
        let plain = || keysym.char().map(String::from);
        let text = match &step {
            Some(Step::Composed(text)) => text.clone(),
            Some(Step::Composing | Step::Cancelled) => None,
            None => plain(),
        };
        let key = match (named(keysym), step) {
            (Some(named), _) => Value::Named(named),
            (None, Some(Step::Composing)) => self.dead(keysym),
            (None, Some(Step::Composed(text))) => {
                text.map_or(Value::Unidentified, Value::Character)
            }
            (None, Some(Step::Cancelled)) => Value::Unidentified,
            (None, None) => plain().map_or(Value::Unidentified, Value::Character),
        };
        Stroke { key, text, code }
    }

    /// The accent of a key that began a sequence: what pressing it twice composes, which is how a table spells
    /// the accent on its own.
    fn dead(&self, keysym: Keysym) -> Value {
        let Some(compose) = self.compose.as_ref().and_then(Option::as_ref) else {
            return Value::Unidentified;
        };
        let mut twice = compose.table.create_state();
        compose.table.feed(&mut twice, keysym);
        match compose.table.feed(&mut twice, keysym) {
            Some(FeedResult::Composed { string, keysym }) => Value::Dead(
                string
                    .and_then(|text| text.chars().next())
                    .or_else(|| keysym.and_then(Keysym::char)),
            ),
            Some(_) => Value::Dead(None),
            None => Value::Unidentified,
        }
    }
}

/// The named key a symbol stands for, among those a scene knows. A symbol that only prints is not named.
fn named(keysym: Keysym) -> Option<NamedKey> {
    use NamedKey as To;
    Some(match keysym {
        syms::BackSpace => To::Backspace,
        syms::Tab | syms::KP_Tab | syms::ISO_Left_Tab => To::Tab,
        syms::Clear => To::Clear,
        syms::Return | syms::KP_Enter | syms::ISO_Enter | syms::_3270_Enter => To::Enter,
        syms::Pause | syms::Break => To::Pause,
        syms::Scroll_Lock => To::ScrollLock,
        syms::Sys_Req | syms::Print | syms::_3270_PrintScreen => To::PrintScreen,
        syms::Escape => To::Escape,
        syms::Delete | syms::KP_Delete => To::Delete,
        syms::Home | syms::KP_Home => To::Home,
        syms::Left | syms::KP_Left => To::ArrowLeft,
        syms::Up | syms::KP_Up => To::ArrowUp,
        syms::Right | syms::KP_Right => To::ArrowRight,
        syms::Down | syms::KP_Down => To::ArrowDown,
        syms::Page_Up | syms::KP_Page_Up => To::PageUp,
        syms::Page_Down | syms::KP_Page_Down => To::PageDown,
        syms::End | syms::KP_End => To::End,
        syms::Select => To::Select,
        syms::Insert | syms::KP_Insert => To::Insert,
        syms::Undo => To::Undo,
        syms::Redo => To::Redo,
        syms::Menu => To::ContextMenu,
        syms::Find => To::Find,
        syms::Cancel => To::Cancel,
        syms::Help => To::Help,
        syms::Num_Lock => To::NumLock,
        syms::Shift_L | syms::Shift_R => To::Shift,
        syms::Control_L | syms::Control_R => To::Control,
        syms::Caps_Lock => To::CapsLock,
        syms::Alt_L | syms::Alt_R => To::Alt,
        syms::Hyper_L | syms::Hyper_R => To::Hyper,
        // The key with the system's mark is the one a scene calls Meta.
        syms::Super_L | syms::Super_R => To::Meta,
        syms::ISO_Level3_Shift | syms::ISO_Level3_Latch | syms::ISO_Level3_Lock => To::AltGraph,
        syms::_3270_EraseEOF => To::EraseEof,
        syms::_3270_Play => To::Play,
        syms::_3270_ExSelect => To::ExSel,
        syms::_3270_CursorSelect => To::CrSel,
        syms::XF86AudioLowerVolume | syms::SunAudioLowerVolume => To::AudioVolumeDown,
        syms::XF86AudioRaiseVolume | syms::SunAudioRaiseVolume => To::AudioVolumeUp,
        syms::XF86AudioMute | syms::SunAudioMute => To::AudioVolumeMute,
        syms::XF86AudioPlay => To::MediaPlay,
        syms::XF86AudioPause => To::MediaPause,
        syms::XF86AudioStop => To::MediaStop,
        syms::XF86AudioPrev => To::MediaTrackPrevious,
        syms::XF86AudioNext => To::MediaTrackNext,
        syms::XF86AudioRecord => To::MediaRecord,
        syms::XF86AudioRewind => To::MediaRewind,
        syms::XF86AudioForward => To::MediaFastForward,
        syms::XF86HomePage => To::BrowserHome,
        syms::XF86Search => To::BrowserSearch,
        syms::XF86Back => To::BrowserBack,
        syms::XF86Forward => To::BrowserForward,
        syms::XF86Refresh | syms::XF86Reload => To::BrowserRefresh,
        syms::XF86Favorites | syms::XF86MySites => To::BrowserFavorites,
        syms::XF86Eject => To::Eject,
        syms::XF86Copy | syms::SunCopy => To::Copy,
        syms::XF86Cut | syms::SunCut => To::Cut,
        syms::XF86Paste | syms::SunPaste => To::Paste,
        Keysym(function) if (syms::F1.0..=syms::F35.0).contains(&function) => {
            use To::*;
            [
                F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18,
                F19, F20, F21, F22, F23, F24, F25, F26, F27, F28, F29, F30, F31, F32, F33, F34,
                F35,
            ][(function - syms::F1.0) as usize]
        }
        Keysym(function) if (syms::KP_F1.0..=syms::KP_F4.0).contains(&function) => {
            [To::F1, To::F2, To::F3, To::F4][(function - syms::KP_F1.0) as usize]
        }
        _ => return None,
    })
}

/// The position of a key on the keyboard, from the kernel's number for it: the correspondence the UI Events
/// specification gives for Linux.
fn physical(key: u32) -> Option<KeyCode> {
    use KeyCode::*;
    Some(match key {
        1 => Escape,
        2..=11 => [
            Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Digit0,
        ][key as usize - 2],
        12 => Minus,
        13 => Equal,
        14 => Backspace,
        15 => Tab,
        16..=25 => [KeyQ, KeyW, KeyE, KeyR, KeyT, KeyY, KeyU, KeyI, KeyO, KeyP][key as usize - 16],
        26 => BracketLeft,
        27 => BracketRight,
        28 => Enter,
        29 => ControlLeft,
        30..=38 => [KeyA, KeyS, KeyD, KeyF, KeyG, KeyH, KeyJ, KeyK, KeyL][key as usize - 30],
        39 => Semicolon,
        40 => Quote,
        41 => Backquote,
        42 => ShiftLeft,
        43 => Backslash,
        44..=50 => [KeyZ, KeyX, KeyC, KeyV, KeyB, KeyN, KeyM][key as usize - 44],
        51 => Comma,
        52 => Period,
        53 => Slash,
        54 => ShiftRight,
        55 => NumpadMultiply,
        56 => AltLeft,
        57 => Space,
        58 => CapsLock,
        59..=68 => [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10][key as usize - 59],
        69 => NumLock,
        70 => ScrollLock,
        71 => Numpad7,
        72 => Numpad8,
        73 => Numpad9,
        74 => NumpadSubtract,
        75 => Numpad4,
        76 => Numpad5,
        77 => Numpad6,
        78 => NumpadAdd,
        79 => Numpad1,
        80 => Numpad2,
        81 => Numpad3,
        82 => Numpad0,
        83 => NumpadDecimal,
        85 => Lang5,
        86 => IntlBackslash,
        87 => F11,
        88 => F12,
        89 => IntlRo,
        90 => Lang3,
        91 => Lang4,
        92 => Convert,
        93 => KanaMode,
        94 => NonConvert,
        96 => NumpadEnter,
        97 => ControlRight,
        98 => NumpadDivide,
        99 => PrintScreen,
        100 => AltRight,
        102 => Home,
        103 => ArrowUp,
        104 => PageUp,
        105 => ArrowLeft,
        106 => ArrowRight,
        107 => End,
        108 => ArrowDown,
        109 => PageDown,
        110 => Insert,
        111 => Delete,
        113 => AudioVolumeMute,
        114 => AudioVolumeDown,
        115 => AudioVolumeUp,
        116 => Power,
        117 => NumpadEqual,
        119 => Pause,
        121 => NumpadComma,
        122 => Lang1,
        123 => Lang2,
        124 => IntlYen,
        125 => MetaLeft,
        126 => MetaRight,
        127 => ContextMenu,
        128 => BrowserStop,
        129 => Again,
        130 => Props,
        131 => Undo,
        132 => Select,
        133 => Copy,
        134 => Open,
        135 => Paste,
        136 => Find,
        137 => Cut,
        138 => Help,
        140 => LaunchApp2,
        142 => Sleep,
        143 => WakeUp,
        144 => LaunchApp1,
        155 => LaunchMail,
        156 => BrowserFavorites,
        158 => BrowserBack,
        159 => BrowserForward,
        161 => Eject,
        163 => MediaTrackNext,
        164 => MediaPlayPause,
        165 => MediaTrackPrevious,
        166 => MediaStop,
        171 => MediaSelect,
        172 => BrowserHome,
        173 => BrowserRefresh,
        179 => NumpadParenLeft,
        180 => NumpadParenRight,
        183..=194 => {
            [F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24][key as usize - 183]
        }
        217 => BrowserSearch,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A layout small enough to read: the keys the tests press, under the numbers the kernel gives them plus the
    /// eight XKB adds.
    const LAYOUT: &str = r#"
xkb_keymap {
    xkb_keycodes {
        minimum = 8;
        maximum = 255;
        <ESC> = 9; <AE01> = 10; <AD03> = 26; <AD11> = 34; <RTRN> = 36; <LCTL> = 37; <AC01> = 38;
        <LFSH> = 50; <LALT> = 64; <SPCE> = 65; <CAPS> = 66; <UP> = 111; <LWIN> = 133;
    };
    xkb_types {
        type "ONE_LEVEL" { modifiers = none; level_name[Level1] = "Any"; };
        type "TWO_LEVEL" {
            modifiers = Shift;
            map[Shift] = Level2;
            level_name[Level1] = "Base"; level_name[Level2] = "Shift";
        };
        type "ALPHABETIC" {
            modifiers = Shift + Lock;
            map[Shift] = Level2;
            map[Lock] = Level2;
            level_name[Level1] = "Base"; level_name[Level2] = "Caps";
        };
    };
    xkb_compatibility {
        interpret Any + AnyOf(all) { action = SetMods(modifiers = modMapMods, clearLocks); };
    };
    xkb_symbols {
        key <ESC>  { type = "ONE_LEVEL", [ Escape ] };
        key <AE01> { type = "TWO_LEVEL", [ 1, exclam ] };
        key <AD03> { type = "ALPHABETIC", [ e, E ] };
        key <AD11> { type = "TWO_LEVEL", [ dead_acute, dead_diaeresis ] };
        key <RTRN> { type = "ONE_LEVEL", [ Return ] };
        key <LCTL> { type = "ONE_LEVEL", [ Control_L ] };
        key <AC01> { type = "ALPHABETIC", [ a, A ] };
        key <LFSH> { type = "ONE_LEVEL", [ Shift_L ] };
        key <LALT> { type = "ONE_LEVEL", [ Alt_L ] };
        key <SPCE> { type = "ONE_LEVEL", [ space ] };
        key <CAPS> { type = "ONE_LEVEL", [ Caps_Lock ] };
        key <UP>   { type = "ONE_LEVEL", [ Up ] };
        key <LWIN> { type = "ONE_LEVEL", [ Super_L ] };
        modifier_map Shift { <LFSH> };
        modifier_map Lock { <CAPS> };
        modifier_map Control { <LCTL> };
        modifier_map Mod1 { <LALT> };
        modifier_map Mod4 { <LWIN> };
    };
};
"#;
    const SEQUENCES: &str =
        "<dead_acute> <e> : \"é\" eacute\n<dead_acute> <dead_acute> : \"´\" acute\n";

    const A: u32 = 30;
    const E: u32 = 18;
    const ONE: u32 = 2;
    const ACCENT: u32 = 26;
    const ENTER: u32 = 28;

    fn keyboard() -> Keyboard {
        let context = Context::default();
        let mut sequences = context.compose_table_builder();
        sequences.buffer(SEQUENCES);
        let table = sequences.build(WriteToLog).expect("the sequences are read");
        let mut keyboard = Keyboard::with(context, Some(table));
        // The compositor ends the text with a zero byte.
        keyboard.keymap(format!("{LAYOUT}\0").into_bytes());
        assert!(
            keyboard.cold(),
            "a layout is not read before anything needs it"
        );
        keyboard.warm();
        assert!(keyboard.table.is_some(), "the layout is read");
        assert!(!keyboard.cold());
        keyboard
    }

    /// What the host would be told, in a form two strokes can be compared by.
    fn told(stroke: &Stroke) -> (String, Option<String>, Option<KeyCode>) {
        let told = stroke.keystroke(false);
        (
            format!("{:?}", told.key),
            told.text.map(str::to_owned),
            told.code,
        )
    }

    #[test]
    fn a_key_is_the_letter_the_layout_prints_at_the_position_the_kernel_names() {
        let mut keyboard = keyboard();
        assert_eq!(
            told(&keyboard.key(A, Change::Press)),
            (
                "Character(\"a\")".into(),
                Some("a".into()),
                Some(KeyCode::KeyA)
            )
        );
        // A release says the same key, and so does a repeat.
        assert_eq!(
            keyboard.key(A, Change::Release),
            keyboard.key(A, Change::Repeat)
        );
        assert_eq!(
            told(&keyboard.key(ENTER, Change::Press)),
            (
                "Named(Enter)".into(),
                Some("\r".into()),
                Some(KeyCode::Enter)
            )
        );
    }

    #[test]
    fn shift_and_caps_lock_raise_a_letter_and_control_leaves_it_a_letter() {
        let mut keyboard = keyboard();
        assert_eq!(keyboard.modifiers(1, 0, 0, 0), Modifiers::SHIFT);
        assert_eq!(told(&keyboard.key(A, Change::Press)).0, "Character(\"A\")");
        assert_eq!(
            told(&keyboard.key(ONE, Change::Press)).0,
            "Character(\"!\")"
        );
        // Caps Lock is locked, not held: no modifier a scene knows, and digits stay digits.
        assert_eq!(keyboard.modifiers(0, 0, 2, 0), Modifiers::default());
        assert_eq!(told(&keyboard.key(A, Change::Press)).0, "Character(\"A\")");
        assert_eq!(
            told(&keyboard.key(ONE, Change::Press)).0,
            "Character(\"1\")"
        );
        assert_eq!(
            keyboard.modifiers(4 | 8 | 64, 0, 0, 0),
            Modifiers::CONTROL | Modifiers::ALT | Modifiers::META
        );
        assert_eq!(
            told(&keyboard.key(A, Change::Press)),
            (
                "Character(\"a\")".into(),
                Some("a".into()),
                Some(KeyCode::KeyA)
            )
        );
    }

    #[test]
    fn a_dead_key_waits_for_the_letter_it_accents() {
        let mut keyboard = keyboard();
        let accent = keyboard.key(ACCENT, Change::Press);
        assert_eq!(
            told(&accent),
            ("Dead(Some('´'))".into(), None, Some(KeyCode::BracketLeft))
        );
        // Its release is no part of the sequence.
        keyboard.key(ACCENT, Change::Release);
        assert_eq!(
            told(&keyboard.key(E, Change::Press)),
            (
                "Character(\"é\")".into(),
                Some("é".into()),
                Some(KeyCode::KeyE)
            )
        );
        // The sequence is over: the next letter is itself.
        assert_eq!(
            told(&keyboard.key(E, Change::Press)).1.as_deref(),
            Some("e")
        );
        // A letter the accent does not take ends the sequence and prints nothing.
        keyboard.key(ACCENT, Change::Press);
        assert_eq!(
            told(&keyboard.key(A, Change::Press)),
            ("Unidentified".into(), None, Some(KeyCode::KeyA))
        );
        assert_eq!(
            told(&keyboard.key(A, Change::Press)).1.as_deref(),
            Some("a")
        );
    }

    #[test]
    fn a_keyboard_without_a_layout_still_names_positions() {
        let mut keyboard = keyboard();
        keyboard.keymap(b"not a keymap".to_vec());
        assert_eq!(
            told(&keyboard.key(A, Change::Press)),
            ("Unidentified".into(), None, Some(KeyCode::KeyA))
        );
        assert!(!keyboard.repeats(A));
    }

    #[test]
    fn letters_repeat_and_modifiers_do_not() {
        let mut keyboard = keyboard();
        assert!(keyboard.repeats(A));
        assert!(!keyboard.repeats(42), "Shift is held, not repeated");
    }
}
