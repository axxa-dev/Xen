//! Windows that an outlet shows in the desktop's place (D-0052).
//!
//! To the host such a window is one of a system like any other. [`Nowhere`] is what that system gives: it has a size and
//! a scale, and can do nothing that a desktop does. What such a system would report comes from the outlet, and the
//! frames go there.
use super::{Host, Own, PendingScroll, PutOff, Surface, port};
use crate::{
    Act, Cursor, Did, GesturePhase, Interactions, Keystroke, OutletFrame, OutletView, Pointer,
    PointerButton, Render, ResizeEdge, Scene, WindowLevel, WindowOptions, clipboard,
    editor::Composition,
    input::{Point, Wheel, kind},
    outlet::Shown,
};
use std::{
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};
use wgpu::rwh::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle};

/// The frames in which what a person did can still be looked for.
const KEPT: u64 = 4;
/// What an outlet is heard for in one turn. One that never rests has its next after every other window's.
const TURN: usize = 64;
/// No surface of any system is larger, in physical pixels, and no scale is.
const LARGEST: f32 = 65_535.;

/// What the host has of a window that an outlet shows.
pub(super) struct Through<A> {
    shown: Rc<Shown<A>>,
    aside: Rc<dyn clipboard::Aside>,
    place: Arc<Nowhere>,
    /// The number of the frame shown last.
    number: u64,
    /// Whether the window's scene is that frame, and not one composed since that nobody saw.
    current: bool,
    /// What could be done in the frames before.
    kept: [Kept<A>; KEPT as usize],
    /// A frame is wanted, and was not taken yet.
    owed: bool,
    /// The contact that presses: the first of those that are down.
    first: Option<usize>,
}

/// What could be done in a frame.
struct Kept<A> {
    number: u64,
    /// System logical units to one of the frame's.
    zoom: f32,
    interactions: Interactions<A>,
}

impl<A> Through<A> {
    pub fn new(shown: Rc<Shown<A>>, aside: Rc<dyn clipboard::Aside>) -> Self {
        Self {
            shown,
            aside,
            place: Arc::default(),
            number: 0,
            current: false,
            kept: std::array::from_fn(|_| Kept {
                number: 0,
                zoom: 1.,
                interactions: Interactions::default(),
            }),
            owed: false,
            first: None,
        }
    }

    /// What answers for the clipboard while the window is at hand.
    pub fn aside(&self) -> Rc<dyn clipboard::Aside> {
        self.aside.clone()
    }

    pub fn titled(&self, title: &str) {
        self.shown.outlet.borrow_mut().titled(title);
    }

    /// Whether it woke the host and was not heard since.
    pub fn calls(&self) -> bool {
        self.shown.waker.calls()
    }

    /// Whether it takes a frame now.
    fn takes(&self) -> bool {
        self.place.look().is_some() && self.shown.outlet.borrow_mut().ready()
    }

    /// Whether the system would follow this pointer: a mouse, a pen, and of the contacts the first.
    fn leads(&mut self, pointer: Pointer, down: Option<bool>) -> bool {
        let Pointer::Touch(id) = pointer else {
            return true;
        };
        if down == Some(true) {
            self.first.get_or_insert(id);
        }
        let leads = self.first == Some(id);
        if leads && down == Some(false) {
            self.first = None;
        }
        leads
    }
}

impl<A> Drop for Through<A> {
    fn drop(&mut self) {
        clipboard::turn_from(&self.aside);
    }
}

impl<A: Copy> Own<A> {
    /// Whether an outlet shows the window, and waits to be heard.
    pub(super) fn outlet_calls(&self) -> bool {
        self.outlet.as_ref().is_some_and(Through::calls)
    }

    /// Has the clipboard answer for the window at hand.
    pub(super) fn turn_clipboard(&self) {
        clipboard::turn(self.outlet.as_ref().map(Through::aside));
    }

    /// Keeps what can be done in the frame an outlet shows, before the next takes its place: a person may be doing it.
    pub(super) fn keep_interactions(&mut self) {
        let Some(outlet) = &mut self.outlet else {
            return;
        };
        if std::mem::take(&mut outlet.current) {
            let kept = &mut outlet.kept[(outlet.number % KEPT) as usize];
            kept.number = outlet.number;
            kept.zoom = self.scene.ui_scale;
            self.scene.exchange_interactions(&mut kept.interactions);
        }
    }

    /// What can be done in the window and what could be done in `kept` change places. The mouse stays where it is.
    fn trade(&mut self, kept: &mut Kept<A>) {
        self.scene.exchange_interactions(&mut kept.interactions);
        let zoom = std::mem::replace(&mut self.scene.ui_scale, kept.zoom);
        if let Some((x, y)) = &mut self.input.mouse {
            let to = zoom / kept.zoom;
            (*x, *y) = (*x * to, *y * to);
        }
        kept.zoom = zoom;
    }
}

