//! What a scene does with a window that stands inside it (D-0056).
use std::time::Instant;
use xen_scene::{
    Description, DragOffer, Pointer, Primitive, Radii, Rect, Resource, Role, Scene, ScrollAxis,
    Transform,
};

const PAGE: Rect = Rect::new(0., 0., 400., 300.);
const AT: Rect = Rect::new(100., 50., 200., 100.);

fn scene() -> Scene<u8> {
    at(1., 1.)
}

fn at(zoom: f32, system: f32) -> Scene<u8> {
    let mut scene = Scene::default();
    scene.reset_at(PAGE, Instant::now());
    scene.ui_scale = zoom;
    scene.system_scale = system;
    scene
}

/// What a window of this size composed.
fn inner(size: (f32, f32), paint: impl FnOnce(&mut Scene<u8>)) -> Scene<u8> {
    let mut scene = Scene::default();
    scene.reset_at(Rect::new(0., 0., size.0, size.1), Instant::now());
    paint(&mut scene);
    scene
}

/// Every quad, where it is seen and in which colour, in the root coordinates of the scene.
fn quads(scene: &Scene<u8>) -> Vec<(Rect, u32)> {
    let mut map = Transform::default();
    let mut seen = Vec::new();
    for one in &scene.primitives {
        match one {
            Primitive::Transform(to) => map = *to,
            Primitive::Quad {
                rect, clip, color, ..
            } => seen.push((map.rect(rect.intersect(*clip)), *color)),
            _ => {}
        }
    }
    seen
}

fn shape(scene: &Scene<u8>) -> String {
    let kinds = scene.primitives.iter().map(|one| match one {
        Primitive::Quad { color, .. } => format!("{color:x}"),
        Primitive::Text { range, .. } => scene.text[range.clone()].to_owned(),
        Primitive::Transform(_) => "@".to_owned(),
        Primitive::RoundedStart { .. } => "(".to_owned(),
        Primitive::LayerStart => "[".to_owned(),
        Primitive::LayerEnd { .. } => "]".to_owned(),
        _ => "?".to_owned(),
    });
    kinds.collect::<Vec<_>>().join(" ")
}

#[test]
fn it_is_painted_in_its_place_and_order_and_taken_out_again() {
    let mut scene = scene();
    scene.quad(PAGE, 0., 0x1);
    scene.window(7, AT);
    scene.label(110., 60., 12., false, 0, "over");
    let view = inner((200., 100.), |s| {
        s.quad(Rect::new(0., 0., 200., 100.), 0., 0x2);
        s.label(4., 4., 12., false, 0, "in");
        // More than it has room for.
        s.quad(Rect::new(150., 90., 100., 100.), 0., 0x3);
    });
    let before = (shape(&scene), scene.text.clone());
    for _ in 0..2 {
        scene.fill(0, &view, false);
        assert_eq!(shape(&scene), "1 @ 2 in 3 @ over");
        assert_eq!(
            quads(&scene)[1..],
            [
                (AT, 0x2),
                (Rect::new(250., 140., 50., 10.), 0x3), // cut to its place
            ]
        );
        scene.empty();
        assert_eq!((shape(&scene), scene.text.clone()), before);
    }
}

#[test]
fn several_are_filled_in_any_order_and_one_within_another() {
    let mut deepest = inner((20., 10.), |s| s.quad(Rect::new(0., 0., 20., 10.), 0., 0x4));
    let mut middle = inner((200., 100.), |s| {
        s.quad(Rect::new(0., 0., 200., 100.), 0., 0x2);
        s.window(9, Rect::new(10., 10., 20., 10.));
        s.quad(Rect::new(0., 0., 5., 5.), 0., 0x3);
    });
    let other = inner((50., 50.), |s| s.quad(Rect::new(0., 0., 50., 50.), 0., 0x5));
    let mut scene = scene();
    scene.window(7, AT);
    scene.quad(PAGE, 0., 0x1);
    scene.window(8, Rect::new(0., 0., 50., 50.));
    middle.fill(0, &deepest, false);
    scene.fill(0, &middle, false);
    scene.fill(1, &other, false);
    let colours: Vec<_> = quads(&scene).into_iter().map(|(_, color)| color).collect();
    assert_eq!(colours, [2, 4, 3, 1, 5]);
    assert_eq!(quads(&scene)[1].0, Rect::new(110., 60., 20., 10.));
    scene.empty();
    middle.empty();
    assert_eq!(quads(&scene).len(), 1);
    assert_eq!(quads(&middle).len(), 2);
    // The other way around is the same.
    middle.fill(0, &deepest, false);
    scene.fill(1, &other, false);
    scene.fill(0, &middle, false);
    let again: Vec<_> = quads(&scene).into_iter().map(|(_, color)| color).collect();
    assert_eq!(again, colours);
    scene.empty();
    deepest.empty();
    assert_eq!(quads(&scene).len(), 1);
}

