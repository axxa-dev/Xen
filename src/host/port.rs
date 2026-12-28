//! The boundary between the host and a windowing system (D-0041).
//!
//! The host composes, routes and presents in terms of this module alone. A windowing system implements [`Window`],
//! reports what happens to that window as [`Event`]s, and waits between them as [`Wait`] says. Nothing here names
//! a platform, so a system is replaced without the host learning of it.

use super::Win;
use crate::{
    Content, Cursor, GesturePhase, Handover, Keystroke, Modifiers, Rect, ResizeEdge, Sides,
    WindowLevel, WindowOptions,
    damage::Regions,
    editor::Composition,
    handover::Wish,
    input::{Point, PointerKind, Wheel},
};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::{sync::Arc, time::Instant};

/// What the software renderer draws a window into, and the way from there to the screen.
pub(crate) trait Canvas {
    /// Has a frame of `size` physical pixels drawn and shows it.
    fn frame(&mut self, size: (u32, u32), draw: &mut Draw<'_>) -> Result<(), String>;
}

/// Draws a frame, once. It is given the pixels, premultiplied `0xAARRGGBB`, and how many frames ago they were what the
/// window showed: 0 is never, and they may be anything then. It returns where the window is to change, which is somewhere.
pub(crate) type Draw<'a> = dyn FnMut(&mut [u32], u8) -> Regions + 'a;

/// The windowing system itself, as a renderer needs it: the connection, which outlives every window.
pub(crate) trait Display:
    HasDisplayHandle + std::fmt::Debug + Send + Sync + 'static
{
}
impl<T: HasDisplayHandle + std::fmt::Debug + Send + Sync + 'static> Display for T {}

/// What a graphics driver draws a window in, where that is not the window itself. The two handles are what it presents to.
pub(crate) trait Pane:
    HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + 'static
{
}
impl<T: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + 'static> Pane for T {}

/// One window of a windowing system, as the host uses it. The two handles are what a renderer presents to, unless the
/// window has a [`Window::pane`] for it.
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
    /// The frame that was announced so was not presented: the driver is gone. Nothing is waited for because of it.
    fn present_failed(&self) {}
    /// Whether a frame can be presented at all. A system that first has to say how large a window is takes none before
    /// that, from no renderer, and answers a request for one after it.
    fn takes_frames(&self) -> bool {
        true
    }
    /// Whether a frame was presented and the system has yet to say that it is time for the next, which it says with an
    /// [`Event::Requested`] or [`Event::Redraw`] if one was asked for. A renderer that waits for the screen as it
    /// presents is given no frame before that: it would hold up every window of the run, and for as long as nobody
    /// sees this one.
    fn awaits(&self) -> bool {
        false
    }
    /// What the software renderer draws the window into from now on. `clear` is whether the alpha of a pixel says how much
    /// is seen of what lies behind the window.
    fn canvas(self: Arc<Self>, clear: bool) -> Result<Box<dyn Canvas>, String>;
    /// What a graphics driver is to draw the window in from its first frame on, for a system that lets nobody else draw
    /// where one did. Not every driver that has one comes to that. `None` is the window itself.
    #[cfg_attr(
        not(feature = "_gpu"),
        allow(dead_code, reason = "there is no graphics driver in this build")
    )]
    fn pane(self: Arc<Self>) -> Result<Option<Arc<dyn Pane>>, String> {
        Ok(None)
    }
    /// A graphics driver is about to present a frame, over what the window showed before.
    #[cfg_attr(
        not(feature = "_gpu"),
        allow(dead_code, reason = "there is no graphics driver in this build")
    )]
    fn covers(&self) {}
    /// What a graphics driver draws is seen for certain: a system that kept what the renderer before it drew lets go of it.
    #[cfg_attr(
        not(feature = "_gpu"),
        allow(dead_code, reason = "there is no graphics driver in this build")
    )]
    fn covered(&self) {}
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
    /// The sides at which the system put it against something; none where it does not tell.
    fn tiled(&self) -> Sides {
        Sides::default()
    }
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
    /// Asks for keyboard focus, for the window to come to the front with: by what the person did last in this program, or
    /// by the leave of another where they did it (D-0061).
    fn focus(&self, by: Option<Handover>);
    /// Asks for the person's attention without taking focus.
    fn request_attention(&self);
    /// Asks for a surface of this many logical units.
    fn request_size(&self, width: u32, height: u32);
    /// Moves the outer corner, in physical pixels.
    fn set_position(&self, x: i32, y: i32);
    /// Changes how the window is stacked.
    fn set_level(&self, level: WindowLevel);
    /// Whether what lies behind the window can be seen where a frame says so. It was opened transparent.
    fn shows_through(&self) -> bool {
        true
    }
    /// Whether the renderer that presents from now on says how opaque each pixel is. A window that was opened transparent
    /// is told, for a system that would read it from every renderer: what the others leave there means nothing.
    fn set_see_through(&self, _through: bool) {}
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
    /// What is seen under that pointer from now on: `size` physical pixels, premultiplied `0xAARRGGBB`. The picture is
    /// the run's: any of its windows is given it, whichever it was that carries.
    fn paint_carried(&self, _size: (u32, u32), _pixels: &[u32]) {}
    /// Whether a window of the run can stand under that pointer in place of the picture
    /// ([`System::carry_window`]).
    fn carries_windows(&self) -> bool {
        false
    }
    /// How far the screens go around a window that stands alone, in its system logical units from the corner of its
    /// content: whatever is within that is seen. `None` where nobody knows. A system that finds it otherwise says so
    /// with an [`Event::Moved`].
    fn reach(&self) -> Option<Rect> {
        None
    }
    /// Whether windows can be attached to this one (D-0056).
    fn takes_attached(&self) -> bool {
        false
    }
    /// Whether the system gives this window the keyboard. One it does not is typed in through the window it is attached
    /// to.
    fn has_keyboard(&self) -> bool {
        true
    }
    /// Whether the system's side opens more windows than the first (D-0050): whether it is a [`System`].
    fn takes_windows(&self) -> bool {
        false
    }
    /// The colours of what is around it, from an outlet that says them.
    fn around(&self) -> Option<crate::Around> {
        None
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
    ///
    /// One that stands `against` another has the size of its place there and no frame. The system keeps the two
    /// together: moved, minimised and stacked, they are one. It is asked only where [`Window::takes_attached`] says so.
    fn open(
        &mut self,
        key: u32,
        options: &WindowOptions,
        decorated: bool,
        seen: bool,
        against: Option<Against>,
    ) -> Result<Win, String>;
    /// The window `key`, which stands against another, stands there from now on: against the same one.
    fn stand(&mut self, _key: u32, _against: Against) {}
    /// While something is carried: this window, which stands alone, is under the pointer from now on at that point of
    /// its content, in whole logical units, and there is no picture. `None` is the picture again, as it was painted last.
    ///
    /// The host may open the window right after it said so: then it opens there. The pointer is over none of what is
    /// carried, neither the window nor what is attached to it. The window stays where it is as the carrying ends, and
    /// goes back to where it stood if that is cancelled and the system can. It may close, or go elsewhere, before the
    /// host says `None`. Asked only where [`Window::carries_windows`] says so.
    fn carry_window(&mut self, _held: Option<(u32, (i32, i32))>) {}
    /// Another program is to come to the front because of what the person did last in this one (D-0061). A wish that is
    /// dropped is answered that there is no leave.
    fn hand_over(&mut self, _wish: Wish) {}
    /// The window `key` is over. The host has let go of it, and hears nothing more of it.
    fn close(&mut self, key: u32);
}

