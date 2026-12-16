use crate::{Rect, Scene};

// A blocked rectangle shields pointer and wheel input without joining the tab order.
pub(super) enum Hit<A> {
    Pointer(A),
    Control(A),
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
        let visible = self.clip.intersect(bounds);
        if visible.w > 0. && visible.h > 0. {
            if matches!(hit, Hit::Blocked) {
                self.scrolls.push((visible, None));
            }
            self.hits.push((visible, hit));
        }
    }

    pub(super) fn top(&self, x: f32, y: f32) -> Option<&(Rect, Hit<A>)> {
        self.hits.iter().rev().find(|(r, _)| r.contains(x, y))
    }

    /// Register a keyboard and pointer target. For a pointer-only region use `hit`.
    pub fn control(&mut self, bounds: Rect, action: A) {
        self.register(bounds, Hit::Control(action));
    }

    /// Return the topmost hit at a logical point only if it is a keyboard control.
    /// A pointer-only hit, shield or miss yields `None`.
    pub fn control_at(&self, x: f32, y: f32) -> Option<A> {
        match self.top(x, y) {
            Some((_, Hit::Control(a))) => Some(*a),
            _ => None,
        }
    }

    /// Iterate Tab stops in registration order, including repeated identities.
    pub fn controls(&self) -> impl DoubleEndedIterator<Item = A> + '_ {
        self.hits.iter().filter_map(|(_, hit)| match hit {
            Hit::Control(a) => Some(*a),
            _ => None,
        })
    }
}
