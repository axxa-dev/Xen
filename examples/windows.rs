//! Several windows of one application, named from its state:
//! `cargo run --example windows [metal|vulkan|gl|software] [frameless]`.
//!
//! A free window (D-0050) is a value of the application: it is open while [`Render::windows`] names it, and closes when
//! it does not. Here each is a page with a field of its own, and the count of presses is one for all of them. The run
//! ends with its last window, whichever that is.
//!
//! `bench/windows.py` drives it on real compositors. It reads one command to a line on standard input. `show N` and
//! `ready N` name window N, seen or only made ready; `drop N` stops naming it; `keep N on|off` has it refuse to be
//! closed; `N COMMAND` is for one window, the first being 0: `title TEXT`, `size W H`, `focus`, `minimize`,
//! `maximize on|off`, `fullscreen on|off`, `spin on|off`, `close`. A report on standard output begins with the window it
//! is about: `state`, `press`, `text`, `key`, `asked`, `first`, the milliseconds from the command that named it to its
//! first presented frame, and `pace`, how many frames a window that spins drew in the last second.
#[cfg(not(target_os = "android"))]
use std::{
    collections::VecDeque,
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};
#[cfg(not(target_os = "android"))]
use xen::*;

/// The colour of the window with this number: a picture of the screen tells them apart.
#[cfg(not(target_os = "android"))]
const COLOURS: [u32; 6] = [0x203040, 0x703020, 0x207030, 0x602070, 0x707020, 0x207070];
#[cfg(not(target_os = "android"))]
const STRIP: f32 = 40.;

#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    /// A free window, by its number.
    Window(u32),
    Another,
    Close,
    Page,
}

/// What a window shows, and what waits to be asked of it.
#[cfg(not(target_os = "android"))]
struct Page {
    /// Its number; 0 is the window of the run.
    number: u32,
    seen: bool,
    keep: bool,
    /// When it was named, until its first frame is presented.
    named: Option<Instant>,
    drawn: bool,
    field: Editor,
    title: Option<String>,
    commands: VecDeque<WindowCommand>,
    /// While it always has something new to show: since when, how many frames that is, and how far it turned.
    spins: Option<(Instant, u32, f32)>,
}

#[cfg(not(target_os = "android"))]
impl Page {
    fn new(number: u32, seen: bool) -> Self {
        Self {
            number,
            seen,
            keep: false,
            named: Some(Instant::now()),
            drawn: false,
            field: Editor::new(InputKind::Text, ""),
            title: None,
            commands: VecDeque::new(),
            spins: None,
        }
    }
}

#[cfg(not(target_os = "android"))]
struct Demo {
    lines: Receiver<String>,
    pages: Vec<Page>,
    /// The number of the window at hand.
    at: u32,
    presses: u32,
    frameless: bool,
}

#[cfg(not(target_os = "android"))]
fn described(number: u32, frameless: bool) -> WindowOptions {
    let options = WindowOptions::new(format!("Window {number}"))
        .app_id("dev.xen.Windows")
        .size(360., 240.)
        .min_size(Some((200., 120.)));
    if frameless {
        options.decorations(false)
    } else {
        options
    }
}

#[cfg(not(target_os = "android"))]
impl Demo {
    fn page(&mut self, number: u32) -> Option<&mut Page> {
        self.pages.iter_mut().find(|page| page.number == number)
    }

    /// The page at hand. The host says nothing of a window that is no longer named.
    fn here(&mut self) -> &mut Page {
        let at = self.at;
        self.page(at).expect("the window at hand is open")
    }

    fn name(&mut self, number: u32, seen: bool) {
        match self.page(number) {
            Some(page) => {
                page.seen = seen;
                page.named = Some(Instant::now());
            }
            None => self.pages.push(Page::new(number, seen)),
        }
    }

    /// The number of a window that is not open.
    fn unused(&self) -> u32 {
        (1..)
            .find(|number| self.pages.iter().all(|page| page.number != *number))
            .expect("some number is free")
    }

    /// Does what standard input said since the last turn.
    fn listen(&mut self) {
        while let Ok(line) = self.lines.try_recv() {
            if self.told(&line).is_none() {
                println!("refused {line:?}");
            }
        }
    }

