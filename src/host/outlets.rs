//! Windows that an outlet shows in the desktop's place (D-0052).
//!
//! To the host such a window is one of a system like any other. [`Nowhere`] is what that system gives: it has a size and
//! a scale, and can do nothing that a desktop does. What such a system would report comes from the outlet, and the
//! frames go there.
//!
//! Whoever looks there sees a frame later than the host has it, and presses what that frame showed. So every window that
//! was seen in an outlet, by itself or inside another, keeps what could be done in its last scenes ([`Past`]).
use super::{Host, Own, PendingScroll, PutOff, Surface, keyboard::Written, port, written};
use crate::{
    Act, Around, Cursor, Did, GesturePhase, Handover, Interactions, Keystroke, OutletFrame,
    OutletView, Paste, Pointer, PointerButton, Render, ResizeEdge, Scene, WindowCommand,
    WindowLevel, WindowOptions, clipboard,
    editor::Composition,
    handover::Wish,
    input::{Point, Wheel, kind},
    outlet::Shown,
    window::Stand,
};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use std::{
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};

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
    /// The last frames.
    frames: [Frame; KEPT as usize],
    /// A frame is wanted, and was not taken yet.
    owed: bool,
    /// The contact that presses: the first of those that are down.
    first: Option<usize>,
    /// The field that whoever is there writes in, by its window and its name there, and the number it was told by.
    written: Option<Written<(u32, A)>>,
    field: u32,
    /// Whether files are held over it, and whether they would be taken where they were held last.
    holds_files: bool,
    takes_files: bool,
}

/// A frame that an outlet was given: every window in it, the outlet's own first, each with its edition.
#[derive(Default)]
struct Frame {
    number: u64,
    shows: Vec<(u32, u64)>,
}

/// What could be done in the scenes of a window that somebody at an outlet may still see.
pub(super) struct Past<A> {
    /// Whether one saw the scene the window has now.
    seen: bool,
    scenes: Vec<Kept<A>>,
}

struct Kept<A> {
    edition: u64,
    /// System logical units to one of the scene's.
    zoom: f32,
    interactions: Interactions<A>,
}

impl<A> Default for Past<A> {
    fn default() -> Self {
        Self {
            seen: false,
            scenes: Vec::new(),
        }
    }
}

impl<A> Past<A> {
    fn place(&self, edition: u64) -> Option<usize> {
        self.scenes.iter().position(|kept| kept.edition == edition)
    }

    /// Room for one more: that of the oldest, once there are as many as an outlet has frames.
    fn next(&mut self) -> &mut Kept<A> {
        let oldest = (0..self.scenes.len()).min_by_key(|at| self.scenes[*at].edition);
        let at = match oldest {
            Some(oldest) if self.scenes.len() >= KEPT as usize => oldest,
            _ => {
                self.scenes.push(Kept {
                    edition: 0,
                    zoom: 1.,
                    interactions: Interactions::default(),
                });
                self.scenes.len() - 1
            }
        };
        &mut self.scenes[at]
    }
}

impl<A> Through<A> {
    pub fn new(shown: Rc<Shown<A>>, aside: Rc<dyn clipboard::Aside>) -> Self {
        Self {
            shown,
            aside,
            place: Arc::default(),
            number: 0,
            frames: Default::default(),
            owed: false,
            first: None,
            written: None,
            field: 0,
            holds_files: false,
            takes_files: false,
        }
    }

    /// What answers for the clipboard while the window called `at_hand` is the one at hand.
    pub fn aside(&self, at_hand: u32) -> Rc<dyn clipboard::Aside> {
        self.shown.at_hand.set(at_hand);
        self.aside.clone()
    }

    /// The window called `from` asks this of whoever is there: this one, or one that is shown by it.
    pub fn ask(&self, command: WindowCommand, from: u32) {
        self.shown.ask(command, from);
    }

