//! Something the application carries from one window to another (D-0051).
//!
//! The application says that it holds something and never what. The platform follows the pointer over whatever there is
//! and reports which window it is over; the host asks that window's scene, or a satellite's, for the place under it,
//! tells the application, and paints the picture the pointer holds. A carrying has one end, whichever way it comes.
use super::{
    Capture, Host, InputState, Own, Win, port,
    satellites::{Sheet, holder},
};
use crate::{
    Carry, CarryEnd, CarryPhase, Content, Event, Radii, Rect, Render, Scene,
    input::{Point, PointerKind},
};
use std::{sync::Arc, time::Instant};

/// What is carried, as far as the host knows it.
pub(super) struct Carrying<A> {
    /// The size of the picture as the application gave it, and how the system holds it.
    size: (f32, f32),
    held: port::Held,
    /// The system was not asked yet.
    starts: bool,
    /// The satellite and the point the pointer was at then: the place there is asked at once.
    began: Option<(Option<u32>, Point)>,
    /// The window it was taken from. The picture is given to it for as long as it is open.
    from: u32,
    window: Option<Win>,
    at: Option<At<A>>,
    scene: Scene<A>,
    sheet: Sheet,
    /// The application's zoom where it was taken, and physical pixels to a unit of the system where it is shown.
    zoom: f32,
    scale: f32,
    due: Option<Instant>,
}

/// Where the pointer is with it.
#[derive(Clone, Copy)]
struct At<A> {
    window: u32,
    satellite: Option<u32>,
    /// In the coordinates of the window's scene.
    point: Point,
    /// The place under it, and whether it would be taken there.
    place: Option<A>,
    wanted: bool,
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
    /// The pointer that is down in the window or in a satellite of it, as far as the host was told, and where it was
    /// last: over which satellite, and at which point of the window's scene.
    fn pressed(&self) -> Option<(PointerKind, Option<u32>, Option<Point>)> {
        let point = |captured: &Option<Capture<A>>, input: &InputState<A>| {
            let zoom = self.scene.ui_scale;
            let captured = captured.as_ref().map(|capture| capture.drag.point);
            captured.map(|(x, y)| (x / zoom, y / zoom)).or(input.mouse)
        };
        // While a satellite stands in for the window, the window's own state is in that satellite's place.
        let stands_in = self.beside.map(|(id, _)| id);
        let satellites = || self.satellites.iter();
        if let Some(pointer) = holder(&self.captured, &self.input, &self.buttons) {
            let on = satellites().find(|one| Some(one.id()) == stands_in);
            let point = point(&self.captured, &self.input);
            return Some((pointer, on.map(|one| one.key()), point));
        }
        satellites().find_map(|one| {
            let on = (Some(one.id()) != stands_in).then(|| one.key());
            Some((one.holder()?, on, one.with_input(point)))
        })
    }

    /// The element that had the gesture hears no more of it: what it did goes on elsewhere.
    fn forget_drag(&mut self) {
        self.captured = None;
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
        let pressed = self
            .all()
            .find_map(|one| Some((one, one.pressed()?)))
            .filter(|(one, _)| {
                self.carrying.is_none() && one.window.is_some_and(|state| state.carry)
            });
        let Some((own, (pointer, on, point))) = pressed else {
            return self.told_end(CarryEnd::Cancelled);
        };
        let zoom = own.scene.ui_scale;
        let whole = |length: f32| (length * zoom).round();
        let extent = |length: f32| whole(length).max(1.) as u32;
        let carrying = Carrying {
            size: held.size,
            held: port::Held {
                pointer,
                size: (extent(held.size.0), extent(held.size.1)),
                grip: (whole(held.grip.0) as i32, whole(held.grip.1) as i32),
                gives: gives(held),
            },
            starts: true,
            began: point.map(|point| (on, point)),
            from: own.key,
            window: own.active.as_ref().map(|(win, _)| win.clone()),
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
        self.carrying = Some(carrying);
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
        if let Some(win) = &carrying.window {
            win.carry(carrying.held.clone());
        }
        let (back, from, began) = (self.own.key, carrying.from, carrying.began);
        self.bring(from);
        if self.own.key == from {
            self.own.forget_drag();
            self.reset_input();
            // The system says so too, once it has the pointer; the first picture need not wait for that.
            if let Some((on, point)) = began {
                self.carry_over(on, point);
            }
        }
        self.bring(back);
        self.draw_carried();
    }

    /// Composes the picture under the pointer and gives it to the system, if something is carried.
    pub(super) fn draw_carried(&mut self) {
        let Some(mut carrying) = self.carrying.take_if(|carrying| !carrying.starts) else {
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
        if carrying.window.is_some() {
            let (size, changed) = carrying.paint();
            if let Some(win) = carrying.window.as_ref().filter(|_| changed) {
                win.paint_carried(size, &carrying.sheet.pixels);
            }
        }
        // A face that is still being read is known only once the picture is painted.
        carrying.due = Self::frame_deadline(&carrying.scene);
        self.carrying = Some(carrying);
    }

    /// The picture is shown at `scale` physical pixels to a unit of the system from now on.
    #[cfg_attr(
        any(windows, target_os = "macos"),
        allow(dead_code, reason = "these hosts do not carry yet")
    )]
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

