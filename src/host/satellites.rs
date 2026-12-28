//! Satellites (D-0044): windows of their own that stand against the application's window.
//!
//! The window's frame names them. Each is composed, pressed and painted as the window is, by the same functions: its
//! scene, input and capture stand in for the window's while the host works for it ([`Host::beside`]). Everything is in
//! the coordinates of the window's scene, so nothing is converted between the two. What a system has to do is in the
//! port: place them, show their pixels, and report what happens over one.
use super::{
    Capture, Host, InputState, Own, PendingScroll,
    buttons::Buttons,
    inside::Guest,
    port::{self, Place},
    sense::Senses,
};
use crate::{
    Radii, Raster, Rect, Render, Scene,
    damage::History,
    input::{Point, PointerKind},
    raster::cut_corners,
};
use std::time::Instant;

/// A scene painted into pixels that are kept: what a surface shows that no renderer presents to.
pub(super) struct Sheet {
    raster: Raster,
    pub(super) pixels: Vec<u32>,
    history: History,
    /// The size and the corners `pixels` were last made for, and whether there was nothing to see.
    drawn: Option<((u32, u32), Radii, bool)>,
}

impl Sheet {
    pub(super) fn new() -> Self {
        Self {
            raster: Raster::new(),
            pixels: Vec::new(),
            history: History::default(),
            drawn: None,
        }
    }

    /// Paints `scene`, `units` physical pixels to one of its own, into `size` pixels of which the first is at `origin`
    /// and the corners are cut to `radii` of its units. Returns whether any pixel changed.
    pub(super) fn paint<A: Copy>(
        &mut self,
        scene: &Scene<A>,
        size: (u32, u32),
        origin: (i32, i32),
        units: f32,
        radii: Radii,
    ) -> bool {
        self.raster.prepare_at(scene, units, origin);
        // Where nothing at all is painted there is nothing to see, not the black a window has there.
        let bare = self.raster.instances.is_empty() && self.raster.backdrop == 0;
        let drawn = Some((size, radii, bare));
        let same = self.drawn == drawn;
        if same && (bare || self.raster.damage.is_empty()) {
            return false;
        }
        if !same {
            self.drawn = drawn;
            self.history = History::default();
            self.pixels.clear();
            self.pixels.resize(size.0 as usize * size.1 as usize, 0);
        }
        if bare {
            return true;
        }
        // Its pixels are kept, so only what changed since the last frame is painted.
        let regions = self
            .history
            .advance(self.raster.damage, 1, size.0, size.1, units);
        let regions = self.raster.replay_regions(regions, size.0, size.1);
        self.raster
            .software_regions(&mut self.pixels, size.0, size.1, regions);
        let radii = radii.0.map(|radius| radius * units);
        for region in regions.0 {
            cut_corners(&mut self.pixels, size.0, size.1, region, radii);
        }
        true
    }
}

/// The pointer that is down in a scene, as the host followed it there.
pub(super) fn holder<A: Copy + Eq>(
    captured: &Option<Capture<A>>,
    input: &InputState<A>,
    buttons: &Buttons<A>,
) -> Option<PointerKind> {
    let captured = captured.as_ref().map(|capture| capture.owner);
    captured
        .or_else(|| input.owner())
        .or_else(|| buttons.owner())
}

/// One satellite, and what the host keeps for it as it keeps it for the window.
pub(super) struct Satellite<A> {
    id: A,
    place: Place,
    /// The same place in the window's scene: on whole units of the system, so what is painted there fills it.
    bounds: Rect,
    radii: Radii,
    scene: Scene<A>,
    input: InputState<A>,
    captured: Option<Capture<A>>,
    senses: Senses<A>,
    buttons: Buttons<A>,
    guests: Vec<Guest>,
    sheet: Sheet,
}

impl<A: Copy + Eq> Satellite<A> {
    /// Whether a pointer is down on it: it keeps its bounds then.
    pub(super) fn held(&self) -> bool {
        let inside = self.guests.iter().any(Guest::is_down);
        self.holder().is_some() || self.senses.touched() || inside
    }

