use xen::{Painting, Primitive, Raster, Rect, Scene};

const WHITE: u32 = 0xffffff;

fn picture(scene: &Scene<()>, scale: u32, w: u32, h: u32) -> Vec<u32> {
    let mut raster = Raster::new();
    raster.prepare(scene, scale as f32);
    let mut pixels = vec![0; (w * h) as usize];
    raster.software(&mut pixels, w, h);
    pixels
}

#[test]
fn drops_merge_form_a_thread_and_separate() {
    const W: usize = 96;
    let mut scene = Scene::default();
    let mut drops = |distance: usize| {
        scene.reset(Rect::new(0., 0., W as f32, 64.));
        let shape = |x| (Rect::new(x, 20., 24., 24.), 12.);
        scene.goo(WHITE, 3., 0., [shape(20.), shape(20. + distance as f32)]);
        let mut pixels = picture(&scene, 1, W as u32, 64);
        let throat = (0..64)
            .filter(|y| pixels[y * W + 32 + distance / 2] >= 0x808080)
            .count();
        let mut bodies = 0;
        let mut stack = Vec::new();
        for start in 0..pixels.len() {
            if pixels[start] < 0x808080 {
                continue;
            }
            bodies += 1;
            stack.push(start);
            while let Some(i) = stack.pop() {
                if std::mem::take(&mut pixels[i]) >= 0x808080 {
                    stack.extend([i - W, i + W, i - 1, i + 1]);
                }
            }
        }
        (bodies, throat)
    };
    let (near, joined) = drops(23);
    let (middle, thread) = drops(27);
    assert_eq!((near, middle, drops(34)), (1, 1, (2, 0)));
    assert!(
        joined > thread && (1..12).contains(&thread),
        "{joined}, {thread}"
    );
}

#[test]
fn empty_and_clipped_goos_emit_nothing_and_a_partial_clip_crops_after_filtering() {
    let mut scene = Scene::default();
    let view = Rect::new(0., 0., 96., 64.);
    let shape = (Rect::new(18., 18., 32., 24.), 9.);
    let ink = 0x82c4ee;
    scene.reset(view);
    scene.goo(WHITE, 3., 1., []);
    scene.goo(WHITE, 3., 1., [(Rect::default(), 0.)]);
    scene.clip(Rect::new(80., 0., 16., 40.), |scene| {
        scene.goo(ink, 3., 1., [shape]);
    });
    assert!(scene.primitives.is_empty());
    scene.goo(ink, 3., 1., [shape]);
    let full = picture(&scene, 1, 96, 64);
    assert_eq!(full[30 * 96 + 32], ink);
    assert_ne!(full[30 * 96 + 52], 0, "the halo extends beyond the source");
    for clip in [Rect::new(32., 19., 25., 24.), Rect::new(52., 25., 5., 10.)] {
        scene.reset(view);
        scene.clip(clip, |scene| scene.goo(ink, 3., 1., [shape]));
        let cropped = picture(&scene, 1, 96, 64);
        for (i, &pixel) in cropped.iter().enumerate() {
            let inside = clip.contains((i % 96) as f32, (i / 96) as f32);
            assert_eq!(pixel, if inside { full[i] } else { 0 }, "pixel {i}");
        }
    }
}

// Reference convolution: unoptimized, double precision, zero outside the image.
fn gaussian(src: &[f64], w: usize, sigma: f64) -> Vec<f64> {
    let h = src.len() / w;
    let weights: Vec<_> = (0..w.max(h))
        .map(|x| (-0.5 * (x as f64 / sigma).powi(2)).exp())
        .collect();
    let sum = 2. * weights.iter().sum::<f64>() - 1.;
    let mut tmp = vec![0.; src.len()];
    for (i, out) in tmp.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        *out = (0..w)
            .map(|k| src[y * w + k] * weights[x.abs_diff(k)])
            .sum::<f64>()
            / sum;
    }
    (0..src.len())
        .map(|i| {
            let (x, y) = (i % w, i / w);
            (0..h)
                .map(|k| tmp[k * w + x] * weights[y.abs_diff(k)])
                .sum::<f64>()
                / sum
        })
        .collect()
}

