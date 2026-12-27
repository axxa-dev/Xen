use xen_scene::{ListState, Rect, Scene, Scroll};

#[test]
fn relative_placement_preserves_scroll_origin_and_clips_only_when_painted() {
    let panel = Rect::new(30., 60., 120., 80.);
    let row = panel.band(-15., 40.);
    let button = row.at(8., 4., 32., 25.);
    assert_eq!(row, Rect::new(30., 45., 120., 40.));
    assert_eq!(button, Rect::new(38., 49., 32., 25.));
    let mut scene = Scene::default();
    scene.reset(Rect::new(0., 0., 240., 240.));
    scene.hit(panel, 1);
    scene.clip(panel, |scene| {
        scene.hit(button, 2);
        let empty = row.at(9., 21., -4., -8.);
        assert_eq!((empty.w, empty.h), (0., 0.));
        scene.hit(empty, 3);
    });
    assert_eq!(scene.target(39., 59.9), None);
    assert_eq!(scene.target(39., 60.), Some(2));
    assert_eq!(scene.target(39., 66.), Some(2));
    assert_eq!(scene.target(70., 66.), Some(1));
    assert_eq!(scene.target(39., 74.), Some(1));
}

#[test]
fn partitions_keep_outer_edges_and_collapse_when_crowded() {
    let r = Rect::new(12., 20., 110., 70.).inset(5., 3.);
    let [l, r] = r.columns(8.);
    assert_eq!(l, Rect::new(17., 23., 46., 64.));
    assert_eq!(r, Rect::new(71., 23., 46., 64.));
    let [a, b, c] = r.rows(5.);
    assert_eq!(a.h, 18.);
    assert_eq!(b.y, 46.);
    assert_eq!(c.y + c.h, 87.);
    let [a, b] = l.columns(100.);
    assert_eq!((a.w, b.w, b.x), (0., 0., l.x + l.w));
    assert_eq!(l.inset(60., 1.).w, 0.);
}

#[test]
fn virtual_rows_have_local_coordinates_and_clipped_hits() {
    let view = Rect::new(5., 10., 140., 100.);
    let mut list = ListState::default();
    let mut scene = Scene::<usize>::default();
    let draw = |list: &mut ListState, scene: &mut Scene<usize>, count: usize, clip: Rect| {
        let mut rows = Vec::new();
        scene.reset(view);
        scene.clip(clip, |s| {
            list.paint(s, view, count, 27., 0, |s, i, r| {
                rows.push((i, r.y));
                s.hit(Rect::new(0., r.y - 16., 170., 62.), i + 1)
            })
        });
        rows
    };
    let count = 1_000_000;
    assert_eq!(
        draw(&mut list, &mut scene, count, view),
        [(0, 10.), (1, 37.), (2, 64.), (3, 91.)]
    );
    assert_eq!(scene.target(6., 36.5), Some(1));
    assert!(!list.scroll(Scroll::Home));
    assert!(list.scroll(Scroll::Pixels(15.5)));
    let clip = Rect::new(5., 35., 140., 40.);
    assert_eq!(
        draw(&mut list, &mut scene, count, clip),
        [(1, 21.5), (2, 48.5)]
    );
    assert_eq!(scene.target(8., 34.5), None);
    assert_eq!(scene.scroll_target(8., 34.5), None);
    assert_eq!(scene.scroll_target(8., 35.), Some(0));
    assert_eq!(scene.target(8., 48.5), Some(3));
    assert!(list.scroll(Scroll::End));
    let rows = draw(&mut list, &mut scene, count, view);
    assert_eq!(
        rows,
        [(999996, 2.), (999997, 29.), (999998, 56.), (999999, 83.)]
    );
    assert!(!list.scroll(Scroll::Lines(1.)));
    assert!(list.scroll(Scroll::Pixels(-0.25)));
    assert_eq!(draw(&mut list, &mut scene, count, view)[0], (999996, 2.25));
    assert_eq!(draw(&mut list, &mut scene, 2, view), [(0, 10.), (1, 37.)]);
    assert!(!list.scroll(Scroll::Pages(1.)));
    assert!(draw(&mut list, &mut scene, 0, view).is_empty());
    assert_eq!(scene.target(6., 24.), None);
}