    /// The pointer that is down on it.
    pub(super) fn holder(&self) -> Option<PointerKind> {
        holder(&self.captured, &self.input, &self.buttons)
    }

    pub(super) fn id(&self) -> A {
        self.id
    }

    /// What it was composed as last, or the window's scene while this one's stands in for that.
    pub(super) fn scene(&self) -> &Scene<A> {
        &self.scene
    }

    pub(super) fn scene_mut(&mut self) -> &mut Scene<A> {
        &mut self.scene
    }

    pub(super) fn guests(&self) -> &[Guest] {
        &self.guests
    }

    /// The name the system knows it by.
    pub(super) fn key(&self) -> u32 {
        self.place.key
    }

    /// Asks what the pointers do in it.
    pub(super) fn with_input<R>(
        &self,
        ask: impl Fn(&Option<Capture<A>>, &InputState<A>) -> R,
    ) -> R {
        ask(&self.captured, &self.input)
    }

    /// The element that had a gesture in it hears no more of it.
    pub(super) fn forget_drag(&mut self) {
        self.captured = None;
    }

    /// Its first pixel in the physical pixels of the window's scene.
    fn origin(&self, scale: f32) -> (i32, i32) {
        let physical = |v: i32| (f64::from(v) * f64::from(scale)).round() as i32;
        (physical(self.place.x), physical(self.place.y))
    }

    /// Paints what it was last composed as, at `scale` physical pixels to a unit of the system. Returns the size in
    /// physical pixels and whether any pixel changed.
    fn paint(&mut self, scale: f32) -> ((u32, u32), bool) {
        let physical = |v: u32| (f64::from(v) * f64::from(scale)).round().max(1.) as u32;
        let size = (physical(self.place.width), physical(self.place.height));
        let units = scale * self.scene.ui_scale;
        let origin = self.origin(scale);
        let changed = self
            .sheet
            .paint(&self.scene, size, origin, units, self.radii);
        (size, changed)
    }
}

impl<A> Own<A> {
    /// When the first hold armed in a satellite fires.
    pub(super) fn satellite_hold_due(&self) -> Option<Instant> {
        self.satellites
            .iter()
            .filter_map(|one| one.senses.hold_due())
            .min()
    }
}

/// Where a satellite named at `bounds` stands in whole units of the system, at the application's `zoom`.
pub(super) fn place(key: u32, bounds: Rect, zoom: f32) -> Place {
    let edge = |v: f32| (v * zoom).round() as i32;
    let (x, y) = (edge(bounds.x), edge(bounds.y));
    let extent = |from: i32, to: f32| edge(to).saturating_sub(from).max(1) as u32;
    Place {
        key,
        x,
        y,
        width: extent(x, bounds.x + bounds.w),
        height: extent(y, bounds.y + bounds.h),
        reached: true,
    }
}