/// Whether whatever answers at a point of `scene` is still offered in `now`, wherever it is by now.
fn offered<A: Copy + Eq>(
    scene: &Scene<A>,
    now: &Interactions<A>,
    pointer: Pointer,
    (x, y): Point,
) -> bool {
    let hit = scene.pointer_target(pointer, x, y).map(|hit| hit.action);
    let senses = [
        scene.button_target(x, y),
        scene.hold_target(x, y),
        scene.hover_target(x, y),
        scene.wheel_target(x, y),
        scene.gesture_target(x, y),
    ];
    let scrolls = scene.scroll_targets_at(x, y).map(|(action, _)| action);
    hit.into_iter()
        .chain(senses.into_iter().flatten())
        .chain(scrolls)
        .all(|action| now.offer(action))
}

/// Whether every number in it can be a place in a window or a distance across one.
fn sound(did: &Did) -> bool {
    // It is false of what is not a number.
    let sound = |length: f32| length.abs() <= LARGEST;
    match did {
        Did::Moved { point, .. } | Did::Button { point, .. } => sound(point.0) && sound(point.1),
        Did::Wheel { point, delta, .. } => {
            [point.0, point.1, delta.0, delta.1].into_iter().all(sound)
        }
        Did::Pinched(change, _) | Did::Turned(change, _) => sound(*change),
        _ => true,
    }
}

impl<T: Render> Host<T> {
    /// Makes the window at hand one that an outlet shows.
    pub(super) fn give_outlet(&mut self, outlet: Through<T::Action>) -> Result<(), String> {
        // The host draws its frames itself, and is told of none.
        self.own.repaint.source = super::Provenance::Local;
        self.own.active = Some((outlet.place.clone(), Surface::Outlet));
        self.own.outlet = Some(outlet);
        self.own.turn_clipboard();
        self.hear_view()
    }

    /// How such a window opens: what a frame of its own could do is not there to be done.
    pub(super) fn outlet_options() -> WindowOptions {
        WindowOptions::default().resizable(false).decorations(true)
    }

    /// Hears every outlet that called: what a person did there, how large the window is, and whether it takes a frame.
    pub(super) fn hear_outlets(&mut self) -> Result<(), String> {
        if self.own.outlet_calls() && !self.leaving() {
            self.hear_outlet()?;
        }
        self.others(|one| one.outlet_calls() && !one.closing, Self::hear_outlet)
    }

    fn hear_outlet(&mut self) -> Result<(), String> {
        // What was done was done to the window as it was.
        self.hear_acts()?;
        if self.leaving() {
            return Ok(());
        }
        self.hear_view()
    }

    fn hear_acts(&mut self) -> Result<(), String> {
        let Some(outlet) = &self.own.outlet else {
            return Ok(());
        };
        let shown = outlet.shown.clone();
        shown.waker.answer();
        // One frame shows what all of them did.
        self.more = true;
        for heard in 0.. {
            // What was done may have ended the window.
            if self.leaving() {
                break;
            }
            if heard == TURN {
                shown.waker.wake();
                break;
            }
            // Taken by itself: the clipboard asks the same outlet while the act is done.
            let act = shown.outlet.borrow_mut().next();
            let Some(act) = act else {
                break;
            };
            shown.acting.set(true);
            let done = self.act(act);
            shown.acting.set(false);
            done?;
            self.after_event();
        }
        self.more = false;
        Ok(())
    }

    fn hear_view(&mut self) -> Result<(), String> {
        let Some(outlet) = &self.own.outlet else {
            return Ok(());
        };
        let view = outlet.shown.outlet.borrow_mut().view();
        let view = view.filter(OutletView::is_sound);
        if outlet.place.turn(view) {
            // Whoever looked is gone, and holds neither the keyboard nor a button any more.
            if view.is_none() && self.own.focused == Some(true) {
                self.focus(false);
            }
            self.window_event(port::Event::Reshaped)?;
            self.request_redraw();
            self.after_event();
        } else if outlet.owed && outlet.takes() {
            self.request_redraw();
        }
        Ok(())
    }

    /// Whether the window at hand can be composed now. One whose outlet takes no frame is composed once it does, of
    /// what the application is by then.
    pub(super) fn outlet_takes(&mut self) -> bool {
        let Some(outlet) = &mut self.own.outlet else {
            return true;
        };
        let takes = outlet.takes();
        outlet.owed = !takes;
        if !takes {
            self.own.due = None;
            self.own.pending_scroll = PendingScroll::None;
        }
        takes
    }

