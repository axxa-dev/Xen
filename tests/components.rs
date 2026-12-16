//! D-0005 from a consumer's side: components written only with public
//! primitives, whose own events are derived at composition or at input time.
use xen::{Drag, DragPhase, Element, Event, Rect, Scene, element};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Tab(usize),
    Volume,
    Panel,
}

/// The event data (the tab index) is known while painting, so the component
/// maps it through a constructor supplied by the caller.
struct Tabs<F> {
    count: usize,
    selected: usize,
    on_select: F,
}

impl<A: Copy + Eq, F: Fn(usize) -> A> Element<A> for Tabs<F> {
    fn paint(self, scene: &mut Scene<A>, bounds: Rect) {
        let width = bounds.w / self.count as f32;
        for index in 0..self.count {
            let tab = Rect::new(bounds.x + width * index as f32, bounds.y, width, bounds.h);
            let fill = if index == self.selected {
                0x3355ff
            } else {
                0x222222
            };
            scene.quad(tab, 0., fill);
            scene.control(tab, (self.on_select)(index));
        }
    }
}

/// The event data (the value) exists only during the gesture, so the component
/// takes its identity from the caller and offers a pure reader for the event.
struct Slider<A> {
    id: A,
    value: f32,
}

impl<A: Copy + Eq> Element<A> for Slider<A> {
    fn paint(self, scene: &mut Scene<A>, bounds: Rect) {
        scene.quad(bounds, bounds.h / 2., 0x222222);
        let filled = Rect::new(bounds.x, bounds.y, bounds.w * self.value, bounds.h);
        scene.quad(filled, bounds.h / 2., 0x3355ff);
        scene.control(bounds, self.id);
    }
}

fn slider_value(event: &Event) -> Option<f32> {
    match event {
        Event::Drag(Drag {
            phase,
            point,
            bounds,
        }) if *phase != DragPhase::Cancel && bounds.w > 0. => {
            Some(((point.0 - bounds.x) / bounds.w).clamp(0., 1.))
        }
        _ => None,
    }
}

fn scene() -> Scene<Action> {
    let mut scene = Scene::default();
    scene.reset(Rect::new(0., 0., 400., 300.));
    scene
}

#[test]
fn a_component_derives_its_event_at_composition() {
    let mut scene = scene();
    Tabs {
        count: 3,
        selected: 1,
        on_select: Action::Tab,
    }
    .paint(&mut scene, Rect::new(0., 0., 300., 40.));

    assert_eq!(
        scene.target_with_bounds(250., 20.),
        Some((Action::Tab(2), Rect::new(200., 0., 100., 40.)))
    );
    assert_eq!(scene.target_with_bounds(350., 20.), None);
}

#[test]
fn a_component_derives_its_value_at_input_time_without_state() {
    let mut scene = scene();
    Slider {
        id: Action::Volume,
        value: 0.2,
    }
    .paint(&mut scene, Rect::new(20., 50., 200., 12.));

    // What the host captures on press and then carries in every drag phase.
    let (target, bounds) = scene.target_with_bounds(30., 55.).unwrap();
    assert_eq!(target, Action::Volume);
    let drag = |phase, point| {
        Event::Drag(Drag {
            phase,
            point,
            bounds,
        })
    };

    assert_eq!(
        slider_value(&drag(DragPhase::Start, (30., 55.))),
        Some(0.05)
    );
    // The pointer may leave the track; the captured rectangle still applies.
    assert_eq!(
        slider_value(&drag(DragPhase::Move, (170., 280.))),
        Some(0.75)
    );
    assert_eq!(slider_value(&drag(DragPhase::End, (900., 55.))), Some(1.));
    assert_eq!(slider_value(&drag(DragPhase::Cancel, (170., 55.))), None);
    assert_eq!(slider_value(&Event::Press), None);
}

#[test]
fn components_compose_and_inner_targets_take_priority() {
    let mut scene = scene();
    element(|scene: &mut Scene<Action>, bounds: Rect| {
        Tabs {
            count: 2,
            selected: 0,
            on_select: Action::Tab,
        }
        .paint(scene, bounds.band(0., 40.));
        Slider {
            id: Action::Volume,
            value: 0.5,
        }
        .paint(scene, bounds.band(60., 12.));
    })
    .on_press(Action::Panel)
    .paint(&mut scene, Rect::new(0., 0., 200., 120.));

    let target = |x, y| scene.target_with_bounds(x, y).map(|(action, _)| action);
    assert_eq!(target(150., 20.), Some(Action::Tab(1)));
    assert_eq!(target(100., 66.), Some(Action::Volume));
    assert_eq!(target(100., 100.), Some(Action::Panel));
    assert_eq!(target(300., 100.), None);
}
