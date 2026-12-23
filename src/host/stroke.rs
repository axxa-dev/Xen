//! A key as a windowing system reports it, kept until the host is told (D-0041).

use crate::{KeyCode, KeyValue, Keystroke, NamedKey};

/// What one change of a key means, owned until the host is told.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stroke {
    pub(super) key: Value,
    pub(super) text: Option<String>,
    pub(super) code: Option<KeyCode>,
}

/// The logical value of a key.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Value {
    Named(NamedKey),
    Character(String),
    #[cfg_attr(
        target_os = "macos",
        allow(
            dead_code,
            reason = "on macOS a key that begins a sequence is a composition"
        )
    )]
    Dead(Option<char>),
    Unidentified,
}

impl Stroke {
    /// The stroke as the host takes it, without the modifiers held: the host knows those.
    pub(super) fn keystroke(&self, repeat: bool) -> Keystroke<'_> {
        let key = match &self.key {
            Value::Named(named) => KeyValue::Named(*named),
            Value::Character(text) => KeyValue::Character(text),
            Value::Dead(accent) => KeyValue::Dead(*accent),
            Value::Unidentified => KeyValue::Unidentified,
        };
        let mut stroke = Keystroke::new(key).repeat(repeat);
        stroke.text = self.text.as_deref();
        stroke.code = self.code;
        stroke
    }
}
