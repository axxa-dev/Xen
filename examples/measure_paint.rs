//! Windowless stage measurement: cargo run --release --example measure_paint.
use std::{hint::black_box, time::Instant};
use xen::{Gradient, GradientStop, Outline, Raster, Rect, Scene, Shadow, Shape, Stroke};

const WARMUP: usize = 30;
const SAMPLES: usize = 301;

fn measure(scale: u32, ramp: bool, shadow: bool) {
    let (width, height) = (360 * scale, 116 * scale);
    let view = Rect::new(0., 0., 360., 116.);
    let rect = Rect::new(30., 30., 300., 56.);
    let stops = [
        GradientStop::new(0., 0x3867ee, 1.),
        GradientStop::new(0.42, 0x18b7fe, 1.),
        GradientStop::new(1., 0x62e6b5, 1.),
    ];
    let gradient = Gradient::linear((0., 0.), (300., 56.), &stops);
    let glow = Shadow {
        offset: (0., 4.),
        blur: 12.,
        spread: 2.,
        color: 0x357df7,
        opacity: 0.65,
        inset: false,
    };
    let mut scene = Scene::<()>::default();
    let mut raster = Raster::new();
    let mut pixels = vec![0; (width * height) as usize];
    let mut samples = [const { Vec::new() }; 4];
    for i in 0..WARMUP + SAMPLES {
        let start = Instant::now();
        scene.reset(view);
        scene.quad(view, 0., 0x12171d);
        if shadow {
            scene.shadow(rect, 18., glow);
        }
        if ramp {
            scene.quad(rect, 18., gradient);
        } else {
            scene.quad(rect, 18., 0x3867ee);
        }
        let built = Instant::now();
        raster.prepare(black_box(&scene), scale as f32);
        let prepared = Instant::now();
        raster.software(&mut pixels, width, height);
        black_box(&pixels);
        let drawn = Instant::now();
        if i >= WARMUP {
            for (dest, elapsed) in samples.iter_mut().zip([
                built - start,
                prepared - built,
                drawn - prepared,
                drawn - built,
            ]) {
                dest.push(elapsed.as_nanos());
            }
        }
    }
    let stats = raster.stats();
    print!(
        "{scale}x gradients={} shadows={} instances={} paint_bytes={}",
        stats.gradients,
        stats.shadows,
        raster.instance_count(),
        stats.paint_bytes
    );
    for (stage, mut values) in ["compose", "prepare", "software", "prepare+software"]
        .into_iter()
        .zip(samples)
    {
        values.sort_unstable();
        print!(
            " {stage}={}/{}",
            values[SAMPLES / 2],
            values[(95 * SAMPLES).div_ceil(100) - 1]
        );
    }
    println!();
}

/// The thin edge of a whole window or of a disc, over a page that is painted anew with every frame.
#[derive(Clone, Copy, Debug)]
enum Edge {
    None,
    /// A drawing as large as the window.
    Stroke,
    Ring,
}

fn measure_edge(width: u32, height: u32, radius: f32, edge: Edge) {
    let view = Rect::new(0., 0., width as f32, height as f32);
    let line = Outline::new().rect(view.inset(0.5, 0.5), radius - 0.5);
    let stroke = Shape::builder(view).stroke(&line, Stroke::new(1.)).build();
    let mut scene = Scene::<()>::default();
    let mut raster = Raster::new();
    let mut pixels = vec![0; (width * height) as usize];
    let mut samples = Vec::new();
    for i in 0..WARMUP + SAMPLES {
        scene.reset(view);
        scene.quad(view, 0., 0x12171d ^ (i as u32 & 1));
        match edge {
            Edge::None => {}
            Edge::Stroke => scene.shape(view, &stroke, 0x405060),
            Edge::Ring => scene.ring(view, radius, 1., 0x405060),
        }
        let start = Instant::now();
        raster.prepare(black_box(&scene), 1.);
        raster.software(&mut pixels, width, height);
        black_box(&pixels);
        if i >= WARMUP {
            samples.push(start.elapsed().as_nanos());
        }
    }
    samples.sort_unstable();
    println!(
        "{width}x{height} radius={radius} edge={edge:?} instances={} prepare+software={}/{}",
        raster.instance_count(),
        samples[SAMPLES / 2],
        samples[(95 * SAMPLES).div_ceil(100) - 1]
    );
}

fn main() {
    println!("CPU full redraw; warmup={WARMUP} samples={SAMPLES} p50/p95 ns");
    let windows = [(360, 240, 12.), (1600, 1000, 12.), (3840, 2160, 12.)];
    for (width, height, radius) in windows.into_iter().chain([(400, 400, 200.)]) {
        for edge in [Edge::None, Edge::Stroke, Edge::Ring] {
            measure_edge(width, height, radius, edge);
        }
    }
    for scale in [1, 2, 3] {
        for (ramp, shadow) in [(false, false), (true, false), (false, true), (true, true)] {
            measure(scale, ramp, shadow);
        }
    }
}
