//! The boundary between the host and a windowing system (D-0041).
//!
//! The host composes, routes and presents in terms of this module alone. A windowing system implements [`Window`],
//! reports what happens to that window as [`Event`]s, and waits between them as [`Wait`] says. Nothing here names
//! a platform, so a system is replaced without the host learning of it.

use super::Win;
use crate::{
    Content, Cursor, GesturePhase, Keystroke, Modifiers, Rect, ResizeEdge, WindowLevel,
    WindowOptions,
    editor::Composition,
    input::{Point, PointerKind, Wheel},
};
use std::{sync::Arc, time::Instant};
use wgpu::rwh::{HasDisplayHandle, HasWindowHandle};

/// The windowing system itself, as a renderer needs it: the connection, which outlives every window.
pub(crate) trait Display:
    HasDisplayHandle + std::fmt::Debug + Send + Sync + 'static
{
}
impl<T: HasDisplayHandle + std::fmt::Debug + Send + Sync + 'static> Display for T {}

/// One window of a windowing system, as the host uses it. The two handles are what a renderer presents to.
pub(crate) trait Window:
    HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + 'static
{
    /// What a renderer that serves several windows keeps instead of this one (D-0050).
    fn display(&self) -> Arc<dyn Display>;
    /// The drawable surface, in physical pixels.
    fn surface_size(&self) -> (u32, u32);
    /// Physical pixels to one logical unit.
    fn scale_factor(&self) -> f64;
    /// Asks the system for an [`Event::Redraw`].
    fn request_redraw(&self);
    /// Says a frame is about to be presented, for a system that paces frames by it.
    fn pre_present_notify(&self);
    /// Whether a frame was presented and the system has yet to say that it is time for the next, which it says with an
    /// [`Event::Requested`] or [`Event::Redraw`] if one was asked for. A renderer that waits for the screen as it
    /// presents is given no frame before that: it would hold up every window of the run, and for as long as nobody
    /// sees this one.
    fn awaits(&self) -> bool {
        false
    }
    /// Starts, moves or ends the system's text input.
    fn ime(&self, request: Ime);
    /// Shows `cursor` while the pointer is over the window.
    fn set_cursor(&self, cursor: Cursor);
    /// Names the window.
    fn set_title(&self, title: &str);
    /// Lets the system move the window with the press in progress.
    fn drag(&self);
    /// Lets the system resize the window by `edge` with the press in progress.
    fn drag_resize(&self, edge: ResizeEdge);
    /// Whether the window fills the work area.
    fn is_maximized(&self) -> bool;
    /// Maximizes or restores the window.
    fn set_maximized(&self, maximized: bool);
    /// The outer corner on the screen, in physical pixels, where the system tells.
    fn position(&self) -> Option<(i32, i32)>;
    /// Whether the window is minimized; `false` where the system does not tell.
    fn is_minimized(&self) -> bool;
    /// Whether the window covers its screen without a frame.
    fn is_fullscreen(&self) -> bool;
    /// Whether the window is shown; `true` where the system does not tell.
    fn is_visible(&self) -> bool;
    /// Minimizes the window.
    fn minimize(&self);
    /// Covers the screen without a frame, or returns to a window.
    fn set_fullscreen(&self, fullscreen: bool);
    /// Shows or hides the window.
    fn set_visible(&self, visible: bool);
    /// Asks for keyboard focus.
    fn focus(&self);
    /// Asks for the person's attention without taking focus.
    fn request_attention(&self);
    /// Asks for a surface of this many logical units.
    fn request_size(&self, width: u32, height: u32);
    /// Moves the outer corner, in physical pixels.
    fn set_position(&self, x: i32, y: i32);
    /// Changes how the window is stacked.
    fn set_level(&self, level: WindowLevel);
    /// Whether windows can stand against this one and move with it (D-0044). Where they cannot, the host never
    /// makes the three calls below.
    fn takes_satellites(&self) -> bool {
        false
    }
    /// The satellites that stand against the window from the frame about to be presented on, in the order they lie
    /// over one another. One that is not named any more goes.
    fn place_satellites(&self, _places: &[Place]) {}
    /// What the satellite `key` shows from that frame on: `size` physical pixels, premultiplied `0xAARRGGBB`.
    fn paint_satellite(&self, _key: u32, _size: (u32, u32), _pixels: &[u32]) {}
    /// The window's frame was presented, or needed no presentation: what the satellites were given can be shown.
    fn settle_satellites(&self) {}
    /// Whether something can be carried from this window to another (D-0051). Where it cannot, the host makes neither
    /// of the two calls below.
    fn takes_carry(&self) -> bool {
        false
    }
    /// The pointer that is down in this window, or in a satellite of it, carries something from now on. The system
    /// says of every window it passes that it is over it, left it or was let go there, and once, for each call of
    /// this, how it ended: also when it could not begin.
    fn carry(&self, _held: Held) {}
    /// What is seen under that pointer from now on: `size` physical pixels, premultiplied `0xAARRGGBB`.
    fn paint_carried(&self, _size: (u32, u32), _pixels: &[u32]) {}
    /// Whether the system's side opens more windows than the first (D-0050): whether it is a [`System`].
    fn takes_windows(&self) -> bool {
        false
    }
}

