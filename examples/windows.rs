//! Several windows of one application, named from its state, wherever they stand:
//! `cargo run --example windows [metal|vulkan|gl|software] [prefer] [frameless] [transparent]`.
//!
//! A window (D-0050) is a value of the application: it is open while [`Render::windows`] names it, and closes when it
//! does not. Here each is a page with a field of its own, and the count of presses is one for all of them. The run
//! opens none by itself (D-0058) and ends with the last that stands alone, whichever that is.
//!
//! Where a window stands is said as it is named (D-0056): alone, attached to another, or inside another as a part of
//! what that one shows. A window that belongs to another is pulled by its strip: along the sides of its parent, and let
//! go it is put in order there, goes into the parent if most of it lies over that one, or stands alone if it is far from
//! it. All of this is this file's to say, and nothing of the engine's.
//!
//! A window is shown in further places too (D-0057), inside others and as a clone: a window that shows nothing but
//! another one. It is the same window there, pressed and typed in from any of them.
//!
//! After `carry on` a window is taken by its strip and carried instead (D-0051), wherever it stands: it comes out under
//! the pointer. Near a side of another window's page it stands against that side, and further in, inside; it does so
//! while it is held there already, and stays if it is let go. Anywhere else it stays where it is let go, and Escape puts
//! it back. The first window is moved by the system. After `give TEXT` that window is also this text to other programs
//! (D-0055), and after `give` alone nothing again.
//!
//! With `transparent` every window is opened so that it can be seen through where a frame names an outline. The renderer
//! that is named is the only one, unless `prefer` says that the engine may go on with another where that one fails.
//!
//! Files of another program can be let go on the page of a window and on its satellite, which show that they take them.
//! Each file that is opened with the application from elsewhere (D-0065, macOS) gets a window with its name. One that is
//! started for files opens no other.
//!
//! `bench/windows.py`, `bench/together.py`, `bench/mirrors.py`, `bench/follow.py` and `bench/files.py` drive it on real
//! compositors. It reads one command to a line on standard input. `show N` and `ready N` name window N, seen or only
//! made ready; `drop N` stops naming it; `clone N` opens another window that shows it; `keep N on|off` has it refuse to
//! be closed; `stay on|off` has the run go on without a window; `renderer NAME` has another one draw them all;
//! `N COMMAND` is for one window, the first being 0:
//! `alone`, `on P X Y W H` and `in P X Y W H` have it stand by itself, against window P, or in it, `also P X Y W H` has
//! it shown in window P besides, `only` nowhere else again, `label X Y W H` has a satellite (D-0044) stand against it
//! and `label off` none, `title TEXT`, `size W H`, `focus`, `minimize`, `maximize on|off`, `fullscreen on|off`, `spin
//! on|off`, `round on|off`, whether its frames name an outline, `close`. A report on standard output begins with the
//! window it is about: `state`, `press`, `text`, `key`, `asked`, `stands`, where a person put it, `carried`, `over P`,
//! `gone P` and `ended HOW` while it is carried, `first`, the milliseconds from the command that named it to its first
//! presented frame, and `pace`, how many frames a window that spins drew in the last second. `files ON X,Y` says over
//! what of it files are held, the `Page`, the `Label` or `Nothing` that takes them, `files gone` that they left, and
//! `dropped ON X,Y PATHS` that they were let go there. `opened PATHS` is about no window.
#[cfg(not(target_os = "android"))]
use std::{
    cell::Cell,
    collections::VecDeque,
    path::PathBuf,
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};
#[cfg(not(target_os = "android"))]
use xen::*;

