//! Routing for regions that ask for more than a press: hover, hold, raw touches and two-contact gestures.
use super::Host;
use crate::{
    input::{Point, PointerKind},
    *,
};
use std::time::Instant;

struct Hold<A> {
    due: Instant,
    owner: PointerKind,
    origin: Point,
    target: A,
}

struct Pinch<A> {
    target: A,
    ids: [usize; 2],
    // Distance between the contacts when the gesture began, and their last direction.
    span: f32,
    angle: f32,
    scale: f32,
    radians: f32,
    center: Point,
}

/// What the regions of `Scene::on_hover`, `on_hold` and `on_gesture` keep between events. An application that
/// registers none never fills it.
pub(super) struct Senses<A> {
    hovering: Option<(A, Point)>,
    hold: Option<Hold<A>>,
    // Contacts that are down and still routed, and contacts that are down and are not.
    contacts: Vec<(usize, Point)>,
    taken: Vec<usize>,
    // Every contact that is down and where it last was: what the application is owed an end for.
    places: Vec<(usize, Point)>,
    pinch: Option<Pinch<A>>,
    // Where the mouse last was during a touchpad gesture: the centre of an end that comes after it left.
    #[cfg(not(target_os = "android"))]
    pad_center: Point,
    #[cfg(not(target_os = "android"))]
    pad_pinch: Option<(A, f32)>,
    #[cfg(not(target_os = "android"))]
    pad_rotate: Option<(A, f32)>,
}

impl<A> Default for Senses<A> {
    fn default() -> Self {
        Self {
            hovering: None,
            hold: None,
            contacts: Vec::new(),
            taken: Vec::new(),
            places: Vec::new(),
            pinch: None,
            #[cfg(not(target_os = "android"))]
            pad_center: (0., 0.),
            #[cfg(not(target_os = "android"))]
            pad_pinch: None,
            #[cfg(not(target_os = "android"))]
            pad_rotate: None,
        }
    }
}

#[cfg(not(target_os = "android"))]
impl<A> Senses<A> {
    /// Whether a contact of a touch screen is down here.
    pub(super) fn touched(&self) -> bool {
        !self.places.is_empty()
    }
}

impl<A> Senses<A> {
    /// When the hold armed here fires, for the host's next wake-up.
    pub(super) fn hold_due(&self) -> Option<Instant> {
        self.hold.as_ref().map(|hold| hold.due)
    }
}

fn span(a: Point, b: Point) -> (f32, f32, Point) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    (
        dx.hypot(dy),
        dy.atan2(dx),
        ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5),
    )
}

impl<T: Render> Host<T> {
    /// Tell the hover region under the mouse or pen what happened. `moved` is false when only the scene changed.
    /// Returns whether the application asked for a frame.
    pub(super) fn hover(&mut self, at: Option<Point>, moved: bool) -> bool {
        if self.own.senses.hovering.is_none() && !self.own.scene.has_senses() {
            return false;
        }
        // A region that took the pointer with its buttons has it for itself.
        let at = at.filter(|_| self.own.buttons.owner().is_none());
        let next = at.and_then(|(x, y)| self.own.scene.hover_target(x, y));
        let mut redraw = false;
        match (self.own.senses.hovering, next) {
            (Some((old, last)), Some(new)) if old == new => {
                let point = at.unwrap_or(last);
                if moved && point != last {
                    self.own.senses.hovering = Some((old, point));
                    redraw = self.app.event(
                        old,
                        Event::Hover {
                            phase: HoverPhase::Move,
                            point,
                        },
                    );
                }
            }
            (old, new) => {
                if let Some((old, point)) = old {
                    redraw |= self.app.event(
                        old,
                        Event::Hover {
                            phase: HoverPhase::Leave,
                            point,
                        },
                    );
                }
                self.own.senses.hovering = new.zip(at);
                if let Some((new, point)) = self.own.senses.hovering {
                    redraw |= self.app.event(
                        new,
                        Event::Hover {
                            phase: HoverPhase::Enter,
                            point,
                        },
                    );
                }
            }
        }
        redraw
    }

