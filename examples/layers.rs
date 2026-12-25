//! One card painted four times, each as a layer at another opacity: `cargo run --example layers [metal|vulkan|gl|software]`.
//!
//! A layer fades as a whole ([`Scene::opacity`]): the stripe and the text stay as strong against the card as in
//! the last column, however far the card itself has faded into the background.
//! The next row shows a three-stop fill and a radial veil, with outer and inset
//! shadows. The last row shows a clipped fade and a ramp crossing texture rows.
#[cfg(not(target_os = "android"))]
use xen::*;

#[cfg(not(target_os = "android"))]
struct Cards {
    many: [GradientStop; 301],
}

#[cfg(not(target_os = "android"))]
impl Render for Cards {
    type Action = ();
    fn renderer_changed(&mut self, status: RendererStatus) {
        eprintln!(
            "renderer: {:?}; prior attempts: {:?}",
            status.active, status.failures
        );
    }
    fn render(&mut self, s: &mut Scene<()>, r: Rect) -> Option<std::time::Duration> {
        s.quad(r, 0., 0x102030);
        // A band behind the cards shows what each layer lets through.
        s.quad(Rect::new(0., 60., r.w, 40.), 0., 0x2080e0);
        for (column, opacity) in [0.25, 0.5, 0.75, 1.].into_iter().enumerate() {
            let card = Rect::new(20. + column as f32 * 110., 20., 90., 120.);
            s.opacity(opacity, |s| {
                // Opposite corners remain square, including inside the faded layers.
                s.quad(card, [18., 0., 10., 0.], 0xf0f0f0);
                s.quad(Rect::new(card.x, card.y + 50., card.w, 20.), 0., 0xe02020);
                // A layer in a layer: mixed with the card first, then faded with it.
                s.opacity(0.5, |s| {
                    s.veil(
                        Rect::new(card.x + 30., card.y + 80., 30., 30.),
                        [0., 12., 0., 6.],
                        0x102030,
                        0.75,
                    )
                });
                s.label(card.x + 10., card.y + 12., 16., true, 0x102030, "Layer");
            });
        }
        let panel = Rect::new(20., 184., 201., 61.);
        let corners = [18., 4., 14., 0.];
        let glow = Shadow {
            offset: (4., 6.),
            blur: 12.,
            spread: 2.,
            color: 0x00a0ff,
            opacity: 0.75,
            inset: false,
        };
        let stops = [
            GradientStop::new(1.2, 0x0000ff, 1.),
            GradientStop::new(0.5, 0x00ff00, 1.),
            GradientStop::new(-0.2, 0xff0000, 1.),
        ];
        s.shadow(panel, corners, glow);
        s.quad(
            panel,
            corners,
            Gradient::linear((0.5, 30.5), (200.5, 30.5), &stops),
        );
        let right = Rect::new(248., 184., 201., 61.);
        s.veil(
            right,
            18.,
            Gradient::radial((100.5, 30.5), 100., &stops),
            0.8,
        );
        s.shadow(
            right,
            18.,
            Shadow {
                inset: true,
                color: 0x000000,
                ..glow
            },
        );
        let lower = Rect::new(20., 284., 201., 61.);
        let fade = [
            GradientStop::new(0., 0xff0000, 1.),
            GradientStop::new(1., 0x0000ff, 0.),
        ];
        s.clip(Rect::new(48., 270., 148., 96.), |s| {
            s.opacity(0.5, |s| {
                s.shadow(lower, 12., glow);
                s.quad(lower, 12., Gradient::linear((0.5, 0.5), (0.5, 60.5), &fade));
            })
        });
        s.quad(
            Rect::new(248., 284., 201., 61.),
            12.,
            Gradient::linear((0.5, 0.), (200.5, 0.), &self.many),
        );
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
        WindowOptions::new("Layers")
            .size(470., 368.)
            .min_size(None)
            .resizable(false)
            .decorations(false)
            .renderer(backend.map(Renderer::Exact).unwrap_or_default()),
        Cards {
            many: std::array::from_fn(|i| {
                let level = (i * 255 / 300) as u32;
                GradientStop::new(i as f32 / 300., ((255 - level) << 16) | level, 1.)
            }),
        },
    )
}

#[cfg(target_os = "android")]
fn main() {}