    /// Composes the window at hand and shows it in its outlet.
    pub(super) fn draw_outlet(&mut self) {
        self.own.pending_scroll = PendingScroll::None;
        if self.compose().is_none() {
            return;
        }
        let caret = super::caret(&mut self.app, self.own.scene.ui_scale);
        self.own.cursor = self.cursor();
        let Some(outlet) = &mut self.own.outlet else {
            return;
        };
        outlet.number += 1;
        outlet.current = true;
        outlet.shown.outlet.borrow_mut().show(OutletFrame {
            number: outlet.number,
            scene: &self.own.scene,
            caret,
            cursor: self.own.cursor,
        });
        // A face can be found missing only once the letters are asked for.
        if self.own.scene.fonts_pending() {
            let due = Self::frame_deadline(&self.own.scene);
            self.own.due = self.own.due.into_iter().chain(due).min();
        }
    }

    /// Does what a person did in the window at hand, as if a system had told of it.
    fn act(&mut self, Act { frame, did }: Act) -> Result<(), String> {
        let Some(outlet) = &mut self.own.outlet else {
            return Ok(());
        };
        if !sound(&did) {
            return Ok(());
        }
        let scale = outlet.place.scale();
        let at = |(x, y): Point| (x * scale, y * scale);
        // A gesture of two contacts is about what the mouse is over, in the units an act has.
        let zoom = self.own.scene.ui_scale;
        let mouse = self.own.input.mouse.map(|(x, y)| (x * zoom, y * zoom));
        let gesture = |phase: GesturePhase| {
            let begins = phase == GesturePhase::Start;
            mouse.map(|point| (Pointer::Mouse, point, begins))
        };
        // Where the target of it is looked for, by whom, and whether it must be found in the frame it was done to.
        let mut target = None;
        let event = match &did {
            Did::Focused(focused) => port::Event::Focused(*focused),
            Did::Modifiers(held) => port::Event::Modifiers(*held),
            Did::Moved { pointer, point } => port::Event::PointerMoved {
                kind: kind(*pointer),
                position: at(*point),
                primary: outlet.leads(*pointer, None),
            },
            Did::Left { pointer } => {
                outlet.leads(*pointer, Some(false));
                port::Event::PointerLeft {
                    kind: kind(*pointer),
                    position: None,
                }
            }
            // A contact has no other button than the one it is.
            Did::Button {
                pointer: Pointer::Touch(_),
                button,
                ..
            } if *button != PointerButton::Primary => return Ok(()),
            Did::Button {
                pointer,
                button,
                pressed,
                point,
            } => {
                target = Some((*pointer, *point, *pressed));
                let kind = kind(*pointer);
                port::Event::Button {
                    button: match button {
                        PointerButton::Primary => port::Button::Contact(kind),
                        PointerButton::Secondary => port::Button::Secondary(kind),
                        other => port::Button::Other(kind, *other),
                    },
                    pressed: *pressed,
                    position: at(*point),
                    primary: outlet.leads(*pointer, Some(*pressed)),
                }
            }
            Did::Wheel {
                point,
                delta: (x, y),
                precise,
            } => {
                target = Some((Pointer::Mouse, *point, true));
                port::Event::Wheel(if *precise {
                    Wheel::Pixels(-x * scale, -y * scale)
                } else {
                    Wheel::Lines(-x, -y)
                })
            }
            Did::Pinched(delta, phase) => {
                target = gesture(*phase);
                port::Event::Pinch {
                    delta: *delta,
                    phase: *phase,
                }
            }
            Did::Turned(delta, phase) => {
                target = gesture(*phase);
                port::Event::Rotation {
                    delta: *delta,
                    phase: *phase,
                }
            }
            Did::Key {
                key,
                text,
                code,
                repeat,
                pressed,
            } => {
                let mut stroke = Keystroke::new(key.value());
                stroke.text = text.as_deref();
                stroke.code = *code;
                stroke.repeat = *repeat;
                port::Event::Key {
                    stroke,
                    pressed: *pressed,
                }
            }
            Did::Composing(text) => {
                port::Event::Composition(Some(Composition::Preedit(text.clone())))
            }
            Did::Composed(text) => {
                port::Event::Composition(Some(Composition::Commit(text.clone())))
            }
        };
        let Some((pointer, point, begins)) = target else {
            return self.window_event(event);
        };
        self.settle_targets();
        let over = |host: &mut Self| {
            let zoom = host.own.scene.ui_scale;
            let point = (point.0 / zoom, point.1 / zoom);
            if matches!(did, Did::Wheel { .. }) {
                host.own.input.mouse = Some(point);
            }
            point
        };
        let Some(outlet) = &mut self.own.outlet else {
            return Ok(());
        };
        if outlet.current && outlet.number == frame {
            over(self);
            return self.window_event(event);
        }
        // Only frames that were shown, and none of long ago.
        let recent = frame <= outlet.number && frame.saturating_add(KEPT) > outlet.number;
        let kept = outlet.kept.iter().position(|kept| kept.number == frame);
        if let Some(slot) = kept.filter(|_| recent && frame > 0) {
            let empty = Kept {
                number: frame,
                zoom: 1.,
                interactions: Interactions::default(),
            };
            let mut then = std::mem::replace(&mut outlet.kept[slot], empty);
            self.own.trade(&mut then);
            let point = over(self);
            let there = offered(&self.own.scene, &then.interactions, pointer, point);
            let (done, event) = if there {
                (self.window_event(event), None)
            } else {
                (Ok(()), Some(event))
            };
            self.own.trade(&mut then);
            if let Some(outlet) = &mut self.own.outlet {
                outlet.kept[slot] = then;
            }
            let Some(event) = event else {
                return done;
            };
            return if begins {
                done
            } else {
                self.window_event(event)
            };
        }
        // What ends is never lost, wherever it was seen: only the target that was pressed can answer to it.
        if begins {
            Ok(())
        } else {
            self.window_event(event)
        }
    }