    /// A press landed and was not captured: wait for it to rest, if a region there asked.
    pub(super) fn arm_hold(&mut self, owner: PointerKind, origin: Point) {
        self.own.senses.hold = None;
        if self.own.scene.has_senses()
            && let Some(target) = self.own.scene.hold_target(origin.0, origin.1)
        {
            self.own.senses.hold = Some(Hold {
                due: self.now() + self.own.input.tuning.hold,
                owner,
                origin,
                target,
            });
            self.request_redraw();
        }
    }

    /// The pressed pointer moved: a press that travels is not a hold.
    pub(super) fn hold_moved(&mut self, kind: PointerKind, pos: Point) {
        if self.own.senses.hold.as_ref().is_some_and(|hold| {
            hold.owner == kind
                && (hold.origin.0 - pos.0).hypot(hold.origin.1 - pos.1)
                    > self.own.input.tuning.travel()
        }) {
            self.own.senses.hold = None;
        }
    }

    pub(super) fn disarm_hold(&mut self) {
        self.own.senses.hold = None;
    }

    /// Offer the hold once its time has come. Returns whether the application took it.
    pub(super) fn poll_hold(&mut self) -> bool {
        let now = self.now();
        let Some(hold) = self.own.senses.hold.take_if(|hold| hold.due <= now) else {
            return false;
        };
        if self.own.input.owner() != Some(hold.owner) || !self.own.scene.senses(hold.target) {
            return false;
        }
        let taken = self
            .app
            .event(hold.target, Event::Hold { point: hold.origin });
        if taken {
            // The contact stays down but presses, scrolls and swipes nothing more.
            self.own.input.suppress_tap(false);
            self.own.input.kinetic = Default::default();
        }
        taken
    }

    fn gesture(&mut self, pinch: &Pinch<T::Action>, phase: GesturePhase) -> bool {
        let pinched = self.app.event(
            pinch.target,
            Event::Pinch {
                phase,
                scale: pinch.scale,
                center: pinch.center,
            },
        );
        let turned = self.app.event(
            pinch.target,
            Event::Rotate {
                phase,
                radians: pinch.radians,
                center: pinch.center,
            },
        );
        pinched || turned
    }

    /// Where a contact that is down last was, or `None` for one that is not down.
    #[cfg(not(target_os = "android"))]
    pub(super) fn touch_place(&self, id: usize) -> Option<Point> {
        let place = self.own.senses.places.iter().find(|place| place.0 == id)?;
        Some(place.1)
    }

