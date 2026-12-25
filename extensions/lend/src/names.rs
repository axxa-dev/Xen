//! What applications and views are called, and the keys they are known by.
use std::fmt;

/// What an application is called by others, once and for all: `dev.axxa.athena`.
///
/// Small letters, digits, dots and hyphens, 3 to 64 of them, beginning and ending with a letter or a digit. It is the
/// name of a door and proves nothing: an application is known by its [`Key`].
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(String);

impl Id {
    /// The longest one.
    pub const LONGEST: usize = 64;

    /// The identity `text` is, if it can be one.
    pub fn new(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        let plain = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        let sound = (3..=Self::LONGEST).contains(&bytes.len())
            && bytes.first().is_some_and(plain)
            && bytes.last().is_some_and(plain)
            && bytes
                .iter()
                .all(|byte| plain(byte) || matches!(byte, b'.' | b'-'))
            && !text.contains("..");
        sound.then(|| Self(text.to_owned()))
    }

    /// Its text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a person calls an application: `Athena`. It is shown, and may have been written by a stranger: nothing in it
/// can change how the text around it reads, hide in it or be longer than a line.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Name(String);

impl Name {
    /// The most letters in one.
    pub const LONGEST: usize = 48;

    /// The name `text` is, if it can be shown as one.
    pub fn new(text: &str) -> Option<Self> {
        let sound = (1..=Self::LONGEST).contains(&text.chars().count())
            && text.trim() == text
            && text.chars().all(shows);
        sound.then(|| Self(text.to_owned()))
    }

    /// Its text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What an application says of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Introduction {
    /// The door it is to be found at.
    pub id: Id,
    /// What it calls itself.
    pub name: Name,
}

/// The six digits that both applications show while the person decides whether to pair them. They are the same only if
/// nobody stands between the two.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Digits(pub(crate) u32);

impl fmt::Display for Digits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:03} {:03}", self.0 / 1000, self.0 % 1000)
    }
}

impl fmt::Debug for Digits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Whether a letter is seen as what it is: no control, no mark that turns the direction of a text, joins or splits
/// letters unseen, and none that looks like nothing.
pub(crate) fn shows(letter: char) -> bool {
    !(letter.is_control()
        || matches!(
            letter,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{e0fff}'
        ))
}

/// Whether `text` can be the name of a view: small letters, digits and hyphens, at most 32.
pub(crate) fn names_view(text: &str) -> bool {
    (1..=32).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// What an application is known by to one it is paired with. It is the public half; the other half never leaves the
/// application's own [`Keeper`](crate::Keeper).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key(pub(crate) [u8; 32]);

impl fmt::Debug for Key {
    /// Its beginning: enough to tell two apart in a log.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in &self.0[..4] {
            write!(f, "{byte:02x}")?;
        }
        f.write_str("..")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_is_the_name_of_one_file_and_of_no_other() {
        for sound in ["dev.axxa.athena", "a-b", "x11", "org.example.app-2"] {
            assert_eq!(Id::new(sound).unwrap().as_str(), sound);
        }
        for wrong in [
            "",
            "ab",
            "..",
            "...",
            "../athena",
            "a/b",
            "a..b",
            ".hidden",
            "ends.",
            "-dash",
            "Dev.Axxa",
            "a b",
            "a\0b",
            "a\nb",
            "ăthena",
            &"a".repeat(65),
        ] {
            assert_eq!(Id::new(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn a_name_reads_as_it_is_written() {
        for sound in ["Athena", "Minerva 2", "Fișiere", "端末", "R&D"] {
            assert_eq!(Name::new(sound).unwrap().as_str(), sound);
        }
        for wrong in [
            "",
            " Athena",
            "Athena ",
            "Ath\nena",
            "Athena\u{202e}",
            "Ath\u{200b}ena",
            "\u{2066}Athena\u{2069}",
            "\u{3164}",
            "\u{2800}",
            "Athena\u{e0041}",
            &"a".repeat(49),
        ] {
            assert_eq!(Name::new(wrong), None, "{wrong:?}");
        }
    }
}
