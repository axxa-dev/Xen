//! Something the application carries from one window to another (D-0051).
//!
//! The application says that it holds something and never what. The platform follows the pointer over whatever there is
//! and reports which window it is over; the host asks that window's scene, or a satellite's, for the place under it,
//! tells the application, and paints the picture the pointer holds. A carrying has one end, whichever way it comes.
use super::{
    Capture, Host, InputState, Own,
    keyboard::Follows,
    port,
    satellites::{Sheet, holder},
};
use crate::{
    Carry, CarryEnd, CarryPhase, Content, Event, Rect, Render, Scene,
    input::{Point, PointerKind},
};
use std::{sync::Arc, time::Instant};

/// What is carried, as far as the host knows it.
pub(super) struct Carrying<A> {
    /// The size of the picture as the application gave it, and how the system holds it.
    size: (f32, f32),
    held: port::Held,
    /// The point of a window that is under the pointer where one stands there, in the units of its scene, and which
    /// window the system was last told does.
    window_grip: Point,
    follows: Option<u32>,
    /// The window that is carried, if it is one: that one also while the picture is shown.
    itself: Option<u32>,
    /// The system was not asked yet.
    starts: bool,
    /// Where the pointer was then: the place there is asked at once.
    began: Option<Spot>,
    /// The window it was taken from, and the window of the system that shows it.
    from: u32,
    shown: u32,
    at: Option<At<A>>,
    scene: Scene<A>,
    sheet: Sheet,
    /// The application's zoom where it was taken, and physical pixels to a unit of the system where it is shown.
    zoom: f32,
    scale: f32,
    due: Option<Instant>,
}

/// A point of a window's scene, or of a satellite's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Spot {
    pub window: u32,
    pub satellite: Option<u32>,
    /// In the coordinates of the window's scene.
    pub point: Point,
}

/// A pointer that is down in a window.
struct Pressed {
    pointer: PointerKind,
    /// The satellite of the window it is over.
    on: Option<u32>,
    /// Where it is and where it went down, in the units of the window's scene.
    point: Option<Point>,
    origin: Option<Point>,
}

/// Where the pointer is with it.
#[derive(Clone, Copy)]
struct At<A> {
    /// As the system said it: over a window of its own.
    over: Spot,
    /// Who is asked there: that window, or one inside it.
    spot: Spot,
    /// The place under it, and whether it would be taken there.
    place: Option<A>,
    wanted: bool,
}

impl<A: Copy + Eq> At<A> {
    /// Whether the same place of the same window is asked at another point.
    fn stays(&self, spot: Spot, place: Option<A>) -> bool {
        (self.spot.window, self.spot.satellite, self.place) == (spot.window, spot.satellite, place)
    }
}

/// What other programs are given of it, as far as there is something they could make use of. A name that is not absolute
/// is another file's for them, and one with a zero in it is cut there by most.
fn gives(carry: Carry) -> Option<Arc<port::Gives>> {
    let mut contents = carry.contents;
    contents.retain_mut(|content| match content {
        Content::Files(files) => {
            let all = files.len();
            files.retain(|file| {
                file.is_absolute() && !file.as_os_str().as_encoded_bytes().contains(&0)
            });
            if files.len() < all {
                log::warn!("carried: a file without an absolute path is given to nobody");
            }
            !files.is_empty()
        }
        Content::Text(text) => !text.is_empty(),
    });
    let early = carry.early;
    (!contents.is_empty()).then(|| Arc::new(port::Gives { contents, early }))
}

impl<A: Copy + Eq> Own<A> {
    /// The pointer that is down in the window or in a satellite of it, as far as the host was told.
    fn pressed(&self) -> Option<Pressed> {
        let points = |captured: &Option<Capture<A>>, input: &InputState<A>| {
            let zoom = self.scene.ui_scale;
            let units = |(x, y): Point| (x / zoom, y / zoom);
            match (captured, input.held()) {
                (Some(capture), _) => {
                    (Some(units(capture.drag.point)), Some(units(capture.origin)))
                }
                (None, Some((at, origin))) => (Some(at), Some(origin)),
                (None, None) => (input.over(), input.over()),
            }
        };
        let pressed = |pointer, on, (point, origin)| Pressed {
            pointer,
            on,
            point,
            origin,
        };
        if let Some(pull) = &self.pull {
            let (pointer, point, origin) = pull.held();
            return Some(pressed(pointer, None, (Some(point), Some(origin))));
        }
        // While a satellite stands in for the window, the window's own state is in that satellite's place.
        let stands_in = self.beside.map(|(id, _)| id);
        let satellites = || self.satellites.iter();
        if let Some(pointer) = holder(&self.captured, &self.input, &self.buttons) {
            let on = satellites().find(|one| Some(one.id()) == stands_in);
            let points = points(&self.captured, &self.input);
            return Some(pressed(pointer, on.map(|one| one.key()), points));
        }
        satellites().find_map(|one| {
            let on = (Some(one.id()) != stands_in).then(|| one.key());
            Some(pressed(one.holder()?, on, one.with_input(points)))
        })
    }

