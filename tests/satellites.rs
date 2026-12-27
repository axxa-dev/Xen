//! Windows that stand against the application's window (D-0044), through the public window-free host.
#![cfg(not(target_os = "android"))]

use std::{path::PathBuf, time::Duration};
use xen::{
    Description, Drag, DragPhase, Event, Extend, Extension, FileHover, Headless, HoverPhase,
    Pointer, Rect, Render, Role, Scene, Scroll, WindowState,
};

const PALETTE: u8 = 10;
const METER: u8 = 11;
const CARRIED: u8 = 12;
const BUTTON: u8 = 1;
const GRIP: u8 = 2;
const ROOM: u8 = 3;
const LIST: u8 = 4;

/// The window is 200 by 100. The palette stands against its right side, 60 by 40, from 30 down.
const BESIDE: Rect = Rect::new(200., 30., 60., 40.);

#[derive(Default)]
struct App {
    listed: Vec<(u8, Rect)>,
    radii: [f32; 4],
    composed: Vec<(u8, Rect)>,
    events: Vec<(u8, Event)>,
    presses: Vec<(f32, f32)>,
    /// How far down the palette's list was scrolled.
    scrolled: f32,
    /// Asked by the palette for its next frame.
    delay: Option<Duration>,
    /// What letting go of the grip does.
    at_end: Option<fn(&mut App)>,
    /// The satellites paint nothing, and register one target over the whole of each.
    bare: bool,
    /// Where files were held, and where they were let go.
    held: Vec<Option<(f32, f32)>>,
    dropped: Vec<(f32, f32)>,
}

impl App {
    fn with(listed: &[(u8, Rect)]) -> Self {
        Self {
            listed: listed.to_vec(),
            ..Self::default()
        }
    }

    fn drags(&self) -> Vec<Drag> {
        self.events
            .iter()
            .filter_map(|(target, event)| match event {
                Event::Drag(drag) if *target == GRIP => Some(*drag),
                _ => None,
            })
            .collect()
    }
}

impl Render for App {
    type Action = u8;

    fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
        s.quad(bounds, 0., 0x101010);
        s.describe(Description::new(Role::Button, bounds).target(ROOM), |s| {
            s.control(bounds, ROOM);
            s.label(4., 4., 12., false, 0xffffff, "Room");
        });
        for (id, bounds) in &self.listed {
            s.satellite(*id, *bounds, self.radii);
        }
        None
    }

    fn render_satellite(&mut self, id: u8, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
        self.composed.push((id, bounds));
        if self.bare {
            s.control_with_drag(bounds, GRIP, xen::DragOffer::Any);
            return None;
        }
        s.quad(bounds, 0., 0x405060 + u32::from(id));
        if id == PALETTE {
            let (grip, button) = (
                Rect::new(bounds.x, bounds.y, bounds.w, 10.),
                Rect::new(bounds.x, bounds.y + 10., bounds.w, 10.),
            );
            s.control_with_drag(grip, GRIP, xen::DragOffer::Any);
            s.describe(Description::new(Role::Button, button).target(BUTTON), |s| {
                s.control(button, BUTTON);
                s.on_hover(button, BUTTON);
                s.label(button.x, button.y, 8., false, 0xffffff, "Pick");
            });
            s.on_scroll(Rect::new(bounds.x, bounds.y + 20., bounds.w, 20.), LIST);
        }
        self.delay.take()
    }

    fn event(&mut self, target: u8, event: Event) -> bool {
        self.events.push((target, event));
        match event {
            Event::Drag(drag) => {
                if drag.phase == DragPhase::End
                    && let Some(act) = self.at_end.take()
                {
                    act(self);
                }
                target == GRIP
            }
            Event::Scroll(Scroll::Lines(lines)) => {
                self.scrolled += lines;
                true
            }
            Event::Press => true,
            _ => false,
        }
    }

    fn observe_press(&mut self, _: Pointer, point: (f32, f32), _: Duration) -> bool {
        self.presses.push(point);
        false
    }

    /// They are taken in the lower half of the window and of what stands beside it.
    fn files_hovered(&mut self, hover: Option<FileHover>) -> bool {
        self.held.push(hover.map(|hover| hover.point));
        hover.is_some_and(|hover| hover.point.1 >= 50.)
    }

    fn files_dropped(&mut self, _: &[PathBuf], point: (f32, f32)) -> bool {
        self.dropped.push(point);
        true
    }
}

/// A host whose desktop shows satellites, one frame in.
fn host(app: App) -> Headless<App> {
    let mut host = Headless::new(app, 200, 100);
    let mut state = WindowState::new((200., 100.), 1.);
    state.satellites = true;
    host.window(state);
    host.frame();
    host
}

