use xen::{Element, Fill, Outline, Primitive, Raster, Rect, Scene, Shape, Stroke};

const SIDE: u32 = 64;

/// Draws the scene on software at `scale` and returns the pixels, `SIDE * scale` to a row.
fn drawn(raster: &mut Raster, scene: &Scene<()>, scale: u32) -> Vec<u32> {
    let side = SIDE * scale;
    raster.prepare(scene, scale as f32);
    let mut pixels = vec![0; (side * side) as usize];
    raster.software(&mut pixels, side, side);
    pixels
}

fn scene(paint: impl FnOnce(&mut Scene<()>)) -> Scene<()> {
    let mut scene = Scene::default();
    scene.reset(Rect::new(0., 0., SIDE as f32, SIDE as f32));
    paint(&mut scene);
    scene
}

fn at(pixels: &[u32], side: u32, x: u32, y: u32) -> u32 {
    pixels[(y * side + x) as usize] & 0xff_ffff
}

/// A square of 48 units with a square hole cut in its middle when the rule is even-odd.
fn frame(rule: Fill) -> Shape {
    let outline = Outline::new()
        .rect(Rect::new(0., 0., 48., 48.), 0.)
        .rect(Rect::new(16., 16., 16., 16.), 0.);
    Shape::builder(Rect::new(0., 0., 48., 48.))
        .fill(&outline, rule)
        .build()
}

#[test]
fn a_filled_shape_is_drawn_in_the_ink_it_is_given_and_follows_its_fill_rule() {
    let mut raster = Raster::new();
    let whole = Rect::new(8., 8., 48., 48.);
    for (rule, middle) in [(Fill::EvenOdd, 0x00_0000), (Fill::NonZero, 0x33_aaff)] {
        let shape = frame(rule);
        let pixels = drawn(
            &mut raster,
            &scene(|s| s.shape(whole, &shape, 0x33_aaff)),
            1,
        );
        assert_eq!(at(&pixels, SIDE, 12, 12), 0x33_aaff, "the body, {rule:?}");
        assert_eq!(at(&pixels, SIDE, 32, 32), middle, "the middle, {rule:?}");
        assert_eq!(
            at(&pixels, SIDE, 4, 4),
            0,
            "outside the destination, {rule:?}"
        );
    }
    // The same drawing in another ink: the colour belongs to the paint, not to the shape.
    let shape = frame(Fill::NonZero);
    let pixels = drawn(
        &mut raster,
        &scene(|s| shape.ink(0xff_4400).paint(s, whole)),
        1,
    );
    assert_eq!(at(&pixels, SIDE, 32, 32), 0xff_4400);
}

#[test]
fn a_line_along_an_outline_has_its_width_and_its_round_ends() {
    let line = Outline::new().move_to(12., 24.).line_to(36., 24.);
    let shape = Shape::builder(Rect::new(0., 0., 48., 48.))
        .stroke(&line, Stroke::round(8.))
        .build();
    let mut raster = Raster::new();
    let pixels = drawn(
        &mut raster,
        &scene(|s| s.shape(Rect::new(8., 8., 48., 48.), &shape, 0xff_ffff)),
        1,
    );
    // On the line, and within half its width above it.
    assert_eq!(at(&pixels, SIDE, 32, 32), 0xff_ffff);
    assert_eq!(at(&pixels, SIDE, 32, 29), 0xff_ffff);
    // Past half the width there is nothing.
    assert_eq!(at(&pixels, SIDE, 32, 38), 0);
    // A round end reaches past the end point (x = 20 on the screen) by less than half the width.
    assert_eq!(at(&pixels, SIDE, 18, 32), 0xff_ffff);
    assert_eq!(at(&pixels, SIDE, 14, 32), 0);
    // A line with no width is not a part of the drawing at all.
    let nothing = Shape::builder(Rect::new(0., 0., 48., 48.))
        .stroke(&line, Stroke::new(0.))
        .build();
    assert!(nothing.parts().is_empty());
    assert!(
        scene(|s| s.shape(Rect::new(0., 0., 48., 48.), &nothing, 0xff_ffff))
            .primitives
            .is_empty()
    );
}

#[test]
fn a_shape_is_covered_again_for_the_pixels_of_each_size_and_cut_by_the_clip() {
    let disc = Shape::builder(Rect::new(0., 0., 48., 48.))
        .fill(&Outline::new().circle(24., 24., 24.), Fill::NonZero)
        .build();
    let whole = Rect::new(8., 8., 48., 48.);
    let composed = scene(|s| s.shape(whole, &disc, 0xff_ffff));
    let [Primitive::Shape { rect, clip, .. }] = composed.primitives.as_slice() else {
        panic!("expected one shape");
    };
    assert_eq!((*rect, *clip), (whole, whole));
    let mut raster = Raster::new();
    let covered =
        |pixels: &[u32]| pixels.iter().filter(|pixel| *pixel & 0xff >= 0x80).count() as f32;
    let once = covered(&drawn(&mut raster, &composed, 1));
    let twice = covered(&drawn(&mut raster, &composed, 2));
    // A disc of radius 24: its area, and four times it at twice the pixels, each within the edge's own pixels.
    let area = std::f32::consts::PI * 24. * 24.;
    assert!((once - area).abs() < 80., "{once} for {area}");
    assert!(
        (twice - 4. * area).abs() < 160.,
        "{twice} for {}",
        4. * area
    );
    // Clipped to its left half, the right half is not drawn.
    let half = scene(|s| {
        s.clip(Rect::new(8., 8., 24., 48.), |s| {
            s.shape(whole, &disc, 0xff_ffff)
        });
    });
    let pixels = drawn(&mut raster, &half, 1);
    assert_eq!(at(&pixels, SIDE, 20, 32), 0xff_ffff);
    assert_eq!(at(&pixels, SIDE, 44, 32), 0);
}
