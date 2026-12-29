#![cfg(not(target_os = "android"))]
//! What a host does with the regions that ask for more than a press, driven through the public headless host.

use std::{path::PathBuf, time::Duration};
use xen::{
    Drag, DragPhase, Event, FileHover, GesturePhase, Gestures, HOLD, Headless, HoverPhase,
    Modifiers, Pointer, Rect, Render, Scene, Scroll, Touch, TouchPhase, WindowState, clipboard,
};

const LIST: u8 = 1;
const PLANE: u8 = 2;
const BUTTON: u8 = 3;
const KNOB: u8 = 4;

/// One scroll region under a plane that asks for the wheel, hover, hold and gestures, a button beside it, and a
/// knob that takes drags.
#[derive(Default)]
struct Probe {
    events: Vec<(u8, Event)>,
    touches: Vec<Touch>,
    files: Vec<Option<FileHover>>,
    dropped: Vec<(Vec<PathBuf>, (f32, f32))>,
    windows: Vec<WindowState>,
    /// What the plane answers to a wheel, a hold and a gesture.
    takes: bool,
    /// Contacts the application takes for itself, by identifier.
    takes_touch: Option<usize>,
    /// Whether the plane is painted at all.
    hidden: bool,
    /// Whether the knob is told of a hover too.
    knob_hovers: bool,
    /// The application's own measures, when it has any.
    tuned: Option<Gestures>,
}

const PLANE_AT: Rect = Rect::new(0., 0., 200., 200.);
const BUTTON_AT: Rect = Rect::new(220., 0., 80., 40.);
const KNOB_AT: Rect = Rect::new(220., 60., 80., 40.);

impl Render for Probe {
    type Action = u8;

    fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
        s.quad(bounds, 0., 0x101010);
        s.on_scroll(bounds, LIST);
        if !self.hidden {
            s.on_wheel(PLANE_AT, PLANE);
            s.on_hover(PLANE_AT, PLANE);
            s.on_hold(PLANE_AT, PLANE);
            s.on_gesture(PLANE_AT, PLANE);
            s.control(PLANE_AT, PLANE);
        }
        s.control(BUTTON_AT, BUTTON);
        s.control(KNOB_AT, KNOB);
        if self.knob_hovers {
            s.on_hover(KNOB_AT, KNOB);
        }
        None
    }

    fn event(&mut self, target: u8, event: Event) -> bool {
        // Every press offers a drag first; only the knob takes one, and the offers the others decline are not
        // what these tests are about.
        if matches!(event, Event::Drag(_)) && target != KNOB {
            return false;
        }
        self.events.push((target, event));
        match event {
            Event::Wheel { .. } | Event::Hold { .. } => self.takes,
            Event::Pinch { .. } | Event::Rotate { .. } | Event::Hover { .. } => true,
            Event::Drag(_) => target == KNOB,
            Event::Scroll(_) | Event::Press => true,
            _ => false,
        }
    }

    fn gestures(&self) -> Gestures {
        self.tuned.unwrap_or_default()
    }

    fn touch(&mut self, touch: &Touch) -> bool {
        self.touches.push(*touch);
        self.takes_touch == Some(touch.id)
    }

    fn files_hovered(&mut self, hover: Option<FileHover>) -> bool {
        self.files.push(hover);
        hover.is_some_and(|hover| PLANE_AT.contains(hover.point.0, hover.point.1))
    }

    fn files_dropped(&mut self, paths: &[PathBuf], point: (f32, f32)) -> bool {
        self.dropped.push((paths.to_vec(), point));
        true
    }

    fn window_changed(&mut self, state: &WindowState) -> bool {
        self.windows.push(*state);
        true
    }
}

fn host(probe: Probe) -> Headless<Probe> {
    let mut host = Headless::new(probe, 320, 240);
    host.frame();
    host
}

fn taken(host: &mut Headless<Probe>) -> Vec<(u8, Event)> {
    std::mem::take(&mut host.app_mut().events)
}