impl<T: Render> Host<T> {
    /// Takes the satellites the window's frame named, for a window of `content` units of the system. One that stays
    /// keeps its scene and what a pointer holds in it; one that is gone lets go of it.
    pub(super) fn name_satellites(&mut self, content: (f32, f32)) {
        let shown = self.own.window.is_some_and(|state| state.satellites);
        if !shown && self.own.satellites.is_empty() {
            return;
        }
        let zoom = self.own.scene.ui_scale;
        let window = (content.0.round() as u32, content.1.round() as u32);
        let named = if shown {
            self.own.scene.satellites().len()
        } else {
            0
        };
        let mut count = 0;
        for at in 0..named {
            let named = self.own.scene.satellites()[at];
            let known = self.own.satellites[count..]
                .iter()
                .position(|one| one.id == named.id)
                .map(|at| at + count);
            let held = known.is_some_and(|known| self.own.satellites[known].held());
            let key = known.map_or(self.own.next_satellite, |known| {
                self.own.satellites[known].place.key
            });
            let place = place(key, named.bounds, zoom);
            if !held && !place.touches(window) {
                continue;
            }
            let bounds = Rect::new(
                place.x as f32 / zoom,
                place.y as f32 / zoom,
                place.width as f32 / zoom,
                place.height as f32 / zoom,
            );
            match known {
                Some(known) => self.own.satellites.swap(known, count),
                None => {
                    self.own.next_satellite = self.own.next_satellite.wrapping_add(1);
                    self.own.satellites.push(Satellite {
                        id: named.id,
                        place,
                        bounds,
                        radii: named.radii,
                        scene: Scene::default(),
                        input: InputState::default(),
                        captured: None,
                        senses: Senses::default(),
                        buttons: Buttons::default(),
                        guests: Vec::new(),
                        sheet: Sheet::new(),
                    });
                    let last = self.own.satellites.len() - 1;
                    self.own.satellites.swap(last, count);
                }
            }
            let one = &mut self.own.satellites[count];
            if !held {
                (one.place, one.bounds) = (place, bounds);
            }
            one.radii = named.radii;
            count += 1;
        }
        let mut left = false;
        while self.own.satellites.len() > count {
            let last = self.own.satellites.len() - 1;
            left |= self.satellite_leaves(self.own.satellites[last].place.key);
            if self.beside(last, Self::let_go) {
                self.request_redraw();
            }
            self.own.satellites.pop();
        }
        if left {
            self.settle_keyboard();
        }
        if self
            .own
            .over
            .is_some_and(|key| self.own.satellites.iter().all(|one| one.place.key != key))
        {
            self.own.over = None;
        }
    }

    /// Composes every satellite. Returns whether one of them needs a corrective frame, as [`Host::compose_scene`]
    /// says it of the window.
    pub(super) fn compose_satellites(&mut self, now: Instant) -> bool {
        let zoom = self.own.scene.ui_scale;
        let mut corrective = false;
        for at in 0..self.own.satellites.len() {
            let bounds = self.own.satellites[at].bounds;
            corrective |= self.beside(at, |host| host.compose_scene(bounds, zoom, now));
            // Painting alone blocks nothing that lies under it, here as within a scene.
            let one = &mut self.own.satellites[at];
            one.place.reached = one.scene.has_targets();
        }
        corrective
    }

    /// Hands the window the satellites its frame named, painted, before that frame is presented. A window that has
    /// none and had none is asked nothing. With a scene that was `kept` they are the ones there are, and only what
    /// stands inside one may have changed.
    pub(super) fn draw_satellites(&mut self, content: (f32, f32), scale: f32, kept: bool) {
        if !kept {
            self.name_satellites(content);
        }
        if self.own.satellites.is_empty() && self.own.places.is_empty() {
            return;
        }
        let now = self.now();
        if !kept && self.compose_satellites(now) {
            self.request_redraw();
        }
        self.compose_satellite_rooms();
        let Some((window, _)) = &self.own.active else {
            return;
        };
        let window = window.clone();
        if !kept {
            self.own.places.clear();
            self.own
                .places
                .extend(self.own.satellites.iter().map(|one| one.place));
            window.place_satellites(&self.own.places);
        }
        for at in 0..self.own.satellites.len() {
            if kept && self.satellite_scene(at).windows().is_empty() {
                continue;
            }
            self.fill_satellite(at);
            let one = &mut self.own.satellites[at];
            let (size, changed) = one.paint(scale);
            one.scene.empty();
            if changed {
                window.paint_satellite(one.place.key, size, &one.sheet.pixels);
            }
            // A label can find that its face is still being read only as it is prepared.
            if one.scene.fonts_pending() {
                let due = Self::frame_deadline(&one.scene);
                self.own.due = self.own.due.into_iter().chain(due).min();
            }
        }
    }

    /// Does `act` for the satellite `at`: its scene, input and capture stand in for the window's meanwhile. Nothing is
    /// presented; a draw asked for is requested.
    pub(super) fn beside<R>(&mut self, at: usize, act: impl FnOnce(&mut Self) -> R) -> R {
        let one = &mut self.own.satellites[at];
        one.input.modifiers = self.own.input.modifiers;
        let outer = self.own.beside.replace((one.id, one.bounds));
        self.trade(at);
        let result = act(self);
        self.trade(at);
        self.own.beside = outer;
        result
    }