#[test]
fn groups_and_clips_around_it_apply_to_it() {
    let mut scene = at(2., 1.5);
    scene.clip(Rect::new(0., 0., 400., 100.), |s| {
        let half = Transform {
            scale: 0.5,
            translation: (20., 40.),
        };
        s.transform(half, |s| s.window(7, AT));
    });
    let one = scene.windows()[0];
    assert_eq!(one.bounds, Rect::new(70., 65., 100., 50.));
    assert_eq!(one.seen, Rect::new(70., 65., 100., 35.));
    assert_eq!((one.size, one.scale), ((200., 100.), 0.5));
    // It has a zoom of its own: its units are made as large as the system's are here.
    let mut view = inner((400., 200.), |s| {
        s.quad(Rect::new(0., 0., 400., 200.), 0., 0x2);
        s.quad(Rect::new(40., 20., 40., 20.), 0., 0x3);
    });
    view.ui_scale = 1.;
    scene.fill(0, &view, false);
    assert_eq!(quads(&scene)[0].0, one.seen);
    assert_eq!(quads(&scene)[1].0, Rect::new(80., 70., 10., 5.));
    assert!(matches!(
        scene.primitives.last(),
        Some(Primitive::Transform(map)) if *map == Transform::default()
    ));
}

#[test]
fn a_group_with_nothing_else_in_it_is_one() {
    let view = inner((200., 100.), |s| {
        s.quad(Rect::new(0., 0., 200., 100.), 0., 0x2)
    });
    let mut scene = scene();
    scene.opacity(0.5, |s| s.clip_rounded(AT, 9., |s| s.window(7, AT)));
    scene.fill(0, &view, false);
    assert_eq!(shape(&scene), "[ ( @ 2 @ ] ]");
    scene.empty();
    // One that is faded out is not painted, and is pressed as everything else there is.
    scene.quad(PAGE, 0., 0x1);
    scene.opacity(0., |s| {
        s.quad(PAGE, 0., 0x3);
        s.window(8, Rect::new(0., 200., 50., 50.));
    });
    scene.quad(PAGE, 0., 0x4);
    scene.fill(1, &view, false);
    assert_eq!(shape(&scene), "[ ( @ ] ] 1 4");
    assert!(scene.window_at(Pointer::Mouse, 10., 210.).is_some());
    scene.empty();
}

#[test]
fn it_begins_and_ends_where_a_rectangle_in_its_place_would() {
    // One and a quarter pixels to a unit.
    let mut scene = at(1., 1.25);
    scene.window(7, Rect::new(201., 10., 333., 100.));
    let one = scene.windows()[0];
    let pixels = |at: f32| at * 1.25;
    assert_eq!(pixels(one.bounds.x), 251.);
    assert_eq!(pixels(one.bounds.x + one.size.0), 668.);
    // One that is seen through a group keeps the size it was given, whatever the pixels make of it.
    let mut scene = at(1., 1.);
    let shrunk = Transform {
        scale: 0.3,
        translation: (0.4, 0.),
    };
    scene.transform(shrunk, |s| s.window(7, AT));
    assert_eq!(scene.windows()[0].size, (200., 100.));
}

#[test]
fn it_shows_what_is_under_it_unless_it_has_a_backdrop_and_its_outline_cuts_it() {
    let mut scene = scene();
    scene.window(7, AT);
    let bare = inner((200., 100.), |_| {});
    scene.fill(0, &bare, false);
    assert!(quads(&scene).is_empty());
    scene.empty();
    let dressed = inner((200., 100.), |s| {
        s.window_backdrop(0x0);
        s.window_outline([8., 8., 0., 0.]);
    });
    scene.fill(0, &dressed, false);
    assert_eq!(shape(&scene), "@ ( 0 ] @");
    assert_eq!(quads(&scene), [(AT, 0)]);
    assert!(scene.primitives.iter().any(|one| matches!(
        one,
        Primitive::RoundedStart { radii: Radii([8., 8., 0., 0.]), rect } if (rect.w, rect.h) == (200., 100.)
    )));
}