#[test]
fn observing_a_down_neither_registers_a_target_nor_takes_the_gesture() {
    #[derive(Default)]
    struct Window {
        downs: Vec<(Pointer, (f32, f32), Duration)>,
        activations: Vec<u8>,
        captured: bool,
    }
    impl Render for Window {
        type Action = u8;
        fn render(&mut self, scene: &mut Scene<u8>, _: Rect) -> Option<Duration> {
            scene.control(Rect::new(0., 0., 60., 40.), BUTTON);
            scene.inert(Rect::new(40., 0., 20., 40.), |_| {});
            scene.hit(Rect::new(60., 0., 20., 40.), KNOB);
            None
        }
        fn event(&mut self, target: u8, event: Event) -> bool {
            match event {
                Event::Press => self.activations.push(target),
                Event::Drag(drag) if target == KNOB => {
                    self.captured = drag.phase == DragPhase::Start
                }
                _ => return false,
            }
            true
        }
        fn touch(&mut self, touch: &Touch) -> bool {
            touch.id == 9
        }
        fn observe_press(&mut self, pointer: Pointer, point: (f32, f32), time: Duration) -> bool {
            if point.0 == 70. {
                assert!(self.captured, "capture was decided before observation");
            }
            self.downs.push((pointer, point, time));
            true // Request paint even over an inert area, never intercept a press.
        }
    }
    let mut h = Headless::new(Window::default(), 100, 40);
    h.frame();
    let tick = Duration::from_millis(17);
    h.advance(tick);
    h.press(Pointer::Mouse, 90., 10.);
    assert!(h.needs_frame());
    h.frame();
    assert_eq!(h.scene().target(90., 10.), None);
    assert_eq!(h.scene().feedback.pressed, None);
    h.release(Pointer::Mouse, 90., 10.);
    h.click(50., 10.);
    assert_eq!(h.scene().target(50., 10.), None);
    assert_eq!(h.scene().controls().collect::<Vec<_>>(), [BUTTON]);
    assert!(h.app().activations.is_empty());
    h.click(10., 10.);
    h.advance(tick);
    assert!(!h.touch(7, TouchPhase::Start, 20.5, 11.));
    h.frame();
    assert_eq!(h.scene().feedback.pressed, Some(BUTTON));
    assert_eq!(h.app().activations, [BUTTON]);
    h.touch(7, TouchPhase::End, 20.5, 11.);
    assert_eq!(h.app().activations, [BUTTON, BUTTON]);
    h.click(70., 10.);
    assert!(!h.app().captured);
    assert!(!h.secondary_click(10., 10.));
    assert!(h.touch(9, TouchPhase::Start, 10., 10.));
    assert!(h.touch(9, TouchPhase::End, 10., 10.));
    assert_eq!(
        h.app().downs,
        [
            (Pointer::Mouse, (90., 10.), tick),
            (Pointer::Mouse, (50., 10.), tick),
            (Pointer::Mouse, (10., 10.), tick),
            (Pointer::Touch(7), (20.5, 11.), tick * 2),
            (Pointer::Mouse, (70., 10.), tick * 2),
        ]
    );
}

#[test]
fn a_wheel_region_is_asked_first_with_both_axes_and_what_it_declines_scrolls() {
    let mut h = host(Probe {
        takes: true,
        ..Probe::default()
    });
    assert!(h.wheel_by(50., 60., (3., -2.), false));
    assert_eq!(
        taken(&mut h),
        [(
            PLANE,
            Event::Wheel {
                point: (50., 60.),
                delta: (3., -2.),
                precise: false,
                modifiers: Modifiers::default(),
            }
        )]
    );

    // Declined, the vertical part goes to the scroll region under the pointer, as if nothing had asked.
    h.app_mut().takes = false;
    assert!(h.wheel_by(50., 60., (3., 12.), true));
    let events = taken(&mut h);
    assert!(matches!(
        events[0],
        (PLANE, Event::Wheel { precise: true, .. })
    ));
    assert_eq!(events[1], (LIST, Event::Scroll(Scroll::Pixels(12.))));
    assert_eq!(events.len(), 2);

    // Off the region nothing is asked: the wheel is a scroll.
    h.wheel(250., 150., Scroll::Lines(1.));
    assert_eq!(taken(&mut h), [(LIST, Event::Scroll(Scroll::Lines(1.)))]);

    // A sideways wheel nothing takes moves nothing: scroll regions are vertical.
    assert!(!h.wheel_by(250., 150., (4., 0.), false));
    assert!(taken(&mut h).is_empty());
}

