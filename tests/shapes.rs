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

#[test]
fn a_clockwise_ring_keeps_its_mask_as_the_tip_moves() {
    use std::f32::consts::{FRAC_PI_2 as quarter, TAU};
    let whole = Rect::new(0., 0., 64., 64.);
    let ring = Shape::builder(whole)
        .stroke(&Outline::new().circle(32., 32., 24.), Stroke::round(6.))
        .build();
    let arc = |start, sweep| scene(|s| s.shape_arc(whole, &ring, 0xffffff, 24., start, sweep));
    let mut raster = Raster::new();
    let full = drawn(&mut raster, &arc(-quarter, TAU), 1);
    for (turn, lit) in [
        (0., [true; 4]),
        (0.25, [false, true, true, true]),
        (0.5, [false, false, true, true]),
        (0.75, [false, false, false, true]),
        (1., [false; 4]),
    ] {
        let frame = arc(-quarter + turn * TAU, (1. - turn) * TAU);
        let pixels = drawn(&mut raster, &frame, 1);
        assert_eq!(
            [(49, 15), (49, 49), (15, 49), (15, 15)].map(|(x, y)| at(&pixels, SIDE, x, y) != 0),
            lit
        );
        assert_eq!(at(&pixels, SIDE, 32, 32), 0);
        assert_eq!(raster.stats().atlas_bytes, 0);
        assert!(
            pixels
                .iter()
                .zip(&full)
                .all(|(p, original)| *p == 0 || p == original)
        );
    }
    let cut = scene(|s| {
        s.clip(whole.band(0., 32.), |s| {
            s.shape_arc(whole, &ring, 0xffffff, 24., -quarter * 0.5, quarter)
        })
    });
    let p = drawn(&mut raster, &cut, 1);
    assert_eq!(at(&p, SIDE, 54, 23), 0xffffff);
    assert_eq!(at(&p, SIDE, 41, 10), 0);
    assert_eq!(at(&p, SIDE, 54, 41), 0);
    for invalid in [0., -1., f32::NAN, f32::INFINITY] {
        assert!(arc(0., invalid).primitives.is_empty());
    }
}

#[test]
fn a_partial_arc_ending_near_six_keeps_the_outer_edge_until_the_tip() {
    let view = Rect::new(0., 0., 64., 64.);
    let ring = Shape::builder(view)
        .stroke(&Outline::new().circle(32., 32., 24.), Stroke::round(6.))
        .build();
    let arc = scene(|s| s.shape_arc(view, &ring, 0xffffff, 24., 0., 80_f32.to_radians()));
    let mut raster = Raster::new();
    let p = drawn(&mut raster, &arc, 1);
    assert_eq!(at(&p, SIDE, 39, 56), 0xffffff);
    assert_eq!(at(&p, SIDE, 33, 54), 0);
    raster.prepare(&arc, 1.5);
    let mut scaled = vec![0; 96 * 96];
    raster.software(&mut scaled, 96, 96);
    assert_eq!(at(&scaled, 96, 59, 84), 0xffffff);
    assert_eq!(at(&scaled, 96, 50, 82), 0);
}
