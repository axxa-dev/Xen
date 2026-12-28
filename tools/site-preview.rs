//! Offline source of the two animated previews. Each row is a directed change,
//! each column one instant. The web player uses the layout in motion.js.
use std::{
    io::{BufWriter, Write},
    path::Path,
    time::Duration,
};
use xen::{Headless, Render};

const FRAMES: usize = 41;
const W: usize = 384;
const H: usize = 76;

fn capture<T: Render>(host: &mut Headless<T>, x: f32, ms: u64, sheet: &mut [u8])
where
    T::Action: Copy + Eq,
    T: 'static,
{
    host.frame();
    host.click(x, 38.);
    let mut previous = 0;
    for i in 0..FRAMES {
        let at = i as u64 * ms / (FRAMES - 1) as u64;
        host.advance(Duration::from_millis(at - previous));
        previous = at;
        assert_eq!(host.frame().is_none(), i == FRAMES - 1);
        for (y, row) in host.pixels().chunks_exact(W).enumerate() {
            let start = (y * FRAMES + i) * W * 3;
            for (dst, pixel) in sheet[start..start + W * 3].chunks_exact_mut(3).zip(row) {
                dst.copy_from_slice(&pixel.to_be_bytes()[1..]);
            }
        }
    }
}

fn export(name: &str, count: usize, mut draw: impl FnMut(usize, usize, &mut [u8])) {
    let path = std::env::args_os().nth(1).unwrap();
    let mut out = BufWriter::new(
        std::fs::File::create(Path::new(&path).join(format!("{name}.ppm"))).unwrap(),
    );
    writeln!(out, "P6\n{} {}\n255", W * FRAMES, H * count * (count - 1)).unwrap();
    let mut row = vec![0; W * H * FRAMES * 3];
    for from in 0..count {
        for to in 0..count {
            if from == to {
                continue;
            }
            draw(from, to, &mut row);
            out.write_all(&row).unwrap();
        }
    }
    out.flush().unwrap();
}

mod segments {
    #[allow(dead_code)]
    mod program {
        include!("../site/examples/segments.rs");
        pub fn draw(from: usize, to: usize, row: &mut [u8]) {
            let mut app = App::new();
            app.selected = from;
            let mut host = xen::Headless::new(app, 384, 76);
            crate::capture(&mut host, 72. + 120. * to as f32, 1150, row);
            assert_eq!(host.app().selected, to);
        }
    }
    pub use program::draw;
}
mod pull {
    #[allow(dead_code)]
    mod program {
        include!("../site/examples/pull.rs");
        pub fn draw(from: usize, to: usize, row: &mut [u8]) {
            let mut app = App::new();
            app.on = from == 1;
            let mut host = xen::Headless::new(app, 384, 76);
            crate::capture(&mut host, 102., 1700, row);
            assert_eq!(host.app().on, to == 1);
        }
    }
    pub use program::draw;
}
fn main() {
    export("segments", 3, segments::draw);
    export("pull", 2, pull::draw);
}