#[test]
fn a_frame_names_its_satellites_and_each_is_composed_where_it_stands() {
    let mut host = host(App::with(&[
        (PALETTE, BESIDE),
        (METER, Rect::new(20., -30., 50., 30.)),
    ]));
    assert_eq!(
        host.app().composed,
        [(PALETTE, BESIDE), (METER, Rect::new(20., -30., 50., 30.))],
        "at their own size, in the window's coordinates"
    );
    assert!(host.satellite(PALETTE).is_some() && host.satellite(METER).is_some());
    // The window is what it was: nothing of a satellite is in its scene or its pixels.
    assert_eq!(host.scene().target(210., 45.), None);
    assert_eq!(host.pixels().len(), 200 * 100);
    // A frame that names one fewer has one fewer.
    host.app_mut().listed.remove(0);
    host.frame();
    assert!(host.satellite(PALETTE).is_none() && host.satellite(METER).is_some());
}

#[test]
fn a_host_that_shows_none_never_asks_for_one() {
    let mut host = Headless::new(App::with(&[(PALETTE, BESIDE)]), 200, 100);
    host.frame();
    assert!(host.app().composed.is_empty());
    assert!(host.satellite(PALETTE).is_none());
    host.click(210., 45.);
    assert!(
        host.app().events.is_empty(),
        "nothing stands there to be pressed"
    );
}

#[test]
fn a_satellite_touches_the_window_or_is_not_shown() {
    let shown = |bounds: Rect| {
        let host = host(App::with(&[(PALETTE, bounds)]));
        host.satellite(PALETTE).is_some()
    };
    assert!(
        shown(Rect::new(200., 30., 60., 40.)),
        "along the right side"
    );
    assert!(shown(Rect::new(30., -40., 60., 40.)), "along the top");
    assert!(shown(Rect::new(150., 80., 30., 10.)), "over it");
    assert!(
        shown(Rect::new(199.6, 30., 60., 40.)),
        "on whole units it does"
    );
    assert!(!shown(Rect::new(201., 30., 60., 40.)), "one unit away");
    assert!(
        !shown(Rect::new(200., 100., 10., 10.)),
        "a corner holds nothing"
    );
}

#[test]
fn a_press_in_a_satellite_reaches_the_one_event_path_with_the_windows_coordinates() {
    let mut host = host(App::with(&[(PALETTE, BESIDE)]));
    assert!(host.click_on(Role::Button, "Pick"));
    assert_eq!(host.app().events.last(), Some(&(BUTTON, Event::Press)));
    assert_eq!(
        host.app().presses,
        [(230., 45.)],
        "observed where it was, in the window's scene"
    );
    // The window still takes its own.
    assert!(host.click_on(Role::Button, "Room"));
    assert_eq!(host.app().events.last(), Some(&(ROOM, Event::Press)));
    // Its wheel is the satellite's while the pointer is over it.
    host.wheel(210., 60., Scroll::Lines(-3.));
    assert_eq!(host.app().scrolled, -3.);
}

#[test]
fn a_satellite_with_targets_covers_what_lies_under_it_and_a_picture_does_not() {
    let over = Rect::new(150., 20., 30., 30.);
    let mut host = host(App::with(&[(PALETTE, over)]));
    host.click(160., 48.);
    assert!(
        host.app()
            .events
            .iter()
            .all(|(target, _)| *target != ROOM && *target != BUTTON),
        "the palette has no button there, and the window under it hears nothing: {:?}",
        host.app().events
    );
    // The meter registers nothing: it lies over the palette as paint lies over a control.
    host.app_mut().listed.push((METER, over));
    host.frame();
    host.click(160., 35.);
    assert_eq!(host.app().events.last(), Some(&(BUTTON, Event::Press)));
    host.app_mut().listed.remove(0);
    host.frame();
    host.click(160., 35.);
    assert_eq!(host.app().events.last(), Some(&(ROOM, Event::Press)));
}

#[test]
fn files_go_from_the_window_to_a_satellite_in_one_coordinate_system() {
    let files = [PathBuf::from("/one")];
    let mut host = host(App::with(&[(PALETTE, BESIDE)]));
    assert!(host.files_hover(Some((190., 60.))));
    assert!(
        host.files_hover(Some((210., 60.))),
        "past the window's edge"
    );
    host.frame();
    assert!(!host.needs_frame());
    assert!(!host.files_hover(Some((210., 40.))));
    assert!(host.needs_frame(), "to show that they are not taken there");
    assert_eq!(
        host.app().held,
        [Some((190., 60.)), Some((210., 60.)), Some((210., 40.))],
        "from the one to the other they did not leave"
    );
    assert!(host.drop_files(&files, 210., 60.));
    assert!(!host.drop_files(&files, 210., 40.));
    assert_eq!(host.app().dropped, [(210., 60.)]);
}

