use crate::{Pointer, Rect, Scene, ScrollAxis};

/// When the winning pointer target gets first refusal of a drag. A directional
/// offer uses the same press-time [crate::Gestures] and axis lock as scrolling.
/// A directional target accepts a stationary tap on release; a declined offer
/// leaves the original scroll displacement intact, with no second slop deduction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DragOffer {
    /// Offer on press, without waiting for motion. Used by [Scene::control] and [Scene::hit].
    #[default]
    Any,
    /// Offer only if travel first crosses the slop on this axis, before a matching scroll region.
    Axis(ScrollAxis),
    /// As [Self::Axis], but yield when a scroll region of this axis covers the origin.
    Unclaimed(ScrollAxis),
    /// Keep a temporarily busy control in the keyboard order, but let pointer
    /// travel scroll its ancestors without activating or capturing this target.
    ScrollOnly,
}

// A blocked rectangle shields pointer and wheel input without joining the tab order.
#[derive(Clone, Copy)]
pub(super) enum Hit<A> {
    Pointer(A, DragOffer),
    Control(A, DragOffer, bool),
    Blocked,
    /// A window inside, which [`Scene::window_at`] finds.
    Window,
}

/// A pointer hit, resolved for one input device at a point in the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerTarget<A> {
    /// Application identity.
    pub action: A,
    /// Visible, clipped bounds in root scene coordinates.
    pub bounds: Rect,
    /// When to offer capture to this target.
    pub offer: DragOffer,
    /// Whether this target is also a keyboard stop.
    pub control: bool,
}

/// Visual input for one frame. Use a distinct, stable action per control (for
/// example, an enum variant carrying a row ID rather than its current index).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Feedback<A> {
    /// Control under the mouse or a pen, whichever moved last, or `None` for a miss, shield or pointer-only hit.
    pub hovered: Option<A>,
    /// Control showing a live press, or `None` when no press is highlighted.
    pub pressed: Option<A>,
    /// A visible focus ring is only requested for keyboard navigation.
    pub focused: Option<A>,
    /// Whether the window of this frame has the keyboard. A caret can be hollow while it has not, and what is selected
    /// pale.
    pub window_focused: bool,
}

impl<A> Default for Feedback<A> {
    fn default() -> Self {
        Self {
            hovered: None,
            pressed: None,
            focused: None,
            window_focused: false,
        }
    }
}

impl<A: Copy> Scene<A> {
    pub(super) fn register(&mut self, bounds: Rect, hit: Hit<A>) {
        if let Some(visible) = self.area(bounds) {
            if matches!(hit, Hit::Blocked) {
                self.scrolls.push((visible, None));
            }
            self.hits.push((visible, hit));
        }
    }

    /// Resolve a primary pointer, skipping controls that pass this device through.
    /// A shield stops the lookup for every device.
    pub fn pointer_target(&self, pointer: Pointer, x: f32, y: f32) -> Option<PointerTarget<A>> {
        let touch = matches!(pointer, Pointer::Touch(_));
        let (area, hit) = self.hits.iter().rev().find(|(r, hit)| {
            !(touch && matches!(hit, Hit::Control(_, _, false))) && r.contains(&self.rounds, x, y)
        })?;
        let (action, offer, control) = match hit {
            Hit::Control(a, offer, _) => (*a, *offer, true),
            Hit::Pointer(a, offer) => (*a, *offer, false),
            Hit::Blocked | Hit::Window => return None,
        };
        Some(PointerTarget {
            action,
            bounds: area.bounds,
            offer,
            control,
        })
    }

    /// Register a keyboard and pointer target. For a pointer-only region use `hit`.
    pub fn control(&mut self, bounds: Rect, action: A) {
        self.control_with_drag(bounds, action, DragOffer::Any);
    }

    /// Register a keyboard and pointer target with an explicit drag-offer policy.
    pub fn control_with_drag(&mut self, bounds: Rect, action: A, offer: DragOffer) {
        self.register(bounds, Hit::Control(action, offer, true));
    }

    /// Register a pointer-only target with an explicit drag-offer policy.
    pub fn hit_with_drag(&mut self, bounds: Rect, action: A, offer: DragOffer) {
        self.register(bounds, Hit::Pointer(action, offer));
    }

    /// The topmost pointer action, visible scene bounds and drag policy, or none
    /// at a shield or miss. The host freezes these together at the press origin.
    pub fn target_with_drag(&self, x: f32, y: f32) -> Option<(A, Rect, DragOffer)> {
        self.pointer_target(Pointer::Mouse, x, y)
            .map(|p| (p.action, p.bounds, p.offer))
    }

    /// Return the topmost hit at a logical point only if it is a keyboard control.
    /// A pointer-only hit, shield or miss yields `None`.
    pub fn control_at(&self, x: f32, y: f32) -> Option<A> {
        self.pointer_target(Pointer::Mouse, x, y)
            .filter(|p| p.control)
            .map(|p| p.action)
    }

    /// Iterate Tab stops in registration order, including repeated identities. A [window inside](Self::window) is one,
    /// by its own identity.
    pub fn controls(&self) -> impl DoubleEndedIterator<Item = A> + '_ {
        let hits = self.hits.iter().enumerate();
        hits.filter_map(|(at, (_, hit))| match hit {
            Hit::Control(a, _, _) => Some(*a),
            Hit::Window => self.window_stop(at).map(|one| one.id),
            _ => None,
        })
    }
}
