use xen::{Element, Picture, Raster, Rect, Scene, Typeface};
#[test]
fn rgba_scales_from_the_original_even_when_clipped() {
    let mut scene = Scene::<()>::default();
    let r = Rect::new(0., 0., 4., 2.);
    scene.reset(r);
    scene.quad(r, 0., 0x00ff00);
    let image = Picture::rgba(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 0]).unwrap();
    scene.clip(Rect::new(1., 0., 3., 1.), |s| image.paint(s, r));
    let mut raster = Raster::new();
    raster.prepare(&scene, 1.);
    let mut px = [0; 8];
    raster.software(&mut px, 4, 2);
    assert_eq!(
        px,
        [
            0xff00, 0xff0000, 0xff00, 0xff00, 0xff00, 0xff00, 0xff00, 0xff00
        ]
    );
    raster.prepare(&scene, 1.);
    assert_eq!(raster.stats().atlas_bytes, 0);
    assert!(Picture::rgba(u32::MAX, 4, vec![]).is_none());
}
#[test]
fn typeface_changes_invalidate_layout_even_with_identical_text() {
    let font = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
    let bold = Typeface::new(ttf_noto_sans::BOLD).unwrap();
    let mut scene = Scene::<()>::default();
    let r = Rect::new(0., 0., 110., 40.);
    let mut raster = Raster::new();
    let mut paint = |font: &Typeface| {
        scene.reset(r);
        font.paint(&mut scene, r, 18., 0xffffff, "Aș fi");
        raster.prepare(&scene, 1.);
        let mut px = [0; 4400];
        raster.software(&mut px, 110, 40);
        px
    };
    let before = paint(&font);
    assert_eq!(before, paint(&font));
    assert_ne!(before, paint(&bold));
}