#[test]
fn a_drag_goes_from_a_satellite_over_the_window_in_one_coordinate_system() {
    let mut host = host(App::with(&[(PALETTE, BESIDE)]));
    host.press(Pointer::Mouse, 220., 35.);
    host.move_to(Pointer::Mouse, 120., 50.);
    host.release(Pointer::Mouse, 60., 70.);
    let points: Vec<_> = host.app().drags().iter().map(|drag| drag.point).collect();
    assert_eq!(points, [(220., 35.), (120., 50.), (60., 70.)]);
    let drag = host.app().drags()[0];
    assert_eq!(drag.bounds, Rect::new(200., 30., 60., 10.));
    assert!(
        host.app().events.iter().all(|(target, _)| *target != ROOM),
        "the window never heard of a pointer another surface holds"
    );
}

#[test]
fn a_held_satellite_keeps_its_bounds_until_it_is_let_go() {
    let mut app = App::with(&[(PALETTE, BESIDE)]);
    app.at_end = Some(|app| app.listed.retain(|(id, _)| *id != CARRIED));
    let mut host = host(app);
    host.press(Pointer::Mouse, 220., 35.);
    // The application moves it under the pointer and shows what it carries as a satellite of its own.
    let moved = Rect::new(200., 60., 60., 40.);
    host.app_mut().listed = vec![(PALETTE, moved), (CARRIED, Rect::new(200., 0., 20., 20.))];
    host.app_mut().composed.clear();
    host.frame();
    assert_eq!(
        host.app().composed,
        [(PALETTE, BESIDE), (CARRIED, Rect::new(200., 0., 20., 20.))]
    );
    host.release(Pointer::Mouse, 220., 65.);
    host.app_mut().composed.clear();
    host.frame();
    // A corrective composition may repeat a frame; each one has it where it was put.
    assert!(!host.app().composed.is_empty());
    assert!(
        host.app()
            .composed
            .iter()
            .all(|one| *one == (PALETTE, moved)),
        "let go, it stands where it was put: {:?}",
        host.app().composed
    );
}

#[test]
fn a_held_satellite_that_goes_takes_its_drag_with_it() {
    let mut host = host(App::with(&[(PALETTE, BESIDE)]));
    host.press(Pointer::Mouse, 220., 35.);
    host.app_mut().listed.clear();
    host.frame();
    let phases: Vec<_> = host.app().drags().iter().map(|drag| drag.phase).collect();
    assert_eq!(phases, [DragPhase::Start, DragPhase::Cancel]);
    // Losing the keyboard cancels one in a satellite as it does one in the window.
    host.app_mut().listed = vec![(PALETTE, BESIDE)];
    host.focus(true);
    host.frame();
    host.app_mut().events.clear();
    host.release(Pointer::Mouse, 220., 35.);
    host.press(Pointer::Mouse, 220., 35.);
    host.focus(false);
    let phases: Vec<_> = host.app().drags().iter().map(|drag| drag.phase).collect();
    assert_eq!(phases, [DragPhase::Start, DragPhase::Cancel]);
}

#[test]
fn hover_leaves_the_window_for_the_satellite_and_comes_back() {
    let mut host = host(App::with(&[(PALETTE, BESIDE)]));
    host.move_to(Pointer::Mouse, 100., 50.);
    host.frame();
    assert_eq!(host.scene().feedback.hovered, Some(ROOM));
    host.move_to(Pointer::Mouse, 220., 45.);
    host.frame();
    assert_eq!(host.scene().feedback.hovered, None, "the window lost it");
    let palette = host.satellite(PALETTE).unwrap();
    assert_eq!(palette.feedback.hovered, Some(BUTTON));
    host.move_to(Pointer::Mouse, 100., 50.);
    host.frame();
    assert_eq!(
        host.satellite(PALETTE).unwrap().feedback.hovered,
        None,
        "and the satellite lost it in turn"
    );
    let phases: Vec<_> = host
        .app()
        .events
        .iter()
        .filter_map(|(target, event)| match event {
            Event::Hover { phase, .. } if *target == BUTTON => Some(*phase),
            _ => None,
        })
        .collect();
    assert_eq!(phases, [HoverPhase::Enter, HoverPhase::Leave]);
}

#[test]
fn a_satellite_asks_for_frames_as_the_window_does_and_rests_as_it_does() {
    let mut host = host(App::with(&[(PALETTE, BESIDE)]));
    host.app_mut().delay = Some(Duration::from_millis(40));
    assert_eq!(host.frame(), Some(Duration::from_millis(40)));
    host.advance(Duration::from_millis(40));
    assert!(host.needs_frame());
    assert_eq!(host.frame(), None, "nobody asked again");
    host.advance(Duration::from_secs(5));
    assert!(!host.needs_frame());
}