/// Where an attached window stands (D-0056).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Against {
    /// The window it stands against, by the host's key.
    pub to: u32,
    /// Where, from the corner of that one's content.
    pub place: Place,
}

/// Where a satellite or an attached window stands and how large it is, in whole logical units of the window's surface,
/// from the corner of the window's content.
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

/// A part of the desktop, in physical pixels: its top left corner and its size.
#[cfg(any(not(target_os = "android"), test))]
pub(crate) type Area = ((i32, i32), (u32, u32));

/// How far these screens go around the content of a window, as [`Window::reach`] says it, with `scale` pixels to a unit.
/// To the left and the right that is as far as there are screens at its height, above and below as far as there are where
/// it is wide. One that is past every edge counts from the screen it is nearest to. A window that covers its screen has
/// all of that, whatever is kept for others there otherwise.
#[cfg(any(not(target_os = "android"), test))]
pub(crate) fn reach(
    content: Area,
    fullscreen: bool,
    screens: impl IntoIterator<Item = Area>,
    scale: f32,
) -> Option<Rect> {
    // Across and down, from where to where.
    let ends = |((x, y), (width, height)): Area| {
        let along = |at: i32, length: u32| (i64::from(at), i64::from(at) + i64::from(length));
        [along(x, width), along(y, height)]
    };
    let window = ends(content);
    let own = fullscreen.then_some(content);
    let screens: Vec<_> = screens.into_iter().chain(own).map(ends).collect();
    // How far a screen is from the window along one of the two: less than nothing where they share a part of it.
    let apart = |screen: &[(i64, i64); 2], axis: usize| {
        (screen[axis].0 - window[axis].1).max(window[axis].0 - screen[axis].1)
    };
    let far = |screen: &&[_; 2]| apart(screen, 0).max(0) + apart(screen, 1).max(0);
    let nearest = screens.iter().min_by_key(far)?;
    let along = |axis: usize| {
        let level = screens.iter().filter(|screen| apart(screen, 1 - axis) < 0);
        level.fold(nearest[axis], |(from, to), screen| {
            (from.min(screen[axis].0), to.max(screen[axis].1))
        })
    };
    let units = |pixels: i64| pixels as f32 / scale;
    let [(left, right), (top, bottom)] = [along(0), along(1)];
    Some(Rect::new(
        units(left - window[0].0),
        units(top - window[1].0),
        units(right - left),
        units(bottom - top),
    ))
}

