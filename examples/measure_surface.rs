//! Windowless stage measurement: cargo run --release --example measure_surface.
//! A live surface that shows other pixels on every frame, as the frames of another process do.
use std::{hint::black_box, sync::Arc, time::Instant};
use xen::{Element, Raster, Rect, Scene, Surface};

const WARMUP: usize = 10;
const SAMPLES: usize = 101;

struct Lent(Arc<[u8]>);
impl AsRef<[u8]> for Lent {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// Premultiplied pixels of one frame: opaque, or with a translucent band every fourth row.
fn frame(width: u32, height: u32, step: u8, opaque: bool) -> Arc<[u8]> {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let alpha = if opaque || y % 4 != 0 { 255 } else { 128 };
        for x in 0..width {
            let shade = (x as u8).wrapping_add(step);
            pixels.extend([shade.min(alpha), (y as u8).min(alpha), 64, alpha]);
        }
    }
    pixels.into()
}

fn measure(source: (u32, u32), window: (u32, u32), opaque: bool) {
    let view = Rect::new(0., 0., window.0 as f32, window.1 as f32);
    let frames = [0, 1].map(|step| frame(source.0, source.1, step, opaque));
    let mut surface = Surface::new(source.0, source.1, Lent(frames[0].clone())).unwrap();
    let mut scene = Scene::<()>::default();
    let mut raster = Raster::new();
    let mut pixels = vec![0; (window.0 * window.1) as usize];
    let mut samples = [const { Vec::new() }; 3];
    for step in 0..WARMUP + SAMPLES {
        let start = Instant::now();
        surface.replace(source.0, source.1, Lent(frames[step % 2].clone()));
        scene.reset(view);
        scene.quad(view, 0., 0x12171d);
        surface.paint(&mut scene, view);
        let built = Instant::now();
        raster.prepare(black_box(&scene), 1.);
        let prepared = Instant::now();
        raster.software(&mut pixels, window.0, window.1);
        black_box(&pixels);
        let drawn = Instant::now();
        assert_eq!(raster.stats().atlas_bytes, 0);
        if step >= WARMUP {
            let stages = [built - start, prepared - built, drawn - prepared];
            for (out, elapsed) in samples.iter_mut().zip(stages) {
                out.push(elapsed.as_nanos());
            }
        }
    }
    print!(
        "{}x{} shown at {}x{} opaque={opaque}",
        source.0, source.1, window.0, window.1
    );
    for (stage, mut times) in ["compose", "prepare", "software"].into_iter().zip(samples) {
        times.sort_unstable();
        let p50 = times[SAMPLES / 2];
        let p95 = times[(95 * SAMPLES).div_ceil(100) - 1];
        print!(" {stage}={p50}/{p95}");
    }
    println!();
}

fn main() {
    println!("CPU full redraw of one live surface; warmup={WARMUP} samples={SAMPLES} p50/p95 ns");
    for opaque in [true, false] {
        measure((1280, 720), (1280, 720), opaque);
        measure((1920, 1080), (1920, 1080), opaque);
        measure((1280, 720), (1920, 1080), opaque);
    }
}
