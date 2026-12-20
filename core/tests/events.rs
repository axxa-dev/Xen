use xen_scene::*;
#[test]
fn overlapping() {
    let mut s = Scene::default();
    let r = Rect::new(0., 0., 100., 50.);
    s.reset(r);
    s.hit(r, 1);
    s.clip(Rect::new(10., 10., 20., 20.), |s| s.hit(r, 2));
    assert_eq!(s.target(20., 20.), Some(2));
    assert_eq!(s.target(30., 20.), Some(1));
    assert_eq!(s.target(100., 20.), None);
    s.reset(r);
    assert_eq!(s.target(20., 20.), None);
}

#[test]
fn on_press_gives_a_later_child_only_its_visible_area() {
    let mut scene = Scene::default();
    let view = Rect::new(0., 0., 120., 60.);
    let clip = Rect::new(30., 10., 40., 25.);
    scene.reset(view);
    element(|s: &mut Scene<u8>, bounds| {
        s.clip(clip, |s| s.control(bounds, 2));
    })
    .on_press(1)
    .paint(&mut scene, view);

    assert_eq!(scene.target_with_bounds(69., 20.), Some((2, clip)));
    assert_eq!(scene.target_with_bounds(70., 20.), Some((1, view)));
}

#[test]
fn inert_keeps_paint_without_clipping_or_registering_its_child() {
    let mut scene = Scene::default();
    let view = Rect::new(0., 0., 100., 80.);
    scene.reset(view);
    scene.inert(view.inset(12., 12.), |s| {
        s.quad(view, 0., 1);
        s.hit(view, 1);
        s.control(view, 2);
        s.on_key(Key::Enter, 3);
        s.on_scroll(view, 4);
    });
    assert!(matches!(
        scene.primitives.as_slice(),
        [Primitive::Quad { clip, .. }] if *clip == view
    ));
    assert!(!scene.has_target(1));
    assert!(!scene.has_target(2));
    assert_eq!(scene.controls().next(), None);
    assert_eq!(scene.key_target(Key::Enter), None);
    assert!(!scene.has_scroll_target(4));
    assert_eq!(scene.only_scroll_target(), None);
}

#[test]
fn clipped_shield_blocks_only_earlier_pointer_and_wheel_targets() {
    let mut scene = Scene::default();
    let view = Rect::new(0., 0., 100., 80.);
    scene.reset(view);
    scene.hit(view, 1);
    scene.on_scroll(view, 2);
    scene.clip(view.inset(10., 10.), |s| {
        s.inert(view.band(0., 40.), |_| {});
    });
    assert_eq!(scene.target(10., 20.), None);
    assert_eq!(scene.scroll_target(10., 20.), None);
    for (x, y) in [(9., 20.), (10., 40.)] {
        assert_eq!(scene.target(x, y), Some(1));
        assert_eq!(scene.scroll_target(x, y), Some(2));
    }
    assert!(scene.has_scroll_target(2));
    assert_eq!(scene.only_scroll_target(), Some(2));

    scene.control(view, 3);
    assert_eq!(scene.target(10., 20.), Some(3));
    assert_eq!(scene.scroll_target(10., 20.), None);
    scene.on_scroll(view, 4);
    assert_eq!(scene.scroll_target(10., 20.), Some(4));
    assert_eq!(scene.only_scroll_target(), None);
}