#[test]
fn a_satellites_pixels_are_its_own_and_sliding_it_changes_none() {
    let mut host = host(App::with(&[(PALETTE, BESIDE)]));
    let first = host.satellite_pixels(PALETTE).unwrap().to_vec();
    assert_eq!(first.len(), 60 * 40);
    assert_eq!(
        first[39 * 60 + 59] & 0xff_ffff,
        0x405060 + u32::from(PALETTE)
    );
    host.app_mut().listed[0].1.y = 55.;
    host.frame();
    assert_eq!(host.satellite_pixels(PALETTE).unwrap(), first);
    // Left of the window or above it the coordinates are negative and the pixels the same.
    for (x, y) in [(-60., 20.), (30., -40.)] {
        host.app_mut().listed[0].1 = Rect::new(x, y, 60., 40.);
        host.frame();
        assert_eq!(host.satellite_pixels(PALETTE).unwrap(), first, "{x},{y}");
    }
}

#[test]
fn a_satellite_that_paints_nothing_is_not_seen_and_keeps_the_pointer_that_is_down_on_it() {
    let mut host = host(App::with(&[(PALETTE, BESIDE)]));
    let painted = host.satellite_pixels(PALETTE).unwrap().to_vec();
    assert!(painted.iter().all(|pixel| pixel >> 24 == 255));
    // Taken by its grip, it is shown somewhere else for as long as it is carried.
    host.press(Pointer::Mouse, 210., 35.);
    host.app_mut().bare = true;
    let elsewhere = Rect::new(-60., 0., 60., 40.);
    host.app_mut().listed.push((CARRIED, elsewhere));
    host.frame();
    let seen = host.satellite_pixels(PALETTE).unwrap();
    assert!(seen.iter().all(|pixel| *pixel == 0));
    host.move_to(Pointer::Mouse, 230., 60.);
    host.release(Pointer::Mouse, 230., 60.);
    let phases: Vec<_> = host.app().drags().iter().map(|drag| drag.phase).collect();
    assert_eq!(phases, [DragPhase::Start, DragPhase::Move, DragPhase::End]);
    // Painted again, it is as it was.
    host.app_mut().bare = false;
    host.frame();
    assert_eq!(host.satellite_pixels(PALETTE).unwrap(), painted);
}

#[test]
fn each_corner_is_cut_by_its_own_radius_and_one_against_the_window_stays_square() {
    let mut app = App::with(&[(PALETTE, BESIDE)]);
    app.radii = [0., 12., 12., 0.];
    let mut host = host(app);
    let pixels = host.satellite_pixels(PALETTE).unwrap();
    let alpha = |x: usize, y: usize| pixels[y * 60 + x] >> 24;
    assert_eq!(
        (alpha(0, 0), alpha(0, 39)),
        (255, 255),
        "against the window"
    );
    assert_eq!((alpha(59, 0), alpha(59, 39)), (0, 0), "free");
    assert_eq!(
        (alpha(30, 0), alpha(59, 20), alpha(30, 20)),
        (255, 255, 255)
    );
}

#[test]
fn a_zoomed_window_places_and_scales_its_satellites_with_its_content() {
    struct Zoomed(App);
    impl Render for Zoomed {
        type Action = u8;
        fn ui_scale(&self, _: f32, _: f32) -> f32 {
            2.
        }
        fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
            // The right edge of a window 200 wide at zoom 2.
            assert_eq!((bounds.w, bounds.h), (100., 50.));
            self.0.listed = vec![(PALETTE, Rect::new(bounds.w, 10., 30., 20.))];
            self.0.render(s, bounds)
        }
        fn render_satellite(
            &mut self,
            id: u8,
            s: &mut Scene<u8>,
            bounds: Rect,
        ) -> Option<Duration> {
            self.0.render_satellite(id, s, bounds)
        }
        fn event(&mut self, target: u8, event: Event) -> bool {
            self.0.event(target, event)
        }
    }
    let mut host = Headless::new(Zoomed(App::default()), 200, 100);
    let mut state = WindowState::new((200., 100.), 1.);
    state.satellites = true;
    host.window(state);
    host.frame();
    assert_eq!(
        host.app().0.composed,
        [(PALETTE, Rect::new(100., 10., 30., 20.))]
    );
    assert_eq!(host.satellite_pixels(PALETTE).unwrap().len(), 60 * 40);
    host.click(110., 25.);
    assert_eq!(host.app().0.events.last(), Some(&(BUTTON, Event::Press)));
}

#[test]
fn a_companion_leaves_the_satellites_to_the_application() {
    struct Quiet;
    impl Extension<u8> for Quiet {}
    let mut host = Headless::new(App::with(&[(PALETTE, BESIDE)]).with(Quiet), 200, 100);
    let mut state = WindowState::new((200., 100.), 1.);
    state.satellites = true;
    host.window(state);
    host.frame();
    assert_eq!(host.app().composed, [(PALETTE, BESIDE)]);
}