fn hovers(events: &[(u8, Event)]) -> Vec<(HoverPhase, (f32, f32))> {
    events
        .iter()
        .filter_map(|(target, event)| match event {
            Event::Hover { phase, point } if *target == PLANE => Some((*phase, *point)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_hover_enters_once_moves_and_leaves_once_however_it_ends() {
    for pointer in [Pointer::Mouse, Pointer::Pen] {
        hovers_with(pointer);
    }
}

fn hovers_with(pointer: Pointer) {
    let mut h = host(Probe::default());
    h.move_to(pointer, 10., 10.);
    h.move_to(pointer, 10., 10.);
    h.move_to(pointer, 20., 30.);
    h.move_to(pointer, 250., 150.);
    assert_eq!(
        hovers(&taken(&mut h)),
        [
            (HoverPhase::Enter, (10., 10.)),
            (HoverPhase::Move, (20., 30.)),
            (HoverPhase::Leave, (20., 30.)),
        ]
    );

    // The pointer leaving the window ends it where it last was.
    h.move_to(pointer, 40., 40.);
    h.leave(pointer, 40., 40.);
    assert_eq!(
        hovers(&taken(&mut h)),
        [
            (HoverPhase::Enter, (40., 40.)),
            (HoverPhase::Leave, (40., 40.))
        ]
    );

    // A region that is no longer painted ends it at the frame that drops it, without any motion.
    h.move_to(pointer, 40., 40.);
    taken(&mut h);
    h.app_mut().hidden = true;
    h.frame();
    assert_eq!(hovers(&taken(&mut h)), [(HoverPhase::Leave, (40., 40.))]);
    // Painted again under a resting pointer, it is entered again.
    h.app_mut().hidden = false;
    h.frame();
    assert_eq!(hovers(&taken(&mut h)), [(HoverPhase::Enter, (40., 40.))]);

    // A touch is not a hover.
    h.leave(pointer, 40., 40.);
    taken(&mut h);
    h.press(Pointer::Touch(1), 30., 30.);
    h.release(Pointer::Touch(1), 30., 30.);
    assert!(hovers(&taken(&mut h)).is_empty());
}

#[test]
fn whichever_of_the_mouse_and_a_pen_moved_last_is_what_hovers() {
    let mut h = host(Probe::default());
    h.move_to(Pointer::Mouse, 10., 10.);
    h.move_to(Pointer::Pen, 30., 30.);
    h.move_to(Pointer::Pen, 250., 20.);
    assert_eq!(
        hovers(&taken(&mut h)),
        [
            (HoverPhase::Enter, (10., 10.)),
            (HoverPhase::Move, (30., 30.)),
            (HoverPhase::Leave, (30., 30.)),
        ]
    );
    h.frame();
    assert_eq!(h.scene().feedback.hovered, Some(BUTTON));
    // The pen went, and the mouse is over the plane still: nobody hovers there until it moves.
    h.leave(Pointer::Pen, 250., 20.);
    h.frame();
    assert_eq!(h.scene().feedback.hovered, None);
    assert_eq!(hovers(&taken(&mut h)), []);
    h.move_to(Pointer::Mouse, 12., 10.);
    h.frame();
    assert_eq!(h.scene().feedback.hovered, Some(PLANE));
    assert_eq!(hovers(&taken(&mut h)), [(HoverPhase::Enter, (12., 10.))]);
    // A pen that goes afterwards is over nothing, and takes nothing along.
    h.leave(Pointer::Pen, 250., 20.);
    assert_eq!(hovers(&taken(&mut h)), []);
    // A finger presses in the place of both.
    h.press(Pointer::Touch(1), 60., 60.);
    assert_eq!(hovers(&taken(&mut h)), [(HoverPhase::Leave, (12., 10.))]);
}

#[test]
fn a_pointer_the_system_takes_in_the_middle_of_a_drag_hovers_over_nothing() {
    let mut h = host(Probe {
        knob_hovers: true,
        ..Probe::default()
    });
    h.move_to(Pointer::Mouse, 240., 80.);
    h.press(Pointer::Mouse, 240., 80.);
    h.move_to(Pointer::Mouse, 270., 80.);
    let phases = |h: &mut Headless<Probe>| {
        let events = taken(h).into_iter().map(|(target, event)| {
            assert_eq!(target, KNOB);
            match event {
                Event::Hover { phase, .. } => format!("hover {phase:?}"),
                Event::Drag(drag) => format!("drag {:?}", drag.phase),
                other => format!("{other:?}"),
            }
        });
        events.collect::<Vec<_>>()
    };
    let begun = phases(&mut h);
    assert_eq!(begun.first().map(String::as_str), Some("hover Enter"));
    assert_eq!(begun.last().map(String::as_str), Some("drag Move"));

    h.leave(Pointer::Mouse, 270., 80.);
    assert_eq!(phases(&mut h), ["drag Cancel", "hover Leave"]);
    h.frame();
    assert!(taken(&mut h).is_empty());
}

fn holds(events: &[(u8, Event)]) -> usize {
    events
        .iter()
        .filter(|(_, event)| matches!(event, Event::Hold { .. }))
        .count()
}

fn presses(events: &[(u8, Event)]) -> usize {
    events
        .iter()
        .filter(|(_, event)| matches!(event, Event::Press))
        .count()
}

#[test]
fn the_application_sets_the_measures_of_a_hold_and_of_a_press() {
    let mut h = host(Probe {
        takes: true,
        ..Probe::default()
    });
    let finger = Pointer::Touch(3);
    let quick = Duration::from_millis(120);
    // With the defaults a press that travels twelve units is no press, and one that rests 120 ms is no hold.
    h.press(finger, 240., 20.);
    h.release(finger, 252., 20.);
    h.press(finger, 50., 50.);
    h.advance(quick);
    h.frame();
    h.release(finger, 50., 50.);
    let events = taken(&mut h);
    assert_eq!(
        (holds(&events), presses(&events)),
        (0, 1),
        "only the resting press"
    );
    assert_eq!(events.last(), Some(&(PLANE, Event::Press)));

    // The application's measures hold from the next press: the same two gestures are now a press and a hold.
    h.app_mut().tuned = Some(Gestures::default().hold(quick).slop(20.));
    h.press(finger, 240., 20.);
    h.release(finger, 252., 20.);
    assert_eq!(taken(&mut h).last(), Some(&(BUTTON, Event::Press)));
    h.press(finger, 50., 50.);
    h.advance(quick);
    h.frame();
    h.release(finger, 50., 50.);
    let events = taken(&mut h);
    assert_eq!((holds(&events), presses(&events)), (1, 0));
    // Twelve units no longer end a hold either.
    h.press(finger, 50., 50.);
    h.move_to(finger, 62., 50.);
    h.advance(quick);
    h.frame();
    h.release(finger, 62., 50.);
    assert_eq!(holds(&taken(&mut h)), 1);

    // A measure nothing can be measured by is read as the default, not obeyed.
    h.app_mut().tuned = Some(Gestures::default().slop(f32::NAN));
    h.press(finger, 240., 20.);
    h.release(finger, 252., 20.);
    assert_eq!(presses(&taken(&mut h)), 0);
}

#[test]
fn a_press_that_rests_becomes_a_hold_and_an_accepted_hold_is_not_also_a_press() {
    let mut h = host(Probe {
        takes: true,
        ..Probe::default()
    });
    let finger = Pointer::Touch(7);
    h.press(finger, 50., 50.);
    h.advance(HOLD - Duration::from_millis(1));
    assert!(!h.needs_frame() || holds(&h.app().events) == 0);
    h.frame();
    assert_eq!(holds(&h.app().events), 0, "not before the delay");
    h.advance(Duration::from_millis(1));
    assert!(h.needs_frame(), "a due hold asks for a frame");
    h.frame();
    assert_eq!(
        h.app().events.last(),
        Some(&(PLANE, Event::Hold { point: (50., 50.) }))
    );
    h.release(finger, 50., 50.);
    let events = taken(&mut h);
    assert_eq!((holds(&events), presses(&events)), (1, 0));

    // Declined, the press is still a press.
    h.app_mut().takes = false;
    h.press(finger, 50., 50.);
    h.advance(HOLD);
    h.frame();
    h.release(finger, 50., 50.);
    let events = taken(&mut h);
    assert_eq!((holds(&events), presses(&events)), (1, 1));

    // Travel past the slop, a release before the delay, or a region that asked for none: no hold.
    h.app_mut().takes = true;
    h.press(finger, 50., 50.);
    h.move_to(finger, 50., 62.);
    h.advance(HOLD);
    h.frame();
    h.release(finger, 50., 62.);
    h.press(finger, 50., 50.);
    h.release(finger, 50., 50.);
    h.advance(HOLD);
    h.frame();
    h.press(finger, 250., 20.);
    h.advance(HOLD);
    h.frame();
    h.release(finger, 250., 20.);
    let events = taken(&mut h);
    assert_eq!(holds(&events), 0, "{events:?}");
    // The two presses that rested where they began were presses.
    assert_eq!(presses(&events), 2);
}

fn gestures(events: &[(u8, Event)]) -> Vec<(GesturePhase, f32, f32)> {
    let mut out = Vec::new();
    let mut scale = 1.;
    for (target, event) in events {
        assert_eq!(*target, PLANE, "{event:?}");
        match event {
            Event::Pinch { scale: s, .. } => scale = *s,
            Event::Rotate { phase, radians, .. } => out.push((*phase, scale, *radians)),
            other => panic!("not a gesture: {other:?}"),
        }
    }
    out
}

#[test]
fn two_contacts_over_a_gesture_region_pinch_and_turn_and_press_nothing() {
    let mut h = host(Probe::default());
    assert!(!h.touch(1, TouchPhase::Start, 80., 100.));
    // The second contact makes the pair a gesture about their midpoint; the first is no longer a press.
    assert!(h.touch(2, TouchPhase::Start, 120., 100.));
    let events = taken(&mut h);
    assert_eq!(gestures(&events), [(GesturePhase::Start, 1., 0.)]);
    assert!(matches!(
        events[0],
        (
            PLANE,
            Event::Pinch {
                center: (100., 100.),
                ..
            }
        )
    ));

    // Twice as far apart, then a quarter turn clockwise on screen (y grows downwards).
    assert!(h.touch(2, TouchPhase::Move, 160., 100.));
    assert!(
        h.touch(1, TouchPhase::Move, 80., 100.),
        "unmoved, still taken"
    );
    assert!(h.touch(2, TouchPhase::Move, 80., 180.));
    let steps = gestures(&taken(&mut h));
    assert_eq!(steps.len(), 2, "a contact that did not move says nothing");
    assert_eq!(steps[0], (GesturePhase::Update, 2., 0.));
    assert_eq!(steps[1].0, GesturePhase::Update);
    assert!((steps[1].1 - 2.).abs() < 1e-4, "{steps:?}");
    assert!(
        (steps[1].2 - std::f32::consts::FRAC_PI_2).abs() < 1e-4,
        "{steps:?}"
    );

    // One contact lifting ends the gesture; the other does not turn into a press or a scroll afterwards.
    assert!(h.touch(1, TouchPhase::End, 80., 100.));
    assert_eq!(gestures(&taken(&mut h))[0].0, GesturePhase::End);
    assert!(h.touch(2, TouchPhase::Move, 90., 190.));
    assert!(h.touch(2, TouchPhase::End, 90., 190.));
    assert!(taken(&mut h).is_empty());

    // Two contacts where nothing asked for gestures stay ordinary input: the first presses, the second is ignored.
    assert!(!h.touch(1, TouchPhase::Start, 250., 20.));
    assert!(!h.touch(2, TouchPhase::Start, 260., 30.));
    assert!(!h.touch(2, TouchPhase::End, 260., 30.));
    assert!(!h.touch(1, TouchPhase::End, 250., 20.));
    assert_eq!(taken(&mut h), [(BUTTON, Event::Press)]);
}

#[test]
fn a_gesture_whose_region_is_gone_is_cancelled_once() {
    let mut h = host(Probe::default());
    h.touch(1, TouchPhase::Start, 80., 100.);
    h.touch(2, TouchPhase::Start, 120., 100.);
    taken(&mut h);
    h.app_mut().hidden = true;
    h.frame();
    assert_eq!(gestures(&taken(&mut h)), [(GesturePhase::Cancel, 1., 0.)]);
    // Its contacts are spent: they neither resume the gesture nor press what is under them now.
    assert!(h.touch(2, TouchPhase::Move, 260., 20.));
    assert!(h.touch(2, TouchPhase::End, 260., 20.));
    assert!(h.touch(1, TouchPhase::End, 80., 100.));
    assert!(taken(&mut h).is_empty());
}

#[test]
fn a_contact_the_application_takes_presses_nothing_and_every_start_has_one_end() {
    let mut h = host(Probe {
        takes_touch: Some(5),
        ..Probe::default()
    });
    assert!(h.touch(5, TouchPhase::Start, 250., 20.));
    assert!(h.touch(5, TouchPhase::Move, 252., 22.));
    assert!(h.touch(5, TouchPhase::End, 252., 22.));
    assert!(taken(&mut h).is_empty(), "taken from its start to its end");

    // A contact it does not take is input, and it still sees all of it.
    assert!(!h.touch(6, TouchPhase::Start, 250., 20.));
    assert!(!h.touch(6, TouchPhase::End, 250., 20.));
    assert_eq!(taken(&mut h), [(BUTTON, Event::Press)]);

    // A contact never said to be down, and a second end, are not passed on.
    assert!(!h.touch(9, TouchPhase::Move, 10., 10.));
    assert!(!h.touch(6, TouchPhase::End, 250., 20.));

    // Losing the window ends what is still down, once; what the platform says of it later is not passed on.
    assert!(h.touch(5, TouchPhase::Start, 30., 30.));
    h.focus(false);
    assert!(!h.touch(5, TouchPhase::Move, 40., 40.));
    assert!(!h.touch(5, TouchPhase::End, 40., 40.));
    let seen: Vec<_> = h
        .app()
        .touches
        .iter()
        .map(|touch| (touch.id, touch.phase))
        .collect();
    use TouchPhase::{Cancel, End, Move, Start};
    assert_eq!(
        seen,
        [
            (5, Start),
            (5, Move),
            (5, End),
            (6, Start),
            (6, End),
            (5, Start),
            (5, Cancel)
        ]
    );
    assert_eq!(h.app().touches[1].point, (252., 22.));
}

#[test]
fn files_are_offered_to_the_point_they_are_held_over_and_dropped_only_where_accepted() {
    let mut h = host(Probe::default());
    let paths = [PathBuf::from("/tmp/a.txt"), PathBuf::from("/tmp/b c.txt")];
    assert!(h.files_hover(Some((50., 50.))));
    assert!(!h.files_hover(Some((250., 150.))));
    assert!(!h.files_hover(None));
    assert_eq!(
        h.app().files,
        [
            Some(FileHover::new((50., 50.))),
            Some(FileHover::new((250., 150.))),
            None
        ]
    );
    assert!(h.app().dropped.is_empty());

    // A drop where the application refuses is files that left; one it accepts arrives with its point.
    h.app_mut().files.clear();
    assert!(!h.drop_files(&paths, 250., 150.));
    assert_eq!(h.app().files, [Some(FileHover::new((250., 150.))), None]);
    assert!(h.app().dropped.is_empty());
    assert!(h.drop_files(&paths, 60., 70.));
    assert_eq!(h.app().dropped, [(paths.to_vec(), (60., 70.))]);
    // The drop ended that hover: nothing more is said of it.
    assert_eq!(
        h.app().files.last(),
        Some(&Some(FileHover::new((60., 70.))))
    );

    // A drop that names no local file is files that left.
    assert!(h.drop_files(&[], 60., 70.));
    assert_eq!(h.app().dropped.len(), 1);
    assert_eq!(h.app().files.last(), Some(&None));
}

#[test]
fn a_drag_says_which_device_moves_it_and_when() {
    let mut h = host(Probe::default());
    let pen = Pointer::Pen;
    h.advance(Duration::from_millis(10));
    h.press(pen, 230., 70.);
    h.advance(Duration::from_millis(16));
    h.move_to(pen, 250., 70.);
    h.advance(Duration::from_millis(4));
    h.release(pen, 260., 70.);
    let drags: Vec<Drag> = taken(&mut h)
        .into_iter()
        .filter_map(|(target, event)| match event {
            Event::Drag(drag) if target == KNOB => Some(drag),
            _ => None,
        })
        .collect();
    let said: Vec<_> = drags.iter().map(|d| (d.phase, d.pointer, d.time)).collect();
    let at = Duration::from_millis;
    assert_eq!(
        said,
        [
            (DragPhase::Start, pen, at(10)),
            (DragPhase::Move, pen, at(26)),
            (DragPhase::End, pen, at(30)),
        ]
    );
    // Twenty units in sixteen milliseconds: the speed a fling reads.
    let speed =
        (drags[1].point.0 - drags[0].point.0) / (drags[1].time - drags[0].time).as_secs_f32();
    assert!((speed - 1250.).abs() < 1., "{speed}");
}

#[test]
fn a_window_change_is_told_once_and_the_clipboard_of_a_test_is_its_own() {
    let mut h = host(Probe::default());
    let mut state = WindowState::new((320., 240.), 1.);
    h.window(state);
    h.window(state);
    state.maximized = true;
    state.focused = true;
    h.window(state);
    assert_eq!(h.app().windows.len(), 2);
    assert!(h.app().windows[1].maximized && h.app().windows[1].visible);

    assert_eq!(clipboard::read(), None);
    assert!(clipboard::write("Xen"));
    assert_eq!(clipboard::read().as_deref(), Some("Xen"));
}

#[test]
fn files_and_text_replace_one_another_but_not_the_primary_selection() {
    let _host = host(Probe::default());
    let root = std::env::temp_dir();
    let paths = [root.join("one # %"), root.join("twø")];
    assert!(clipboard::read_files().is_none() && !clipboard::has_files());
    assert!(clipboard::can_cut_files());
    assert!(clipboard::write_primary("selected"));
    for cut in [true, false] {
        assert!(clipboard::write_files(&paths, cut));
        assert!(!clipboard::write_files(&[], !cut));
        for bad in [PathBuf::from("relative"), root.join("a\0b")] {
            assert!(!clipboard::write_files(&[paths[0].clone(), bad], !cut));
        }
        // Looking at the list is not a paste, and a paste does not consume it.
        for _ in 0..2 {
            assert!(clipboard::has_files());
            let files = clipboard::read_files().unwrap();
            assert_eq!(files.paths, paths);
            assert_eq!(files.cut, cut);
        }
        let names = format!("{}\n{}", paths[0].display(), paths[1].display());
        assert_eq!(clipboard::read(), Some(names));
        assert!(clipboard::write("file:///a"));
        assert!(clipboard::read_files().is_none() && !clipboard::has_files());
        assert_eq!(clipboard::read_primary().as_deref(), Some("selected"));
    }
}

#[test]
fn files_that_were_cut_are_moved_once_and_no_other_list_is_taken_away() {
    let _host = host(Probe::default());
    let folder = std::env::temp_dir();
    let (one, two) = ([folder.join("one")], [folder.join("two")]);
    let there = || clipboard::read_files().map(|files| (files.paths, files.cut));
    assert!(clipboard::write_files(&one, true));
    let (moved, late) = (clipboard::read_files(), clipboard::read_files());
    // Let go without a word it is still a cut: a look, or a paste of which something failed.
    drop(clipboard::read_files());
    assert_eq!(there(), Some((one.to_vec(), true)));
    moved.unwrap().moved();
    assert!(there().is_none() && clipboard::read().is_none());
    // Something else was copied while the files were on their way.
    assert!(clipboard::write_files(&two, true));
    late.unwrap().moved();
    assert_eq!(there(), Some((two.to_vec(), true)));
    // What was copied stays where it is, whatever is said of it.
    assert!(clipboard::write_files(&two, false));
    clipboard::read_files().unwrap().moved();
    assert_eq!(there(), Some((two.to_vec(), false)));
}
