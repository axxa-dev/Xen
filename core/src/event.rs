use crate::{Modifiers, Rect, Scroll, ScrollAxis};
use std::time::Duration;

/// Input delivered to one application-defined target.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Event {
    /// Activation by a completed tap, click or keyboard command.
    Press,
    /// Movement along the registered scroll axis or navigation within that region.
    Scroll(Scroll),
    /// Horizontal displacement in scene units, positive to the right.
    Swipe {
        /// Signed horizontal distance from the initial press in logical scene pixels.
        dx: f32,
    },
    /// Gesture offered to the press target, followed by updates only if it accepts.
    Drag(Drag),
    /// Text input addressed to the active editor's identity.
    Input(Input),
    /// A secondary press (the right mouse button) on the target, at `point` in scene units: the gesture that opens a
    /// context menu. It never activates, focuses or captures; a target that has no menu declines it.
    Secondary {
        /// Where the press landed, in logical scene pixels.
        point: (f32, f32),
    },
    /// A button of a mouse or a pen over a region registered with `Scene::on_buttons`, offered before anything else
    /// a press can become: a target that declines the down (returns `false`) leaves it to press, drag, hold or ask for
    /// a menu, exactly as if it had not registered.
    Button(ButtonInput),
    /// The wheel or a two-finger touchpad scroll over a region registered with `Scene::on_wheel`, offered before
    /// any scroll region: a target that declines it (returns `false`) leaves the gesture to the scroll region under
    /// the pointer, exactly as if it had not registered.
    Wheel {
        /// Pointer position in logical scene pixels.
        point: (f32, f32),
        /// Travel on each axis, positive to the right and down (the direction content is asked to advance, the sign
        /// of [`Scroll::Pixels`]). Logical scene pixels when `precise`, wheel notches otherwise.
        delta: (f32, f32),
        /// Whether `delta` is a pixel distance from a touchpad or a high-resolution wheel, not a count of notches.
        precise: bool,
        /// Modifiers held while the wheel turned.
        modifiers: Modifiers,
    },
    /// A mouse or pen moved over, within or off a region registered with `Scene::on_hover`. Every `Enter` is
    /// followed by exactly one `Leave`, also when the region disappears or the pointer leaves the window.
    Hover {
        /// Whether the pointer arrived, moved or left.
        phase: HoverPhase,
        /// Pointer position in logical scene pixels; the last known position on `Leave`.
        point: (f32, f32),
    },
    /// A press held still for [`Gestures::hold`] on a region registered with `Scene::on_hold`: the long press that opens a
    /// menu or starts a selection. A hold the target accepts ends the press: no [`Event::Press`], swipe or scroll
    /// follows from that contact.
    Hold {
        /// Where the press rests, in logical scene pixels.
        point: (f32, f32),
    },
    /// What the application carries, from this window or another, is over a region registered with `Scene::on_carry`,
    /// has left it, or was let go there. The answer to [`CarryPhase::Over`] says whether it would be taken: only
    /// then does a [`CarryPhase::Drop`] follow. Every region that was told of an `Over` is told of one `Leave` or one
    /// `Drop`, also when the region disappears.
    Carry {
        /// Whether it is over the region, left it or was put down in it.
        phase: CarryPhase,
        /// Where the pointer is, in logical scene pixels; the last known place on `Leave`.
        point: (f32, f32),
    },
    /// Two contacts moved apart or together over a region registered with `Scene::on_gesture`, or the platform
    /// reported a touchpad pinch there.
    Pinch {
        /// Whether the gesture began, changed or ended.
        phase: GesturePhase,
        /// Distance between the contacts relative to the start of the gesture: `1.` at `Start`, `2.` when twice
        /// as far apart.
        scale: f32,
        /// Midpoint of the contacts (the pointer for a touchpad) in logical scene pixels.
        center: (f32, f32),
    },
    /// Two contacts turned about their midpoint over a region registered with `Scene::on_gesture`, or the platform
    /// reported a touchpad rotation there. Sent alongside [`Event::Pinch`] for the same two contacts.
    Rotate {
        /// Whether the gesture began, changed or ended.
        phase: GesturePhase,
        /// Angle turned since the start of the gesture, positive clockwise on screen.
        radians: f32,
        /// Midpoint of the contacts (the pointer for a touchpad) in logical scene pixels.
        center: (f32, f32),
    },
}

/// What happened to a thing that is carried over a region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CarryPhase {
    /// It arrived over the region or moved within it.
    Over,
    /// It is over the region no more, and nothing was put down.
    Leave,
    /// The person let go, and it is put down here.
    Drop,
}

/// How long a press rests before it becomes an [`Event::Hold`], unless the application says otherwise
/// ([`Gestures::hold`]).
pub const HOLD: Duration = Duration::from_millis(500);

