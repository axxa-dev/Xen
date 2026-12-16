#[cfg(not(target_os = "android"))]
mod corpus;
#[cfg(not(target_os = "android"))]
use xen::*;

#[cfg(not(target_os = "android"))]
struct Pulse {
    on: bool,
    grid: Option<corpus::Grid>,
    document: Option<corpus::Document>,
}
#[cfg(not(target_os = "android"))]
impl Render for Pulse {
    type Action = ();
    fn renderer_changed(&mut self, status: xen::RendererStatus) {
        eprintln!(
            "renderer: {:?}; prior attempts: {:?}",
            status.active, status.failures
        );
    }

    fn event(&mut self, _: (), event: Event) -> bool {
        if event != Event::Press {
            return false;
        }
        self.on = !self.on;
        true
    }
    fn render(&mut self, s: &mut Scene<()>, r: Rect) -> Option<std::time::Duration> {
        let color = |on| if on { 0x20c060 } else { 0x203040 };
        if let Some(document) = self.document {
            for i in 0..corpus::ROWS {
                let top = (i * corpus::STEP) as f32;
                let (highlighted, text) = document.row(i, self.on);
                s.quad(
                    Rect::new(0., top, r.w, corpus::STEP as f32),
                    0.,
                    color(highlighted),
                );
                s.label(0., top, corpus::FONT, false, 0xffffff, text);
            }
        } else if let Some(corpus::Grid { width, height }) = self.grid {
            for y in 0..720 / height {
                for x in 0..980 / width {
                    s.quad(
                        Rect::new(
                            (x * width) as f32,
                            (y * height) as f32,
                            width as f32,
                            height as f32,
                        ),
                        0.,
                        color(self.on ^ ((x + y) % 2 == 1)),
                    );
                }
            }
        } else {
            s.quad(r, 0., color(self.on))
        }
        s.hit(r, ());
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
    run_with_renderer(
        "Pulse",
        backend.map(Renderer::Exact).unwrap_or_default(),
        Pulse {
            on: false,
            grid: corpus::grid(),
            document: corpus::document(),
        },
    )
}

#[cfg(target_os = "android")]
fn main() -> Result<(), &'static str> {
    Err("Pulse is a desktop window probe. Android requires a NativeActivity entry point.")
}