    /// One contact of a touch screen changed. Returns whether it is spoken for (the application took it, or it
    /// belongs to a two-contact gesture): the caller then routes no press, move or release from it.
    ///
    /// The application sees each contact begin once and end once: a platform that repeats a contact that has not
    /// moved, or reports one it never said went down, is not passed on.
    pub(super) fn touch(&mut self, id: usize, phase: TouchPhase, pos: Point) -> bool {
        let places = &mut self.own.senses.places;
        let known = places.iter().position(|place| place.0 == id);
        match (phase, known) {
            (TouchPhase::Start, Some(at)) => places[at].1 = pos,
            (TouchPhase::Start, None) => places.push((id, pos)),
            (TouchPhase::Move, Some(at)) if places[at].1 != pos => places[at].1 = pos,
            (TouchPhase::Move, Some(_)) => {
                return self.own.senses.taken.contains(&id)
                    || self
                        .own
                        .senses
                        .pinch
                        .as_ref()
                        .is_some_and(|pinch| pinch.ids.contains(&id));
            }
            (TouchPhase::End | TouchPhase::Cancel, Some(at)) => {
                places.swap_remove(at);
            }
            (TouchPhase::Move | TouchPhase::End | TouchPhase::Cancel, None) => return false,
        }
        let time = self.now().saturating_duration_since(self.origin);
        let ended = matches!(phase, TouchPhase::End | TouchPhase::Cancel);
        let answer = self.app.touch(&Touch::new(id, phase, pos, time));
        if answer {
            self.request_redraw();
        }
        if phase == TouchPhase::Start {
            self.own.senses.taken.retain(|t| *t != id);
            self.own.senses.contacts.retain(|c| c.0 != id);
            if answer {
                self.own.senses.taken.push(id);
            }
        }
        if self.own.senses.taken.contains(&id) {
            if ended {
                self.own.senses.taken.retain(|t| *t != id);
            }
            return true;
        }
        match phase {
            TouchPhase::Start => self.own.senses.contacts.push((id, pos)),
            TouchPhase::Move => {
                if let Some(contact) = self.own.senses.contacts.iter_mut().find(|c| c.0 == id) {
                    contact.1 = pos;
                }
            }
            TouchPhase::End | TouchPhase::Cancel => self.own.senses.contacts.retain(|c| c.0 != id),
        }
        if let Some(mut pinch) = self.own.senses.pinch.take() {
            if !pinch.ids.contains(&id) {
                // A third contact joins nothing and presses nothing.
                self.own.senses.pinch = Some(pinch);
                if !ended {
                    self.own.senses.contacts.retain(|c| c.0 != id);
                    self.own.senses.taken.push(id);
                }
                return true;
            }
            if ended {
                // The contact that stays down is spent: it must not turn into a press.
                let other = pinch.ids[usize::from(pinch.ids[0] == id)];
                if self.own.senses.contacts.iter().any(|c| c.0 == other) {
                    self.own.senses.contacts.retain(|c| c.0 != other);
                    self.own.senses.taken.push(other);
                }
                let phase = if phase == TouchPhase::Cancel {
                    GesturePhase::Cancel
                } else {
                    GesturePhase::End
                };
                if self.gesture(&pinch, phase) {
                    self.request_redraw();
                }
                return true;
            }
            let at = |id: usize| {
                self.own
                    .senses
                    .contacts
                    .iter()
                    .find(|c| c.0 == id)
                    .map(|c| c.1)
            };
            if let (Some(a), Some(b)) = (at(pinch.ids[0]), at(pinch.ids[1])) {
                let (distance, angle, center) = span(a, b);
                let turn = angle - pinch.angle;
                // The direction wraps at half a turn; the gesture does not.
                let turn = turn - std::f32::consts::TAU * (turn / std::f32::consts::TAU).round();
                pinch.scale = distance / pinch.span;
                pinch.radians += turn;
                pinch.angle = angle;
                pinch.center = center;
                if self.gesture(&pinch, GesturePhase::Update) {
                    self.request_redraw();
                }
            }
            self.own.senses.pinch = Some(pinch);
            return true;
        }
        if phase == TouchPhase::Start
            && let [a, b] = self.own.senses.contacts[..]
            && self.own.scene.has_senses()
        {
            let (distance, angle, center) = span(a.1, b.1);
            if let Some(target) = self.own.scene.gesture_target(center.0, center.1) {
                // Whatever the first contact began is over: it neither activates, drags nor scrolls.
                let cancelled = self.cancel_capture();
                self.own.input.cancel_press();
                self.own.senses.hold = None;
                if let Some((_, editor)) = self.scene_editor() {
                    editor.release_pointer();
                }
                let pinch = Pinch {
                    target,
                    ids: [a.0, b.0],
                    span: distance.max(1.),
                    angle,
                    scale: 1.,
                    radians: 0.,
                    center,
                };
                if self.gesture(&pinch, GesturePhase::Start) || cancelled {
                    self.request_redraw();
                }
                self.refresh_feedback();
                self.own.senses.pinch = Some(pinch);
                return true;
            }
        }
        false
    }