/// Where a window opens that is to fit the `free` part of its screen (D-0066) and would stand in `outer`, of which the
/// frame takes `frame`. It is no larger than that part, unless its content would be smaller than `least`, and it is
/// moved no further than it takes to be inside. One that is still too large begins where that part does.
#[cfg(any(not(target_os = "android"), test))]
pub(crate) fn fit(
    (corner, size): Area,
    frame: (u32, u32),
    least: (u32, u32),
    (from, free): Area,
) -> Area {
    let side = |at: i32, length: u32, least: u32, from: i32, free: u32| {
        let length = length.min(free.max(least));
        let last = i64::from(from) + i64::from(free) - i64::from(length);
        (i64::from(at).min(last).max(from.into()) as i32, length)
    };
    let least = (
        least.0.max(1).saturating_add(frame.0),
        least.1.max(1).saturating_add(frame.1),
    );
    let (x, width) = side(corner.0, size.0, least.0, from.0, free.0);
    let (y, height) = side(corner.1, size.1, least.1, from.1, free.1);
    ((x, y), (width, height))
}

/// What the person chose in the system for every program (D-0071).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Taste {
    /// Whether programs are dark. `None` where the system does not say.
    pub dark: Option<bool>,
    /// Which buttons the frame of a window has, and where.
    pub buttons: crate::WindowButtons,
}

/// A field that has focus, as the system's text input is to know of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Field {
    /// Where its caret is, in logical units of the surface.
    pub caret: Rect,
    /// What is typed there is a password: nothing of it is to be suggested, or remembered.
    pub secret: bool,
}

/// What the host asks of the system's text input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Ime {
    /// A field took focus.
    Enable(Field),
    /// The caret of the focused field moved there.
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
    /// The system took an attached window from the desktop, or cannot move it where it is to stand. The host closes it,
    /// and opens it again if it is still to stand there.
    #[cfg_attr(
        not(target_os = "linux"),
        allow(
            dead_code,
            reason = "elsewhere a window is only gone if the host closes it"
        )
    )]
    Dismissed,
    /// The system shows an attached window in another way from now on. The host closes it, and opens it again where it is
    /// to stand.
    #[cfg_attr(
        not(target_os = "linux"),
        allow(
            dead_code,
            reason = "elsewhere there is one way to show an attached window"
        )
    )]
    Reopened,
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

impl Event<'_> {
    /// The pointer it is of, what that one did, and where it is if the event says so.
    pub fn pointer(&self) -> Option<(PointerKind, Step, Option<Point>)> {
        Some(match self {
            Self::PointerEntered { kind, position } | Self::PointerMoved { kind, position, .. } => {
                (*kind, Step::Moves, Some(*position))
            }
            Self::PointerLeft { kind, position } => (*kind, Step::Leaves, *position),
            Self::Button {
                button: Button::Contact(kind) | Button::Secondary(kind) | Button::Other(kind, _),
                pressed,
                position,
                ..
            } => {
                let step = if *pressed { Step::Down } else { Step::Up };
                (*kind, step, Some(*position))
            }
            _ => return None,
        })
    }

    /// The same at another place.
    pub fn placed(mut self, to: Point) -> Self {
        match &mut self {
            Self::PointerEntered { position, .. }
            | Self::PointerMoved { position, .. }
            | Self::Button { position, .. } => *position = to,
            Self::PointerLeft { position, .. } => *position = position.map(|_| to),
            _ => {}
        }
        self
    }
}