    /// The pointer that is down in the window itself, where it is and where it went down.
    pub(super) fn pressed_here(&self) -> Option<(PointerKind, Point, Point)> {
        let pressed = self.pressed().filter(|pressed| pressed.on.is_none())?;
        Some((pressed.pointer, pressed.point?, pressed.origin?))
    }

    /// The element that had the gesture hears no more of it: what it did goes on elsewhere.
    fn forget_drag(&mut self) {
        self.captured = None;
        self.pull = None;
        for one in &mut self.satellites {
            one.forget_drag();
        }
    }
}

impl<T: Render> Host<T> {
    /// Asks the application whether it began to carry something, and begins that.
    pub(super) fn take_carry(&mut self) {
        self.hear_carry();
        self.start_carry();
    }

    /// Hears whether the application began to carry something. It is asked before anything is composed anew: what is
    /// carried may be gone from its place there, and an element that is gone has its gesture cancelled. It is over at
    /// once where the system cannot do it, where no pointer is down, and while something else is carried.
    pub(super) fn hear_carry(&mut self) {
        let Some(held) = self.app.take_carry() else {
            return;
        };
        let pressed = self.all().find_map(|one| Some((one, one.pressed()?)));
        let began = pressed.as_ref().and_then(|(one, pressed)| {
            self.held_over(
                Spot {
                    window: one.key,
                    satellite: pressed.on,
                    point: pressed.point?,
                },
                pressed.pointer,
            )
        });
        // It is the window of the system that has the pointer which carries, wherever else this one is seen.
        let carries = |key| {
            let state = self.find(key).and_then(|one| one.window);
            state.is_some_and(|state| state.carry)
        };
        let shown = began.map(|spot| spot.window);
        let pressed = pressed.filter(|(one, _)| {
            self.carrying.is_none() && carries(one.key) && shown.is_none_or(carries)
        });
        let Some((own, pressed)) = pressed else {
            return self.told_end(CarryEnd::Cancelled);
        };
        let pointer = pressed.pointer;
        let zoom = own.scene.ui_scale;
        let mut held = held;
        let whole = held.whole;
        if whole {
            let (width, height) = own.size();
            held.size = (width / zoom, height / zoom);
            held.grip = pressed.origin.unwrap_or_default();
        }
        let units = |length: f32| (length * zoom).round();
        let extent = |length: f32| units(length).max(1.) as u32;
        let shown = shown.unwrap_or(own.key);
        let window_grip = held.window_grip.unwrap_or(held.grip);
        let carrying = Carrying {
            size: held.size,
            held: port::Held {
                pointer,
                size: (extent(held.size.0), extent(held.size.1)),
                grip: (units(held.grip.0) as i32, units(held.grip.1) as i32),
                gives: gives(held),
            },
            window_grip,
            follows: None,
            itself: whole.then_some(own.key),
            starts: true,
            began,
            from: own.key,
            shown,
            at: None,
            scene: Scene::default(),
            sheet: Sheet::new(),
            zoom,
            scale: own.dpi,
            due: None,
        };
        if carrying.from == self.own.key {
            self.own.forget_drag();
        }
        let from = carrying.from;
        self.carrying = Some(carrying);
        if whole
            && let Some(one) = self.find_mut(from)
            && one.focused == Some(true)
        {
            one.keyboard.follows = Some(Follows::Carried);
        }
    }

    /// Has the system carry what the application was heard to carry, with the first picture of it. The window's own
    /// scene is at hand here, not a satellite's.
    pub(super) fn start_carry(&mut self) {
        let Some(carrying) = &mut self.carrying else {
            return;
        };
        if !std::mem::take(&mut carrying.starts) {
            return;
        }
        let held = carrying.held.clone();
        let (back, from, shown, began) =
            (self.own.key, carrying.from, carrying.shown, carrying.began);
        if let Some((win, _)) = self.find(shown).and_then(|one| one.active.as_ref()) {
            win.carry(held);
        }
        for key in [from, shown] {
            self.bring(key);
            if self.own.key == key {
                self.own.forget_drag();
                self.reset_input();
            }
        }
        // The system says so too, once it has the pointer; the first picture need not wait for that.
        if let Some(spot) = began.filter(|spot| spot.window == self.own.key) {
            self.carry_over(spot.satellite, spot.point);
        }
        self.bring(back);
        self.draw_carried();
    }