    /// Because of what was done there a window of this program is to come to the front of the desktop, or another program.
    pub fn hand_over(&self, wish: Wish) {
        let to = wish.to;
        let then = Box::new(move |leave| wish.settle(leave));
        self.shown.outlet.borrow_mut().hand_over(to, then);
    }

    pub fn titled(&self, title: &str) {
        self.shown.outlet.borrow_mut().titled(title);
    }

    /// Whether it woke the host and was not heard since.
    pub fn calls(&self) -> bool {
        self.shown.waker.calls()
    }

    /// Whether a frame is worth composing as soon as something changed. One that did not take the last, or that nobody
    /// looks at, says when it is.
    pub(super) fn is_watched(&self) -> bool {
        !self.owed && self.place.look().is_some()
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

    /// Before the window is composed anew: what can be done in the scene it has is kept, if somebody at an outlet saw it
    /// and may be doing it.
    pub(super) fn keep_interactions(&mut self) {
        // While a satellite stands in, its scene is the one at hand, and no outlet shows any.
        if self.beside.is_none() && std::mem::take(&mut self.past.seen) {
            let kept = self.past.next();
            kept.edition = self.edition;
            kept.zoom = self.scene.ui_scale;
            self.scene.exchange_interactions(&mut kept.interactions);
        }
    }

    /// What can be done in the window and what could be done in the scene it kept `at` change places. A pointer stays
    /// where it is.
    fn trade(&mut self, at: usize) {
        let Some(kept) = self.past.scenes.get_mut(at) else {
            return;
        };
        self.scene.exchange_interactions(&mut kept.interactions);
        let zoom = std::mem::replace(&mut self.scene.ui_scale, kept.zoom);
        let to = zoom / kept.zoom;
        let over = self.input.over.as_mut().map(|(_, at)| at);
        for (x, y) in self.input.mouse.iter_mut().chain(over) {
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
    let inside = scene.window_at(pointer, x, y).map(|one| one.id);
    if inside.is_some_and(|id| !now.has_window(id)) {
        return false;
    }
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
        Did::FilesHeld(Some(point)) | Did::FilesDropped { point, .. } => {
            sound(point.0) && sound(point.1)
        }
        _ => true,
    }
}

impl<T: Render> Host<T> {
    /// Makes the window at hand one that an outlet shows.
    pub(super) fn give_outlet(&mut self, outlet: Through<T::Action>) -> Result<(), String> {
        // The host draws its frames itself, and is told of none.
        self.own.repaint.source = super::Provenance::Local;
        self.own.active = Some((outlet.place.clone(), Surface::Scene));
        self.own.outlet = Some(outlet);
        self.own.stand = Stand::Outlet;
        clipboard::turn(self.aside());
        self.hear_view()
    }

    /// How a window opens that the system does not frame.
    pub(super) fn unframed() -> WindowOptions {
        WindowOptions::default().decorations(true)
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

    pub(super) fn hear_view(&mut self) -> Result<(), String> {
        let Some(outlet) = &self.own.outlet else {
            return Ok(());
        };
        let view = outlet.shown.outlet.borrow_mut().view();
        let view = view.filter(OutletView::is_sound);
        if outlet.place.turn(view) {
            // Whoever looked is gone, and holds neither the keyboard nor a button any more.
            if view.is_none() {
                if self.own.keyboard.here {
                    self.focus(false);
                }
                self.reset_input();
                let outlet = self.own.outlet.as_ref();
                if outlet.is_some_and(|outlet| outlet.holds_files) {
                    self.give(Did::FilesHeld(None));
                }
            }
            self.window_event(port::Event::Reshaped)?;
            self.request_redraw();
            self.after_event();
        } else if outlet.owed && outlet.takes() {
            self.own.request_show(self.manual.is_some());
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

    /// Composes the window at hand, unless its scene still is the one to show, and shows it in its outlet with all that
    /// is inside it.
    pub(super) fn draw_outlet(&mut self) {
        self.own.pending_scroll = PendingScroll::None;
        if self.kept().is_none() && self.compose().is_none() {
            return;
        }
        self.compose_rooms();
        self.own.keyboard.written = written(&mut self.app, self.own.scene.ui_scale);
        let now = self.written_here();
        self.own.cursor = self.cursor_within();
        self.fill(true);
        let whole = (self.own.key, self.own.edition);
        let Some(outlet) = &mut self.own.outlet else {
            return;
        };
        outlet.number += 1;
        let frame = &mut outlet.frames[(outlet.number % KEPT) as usize];
        frame.number = outlet.number;
        frame.shows.clear();
        frame.shows.push(whole);
        frame.shows.extend_from_slice(&self.showing);
        let before = std::mem::replace(&mut outlet.written, now);
        if now.is_some_and(|now| !before.is_some_and(|before| before.goes_on(&now))) {
            outlet.field = outlet.field.wrapping_add(1).max(1);
        }
        outlet.shown.outlet.borrow_mut().show(OutletFrame {
            number: outlet.number,
            scene: &self.own.scene,
            caret: now.map(|now| now.field.caret),
            field: now.map_or(0, |_| outlet.field),
            secret: now.is_some_and(|now| now.field.secret),
            cursor: self.own.cursor,
            takes_files: outlet.takes_files,
        });
        self.own.scene.empty();
        self.own.past.seen = true;
        for one in &mut self.others {
            one.past.seen |= self.showing.iter().any(|(key, _)| *key == one.key);
        }
        self.await_faces();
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
            Did::Pasted { .. } | Did::FilesHeld(_) | Did::FilesDropped { .. } => {
                self.give(did);
                return Ok(());
            }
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
        // What ends is never lost, wherever it was seen: only the target that was pressed can answer to it.
        let anywhere = |host: &mut Self, event| match begins {
            true => Ok(()),
            false => host.window_event(event),
        };
        let mut frames = outlet.frames.iter_mut();
        let seen = frames.find(|one| one.number == frame && frame > 0);
        let Some(seen) = seen.map(|one| std::mem::take(&mut one.shows)) else {
            return anywhere(self, event);
        };
        for (key, _) in &seen {
            self.within(*key, Self::settle_targets);
        }
        // Each is again what it was in that frame, for as long as it takes to do this.
        let mut then = Vec::new();
        for (key, edition) in &seen {
            let Some(one) = self.find_mut(*key).filter(|one| one.edition != *edition) else {
                continue;
            };
            let at = one.past.place(*edition);
            if let Some(at) = at {
                one.trade(at);
            }
            then.push((*key, at));
        }
        let zoom = self.own.scene.ui_scale;
        let point = (point.0 / zoom, point.1 / zoom);
        if matches!(did, Did::Wheel { .. }) {
            self.own.input.place(kind(pointer), point);
        }
        let there = self.still_offered(self.own.key, pointer, point, &then);
        let (done, event) = if there {
            (self.window_event(event), None)
        } else {
            (Ok(()), Some(event))
        };
        for (key, at) in then {
            if let Some((one, at)) = self.find_mut(key).zip(at) {
                one.trade(at);
            }
        }
        if let Some(outlet) = &mut self.own.outlet
            && let Some(one) = outlet.frames.iter_mut().find(|one| one.number == frame)
        {
            one.shows = seen;
        }
        match event {
            Some(event) => anywhere(self, event),
            None => done,
        }
    }

    /// Whoever is at the outlet of the window at hand gives it something.
    fn give(&mut self, did: Did) {
        let zoom = self.own.scene.ui_scale;
        let units = |(x, y): Point| (x / zoom, y / zoom);
        let holds = match &did {
            Did::FilesHeld(at) => Some(at.is_some()),
            Did::FilesDropped { .. } => Some(false),
            _ => None,
        };
        if let Some((outlet, holds)) = self.own.outlet.as_mut().zip(holds) {
            outlet.holds_files = holds;
        }
        self.hear(|host| {
            let at = match did {
                Did::Pasted { text, asked } => return host.give_text(&text, asked),
                Did::FilesDropped { paths, point } => {
                    // As it is offered now, whatever was said while they were held.
                    let taken = host.files_hover(Some(units(point)));
                    if taken {
                        host.files_drop(&paths, units(point));
                    }
                    (!taken).then_some(None)
                }
                Did::FilesHeld(at) => Some(at.map(units)),
                _ => return,
            };
            let takes = at.is_some_and(|at| host.files_hover(at));
            if let Some(outlet) = &mut host.own.outlet
                && std::mem::replace(&mut outlet.takes_files, takes) != takes
            {
                host.own.request_show(host.manual.is_some());
            }
        });
    }

    /// Text goes to the window that asked for it, and what nobody asked for to the one that is typed in.
    fn give_text(&mut self, text: &str, asked: Option<Paste>) {
        let to = asked.map_or_else(|| self.typed(self.own.key), |asked| asked.window);
        if self.is_told(to) {
            self.within(to, |host| host.put_in(text));
        }
    }

    /// Whether what a person saw at a point of the window called `key` is offered still: in that window and in the one
    /// inside it that was seen there. `then` are those that are for the moment what they were, each with the place where
    /// it keeps what it is, or none if it is not known any more what it was.
    fn still_offered(
        &self,
        key: u32,
        pointer: Pointer,
        point: Point,
        then: &[(u32, Option<usize>)],
    ) -> bool {
        let Some(one) = self.find(key) else {
            return false;
        };
        if let Some((_, at)) = then.iter().find(|(then, _)| *then == key) {
            let now = at.and_then(|at| one.past.scenes.get(at));
            if !now.is_some_and(|now| offered(&one.scene, &now.interactions, pointer, point)) {
                return false;
            }
        }
        self.window_inside_at(key, pointer, point)
            .is_none_or(|inner| self.still_offered(inner.window, pointer, inner.point, then))
    }

    /// Composes the window at hand if what can be done in it may have changed since it was composed last: what the
    /// application stopped offering is not pressed, whatever was seen.
    fn settle_targets(&mut self) {
        let stale = self.own.put_off == PutOff::Targets
            || self.own.pending_scroll != PendingScroll::None
            || !self.own.repaint.fresh.get();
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
    /// One that is seen so.
    pub(super) fn seen_as(view: OutletView) -> Self {
        let place = Self::default();
        place.turn(Some(view));
        place
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How it is seen now, if somebody looks.
    fn look(&self) -> Option<OutletView> {
        self.seen().now
    }

    /// It was seen like this last, somewhere else, and is not seen yet.
    pub(super) fn had(&self, view: OutletView) {
        self.seen().last = Some(view);
    }

    /// It is seen like this from now on. Returns whether that is another way.
    pub(super) fn turn(&self, view: Option<OutletView>) -> bool {
        let mut seen = self.seen();
        seen.last = view.or(seen.last);
        std::mem::replace(&mut seen.now, view) != view
    }

    fn scale(&self) -> f32 {
        self.seen().last.map_or(1., |view| view.scale)
    }

    /// Its size in system logical units, once it had one.
    pub(super) fn units(&self) -> Option<(f32, f32)> {
        self.seen().last.map(|view| view.size)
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
            .map_or((0, 0), |OutletView { size, scale, .. }| {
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
    fn has_keyboard(&self) -> bool {
        false
    }
    fn around(&self) -> Option<Around> {
        self.look()?.around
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
    fn canvas(self: Arc<Self>, _clear: bool) -> Result<Box<dyn port::Canvas>, String> {
        Err("what others show has nothing of its own to be drawn on".into())
    }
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
    fn focus(&self, _: Option<Handover>) {}
    fn request_attention(&self) {}
    fn request_size(&self, _width: u32, _height: u32) {}
    fn set_position(&self, _x: i32, _y: i32) {}
    fn set_level(&self, _level: WindowLevel) {}
}