/// The colour of the window with this number: a picture of the screen tells them apart.
#[cfg(not(target_os = "android"))]
const COLOURS: [u32; 6] = [0x203040, 0x703020, 0x207030, 0x602070, 0x707020, 0x207070];
/// The one of a satellite, and the one that shows where files would be taken.
#[cfg(not(target_os = "android"))]
const LABEL: u32 = 0x806080;
#[cfg(not(target_os = "android"))]
const TAKES: u32 = 0xc0c040;
#[cfg(not(target_os = "android"))]
const STRIP: f32 = 40.;
/// How far from its parent a window comes loose, and how near two ends meet.
#[cfg(not(target_os = "android"))]
const LOOSE: f32 = 60.;
#[cfg(not(target_os = "android"))]
const NEAR: f32 = 16.;
/// The corners of a window whose frames name an outline.
#[cfg(not(target_os = "android"))]
const ROUND: f32 = 24.;
/// How near to a side of a page a window that is carried is put against that side.
#[cfg(not(target_os = "android"))]
const SIDE: f32 = 50.;

#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    /// A window, by its number.
    Window(u32),
    Another,
    Clone,
    Close,
    Page,
    Label,
    /// The strip a window is taken by, and the page something can be put on.
    Strip,
    Dock,
}

/// Where a window stands: by itself, or at these bounds in the units of the window with that number.
#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stand {
    Alone,
    On(u32, Rect),
    In(u32, Rect),
}

/// What a window shows, and what waits to be asked of it.
#[cfg(not(target_os = "android"))]
struct Page {
    number: u32,
    seen: bool,
    stand: Stand,
    /// Where it stood before a person pulled it.
    from: Stand,
    /// Where it is shown besides, each time in a window at these bounds.
    also: Vec<(u32, Rect)>,
    /// The window it shows in the place of anything else.
    shows: Option<u32>,
    /// Where a satellite stands against it.
    label: Option<Rect>,
    /// What of it takes the files that are held over it.
    files: Option<Action>,
    size: (f32, f32),
    round: bool,
    /// The desktop put it against something: no corner is round there.
    tiled: bool,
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
            stand: Stand::Alone,
            from: Stand::Alone,
            also: Vec::new(),
            shows: None,
            label: None,
            files: None,
            size: (360., 240.),
            round: false,
            tiled: false,
            keep: false,
            named: Some(Instant::now()),
            drawn: false,
            field: Editor::new(InputKind::Text, ""),
            title: None,
            commands: VecDeque::new(),
            spins: None,
        }
    }

    /// What takes files at a point of it: its satellite, which can lie over it, or what is under its strip.
    fn takes(&self, (x, y): (f32, f32)) -> Option<Action> {
        let page = Rect::new(0., STRIP, self.size.0, self.size.1 - STRIP);
        [(self.label, Action::Label), (Some(page), Action::Page)]
            .into_iter()
            .find(|(area, _)| area.is_some_and(|area| area.contains(x, y)))
            .map(|(_, on)| on)
    }

    /// The same in words, and the point.
    fn there(&self, point: (f32, f32)) -> String {
        let on = self.takes(point).map(|on| format!("{on:?}"));
        let on = on.unwrap_or_else(|| "Nothing".to_owned());
        format!("{on} {},{}", point.0, point.1)
    }
}

#[cfg(not(target_os = "android"))]
struct Demo {
    lines: Receiver<String>,
    pages: Vec<Page>,
    /// Whether the host asked for them.
    asked: Cell<bool>,
    /// Whether the run goes on without a window.
    stays: bool,
    /// The number of the window at hand.
    at: u32,
    presses: u32,
    frameless: bool,
    transparent: bool,
    /// Whether a window is carried by its strip, and the one that is.
    carries: bool,
    carried: Option<Carried>,
    /// The text that one is to other programs, if it is any.
    gives: String,
    /// What the host is to be asked for.
    carry: Option<Carry>,
    renderer: Option<Renderer>,
}

/// A window that is carried.
#[cfg(not(target_os = "android"))]
struct Carried {
    number: u32,
    /// Where it stood before, and the window whose page it is over.
    from: Stand,
    over: Option<u32>,
}

#[cfg(not(target_os = "android"))]
fn listed(paths: &[PathBuf]) -> String {
    let names: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
    names.join("|")
}

