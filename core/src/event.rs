use crate::{Rect, Scroll};

/// Input delivered to one application-defined target.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Event {
    /// Activation by a completed tap, click or keyboard command.
    Press,
    /// Vertical movement or navigation addressed to a scroll region.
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
    /// Current pointer position, or the last known position on cancellation.
    pub point: (f32, f32),
    /// The target's visible, clipped rectangle in the same units as `point`.
    /// It is captured at press and does not change with layout or zoom.
    pub bounds: Rect,
}

/// A drag begins with an offer. Accepted gestures can move and finish by release or cancellation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragPhase {
    /// The target can claim the gesture by accepting this event.
    Start,
    /// Pointer motion while the target owns capture.
    Move,
    /// The captured pointer was released.
    End,
    /// Capture ended without a release.
    Cancel,
}
