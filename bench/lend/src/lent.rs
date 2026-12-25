//! Something like a terminal: coloured runs in rows, buttons, a region that turns with the wheel, a selection by dragging.
use crate::wire::Input;
use xen::{DragPhase, Event, Headless, Pointer, Rect, Render, Scene, Scroll};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Body,
    Button(u8),
}
pub struct Term {
    rows: Vec<Vec<(u32, String)>>,
    off: f32,
    presses: [u32; 5],
    chosen: Option<((f32, f32), (f32, f32))>,
    pub log: Vec<String>,
    n: u32,
}
const INKS: [u32; 7] = [
    0xf2f2f0, 0x7aa2f7, 0x9ece6a, 0xe0af68, 0xf7768e, 0xbb9af7, 0x7dcfff,
];
impl Term {
    pub fn new() -> Self {
        let mut term = Self {
            rows: Vec::new(),
            off: 0.,
            presses: [0; 5],
            chosen: None,
            log: Vec::new(),
            n: 1,
        };
        (0..90).for_each(|_| term.line());
        term
    }
    /// A line of an invented listing: about eight runs and two hundred letters.
    fn line(&mut self) {
        let mut runs = Vec::new();
        for at in 0..8u32 {
            self.n = self.n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let word: String = (0..25)
                .map(|i| char::from(b'a' + ((self.n >> (i % 24)) % 26) as u8))
                .collect();
            runs.push((INKS[((self.n >> 7) + at) as usize % INKS.len()], word));
        }
        self.rows.push(runs);
        if self.rows.len() > 400 {
            self.rows.remove(0);
        }
    }
}
impl Render for Term {
    type Action = Act;
    fn event(&mut self, target: Act, event: Event) -> bool {
        self.log.push(format!("{target:?} {event:?}"));
        match (target, event) {
            (Act::Button(at), Event::Press) => {
                self.presses[at as usize] += 1;
                true
            }
            (Act::Body, Event::Scroll(by)) => {
                self.off = match by {
                    Scroll::Lines(n) => self.off + n * 16.,
                    Scroll::Pixels(n) => self.off + n,
                    _ => self.off,
                }
                .clamp(0., 2_000.);
                true
            }
            (Act::Body, Event::Drag(drag)) => {
                let start = if drag.phase == DragPhase::Start {
                    drag.point
                } else {
                    self.chosen.map_or(drag.point, |(a, _)| a)
                };
                self.chosen = Some((start, drag.point));
                true
            }
            (Act::Body, Event::Press) => {
                self.chosen = None;
                true
            }
            _ => false,
        }
    }
    fn render(&mut self, s: &mut Scene<Act>, bounds: Rect) -> Option<std::time::Duration> {
        s.quad(bounds, 0., 0x0b0b0c);
        let body = Rect::new(0., 32., bounds.w, bounds.h - 32.);
        s.hit(body, Act::Body);
        s.on_scroll(body, Act::Body);
        let feedback = |a| s.feedback.hovered == Some(a);
        let hovered: Vec<bool> = (0..5).map(|at| feedback(Act::Button(at))).collect();
        for at in 0..5u8 {
            let button = Rect::new(8. + f32::from(at) * 100., 4., 92., 24.);
            s.quad(
                button,
                6.,
                if hovered[at as usize] {
                    0x3a3a40
                } else {
                    0x222226
                },
            );
            s.label(
                button.x + 8.,
                8.,
                12.,
                true,
                0xf2f2f0,
                &format!("Tab {at}: {}", self.presses[at as usize]),
            );
            s.hit(button, Act::Button(at));
        }
        let (rows, off, chosen) = (&self.rows, self.off, self.chosen);
        s.clip(body, |s| {
            if let Some((a, b)) = chosen {
                let (x, y) = (a.0.min(b.0), a.1.min(b.1));
                s.opacity(0.4, |s| {
                    s.quad(
                        Rect::new(x, y, (a.0 - b.0).abs() + 1., (a.1 - b.1).abs() + 1.),
                        3.,
                        0x7a4dff,
                    )
                });
            }
            let first = (off / 16.) as usize;
            for (at, row) in rows
                .iter()
                .enumerate()
                .skip(rows.len().saturating_sub(60 + first).min(rows.len()))
                .take(((body.h / 16.) as usize + 1).min(61))
            {
                let y =
                    32. + (at - rows.len().saturating_sub(60 + first).min(rows.len())) as f32 * 16.;
                let mut x = 6.;
                for (ink, word) in row {
                    s.label(x, y, 12., false, *ink, word);
                    x += word.len() as f32 * 7.;
                }
            }
        });
        None
    }
}
/// Do to it what the person did.
pub fn act(host: &mut Headless<Term>, input: &Input) {
    let mouse = Pointer::Mouse;
    match input {
        Input::Press(x, y) => host.press(mouse, *x, *y),
        Input::Move(x, y) => host.move_to(mouse, *x, *y),
        Input::Release(x, y) => host.release(mouse, *x, *y),
        Input::Leave(x, y) => host.leave(mouse, *x, *y),
        Input::Wheel(x, y, by) => host.wheel(*x, *y, Scroll::Lines(*by)),
        Input::Secondary(x, y) => {
            host.secondary_click(*x, *y);
        }
        Input::Text(text) => {
            let term = host.app_mut();
            if let Some(row) = term.rows.last_mut() {
                row[7].1.push_str(text);
                if row[7].1.len() > 60 {
                    row[7].1.truncate(10);
                }
            }
        }
        Input::Flood(n) => (0..*n).for_each(|_| host.app_mut().line()),
        Input::Size(w, h, _) => host.resize(*w, *h),
    }
}