/// How the picture under the pointer is held while something is carried (D-0051), in whole logical units of the
/// window's surface.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Held {
    /// The pointer that carries it: the one that is down.
    pub pointer: PointerKind,
    pub size: (u32, u32),
    /// The point of the picture that is under the pointer.
    pub grip: (i32, i32),
    /// What it is to other programs, if it is anything.
    pub gives: Option<Arc<Gives>>,
}

/// What another program is given if it is let go over one (D-0055).
#[derive(Debug, PartialEq)]
pub(crate) struct Gives {
    /// Its forms, the best first: there is one at least. Files are named by absolute paths.
    pub contents: Vec<Content>,
    /// Whoever the pointer comes over may read it, and not only the one it is let go over.
    pub early: bool,
}

/// What opens and closes the windows of a run after its first (D-0050). The host names each by a key it gives to no
/// other, and is told of which key an [`Event`] is.
pub(crate) trait System {
    /// Opens a window as `options` describe it, framed by the system or by this host's own frame if `decorated`. One
    /// that is not to be `seen` is made as far as it can be without appearing; [`Window::set_visible`] shows it, or
    /// on a system where a window appears with its first frame, that frame does.
    fn open(
        &mut self,
        key: u32,
        options: &WindowOptions,
        decorated: bool,
        seen: bool,
    ) -> Result<Win, String>;
    /// The window `key` is over. The host has let go of it, and hears nothing more of it.
    fn close(&mut self, key: u32);
}

/// Where a satellite stands and how large it is, in whole logical units of the window's surface, from the corner of
/// the window's content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// The host's name for it. A name is never given to another.
    pub key: u32,
    /// From the content's left edge; negative is left of the window.
    pub x: i32,
    /// From the content's top edge; negative is above the window.
    pub y: i32,
    /// Its own width.
    pub width: u32,
    /// Its own height.
    pub height: u32,
    /// Whether a pointer reaches it. One that does not lies over the window as a picture: what is under it is
    /// reached through it.
    pub reached: bool,
}

impl Place {
    /// Whether it stands along a side of a window of `width` by `height`, or lies over it. A corner alone does not
    /// hold a window to another.
    pub fn touches(self, (width, height): (u32, u32)) -> bool {
        let (right, bottom) = (
            i64::from(self.x) + i64::from(self.width),
            i64::from(self.y) + i64::from(self.height),
        );
        let (x, y) = (i64::from(self.x), i64::from(self.y));
        let (width, height) = (i64::from(width), i64::from(height));
        let across = (x <= width && right >= 0, x < width && right > 0);
        let down = (y <= height && bottom >= 0, y < height && bottom > 0);
        (across.0 && down.1) || (across.1 && down.0)
    }
}

/// What the host asks of the system's text input. The area is the caret, in logical units of the surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Ime {
    /// A field took focus.
    Enable(Rect),
    /// The caret of the focused field moved.
    Update(Rect),
    /// No field has focus.
    Disable,
}

/// The button of a pointer that changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Button {
    /// The one that presses: the left button of a mouse, a contact, the tip of a tool.
    Contact(PointerKind),
    /// The one that asks for a menu.
    Secondary(PointerKind),
    /// Any other, for the regions that take every button.
    Other(PointerKind, crate::PointerButton),
}

