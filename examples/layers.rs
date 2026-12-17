//! One card painted four times, each as a layer at another opacity: `cargo run --example layers [vulkan|gl|software]`.
//!
//! A layer fades as a whole ([`Scene::opacity`]): the stripe and the text stay as strong against the card as in
//! the last column, however far the card itself has faded into the background.
#[cfg(not(target_os = "android"))]
use xen::*;

#[cfg(not(target_os = "android"))]
struct Cards;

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
            .size(470., 160.)
            .min_size(None)
            .resizable(false)
            .decorations(false)
            .renderer(backend.map(Renderer::Exact).unwrap_or_default()),
        Cards,
    )
}

#[cfg(target_os = "android")]
fn main() {}