    /// Composes the picture under the pointer and gives it to the system, if something is carried.
    pub(super) fn draw_carried(&mut self) {
        let painted = |carrying: &mut Carrying<_>| !carrying.starts && carrying.follows.is_none();
        let Some(mut carrying) = self.carrying.take_if(painted) else {
            return;
        };
        let now = self.now();
        let bounds = Rect::new(0., 0., carrying.size.0, carrying.size.1);
        let scene = &mut carrying.scene;
        scene.reset_at(bounds, now);
        scene.ui_scale = carrying.zoom;
        scene.system_scale = carrying.scale;
        if let Some(delay) = self.app.render_carried(scene, bounds) {
            scene.request_frame_in(delay);
        }
        // The picture is the run's, and any of its windows reaches it: the one it was taken from may be gone by now.
        let on_desktop = |one: &&Own<_>| one.is_on_desktop() && one.active.is_some();
        let window = self.all().find(on_desktop);
        if let Some((win, _)) = window.and_then(|one| one.active.as_ref()) {
            let (size, changed) = carrying.paint();
            if changed {
                win.paint_carried(size, &carrying.sheet.pixels);
            }
        }
        // A face that is still being read is known only once the picture is painted.
        carrying.due = Self::frame_deadline(&carrying.scene);
        self.carrying = Some(carrying);
    }

    /// Has the window that the application names stand under the pointer, or the picture again.
    pub(super) fn settle_carried(&mut self, system: &mut Option<&mut dyn port::System>) {
        let begun = self.carrying.as_ref().filter(|carrying| !carrying.starts);
        let Some(carrying) = begun.filter(|_| self.carries_windows) else {
            return;
        };
        let window = self.app.carried_window().and_then(|id| {
            let named = |one: &&Own<T::Action>| one.id == Some(id) && one.is_alone() && one.seen;
            self.all().find(named)
        });
        let now = window.map(|one| one.key);
        if now == carrying.follows {
            return;
        }
        let ((x, y), zoom) = (
            carrying.window_grip,
            window.map_or(1., |one| one.scene.ui_scale),
        );
        let grip = ((x * zoom).round() as i32, (y * zoom).round() as i32);
        if let Some(system) = system {
            system.carry_window(now.map(|key| (key, grip)));
        }
        if let Some(carrying) = &mut self.carrying {
            carrying.follows = now;
            carrying.itself = now.or(carrying.itself);
            carrying.due = None;
        }
        self.draw_carried();
    }

    /// The window that stands under the pointer in place of the picture.
    pub(super) fn carried_window(&self) -> Option<T::Action> {
        self.find(self.carrying.as_ref()?.follows?)?.id
    }

    /// The picture is shown at `scale` physical pixels to a unit of the system from now on.
    pub(super) fn carry_scale(&mut self, scale: f32) {
        if let Some(carrying) = &mut self.carrying
            && carrying.scale != scale
        {
            carrying.scale = scale;
            self.draw_carried();
        }
    }

    /// When the picture wants to be composed again without anything having happened.
    pub(super) fn carried_due(&self) -> Option<Instant> {
        self.carrying.as_ref().and_then(|carrying| carrying.due)
    }

    /// The scene of a window, or of its satellite `on`, also while the one stands in for the other.
    pub(super) fn scene_of(&self, window: u32, on: Option<u32>) -> Option<&Scene<T::Action>> {
        let one = self.all().find(|one| one.key == window)?;
        let stands_in = one.beside.map(|(id, _)| id);
        let stands_in = one
            .satellites
            .iter()
            .find(|satellite| Some(satellite.id()) == stands_in);
        let named = on.map(|key| one.satellites.iter().find(|one| one.key() == key));
        Some(match (named, stands_in) {
            (None, Some(satellite)) => satellite.scene(),
            (None, None) => &one.scene,
            (Some(named), Some(satellite)) if named?.key() == satellite.key() => &one.scene,
            (Some(named), _) => named?.scene(),
        })
    }