// Independent area reference for two shapes: integrate 512 horizontal slices
// per pixel in f64 and subtract the overlap exactly at each slice.
fn rounded_union(shapes: [(Rect, f32); 2], scale: usize, w: usize, h: usize) -> Vec<f64> {
    let mut image = vec![0.; w * h];
    let s = scale as f64;
    for (row, pixels) in image.chunks_exact_mut(w).enumerate() {
        for k in 0..512 {
            let y = (row as f64 + (k as f64 + 0.5) / 512.) / s;
            let [a, b] = shapes.map(|(rect, r)| {
                let (top, bottom, r) = (rect.y as f64, (rect.y + rect.h) as f64, r as f64);
                if y < top || y >= bottom {
                    return (0., 0.);
                }
                let dy = (y - (top + bottom) / 2.).abs() - ((bottom - top) / 2. - r);
                let inset = r - (r * r - dy.max(0.).powi(2)).max(0.).sqrt();
                (
                    (rect.x as f64 + inset) * s,
                    ((rect.x + rect.w) as f64 - inset) * s,
                )
            });
            for (left, right, weight) in [
                (a.0, a.1, 1.),
                (b.0, b.1, 1.),
                (a.0.max(b.0), a.1.min(b.1), -1.),
            ] {
                if left >= right {
                    continue;
                }
                let first = left as usize;
                for (i, dst) in pixels[first..right.ceil() as usize].iter_mut().enumerate() {
                    let x = (first + i) as f64;
                    *dst += weight * (right.min(x + 1.) - left.max(x)) / 512.;
                }
            }
        }
    }
    image
}

#[test]
fn subpixel_rounded_union_matches_gaussian_reference() {
    check_gaussian([
        (Rect::new(11.25, 10.3125, 22.75, 26.5), 7.25),
        (Rect::new(30.125, 16.1875, 22.5, 15.5), 7.75),
    ]);
}

#[test]
fn threshold_the_blurred_union_then_glow_under_the_body() {
    check_gaussian([
        (Rect::new(11., 10., 23., 27.), 0.),
        (Rect::new(30., 16., 22., 15.), 0.),
    ]);
}

fn check_gaussian(shapes: [(Rect, f32); 2]) {
    let mut scene = Scene::default();
    for scale in [1, 2, 3] {
        let (w, h) = (64 * scale, 48 * scale);
        let union = rounded_union(shapes, scale, w, h);
        let sigma = 4.5 * scale as f64;
        let body: Vec<_> = gaussian(&union, w, sigma)
            .into_iter()
            .map(|f| (20. * f - 8.).clamp(0., 1.))
            .collect();
        let glow = gaussian(&body, w, sigma * 1.1);
        let mut draw = |halo| {
            scene.reset(Rect::new(0., 0., 64., 48.));
            scene.goo(WHITE, 4.5, halo, shapes);
            picture(&scene, scale as u32, w as u32, h as u32)
        };
        let plain = draw(0.);
        let lit = draw(110. / 255.);
        let mut outside = false;
        for (i, &a) in body.iter().enumerate() {
            for (pixel, expected) in [
                (plain[i], a * 255.),
                (lit[i], a * 255. + (1. - a) * glow[i] * 110.),
            ] {
                assert!(
                    (pixel & 255).abs_diff(expected.round() as u32) <= 1,
                    "scale {scale}, pixel {i}: {} vs {expected}",
                    pixel & 255
                );
            }
            if plain[i] == WHITE {
                assert_eq!(lit[i], WHITE);
            }
            outside |= plain[i] == 0 && lit[i] != 0;
        }
        assert!(outside);
    }
}

#[test]
fn a_body_softer_than_any_window_is_left_out_and_ends_nothing() {
    let mut scene = Scene::default();
    let (all, body) = (Rect::new(0., 0., 96., 64.), Rect::new(20., 20., 24., 24.));
    scene.reset(all);
    let nothing = picture(&scene, 1, 96, 64);
    for soft in [1e4, 1e6, 1e9, 1e30, f32::MAX] {
        scene.reset(all);
        scene.goo(WHITE, soft, 0., [(body, 12.)]);
        assert!(picture(&scene, 1, 96, 64) == nothing, "{soft}");
        // Paint from elsewhere may say that such a body is small.
        let painting = Painting {
            primitives: vec![Primitive::Goo {
                rect: body,
                range: 0..1,
                soft,
                halo: 1.,
                color: WHITE,
                clip: all,
            }],
            goo_shapes: vec![(body, 12.)],
            size: (96., 64.),
            zoom: 1.,
            ..Painting::default()
        };
        scene.reset(all);
        scene.paste(&painting, all);
        assert!(picture(&scene, 1, 96, 64) == nothing, "{soft} by hand");
    }
}