    /// The contacts one platform event reports, all in the same phase: a move names every contact that is down, a
    /// start or an end the one that changed. Returns whether the contact that owns the pointer stream (`owner`,
    /// or the one that changed when nothing owns it yet) was taken, so that the caller routes nothing from it.
    #[cfg(any(test, target_os = "android"))]
    pub(super) fn touches(
        &mut self,
        phase: TouchPhase,
        contacts: &[(usize, Point)],
        owner: Option<PointerKind>,
    ) -> bool {
        let mut taken = false;
        for &(id, pos) in contacts {
            let answer = self.touch(id, phase, pos);
            let owns = match owner {
                Some(PointerKind::Touch(finger)) => finger == id,
                Some(_) => false,
                None => true,
            };
            taken |= answer && owns;
        }
        taken
    }

    /// A touchpad pinch or rotation as the platform recognises it. `change` is the relative growth for a pinch
    /// (`0.1` is a tenth larger) and radians, clockwise, for a rotation.
    #[cfg(not(target_os = "android"))]
    pub(super) fn pad_gesture(&mut self, rotate: bool, phase: GesturePhase, change: f32) -> bool {
        let ended = matches!(phase, GesturePhase::End | GesturePhase::Cancel);
        let center = match self.own.input.mouse {
            Some(center) => {
                self.own.senses.pad_center = center;
                center
            }
            None if ended => self.own.senses.pad_center,
            None => return false,
        };
        let slot = if rotate {
            &mut self.own.senses.pad_rotate
        } else {
            &mut self.own.senses.pad_pinch
        };
        let neutral = if rotate { 0. } else { 1. };
        if phase == GesturePhase::Start {
            *slot = self
                .own
                .scene
                .gesture_target(center.0, center.1)
                .map(|target| (target, neutral));
        }
        let Some((target, value)) = (if ended { slot.take() } else { *slot }) else {
            return false;
        };
        let value = match (phase, rotate) {
            (GesturePhase::Update, true) => value + change,
            (GesturePhase::Update, false) => value * (1. + change),
            _ => value,
        };
        if phase == GesturePhase::Update {
            *slot = Some((target, value));
        }
        self.app.event(
            target,
            if rotate {
                Event::Rotate {
                    phase,
                    radians: value,
                    center,
                }
            } else {
                Event::Pinch {
                    phase,
                    scale: value,
                    center,
                }
            },
        )
    }

    /// Input was reset (focus loss, a resize, a detached surface): end what these regions had in flight.
    pub(super) fn cancel_senses(&mut self) -> bool {
        let mut redraw = self.hover(None, false);
        self.own.senses.hold = None;
        self.own.senses.contacts.clear();
        self.own.senses.taken.clear();
        if let Some(pinch) = self.own.senses.pinch.take() {
            redraw |= self.gesture(&pinch, GesturePhase::Cancel);
        }
        // The contacts are still on the glass, but nothing follows them from here: each one the application was
        // told began is told it was cancelled, and what the platform says of it later is not passed on.
        let time = self.now().saturating_duration_since(self.origin);
        for (id, point) in std::mem::take(&mut self.own.senses.places) {
            redraw |= self
                .app
                .touch(&Touch::new(id, TouchPhase::Cancel, point, time));
        }
        #[cfg(not(target_os = "android"))]
        for rotate in [false, true] {
            redraw |= self.pad_gesture(rotate, GesturePhase::Cancel, 0.);
        }
        redraw
    }

    /// The scene was recomposed: a hover or a gesture whose region is gone ends.
    pub(super) fn reconcile_senses(&mut self) -> bool {
        // A region painted under a resting pointer is entered, and one no longer painted is left, without motion.
        let mut redraw = self.hover(self.own.input.over(), false);
        if let Some(pinch) = self
            .own
            .senses
            .pinch
            .take_if(|pinch| !self.own.scene.senses(pinch.target))
        {
            // Its contacts stay spoken for until they lift.
            for id in pinch.ids {
                if self.own.senses.contacts.iter().any(|c| c.0 == id) {
                    self.own.senses.contacts.retain(|c| c.0 != id);
                    self.own.senses.taken.push(id);
                }
            }
            redraw |= self.gesture(&pinch, GesturePhase::Cancel);
        }
        redraw
    }
}