    /// Composes the window at hand if what can be done in it may have changed since it was composed last: what the
    /// application stopped offering is not pressed, whatever was seen.
    fn settle_targets(&mut self) {
        let stale = self.own.put_off == PutOff::Targets
            || self.own.pending_scroll != PendingScroll::None
            || self.own.repaint.pending.get()
            || self.own.outlet.as_ref().is_some_and(|outlet| outlet.owed);
        if stale {
            let _ = self.compose();
            self.own.pending_scroll = PendingScroll::None;
            self.request_redraw();
        }
    }
}

impl OutletView {
    fn is_sound(&self) -> bool {
        let physical = |length: f32| length * self.scale;
        [physical(self.size.0), physical(self.size.1), self.scale]
            .into_iter()
            .all(|length| length > 0. && length <= LARGEST)
    }
}

/// The window of a system that is none.
#[derive(Debug, Default)]
pub(super) struct Nowhere(Mutex<Seen>);

#[derive(Debug, Default)]
struct Seen {
    now: Option<OutletView>,
    /// The size and scale it has, or had when somebody looked.
    last: Option<OutletView>,
}

impl Nowhere {
    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How it is seen now, if somebody looks.
    fn look(&self) -> Option<OutletView> {
        self.seen().now
    }

    /// It is seen like this from now on. Returns whether that is another way.
    fn turn(&self, view: Option<OutletView>) -> bool {
        let mut seen = self.seen();
        seen.last = view.or(seen.last);
        std::mem::replace(&mut seen.now, view) != view
    }

    fn scale(&self) -> f32 {
        self.seen().last.map_or(1., |view| view.scale)
    }
}

impl HasWindowHandle for Nowhere {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        Err(HandleError::NotSupported)
    }
}

impl HasDisplayHandle for Nowhere {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Err(HandleError::NotSupported)
    }
}

impl port::Window for Nowhere {
    fn display(&self) -> Arc<dyn port::Display> {
        Arc::new(Self::default())
    }
    fn surface_size(&self) -> (u32, u32) {
        self.seen()
            .last
            .map_or((0, 0), |OutletView { size, scale }| {
                let whole = |length: f32| (length * scale).round().max(1.) as u32;
                (whole(size.0), whole(size.1))
            })
    }
    fn scale_factor(&self) -> f64 {
        self.scale().into()
    }
    fn is_visible(&self) -> bool {
        self.look().is_some()
    }
    fn position(&self) -> Option<(i32, i32)> {
        None
    }
    fn is_maximized(&self) -> bool {
        false
    }
    fn is_minimized(&self) -> bool {
        false
    }
    fn is_fullscreen(&self) -> bool {
        false
    }
    fn request_redraw(&self) {}
    fn pre_present_notify(&self) {}
    fn ime(&self, _request: port::Ime) {}
    fn set_cursor(&self, _cursor: Cursor) {}
    fn set_title(&self, _title: &str) {}
    fn drag(&self) {}
    fn drag_resize(&self, _edge: ResizeEdge) {}
    fn set_maximized(&self, _maximized: bool) {}
    fn minimize(&self) {}
    fn set_fullscreen(&self, _fullscreen: bool) {}
    fn set_visible(&self, _visible: bool) {}
    fn focus(&self) {}
    fn request_attention(&self) {}
    fn request_size(&self, _width: u32, _height: u32) {}
    fn set_position(&self, _x: i32, _y: i32) {}
    fn set_level(&self, _level: WindowLevel) {}
}
