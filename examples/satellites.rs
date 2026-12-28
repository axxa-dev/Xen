//! A palette that stands against the window and is carried to another place on its sides:
//! `cargo run --example satellites [metal|vulkan|gl|software]`.
//!
//! It is a satellite (D-0044): a window of its own size that moves with the application's. Taken by its strip it stays
//! where it is until it is let go, because the pointer is measured from it, and a second satellite shows where it
//! would stand. Nothing here is engine policy: which side is nearest, how it slides and what the preview looks like
//! are this file's.
//!
//! `bench/satellites.py` drives it on a real compositor. It reads one command to a line on standard input (`palette
//! SIDE OFFSET`, `palette off`, `size W H`, `close`) and says on standard output what happened: `window`, `press`,
//! `carry`, `stand`.
#[cfg(not(target_os = "android"))]
use std::{
    sync::mpsc::{Receiver, channel},
    time::Duration,
};
#[cfg(not(target_os = "android"))]
use xen::*;

/// The palette's own size, whatever the side it stands against.
#[cfg(not(target_os = "android"))]
const SIZE: (f32, f32) = (150., 90.);
#[cfg(not(target_os = "android"))]
const STRIP: f32 = 18.;
#[cfg(not(target_os = "android"))]
const RADIUS: f32 = 12.;

#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

/// A side of the window and how far along it the palette starts.
#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stand {
    side: Side,
    offset: f32,
}

#[cfg(not(target_os = "android"))]
impl Stand {
    /// Where that is around a window of this size, with the corners that stand free rounded.
    fn place(self, window: (f32, f32)) -> (Rect, [f32; 4]) {
        let (w, h) = SIZE;
        let along = |length: f32, own: f32| self.offset.clamp(0., (length - own).max(0.));
        let r = RADIUS;
        match self.side {
            Side::Top => (Rect::new(along(window.0, w), -h, w, h), [r, r, 0., 0.]),
            Side::Bottom => (
                Rect::new(along(window.0, w), window.1, w, h),
                [0., 0., r, r],
            ),
            Side::Left => (Rect::new(-w, along(window.1, h), w, h), [r, 0., 0., r]),
            Side::Right => (
                Rect::new(window.0, along(window.1, h), w, h),
                [0., r, r, 0.],
            ),
        }
    }

    /// The side nearest to `corner`, the corner the carried palette would have.
    fn nearest(window: (f32, f32), corner: (f32, f32)) -> Self {
        let (x, y) = corner;
        let middle = (x + SIZE.0 / 2., y + SIZE.1 / 2.);
        [
            (Side::Top, middle.1, x),
            (Side::Bottom, window.1 - middle.1, x),
            (Side::Left, middle.0, y),
            (Side::Right, window.0 - middle.0, y),
        ]
        .into_iter()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(side, _, offset)| Self { side, offset })
        .unwrap_or(self::Stand {
            side: Side::Right,
            offset: 0.,
        })
    }
}

#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Palette,
    Preview,
    Strip,
    Pick,
}

#[cfg(not(target_os = "android"))]
struct Demo {
    lines: Receiver<String>,
    commands: Vec<WindowCommand>,
    window: (f32, f32),
    stand: Option<Stand>,
    /// Where in the palette it was taken, and where it would stand if it were let go now.
    carried: Option<((f32, f32), Stand)>,
    presses: u32,
}

#[cfg(not(target_os = "android"))]
impl Demo {
    fn listen(&mut self) {
        for line in self.lines.try_iter() {
            let words: Vec<&str> = line.split_whitespace().collect();
            match words[..] {
                ["close"] => self.commands.push(WindowCommand::Close),
                ["palette", "off"] => self.stand = None,
                ["palette", side, offset] => {
                    let side = match side {
                        "top" => Side::Top,
                        "bottom" => Side::Bottom,
                        "left" => Side::Left,
                        _ => Side::Right,
                    };
                    let offset = offset.parse().unwrap_or_default();
                    self.stand = Some(Stand { side, offset });
                }
                ["size", width, height] => {
                    if let (Ok(width), Ok(height)) = (width.parse(), height.parse()) {
                        self.commands.push(WindowCommand::Size(width, height));
                    }
                }
                _ => println!("refused {line:?}"),
            }
        }
    }

