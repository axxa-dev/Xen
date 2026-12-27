//! What the application says when it carries something from one window to another (D-0051), or to another program
//! (D-0055).
use std::path::PathBuf;

/// Something the application begins to carry over its windows, while a pointer is down
/// ([`Render::take_carry`](crate::Render::take_carry)). It says how the picture under the pointer is held. What is
/// carried stays with the application: the host and the system are told what is in [`contents`](Self::contents), and
/// nothing else.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Carry {
    /// The size of the picture, in logical scene pixels of the window it is taken from.
    /// [`Render::render_carried`](crate::Render::render_carried) paints it.
    pub size: (f32, f32),
    /// The point of the picture that stays under the pointer.
    pub grip: (f32, f32),
    /// The point of a window that is under the pointer where [`Render::carried_window`](crate::Render::carried_window)
    /// has one stand there, in the logical pixels of its scene. `None`, as it is unless the application says otherwise,
    /// is [`grip`](Self::grip).
    pub window_grip: Option<(f32, f32)>,
    /// What another program is given if it is let go over one: the same thing in each form there is of it, the best
    /// first. Empty, as it is unless the application says otherwise, nothing leaves the application and no program is
    /// offered anything.
    ///
    /// It is given to the program it is let go over, and one that asks for it on the way has to wait until then. The
    /// application's own windows hear [`Event::Carry`](crate::Event::Carry) as they always do, and never this.
    pub contents: Vec<Content>,
    /// Whether every program the pointer comes over may read [`contents`](Self::contents) at once, also if it is let go
    /// elsewhere. Browsers and what is built on them take nothing that they could not read before. `false` unless the
    /// application says otherwise: say so for what anybody may know, as the names of files, and not for a password.
    pub early: bool,
    /// The size and the grip are those of the window the pointer went down in, and of the point where it did.
    pub(crate) whole: bool,
}

impl Carry {
    /// A picture of this size, held at `grip`, and nothing for other programs.
    pub const fn new(size: (f32, f32), grip: (f32, f32)) -> Self {
        Self {
            size,
            grip,
            window_grip: None,
            contents: Vec::new(),
            early: false,
            whole: false,
        }
    }

    /// The window the pointer went down in, held where it did: a window that is taken by its frame, to be put anywhere.
    /// It says how the thing is held and nothing more. The window itself is under the pointer where
    /// [`Render::carried_window`](crate::Render::carried_window) names it; everywhere else there is the picture, which is
    /// as large as the window.
    pub const fn window() -> Self {
        let mut carry = Self::new((0., 0.), (0., 0.));
        carry.whole = true;
        carry
    }

    /// The same with a window held at another point of it than the picture ([`window_grip`](Self::window_grip)).
    pub const fn window_grip(mut self, grip: (f32, f32)) -> Self {
        self.window_grip = Some(grip);
        self
    }

    /// The same with one more form for other programs, after those there are ([`contents`](Self::contents)).
    pub fn content(mut self, content: Content) -> Self {
        self.contents.push(content);
        self
    }

    /// The same for programs that have to read it before it is let go ([`early`](Self::early)).
    pub fn early(mut self, early: bool) -> Self {
        self.early = early;
        self
    }
}

/// What another program is given of what the application carries ([`Carry::contents`]). It is a copy: no program is
/// asked to move anything, and what it does with it is not told.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Content {
    /// Files and folders of this computer. One that is not named by an absolute path is left out: another program
    /// would look for it elsewhere.
    Files(Vec<PathBuf>),
    /// A text.
    Text(String),
}

/// How carrying something ended. Each one that began has one end
/// ([`Render::carry_ended`](crate::Render::carry_ended)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CarryEnd {
    /// It was put down in one of the application's windows: a region that would take it was told of the
    /// [`Drop`](crate::CarryPhase::Drop) before this.
    Taken,
    /// It was let go over a window of another program that takes what the application had for it
    /// ([`Carry::contents`]). That program reads it from here on, for as long as it needs or until something else is
    /// given; whether it did is not told.
    Given,
    /// The person let go where nobody takes it: over the desktop, over a program that is not given anything or would
    /// not have it, or over a place of the application's own that would not.
    Left {
        /// Where the pointer was on the desktop, in physical pixels, as
        /// [`WindowOptions::position`](crate::WindowOptions::position) takes it. `None` where the system does not
        /// tell (Wayland).
        position: Option<(i32, i32)>,
    },
    /// Nobody let go: the person pressed Escape, the system took the pointer, or carrying could not begin at all.
    /// Everything is as it was before.
    Cancelled,
}
