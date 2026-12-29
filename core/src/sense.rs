//! Regions that ask for more than a press: wheel, hover, hold, two-contact gestures, a cursor, moving the window.
use crate::{Radii, Rect, Scene, control::Hit};

/// The pointer shape a region asks for while the mouse or a pen is over it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Cursor {
    /// The platform's arrow.
    #[default]
    Default,
    /// The hand over something that activates.
    Pointer,
    /// The beam over editable or selectable text.
    Text,
    /// An open hand: this can be picked up.
    Grab,
    /// A closed hand: this is being moved.
    Grabbing,
    /// Four arrows: this moves freely.
    Move,
    /// This cannot be done here.
    NotAllowed,
    /// A precise selection.
    Crosshair,
    /// The application is busy and takes no input.
    Wait,
    /// The application is busy and still takes input.
    Progress,
    /// Help is available.
    Help,
    /// A boundary that moves left and right.
    ResizeHorizontal,
    /// A boundary that moves up and down.
    ResizeVertical,
    /// A corner that moves along the falling diagonal (top left, bottom right).
    ResizeFalling,
    /// A corner that moves along the rising diagonal (top right, bottom left).
    ResizeRising,
}

#[derive(Clone, Copy)]
pub(super) enum Sense<A> {
    Wheel(A),
    Hover(A),
    Hold(A),
    Buttons(A),
    Gesture(A),
    Carry(A),
    Cursor(Cursor),
    WindowDrag,
}

impl<A: Copy> Scene<A> {
    fn sense(&mut self, area: Rect, sense: Sense<A>) {
        if let Some(visible) = self.area(area) {
            self.senses.push((visible, self.hits.len(), sense));
        }
    }

    // The topmost region of one kind at a point, unless a shield or a window painted after it covers the point.
    fn sensed<R>(&self, x: f32, y: f32, pick: impl Fn(&Sense<A>) -> Option<R>) -> Option<R> {
        self.sensed_under(x, y, |hit| matches!(hit, Hit::Blocked | Hit::Window), pick)
    }

    // The same, saying what covers it. What a window inside has no use for, the scene is asked for as well.
    fn sensed_under<R>(
        &self,
        x: f32,
        y: f32,
        covers: impl Fn(&Hit<A>) -> bool,
        pick: impl Fn(&Sense<A>) -> Option<R>,
    ) -> Option<R> {
        let (_, stamp, found) = self.senses.iter().rev().find_map(|(r, stamp, s)| {
            r.contains(&self.rounds, x, y)
                .then(|| pick(s))
                .flatten()
                .map(|v| (r, *stamp, v))
        })?;
        let later = self.hits.get(stamp..).unwrap_or_default();
        (!later
            .iter()
            .any(|(r, hit)| covers(hit) && r.contains(&self.rounds, x, y)))
        .then_some(found)
    }

    /// Offer the wheel over `area` to `action` as [`Event::Wheel`](crate::Event::Wheel), with the pointer position
    /// and both axes, before any scroll region. The topmost such region under the pointer is asked; if it declines,
    /// the scroll region under the pointer scrolls as usual.
    pub fn on_wheel(&mut self, area: Rect, action: A) {
        self.sense(area, Sense::Wheel(action));
    }

    /// Report the mouse or pen entering, moving within and leaving `area` to `action` as
    /// [`Event::Hover`](crate::Event::Hover). It is independent of [`Feedback::hovered`](crate::Feedback), which
    /// needs no registration and carries no position.
    pub fn on_hover(&mut self, area: Rect, action: A) {
        self.sense(area, Sense::Hover(action));
    }

    /// Offer a press that rests on `area` for [`Gestures::hold`](crate::Gestures::hold) to `action` as
    /// [`Event::Hold`](crate::Event::Hold). Presses elsewhere keep their timing: nothing waits for a hold that no
    /// region asked for.
    pub fn on_hold(&mut self, area: Rect, action: A) {
        self.sense(area, Sense::Hold(action));
    }

    /// Offer every button of a mouse or a pen that goes down over `area` to `action` as
    /// [`Event::Button`](crate::Event::Button), with its position, the modifiers and the number of downs in a row.
    /// It is for content that has a meaning of its own for buttons: a canvas, a map, a view of another program. A
    /// control asks for a press. Touch presses, scrolls and drags as everywhere.
    pub fn on_buttons(&mut self, area: Rect, action: A) {
        self.sense(area, Sense::Buttons(action));
    }