#[test]
fn it_takes_the_pointer_where_nothing_registered_later_does() {
    let mut scene = scene();
    scene.control(PAGE, 1);
    scene.on_hover(PAGE, 1);
    scene.window(7, AT);
    let mouse = Pointer::Mouse;
    let id = |scene: &Scene<u8>, x, y| scene.window_at(mouse, x, y).map(|one| one.id);
    assert_eq!(id(&scene, 150., 80.), Some(7));
    assert_eq!(
        scene.target(150., 80.),
        None,
        "what lies under it is not pressed"
    );
    assert_eq!(scene.hover_target(150., 80.), None);
    assert_eq!(
        (id(&scene, 50., 80.), scene.target(50., 80.)),
        (None, Some(1))
    );
    // A list that opens over it, and content that takes every button.
    scene.hit(Rect::new(100., 50., 50., 100.), 2);
    scene.on_buttons(Rect::new(250., 50., 50., 100.), 3);
    assert_eq!(
        (id(&scene, 120., 80.), scene.target(120., 80.)),
        (None, Some(2))
    );
    assert_eq!(id(&scene, 260., 80.), None);
    assert_eq!(id(&scene, 200., 80.), Some(7));
    // What only looks on takes nothing.
    scene.on_hover(PAGE, 4);
    scene.cursor(PAGE, xen_scene::Cursor::Wait);
    assert_eq!(id(&scene, 200., 80.), Some(7));
}

#[test]
fn a_touch_passes_through_a_control_that_is_not_for_touch() {
    let mut scene = scene();
    scene.window(7, AT);
    scene.scroll_control(AT, 2, ScrollAxis::Vertical, false);
    let at = |scene: &Scene<u8>, pointer| scene.window_at(pointer, 150., 80.).map(|one| one.id);
    assert_eq!(at(&scene, Pointer::Mouse), None);
    assert_eq!(at(&scene, Pointer::Touch(0)), Some(7));
}

#[test]
fn the_wheel_and_what_is_carried_come_back_to_the_scene_around_it() {
    let mut scene = scene();
    scene.on_scroll(PAGE, 1);
    scene.on_wheel(PAGE, 1);
    scene.on_carry(PAGE, 2);
    scene.window(7, AT);
    let wheeled = |scene: &Scene<u8>| scene.window_wheeled_at(150., 80.).map(|one| one.id);
    let carried = |scene: &Scene<u8>| scene.window_carried_at(150., 80.).map(|one| one.id);
    assert_eq!((wheeled(&scene), carried(&scene)), (Some(7), Some(7)));
    assert_eq!(scene.scroll_target(150., 80.), Some(1));
    assert_eq!(scene.wheel_target(150., 80.), Some(1));
    assert_eq!(scene.carry_target(150., 80.), Some(2));
    // A place registered over it is asked first, and does not keep the pointer from it.
    scene.on_carry(AT, 3);
    assert_eq!(
        (carried(&scene), scene.carry_target(150., 80.)),
        (None, Some(3))
    );
    assert!(scene.window_at(Pointer::Mouse, 150., 80.).is_some());
    // So is a list, for the wheel.
    scene.on_scroll(AT, 4);
    assert_eq!(
        (wheeled(&scene), scene.scroll_target(150., 80.)),
        (None, Some(4))
    );
}

#[test]
fn it_is_cut_to_the_curve_of_a_clip_for_the_pointer_too() {
    let mut scene = scene();
    scene.clip_rounded(AT, 40., |s| s.window(7, AT));
    assert!(scene.window_at(Pointer::Mouse, 102., 52.).is_none());
    assert!(scene.window_at(Pointer::Mouse, 150., 80.).is_some());
    // Out of sight it is not shown at all.
    scene.clip(Rect::new(0., 0., 10., 10.), |s| s.window(8, AT));
    assert_eq!(scene.windows().len(), 1);
}

