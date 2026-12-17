use crate::{Rect, Scene, ScrollAxis};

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
pub(super) enum Hit<A> {
    Pointer(A, DragOffer),
    Control(A, DragOffer),
    Blocked,
}

/// Visual input for one frame. Use a distinct, stable action per control (for
/// example, an enum variant carrying a row ID rather than its current index).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Feedback<A> {
    /// Control under the mouse, or `None` for a miss, shield or pointer-only hit.
    pub hovered: Option<A>,
    /// Control showing a live press, or `None` when no press is highlighted.
    pub pressed: Option<A>,
    /// A visible focus ring is only requested for keyboard navigation.
    pub focused: Option<A>,
}

impl<A> Default for Feedback<A> {
    fn default() -> Self {
        Self {
            hovered: None,
            pressed: None,
            focused: None,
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

    pub(super) fn top(&self, x: f32, y: f32) -> Option<&(crate::clip::Area, Hit<A>)> {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(&self.rounds, x, y))
    }

    /// Register a keyboard and pointer target. For a pointer-only region use `hit`.
    pub fn control(&mut self, bounds: Rect, action: A) {
        self.control_with_drag(bounds, action, DragOffer::Any);
    }

    /// Register a keyboard and pointer target with an explicit drag-offer policy.
    pub fn control_with_drag(&mut self, bounds: Rect, action: A, offer: DragOffer) {
        self.register(bounds, Hit::Control(action, offer));
    }

    /// Register a pointer-only target with an explicit drag-offer policy.
    pub fn hit_with_drag(&mut self, bounds: Rect, action: A, offer: DragOffer) {
        self.register(bounds, Hit::Pointer(action, offer));
    }

    /// The topmost pointer action, visible scene bounds and drag policy, or none
    /// at a shield or miss. The host freezes these together at the press origin.
    pub fn target_with_drag(&self, x: f32, y: f32) -> Option<(A, Rect, DragOffer)> {
        match self.top(x, y)? {
            (area, Hit::Control(a, offer) | Hit::Pointer(a, offer)) => {
                Some((*a, area.bounds, *offer))
            }
            (_, Hit::Blocked) => None,
        }
    }

    /// Return the topmost hit at a logical point only if it is a keyboard control.
    /// A pointer-only hit, shield or miss yields `None`.
    pub fn control_at(&self, x: f32, y: f32) -> Option<A> {
        match self.top(x, y) {
            Some((_, Hit::Control(a, _))) => Some(*a),
            _ => None,
        }
    }

    /// Iterate Tab stops in registration order, including repeated identities.
    pub fn controls(&self) -> impl DoubleEndedIterator<Item = A> + '_ {
        self.hits.iter().filter_map(|(_, hit)| match hit {
            Hit::Control(a, _) => Some(*a),
            _ => None,
        })
    }
}
