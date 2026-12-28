//! A window that does what standard input tells it and says on standard output what the host tells it:
//! `cargo run --example window [metal|vulkan|gl|software] [frameless] [transparent] [popup] [maximized] [top] [fixed]
//! [fit] [WIDTHxHEIGHT] [@X,Y]`: the last three have it fit its screen, name its first size and its place.
//! `bench/window.py` drives it against a real window manager, and it serves to try one operation by hand.
//!
//! One command to a line: `minimize`, `maximize on|off`, `toggle`, `fullscreen on|off`, `visible on|off`,
//! `focus`, `attention`, `size W H`, `position X Y`, `level top|normal`, `title TEXT`, `close`. The strip at the
//! top moves the window and its edges resize it. A report is one line that begins with what it is about:
//! `window`, `key`, `text`, `press`, `files`.
#[cfg(not(target_os = "android"))]
use std::sync::mpsc::{Receiver, channel};
#[cfg(not(target_os = "android"))]
use xen::*;

/// What a line of standard input asks for.
#[cfg(not(target_os = "android"))]
#[derive(Debug, PartialEq)]
enum Told {
    Window(WindowCommand),
    Title(String),
}

/// Two numbers with this between them.
#[cfg(not(target_os = "android"))]
fn pair<T: std::str::FromStr>(text: &str, between: char) -> Option<(T, T)> {
    let (first, second) = text.split_once(between)?;
    Some((first.parse().ok()?, second.parse().ok()?))
}

