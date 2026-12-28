//! A live surface: pixels drawn elsewhere and replaced on every frame, shown at any size.
//! Pass `software`, `gl`, `vulkan` or `metal` to require one renderer.
#[cfg(not(target_os = "android"))]
use xen::*;

#[cfg(not(target_os = "android"))]
const SIDE: u32 = 64;

#[cfg(not(target_os = "android"))]
struct Live {
    started: std::time::Instant,
    shown: u64,
    surface: Surface,
}

/// Premultiplied RGBA: a red column, a band of white at half coverage, squares that travel.
#[cfg(not(target_os = "android"))]
fn frame(step: u64) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            pixels.extend(match (x, y) {
                (0..8, _) => [255, 0, 0, 255],
                (_, 0..8) => [128, 128, 128, 128],
                _ if (u64::from(x) + step) / 8 % 2 == u64::from(y / 8 % 2) => [32, 192, 96, 255],
                _ => [0, 0, 0, 0],
            });
        }
    }
    pixels
}

#[cfg(not(target_os = "android"))]
impl Render for Live {
    type Action = ();
    fn renderer_changed(&mut self, status: RendererStatus) {
        eprintln!(
            "renderer: {:?}; prior attempts: {:?}",
            status.active, status.failures
        );
    }
    fn render(&mut self, s: &mut Scene<()>, r: Rect) -> Option<std::time::Duration> {
        // The host may compose without presenting, so the picture follows the clock.
        let step = self.started.elapsed().as_millis() as u64 / 250;
        if step != self.shown {
            self.shown = step;
            self.surface.replace(SIDE, SIDE, frame(step));
        }
        s.quad(r, 0., 0x102030);
        let side = r.w.min(r.h);
        let middle = Rect::new((r.w - side) / 2., (r.h - side) / 2., side, side);
        self.surface.paint(s, middle);
        Some(std::time::Duration::from_millis(250))
    }
}

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    let backend = std::env::args()
        .nth(1)
        .as_deref()
        .map(Backend::from_name)
        .transpose()?;
    run_with_renderer(
        "Live surface",
        backend.map(Renderer::Exact).unwrap_or_default(),
        Live {
            started: std::time::Instant::now(),
            shown: 0,
            surface: Surface::new(SIDE, SIDE, frame(0)).ok_or("No surface")?,
        },
    )
}

#[cfg(target_os = "android")]
fn main() -> Result<(), &'static str> {
    Err("This is a desktop window probe. Android requires a NativeActivity entry point.")
}
