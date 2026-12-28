use super::{Affine, Canvas, Frame, Image, Stencil, coverage};
use xen_scene::{Fill, Outline, Rect, Shape, Stroke};

const W: u32 = 32;
const H: u32 = 24;

fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = ((y * W + x) * 4) as usize;
    pixels[at..at + 4].try_into().unwrap()
}

fn draw(paint: impl FnOnce(&mut Frame<'_>)) -> Vec<u8> {
    let mut pixels = vec![0; (W * H * 4) as usize];
    let mut canvas = Canvas::new();
    paint(&mut canvas.begin(&mut pixels, W, H).unwrap());
    pixels
}

fn bar() -> Outline {
    Outline::new().rect(Rect::new(1., 1., 8., 7.), 0.)
}

#[test]
fn a_fill_is_premultiplied_inside_its_clip_and_under_every_pushed_map() {
    let pixels = draw(|frame| {
        frame.push_transform(Affine::scale(2.));
        frame.push_clip(Rect::new(0., 0., 10., 10.));
        frame.push_transform(Affine {
            e: 4.,
            ..Affine::default()
        });
        frame.fill(&bar(), Fill::NonZero, 0xc8140a, 128. / 255.);
    });
    assert_eq!(pixel(&pixels, 12, 8), [100, 10, 5, 128]);
    assert_eq!(pixel(&pixels, 21, 8), [0; 4], "outside the clip");
    assert_eq!(pixel(&pixels, 6, 8), [0; 4], "before the moved start");
}

#[test]
fn a_stroke_covers_the_line_and_leaves_the_inside() {
    let pixels = draw(|frame| frame.stroke(&bar(), Stroke::round(2.), 0x285adc, 1.));
    assert_eq!(pixel(&pixels, 4, 1), [40, 90, 220, 255]);
    assert_eq!(pixel(&pixels, 4, 4), [0; 4]);
}

#[test]
fn a_quarter_turn_moves_the_drawing_with_its_clip() {
    // x' = -y + 24, y' = x: the bar's box (1..9, 1..8) lands on x 16..23, y 1..9.
    let turn = Affine {
        a: 0.,
        b: 1.,
        c: -1.,
        d: 0.,
        e: 24.,
        f: 0.,
    };
    let pixels = draw(|frame| {
        frame.push_transform(turn);
        assert_eq!(frame.transform(), turn);
        frame.push_clip(Rect::new(0., 0., 5., 24.));
        frame.fill(&bar(), Fill::NonZero, 0xffffff, 1.);
    });
    assert_eq!(pixel(&pixels, 20, 3), [255; 4]);
    assert_eq!(pixel(&pixels, 20, 7), [0; 4], "past the turned clip");
    assert_eq!(
        pixel(&pixels, 4, 4),
        [0; 4],
        "where the bar was before the turn"
    );
}

#[test]
fn clips_intersect_and_a_pop_restores_the_one_outside() {
    let all = Outline::new().rect(Rect::new(0., 0., W as f32, H as f32), 0.);
    let pixels = draw(|frame| {
        frame.push_clip(Rect::new(0., 0., 16., 24.));
        frame.push_clip(Rect::new(8., 0., 24., 12.));
        frame.fill(&all, Fill::NonZero, 0xff0000, 1.);
        assert!(frame.pop());
        frame.fill(&all, Fill::NonZero, 0x0000ff, 0.5);
        assert!(frame.pop());
        assert!(!frame.pop(), "nothing is pushed");
    });
    assert_eq!(pixel(&pixels, 12, 6), [127, 0, 128, 255], "blue over red");
    assert_eq!(
        pixel(&pixels, 4, 6),
        [0, 0, 128, 128],
        "only the outer clip"
    );
    assert_eq!(pixel(&pixels, 20, 6), [0; 4], "outside the outer clip");
}

#[test]
fn clearing_replaces_the_pixels_of_the_clip_only() {
    let pixels = draw(|frame| {
        frame.clear(0x102030, 1.);
        frame.push_clip(Rect::new(0., 0., 8., 8.));
        frame.clear(0xffffff, 0.);
    });
    assert_eq!(pixel(&pixels, 4, 4), [0; 4]);
    assert_eq!(pixel(&pixels, 20, 4), [0x10, 0x20, 0x30, 255]);
}

#[test]
fn a_picture_is_premultiplied_once_and_stretched_to_its_box() {
    let image = Image::rgba(1, 1, &[0, 240, 0, 128]).unwrap();
    let pixels = draw(|frame| frame.image(&image, Rect::new(9., 14., 4., 4.)));
    assert_eq!(pixel(&pixels, 10, 16), [0, 120, 0, 128]);
    assert_eq!(pixel(&pixels, 14, 16), [0; 4]);
    assert!(Image::rgba(2, 1, &[0; 4]).is_none());
    assert!(Image::rgba(0, 1, &[]).is_none());
}

#[test]
fn a_kept_canvas_forgets_the_last_frame_and_follows_a_new_size() {
    let mut canvas = Canvas::new();
    let mut first = vec![0; (W * H * 4) as usize];
    {
        let mut frame = canvas.begin(&mut first, W, H).unwrap();
        frame.push_clip(Rect::new(0., 0., 1., 1.));
        frame.push_transform(Affine::scale(4.));
    }
    let mut small = vec![0; 8 * 8 * 4];
    assert!(
        canvas.begin(&mut small, 8, 9).is_none(),
        "not the size of the bytes"
    );
    {
        let mut frame = canvas.begin(&mut small, 8, 8).unwrap();
        assert_eq!(frame.transform(), Affine::default());
        frame.clear(0xffffff, 1.);
        frame.push_clip(Rect::new(4., 0., 4., 8.));
        frame.clear(0x000000, 1.);
    }
    assert_eq!(small[..4], [255; 4]);
    assert_eq!(small[7 * 4..8 * 4], [0, 0, 0, 255]);
}

#[test]
fn the_coverage_of_a_shape_fills_its_box_at_the_size_asked() {
    let shape = Shape::builder(Rect::new(0., 0., 10., 10.))
        .fill(
            &Outline::new().rect(Rect::new(0., 0., 5., 10.), 0.),
            Fill::NonZero,
        )
        .build();
    let mask = coverage(&shape, 20, 4).unwrap();
    assert_eq!(mask.len(), 80);
    assert_eq!((mask[5], mask[15]), (255, 0));
    assert!(coverage(&shape, 0, 4).is_none());
}

#[test]
fn a_clip_pushed_after_a_pop_replaces_the_one_before_it() {
    let all = Outline::new().rect(Rect::new(0., 0., W as f32, H as f32), 0.);
    let pixels = draw(|frame| {
        frame.push_clip(Rect::new(0., 0., 8., 8.));
        frame.fill(&all, Fill::NonZero, 0xff0000, 1.);
        frame.pop();
        frame.push_clip(Rect::new(16.5, 4., 8., 8.));
        frame.fill(&all, Fill::NonZero, 0x00ff00, 1.);
        frame.pop();
        frame.push_clip(Rect::new(f32::NAN, 0., 8., 8.));
        frame.fill(&all, Fill::NonZero, 0xffffff, 1.);
    });
    assert_eq!(pixel(&pixels, 4, 4), [255, 0, 0, 255]);
    assert_eq!(pixel(&pixels, 20, 6), [0, 255, 0, 255]);
    assert_eq!(
        pixel(&pixels, 16, 6),
        [0, 128, 0, 128],
        "half a pixel of the edge"
    );
    assert_eq!(pixel(&pixels, 12, 6), [0; 4], "between the two");
    assert_eq!(pixel(&pixels, 28, 20), [0; 4], "not a box: nothing shows");
}

#[test]
fn turned_clips_meet_like_upright_ones() {
    let all = Outline::new().rect(Rect::new(0., 0., W as f32, H as f32), 0.);
    // A quarter turn about the origin, moved back into view: its box 0..8 by 0..24 lands on x 0..24, y 0..8.
    let turn = Affine {
        a: 0.,
        b: 1.,
        c: -1.,
        d: 0.,
        e: 24.,
        f: 0.,
    };
    let pixels = draw(|frame| {
        frame.push_clip(Rect::new(4., 0., 28., 24.));
        frame.push_transform(turn);
        frame.push_clip(Rect::new(0., 0., 8., 24.));
        frame.fill(&all, Fill::NonZero, 0xffffff, 1.);
        frame.pop();
        frame.pop();
        frame.fill(&all, Fill::NonZero, 0x0000ff, 0.5);
    });
    assert_eq!(
        pixel(&pixels, 12, 4),
        [127, 127, 255, 255],
        "both clips, then the outer one"
    );
    assert_eq!(pixel(&pixels, 2, 4), [0; 4], "outside the outer clip");
    assert_eq!(
        pixel(&pixels, 12, 12),
        [0, 0, 128, 128],
        "below the turned clip"
    );
    assert_eq!(
        pixel(&pixels, 28, 4),
        [0, 0, 128, 128],
        "past the turned clip"
    );
}

#[test]
fn a_small_outline_is_covered_like_a_large_one() {
    // A small non-zero fill takes the exact route and an even-odd one the general rasterizer: one disc by both
    // is the same disc, to within what sixteen samples a pixel can tell.
    let disc = Outline::new().circle(15.3, 11.6, 7.2);
    let exact = draw(|frame| frame.fill(&disc, Fill::NonZero, 0xffffff, 1.));
    let general = draw(|frame| frame.fill(&disc, Fill::EvenOdd, 0xffffff, 1.));
    let apart = exact
        .iter()
        .zip(&general)
        .map(|(a, b)| a.abs_diff(*b))
        .max();
    assert!(apart <= Some(24), "the routes differ by {apart:?} levels");
    assert_eq!(pixel(&exact, 15, 11), [255; 4]);
    assert_eq!(pixel(&exact, 3, 3), [0; 4]);
}

#[test]
fn turns_of_one_outline_that_overlap_are_mixed_once() {
    let once = Outline::new().rect(Rect::new(2., 2., 12., 8.), 0.);
    let twice = Outline::new()
        .rect(Rect::new(2., 2., 12., 8.), 0.)
        .rect(Rect::new(6., 2., 8., 8.), 0.);
    let fill = |outline: &Outline| draw(|frame| frame.fill(outline, Fill::NonZero, 0x285adc, 0.5));
    assert_eq!(fill(&twice), fill(&once));
}

#[test]
fn a_line_thinner_than_a_pixel_still_shows() {
    let line = Outline::new().move_to(2., 5.5).line_to(20., 5.5);
    for width in [0., 0.4] {
        let pixels = draw(|frame| frame.stroke(&line, Stroke::new(width), 0xffffff, 1.));
        assert_ne!(pixel(&pixels, 10, 5)[3], 0, "width {width}");
    }
}

#[test]
fn a_stencil_is_its_outline_filled_at_whole_pixels_inside_the_clip() {
    let stencil = Stencil::new(&bar(), 2.).unwrap();
    assert!(stencil.bytes() >= 16 * 14);
    let moved = Affine {
        e: 3.,
        f: 2.,
        ..Affine::scale(2.)
    };
    let stamped = draw(|frame| {
        frame.push_clip(Rect::new(0., 0., 14., 24.));
        frame.push_transform(moved);
        // The origin lands a third of a pixel off and is moved to the pixel.
        frame.stencil(&stencil, 0.15, -0.1, 0xc8140a, 128. / 255.);
    });
    let filled = draw(|frame| {
        frame.push_clip(Rect::new(0., 0., 14., 24.));
        frame.push_transform(moved);
        frame.fill(&bar(), Fill::NonZero, 0xc8140a, 128. / 255.);
    });
    assert_eq!(stamped, filled);
    assert_eq!(pixel(&stamped, 8, 8), [100, 10, 5, 128]);
    assert_eq!(pixel(&stamped, 16, 8), [0; 4], "outside the clip");
}

#[test]
fn a_stencil_past_any_edge_draws_what_is_on_the_canvas() {
    let stencil = Stencil::new(&bar(), 1.).unwrap();
    for (x, y) in [
        (-5., -4.),
        (28., 20.),
        (-100., 3.),
        (3., 1e9),
        (f32::NAN, 0.),
    ] {
        let pixels = draw(|frame| frame.stencil(&stencil, x, y, 0xffffff, 1.));
        let inked = pixels.chunks_exact(4).filter(|pixel| pixel[3] != 0).count();
        assert!(inked <= 8 * 7, "{x} {y}: {inked}");
    }
    let corner = draw(|frame| frame.stencil(&stencil, -5., -4., 0xffffff, 1.));
    assert_eq!(pixel(&corner, 0, 0), [255; 4]);
    assert!(Stencil::new(&Outline::new(), 1.).is_none());
    assert!(Stencil::new(&bar(), 1e4).is_none(), "too large to keep");
}

#[test]
fn a_line_is_worked_out_no_finer_than_a_drawing_of_the_largest_size_asks_for() {
    // A box ten thousand times as high as it is wide, drawn as wide as a mask can be. A pixel of that is far below
    // what the numbers of the drawing tell apart, and each curve would be split into millions of parts to reach it.
    let mut seed = 7u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % 1000) as f32 / 1000.
    };
    let curves = (0..64).fold(Outline::new().move_to(0., 0.), |line, _| {
        line.cubic_to(next(), next(), next(), next(), next(), next())
    });
    let thin = Shape::builder(Rect::new(0., 0., 1e-4, 1.)).stroke(&curves, Stroke::new(1.));
    let start = std::time::Instant::now();
    assert!(coverage(&thin.build(), 4096, 1).is_some());
    // It is a few hundredths of a second, and was most of a minute.
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}