#[test]
fn fully_shielded_scroll_regions_leave_navigation_and_capture() {
    let mut scene = Scene::default();
    let view = Rect::new(0., 0., 100., 80.);
    scene.reset(view);
    scene.on_scroll(view, 1);
    scene.inert(view, |_| {});
    assert_eq!(scene.scroll_target(20., 20.), None);
    assert_eq!(scene.only_scroll_target(), None);
    assert!(!scene.has_scroll_target(1));

    scene.on_scroll(view, 2);
    assert_eq!(scene.scroll_target(20., 20.), Some(2));
    assert_eq!(scene.only_scroll_target(), Some(2));
    assert!(scene.has_scroll_target(2));

    scene.inert(view.band(0., 40.), |_| {});
    scene.inert(Rect::new(0., 40., 99., 40.), |_| {});
    assert_eq!(scene.scroll_target(99., 40.), Some(2));
    assert_eq!(scene.only_scroll_target(), Some(2));
    assert!(scene.has_scroll_target(2));
    scene.inert(Rect::new(99., 40., 1., 40.), |_| {});
    assert_eq!(scene.only_scroll_target(), None);
    assert!(!scene.has_scroll_target(2));
}

#[test]
fn modal_replaces_earlier_interactions_but_preserves_paint_and_clip() {
    let mut scene = Scene::default();
    let view = Rect::new(0., 0., 100., 80.);
    let clip = view.inset(10., 10.);
    scene.reset(view);
    scene.quad(view, 0., 1);
    scene.hit(view, 1);
    scene.control(view, 2);
    scene.on_key(Key::Enter, 3);
    scene.on_scroll(view, 4);
    scene.clip(clip, |s| {
        s.modal(|s| {
            assert_eq!(s.controls().next(), None);
            s.control(view, 5);
            s.on_key(Key::Back, 6);
            s.on_scroll(view, 7);
        });
    });
    assert!(matches!(
        scene.primitives.as_slice(),
        [Primitive::Quad { color: 1, .. }]
    ));
    assert!(!scene.has_target(1));
    assert!(!scene.has_target(2));
    assert!(!scene.has_scroll_target(4));
    assert_eq!(scene.key_target(Key::Enter), None);
    assert_eq!(scene.target(5., 5.), None);
    assert_eq!(scene.scroll_target(5., 5.), None);
    assert_eq!(scene.target_with_bounds(20., 20.), Some((5, clip)));
    assert!(scene.controls().eq([5]));
    assert_eq!(scene.key_target(Key::Back), Some(6));
    assert_eq!(scene.scroll_target(20., 20.), Some(7));
    assert_eq!(scene.only_scroll_target(), Some(7));
}

#[test]
fn a_modal_inside_inert_content_cannot_replace_the_parent_map() {
    let mut scene = Scene::default();
    let view = Rect::new(0., 0., 100., 80.);
    scene.reset(view);
    scene.control(view, 1);
    scene.on_key(Key::Enter, 1);
    scene.on_scroll(view, 1);
    scene.inert(view.inset(10., 10.), |s| {
        s.modal(|s| {
            s.control(view, 2);
            s.on_key(Key::Enter, 2);
            s.on_scroll(view, 2);
        });
    });
    assert_eq!(scene.target(5., 5.), Some(1));
    assert!(scene.controls().eq([1]));
    assert_eq!(scene.key_target(Key::Enter), Some(1));
    assert_eq!(scene.only_scroll_target(), Some(1));
}

#[test]
fn motion_preserves_endpoints_in_both_directions() {
    let a = Rect::new(0., 2., 120., 40.);
    let b = Rect::new(160., 2., 120., 40.);
    for (from, to) in [(a, b), (b, a)] {
        for motion in [Motion::Squeeze, Motion::Stretch] {
            assert_eq!(motion.sample(from, to, -1.), from);
            assert_eq!(motion.sample(from, to, 2.), to);
        }
        let drop = Motion::Squeeze.sample(from, to, 0.5);
        assert_eq!(drop.w, drop.h);
        let stretched = Motion::Stretch.sample(from, to, 0.5);
        assert!(
            stretched.w > from.w && stretched.x >= a.x && stretched.x + stretched.w <= b.x + b.w
        );
    }
}