    fn told(&mut self, line: &str) -> Option<()> {
        let (word, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        let number = rest.split(' ').next().and_then(|text| text.parse().ok());
        match word {
            "show" => self.name(number.filter(|number| *number > 0)?, true),
            "ready" => self.name(number.filter(|number| *number > 0)?, false),
            "drop" => {
                let number = number.filter(|number| *number > 0)?;
                self.pages.retain(|page| page.number != number);
            }
            "keep" => self.page(number?)?.keep = rest.ends_with(" on"),
            window => {
                let page = self.page(window.parse().ok()?)?;
                let (word, rest) = rest.split_once(' ').unwrap_or((rest, ""));
                let on = rest == "on";
                page.commands.push_back(match word {
                    "title" => {
                        page.title = Some(rest.to_owned());
                        return Some(());
                    }
                    "size" => {
                        let (width, height) = rest.split_once(' ')?;
                        WindowCommand::Size(width.parse().ok()?, height.parse().ok()?)
                    }
                    "spin" => {
                        page.spins = on.then(|| (Instant::now(), 0, 0.));
                        return Some(());
                    }
                    "focus" => WindowCommand::Focus,
                    "minimize" => WindowCommand::Minimize,
                    "maximize" => WindowCommand::Maximize(on),
                    "fullscreen" => WindowCommand::Fullscreen(on),
                    "close" => WindowCommand::Close,
                    _ => return None,
                });
            }
        }
        Some(())
    }
}

#[cfg(not(target_os = "android"))]
impl Render for Demo {
    type Action = Action;
    fn renderer_changed(&mut self, status: RendererStatus) {
        println!(
            "renderer {:?} software={}",
            status.active, status.software_adapter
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
    fn windows(&self, windows: &mut Windows<Action>) {
        for page in self.pages.iter().filter(|page| page.number > 0) {
            let (id, options) = (Action::Window(page.number), || {
                described(page.number, self.frameless)
            });
            if page.seen {
                windows.show(id, options);
            } else {
                windows.ready(id, options);
            }
        }
    }
    fn in_window(&mut self, window: Option<Action>) {
        self.at = match window {
            Some(Action::Window(number)) => number,
            _ => 0,
        };
    }
    fn close_asked(&mut self) -> bool {
        let page = self.here();
        println!("{} asked", page.number);
        if page.keep {
            return false;
        }
        let at = self.at;
        self.pages.retain(|page| page.number != at);
        true
    }
    fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.listen();
        // What was just read may have ended the window at hand.
        let at = self.at;
        self.page(at)?.commands.pop_front()
    }
    fn take_window_title(&mut self) -> Option<String> {
        let at = self.at;
        self.page(at)?.title.take()
    }
    fn window_changed(&mut self, state: &WindowState) -> bool {
        let flag = |on: bool| u8::from(on);
        println!(
            "{} state size={}x{} focused={} visible={} minimized={} maximized={} fullscreen={} windows={}",
            self.at,
            state.size.0,
            state.size.1,
            flag(state.focused),
            flag(state.visible),
            flag(state.minimized),
            flag(state.maximized),
            flag(state.fullscreen),
            flag(state.windows),
        );
        false
    }
    fn editor(&mut self) -> Option<(Action, &mut Editor)> {
        Some((Action::Page, &mut self.here().field))
    }
    fn key(&mut self, stroke: &Keystroke) -> bool {
        println!("{} key {stroke:?}", self.at);
        false
    }
    fn event(&mut self, on: Action, event: Event) -> bool {
        match (on, event) {
            (Action::Another, Event::Press) => {
                let number = self.unused();
                self.name(number, true);
            }
            (Action::Close, Event::Press) => {
                self.here().commands.push_back(WindowCommand::Close);
            }
            (Action::Page, Event::Press) => {
                self.presses += 1;
                println!("{} press {}", self.at, self.presses);
            }
            (Action::Page, Event::Input(_)) => {
                let page = self.here();
                println!("{} text {:?}", page.number, page.field.text());
            }
            _ => return false,
        }
        true
    }
    fn render(&mut self, s: &mut Scene<Action>, r: Rect) -> Option<Duration> {
        let (at, presses) = (self.at, self.presses);
        s.quad(r, 0., COLOURS[at as usize % COLOURS.len()]);
        let page = self.here();
        page.drawn = true;
        s.quad(Rect::new(r.x, r.y, r.w, STRIP), 0., 0x4060a0);
        s.hit(Rect::new(r.x, r.y + STRIP, r.w, r.h - STRIP), Action::Page);
        let label = |s: &mut Scene<Action>, x, y, text: &str| {
            s.label(x, y, 15., false, 0xffffff, text);
        };
        label(s, 12., 11., &format!("Window {at}"));
        label(s, 12., STRIP + 60., page.field.text());
        page.field.set_caret(Rect::new(12., STRIP + 60., 2., 20.));
        label(s, 12., STRIP + 90., &format!("{presses} presses in all"));
        s.window_drag(Rect::new(r.x, r.y, r.w, STRIP));
        s.window_resize(8.);
        for (x, text, action) in [
            (12., "Another", Action::Another),
            (112., "Close", Action::Close),
        ] {
            let button = Rect::new(x, STRIP + 12., 90., 30.);
            s.quad(button, 6., 0x404858);
            label(s, x + 12., STRIP + 18., text);
            s.hit(button, action);
        }
        let (since, frames, turn) = self.here().spins.as_mut()?;
        *frames += 1;
        *turn = (*turn + 3.) % r.w.max(1.);
        s.quad(Rect::new(*turn, r.h - 6., 24., 6.), 0., 0xffffff);
        if since.elapsed() >= Duration::from_secs(1) {
            println!("{at} pace {frames}");
            (*since, *frames) = (Instant::now(), 0);
        }
        Some(Duration::from_millis(16))
    }
    fn frame_finished(&mut self) {
        let page = self.here();
        if page.drawn
            && page.seen
            && let Some(named) = page.named.take()
        {
            let took = named.elapsed().as_secs_f64() * 1000.;
            println!("{} first {took:.2}", page.number);
        }
    }
}

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    let mut frameless = false;
    let mut renderer = None;
    for word in std::env::args().skip(1) {
        match word.as_str() {
            "frameless" => frameless = true,
            backend => renderer = Some(Renderer::Exact(Backend::from_name(backend)?)),
        }
    }
    let mut first = described(0, frameless);
    if let Some(renderer) = renderer {
        first = first.renderer(renderer);
    }
    run_with_options(
        first,
        Demo {
            lines: channel().1,
            pages: vec![Page::new(0, true)],
            at: 0,
            presses: 0,
            frameless,
        },
    )
}

#[cfg(target_os = "android")]
fn main() {}