/// What a windowing system reports of the host's window. Positions are in physical pixels of the surface; what happens
/// over a satellite is measured from the same corner, the window's.
#[derive(Debug, PartialEq)]
pub(crate) enum Event<'a> {
    /// The person asked the system to close the window.
    Close,
    /// The system wants the window drawn: pixels it lost, a change it waits to see, or the answer to
    /// [`Window::request_redraw`] where the system does not report that apart.
    Redraw,
    /// The answer to [`Window::request_redraw`] and nothing else, from a system that can tell: the frame may keep
    /// what the window already shows if it changes no pixel.
    #[cfg_attr(
        any(target_os = "windows", target_os = "android"),
        allow(
            dead_code,
            reason = "these hosts do not tell the two apart in what they report"
        )
    )]
    Requested,
    /// The surface changed size or scale. The host reads both from the [`Window`]: a system that reports this before
    /// its window answers with the new values reports it again once it does.
    Reshaped,
    /// The window moved on the screen.
    Moved,
    /// The window became fully covered, or stopped being so.
    Occluded(bool),
    /// The window took or lost keyboard focus.
    Focused(bool),
    /// A pointer came over the window.
    PointerEntered {
        /// The device.
        kind: PointerKind,
        /// Where it came in.
        position: Point,
    },
    /// A pointer moved over the window.
    PointerMoved {
        /// The device.
        kind: PointerKind,
        /// Where it is.
        position: Point,
        /// Whether it is the one pointer the system follows; a second contact is not.
        primary: bool,
    },
    /// A pointer left the window, or the system took it away.
    PointerLeft {
        /// The device.
        kind: PointerKind,
        /// Where it was last, where the system tells.
        position: Option<Point>,
    },
    /// A button went down or came up.
    Button {
        /// Which one.
        button: Button,
        /// Down, rather than up.
        pressed: bool,
        /// Where the pointer is.
        position: Point,
        /// Whether it is the one pointer the system follows.
        primary: bool,
    },
    /// A wheel turned or a surface was stroked to scroll.
    Wheel(Wheel),
    /// Two contacts on a touchpad moved apart (positive) or together.
    #[cfg_attr(
        windows,
        allow(
            dead_code,
            reason = "Windows reports this gesture as a wheel turned with Control held"
        )
    )]
    Pinch {
        /// The change of scale since the previous report.
        delta: f32,
        /// Where in the gesture this report falls.
        phase: GesturePhase,
    },
    /// Two contacts on a touchpad turned.
    #[cfg_attr(
        windows,
        allow(dead_code, reason = "Windows does not report this gesture to a window")
    )]
    Rotation {
        /// The turn since the previous report, clockwise, in radians.
        delta: f32,
        /// Where in the gesture this report falls.
        phase: GesturePhase,
    },
    /// The set of held modifiers changed.
    Modifiers(Modifiers),
    /// The system's text input reported; `None` is a report that carries no change to the text.
    Composition(Option<Composition>),
    /// A key went down or came up. The host supplies the held modifiers.
    Key {
        /// The key, the text it would insert and whether it repeats.
        stroke: Keystroke<'a>,
        /// Down, rather than up.
        pressed: bool,
    },
}

/// How long the platform loop may sleep once its queue is empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wait {
    /// Not at all: the host has work the system did not ask for.
    Poll,
    /// Until this instant, or an event.
    Until(Instant),
    /// Until an event.
    Event,
}

impl Wait {
    /// The shorter of the two.
    pub fn sooner(self, other: Self) -> Self {
        match (self, other) {
            (Self::Poll, _) | (_, Self::Poll) => Self::Poll,
            (Self::Until(a), Self::Until(b)) => Self::Until(a.min(b)),
            (Self::Event, wait) | (wait, Self::Event) => wait,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_holds_to_the_window_along_a_side_or_over_it() {
        let window = (200, 100);
        let place = |x, y, width, height| Place {
            key: 0,
            x,
            y,
            width,
            height,
            reached: true,
        };
        for attached in [
            place(200, 30, 60, 40),
            place(-60, 30, 60, 40),
            place(30, -40, 60, 40),
            place(30, 100, 60, 40),
            place(50, 50, 10, 10),
            place(-10, -10, 400, 400),
            place(200, 99, 10, 10),
        ] {
            assert!(attached.touches(window), "{attached:?}");
        }
        for apart in [
            place(201, 30, 60, 40),
            place(-61, 30, 60, 40),
            place(30, 101, 60, 40),
            place(200, 100, 10, 10),
            place(-10, -10, 10, 10),
            place(i32::MAX, 0, u32::MAX, 10),
        ] {
            assert!(!apart.touches(window), "{apart:?}");
        }
    }
}