    /// The place under a point of the window at hand, or of the satellite `on` of it.
    fn carry_place(&self, on: Option<u32>, (x, y): Point) -> Option<T::Action> {
        match on {
            None => self.own.scene.carry_target(x, y),
            Some(key) => {
                let at = self.satellite_by_key(key)?;
                self.satellite_scene(at).carry_target(x, y)
            }
        }
    }

    fn tell_place(
        &mut self,
        on: Option<u32>,
        place: T::Action,
        phase: CarryPhase,
        point: Point,
    ) -> bool {
        let event = Event::Carry { phase, point };
        match on.and_then(|key| self.satellite_by_key(key)) {
            Some(at) => self.beside(at, |host| host.app.event(place, event)),
            None => self.app.event(place, event),
        }
    }

    /// The pointer is over the window at hand, or over the satellite `on` of it, at `point` of the window's scene.
    /// Returns whether what is carried would be taken there.
    pub(super) fn carry_over(&mut self, on: Option<u32>, point: Point) -> bool {
        if self.leaving() || self.carrying.is_none() {
            return false;
        }
        let (window, place) = (self.own.key, self.carry_place(on, point));
        let last = self.carrying.as_mut().and_then(|carrying| carrying.at);
        let stays = last.filter(|at| (at.window, at.satellite, at.place) == (window, on, place));
        if stays.is_none() {
            self.carry_away();
        }
        let wanted = place.is_some_and(|place| self.tell_place(on, place, CarryPhase::Over, point));
        if wanted || stays.is_some_and(|at| at.wanted) {
            self.request_redraw();
        }
        if let Some(carrying) = &mut self.carrying {
            carrying.at = Some(At {
                window,
                satellite: on,
                point,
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
        if at.is_some_and(|at| at.window == here) {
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
        let back = self.own.key;
        if self.turn_to(at.window)
            && self.tell_place(at.satellite, place, CarryPhase::Leave, at.point)
        {
            self.request_redraw();
        }
        self.bring(back);
    }

    /// The person let go over the window at hand, or over the satellite `on` of it. Returns whether it was taken: the
    /// place under the pointer is asked once more, and a place that says no is told that it left.
    pub(super) fn carry_drop(&mut self, on: Option<u32>, point: Point) -> bool {
        let taken = self.carry_over(on, point);
        if !taken {
            self.carry_away();
            return false;
        }
        let at = self.carrying.as_mut().and_then(|one| one.at.take());
        if let Some(place) = at.and_then(|at| at.place) {
            self.tell_place(on, place, CarryPhase::Drop, point);
            self.request_redraw();
        }
        true
    }

    /// Whether what is carried would be taken where it is.
    #[cfg_attr(
        any(windows, target_os = "macos"),
        allow(dead_code, reason = "these hosts do not carry yet")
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
    }

    fn told_end(&mut self, end: CarryEnd) {
        if self.app.carry_ended(end) {
            let manual = self.manual.is_some();
            for one in self.all().filter(|one| one.seen) {
                one.request_redraw(manual);
            }
        }
    }

    /// The window `key` closes: it is not kept for the picture it was given.
    pub(super) fn carry_loses(&mut self, key: u32) {
        if let Some(carrying) = &mut self.carrying
            && carrying.from == key
        {
            carrying.window = None;
        }
    }

    /// The scene at hand was composed anew: another place may lie under a pointer at rest. Returns whether the
    /// application asked for a frame.
    pub(super) fn reconcile_carry(&mut self) -> bool {
        let Some(at) = self.carrying.as_ref().and_then(|carrying| carrying.at) else {
            return false;
        };
        let here = self.own.beside.map(|(id, _)| id);
        let there = at.satellite.and_then(|key| self.satellite_by_key(key));
        let there = there.map(|at| self.satellite_id(at));
        if at.window != self.own.key || here != there {
            return false;
        }
        let place = self.own.scene.carry_target(at.point.0, at.point.1);
        if place == at.place {
            return false;
        }
        let tell = |app: &mut T, place, phase| {
            let point = at.point;
            app.event(place, Event::Carry { phase, point })
        };
        let left = at
            .place
            .is_some_and(|place| tell(&mut self.app, place, CarryPhase::Leave));
        let wanted = place.is_some_and(|place| tell(&mut self.app, place, CarryPhase::Over));
        if let Some(carrying) = &mut self.carrying {
            carrying.at = Some(At {
                place,
                wanted,
                ..at
            });
        }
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
        let corners = Radii([self.scene.window_outline_radius().unwrap_or(0.); 4]);
        let changed = self.sheet.paint(&self.scene, size, (0, 0), units, corners);
        (size, changed)
    }
}