#[test]
fn it_is_a_stop_of_the_tab_key_until_a_layer_shuts_it_off() {
    let mut scene = scene();
    scene.control(Rect::new(0., 0., 10., 10.), 1);
    scene.window(7, AT);
    scene.control(Rect::new(0., 20., 10., 10.), 2);
    assert_eq!(scene.controls().collect::<Vec<_>>(), [1, 7, 2]);
    assert_eq!(scene.controls().rev().collect::<Vec<_>>(), [2, 7, 1]);
    scene.modal(|s| s.control(Rect::new(0., 40., 10., 10.), 3));
    assert_eq!(scene.controls().collect::<Vec<_>>(), [3]);
    // Still painted, and out of reach.
    let one = scene.windows()[0];
    assert!(!one.reached && one.id == 7);
    assert!(scene.window_at(Pointer::Mouse, 150., 80.).is_none());
    assert!(scene.window_carried_at(150., 80.).is_none());
    // One in inert content never was within reach.
    scene.inert(PAGE, |s| s.window(8, AT));
    assert_eq!(scene.windows().iter().filter(|one| one.reached).count(), 0);
    // One on the layer is.
    scene.modal(|s| s.window(9, AT));
    let at = scene.window_at(Pointer::Mouse, 150., 80.).map(|one| one.id);
    assert_eq!(at, Some(9));
}

#[test]
fn it_is_shown_where_it_was_named_last() {
    let mut scene = scene();
    scene.window(7, AT);
    scene.window(7, Rect::new(0., 200., 50., 50.));
    assert_eq!(scene.windows().len(), 1);
    assert_eq!(scene.windows()[0].bounds.y, 200.);
    assert!(scene.window_at(Pointer::Mouse, 150., 80.).is_none());
    assert_eq!(scene.controls().count(), 1);
    // Nowhere and nothing is no place.
    scene.window(8, Rect::new(f32::NAN, 0., 50., 50.));
    scene.window(8, Rect::new(10., 10., 0.2, 50.));
    assert_eq!(scene.windows().len(), 1);
}

/// Where the place `slot` shows a window that composed `inner`, and at which scale.
fn place(scene: &Scene<u8>, slot: usize, inner: &Scene<u8>) -> Option<(Rect, f32)> {
    scene.window_place(&scene.windows()[slot], inner)
}

#[test]
fn a_mirror_shows_it_once_more_as_large_as_it_fits() {
    let view = inner((200., 100.), |s| {
        s.quad(Rect::new(0., 0., 200., 100.), 0., 0x2);
        s.quad(Rect::new(180., 80., 20., 20.), 0., 0x3);
    });
    let mut scene = scene();
    scene.mirror(7, Rect::new(0., 0., 100., 100.));
    scene.window(7, AT);
    scene.mirror(7, Rect::new(0., 200., 400., 100.));
    let named: Vec<_> = (scene.windows().iter())
        .map(|one| (one.mirrored, one.bounds.x))
        .collect();
    assert_eq!(named, [(true, 0.), (false, 100.), (true, 0.)]);
    assert_eq!(
        place(&scene, 0, &view),
        Some((Rect::new(0., 25., 100., 50.), 0.5))
    );
    assert_eq!(place(&scene, 1, &view), Some((AT, 1.)));
    assert_eq!(
        place(&scene, 2, &view),
        Some((Rect::new(100., 200., 200., 100.), 1.))
    );
    for slot in 0..3 {
        scene.fill(slot, &view, false);
    }
    let seen: Vec<_> = quads(&scene).into_iter().map(|(at, _)| at).collect();
    assert_eq!(
        seen,
        [
            Rect::new(0., 25., 100., 50.),
            Rect::new(90., 65., 10., 10.),
            AT,
            Rect::new(280., 130., 20., 20.),
            Rect::new(100., 200., 200., 100.),
            Rect::new(280., 280., 20., 20.),
        ]
    );
    scene.empty();
    assert!(quads(&scene).is_empty());
}

#[test]
fn a_mirror_has_the_units_of_neither_and_the_pixels_of_both() {
    // Its own zoom is two and its screen has a pixel and a half to a unit: 100 by 50 system units, 150 by 75 pixels.
    let mut view = inner((50., 25.), |s| s.quad(Rect::new(0., 0., 10., 5.), 0., 0x2));
    (view.ui_scale, view.system_scale) = (2., 1.5);
    let mut scene = at(0.5, 2.);
    // One pixel is one unit here.
    scene.mirror(7, Rect::new(10., 10., 150.4, 90.));
    let (bounds, scale) = place(&scene, 0, &view).unwrap();
    assert_eq!((bounds, scale), (Rect::new(10., 18., 150., 75.), 1.5));
    scene.fill(0, &view, false);
    // Ten of its units are twenty of its system's, and those are thirty pixels on every screen.
    assert_eq!(quads(&scene)[0].0, Rect::new(10., 18., 30., 15.));
    scene.empty();
    // A place that is not of its size takes no part of a pixel into account.
    scene.mirror(8, Rect::new(0., 0., 75., 75.));
    assert_eq!(place(&scene, 1, &view).unwrap().1, 0.75);
    // It is cut like anything else, and scaled by the groups around it.
    let half = Transform {
        scale: 0.5,
        translation: (0., 0.),
    };
    scene.clip(Rect::new(0., 0., 60., 300.), |s| {
        s.transform(half, |s| s.mirror(9, Rect::new(20., 20., 150., 75.)));
    });
    assert_eq!(
        place(&scene, 2, &view),
        Some((Rect::new(10., 10., 75., 37.5), 0.75))
    );
    assert_eq!(scene.windows()[2].seen, Rect::new(10., 10., 50., 37.5));
}