#[test]
fn rotation_keeps_the_same_row_and_fraction_across_zero_sized_surfaces() {
    let mut list = ListState::default();
    let mut scene = Scene::<usize>::default();
    let mut render = |list: &mut ListState, step: f32| {
        let view = Rect::new(0., 0., 380., step * 3.);
        scene.reset(view);
        list.paint(&mut scene, view, 1_000_000, step, 0, |s, i, r| s.hit(r, i));
        [
            scene.target(8., 0.),
            scene.target(8., step * 0.49),
            scene.target(8., step * 0.5),
        ]
    };
    render(&mut list, 40.);
    assert!(list.scroll(Scroll::Pixels(100.)));
    assert_eq!(render(&mut list, 40.), [Some(2), Some(2), Some(3)]);
    assert_eq!(render(&mut list, 0.), [None; 3]);
    assert_eq!(render(&mut list, 18.), [Some(2), Some(2), Some(3)]);
    assert_eq!(render(&mut list, 40.), [Some(2), Some(2), Some(3)]);
}

#[test]
fn modifier_order_changes_the_hit_area_without_changing_the_pixels() {
    use xen_scene::{Element, Primitive, element};
    let mut scene = Scene::<u8>::default();
    let view = Rect::new(12., 22., 120., 60.);
    let tile = || element(|s: &mut Scene<u8>, r| s.quad(r, 2., 0xffaa00));
    scene.reset(view);
    tile().padded(8., 4.).on_press(1).paint(&mut scene, view);
    assert_eq!(scene.control_at(13., 23.), Some(1));
    scene.reset(view);
    tile().on_press(1).padded(8., 4.).paint(&mut scene, view);
    assert_eq!(scene.control_at(13., 23.), None);
    assert_eq!(scene.control_at(21., 27.), Some(1));
    assert!(
        matches!(scene.primitives.as_slice(), [Primitive::Quad { rect, .. }] if *rect == view.inset(8.,4.))
    );
}

#[test]
fn clipped_layers_preserve_paint_order_and_child_target_priority() {
    use xen_scene::{Element, Primitive, element};
    let mut scene = Scene::<u8>::default();
    let area = Rect::new(20., 10., 100., 60.);
    scene.reset(Rect::new(0., 0., 160., 80.));
    element(|s, r| s.quad(r, 0., 2))
        .on_press(1)
        .background(element(|s, r| s.quad(r, 0., 1)))
        .overlay(element(|s, r| {
            let bleed = r.at(-5., 0., 30., 30.);
            s.quad(bleed, 0., 3);
            s.control(bleed, 2)
        }))
        .clipped()
        .paint(&mut scene, area);
    assert_eq!(scene.target(18., 12.), None);
    assert_eq!(scene.target(22., 12.), Some(2));
    assert_eq!(scene.target(90., 12.), Some(1));
    assert_eq!(
        scene
            .primitives
            .iter()
            .map(|p| match p {
                Primitive::Quad { color, clip, .. } => {
                    assert_eq!(*clip, area);
                    *color
                }
                _ => panic!(),
            })
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
}

#[test]
fn aspect_fit_centers_the_actual_target_and_rejects_invalid_ratios() {
    use xen_scene::{Element, element};
    let view = Rect::new(20., 10., 120., 80.);
    assert_eq!(view.fit_aspect(1.), Rect::new(40., 10., 80., 80.));
    assert_eq!(view.fit_aspect(3.), Rect::new(20., 30., 120., 40.));
    for ratio in [0., -1., f32::INFINITY, f32::NAN] {
        assert_eq!(view.fit_aspect(ratio), Rect::new(80., 50., 0., 0.));
    }
    let mut s = Scene::default();
    s.reset(view);
    element(|_, _| {})
        .on_press(9)
        .aspect_ratio(1.)
        .paint(&mut s, view);
    assert_eq!(s.target(21., 15.), None);
    assert_eq!(s.target(41., 15.), Some(9));
}