#[test]
fn keyboard_and_wheel_targets_belong_only_to_the_live_scene() {
    let mut scene = Scene::default();
    let view = Rect::new(0., 0., 120., 160.);
    scene.reset(view);
    scene.on_key(Key::Back, 1);
    scene.on_scroll(view, 2);
    assert_eq!(scene.only_scroll_target(), Some(2));
    scene.clip(Rect::new(10., 10., 50., 50.), |s| {
        s.on_key(Key::Back, 3);
        s.on_scroll(view, 4);
        s.hit(view, 5);
    });
    assert_eq!(scene.key_target(Key::Back), Some(3));
    assert_eq!(scene.scroll_target(35., 25.), Some(4));
    assert_eq!(scene.scroll_target(60., 25.), Some(2));
    assert_eq!(scene.only_scroll_target(), None);
    assert_eq!(scene.target(35., 25.), Some(5));
    scene.reset(view);
    assert_eq!(scene.key_target(Key::Back), None);
    assert_eq!(scene.scroll_target(35., 25.), None);
}

#[test]
fn retarget_preserves_position_then_stops_and_respects_reduced_motion() {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let duration = Duration::from_millis(300);
    let left = Rect::new(1.25, 4., 98.5, 35.);
    let right = Rect::new(105., 4., 98., 35.);
    for curve in [Motion::Squeeze, Motion::Stretch] {
        let mut transition = Transition::default();
        assert_eq!(
            transition.update(curve, left, start, duration),
            (left, false)
        );
        assert_eq!(
            transition.update(curve, right, start, duration),
            (left, true)
        );
        let half = start + duration / 2;
        let (here, active) = transition.update(curve, right, half, duration);
        assert!(active && here != left && here != right);
        assert_eq!(transition.update(curve, left, half, duration), (here, true));
        assert_eq!(
            transition.update(curve, left, half + duration, duration),
            (left, false)
        );
        assert_eq!(
            transition.update(curve, right, half + duration, Duration::ZERO),
            (right, false)
        );
        assert_eq!(
            transition.update(curve, right, half + duration * 5, duration),
            (right, false)
        );
    }
}

#[test]
fn modifier_bits_combine_independently() {
    let bits = [
        Modifiers::SHIFT,
        Modifiers::CONTROL,
        Modifiers::ALT,
        Modifiers::META,
    ];
    for mask in 0..16 {
        let mut mods = Modifiers::default();
        for (i, bit) in bits.into_iter().enumerate() {
            if mask & (1 << i) != 0 {
                mods = mods | bit;
            }
        }
        assert_eq!(mods.is_empty(), mask == 0);
        assert_eq!(mods.shift(), mask & 1 != 0);
        assert_eq!(mods.control(), mask & 2 != 0);
        assert_eq!(mods.alt(), mask & 4 != 0);
        assert_eq!(mods.meta(), mask & 8 != 0);
        assert_eq!(mods | mods, mods);
    }
}

#[test]
fn a_keystroke_keeps_layout_value_and_inserted_text_distinct() {
    let key = const { Keystroke::new(KeyValue::Character("E")) };
    assert_eq!(key.text, None);
    assert!(key.modifiers.is_empty());
    assert!(!key.repeat);

    let stroke = key.text("É").modifiers(Modifiers::SHIFT).repeat(true);
    assert_eq!(stroke.key, KeyValue::Character("E"));
    assert_eq!(stroke.text, Some("É"));
    assert!(stroke.modifiers.shift());
    assert!(stroke.repeat);
}

#[test]
fn named_keys_keep_ui_events_spellings_in_debug_output() {
    for (key, name) in [
        (NamedKey::AltGraph, "AltGraph"),
        (NamedKey::ArrowLeft, "ArrowLeft"),
        (NamedKey::F35, "F35"),
        (NamedKey::MediaPlayPause, "MediaPlayPause"),
        (NamedKey::AudioVolumeMute, "AudioVolumeMute"),
        (NamedKey::BrowserBack, "BrowserBack"),
    ] {
        assert_eq!(format!("{key:?}"), name);
    }
}
