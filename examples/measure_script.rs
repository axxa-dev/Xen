//! Windowless measurement of text outside ASCII: cargo run --release --example measure_script.
//! One line of growing length, new at every frame, as an editor or a log shows it.
use std::{hint::black_box, time::Instant};
use xen::{Element, Raster, Rect, Scene, Typeface};

fn main() {
    let face = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
    println!("one new line a frame; samples=31 p50/p95 us of prepare");
    for (name, unit) in [
        ("latin", "abcd efg "),
        ("dashes", "abc — ef "),
        ("cyrillic", "привет а "),
    ] {
        for repeat in [10, 100, 1000] {
            let body = unit.repeat(repeat);
            let mut scene = Scene::<()>::default();
            let mut raster = Raster::new();
            let mut times = Vec::new();
            for step in 0..36 {
                let text = format!("{step:03} {body}");
                scene.reset(Rect::new(0., 0., 900., 40.));
                face.label(&text, 14., 0xffffff)
                    .paint(&mut scene, Rect::new(0., 0., 900., 40.));
                let start = Instant::now();
                raster.prepare(black_box(&scene), 1.);
                if step >= 5 {
                    times.push(start.elapsed().as_nanos() as f64 / 1000.);
                }
            }
            times.sort_by(f64::total_cmp);
            println!(
                "{name} chars={} {:.1}/{:.1}",
                body.chars().count(),
                times[15],
                times[29]
            );
        }
    }
}
