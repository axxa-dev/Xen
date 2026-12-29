//! What an application lends, as both sides have it.
use crate::{Name, Topic, names::names_view, wire::About};

/// A view an application lends, and what it can be about.
///
/// The one who lends it says so to [`Lender::offer`](crate::Lender::offer), and a friend finds it in
/// [`Friend::offers`](crate::Friend::offers): enough for a menu that says *Terminal here* without having heard of a
/// terminal before. It is to be shown, and is no right: the person is asked all the same.
///
/// Whatever the window of the view paints and describes crosses, and not only what a person sees of it: the whole of a
/// text or a picture that is cut off, and what lies under something opaque or under a blur. What the other application is
/// not to know is not painted there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    name: String,
    title: Option<Name>,
    about: u8,
    commands: bool,
}

// What it can be about besides nothing in particular, as it crosses.
const FOLDER: u8 = 1;
const FILES: u8 = 2;
const TEXT: u8 = 4;
/// What is typed in it runs.
const COMMANDS: u8 = 8;

impl Offer {
    /// A view that others ask for by `name`: at most 32 small letters, digits and hyphens. It can be about nothing in
    /// particular, and about what else is said here.
    ///
    /// # Panics
    ///
    /// If it cannot be a name.
    pub fn new(name: &str) -> Self {
        assert!(names_view(name), "{name:?} cannot be the name of a view");
        Self {
            name: name.to_owned(),
            title: None,
            about: 0,
            commands: false,
        }
    }
    /// What a person reads in the other application where it is offered: *Terminal*. Without it, that is the name.
    pub fn titled(mut self, title: Name) -> Self {
        self.title = Some(title);
        self
    }
    /// It can be about a folder.
    pub fn about_a_folder(mut self) -> Self {
        self.about |= FOLDER;
        self
    }
    /// It can be about files.
    pub fn about_files(mut self) -> Self {
        self.about |= FILES;
        self
    }
    /// It can be about a short text.
    pub fn about_a_text(mut self) -> Self {
        self.about |= TEXT;
        self
    }
    /// What is typed in it runs. The right to use such a view is never kept for good: the person is asked for it each
    /// time one of the two applications was started anew.
    pub fn runs_commands(mut self) -> Self {
        self.commands = true;
        self
    }

    /// What it is asked for by.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// What to call it where a person reads it.
    pub fn title(&self) -> &str {
        self.title.as_ref().map_or(&self.name, Name::as_str)
    }
    /// Whether it can be about this. Of a folder and of files, whichever they are.
    pub fn takes(&self, topic: &Topic) -> bool {
        self.takes_one(&topic.about())
    }
    /// Whether what is typed in it runs.
    pub fn has_commands(&self) -> bool {
        self.commands
    }

    pub(crate) fn takes_one(&self, about: &About<'_>) -> bool {
        let kind = match about {
            About::Nothing => return true,
            About::Folder(_) => FOLDER,
            About::Files(_) => FILES,
            About::Text(_) => TEXT,
        };
        self.about & kind != 0
    }

    /// Its name, its title if it has one, and everything else in one number: as it crosses and as it is kept.
    pub(crate) fn told(&self) -> (&str, &str, u8) {
        let title = self.title.as_ref().map_or("", Name::as_str);
        let commands = if self.commands { COMMANDS } else { 0 };
        (&self.name, title, self.about | commands)
    }
    /// The one that was told so. `None` if there is none such.
    pub(crate) fn of(name: &str, title: &str, kinds: u8) -> Option<Self> {
        let title = match title {
            "" => None,
            title => Some(Name::new(title)?),
        };
        let known = kinds < COMMANDS << 1 && names_view(name);
        known.then(|| Self {
            name: name.to_owned(),
            title,
            about: kinds & !COMMANDS,
            commands: kinds & COMMANDS != 0,
        })
    }
}
