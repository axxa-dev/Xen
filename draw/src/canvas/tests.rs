use super::{Affine, Canvas, Frame, Image, coverage};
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