    fn carry(&mut self, drag: Drag) -> bool {
        let Some(stand) = self.stand else {
            return false;
        };
        let (x, y) = drag.point;
        if drag.phase == DragPhase::Start {
            let (place, _) = stand.place(self.window);
            self.carried = Some(((x - place.x, y - place.y), stand));
            return true;
        }
        let Some((grab, over)) = &mut self.carried else {
            return false;
        };
        if drag.phase == DragPhase::Cancel {
            println!("carry cancelled");
            self.carried = None;
            return true;
        }
        *over = Stand::nearest(self.window, (x - grab.0, y - grab.1));
        if drag.phase == DragPhase::End {
            println!("stand {:?} {}", over.side, over.offset);
            self.stand = Some(*over);
            self.carried = None;
        } else {
            println!("carry {x},{y} {:?} {}", over.side, over.offset);
        }
        true
    }
}

#[cfg(not(target_os = "android"))]
impl Render for Demo {
    type Action = Action;
    fn renderer_changed(&mut self, status: RendererStatus) {
        eprintln!("renderer: {:?}", status.active);
    }
    fn mounted(&mut self, redraw: Redraw) {
        let (send, lines) = channel();
        self.lines = lines;
        std::thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
                redraw.request();
            }
        });
    }
    fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.listen();
        self.commands.pop()
    }
    fn window_changed(&mut self, state: &WindowState) -> bool {
        println!(
            "window size={}x{} satellites={} focused={}",
            state.size.0,
            state.size.1,
            u8::from(state.satellites),
            u8::from(state.focused)
        );
        false
    }
    fn event(&mut self, target: Action, event: Event) -> bool {
        match (target, event) {
            (Action::Strip, Event::Drag(drag)) => self.carry(drag),
            (Action::Pick, Event::Press) => {
                self.presses += 1;
                println!("press {}", self.presses);
                true
            }
            _ => false,
        }
    }
    fn render(&mut self, s: &mut Scene<Action>, r: Rect) -> Option<Duration> {
        self.listen();
        self.window = (r.w, r.h);
        let caption = Rect::new(r.x, r.y, r.w, 36.);
        s.quad(r, 0., 0x203040);
        s.quad(caption, 0., 0x4060a0);
        s.label(
            12.,
            10.,
            14.,
            true,
            0xffffff,
            "Drag the palette by its strip",
        );
        s.window_drag(caption);
        s.window_resize(8.);
        if let Some(stand) = self.stand {
            let (place, radii) = stand.place(self.window);
            s.satellite(Action::Palette, place, radii);
        }
        if let Some((_, over)) = self.carried {
            let (place, radii) = over.place(self.window);
            s.satellite(Action::Preview, place, radii);
        }
        None
    }
    fn render_satellite(&mut self, id: Action, s: &mut Scene<Action>, r: Rect) -> Option<Duration> {
        if id == Action::Preview {
            s.quad(r, 0., 0x5577ff);
            s.quad(r.inset(3., 3.), RADIUS - 3., 0x182440);
            return None;
        }
        let strip = Rect::new(r.x, r.y, r.w, STRIP);
        let button = Rect::new(r.x + 20., r.y + 34., r.w - 40., 36.);
        s.quad(r, 0., 0x884422);
        s.quad(
            Rect::new(r.x + r.w / 2. - 18., r.y + 7., 36., 4.),
            2.,
            0xddbbaa,
        );
        s.control_with_drag(strip, Action::Strip, DragOffer::Any);
        s.cursor(strip, Cursor::Grab);
        let hovered = s.feedback.hovered == Some(Action::Pick);
        s.quad(button, 6., if hovered { 0x66cc88 } else { 0x44aa66 });
        s.control(button, Action::Pick);
        s.cursor(button, Cursor::Pointer);
        s.label(button.x + 10., button.y + 9., 14., false, 0x102010, "Pick");
        None
    }
}

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    let mut options = WindowOptions::new("Satellites")
        .app_id("dev.xen.Satellites")
        .size(480., 320.)
        .min_size(Some((200., 120.)))
        .decorations(false);
    for backend in std::env::args().skip(1) {
        options = options.renderer(Renderer::Exact(Backend::from_name(&backend)?));
    }
    run_with_options(
        options,
        Demo {
            lines: channel().1,
            commands: Vec::new(),
            window: (480., 320.),
            stand: Some(Stand {
                side: Side::Right,
                offset: 110.,
            }),
            carried: None,
            presses: 0,
        },
    )
}

#[cfg(target_os = "android")]
fn main() {}
