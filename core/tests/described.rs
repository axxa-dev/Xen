use std::borrow::Cow;
use xen_scene::{Description, Element, Key, Picture, Primitive, Rect, Role, Scene};

fn frame() -> (Scene<u8>, Rect) {
    let mut scene = Scene::default();
    let view = Rect::new(0., 0., 120., 60.);
    scene.reset(view);
    (scene, view)
}

fn label(s: &mut Scene<u8>, text: &str) {
    s.label(8., 4., 16., false, 0xffffff, text);
}

#[test]
fn names_follow_the_paint_scope_not_the_text_buffer_or_sibling_order() {
    let (mut s, view) = frame();
    label(&mut s, "before");
    s.describe(Description::new(Role::Group, view), |s| {
        label(s, "Save");
        s.quad(view, 2., 0);
        s.describe(Description::new(Role::Button, view).name("Disk"), |s| {
            s.describe(Description::new(Role::Text, view), |s| label(s, "as"));
        });
        s.describe(Description::new(Role::Text, view), |s| label(s, "PDF"));
    });
    s.describe(Description::new(Role::Image, view), |_| {});
    label(&mut s, "after");

    let [group, button, child, sibling, image] = s.described() else {
        panic!("expected one record per visible description");
    };
    assert_eq!(s.name(group), "Save as PDF");
    assert_eq!(s.name(button), "Disk");
    assert!(matches!(s.name(child), Cow::Borrowed("as")));
    assert_eq!(s.name(sibling), "PDF");
    assert_eq!(s.name(image), "");
    assert_eq!(group.parent, None);
    assert_eq!(button.parent, Some(0));
    assert_eq!(child.parent, Some(1));
    assert_eq!(sibling.parent, Some(0));
    assert_eq!(image.parent, None);
}

#[test]
fn field_values_do_not_become_names_even_through_an_ancestor() {
    let (mut s, view) = frame();
    s.describe(Description::new(Role::Group, view), |s| {
        label(s, "Account");
        s.describe(Description::new(Role::TextField, view), |s| {
            label(s, "input")
        });
        s.describe(Description::new(Role::TextField, view).name("Code"), |s| {
            label(s, "1234");
        });
        label(s, "settings");
    });
    let names: Vec<_> = s.described().iter().map(|r| s.name(r)).collect();
    assert_eq!(names, ["Account settings", "", "Code"]);
}

#[test]
fn clipping_limits_the_record_but_never_skips_or_clips_its_paint() {
    let (mut s, view) = frame();
    let clip = Rect::new(20., 10., 50., 30.);
    s.clip(clip, |s| {
        s.describe(Description::new(Role::Group, view.band(40., 20.)), |s| {
            s.control(view, 7);
            s.describe(Description::new(Role::Button, view.band(0., 25.)), |s| {
                s.quad(view, 0., 1);
            });
        });
    });
    let [visible] = s.described() else {
        panic!("fully clipped record should be omitted");
    };
    assert_eq!(visible.parent, None);
    assert_eq!(visible.bounds, Rect::new(20., 10., 50., 15.));
    assert_eq!(s.target_with_bounds(25., 35.), Some((7, clip)));
    assert!(matches!(s.primitives[..], [Primitive::Quad { clip: r, .. }] if r == clip));
}

#[test]
fn blocking_uses_the_same_inert_and_modal_boundaries_as_interactions() {
    let (mut s, view) = frame();
    let control = |s: &mut Scene<u8>, id| {
        s.describe(Description::new(Role::Button, view).target(id), |s| {
            s.control(view, id);
        });
    };
    s.inert(view, |s| control(s, 1));
    control(&mut s, 2);
    s.inert(view, |s| s.modal(|s| control(s, 3)));
    assert!(
        s.described()
            .iter()
            .map(|r| r.blocked)
            .eq([true, false, true])
    );
    assert!(s.controls().eq([2]));
    s.modal(|s| {
        control(s, 4);
        s.inert(view, |s| control(s, 5));
    });
    control(&mut s, 6);
    for r in s.described() {
        assert_eq!(r.blocked, !s.has_target(r.target.unwrap()));
    }
    assert!(s.controls().eq([4, 6]));
    s.reset(view);
    assert!(s.described().is_empty());
    control(&mut s, 7);
    assert!(!s.described()[0].blocked);
    assert_eq!(s.described()[0].parent, None);
}

#[test]
fn describing_does_not_change_primitives_or_event_routes() {
    let picture = Picture::rgba(1, 1, [1, 2, 3, 255]).unwrap();
    let compose = |describe: bool| {
        let (mut s, view) = frame();
        let paint = |s: &mut Scene<u8>| {
            s.control(view, 1);
            s.hit(view.band(0., 10.), 2);
            s.on_scroll(view, 3);
            s.on_key(Key::Enter, 4);
            s.quad(view, 3., 0x123456);
            label(s, "Go");
            (&picture).paint(s, view);
        };
        if describe {
            let description = Description::new(Role::Button, view.inset(20., 10.))
                .target(99)
                .name("Start");
            s.describe(description, paint);
        } else {
            paint(&mut s);
        }
        let [
            Primitive::Quad {
                rect,
                radii,
                color,
                clip,
                ..
            },
            Primitive::Text {
                x,
                y,
                size,
                bold,
                typeface: None,
                ligatures,
                weight: 0,
                slant: 0.,
                range,
                color: ink,
                clip: text_clip,
            },
            Primitive::Image {
                rect: image_rect,
                clip: image_clip,
                image,
            },
        ] = s.primitives.as_slice()
        else {
            panic!("unexpected painting");
        };
        let primitives = (
            (*rect, *radii, *color, *clip),
            (
                *x,
                *y,
                *size,
                *bold,
                *ligatures,
                range.clone(),
                *ink,
                *text_clip,
            ),
            (*image_rect, *image_clip, image.resource().id()),
        );
        let routes = (
            s.target_with_bounds(1., 1.),
            s.control_at(30., 15.),
            s.controls().collect::<Vec<_>>(),
            s.scroll_target(30., 15.),
            s.key_target(Key::Enter),
        );
        (primitives, s.text, routes)
    };
    assert_eq!(compose(true), compose(false));
}
