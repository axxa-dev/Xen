//! A sheet that takes every button: the middle one pans it, a double primary press puts it back, and each step is
//! printed. `cargo run --example buttons -- software`
use std::time::Duration;
use xen::{
    Backend, ButtonPhase, Event, PointerButton, Rect, Render, Renderer, Scene, WindowOptions,
    run_with_options,
};

const SHEET: u8 = 0;

#[derive(Default)]
struct Sheet {
    offset: (f32, f32),
    grabbed: Option<(f32, f32)>,
}

impl Render for Sheet {
    type Action = u8;

    fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
        s.quad(bounds, 0., 0x11161c);
        s.on_buttons(bounds, SHEET);
        for (row, name) in [
            "Middle: pan",
            "Primary twice: put back",
            "Any other: printed",
        ]
        .into_iter()
        .enumerate()
        {
            let (x, y) = (40. + self.offset.0, 40. + self.offset.1 + row as f32 * 28.);
            s.label(x, y, 16., row == 0, 0xe3f4f4, name);
        }
        None
    }

    fn event(&mut self, _: u8, event: Event) -> bool {
        let Event::Button(input) = event else {
            return false;
        };
        println!(
            "{:?} {:?} {:?} x{}",
            input.button, input.phase, input.point, input.count
        );
        match (input.button, input.phase) {
            (PointerButton::Middle, ButtonPhase::Down) => self.grabbed = Some(input.point),
            (_, ButtonPhase::Move) => {
                if let Some(from) = self.grabbed {
                    self.offset.0 += input.point.0 - from.0;
                    self.offset.1 += input.point.1 - from.1;
                    self.grabbed = Some(input.point);
                }
            }
            (PointerButton::Primary, ButtonPhase::Down) if input.count == 2 => {
                self.offset = (0., 0.)
            }
            (PointerButton::Middle, _) => self.grabbed = None,
            _ => {}
        }
        true
    }
}

fn main() -> Result<(), String> {
    let mut options = WindowOptions::new("Buttons").app_id("dev.xen.Buttons");
    for backend in std::env::args().skip(1) {
        options = options.renderer(Renderer::Exact(Backend::from_name(&backend)?));
    }
    run_with_options(options, Sheet::default())
}
