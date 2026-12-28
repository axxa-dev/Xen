//! A window that paints its own frame and has rounded corners: `cargo run --example outline [metal|vulkan|gl|software]`.
//!
//! The scene covers the whole window; [`Scene::window_outline`] cuts the corners where the window can be seen
//! through. Where it cannot, the corners show what was painted there, which is the frame's own colour.
#[cfg(not(target_os = "android"))]
use xen::*;

#[cfg(not(target_os = "android"))]
struct Framed {
    filling: bool,
}

#[cfg(not(target_os = "android"))]
impl Render for Framed {
    type Action = ();
    fn renderer_changed(&mut self, status: RendererStatus) {
        eprintln!(
            "renderer: {:?}; prior attempts: {:?}",
            status.active, status.failures
        );
    }
    fn window_changed(&mut self, state: &WindowState) -> bool {
        // A window that fills the screen, or stands at an end of it, has no corners to round.
        let filling = state.maximized || state.fullscreen || state.tiled.any();
        std::mem::replace(&mut self.filling, filling) != filling
    }
    fn render(&mut self, s: &mut Scene<()>, r: Rect) -> Option<std::time::Duration> {
        s.quad(r, 0., 0xf0b020);
        s.quad(r.inset(24., 24.), 12., 0x102030);
        s.window_drag(r);
        s.window_resize(6.);
        if !self.filling {
            s.window_outline(32.);
        }
        None
    }
}

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    let backend = std::env::args()
        .nth(1)
        .as_deref()
        .map(Backend::from_name)
        .transpose()?;
    run_with_options(
        WindowOptions::new("Outline")
            .size(360., 240.)
            .min_size(Some((160., 120.)))
            .decorations(false)
            .transparent(true)
            .renderer(backend.map(Renderer::Exact).unwrap_or_default()),
        Framed { filling: false },
    )
}

#[cfg(target_os = "android")]
fn main() {}
