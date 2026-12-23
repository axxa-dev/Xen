//! Repeated full redraws of the same page. Run in release mode on an idle machine.
use std::{hint::black_box, time::Instant};
use xen::{Raster, Rect, Scene};

#[derive(Clone, Copy, Debug)]
enum Mode {
    Plain,
    Round,
    Blur(u32),
    Mapped,
    Named(bool),
}
fn compose(scene: &mut Scene<()>, mode: Mode, face: &xen::Typeface) {
    let view = Rect::new(0., 0., 360., 800.);
    scene.reset(view);
    scene.quad(view, 0., 0x192331);
    for i in 0..40 {
        scene.quad(
            view.band(i as f32 * 20., 9.),
            0.,
            if i % 2 == 0 { 0x5279bf } else { 0x57e6bd },
        );
    }
    let box_rect = Rect::new(20., 280., 320., 240.);
    if let Mode::Blur(d) = mode {
        scene.backdrop_blur(box_rect, xen::Blur::new(4.).downsample(d));
    }
    // At half scale the double-sized local panel lands on the exact same
    // physical pixels as Plain. This isolates mapping from changed fill cost.
    let factor = if matches!(mode, Mode::Mapped) { 2. } else { 1. };
    let box_rect = Rect::new(
        box_rect.x * factor,
        box_rect.y * factor,
        box_rect.w * factor,
        box_rect.h * factor,
    );
    let paint = |s: &mut Scene<()>| {
        s.veil(box_rect, 0., 0x18202d, 0.42);
        for i in 0..9 {
            let row = box_rect.band((i as f32 * 30. - 6.) * factor, 12. * factor);
            if matches!(mode, Mode::Named(_)) {
                face.paint(
                    s,
                    Rect::new(row.x, row.y, row.w, 26.),
                    18.,
                    0xeeeeee,
                    "Measured slant and advance",
                );
            } else {
                s.quad(row, 0., 0xeeeeee);
            }
        }
    };
    match mode {
        Mode::Round => scene.clip_rounded(box_rect, 32., paint),
        Mode::Mapped => scene.scale_about((0., 0.), 0.5, |s| s.clip(box_rect, paint)),
        Mode::Plain | Mode::Blur(_) | Mode::Named(_) => scene.clip(box_rect, paint),
    }
}
fn measure(scale: u32, mode: Mode) {
    const WARM: usize = 8;
    const N: usize = 41;
    let (width, height) = (360 * scale, 800 * scale);
    let mut scene = Scene::<()>::default();
    let mut raster = Raster::new();
    let face = xen::Typeface::new(ttf_noto_sans::REGULAR)
        .unwrap()
        .italic(matches!(mode, Mode::Named(true)));
    let mut pixels = vec![0; (width * height) as usize];
    let mut samples = [[0u128; N]; 3];
    for i in 0..WARM + N {
        let t = Instant::now();
        compose(&mut scene, mode, &face);
        let composed = Instant::now();
        raster.prepare(black_box(&scene), scale as f32);
        let prepared = Instant::now();
        raster.software(black_box(&mut pixels), width, height);
        let drawn = Instant::now();
        black_box(&pixels);
        if i >= WARM {
            for (v, elapsed) in
                samples
                    .iter_mut()
                    .zip([composed - t, prepared - composed, drawn - prepared])
            {
                v[i - WARM] = elapsed.as_nanos();
            }
        }
    }
    print!("{scale}x {mode:?}");
    for (stage, mut values) in ["compose", "prepare", "software"].into_iter().zip(samples) {
        values.sort_unstable();
        print!(
            " {stage}={}/{}",
            values[N / 2],
            values[(N * 95).div_ceil(100) - 1]
        );
    }
    println!();
}
fn main() {
    println!("p50/p95 ns; 8 warm, 41 samples, full 360x800, region 320x240");
    for scale in 1..=3 {
        for mode in [
            Mode::Plain,
            Mode::Round,
            Mode::Mapped,
            Mode::Named(false),
            Mode::Named(true),
            Mode::Blur(1),
            Mode::Blur(2),
            Mode::Blur(4),
        ] {
            measure(scale, mode);
        }
    }
}
