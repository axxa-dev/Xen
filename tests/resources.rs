use xen::{Element, Picture, Raster, Rect, Scene, Surface, Typeface};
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
#[test]
fn a_live_surface_blends_premultiplied_pixels_and_never_enters_the_atlas() {
    let mut scene = Scene::<()>::default();
    let r = Rect::new(0., 0., 4., 2.);
    let mut raster = Raster::new();
    let mut paint = |surface: &Surface| {
        scene.reset(r);
        scene.quad(r, 0., 0x00ff00);
        scene.clip(Rect::new(1., 0., 3., 1.), |s| surface.paint(s, r));
        raster.prepare(&scene, 1.);
        let mut px = [0; 8];
        raster.software(&mut px, 4, 2);
        (px, raster.stats())
    };
    // Opaque red, then blue at half coverage already multiplied by its alpha.
    let mut surface = Surface::new(2, 1, vec![255, 0, 0, 255, 0, 0, 128, 128]).unwrap();
    let (px, stats) = paint(&surface);
    assert_eq!(
        px,
        [
            0xff00, 0xff0000, 0x7f80, 0x7f80, 0xff00, 0xff00, 0xff00, 0xff00
        ]
    );
    assert_eq!(stats.atlas_bytes, 0);
    assert_eq!(paint(&surface).1.instance_bytes, 0);
    // A new frame of another size keeps the identity and redraws only that draw.
    let (id, version) = (surface.id(), surface.version());
    assert!(surface.replace(1, 1, [0, 0, 255, 255]));
    assert_eq!((surface.id(), surface.size()), (id, (1, 1)));
    assert_ne!(surface.version(), version);
    let (px, stats) = paint(&surface);
    assert_eq!(px[..4], [0xff00, 0xff, 0xff, 0xff]);
    assert_eq!(stats.atlas_bytes, 0);
    assert!(stats.instance_bytes > 0);
}
#[test]
fn a_live_surface_is_read_in_place_and_refuses_pixels_it_cannot_show() {
    struct Lent(std::sync::Arc<[u8]>);
    impl AsRef<[u8]> for Lent {
        fn as_ref(&self) -> &[u8] {
            &self.0
        }
    }
    let owner: std::sync::Arc<[u8]> = vec![9, 9, 9, 255, 1, 2, 3, 255, 4, 5, 6, 255, 7, 7].into();
    let mut surface = Surface::new(3, 1, Lent(owner.clone())).unwrap();
    assert_eq!(surface.bytes().as_ptr(), owner.as_ptr());
    assert_eq!(surface.bytes().len(), 12);
    let version = surface.version();
    assert!(!surface.replace(2, 2, Lent(owner.clone())));
    assert!(!surface.replace(0, 1, Lent(owner.clone())));
    assert!(!surface.replace(u32::MAX, 2, Lent(owner.clone())));
    assert_eq!((surface.size(), surface.version()), ((3, 1), version));
    assert!(Surface::new(1, 1, [0u8; 3]).is_none());
    // Unscaled and partly hidden: each visible pixel is its own source pixel.
    let mut scene = Scene::<()>::default();
    scene.reset(Rect::new(0., 0., 5., 1.));
    scene.clip(Rect::new(2., 0., 2., 1.), |s| {
        surface.paint(s, Rect::new(1., 0., 3., 1.))
    });
    drop(surface);
    let mut raster = Raster::new();
    raster.prepare(&scene, 1.);
    assert_eq!(std::sync::Arc::strong_count(&owner), 2);
    let mut px = [0; 5];
    raster.software(&mut px, 5, 1);
    assert_eq!(px, [0, 0, 0x010203, 0x040506, 0]);
    // Three pixels over five, the first of them off the window: each one shows the pixel under its centre.
    let uneven = Surface::new(3, 1, [1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255]).unwrap();
    scene.reset(Rect::new(0., 0., 4., 1.));
    uneven.paint(&mut scene, Rect::new(-1., 0., 5., 1.));
    raster.prepare(&scene, 1.);
    let mut px = [0; 4];
    raster.software(&mut px, 4, 1);
    assert_eq!(px, [0x010000, 0x020000, 0x030000, 0x030000]);
}
#[test]
fn a_veil_lets_what_is_under_it_show_through_and_an_opaque_one_does_not() {
    let mut scene = Scene::<()>::default();
    let view = Rect::new(0., 0., 3., 1.);
    scene.reset(view);
    scene.quad(view, 0., 0xffffff);
    scene.veil(Rect::new(0., 0., 1., 1.), 0., 0, 0.5);
    scene.veil(Rect::new(1., 0., 1., 1.), 0., 0xff0000, 1.);
    // Nothing is drawn of a veil that covers nothing.
    scene.veil(Rect::new(2., 0., 1., 1.), 0., 0, 0.);
    assert_eq!(scene.primitives.len(), 3);
    let mut raster = Raster::new();
    raster.prepare(&scene, 1.);
    let mut px = [0; 3];
    raster.software(&mut px, 3, 1);
    assert_eq!(px, [0x7f7f7f, 0xff0000, 0xffffff]);
    // A rounded veil is only as strong at its edge as it covers the pixel there.
    scene.reset(Rect::new(0., 0., 8., 8.));
    scene.quad(Rect::new(0., 0., 8., 8.), 0., 0xffffff);
    scene.veil(Rect::new(0., 0., 8., 8.), 4., 0, 0.5);
    raster.prepare(&scene, 1.);
    let mut px = [0; 64];
    raster.software(&mut px, 8, 8);
    assert_eq!(px[4 * 8 + 4], 0x7f7f7f);
    assert_eq!(px[0], 0xffffff);
}
