//! A field for a text, one for a password, and a row that takes what is typed as a terminal does, and can be asked for a
//! password: what an input method writes in under `bench/compose.py`.
//!
//! `cargo run --example fields -- software`. A press on a row writes there from then on, and one on the last has the
//! terminal ask for a password, or no more. Each change is printed: the row, all of its text and what of that is still
//! composed, a tab apart.
use std::time::Duration;
use xen::{
    Backend, Editor, Event, Input, InputKind, Rect, Render, Renderer, Scene, WindowOptions,
    run_with_options,
};

const ROWS: [&str; 4] = ["text", "password", "terminal", "asks"];
const TERMINAL: usize = 2;
const ASKS: usize = 3;
const INK: u32 = 0xe3f4f4;

struct Fields {
    editors: [Editor; 3],
    /// The row that is written in.
    at: Option<usize>,
    /// What the terminal was given.
    line: String,
}

impl Render for Fields {
    type Action = usize;

    fn render(&mut self, s: &mut Scene<usize>, bounds: Rect) -> Option<Duration> {
        s.quad(bounds, 0., 0x11161c);
        for (row, name) in ROWS.into_iter().enumerate() {
            let place = Rect::new(10., 10. + row as f32 * 40., bounds.w - 20., 30.);
            let field = Rect::new(place.x + 90., place.y, place.w - 90., place.h);
            let fill = if self.at == Some(row) {
                0x2c4a60
            } else {
                0x1e2830
            };
            s.quad(place, 4., fill);
            s.label(place.x + 8., place.y + 7., 14., false, INK, name);
            match row {
                TERMINAL => {
                    let editor = &mut self.editors[row];
                    let line = format!("{}{}", self.line, editor.text());
                    s.label(field.x, field.y + 7., 14., false, INK, &line);
                    let after = xen::Label::new(&line, 14., INK).measure_in(s).width;
                    editor.set_caret(Rect::new(field.x + after, field.y + 7., 2., 16.));
                }
                ASKS => {
                    let asks = if self.editors[TERMINAL].secret {
                        "for a password"
                    } else {
                        "for nothing"
                    };
                    s.label(field.x, field.y + 7., 14., false, INK, asks);
                }
                _ => self.editors[row].paint(s, field, 14., INK, fill, 0x4f7f9f),
            }
            s.control(place, row);
        }
        None
    }

    fn event(&mut self, row: usize, event: Event) -> bool {
        match event {
            Event::Press if row == ASKS => {
                let terminal = &mut self.editors[TERMINAL];
                terminal.secret = !terminal.secret;
            }
            Event::Press => self.at = Some(row),
            Event::Input(Input::Type) => {
                let editor = &mut self.editors[row];
                let composed = editor
                    .composing()
                    .map(|range| editor.text()[range].to_owned());
                let mut text = editor.text().to_owned();
                if row == TERMINAL {
                    if composed.is_none() {
                        self.line += &editor.drain();
                        text.clear();
                    }
                    text.insert_str(0, &self.line);
                }
                println!("{}\t{text}\t{}", ROWS[row], composed.unwrap_or_default());
            }
            _ => return false,
        }
        true
    }

    fn editor(&mut self) -> Option<(usize, &mut Editor)> {
        let row = self.at?;
        Some((row, &mut self.editors[row]))
    }
}

fn main() -> Result<(), String> {
    let mut options = WindowOptions::new("Fields").size(360., 170.);
    if let Some(backend) = std::env::args().nth(1) {
        options = options.renderer(Renderer::Exact(Backend::from_name(&backend)?));
    }
    let kinds = [InputKind::Text, InputKind::Password, InputKind::Direct];
    run_with_options(
        options,
        Fields {
            editors: kinds.map(|kind| Editor::new(kind, "")),
            at: None,
            line: String::new(),
        },
    )
}
