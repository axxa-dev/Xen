//! What a person does with the frame a window paints itself, where the window belongs to another (D-0056).
//!
//! The system moves and sizes what stands alone. A child is held by the host: it follows the pointer and asks the
//! application, which says where the window goes.
use super::{Host, Interaction, Own};
use crate::{
    DragPhase, Pulled, Rect, Render, ResizeEdge, WindowCommand,
    input::{Point, PointerKind},
    window::Stand,
};

/// A person holds a window by the frame it paints itself, and the window has a parent.
#[derive(Clone, Copy)]
pub(super) struct Pull {
    owner: PointerKind,
    /// Where the pointer went down and where it is, in the units of the window's own scene.
    origin: Point,
    at: Point,
    /// The edge, or the caption if it is none.
    edge: Option<ResizeEdge>,
    /// Where the window stood then in the units of its parent's scene, and how many of those one of its own system
    /// units is.
    from: Rect,
    scale: f32,
    /// How many of its own system units one of its scene is.
    zoom: f32,
    /// The pointer left its place.
    moves: bool,
    /// The application took the drag for something of its own.
    taken: bool,
    /// The bounds it was last told.
    told: Rect,
}

impl<T: Render> Host<T> {
    /// A window that has a parent is held by the frame it paints itself: by its caption or by an edge. Returns whether
    /// the event was that, and means nothing else.
    pub(super) fn pulls(&mut self, event: &Interaction<T::Action>) -> bool {
        // A place that only mirrors it does not move with it, and is no frame to hold.
        if !self.own.has_parent() || self.own.beside.is_some() || self.own.hand.mirrored {
            return false;
        }
        let holds = |own: &Own<T::Action>, kind| own.pull.as_ref().is_some_and(|p| p.owner == kind);
        match *event {
            Interaction::Press(kind, pos) => {
                if self.own.pull.is_some() || self.pointer_owner().is_some() {
                    return self.own.pull.is_some();
                }
                let edge = self.resize_edge(pos);
                let again = match edge {
                    Some(_) => false,
                    None => match self.caption_press(pos) {
                        Some(again) => again,
                        None => return false,
                    },
                };
                let Some((from, scale)) = self.stands_at() else {
                    return false;
                };
                self.own.pull = Some(Pull {
                    owner: kind,
                    origin: pos,
                    at: pos,
                    edge,
                    from,
                    scale,
                    zoom: self.own.scene.ui_scale,
                    moves: false,
                    taken: again,
                    told: from,
                });
                if again {
                    self.ask(WindowCommand::ToggleMaximize);
                }
                true
            }
            Interaction::Move(kind, pos) if holds(&self.own, kind) => {
                if kind == PointerKind::Mouse {
                    self.own.input.mouse = Some(pos);
                }
                self.pulled(pos, DragPhase::Move);
                true
            }
            Interaction::Release(kind, pos) if holds(&self.own, kind) => {
                if kind == PointerKind::Mouse {
                    self.own.input.mouse = Some(pos);
                }
                self.pulled(pos, DragPhase::End);
                self.own.pull = None;
                self.refresh_feedback();
                true
            }
            Interaction::Leave(kind, _) if holds(&self.own, kind) => {
                self.cancel_pull();
                false
            }
            _ => false,
        }
    }

    /// Has the pointer that is down in the window at hand hold it from now on, by its caption or by an edge, as if it had
    /// gone down there. What it was doing in the window is over.
    pub(super) fn hold(&mut self, edge: Option<ResizeEdge>) {
        if self.own.pull.is_some() || self.own.beside.is_some() || self.own.hand.mirrored {
            return;
        }
        let Some((owner, at, origin)) = self.own.pressed_here() else {
            return;
        };
        let Some((from, scale)) = self.stands_at() else {
            return;
        };
        let cancelled = [
            self.cancel_capture(),
            self.cancel_senses(),
            self.cancel_buttons(),
        ];
        self.own.input.cancel_press();
        if let Some((_, editor)) = self.app.editor() {
            editor.release_pointer();
        }
        if cancelled.contains(&true) {
            self.request_redraw();
        }
        self.own.pull = Some(Pull {
            owner,
            origin,
            at,
            edge,
            from,
            scale,
            zoom: self.own.scene.ui_scale,
            moves: false,
            taken: false,
            told: from,
        });
        // It may have left its place already.
        self.pulled(at, DragPhase::Move);
    }

    /// The pointer that holds the window at hand is gone without having let go. Returns whether anybody was told.
    pub(super) fn cancel_pull(&mut self) -> bool {
        let pull = self.own.pull.take();
        let Some(pull) = pull.filter(|pull| pull.moves && !pull.taken) else {
            return false;
        };
        self.tell_pulled(pull.told(pull.from, DragPhase::Cancel));
        true
    }

    /// The person pressed Escape while pulling a window: it goes back. Returns whether there was one.
    pub(super) fn escape_pull(&mut self) -> bool {
        let pulled = |one: &&Own<T::Action>| one.pull.as_ref().is_some_and(|pull| pull.moves);
        let key = self.all().find(pulled).map(|one| one.key);
        key.is_some_and(|key| self.within(key, Self::cancel_pull) == Some(true))
    }

    fn tell_pulled(&mut self, pulled: Pulled) {
        if self.app.window_pulled(pulled) {
            self.request_both();
        }
    }

