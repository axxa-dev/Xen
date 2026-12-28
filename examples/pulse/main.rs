#[cfg(not(target_os = "android"))]
mod corpus;
#[cfg(not(target_os = "android"))]
use xen::*;

#[cfg(not(target_os = "android"))]
struct Pulse {
    on: bool,
    grid: Option<corpus::Grid>,
    document: Option<corpus::Document>,
    hover: bool,
    animate: bool,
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
        // Request a full composition for each move, without changing any pixels.
        if self.hover && matches!(event, Event::Hover { .. }) {
            return true;
        }
        if event != Event::Press {
            return false;
        }
        self.on = !self.on;
        true
    }
    fn render(&mut self, s: &mut Scene<()>, r: Rect) -> Option<std::time::Duration> {
        if self.animate {
            self.on = !self.on;
        }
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
        if self.hover {
            s.on_hover(r, ());
        }
        self.animate
            .then(|| std::time::Duration::from_secs_f64(1. / 60.))
    }
}

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    let backend = std::env::args()
        .nth(1)
        .as_deref()
        .map(Backend::from_name)
        .transpose()?;
    let repaint = std::env::var("PULSE_REPAINT").unwrap_or_default();
    // Its frames are measured: all of them are drawn by the renderer it is told, unless it is asked for the others too.
    let mut options = WindowOptions::new("Pulse")
        .renderer(backend.map(Renderer::Exact).unwrap_or_default())
        .software_first(std::env::var("XEN_SOFTWARE_FIRST").as_deref() == Ok("1"));
    if std::env::var_os("PULSE_QUEUED").is_some() {
        options = options.presentation(Presentation::Queued);
    }
    run_with_options(
        options,
        Pulse {
            on: false,
            grid: corpus::grid(),
            document: corpus::document(),
            hover: repaint == "hover",
            animate: repaint == "animate",
        },
    )
}

#[cfg(target_os = "android")]
fn main() -> Result<(), &'static str> {
    Err("Pulse is a desktop window probe. Android requires a NativeActivity entry point.")
}
