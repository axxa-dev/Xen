//! cargo run --release --example sampling -- software  (or gl, vulkan, metal).
//! Left: a Picture. Right: a Surface. Sizes 28, 36 and 48 at 1, 1.25 and 1.5x,
//! each first as a square and then through a circular clip.
//! Press anywhere to compare the default (green marker) to nearest (amber).
#[cfg(not(target_os = "android"))]
use xen::*;

#[cfg(not(target_os = "android"))]
struct Sample(Picture, Surface);

#[cfg(not(target_os = "android"))]
impl Render for Sample {
    type Action = ();
    fn observe_press(&mut self, _: Pointer, _: (f32, f32), _: std::time::Duration) -> bool {
        // No hit regions: this changes the drawing, not the interaction map.
        self.0.sampling = if self.0.sampling == Sampling::Area {
            Sampling::Nearest
        } else {
            Sampling::Area
        };
        self.1.sampling = self.0.sampling;
        true
    }
    fn render(&mut self, scene: &mut Scene<()>, view: Rect) -> Option<std::time::Duration> {
        scene.quad(view, 0., 0x18202d);
        for (row, scale) in [1., 1.25, 1.5].into_iter().enumerate() {
            for col in 0..6 {
                let size = [28., 36., 48.][col % 3];
                let x = 40. + 80. * col as f32;
                for round in [false, true] {
                    let y = 40. + 160. * row as f32 + if round { 80. } else { 0. };
                    let rect = Rect::new(x - size / 2., y - size / 2., size, size);
                    scene.scale_about((x, y), scale, |s| {
                        let ink = |s: &mut Scene<()>| {
                            if col < 3 {
                                self.0.paint(s, rect);
                            } else {
                                self.1.paint(s, rect);
                            }
                        };
                        if round {
                            s.clip_rounded(rect, size / 2., ink);
                        } else {
                            ink(s);
                        }
                    });
                }
            }
        }
        let marker = if self.0.sampling == Sampling::Area {
            0x57e6bd
        } else {
            0xffb94a
        };
        scene.quad(Rect::new(0., 0., 4., 4.), 0., marker);
        None
    }
}

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    let backend =
        Backend::from_name(&std::env::args().nth(1).unwrap_or_else(|| "software".into()))?;
    // Fine concentric strokes, diagonals and a broad contrasting silhouette.
    let mut pixels = Vec::with_capacity(512 * 512 * 4);
    for y in -256i32..256 {
        for x in -256i32..256 {
            let radius = ((x * x + y * y) as f32).sqrt();
            let color = if (x + y).abs() < 33 || (x - y).abs() < 33 {
                [255, 215, 83, 255]
            } else if radius < 126. {
                if (x + 2 * y).rem_euclid(9) < 4 {
                    [18, 56, 111, 255]
                } else {
                    [239, 251, 255, 255]
                }
            } else if radius < 155. || (200.0..212.0).contains(&radius) {
                [250, 254, 255, 255]
            } else if radius as i32 % 7 < 4 {
                [8, 41, 96, 255]
            } else {
                [89, 207, 202, 255]
            };
            pixels.extend(color);
        }
    }
    let picture = Picture::rgba(512, 512, pixels.clone()).unwrap();
    let surface = Surface::new(512, 512, pixels).unwrap();
    run_with_options(
        WindowOptions::new("Sampling")
            .size(480., 480.)
            .min_size(None)
            .resizable(false)
            .decorations(false)
            .renderer(Renderer::Exact(backend)),
        Sample(picture, surface),
    )
}

#[cfg(target_os = "android")]
fn main() {}