/// The measures by which a host tells one gesture from another. The defaults are what most platforms use; an
/// application that knows better (an accessibility setting, a stylus, a kiosk) returns its own from the host's
/// `Render::gestures`. Press measures stay fixed for a contact; wheel travel is classified per event.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Gestures {
    /// How long a press rests on a region registered with `Scene::on_hold` before it is an [`Event::Hold`].
    /// The default is [`HOLD`].
    pub hold: Duration,
    /// How far a press may travel, in system logical units, and still be a press or a hold instead of a drag, a
    /// scroll or a swipe. The default is 8. A value that is not a number, or below zero, is read as the default.
    pub slop: f32,
    /// How far a touch travels sideways, in system logical units, before a scroll region receives it as a
    /// swipe. The default is 64. A value that is not a number, or not above zero, is read as the default.
    pub swipe: f32,
    /// Horizontal travel must exceed vertical travel times this ratio to scroll
    /// horizontally. Defaults to one (ties are vertical). Larger values favour vertical travel.
    pub scroll_ratio: f32,
    /// Minimum horizontal-to-vertical ratio for a swipe, in addition to its
    /// minimum distance. Defaults to two. Both ratios must be positive and finite.
    pub swipe_ratio: f32,
    /// The longest time between two presses on a `Scene::window_drag` region for the second to toggle the
    /// window's maximised state; `None` leaves a second press an ordinary one. The default is 400 ms.
    pub double_press: Option<Duration>,
}

impl Gestures {
    /// The travel a press is allowed when nothing else is asked.
    pub const SLOP: f32 = 8.;
    /// The sideways travel that makes a swipe when nothing else is asked.
    pub const SWIPE: f32 = 64.;
    /// Default horizontal-to-vertical threshold for scroll direction.
    pub const SCROLL_RATIO: f32 = 1.;
    /// Default horizontal-to-vertical threshold for a swipe.
    pub const SWIPE_RATIO: f32 = 2.;

    /// Rest this long before a press is a hold.
    pub const fn hold(mut self, hold: Duration) -> Self {
        self.hold = hold;
        self
    }
    /// Allow a press this much travel.
    pub const fn slop(mut self, slop: f32) -> Self {
        self.slop = slop;
        self
    }
    /// Call a sideways movement of this length a swipe.
    pub const fn swipe(mut self, swipe: f32) -> Self {
        self.swipe = swipe;
        self
    }
    /// Choose how strongly travel must favour the horizontal scroll axis.
    pub const fn scroll_ratio(mut self, ratio: f32) -> Self {
        self.scroll_ratio = ratio;
        self
    }
    /// Choose how strongly a swipe must favour sideways travel.
    pub const fn swipe_ratio(mut self, ratio: f32) -> Self {
        self.swipe_ratio = ratio;
        self
    }
    /// Read two presses on a caption within this time as one double press, or never with `None`.
    pub const fn double_press(mut self, within: Option<Duration>) -> Self {
        self.double_press = within;
        self
    }
    /// The travel allowed, with a value no press could be measured by replaced by the default.
    pub fn travel(&self) -> f32 {
        if self.slop.is_finite() && self.slop >= 0. {
            self.slop
        } else {
            Self::SLOP
        }
    }
}

impl Gestures {
    /// The sideways travel of a swipe, with a value no swipe could be measured by replaced by the default.
    pub fn swipe_travel(&self) -> f32 {
        positive(self.swipe, Self::SWIPE)
    }

    /// The dominant scroll axis. An invalid ratio uses [`Self::SCROLL_RATIO`].
    pub fn scroll_axis(&self, (dx, dy): (f32, f32)) -> ScrollAxis {
        if dx.abs() > dy.abs() * positive(self.scroll_ratio, Self::SCROLL_RATIO) {
            ScrollAxis::Horizontal
        } else {
            ScrollAxis::Vertical
        }
    }

    /// Whether a displacement satisfies both swipe measures. Invalid threshold
    /// values use [`Self::SWIPE`] and [`Self::SWIPE_RATIO`].
    pub fn is_swipe(&self, (dx, dy): (f32, f32)) -> bool {
        dx.abs() >= self.swipe_travel()
            && dx.abs() > dy.abs() * positive(self.swipe_ratio, Self::SWIPE_RATIO)
    }
}

fn positive(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0. {
        value
    } else {
        fallback
    }
}

impl Default for Gestures {
    fn default() -> Self {
        Self {
            hold: HOLD,
            slop: Self::SLOP,
            swipe: Self::SWIPE,
            scroll_ratio: Self::SCROLL_RATIO,
            swipe_ratio: Self::SWIPE_RATIO,
            double_press: Some(Duration::from_millis(400)),
        }
    }
}

/// The device behind a pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Pointer {
    /// A mouse or touchpad cursor.
    Mouse,
    /// A finger, with the identity the platform gives the contact for as long as it stays down.
    Touch(usize),
    /// A stylus or another tablet tool. It hovers, presses, drags and has buttons as a mouse does, and is one where a
    /// computer is worked from elsewhere: what is not meant for fingers is refused to [`Pointer::Touch`], and not to
    /// everything but [`Pointer::Mouse`].
    Pen,
}

/// Where a hover stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverPhase {
    /// The pointer came over the region.
    Enter,
    /// The pointer moved within the region.
    Move,
    /// The pointer left the region, the region disappeared or the pointer left the window.
    Leave,
}

