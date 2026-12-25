//! Windowless stage measurement: cargo run --release --example measure_goo.
use std::{hint::black_box, time::Instant};
use xen::{Raster, Rect, Scene};

const WARMUP: usize = 30;
const SAMPLES: usize = 301;

fn measure(scale: u32, goo: bool) {
    // Leave room for both Gaussian margins around a 300 x 56 logical body.
    let view = Rect::new(0., 0., 360., 116.);
    let (w, h) = (360 * scale, 116 * scale);
    let mut scene = Scene::<()>::default();
    let mut raster = Raster::new();
    let mut pixels = vec![0; (w * h) as usize];
    let mut samples = [const { Vec::new() }; 4];
    for frame in 0..WARMUP + SAMPLES {
        let start = Instant::now();
        scene.reset(view);
        scene.quad(view, 0., 0x12171d);
        if goo {
            let caps = [
                (Rect::new(30., 30., 74., 56.), 28.),
                (Rect::new(256., 30., 74., 56.), 28.),
            ];
            let drops = (0..12).map(|i| {
                let phase = frame as f32 * 0.075 + i as f32 * 0.65;
                let r = 6. + 2. * phase.cos();
                let x = 103. + 14. * i as f32;
                let y = 58. + 18. * phase.sin();
                (Rect::new(x - r, y - r, 2. * r, 2. * r), r)
            });
            scene.goo(0x54dabb, 4.5, 110. / 255., caps.into_iter().chain(drops));
        }
        let built = Instant::now();
        raster.prepare(black_box(&scene), scale as f32);
        let prepared = Instant::now();
        raster.software(&mut pixels, w, h);
        black_box(&pixels);
        let drawn = Instant::now();
        assert_eq!(raster.stats().goos_rasterized, usize::from(goo));
        if frame >= WARMUP {
            let stages = [
                built - start,
                prepared - built,
                drawn - prepared,
                drawn - built,
            ];
            for (out, elapsed) in samples.iter_mut().zip(stages) {
                out.push(elapsed.as_nanos());
            }
        }
    }
    print!(
        "{scale}x {w}x{h} goo={goo} instances={}",
        raster.instance_count()
    );
    for (stage, mut times) in ["compose", "prepare", "software", "prepare+software"]
        .into_iter()
        .zip(samples)
    {
        times.sort_unstable();
        let p50 = times[SAMPLES / 2];
        let p95 = times[(95 * SAMPLES).div_ceil(100) - 1];
        print!(" {stage}={p50}/{p95}");
    }
    println!();
}

fn main() {
    println!("CPU full redraw; warmup={WARMUP} samples={SAMPLES} p50/p95 ns");
    for scale in [1, 2, 3] {
        for goo in [false, true] {
            measure(scale, goo);
        }
    }
}