    /// The window of the system that shows a point of the scene of one inside it, and where the point is there.
    pub(super) fn over(&self, mut spot: Spot) -> Option<Spot> {
        for _ in 0..=self.others.len() {
            let one = self.all().find(|one| one.key == spot.window)?;
            if one.room.is_none() {
                return Some(spot);
            }
            let zoom = one.scene.ui_scale;
            let at = Rect::new(spot.point.0 * zoom, spot.point.1 * zoom, 0., 0.);
            spot = one.at()?.around(at);
        }
        None
    }

    /// The same for a point where `pointer` is down, in the window of the system it went down in.
    fn held_over(&self, mut spot: Spot, pointer: PointerKind) -> Option<Spot> {
        for _ in 0..=self.others.len() {
            let one = self.find(spot.window)?;
            let Some(around) = one.hand.through else {
                return self.over(spot);
            };
            let place = self.find(around)?.guest_in(one.key, pointer)?;
            let zoom = one.scene.ui_scale;
            let at = Rect::new(spot.point.0 * zoom, spot.point.1 * zoom, 0., 0.);
            spot = place.around(at);
        }
        None
    }

    /// Who is asked at a point what it makes of what is carried: the innermost window there that has a place for it.
    fn carry_place(&self, over: Spot) -> (Spot, Option<T::Action>) {
        let (x, y) = over.point;
        let inner = self
            .carried_into(over)
            .map(|inner| self.carry_place(inner))
            .filter(|(_, place)| place.is_some());
        inner.unwrap_or_else(|| {
            let scene = self.scene_of(over.window, over.satellite);
            (over, scene.and_then(|scene| scene.carry_target(x, y)))
        })
    }

    /// Whether the window called `key` is the one that is carried, or belongs to it: it is no place to put itself.
    pub(super) fn is_carried(&self, key: u32) -> bool {
        let itself = self.carrying.as_ref().and_then(|carrying| carrying.itself);
        itself.is_some_and(|itself| self.line(key, |_| true).any(|one| one.key == itself))
    }

    /// The window inside another that is there at a point, for what is carried, and the point in it.
    fn carried_into(&self, over: Spot) -> Option<Spot> {
        let scene = self.scene_of(over.window, over.satellite)?;
        let named = scene.window_carried_at(over.point.0, over.point.1)?;
        let (key, at) = self.placed_at((over.window, over.satellite), named, over.point)?;
        (!self.is_carried(key)).then(|| self.inner_spot(key, &at, over.point))
    }

    fn tell_place(&mut self, spot: Spot, place: T::Action, phase: CarryPhase) -> bool {
        let point = spot.point;
        let told = self.within(spot.window, |host| {
            host.app.event(place, Event::Carry { phase, point })
        });
        told.unwrap_or(false)
    }

    /// The pointer is over the window at hand, or over the satellite `on` of it, at `point` of the window's scene.
    /// Returns whether what is carried would be taken there.
    pub(super) fn carry_over(&mut self, on: Option<u32>, point: Point) -> bool {
        if self.leaving() || self.carrying.is_none() {
            return false;
        }
        let over = Spot {
            window: self.own.key,
            satellite: on,
            point,
        };
        if self.is_carried(over.window) {
            self.carry_away();
            return false;
        }
        let (spot, place) = self.carry_place(over);
        let last = self.carrying.as_ref().and_then(|carrying| carrying.at);
        let stays = last.filter(|at| at.stays(spot, place));
        if stays.is_none() {
            self.carry_away();
        }
        let wanted = place.is_some_and(|place| self.tell_place(spot, place, CarryPhase::Over));
        if wanted || stays.is_some_and(|at| at.wanted) {
            self.within(spot.window, |host| host.request_redraw());
        }
        if let Some(carrying) = &mut self.carrying {
            carrying.at = Some(At {
                over,
                spot,
                place,
                wanted,
            });
        }
        wanted
    }

    /// The pointer left the window at hand. What it is over since then stays.
    pub(super) fn carry_left(&mut self) {
        let here = self.own.key;
        let at = self.carrying.as_ref().and_then(|carrying| carrying.at);
        if at.is_some_and(|at| at.over.window == here) {
            self.carry_away();
        }
    }

    /// The pointer is over nothing of the application: the place it was over last is told, if its window is still
    /// spoken of.
    pub(super) fn carry_away(&mut self) {
        let Some(at) = self.carrying.as_mut().and_then(|one| one.at.take()) else {
            return;
        };
        let Some(place) = at.place else { return };
        if self.tell_place(at.spot, place, CarryPhase::Leave) {
            self.within(at.spot.window, |host| host.request_redraw());
        }
    }

