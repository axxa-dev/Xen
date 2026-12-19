use std::{hint::black_box, time::Instant};
use xen::{Raster, Rect, Scene};
fn main() {
    let mut scene = Scene::<()>::default();
    let mut raster = Raster::new();
    let mut pixels = vec![0; 980 * 720];
    let mut results = [Vec::new(), Vec::new(), Vec::new()];
    for frame in 0..220 {
        let start = Instant::now();
        let viewport = Rect::new(0., 0., 980., 720.);
        scene.reset(viewport);
        scene.quad(viewport, 0., 0x121212);
        for i in 0..100 {
            let x = 10. + 96. * (i % 10) as f32;
            let y = 10. + 70. * (i / 10) as f32;
            scene.quad(
                Rect::new(x, y, 90., 64.),
                9.,
                if i == frame % 100 { 0x008844 } else { 0x343434 },
            );
            scene.label(x + 6., y + 18., 14., false, 0xffffff, "12 × 40 kg");
        }
        let built = Instant::now();
        raster.prepare(&scene, 1.);
        let prepared = Instant::now();
        raster.software(&mut pixels, 980, 720);
        black_box(&pixels);
        let end = Instant::now();
        if frame >= 20 {
            for (samples, t) in
                results
                    .iter_mut()
                    .zip([built - start, prepared - built, end - prepared])
            {
                samples.push(t.as_nanos())
            }
        }
    }
    println!(
        "980x720 cpu instances={} warmup=20 n=200",
        raster.instance_count()
    );
    for (name, mut samples) in ["scene", "prepare", "software"].into_iter().zip(results) {
        samples.sort_unstable();
        println!("{name} p50={}ns p95={}ns", samples[99], samples[189]);
    }
}
