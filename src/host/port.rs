//! The boundary between the host and a windowing system (D-0041).
//!
//! The host composes, routes and presents in terms of this module alone. A windowing system implements [`Window`],
//! reports what happens to that window as [`Event`]s, and waits between them as [`Wait`] says. Nothing here names
//! a platform, so a system is replaced without the host learning of it.

use crate::{
    Cursor, GesturePhase, Keystroke, Modifiers, Rect, ResizeEdge, WindowLevel,
    editor::Composition,
    input::{Point, PointerKind, Wheel},
};
use std::time::Instant;
use wgpu::rwh::{HasDisplayHandle, HasWindowHandle};

/// One window of a windowing system, as the host uses it. The two handles are what a renderer presents to.
pub(crate) trait Window:
    HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + 'static
{
    /// The drawable surface, in physical pixels.
    fn surface_size(&self) -> (u32, u32);
    /// Physical pixels to one logical unit.
    fn scale_factor(&self) -> f64;
    /// Asks the system for an [`Event::Redraw`].
    fn request_redraw(&self);
    /// Says a frame is about to be presented, for a system that paces frames by it.
    fn pre_present_notify(&self);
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
    Secondary,
    /// Any other, which the host does not route.
    Other,
}

/// What a windowing system reports of the host's window. Positions are in physical pixels of the surface.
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
        not(all(unix, not(target_vendor = "apple"), not(target_os = "android"))),
        allow(
            dead_code,
            reason = "only the Wayland host tells the two apart in what it reports"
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