/// What a pointer does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// It is over the window, or moves there.
    Moves,
    /// One of its buttons went down.
    Down,
    /// One came up.
    Up,
    /// It left the window, or the system took it away.
    Leaves,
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
    fn a_window_that_is_to_fit_is_as_large_as_there_is_room_for_and_inside() {
        // A screen of 1280 by 800 with a bar of 48 below, and a frame of 8 at the sides and 39 in all above and below.
        let free = ((0, 0), (1280, 752));
        let opens = |outer| fit(outer, (16, 39), (340, 560), free);
        let small = ((100, 40), (996, 700));
        assert_eq!(opens(small), small, "there is room for it");
        assert_eq!(opens(((26, 26), (1416, 1039))), ((0, 0), (1280, 752)));
        assert_eq!(
            opens(((26, 26), (996, 759))),
            ((26, 0), (996, 752)),
            "one side is too long, and the other stays"
        );
        assert_eq!(
            opens(((900, 100), (996, 600))),
            ((284, 100), (996, 600)),
            "it is moved in, and no further"
        );
        assert_eq!(opens(((-50, -50), (400, 700))), ((0, 0), (400, 700)));
        // The screen left of the first one, under a panel, and too low for the least size: the title bar is seen.
        let left = ((-1024, 32), (1024, 500));
        assert_eq!(
            fit(((0, 0), (996, 759)), (16, 39), (340, 560), left),
            ((-996, 32), (996, 599))
        );
        assert_eq!(
            fit(((0, 0), (50, 50)), (10, 30), (0, 0), ((0, 0), (8, 8))).1,
            (11, 31),
            "even without a minimum the frame must leave a pixel of content"
        );
        // The least size makes no window larger than it was asked for.
        assert_eq!(
            fit(((0, 0), (200, 100)), (0, 0), (340, 560), free).1,
            (200, 100)
        );
    }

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

    /// How far the screens go around a window of 200 by 150 there: left, top, right and bottom of it, counted from its
    /// corner.
    fn around(corner: (i32, i32), screens: &[Area]) -> [f32; 4] {
        let reach = reach((corner, (200, 150)), false, screens.iter().copied(), 1.);
        let Rect { x, y, w, h } = reach.expect("there is a screen");
        [x, y, x + w, y + h]
    }

    #[test]
    fn a_screen_goes_as_far_around_a_window_as_it_has_room_for_others() {
        // A bar has 40 pixels below.
        let main = ((0, 0), (1920, 1040));
        let at = |x, y| around((x, y), &[main]);
        assert_eq!(at(700, 500), [-700., -500., 1220., 540.]);
        assert_eq!(at(1820, -30), [-1820., 30., 100., 1070.], "over two edges");
        // What stands past an edge sees none of itself in it.
        assert_eq!(at(1920, 500), [-1920., -500., 0., 540.]);
        assert_eq!(at(2500, 2000), [-2500., -2000., -580., -960.]);
        assert_eq!(reach((main.0, main.1), false, [], 1.), None);
        // One that covers the screen covers the bar.
        let whole = ((0, 0), (1920, 1080));
        for (covers, height) in [(false, 1040.), (true, 1080.)] {
            let reach = reach(whole, covers, [main], 1.);
            assert!(reach == Some(Rect::new(0., 0., 1920., height)), "{covers}");
        }
    }

    #[test]
    fn a_screen_goes_on_over_the_one_beside_it_at_the_height_of_the_window() {
        let main = ((0, 0), (1920, 1040));
        let beside = ((1920, 300), (1280, 1024));
        let at = |x, y, other| around((x, y), &[main, other]);
        assert_eq!(at(100, 500, beside), [-100., -500., 3100., 540.]);
        // Higher than where the other begins, and where it ends at the same height.
        assert_eq!(at(100, 100, beside), [-100., -100., 1820., 940.]);
        assert_eq!(at(100, 150, beside)[2], 1820.);
        assert_eq!(at(100, 151, beside)[2], 3100.);
        // On both of them it is seen as far as either goes.
        assert_eq!(at(1820, 500, beside), [-1820., -500., 1380., 824.]);
        assert_eq!(at(2000, 500, beside), [-2000., -200., 1200., 824.]);
        let above = ((0, -900), (1600, 900));
        assert_eq!(at(700, 500, above), [-700., -1400., 1220., 540.]);
        // Below both, where only one of them is above it.
        assert_eq!(
            around((100, 1400), &[main, beside]),
            [-100., -1400., 1820., -360.]
        );
    }

    #[test]
    fn how_far_a_screen_goes_is_counted_in_units() {
        let reach = reach(
            ((300, 150), (300, 225)),
            false,
            [((0, 0), (1920, 1050))],
            1.5,
        );
        assert!(reach == Some(Rect::new(-200., -100., 1280., 700.)));
    }
}