#[cfg(not(target_os = "android"))]
fn described(number: u32, frameless: bool, transparent: bool) -> WindowOptions {
    let options = WindowOptions::new(format!("Window {number}"))
        .software_first(std::env::var("XEN_SOFTWARE_FIRST").as_deref() != Ok("0"))
        .app_id("dev.xen.Windows")
        .size(360., 240.)
        .min_size(Some((200., 120.)))
        .transparent(transparent);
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

    /// Where a person put the window at hand, which would have these bounds in the units of its parent. Held, it follows
    /// along that one's sides.
    fn put(&mut self, pulled: Pulled) -> Option<Stand> {
        let stand = self.here().stand;
        let (Stand::On(parent, _) | Stand::In(parent, _)) = stand else {
            return None;
        };
        let (width, height) = self.page(parent)?.size;
        let (window, bounds) = (Rect::new(0., 0., width, height), pulled.bounds);
        let let_go = pulled.phase == DragPhase::End;
        let along = if let_go {
            Along::Snapped(NEAR)
        } else {
            Along::Free(1.)
        };
        let (_, beside) = bounds.against(window, along);
        let far = (beside.x - bounds.x).hypot(beside.y - bounds.y);
        let middle = window.contains(bounds.x + bounds.w / 2., bounds.y + bounds.h / 2.);
        Some(match stand {
            Stand::In(..) if middle => Stand::In(parent, bounds),
            _ if !let_go => Stand::On(parent, if middle { bounds } else { beside }),
            _ if middle => Stand::In(parent, bounds),
            _ if far > LOOSE => Stand::Alone,
            _ => Stand::On(parent, beside),
        })
    }

    /// The person takes the window at hand by its strip: it comes out from wherever it stands.
    fn take(&mut self) -> bool {
        let takes = self.carries && self.at > 0 && self.carried.is_none();
        if takes {
            let page = self.here();
            let (number, from) = (page.number, page.stand);
            page.stand = Stand::Alone;
            println!("{number} carried");
            self.carried = Some(Carried {
                number,
                from,
                over: None,
            });
            self.carry = Some(Carry::window().content(Content::Text(self.gives.clone())));
        }
        takes
    }

    /// Whether a window is this other one, or belongs to it.
    fn belongs(&self, mut number: u32, to: u32) -> bool {
        for _ in 0..=self.pages.len() {
            if number == to {
                return true;
            }
            let page = self.pages.iter().find(|page| page.number == number);
            match page.map(|page| page.stand) {
                Some(Stand::On(parent, _) | Stand::In(parent, _)) => number = parent,
                _ => return false,
            }
        }
        true
    }

    /// What is carried is over the page at hand, at this point of it, or left it.
    fn dock(&mut self, phase: CarryPhase, (x, y): (f32, f32)) -> bool {
        let at = self.at;
        let Some((number, over)) = self.carried.as_ref().map(|one| (one.number, one.over)) else {
            return false;
        };
        // Not on itself, nor on what belongs to it.
        if self.belongs(at, number) {
            return false;
        }
        let (Some(window), Some(size)) = (
            self.page(at).map(|page| page.size),
            self.page(number).map(|page| page.size),
        ) else {
            return false;
        };
        let (stand, now) = if phase == CarryPhase::Leave {
            println!("{number} gone {at}");
            (Stand::Alone, None)
        } else {
            if over != Some(at) {
                println!("{number} over {at}");
            }
            let page = Rect::new(0., 0., window.0, window.1);
            let bounds = Rect::new(x - size.0 / 2., y - STRIP / 2., size.0, size.1);
            let near = [
                (Side::Left, x),
                (Side::Top, y - STRIP),
                (Side::Right, page.w - x),
                (Side::Bottom, page.h - y),
            ];
            let side = near.into_iter().min_by(|a, b| a.1.total_cmp(&b.1));
            let side = side.filter(|(_, far)| *far < SIDE);
            let stand = match side {
                Some((side, _)) => Stand::On(at, bounds.beside(page, side, Along::Snapped(NEAR))),
                None => Stand::In(at, bounds),
            };
            (stand, Some(at))
        };
        if let Some(carried) = &mut self.carried {
            carried.over = now;
        }
        if let Some(page) = self.page(number) {
            page.stand = stand;
        }
        true
    }

    /// Opens a window by a number none has, that shows the one called `shows` if there is one.
    fn another(&mut self, shows: Option<u32>) {
        let number = (1..)
            .find(|number| self.pages.iter().all(|page| page.number != *number))
            .expect("some number is free");
        self.name(number, true);
        if let Some(page) = self.page(number) {
            page.shows = shows;
        }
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
            "show" => self.name(number?, true),
            "ready" => self.name(number?, false),
            "drop" => {
                let number = number?;
                self.pages.retain(|page| page.number != number);
            }
            "clone" => self.another(number),
            "keep" => self.page(number?)?.keep = rest.ends_with(" on"),
            "carry" => self.carries = rest == "on",
            "give" => rest.clone_into(&mut self.gives),
            "stay" => self.stays = rest == "on",
            "renderer" => self.renderer = Some(Renderer::Exact(Backend::from_name(rest).ok()?)),
            window => {
                let page = self.page(window.parse().ok()?)?;
                let (word, rest) = rest.split_once(' ').unwrap_or((rest, ""));
                let on = rest == "on";
                let bounds = |rest: &str| {
                    let mut numbers = rest.split(' ').map_while(|text| text.parse::<f32>().ok());
                    let mut next = || numbers.next();
                    Some(Rect::new(next()?, next()?, next()?, next()?))
                };
                let place = || {
                    let (parent, rest) = rest.split_once(' ')?;
                    Some((parent.parse().ok()?, bounds(rest)?))
                };
                let stand = match word {
                    "alone" => Some(Stand::Alone),
                    "on" => place().map(|(parent, bounds)| Stand::On(parent, bounds)),
                    "in" => place().map(|(parent, bounds)| Stand::In(parent, bounds)),
                    _ => None,
                };
                if let Some(stand) = stand {
                    page.stand = stand;
                    return Some(());
                }
                if word == "label" {
                    page.label = bounds(rest);
                    return Some(());
                }
                page.commands.push_back(match word {
                    "also" => {
                        page.also.push(place()?);
                        return Some(());
                    }
                    "only" => {
                        page.also.clear();
                        return Some(());
                    }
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
                    "round" => {
                        page.round = on;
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
    fn take_renderer_change(&mut self) -> Option<Renderer> {
        self.renderer.take()
    }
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
    fn woken(&mut self) -> Changed<Action> {
        self.listen();
        Changed::All
    }
    fn windows(&self, windows: &mut Windows<Action>) {
        self.asked.set(true);
        if self.stays {
            windows.keep_running();
        }
        for page in &self.pages {
            let (id, options) = (Action::Window(page.number), || {
                let (width, height) = page.size;
                described(page.number, self.frameless, self.transparent).size(width, height)
            });
            match page.stand {
                Stand::On(to, bounds) => {
                    windows.attached(id, Some(Action::Window(to)), bounds, options);
                }
                Stand::In(..) => windows.inside(id),
                Stand::Alone if page.seen => windows.show(id, options),
                Stand::Alone => windows.ready(id, options),
            }
        }
    }
    fn window_asked(&mut self, command: WindowCommand) -> bool {
        command == WindowCommand::Drag && self.take()
    }
    fn take_carry(&mut self) -> Option<Carry> {
        self.carry.take()
    }
    fn carried_window(&self) -> Option<Action> {
        let carried = self.carried.as_ref()?;
        carried
            .over
            .is_none()
            .then_some(Action::Window(carried.number))
    }
    fn render_carried(&mut self, s: &mut Scene<Action>, r: Rect) -> Option<Duration> {
        // No colour a window has: on the screen the two are told apart. In the middle is that of the window it is over.
        s.window_outline(8.);
        s.quad(r, 0., 0xffffff);
        s.quad(r.inset(3., 3.), 6., 0x909090);
        if let Some(over) = self.carried.as_ref().and_then(|one| one.over) {
            let middle = r.inset(r.w / 2. - 9., r.h / 2. - 9.);
            s.quad(middle, 0., COLOURS[over as usize % COLOURS.len()]);
        }
        None
    }
    fn carry_ended(&mut self, end: CarryEnd) -> bool {
        let Some(Carried { number, from, .. }) = self.carried.take() else {
            return false;
        };
        let Some(page) = self.page(number) else {
            return false;
        };
        if end == CarryEnd::Cancelled {
            page.stand = from;
        }
        println!("{number} ended {end:?}");
        println!("{number} stands {:?}", page.stand);
        true
    }
    fn window_pulled(&mut self, pulled: Pulled) -> bool {
        let page = self.here();
        if pulled.phase == DragPhase::Start {
            page.from = page.stand;
        }
        let stand = match pulled.phase {
            DragPhase::Cancel => Some(page.from),
            _ => self.put(pulled),
        };
        let Some(stand) = stand else {
            return false;
        };
        let page = self.here();
        page.stand = stand;
        if pulled.phase == DragPhase::End {
            println!("{} stands {stand:?}", page.number);
        }
        true
    }
    fn in_window(&mut self, window: Option<Action>) {
        if let Some(Action::Window(number)) = window {
            self.at = number;
        }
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
        let at = self.at;
        self.page(at)?.commands.pop_front()
    }
    fn take_window_title(&mut self) -> Option<String> {
        let at = self.at;
        self.page(at)?.title.take()
    }
    fn files_hovered(&mut self, hover: Option<FileHover>) -> bool {
        let page = self.here();
        page.files = hover.and_then(|hover| page.takes(hover.point));
        match hover {
            Some(FileHover { point, .. }) => {
                println!("{} files {}", page.number, page.there(point))
            }
            None => println!("{} files gone", page.number),
        }
        page.files.is_some()
    }
    fn files_dropped(&mut self, paths: &[PathBuf], point: (f32, f32)) -> bool {
        let page = self.here();
        println!(
            "{} dropped {} {}",
            page.number,
            page.there(point),
            listed(paths)
        );
        page.files = None;
        true
    }
    fn files_opened(&mut self, paths: &[PathBuf]) -> Changed<Action> {
        println!("opened {}", listed(paths));
        if !self.asked.get() {
            self.pages.clear();
        }
        for path in paths {
            self.another(None);
            if let (Some(page), Some(name)) = (self.pages.last_mut(), path.file_name()) {
                page.title = Some(name.to_string_lossy().into_owned());
            }
        }
        Changed::Nothing
    }
    fn window_changed(&mut self, state: &WindowState) -> bool {
        let flag = |on: bool| u8::from(on);
        let at = self.at;
        let mut squared = false;
        if let Some(page) = self.page(at) {
            page.size = state.size;
            let tiled = state.tiled.any();
            squared = std::mem::replace(&mut page.tiled, tiled) != tiled;
        }
        let tiled = [
            (state.tiled.left, 'l'),
            (state.tiled.top, 't'),
            (state.tiled.right, 'r'),
            (state.tiled.bottom, 'b'),
        ];
        let tiled: String = tiled
            .iter()
            .map(|(on, side)| if *on { *side } else { '-' })
            .collect();
        println!(
            "{} state size={}x{} focused={} active={} visible={} minimized={} maximized={} fullscreen={} tiled={tiled} dark={} outline={} windows={} attached={} carries={} stands={:?} reach={}",
            self.at,
            state.size.0,
            state.size.1,
            flag(state.focused),
            flag(state.active),
            flag(state.visible),
            flag(state.minimized),
            flag(state.maximized),
            flag(state.fullscreen),
            state.dark.map_or("-", |dark| if dark { "1" } else { "0" }),
            flag(state.outline),
            flag(state.windows),
            flag(state.attached),
            flag(state.carries_windows),
            state.stands,
            state.reach.map_or("-".to_owned(), |Rect { x, y, w, h }| {
                format!("{x},{y},{w},{h}")
            }),
        );
        squared
    }
    fn editor(&mut self) -> Option<(Action, &mut Editor)> {
        let page = self.here();
        let writes = page.shows.is_none();
        writes.then_some((Action::Page, &mut page.field))
    }
    fn key(&mut self, stroke: &Keystroke) -> bool {
        println!("{} key {stroke:?}", self.at);
        false
    }
    fn event(&mut self, on: Action, event: Event) -> bool {
        match (on, event) {
            (Action::Another, Event::Press) => self.another(None),
            (Action::Clone, Event::Press) => self.another(Some(self.at)),
            (Action::Close, Event::Press) => {
                self.here().commands.push_back(WindowCommand::Close);
            }
            (Action::Page, Event::Press) => {
                self.presses += 1;
                println!("{} press {}", self.at, self.presses);
            }
            (Action::Strip, Event::Drag(drag)) => {
                return drag.phase == DragPhase::Start && self.take();
            }
            (Action::Dock, Event::Carry { phase, point }) => return self.dock(phase, point),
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
        let strip = Rect::new(r.x, r.y, r.w, STRIP);
        let below = Rect::new(r.x, r.y + STRIP, r.w, r.h - STRIP);
        let label = |s: &mut Scene<Action>, x, y, text: &str| {
            s.label(x, y, 15., false, 0xffffff, text);
        };
        s.quad(r, 0., COLOURS[at as usize % COLOURS.len()]);
        s.quad(strip, 0., 0x4060a0);
        label(s, 12., 11., &format!("Window {at}"));
        let page = self.here();
        page.drawn = true;
        if page.round && !page.tiled {
            s.window_outline(ROUND);
        }
        let (alone, shows) = (page.stand == Stand::Alone, page.shows);
        if self.carries && at > 0 && alone {
            s.control_with_drag(strip, Action::Strip, DragOffer::Any);
        } else {
            s.window_drag(strip);
        }
        s.window_resize(8.);
        if self.carries {
            s.on_carry(r, Action::Dock);
        }
        if let Some(place) = self.here().label {
            s.satellite(Action::Label, place, 0.);
        }
        if let Some(shown) = shows {
            s.mirror(Action::Window(shown), below);
            return None;
        }
        s.hit(below, Action::Page);
        let page = self.here();
        if page.files == Some(Action::Page) {
            s.quad(Rect::new(r.x, r.h - 12., r.w, 12.), 0., TAKES);
        }
        label(s, 12., STRIP + 60., page.field.text());
        page.field.set_caret(Rect::new(12., STRIP + 60., 2., 20.));
        label(s, 12., STRIP + 90., &format!("{presses} presses in all"));
        for (x, text, action) in [
            (12., "Another", Action::Another),
            (112., "Close", Action::Close),
            (212., "Clone", Action::Clone),
        ] {
            let button = Rect::new(x, STRIP + 12., 90., 30.);
            s.quad(button, 6., 0x404858);
            label(s, x + 12., STRIP + 18., text);
            s.hit(button, action);
        }
        for page in &self.pages {
            if let Stand::In(parent, area) = page.stand
                && parent == at
            {
                s.window(Action::Window(page.number), area);
            }
            for (_, area) in page.also.iter().filter(|(window, _)| *window == at) {
                s.mirror(Action::Window(page.number), *area);
            }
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
    fn render_satellite(&mut self, _: Action, s: &mut Scene<Action>, r: Rect) -> Option<Duration> {
        let takes = self.here().files == Some(Action::Label);
        s.quad(r, 0., if takes { TAKES } else { LABEL });
        s.hit(r, Action::Page);
        None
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
    let (mut frameless, mut transparent, mut prefer) = (false, false, false);
    let mut named = None;
    for word in std::env::args().skip(1) {
        match word.as_str() {
            "frameless" => frameless = true,
            "transparent" => transparent = true,
            "prefer" => prefer = true,
            backend => named = Some(Backend::from_name(backend)?),
        }
    }
    let demand = if prefer {
        Renderer::Prefer
    } else {
        Renderer::Exact
    };
    run_windows(
        named.map_or_else(Renderer::default, demand),
        Demo {
            lines: channel().1,
            pages: vec![Page::new(0, true)],
            asked: Cell::new(false),
            stays: false,
            at: 0,
            presses: 0,
            frameless,
            transparent,
            carries: false,
            carried: None,
            gives: String::new(),
            carry: None,
            renderer: None,
        },
    )
}

#[cfg(target_os = "android")]
fn main() {}