    fn trade(&mut self, at: usize) {
        let one = &mut self.own.satellites[at];
        std::mem::swap(&mut self.own.scene, &mut one.scene);
        std::mem::swap(&mut self.own.input, &mut one.input);
        std::mem::swap(&mut self.own.captured, &mut one.captured);
        std::mem::swap(&mut self.own.senses, &mut one.senses);
        std::mem::swap(&mut self.own.buttons, &mut one.buttons);
        std::mem::swap(&mut self.own.guests, &mut one.guests);
    }

    /// Ends what the pointers hold in the scene at hand. Returns whether the application asked for a frame.
    fn let_go(&mut self) -> bool {
        let redraw = self.cancel_capture();
        let redraw = self.cancel_senses() || redraw;
        let redraw = self.cancel_buttons() || redraw;
        self.own.input = InputState::default();
        self.own.guests.clear();
        redraw
    }

    /// The satellite a region of which holds a pointer's buttons.
    pub(super) fn satellite_with_buttons(&self) -> Option<usize> {
        self.own
            .satellites
            .iter()
            .position(|one| one.buttons.owner().is_some())
    }

    /// The window lost its input: the satellites lose theirs with it.
    pub(super) fn release_satellites(&mut self) {
        for at in 0..self.own.satellites.len() {
            if self.beside(at, Self::let_go) {
                self.request_redraw();
            }
        }
    }

    /// Offers the holds of the satellites whose time has come. Returns whether the application took one.
    pub(super) fn poll_satellite_holds(&mut self) -> bool {
        let mut taken = false;
        for at in 0..self.own.satellites.len() {
            taken |= self.beside(at, Self::poll_hold);
        }
        taken
    }

