//! Rebuild the same logical scene on each pass; never time window presentation here.
use std::{hint::black_box, time::Instant};
use xen::{Raster, Rect, Scene};
fn main() {
    for (cols, rows) in [(180, 50), (360, 100)] {
        let a = "a".repeat(cols);
        let mut b = a.clone();
        b.replace_range(0..1, "b");
        let view = Rect::new(0., 0., cols as f32 * 10., rows as f32 * 20.);
        for (case, edited) in [
            ("cursor", a.as_str()),
            ("edit+cursor", b.as_str()),
            ("delete+cursor", &a[..cols - 1]),
        ] {
            let mut scene = Scene::<()>::default();
            let mut raster = Raster::new();
            let mut build = Vec::with_capacity(300);
            let mut prepare = Vec::with_capacity(300);
            for frame in 0..330 {
                let now = Instant::now();
                scene.reset(view);
                scene.quad(view, 0., 0x12171d);
                for row in 0..rows {
                    let text = if row == rows / 2 && frame % 2 == 1 {
                        edited
                    } else {
                        &a
                    };
                    scene.label(0., (row * 20) as f32, 13., false, 0xe3f4f4, text);
                }
                scene.quad(
                    Rect::new(4. + (frame % 2) as f32 * 8., 5., 2., 14.),
                    0.,
                    0x98fcca,
                );
                let composed = Instant::now();
                raster.prepare(black_box(&scene), 1.);
                black_box(&raster);
                let ready = Instant::now();
                if frame >= 30 {
                    build.push((composed - now).as_nanos());
                    prepare.push((ready - composed).as_nanos());
                }
            }
            build.sort_unstable();
            prepare.sort_unstable();
            println!(
                "{cols}x{rows} {} instances={} compose_ns={}/{} prepare_ns={}/{}",
                case,
                raster.instance_count(),
                build[149],
                build[284],
                prepare[149],
                prepare[284]
            );
            println!("last warm frame: {:?}", raster.stats());
        }
    }
}
