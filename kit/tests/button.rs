use std::time::{Duration, Instant};
use xen::{Element, Key, Primitive, Rect, Scene, element};
use xen_kit::{Button, Theme};

#[test]
fn disabled_surface_shields_every_nested_input_route() {
    let mut scene = Scene::default();
    let view = Rect::new(0., 0., 100., 80.);
    scene.reset(view);
    scene.hit(view, 1);
    scene.on_scroll(view, 1);
    let child = element(|s: &mut Scene<u8>, r| {
        s.quad(r, 0., 6);
        s.control(r, 3);
        s.on_scroll(r, 3);
        s.on_key(Key::Enter, 3);
    });
    let theme = Theme::dark();
    Button::new(2, child, &theme)
        .enabled(false)
        .paint(&mut scene, view.inset(12., 12.));
    assert!(matches!(
        scene.primitives.as_slice(),
        [Primitive::Quad { color, .. }, Primitive::Quad { color: 6, rect, .. }]
            if *color == theme.disabled && *rect == view.inset(12., 12.)
    ));
    assert!(!scene.has_target(2));
    assert!(!scene.has_target(3));
    assert!(!scene.has_scroll_target(3));
    assert_eq!(scene.scroll_target(5., 5.), Some(1));
    assert_eq!(scene.target(5., 5.), Some(1));
    assert_eq!(scene.target(40., 40.), None);
    assert_eq!(scene.scroll_target(40., 40.), None);
    assert_eq!(scene.key_target(Key::Enter), None);
    assert_eq!(scene.controls().next(), None);
}

#[test]
fn a_blocked_press_does_not_fall_through_to_the_parent() {
    let mut scene = Scene::default();
    let view = Rect::new(0., 0., 100., 50.);
    scene.reset(view);
    scene.control(view, 1);
    let theme = Theme {
        radius: 0.,
        ..Theme::light()
    };
    let child = element(|s: &mut Scene<u8>, bounds| s.hit(bounds, 3));
    Button::new(2, child, &theme)
        .enabled(false)
        .paint(&mut scene, view.inset(10., 10.));

    assert_eq!(scene.target_with_bounds(9., 20.), Some((1, view)));
    assert_eq!(scene.target_with_bounds(10., 20.), None);
    assert_eq!(scene.target(10., 20.), None);
    assert_eq!(scene.control_at(10., 20.), None);
}

#[test]
fn bare_buttons_leave_the_interior_unpainted_even_with_feedback() {
    let theme = Theme::dark();
    let view = Rect::new(0., 0., 120., 40.);
    let mut scene = Scene::default();
    let paint = |s: &mut Scene<u8>, enabled| {
        s.hit(view, 1);
        s.on_scroll(view, 1);
        let child = element(|s: &mut Scene<u8>, r| s.hit(r.band(0., 10.), 3));
        Button::new(2, child, &theme)
            .bare()
            .enabled(enabled)
            .named("Mute")
            .paint(s, view);
    };
    for (hovered, pressed) in [(None, None), (Some(2), None), (Some(2), Some(2))] {
        scene.reset(view);
        scene.feedback.hovered = hovered;
        scene.feedback.pressed = pressed;
        paint(&mut scene, true);
        assert!(scene.primitives.is_empty());
        assert_eq!(scene.control_at(60., 20.), Some(2));
        assert_eq!(scene.target(60., 5.), Some(3));
        let button = &scene.described()[0];
        assert_eq!(scene.name(button), "Mute");
        assert_eq!(button.target, Some(2));
    }
    scene.reset(view);
    scene.feedback.focused = Some(2);
    paint(&mut scene, true);
    let ink = |x, y| {
        scene.primitives.iter().any(|p| {
            matches!(p, Primitive::Quad { rect, clip, color, .. }
            if *color == theme.focus && rect.intersect(*clip).contains(x, y))
        })
    };
    assert!(ink(1., 20.) && ink(119., 20.) && ink(60., 1.) && ink(60., 39.));
    let interior = view.inset(theme.stroke, theme.stroke);
    for p in &scene.primitives {
        let Primitive::Quad {
            rect, clip, color, ..
        } = p
        else {
            panic!("expected a focus ring")
        };
        assert_eq!(*color, theme.focus);
        let inside = rect.intersect(*clip).intersect(interior);
        assert!(inside.w == 0. || inside.h == 0.);
    }
    scene.reset(view);
    scene.feedback.focused = Some(2);
    paint(&mut scene, false);
    assert!(scene.primitives.is_empty());
    assert!(scene.described()[0].blocked);
    assert_eq!(scene.target(60., 5.), None);
    assert_eq!(scene.target(60., 20.), None);
    assert_eq!(scene.scroll_target(60., 20.), None);
    assert_eq!(scene.controls().next(), None);
}

#[test]
fn borrowed_animation_uses_one_clock_and_stops_scheduling_at_rest() {
    let mut scene = Scene::default();
    let view = Rect::new(0., 0., 100., 80.);
    let start = Instant::now();
    let mut progress = 0;
    for t in [0, 25, 100] {
        scene.reset_at(view, start + Duration::from_millis(t));
        let animated = element(|s: &mut Scene<u8>, r| {
            progress = s.now().duration_since(start).as_millis();
            if progress < 100 {
                s.request_frame_in(Duration::from_millis(16));
            }
            s.quad(r, 2., progress as u32);
        });
        Button::new(2, animated, &Theme::dark()).paint(&mut scene, view);
        if t == 0 {
            scene.request_frame_in(Duration::from_millis(32));
        }
        assert_eq!(
            scene.next_frame(),
            (t < 100).then_some(Duration::from_millis(16))
        );
        assert_eq!(scene.control_at(50., 40.), Some(2));
        assert_eq!(progress, u128::from(t));
    }
}
