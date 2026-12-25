//! Compare the same composed scene on a requested presenter: parity software|gl|vulkan|metal.
//! Click anywhere to toggle filtering without changing the source or sheet tint.
#[cfg(not(target_os = "android"))]
use xen::*;

#[cfg(not(target_os = "android"))]
struct Sample {
    face: Typeface,
    filtering: bool,
}

#[cfg(not(target_os = "android"))]
impl Render for Sample {
    type Action = ();
    fn event(&mut self, (): (), event: Event) -> bool {
        if matches!(event, Event::Press) {
            self.filtering = !self.filtering;
            true
        } else {
            false
        }
    }
    fn render(&mut self, s: &mut Scene<()>, view: Rect) -> Option<std::time::Duration> {
        s.quad(view, 0., 0x192331);
        s.hit(view, ());
        for (i, degrees) in [0., 12., -12.].into_iter().enumerate() {
            self.face.clone().slant(degrees).paint(
                s,
                Rect::new(16. + i as f32 * 152., 12., 144., 50.),
                32.,
                0xe9f2ff,
                "Italic",
            );
        }
        s.clip_rounded(Rect::new(16., 74., 448., 88.), [35., 8., 24., 0.], |s| {
            s.quad(view, 0., 0xe9f2ff);
            for i in 0..15 {
                s.quad(Rect::new(i as f32 * 34., 62., 19., 120.), 0., 0x309dad);
            }
        });
        s.scale_about((240., 217.), 0.72, |s| {
            s.opacity(0.82, |s| {
                s.quad(Rect::new(56., 170., 368., 94.), 22., 0x57e6bd);
                self.face.paint(
                    s,
                    Rect::new(100., 183., 300., 60.),
                    38.,
                    0x192331,
                    "Scale about",
                );
            })
        });
        for i in 0..40 {
            s.quad(Rect::new(12. * i as f32, 280., 6., 104.), 0., 0xffb94a);
        }
        for (i, d) in [1, 2, 4].into_iter().enumerate() {
            let box_rect = Rect::new(8. + 160. * i as f32, 288., 144., 88.);
            let glass = |s: &mut Scene<()>| {
                let sigma = if self.filtering { 5. } else { 0. };
                s.backdrop_blur(box_rect, Blur::new(sigma).downsample(d));
                s.veil(box_rect, 0., 0x2299dd, 0.2);
            };
            match d {
                1 => glass(s),
                2 => s.clip_rounded(box_rect, 18., glass),
                _ => s.opacity(0.82, |s| {
                    s.veil(box_rect.band(24., 18.), 0., 0x77dd44, 0.6);
                    s.clip_rounded(box_rect, 18., |s| {
                        s.quad(box_rect.at(21., 10., 11., 60.), 0., 0xff6633);
                        glass(s);
                    });
                }),
            }
        }
        let marker = if self.filtering { 0x57e6bd } else { 0xffb94a };
        s.quad(Rect::new(476., 396., 4., 4.), 0., marker);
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
        WindowOptions::new("Parity")
            .size(480., 400.)
            .min_size(None)
            .resizable(false)
            .decorations(false)
            .renderer(backend.map(Renderer::Exact).unwrap_or_default()),
        Sample {
            face: Typeface::new(ttf_noto_sans::REGULAR)?,
            filtering: true,
        },
    )
}
#[cfg(target_os = "android")]
fn main() {}
