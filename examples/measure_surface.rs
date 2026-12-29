//! Windowless stage measurement: cargo run --release --example measure_surface.
//! Cached pictures, a continuously resizing picture and live frame replacement.
use std::{hint::black_box, sync::Arc, time::Instant};
use xen::{Element, Picture, Raster, Rect, Scene, Surface};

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

fn live(source: (u32, u32), window: (u32, u32), opaque: bool) {
    let frames = [0, 1].map(|step| frame(source.0, source.1, step, opaque));
    let mut surface = Surface::new(source.0, source.1, Lent(frames[0].clone())).unwrap();
    let name = format!(
        "{}x{} shown at {}x{} opaque={opaque}",
        source.0, source.1, window.0, window.1
    );
    let uploaded = measure(&name, window, |scene, view, step| {
        surface.replace(source.0, source.1, Lent(frames[step % 2].clone()));
        surface.paint(scene, view);
    });
    assert_eq!(uploaded, 0, "live pixels never enter the atlas");
}

fn pictures(
    name: &str,
    count: usize,
    source: (u32, u32),
    window: (u32, u32),
    place: impl Fn(usize, usize) -> Rect,
) {
    let images: Vec<_> = (0..count)
        .map(|step| {
            Picture::rgba(
                source.0,
                source.1,
                frame(source.0, source.1, step as u8, true),
            )
            .unwrap()
        })
        .collect();
    measure(name, window, |scene, _, step| {
        for (index, image) in images.iter().enumerate() {
            image.paint(scene, place(index, step));
        }
    });
}

fn measure(
    name: &str,
    window: (u32, u32),
    mut paint: impl FnMut(&mut Scene<()>, Rect, usize),
) -> usize {
    let mut uploaded = 0;
    let mut first = 0;
    let view = Rect::new(0., 0., window.0 as f32, window.1 as f32);
    let mut scene = Scene::<()>::default();
    let mut raster = Raster::new();
    let mut pixels = vec![0; (window.0 * window.1) as usize];
    let mut samples = [const { Vec::new() }; 4];
    for step in 0..WARMUP + SAMPLES {
        let start = Instant::now();
        scene.reset(view);
        scene.quad(view, 0., 0x12171d);
        paint(&mut scene, view, step);
        let built = Instant::now();
        raster.prepare(black_box(&scene), 1.);
        let prepared = Instant::now();
        raster.software(&mut pixels, window.0, window.1);
        black_box(&pixels);
        let drawn = Instant::now();
        uploaded += raster.stats().atlas_bytes;
        if step == 0 {
            first = (drawn - start).as_nanos();
        }
        if step >= WARMUP {
            let stages = [
                built - start,
                prepared - built,
                drawn - prepared,
                drawn - start,
            ];
            for (out, elapsed) in samples.iter_mut().zip(stages) {
                out.push(elapsed.as_nanos());
            }
        }
    }
    print!("{name} first={first}");
    for (stage, mut times) in ["compose", "prepare", "software", "total"]
        .into_iter()
        .zip(samples)
    {
        times.sort_unstable();
        print!(
            " {stage}={}/{}",
            times[SAMPLES / 2],
            times[(95 * SAMPLES).div_ceil(100) - 1]
        );
    }
    println!();
    uploaded
}

fn main() {
    println!("CPU full redraw of pictures; warmup={WARMUP} samples={SAMPLES} p50/p95 ns");
    let size = |w: usize, h: usize| Rect::new(0., 0., w as f32, h as f32);
    pictures(
        "64x512² at 40²",
        64,
        (512, 512),
        (320, 320),
        |index, _| size(40, 40).at((index % 8 * 40) as f32, (index / 8 * 40) as f32, 40., 40.),
    );
    pictures(
        "natural 1920x1080",
        1,
        (1920, 1080),
        (1920, 1080),
        |_, _| size(1920, 1080),
    );
    pictures(
        "resize 512² to 28..248²",
        1,
        (512, 512),
        (256, 256),
        |_, step| size(28 + 2 * step, 28 + 2 * step),
    );
    // A photograph in a window that is being sized, much smaller than it is and nearly as large.
    let photo = (4000, 3000);
    pictures(
        "resize 4000x3000 to 800..1020 wide",
        1,
        photo,
        (1024, 768),
        |_, step| size(800 + 2 * step, (800 + 2 * step) * 3 / 4),
    );
    pictures(
        "resize 4000x3000 to 3600..3820 wide",
        1,
        photo,
        (3840, 2880),
        |_, step| size(3600 + 2 * step, (3600 + 2 * step) * 3 / 4),
    );
    println!("CPU full redraw of one live surface; warmup={WARMUP} samples={SAMPLES} p50/p95 ns");
    for opaque in [true, false] {
        live((1280, 720), (1280, 720), opaque);
        live((1920, 1080), (1920, 1080), opaque);
        live((1280, 720), (1920, 1080), opaque);
        live((1920, 1080), (1280, 720), opaque);
        live((3840, 2160), (1280, 720), opaque);
    }
}