#[cfg(not(target_os = "android"))]
fn told(line: &str) -> Option<Told> {
    let (word, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
    let on = || match rest {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    };
    Some(Told::Window(match word {
        "minimize" => WindowCommand::Minimize,
        "toggle" => WindowCommand::ToggleMaximize,
        "close" => WindowCommand::Close,
        "focus" => WindowCommand::Focus,
        "attention" => WindowCommand::Attention,
        "maximize" => WindowCommand::Maximize(on()?),
        "fullscreen" => WindowCommand::Fullscreen(on()?),
        "visible" => WindowCommand::Visible(on()?),
        "size" => {
            let (width, height) = pair(rest, ' ')?;
            WindowCommand::Size(width, height)
        }
        "position" => {
            let (x, y) = pair(rest, ' ')?;
            WindowCommand::Position(x, y)
        }
        "level" => WindowCommand::Level(match rest {
            "top" => WindowLevel::AlwaysOnTop,
            "normal" => WindowLevel::Normal,
            _ => return None,
        }),
        "title" => return Some(Told::Title(rest.to_owned())),
        _ => return None,
    }))
}

#[cfg(not(target_os = "android"))]
struct Probe {
    lines: Receiver<String>,
    commands: std::collections::VecDeque<WindowCommand>,
    title: Option<String>,
    field: Editor,
    over: bool,
}

#[cfg(not(target_os = "android"))]
impl Probe {
    /// Takes what standard input said since the last turn.
    fn listen(&mut self) {
        for line in self.lines.try_iter() {
            match told(&line) {
                Some(Told::Window(command)) => self.commands.push_back(command),
                Some(Told::Title(title)) => self.title = Some(title),
                None => println!("refused {line:?}"),
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
impl Render for Probe {
    type Action = ();
    fn renderer_changed(&mut self, status: RendererStatus) {
        eprintln!(
            "renderer: {:?}; software adapter: {}; prior attempts: {:?}",
            status.active, status.software_adapter, status.failures
        );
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
        self.commands.pop_front()
    }
    fn take_window_title(&mut self) -> Option<String> {
        self.title.take()
    }
    fn window_changed(&mut self, state: &WindowState) -> bool {
        let flag = |on: bool| u8::from(on);
        let names = |buttons: &mut dyn Iterator<Item = WindowButton>| {
            let names: Vec<_> = buttons.map(|one| format!("{one:?}")).collect();
            names.join(",")
        };
        println!(
            "window size={}x{} position={} scale={} maximized={} minimized={} fullscreen={} focused={} visible={} \
             dark={} buttons={}:{}",
            state.size.0,
            state.size.1,
            state
                .position
                .map_or_else(|| "none".to_owned(), |(x, y)| format!("{x},{y}")),
            state.scale,
            flag(state.maximized),
            flag(state.minimized),
            flag(state.fullscreen),
            flag(state.focused),
            flag(state.visible),
            state
                .dark
                .map_or("none", |dark| if dark { "yes" } else { "no" }),
            names(&mut state.buttons.leading()),
            names(&mut state.buttons.trailing()),
        );
        false
    }
    fn editor(&mut self) -> Option<((), &mut Editor)> {
        Some(((), &mut self.field))
    }
    fn key(&mut self, stroke: &Keystroke) -> bool {
        println!("key down {stroke:?}");
        false
    }
    fn key_up(&mut self, stroke: &Keystroke) -> bool {
        println!("key up {stroke:?}");
        false
    }
    fn event(&mut self, _: (), event: Event) -> bool {
        match event {
            Event::Press => println!("press"),
            Event::Input(_) => println!("text {:?}", self.field.text()),
            _ => return false,
        }
        true
    }
    fn files_hovered(&mut self, hover: Option<FileHover>) -> bool {
        let over = hover.is_some();
        if std::mem::replace(&mut self.over, over) != over {
            println!("files {}", if over { "over" } else { "gone" });
        }
        over
    }
    fn files_dropped(&mut self, paths: &[std::path::PathBuf], point: (f32, f32)) -> bool {
        self.over = false;
        println!("files dropped {paths:?} at {},{}", point.0, point.1);
        true
    }
    fn render(&mut self, s: &mut Scene<()>, r: Rect) -> Option<std::time::Duration> {
        self.listen();
        let strip = Rect::new(r.x, r.y, r.w, 40.);
        s.quad(r, 0., if self.over { 0x206040 } else { 0x203040 });
        s.quad(strip, 0., 0x4060a0);
        s.hit(Rect::new(r.x, r.y + 40., r.w, r.h - 40.), ());
        s.label(12., 60., 18., false, 0xffffff, self.field.text());
        // An input method shows its candidates beside the caret, and is asked for only by a field that has one.
        self.field.set_caret(Rect::new(12., 60., 2., 22.));
        s.window_drag(strip);
        s.window_resize(8.);
        None
    }
}

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    let mut options = WindowOptions::new("Window")
        .software_first(std::env::var("XEN_SOFTWARE_FIRST").as_deref() != Ok("0"))
        .size(480., 320.)
        .min_size(Some((200., 120.)));
    for word in std::env::args().skip(1) {
        options = match word.as_str() {
            "frameless" => options.decorations(false),
            "transparent" => options.transparent(true),
            "popup" => options.kind(WindowKind::Popup).position(40, 40),
            "maximized" => options.maximized(true),
            "top" => options.level(WindowLevel::AlwaysOnTop),
            "fixed" => options.resizable(false),
            "fit" => options.fit_screen(true).place(|monitor| {
                match monitor.work_area {
                    Some(((x, y), (width, height))) => println!("work {x} {y} {width} {height}"),
                    None => println!("work unknown"),
                }
                None
            }),
            word => {
                if let Some((width, height)) = pair(word, 'x') {
                    options.size(width, height)
                } else if let Some((x, y)) = word.strip_prefix('@').and_then(|at| pair(at, ',')) {
                    options.position(x, y)
                } else {
                    options.renderer(Renderer::Exact(Backend::from_name(word)?))
                }
            }
        };
    }
    run_with_options(
        options,
        Probe {
            lines: channel().1,
            commands: Default::default(),
            title: None,
            field: Editor::new(InputKind::Text, ""),
            over: false,
        },
    )
}

#[cfg(target_os = "android")]
fn main() {}