#[test]
fn a_mirror_of_nothing_shows_nothing() {
    let mut scene = scene();
    scene.mirror(7, AT);
    let never = Scene::default();
    assert_eq!(place(&scene, 0, &never), None);
    scene.fill(0, &never, true);
    assert!(quads(&scene).is_empty());
    scene.empty();
    // A host that has no such window takes the place away. What is under it is no more reached than before.
    scene.control(AT, 1);
    scene.mirror(8, AT);
    scene.forget_window(1);
    scene.forget_window(0);
    assert!(scene.windows().is_empty());
    assert!(scene.window_at(Pointer::Mouse, 150., 80.).is_none());
    assert_eq!(scene.target(150., 80.), None);
    assert_eq!(scene.controls().collect::<Vec<_>>(), [1]);
}

#[test]
fn it_is_one_stop_however_often_it_is_shown() {
    let mut scene = scene();
    scene.mirror(7, Rect::new(0., 0., 50., 50.));
    scene.control(Rect::new(60., 0., 20., 20.), 1);
    scene.window(7, AT);
    scene.mirror(7, Rect::new(0., 200., 50., 50.));
    assert_eq!(scene.controls().collect::<Vec<_>>(), [7, 1]);
    // Every place is reached by a pointer.
    for (x, y) in [(5., 5.), (150., 80.), (5., 205.)] {
        let one = scene.window_at(Pointer::Mouse, x, y).unwrap();
        assert!(one.id == 7 && one.reached);
    }
    // Under a layer it is no stop, and on the layer it is one.
    scene.modal(|s| s.mirror(7, Rect::new(0., 0., 50., 50.)));
    assert_eq!(scene.controls().collect::<Vec<_>>(), [7]);
}

#[test]
fn its_faces_and_descriptions_go_along() {
    let mut scene = scene();
    let (own, other) = (Resource::embedded(b"own"), Resource::embedded(b"other"));
    scene.fallback_fonts.push(own.clone());
    let shelf = Description::new(Role::Group, PAGE);
    scene.describe(shelf, |s| {
        s.window(7, AT);
        s.label(0., 0., 12., false, 0, "Shelf");
    });
    let mut view = inner((200., 100.), |s| {
        s.describe(
            Description::new(Role::Button, Rect::new(10., 10., 40., 20.)).target(5),
            |s| s.label(12., 12., 12., false, 0, "Open"),
        );
    });
    view.fallback_fonts.extend([own, other.clone()]);
    scene.fill(0, &view, false);
    let faces: Vec<_> = scene.fallback_fonts.iter().map(Resource::id).collect();
    assert_eq!((faces.len(), faces[1]), (2, other.id()));
    assert_eq!(scene.described().len(), 1);
    scene.empty();
    assert_eq!(scene.fallback_fonts.len(), 1);

    scene.fill(0, &view, true);
    let read = |scene: &Scene<u8>| {
        let named = |one| (scene.name(one).into_owned(), one.bounds, one.parent);
        scene.described().iter().map(named).collect::<Vec<_>>()
    };
    assert_eq!(
        read(&scene),
        [
            ("Shelf".to_owned(), PAGE, None),
            ("Open".to_owned(), Rect::new(110., 60., 40., 20.), Some(0)),
        ]
    );
    // An identity of the other window means nothing here.
    assert_eq!(scene.described()[1].target, None);
    scene.empty();
    assert_eq!(read(&scene), [("Shelf".to_owned(), PAGE, None)]);
}

#[test]
fn a_drag_offer_beside_it_is_what_it_was() {
    let mut scene = scene();
    scene.hit_with_drag(PAGE, 1, DragOffer::ScrollOnly);
    scene.window(7, AT);
    let (id, _, offer) = scene.target_with_drag(10., 10.).unwrap();
    assert_eq!((id, offer), (1, DragOffer::ScrollOnly));
}