    /// One thing the platform reports of the satellite `key`, as [`Host::window_event`] takes one of the window.
    #[cfg_attr(
        not(all(unix, not(target_vendor = "apple"), not(target_os = "android"))),
        allow(dead_code, reason = "only the Wayland host shows satellites")
    )]
    pub(super) fn satellite_event(&mut self, key: u32, event: port::Event) -> Result<(), String> {
        let Some(at) = self
            .own
            .satellites
            .iter()
            .position(|one| one.place.key == key)
        else {
            return Ok(());
        };
        match &event {
            port::Event::PointerEntered { kind, .. } | port::Event::PointerMoved { kind, .. }
                if !matches!(kind, PointerKind::Touch(_)) =>
            {
                self.own.over = Some(key);
            }
            port::Event::PointerLeft { kind, .. }
                if !matches!(kind, PointerKind::Touch(_)) && self.own.over == Some(key) =>
            {
                self.own.over = None;
            }
            _ => {}
        }
        self.beside(at, |host| {
            let result = host.window_event(event);
            host.sync_cursor();
            result
        })
    }

    /// Recomposes the targets of the satellite at hand before input that a scroll left waiting reaches them.
    pub(super) fn sync_satellite(&mut self, bounds: Rect) {
        if self.own.pending_scroll != PendingScroll::None {
            let (zoom, now) = (self.own.scene.ui_scale, self.now());
            self.compose_scene(bounds, zoom, now);
        }
    }

    /// The topmost satellite a pointer reaches at a point of the window's scene.
    pub(super) fn satellite_at(&self, (x, y): Point) -> Option<usize> {
        self.own
            .satellites
            .iter()
            .rposition(|one| one.place.reached && one.bounds.contains(x, y))
    }

    /// Which satellite the host calls `id`.
    pub(super) fn satellite_named(&self, id: T::Action) -> Option<usize> {
        self.own.satellites.iter().position(|one| one.id == id)
    }

    /// The scene a satellite was last composed as.
    pub(super) fn satellite_scene(&self, at: usize) -> &Scene<T::Action> {
        &self.own.satellites[at].scene
    }

    pub(super) fn satellite_scene_mut(&mut self, at: usize) -> &mut Scene<T::Action> {
        &mut self.own.satellites[at].scene
    }

    /// The pixels of a satellite, painted as a window would be given them.
    pub(super) fn satellite_pixels(&mut self, at: usize, scale: f32) -> &[u32] {
        self.fill_satellite(at);
        let one = &mut self.own.satellites[at];
        one.paint(scale);
        one.scene.empty();
        &one.sheet.pixels
    }

    /// The host's lasting name for the satellite `at`.
    pub(super) fn satellite_key(&self, at: usize) -> u32 {
        self.own.satellites[at].place.key
    }

    /// Where the satellite the host calls `key` is in the list now.
    pub(super) fn satellite_by_key(&self, key: u32) -> Option<usize> {
        self.own
            .satellites
            .iter()
            .position(|one| one.place.key == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WindowOptions, WindowState};
    use std::time::Duration;

    /// A window that names one satellite, and says how it was composed.
    struct App {
        at: Rect,
        ink: u32,
        composed: usize,
    }

    impl Render for App {
        type Action = u8;
        fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
            s.quad(bounds, 0., 0x101010);
            s.satellite(1, self.at, [0., 8., 8., 0.]);
            None
        }
        fn render_satellite(&mut self, _: u8, s: &mut Scene<u8>, at: Rect) -> Option<Duration> {
            self.composed += 1;
            s.quad(at, 0., 0x203040);
            s.quad(Rect::new(at.x + 4., at.y + 4., 9., 9.), 3., self.ink);
            s.control(at, 1);
            None
        }
    }

    fn frame(host: &mut Host<App>) -> Vec<((u32, u32), bool)> {
        let now = host.now();
        host.compose_content(Rect::new(0., 0., 400., 200.), 2., now);
        host.name_satellites((200., 100.));
        host.compose_satellites(now);
        host.own
            .satellites
            .iter_mut()
            .map(|one| one.paint(2.))
            .collect()
    }

    fn host() -> Host<App> {
        let app = App {
            at: Rect::new(200., 10., 60., 40.),
            ink: 0xffffff,
            composed: 0,
        };
        let mut host = Host::new(WindowOptions::default(), app);
        let mut state = WindowState::new((200., 100.), 2.);
        state.satellites = true;
        host.report_window(state);
        host
    }

    #[test]
    fn only_what_changed_is_painted_again_and_moving_changes_nothing() {
        let mut host = host();
        assert_eq!(frame(&mut host), [((120, 80), true)]);
        assert_eq!(frame(&mut host), [((120, 80), false)], "the same again");
        host.app.itself.at.y = 37.;
        assert_eq!(frame(&mut host), [((120, 80), false)], "slid");
        host.app.itself.at = Rect::new(-60., 12., 60., 40.);
        assert_eq!(frame(&mut host), [((120, 80), false)], "on another side");
        assert_eq!(
            host.app.itself.composed, 4,
            "composed each time all the same"
        );
        // A changed detail leaves the pixels a whole repaint gives.
        host.app.itself.ink = 0xff0000;
        assert_eq!(frame(&mut host), [((120, 80), true)]);
        let kept = host.own.satellites[0].sheet.pixels.clone();
        host.own.satellites[0].sheet.drawn = None;
        assert_eq!(frame(&mut host), [((120, 80), true)]);
        assert!(kept == host.own.satellites[0].sheet.pixels);
        assert_eq!(kept[119] >> 24, 0, "a free corner is clear");
        assert_eq!(kept[0] >> 24, 255, "one against the window is not");
    }

    #[test]
    fn a_window_that_shows_none_keeps_nothing_of_them() {
        let mut host = host();
        frame(&mut host);
        assert_eq!(host.own.satellites.len(), 1);
        host.report_window(WindowState::new((200., 100.), 2.));
        assert!(frame(&mut host).is_empty());
        assert_eq!(host.app.itself.composed, 1);
    }

    #[test]
    fn a_name_for_the_system_is_never_given_twice() {
        let mut host = host();
        frame(&mut host);
        let first = host.satellite_key(0);
        host.app.itself.at = Rect::new(500., 0., 10., 10.);
        assert!(frame(&mut host).is_empty(), "it touches nothing");
        host.app.itself.at = Rect::new(200., 0., 10., 10.);
        frame(&mut host);
        assert_ne!(host.satellite_key(0), first);
    }
}