    /// Report two-contact gestures whose midpoint starts over `area` to `action` as
    /// [`Event::Pinch`](crate::Event::Pinch) and [`Event::Rotate`](crate::Event::Rotate). While the gesture runs,
    /// neither contact presses, drags or scrolls.
    pub fn on_gesture(&mut self, area: Rect, action: A) {
        self.sense(area, Sense::Gesture(action));
    }

    /// Name `area` as a place where what the application carries can be put down. While something is carried over it,
    /// `action` is told so as [`Event::Carry`](crate::Event::Carry), and its answer says whether it would be taken
    /// there.
    pub fn on_carry(&mut self, area: Rect, action: A) {
        self.sense(area, Sense::Carry(action));
    }

    /// Ask for `cursor` while the mouse or a pen is over `area`; the topmost such region wins. Where none is registered
    /// the platform's arrow shows.
    pub fn cursor(&mut self, area: Rect, cursor: Cursor) {
        self.sense(area, Sense::Cursor(cursor));
    }

    /// Let a press-drag on `area` move the window, and a double press toggle its maximised state: a caption the
    /// application paints. Controls and hits painted after the region keep their input; the region wins over what
    /// was painted before it. A window without a movable frame (Android, a headless host) ignores it.
    pub fn window_drag(&mut self, area: Rect) {
        self.sense(area, Sense::WindowDrag);
    }

    /// Let the outer `border` logical scene pixels of an undecorated window resize it, with the matching cursor. They lie
    /// above all that is shown there, a [window](Self::window) included.
    /// The largest request of the frame stands; `0.` (the default) asks for none. The side with which an attached window
    /// stands at its parent is no such edge: it cannot go anywhere by itself. What is registered there is the
    /// application's, for one that sizes the two against each other.
    pub fn window_resize(&mut self, border: f32) {
        if border.is_finite() {
            self.window_border = self.window_border.max(border);
        }
    }

    /// The resize border asked for this frame with [`window_resize`](Self::window_resize), in logical scene pixels.
    pub fn window_border(&self) -> f32 {
        self.window_border
    }

    /// Whether a press at the point moves the window: a [`window_drag`](Self::window_drag) region with no target
    /// or shield painted after it there.
    pub fn window_drag_at(&self, x: f32, y: f32) -> bool {
        self.senses.iter().rev().any(|(r, stamp, sense)| {
            matches!(sense, Sense::WindowDrag)
                && r.contains(&self.rounds, x, y)
                && !self
                    .hits
                    .get(*stamp..)
                    .unwrap_or_default()
                    .iter()
                    .any(|(r, _)| r.contains(&self.rounds, x, y))
        })
    }

    /// The target that is offered the wheel at a logical point, if any.
    pub fn wheel_target(&self, x: f32, y: f32) -> Option<A> {
        let shield = |hit: &Hit<A>| matches!(hit, Hit::Blocked);
        self.sensed_under(x, y, shield, |s| match s {
            Sense::Wheel(a) => Some(*a),
            _ => None,
        })
    }

    /// The target that is told about a hover at a logical point, if any.
    pub fn hover_target(&self, x: f32, y: f32) -> Option<A> {
        self.sensed(x, y, |s| match s {
            Sense::Hover(a) => Some(*a),
            _ => None,
        })
    }

    /// The target that is offered a hold at a logical point, if any.
    pub fn hold_target(&self, x: f32, y: f32) -> Option<A> {
        self.sensed(x, y, |s| match s {
            Sense::Hold(a) => Some(*a),
            _ => None,
        })
    }

    /// The target that is offered every button of a mouse or a pen at a logical point, if any.
    pub fn button_target(&self, x: f32, y: f32) -> Option<A> {
        self.sensed(x, y, |s| match s {
            Sense::Buttons(a) => Some(*a),
            _ => None,
        })
    }

    /// Whether the frame still has a visible region of `on_buttons` for `action`.
    pub fn has_button_target(&self, action: A) -> bool
    where
        A: Eq,
    {
        self.senses
            .iter()
            .any(|(_, _, s)| matches!(s, Sense::Buttons(a) if *a == action))
    }