    fn pulled(&mut self, pos: Point, phase: DragPhase) {
        let travel = self.app.gestures().travel();
        let Some(pull) = &mut self.own.pull else {
            return;
        };
        pull.at = pos;
        let by = (pos.0 - pull.origin.0, pos.1 - pull.origin.1);
        if !pull.moves {
            if by.0.hypot(by.1) <= travel {
                return;
            }
            pull.moves = true;
            // A caption that is pulled is the first press of no second one.
            self.own.caption_press = None;
            if pull.edge.is_none() && !pull.taken {
                let taken = self.ask(WindowCommand::Drag);
                if let Some(pull) = &mut self.own.pull {
                    pull.taken = taken;
                }
            }
            if let Some(pull) = self.own.pull.as_ref().filter(|pull| !pull.taken) {
                let start = Pull {
                    at: pull.origin,
                    ..*pull
                };
                self.tell_pulled(start.told(pull.from, DragPhase::Start));
            }
        }
        // A window inside is as large as its place, and the place is the application's.
        let limited = matches!(self.own.stand, Stand::Against(..));
        let least = self.own.options.min_size.filter(|_| limited);
        let most = self.own.options.max_size.filter(|_| limited);
        let zoom = self.own.scene.ui_scale;
        let Some(pull) = self.own.pull.as_mut().filter(|pull| !pull.taken) else {
            return;
        };
        let bounds = pull.bounds(by, zoom, least, most);
        if bounds != pull.told || phase != DragPhase::Move {
            pull.told = bounds;
            let pulled = pull.told(bounds, phase);
            self.tell_pulled(pulled);
        }
    }

    /// Where the window at hand stands in its parent, in the units of that one's scene, and how many of those one of
    /// its own system units is.
    fn stands_at(&self) -> Option<(Rect, f32)> {
        if let Some(at) = self.own.at() {
            let size = self.own.window?.size;
            return Some((at.outward(Rect::new(0., 0., size.0, size.1)), at.scale));
        }
        let Stand::Against(_, bounds) = self.own.stand else {
            return None;
        };
        let parent = self.find(self.parent(&self.own)?)?;
        Some((bounds, parent.scene.ui_scale.recip()))
    }

    /// Asks the application for what the system does with a window that stands alone.
    pub(super) fn ask(&mut self, command: WindowCommand) -> bool {
        let done = self.app.window_asked(command);
        if done {
            self.request_both();
        }
        done
    }

    /// Asks for a frame of the window at hand and of its parent.
    fn request_both(&mut self) {
        self.request_redraw();
        let manual = self.manual.is_some();
        let parent = self.parent(&self.own).and_then(|key| self.find(key));
        if let Some(parent) = parent {
            parent.request_redraw(manual);
        }
    }
}

impl Pull {
    /// What the application is told of it.
    fn told(&self, bounds: Rect, phase: DragPhase) -> Pulled {
        let units = self.zoom * self.scale;
        let pointer = (
            self.from.x + self.at.0 * units,
            self.from.y + self.at.1 * units,
        );
        Pulled {
            edge: self.edge,
            ..Pulled::new(bounds, pointer, phase)
        }
    }

    /// The pointer that holds the window, where it is and where it went down.
    pub(super) fn held(&self) -> (PointerKind, Point, Point) {
        (self.owner, self.at, self.origin)
    }

    /// The edge the window is held by.
    pub(super) fn edge(&self) -> Option<ResizeEdge> {
        self.edge
    }

    /// Where the window would stand with the pointer moved by so many units of its own scene, at that scene's `zoom`,
    /// within the least and the greatest size it was described with, in its own system units.
    fn bounds(
        &self,
        by: Point,
        zoom: f32,
        least: Option<(f32, f32)>,
        most: Option<(f32, f32)>,
    ) -> Rect {
        let by = (by.0 * zoom * self.scale, by.1 * zoom * self.scale);
        let from = self.from;
        let Some(edge) = self.edge else {
            return Rect::new(from.x + by.0, from.y + by.1, from.w, from.h);
        };
        use ResizeEdge::*;
        let across = match edge {
            West | NorthWest | SouthWest => -1.,
            East | NorthEast | SouthEast => 1.,
            North | South => 0.,
        };
        let down = match edge {
            North | NorthWest | NorthEast => -1.,
            South | SouthWest | SouthEast => 1.,
            East | West => 0.,
        };
        let within = |length: f32, least: Option<f32>, most: Option<f32>| {
            // A window without a size is none.
            let least = least.unwrap_or(1.).max(1.) * self.scale;
            let most = most.map_or(f32::INFINITY, |most| most * self.scale);
            length.min(most).max(least)
        };
        let least = (least.map(|size| size.0), least.map(|size| size.1));
        let most = (most.map(|size| size.0), most.map(|size| size.1));
        let w = if across == 0. {
            from.w
        } else {
            within(from.w + by.0 * across, least.0, most.0)
        };
        let h = if down == 0. {
            from.h
        } else {
            within(from.h + by.1 * down, least.1, most.1)
        };
        Rect::new(
            if across < 0. {
                from.x + from.w - w
            } else {
                from.x
            },
            if down < 0. {
                from.y + from.h - h
            } else {
                from.y
            },
            w,
            h,
        )
    }
}