/// A button of a mouse or a pen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerButton {
    /// The one that presses: the left button unless the system swapped them, the tip of a pen.
    Primary,
    /// The one that asks for a menu: the right button, or the one on the barrel of a pen that does so in the other
    /// programs of the desktop.
    Secondary,
    /// The middle button or the pressed wheel, or the one of a pen that stands for it.
    Middle,
    /// The button at the side that goes back.
    Back,
    /// The button at the side that goes forward.
    Forward,
    /// Any other, by the number the system gives it. The numbers differ between systems.
    Other(u16),
}

/// What a button did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonPhase {
    /// It went down. Returning `true` takes the pointer: until its last button is up, everything the pointer does
    /// comes here, also outside the region, and presses, hovers and scrolls nothing else.
    Down,
    /// The pointer moved with buttons held; `button` is the one held longest.
    Move,
    /// It came up.
    Up,
    /// It will not come up: the window lost the pointer or the keyboard, or the region is gone.
    Cancel,
}

/// One step of a button taken by a region of `Scene::on_buttons`. Every `Down` that was taken is followed by exactly
/// one `Up` or `Cancel` of the same button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonInput {
    /// Which button.
    pub button: PointerButton,
    /// What it did.
    pub phase: ButtonPhase,
    /// Where the pointer is, in scene units.
    pub point: (f32, f32),
    /// The modifier keys held.
    pub modifiers: Modifiers,
    /// One for a single down, two for the second of a double one, and so on: the downs of one button on one target
    /// that follow each other within `Gestures::double_press` and `Gestures::slop`. The same until the button is up.
    pub count: u8,
}

/// Where a two-contact gesture stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GesturePhase {
    /// The gesture began; values are neutral (`scale` 1, `radians` 0).
    Start,
    /// The contacts moved.
    Update,
    /// A contact lifted and the last values stand.
    End,
    /// The gesture was taken away (focus loss, the region disappeared); undo what it previewed.
    Cancel,
}

/// One contact of a touch screen, as the platform reports it, before any gesture is recognised.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Touch {
    /// Identity of the contact, stable from `Start` to `End` or `Cancel` and reused afterwards.
    pub id: usize,
    /// Whether the contact landed, moved, lifted or was taken away.
    pub phase: TouchPhase,
    /// Position in logical scene pixels.
    pub point: (f32, f32),
    /// Time since the host started.
    pub time: Duration,
}

impl Touch {
    /// A contact as a host or a test reports it.
    pub const fn new(id: usize, phase: TouchPhase, point: (f32, f32), time: Duration) -> Self {
        Self {
            id,
            phase,
            point,
            time,
        }
    }
}

/// Where one contact stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPhase {
    /// The contact landed.
    Start,
    /// The contact moved.
    Move,
    /// The contact lifted.
    End,
    /// The platform took the contact away (a system gesture, a palm, focus loss).
    Cancel,
}

/// A state change or an intent for the application, not an editor command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// Text, selection or composition changed. The editor already holds the new state.
    Type,
    /// Request to submit the current value.
    Submit,
    /// Request to cancel editing.
    Cancel,
    /// Request to move to the next item.
    Next,
    /// Request to move to the previous item.
    Previous,
    /// Request to complete the current entry.
    Complete,
    /// Sent before an outside press is dispatched or when the window loses keyboard focus.
    Blur,
    /// The platform keyboard closed without submitting the field.
    Dismiss,
}

/// A drag in system logical units: scene coordinates multiplied by the
/// application zoom, without the system DPI scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    /// Whether capture is being offered, updated or terminated.
    pub phase: DragPhase,
    /// Press origin for Start (even when deferred), current position for Move or End,
    /// and the last known position on cancellation.
    pub point: (f32, f32),
    /// The target's visible, clipped rectangle in the same units as `point`.
    /// It is captured at press and does not change with layout or zoom.
    pub bounds: Rect,
    /// The device that owns the gesture, the same from `Start` to its end.
    pub pointer: Pointer,
    /// Press time for Start, then the update time on the host's input clock. A cancellation
    /// that no input caused (focus loss, the target disappearing) keeps the time of the last update.
    pub time: Duration,
}

impl Drag {
    /// A mouse drag at time zero: what a test of a drag handler starts from. Set [`pointer`](Self::pointer) and
    /// [`time`](Self::time) where the handler reads them.
    pub const fn new(phase: DragPhase, point: (f32, f32), bounds: Rect) -> Self {
        Self {
            phase,
            point,
            bounds,
            pointer: Pointer::Mouse,
            time: Duration::ZERO,
        }
    }
}

/// A drag begins with an offer. Accepted gestures can move and finish by release or cancellation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragPhase {
    /// The target can claim the gesture by accepting this event. A directional
    /// [crate::DragOffer] retains the original press data until the axis is known.
    Start,
    /// Pointer motion while the target owns capture.
    Move,
    /// The captured pointer was released.
    End,
    /// Capture ended without a release.
    Cancel,
}
