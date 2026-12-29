#![cfg(not(target_os = "android"))]
//! The visible result, independent of atlas layout and texture formats.
use std::time::Duration;
use xen::{Element, Headless, Picture, Raster, Rect, Render, Sampling, Scene, Surface};

struct Pair(Picture, Surface);
impl Render for Pair {
    type Action = ();
    fn render(&mut self, scene: &mut Scene<()>, view: Rect) -> Option<Duration> {
        scene.quad(view, 0., 0xffffff);
        let half = view.w / 2.;
        self.0.paint(scene, Rect::new(0., 0., half, view.h));
        self.1.paint(scene, Rect::new(half, 0., half, view.h));
        None
    }
}

#[test]
fn odd_ratios_weight_partial_pixels_and_hidden_colours_do_not_bleed() {
    let picture = Picture::rgba(3, 1, [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 0]).unwrap();
    let surface = Surface::new(3, 1, [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 0, 0]).unwrap();
    let mut h = Headless::new(Pair(picture, surface), 4, 1).with_scale(1.25);
    h.frame();
    // Each destination pixel covers one whole source pixel and half the middle one.
    assert_eq!(h.pixels(), [0xaa5500, 0xaaffaa, 0xaa5500, 0xaaffaa]);
    let old = h.app().1.clone();
    assert!(h.app_mut().1.replace(3, 1, [0, 0, 255, 255].repeat(3)));
    h.frame();
    assert_eq!(h.pixels(), [0xaa5500, 0xaaffaa, 0x0000ff, 0x0000ff]);
    h.app_mut().1 = old;
    h.frame();
    assert_eq!(&h.pixels()[2..], [0xaa5500, 0xaaffaa]);
}

#[test]
fn a_fine_grid_averages_by_default_but_can_keep_every_sample_binary() {
    let grid = (0..512 * 512)
        .flat_map(|i| {
            // Reverse the phase of a fine checkerboard in alternate 16x16 modules.
            let (x, y) = (i % 512, i / 512);
            let v = if (x + y + x / 16 + y / 16) % 2 == 0 {
                0
            } else {
                255
            };
            [v, v, v, 255]
        })
        .collect::<Vec<u8>>();
    let picture = Picture::rgba(512, 512, grid.clone()).unwrap();
    let surface = Surface::new(512, 512, grid).unwrap();
    let mut h = Headless::new(Pair(picture.clone(), surface.clone()), 64, 32);
    h.frame();
    assert!(h.pixels().iter().all(|&pixel| pixel == 0x808080));
    *h.app_mut() = Pair(
        picture.sampling(Sampling::Nearest),
        surface.sampling(Sampling::Nearest),
    );
    h.frame();
    for (i, &pixel) in h.pixels().iter().enumerate() {
        let dark = (i % 64 + i / 64) % 2 == 0;
        assert_eq!(pixel, if dark { 0 } else { 0xffffff });
    }
    assert!(
        h.app_mut()
            .1
            .replace(2, 1, [255, 255, 255, 255, 0, 0, 0, 255])
    );
    h.resize(2, 1);
    h.frame();
    assert_eq!(h.pixels(), [0, 0]);
}

#[test]
fn a_clipped_reduction_uses_the_full_snapped_destination_and_reuses_it() {
    let gradient = [0, 25, 100, 175, 250].map(|v| [v, v, v, 255]).concat();
    let image = Picture::rgba(5, 1, gradient).unwrap();
    let mut scene = Scene::<()>::default();
    let mut raster = Raster::new();
    let view = Rect::new(0., 0., 2., 1.);
    let mut draw = |budget| {
        scene.reset(view);
        scene.sampling_cache_bytes = budget;
        scene.scale_about((0., 0.), 0.8, |scene| {
            image.paint(scene, Rect::new(-1., 0., 3., 1.));
        });
        raster.prepare(&scene, 1.25);
        let mut pixels = [0; 2];
        raster.software(&mut pixels, 2, 1);
        assert_eq!(pixels, [0x646464, 0xdcdcdc]);
        raster.stats().instance_bytes
    };
    draw(1024);
    assert_eq!(draw(1024), 0);
    // Dropping the budget evicts even a previously warm reduction, not its visible output.
    assert_ne!(draw(0), 0);
    assert_ne!(draw(0), 0);
}
