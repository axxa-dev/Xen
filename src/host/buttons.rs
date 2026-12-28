//! Regions that take every button of a mouse or a pen (D-0046).
use super::Host;
use crate::{
    input::{Point, PointerKind},
    *,
};
use std::time::Instant;

/// A pointer a region took: it is the region's until its last button is up.
struct Held<A> {
    target: A,
    owner: PointerKind,
    // In the order they went down, each with its count.
    buttons: Vec<(PointerButton, u8)>,
    point: Point,
}

struct Down<A> {
    target: A,
    button: PointerButton,
    at: Instant,
    point: Point,
    count: u8,
}

pub(super) struct Buttons<A> {
    held: Option<Held<A>>,
    last: Option<Down<A>>,
}
impl<A> Default for Buttons<A> {
    fn default() -> Self {
        Self {
            held: None,
            last: None,
        }
    }
}
impl<A> Buttons<A> {
    pub fn owner(&self) -> Option<PointerKind> {
        self.held.as_ref().map(|held| held.owner)
    }
}

impl<T: Render> Host<T> {
    /// A button changed. Returns whether it was a region's of `Scene::on_buttons`, so that it means nothing else.
    pub(super) fn button(
        &mut self,
        kind: PointerKind,
        button: PointerButton,
        pressed: bool,
        point: Point,
    ) -> bool {
        if let Some(held) = &mut self.own.buttons.held {
            // Another pointer waits, as it does for a drag.
            if held.owner != kind {
                return true;
            }
            let target = held.target;
            held.point = point;
            let known = held.buttons.iter().position(|(b, _)| *b == button);
            match (pressed, known) {
                (true, None) => {
                    let count = self.counted(target, button, point);
                    if let Some(held) = &mut self.own.buttons.held {
                        held.buttons.push((button, count));
                    }
                    self.tell(target, button, ButtonPhase::Down, point, count);
                }
                (false, Some(at)) => {
                    let (_, count) = held.buttons.remove(at);
                    let last = held.buttons.is_empty();
                    if last {
                        self.own.buttons.held = None;
                    }
                    self.tell(target, button, ButtonPhase::Up, point, count);
                    if last {
                        self.rest(kind, point);
                    }
                }
                _ => {}
            }
            return true;
        }
        if !pressed
            || matches!(kind, PointerKind::Touch(_))
            || !self.own.scene.has_senses()
            || self.pointer_owner().is_some()
        {
            return false;
        }
        let Some(target) = self.own.scene.button_target(point.0, point.1) else {
            return false;
        };
        let count = self.counted(target, button, point);
        if !self.tell(target, button, ButtonPhase::Down, point, count) {
            return false;
        }
        self.own.buttons.held = Some(Held {
            target,
            owner: kind,
            buttons: vec![(button, count)],
            point,
        });
        // What was under the pointer is told that the pointer went to another.
        self.hover(None, true);
        true
    }

    /// The pointer moved. Returns whether a region holds it.
    pub(super) fn button_moved(&mut self, kind: PointerKind, point: Point) -> bool {
        let Some(held) = &mut self.own.buttons.held else {
            return false;
        };
        if held.owner == kind && held.point != point {
            held.point = point;
            let target = held.target;
            if let Some(&(button, count)) = held.buttons.first() {
                self.tell(target, button, ButtonPhase::Move, point, count);
            }
        }
        true
    }

    /// Ends what a region holds, one `Cancel` for each button. Returns whether the application asked for a frame.
    pub(super) fn cancel_buttons(&mut self) -> bool {
        let Some(held) = self.own.buttons.held.take() else {
            return false;
        };
        let mut redraw = false;
        for (button, count) in held.buttons {
            redraw |= self.tell(held.target, button, ButtonPhase::Cancel, held.point, count);
        }
        redraw
    }

    /// Cancels a pointer whose region the frame no longer has.
    pub(super) fn reconcile_buttons(&mut self) -> bool {
        self.own
            .buttons
            .held
            .as_ref()
            .is_some_and(|held| !self.own.scene.has_button_target(held.target))
            && self.cancel_buttons()
    }

    fn counted(&mut self, target: T::Action, button: PointerButton, point: Point) -> u8 {
        let now = self.now();
        let tuning = self.app.gestures();
        let count = match &self.own.buttons.last {
            Some(last)
                if last.target == target
                    && last.button == button
                    && tuning
                        .double_press
                        .is_some_and(|within| now.saturating_duration_since(last.at) < within)
                    && (point.0 - last.point.0).hypot(point.1 - last.point.1)
                        <= tuning.travel() =>
            {
                last.count.saturating_add(1)
            }
            _ => 1,
        };
        self.own.buttons.last = Some(Down {
            target,
            button,
            at: now,
            point,
            count,
        });
        count
    }

    fn tell(
        &mut self,
        target: T::Action,
        button: PointerButton,
        phase: ButtonPhase,
        point: Point,
        count: u8,
    ) -> bool {
        let taken = self.app.event(
            target,
            Event::Button(ButtonInput {
                button,
                phase,
                point,
                modifiers: self.own.input.modifiers,
                count,
            }),
        );
        if taken {
            self.request_redraw();
        }
        taken
    }

    /// The pointer is everybody's again, where it stands now.
    fn rest(&mut self, kind: PointerKind, point: Point) {
        if kind == PointerKind::Mouse {
            self.own.input.mouse = Some(point);
        }
        self.hover(self.own.input.mouse, true);
        self.refresh_feedback();
    }
}