    /// The target that is told about two-contact gestures at a logical point, if any.
    pub fn gesture_target(&self, x: f32, y: f32) -> Option<A> {
        self.sensed(x, y, |s| match s {
            Sense::Gesture(a) => Some(*a),
            _ => None,
        })
    }

    /// The target that is told what is carried over a logical point, if any.
    pub fn carry_target(&self, x: f32, y: f32) -> Option<A> {
        let shield = |hit: &Hit<A>| matches!(hit, Hit::Blocked);
        self.sensed_under(x, y, shield, |s| match s {
            Sense::Carry(a) => Some(*a),
            _ => None,
        })
    }

    /// The cursor asked for at a logical point, if any region asked.
    pub fn cursor_at(&self, x: f32, y: f32) -> Option<Cursor> {
        self.sensed(x, y, |s| match s {
            Sense::Cursor(c) => Some(*c),
            _ => None,
        })
    }

    /// Whether `action` still has a region of the kind that keeps a hover or a gesture alive.
    pub fn senses(&self, action: A) -> bool
    where
        A: Eq,
    {
        self.senses.iter().any(|(_, _, sense)| {
            matches!(sense, Sense::Wheel(a) | Sense::Hover(a) | Sense::Hold(a) | Sense::Gesture(a) if *a == action)
        })
    }

    /// Whether the frame registered anything a pointer can reach: a target, a scroll region, a shield or a region of
    /// this module.
    pub fn has_targets(&self) -> bool {
        !(self.hits.is_empty() && self.scrolls.is_empty() && self.senses.is_empty())
    }

    /// Whether the frame registered any region of this module: hosts skip the lookups when none did.
    pub fn has_senses(&self) -> bool {
        !self.senses.is_empty()
    }

    // Shields and modal layers drop what they cover. Regions that move the window stay, placed under everything
    // registered from here on, so a caption keeps moving the window where the layer above leaves it bare.
    pub(super) fn clear_senses(&mut self, from: usize, hits: usize) {
        let mut keep = from;
        for i in from..self.senses.len() {
            if matches!(self.senses[i].2, Sense::WindowDrag) {
                let mut region = self.senses[i];
                region.1 = hits;
                self.senses[keep] = region;
                keep += 1;
            }
        }
        self.senses.truncate(keep);
    }
}

impl<A> Scene<A> {
    /// Cut the window to a rectangle with corners of this radius, or of these four clockwise from the top left, in
    /// logical scene pixels: what the frame painted outside the outline is cleared, and what is behind the window shows
    /// there. `0.` keeps a corner square, as one that stands against another window is best left.
    ///
    /// The cut is made only where the window can be seen through: it was opened as a transparent window and its
    /// presenter composites alpha on this platform. Everywhere else the frame stays exactly as painted, so paint
    /// the corners with what an uncut window should show. A frame that does not call this is not cut; the last
    /// call of a frame stands. A window that fills the screen has no corners to round: leave the call out then. One
    /// that stands [inside](Self::window) another is cut there.
    pub fn window_outline(&mut self, radii: impl Into<Radii>) {
        let radii = radii.into().0;
        if radii.into_iter().all(f32::is_finite) {
            self.window_outline = Some(Radii(radii.map(|radius| radius.max(0.))));
        }
    }

    /// The corner radii asked for this frame with [`window_outline`](Self::window_outline), in logical scene
    /// pixels; `None` when the frame asked for no cut.
    pub fn window_outline_radii(&self) -> Option<Radii> {
        self.window_outline
    }

    /// The colour of the window wherever this frame paints nothing: under what the scene leaves uncovered, and
    /// around its bounds where the surface is larger than the content (an Android window lies under the status
    /// and navigation bars). Black until a frame says otherwise; the last call of a frame decides. A window that stands
    /// [inside](Self::window) another shows what is under it there, until a frame says otherwise.
    pub fn window_backdrop(&mut self, color: u32) {
        self.window_backdrop = Some(color & 0x00ff_ffff);
    }

    /// The colour asked for this frame with [`window_backdrop`](Self::window_backdrop).
    pub fn window_backdrop_color(&self) -> u32 {
        self.window_backdrop.unwrap_or(0)
    }
}
