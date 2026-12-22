use xen_scene::{ListState, Rect, Scene, Scroll};

#[test]
fn mixed_sections_move_together_and_offscreen_controls_cannot_be_hit() {
    let mut scene = Scene::default();
    let mut page = ListState::default();
    let mut draw = |page: &mut ListState, height| {
        scene.reset(Rect::new(0., 0., 400., 600.));
        page.content(
            &mut scene,
            Rect::new(10., 50., 200., 100.),
            height,
            24.,
            1,
            |s, r| {
                s.hit(Rect::new(r.x, r.y + 101., r.w, 60.), 2);
            },
        );
        [
            scene.target(20., 124.),
            scene.target(20., 130.),
            scene.target(20., 151.),
        ]
    };
    assert_eq!(draw(&mut page, 200.), [None, None, None]);
    assert!(page.scroll(Scroll::Lines(1.)));
    assert_eq!(draw(&mut page, 200.), [None, Some(2), None]);
    assert!(page.scroll(Scroll::End));
    assert_eq!(draw(&mut page, 161.), [Some(2), Some(2), None]);
    assert_eq!(draw(&mut page, 100.), [None, None, None]);
    assert!(!page.scroll(Scroll::End));
}