    /// The person let go over the window at hand, or over the satellite `on` of it. Returns whether it was taken: the
    /// place under the pointer is asked once more, and a place that says no is told that it left.
    pub(super) fn carry_drop(&mut self, on: Option<u32>, point: Point) -> bool {
        let taken = self.carry_over(on, point);
        if !taken {
            self.carry_away();
            return false;
        }
        if let Some(at) = self.carrying.as_mut().and_then(|one| one.at.take())
            && let Some(place) = at.place
        {
            self.tell_place(at.spot, place, CarryPhase::Drop);
            self.within(at.spot.window, |host| host.request_redraw());
        }
        true
    }

    /// Whether what is carried would be taken where it is.
    #[cfg_attr(
        any(windows, target_os = "macos"),
        allow(dead_code, reason = "these systems ask again as it is let go")
    )]
    pub(super) fn carry_wanted(&self) -> bool {
        self.carrying
            .as_ref()
            .and_then(|carrying| carrying.at)
            .is_some_and(|at| at.wanted)
    }

    /// Carrying is over. Said for what had already ended, it means nothing.
    pub(super) fn carry_end(&mut self, end: CarryEnd) {
        if self.carrying.is_none() {
            return;
        }
        self.carry_away();
        self.carrying = None;
        self.told_end(end);
        self.keyboards_come();
    }

    fn told_end(&mut self, end: CarryEnd) {
        if self.app.carry_ended(end) {
            let manual = self.manual.is_some();
            for one in self.all().filter(|one| one.seen) {
                one.request_redraw(manual);
            }
        }
    }

    /// The scene at hand was composed anew: another place may lie under a pointer at rest. Returns whether the
    /// application asked for a frame.
    pub(super) fn reconcile_carry(&mut self) -> bool {
        let Some(at) = self.carrying.as_ref().and_then(|carrying| carrying.at) else {
            return false;
        };
        // Only the scene the pointer is over, and those of what is inside it, can change that.
        if !self.any_around(self.own.key, |one| one.key == at.over.window) {
            return false;
        }
        let (spot, place) = self.carry_place(at.over);
        if at.stays(spot, place) {
            return false;
        }
        let here = self.own.key;
        let left = at
            .place
            .is_some_and(|place| self.tell_place(at.spot, place, CarryPhase::Leave));
        let wanted = place.is_some_and(|place| self.tell_place(spot, place, CarryPhase::Over));
        if let Some(carrying) = &mut self.carrying {
            carrying.at = Some(At {
                spot,
                place,
                wanted,
                ..at
            });
        }
        // Another window than the one at hand asks for a frame of its own.
        for (asks, window) in [(left, at.spot.window), (wanted, spot.window)] {
            if asks && window != here {
                self.within(window, |host| host.request_redraw());
            }
        }
        let left = left && at.spot.window == here;
        let wanted = wanted && spot.window == here;
        left || wanted
    }

    /// What another program would be given, if anything is carried that is something to it.
    #[cfg(not(target_os = "android"))]
    pub(super) fn carried_gives(&self) -> Option<Arc<port::Gives>> {
        self.carrying.as_ref()?.held.gives.clone()
    }

    /// The scene of the picture under the pointer, if something is carried.
    pub(super) fn carried_scene(&self) -> Option<&Scene<T::Action>> {
        self.carrying.as_ref().map(|carrying| &carrying.scene)
    }

    /// The pixels of that picture, painted as the system would be given them.
    pub(super) fn carried_pixels(&mut self) -> Option<&[u32]> {
        let carrying = self.carrying.as_mut()?;
        carrying.paint();
        Some(&carrying.sheet.pixels)
    }
}

impl<A: Copy + Eq> Carrying<A> {
    /// Paints what was composed last. Returns the size in physical pixels and whether any of them changed.
    fn paint(&mut self) -> ((u32, u32), bool) {
        // As many pixels as the system shows of the picture's whole units, so that it stretches none.
        let physical = |length: u32| (length as f32 * self.scale).round().max(1.) as u32;
        let size = (physical(self.held.size.0), physical(self.held.size.1));
        let units = self.zoom * self.scale;
        let corners = self.scene.window_outline_radii().unwrap_or_default();
        let changed = self.sheet.paint(&self.scene, size, (0, 0), units, corners);
        (size, changed)
    }
}
