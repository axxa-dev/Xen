//! Tabs carried from one window to another: `cargo run --example carry [metal|vulkan|gl|software]`.
//!
//! Each window is a shelf of tabs and has a smaller one beside it, in a satellite. A tab is dragged to any shelf of any
//! window (D-0051). Let go where there is none, it becomes a window of its own (D-0050), and a window that is out of
//! tabs closes. What is carried is the number in [`Demo::held`]: neither the engine nor the system is told. Over another
//! program it is a text, `Tab N`, or whatever it was told to give (D-0055).
//!
//! `bench/carry.py` drives it on real compositors. It reads one command to a line on standard input: `open N` names
//! window N, which then stays without tabs too; `drop N` stops naming it; `side N on|off` and `refuse N on|off` are for
//! its smaller shelf and for whether its shelves take anything; `put TAB page|side N` moves a tab by itself; `carry`
//! asks to carry without a drag. `give file PATH`, `give text WORDS` and `give much BYTES` add to what other programs
//! are given of the next tab, `give nothing` empties that, and `early on|off` says whether they may read it before it is
//! let go. A report on standard output is `carries true` where the system can do it, `begin TAB`, `over SHELF`,
//! `gone SHELF`, `drop SHELF`, `ended HOW`, `tab TAB SHELF`, `first N` for the first frame of a window, or `closed N`.
#[cfg(not(target_os = "android"))]
use std::{
    sync::mpsc::{Receiver, channel},
    time::Duration,
};
#[cfg(not(target_os = "android"))]
use xen::*;

/// The colours of the window with this number and of its smaller shelf, those of the tabs, and that of a carried one
/// where it would be taken and where not: a picture of the screen tells them apart.
#[cfg(not(target_os = "android"))]
const PAGES: [(u32, u32); 6] = [
    (0x203040, 0x35506a),
    (0x703020, 0x9a5040),
    (0x207030, 0x40a050),
    (0x602070, 0x8a40a0),
    (0x707020, 0xa0a040),
    (0x207070, 0x40a0a0),
];
#[cfg(not(target_os = "android"))]
const TABS: [u32; 4] = [0xf0b030, 0x30c0f0, 0xc0f030, 0xf050a0];
#[cfg(not(target_os = "android"))]
const CARRIED: (u32, u32) = (0xf0f0f0, 0x909090);

#[cfg(not(target_os = "android"))]
const STRIP: f32 = 32.;
/// A tab's size and the room around it.
#[cfg(not(target_os = "android"))]
const TAB: (f32, f32, f32) = (72., 28., 8.);

#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shelf {
    /// The window with this number.
    Page(u32),
    /// The satellite beside it.
    Side(u32),
}

#[cfg(not(target_os = "android"))]
impl std::fmt::Display for Shelf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Page(number) => write!(f, "page {number}"),
            Self::Side(number) => write!(f, "side {number}"),
        }
    }
}

#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    /// A free window, by its number.
    Window(u32),
    Shelf(Shelf),
    Tab(u32),
}

#[cfg(not(target_os = "android"))]
struct Page {
    /// Its number; 0 is the window of the run.
    number: u32,
    /// Where it opens, where the system lets a window say so.
    position: Option<(i32, i32)>,
    /// It stays when it has no tabs.
    stays: bool,
    side: bool,
    refuses: bool,
    drawn: bool,
    presented: bool,
}

#[cfg(not(target_os = "android"))]
impl Page {
    fn new(number: u32, stays: bool, position: Option<(i32, i32)>) -> Self {
        Self {
            number,
            position,
            stays,
            side: true,
            refuses: false,
            drawn: false,
            presented: false,
        }
    }
}

#[cfg(not(target_os = "android"))]
struct Demo {
    lines: Receiver<String>,
    pages: Vec<Page>,
    /// The number of the window at hand.
    at: u32,
    /// Whether the system lets anything be carried.
    carries: bool,
    /// Where each tab is.
    tabs: Vec<Shelf>,
    /// The tab a pointer is down on, and where it went down.
    pressed: Option<(u32, (f32, f32))>,
    /// The tab that is carried.
    held: Option<u32>,
    /// What the host is to be asked for.
    carry: Option<Carry>,
    /// What other programs are given in the place of the name of a tab, and whether they may read it on the way.
    gives: Option<Vec<Content>>,
    early: bool,
    /// The shelf it is over, and whether that takes it.
    over: Option<Shelf>,
}

#[cfg(not(target_os = "android"))]
impl Demo {
    fn page(&mut self, number: u32) -> Option<&mut Page> {
        self.pages.iter_mut().find(|page| page.number == number)
    }

    /// The number of a window that is not open.
    fn unused(&self) -> u32 {
        (1..)
            .find(|number| self.pages.iter().all(|page| page.number != *number))
            .expect("some number is free")
    }

    /// Has the host asked to carry the tab, held at `grip`.
    fn begin(&mut self, tab: u32, grip: (f32, f32)) {
        let mut carry = Carry::new((TAB.0, TAB.1), grip).early(self.early);
        let name = || vec![Content::Text(format!("Tab {tab}"))];
        carry.contents = self.gives.clone().unwrap_or_else(name);
        self.carry = Some(carry);
    }

    fn put(&mut self, tab: u32, shelf: Shelf) {
        self.tabs[tab as usize] = shelf;
        println!("tab {tab} {shelf}");
    }

    /// Lets go of the windows that have no tabs and are not to stay.
    fn tidy(&mut self) {
        let tabs = &self.tabs;
        self.pages.retain(|page| {
            let on = |shelf: &Shelf| {
                [Shelf::Page(page.number), Shelf::Side(page.number)].contains(shelf)
            };
            let open = page.stays || tabs.iter().any(on);
            if !open {
                println!("closed {}", page.number);
            }
            open
        });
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
        let words: Vec<&str> = line.split_whitespace().collect();
        let number = words.get(1).and_then(|word| word.parse().ok());
        let on = words.get(2) == Some(&"on");
        match words[0] {
            "open" => self.pages.push(Page::new(number?, true, None)),
            "drop" => {
                let number = number?;
                for tab in 0..self.tabs.len() as u32 {
                    if [Shelf::Page(number), Shelf::Side(number)].contains(&self.tabs[tab as usize])
                    {
                        self.put(tab, Shelf::Page(0));
                    }
                }
                self.pages.retain(|page| page.number != number);
            }
            "side" => self.page(number?)?.side = on,
            "refuse" => self.page(number?)?.refuses = on,
            "put" => {
                let on = words.get(3)?.parse().ok()?;
                let shelf = match *words.get(2)? {
                    "side" => Shelf::Side(on),
                    _ => Shelf::Page(on),
                };
                self.put(number.filter(|tab| *tab < self.tabs.len() as u32)?, shelf);
            }
            "carry" => self.begin(0, (0., 0.)),
            "give" => {
                // Whatever follows the kind and one space is all of it.
                let rest = line.splitn(3, ' ').nth(2).unwrap_or_default();
                let gives = self.gives.get_or_insert_default();
                match *words.get(1)? {
                    "text" => gives.push(Content::Text(rest.into())),
                    "much" => gives.push(Content::Text("x".repeat(rest.parse().ok()?))),
                    "file" => match gives.last_mut() {
                        Some(Content::Files(files)) => files.push(rest.into()),
                        _ => gives.push(Content::Files(vec![rest.into()])),
                    },
                    "nothing" => gives.clear(),
                    _ => return None,
                }
            }
            "early" => self.early = words.get(1) == Some(&"on"),
            _ => return None,
        }
        Some(())
    }

    /// Paints a shelf and the tabs on it, and says what can be done there.
    fn shelf(&self, s: &mut Scene<Action>, shelf: Shelf, area: Rect) {
        let (number, side) = match shelf {
            Shelf::Page(number) => (number, false),
            Shelf::Side(number) => (number, true),
        };
        let colours = PAGES[number as usize % PAGES.len()];
        s.quad(area, 0., if side { colours.1 } else { colours.0 });
        if self.over == Some(shelf) {
            let line = Rect::new(area.x, area.y + area.h - 6., area.w, 6.);
            s.quad(line, 0., CARRIED.0);
        }
        s.on_carry(area, Action::Shelf(shelf));
        let (width, height, gap) = TAB;
        let mut slot = Rect::new(area.x + gap, area.y + gap, width, height);
        for (tab, _) in self.tabs.iter().enumerate().filter(|(_, on)| **on == shelf) {
            // One that is carried leaves its place open: it may come back to it.
            if self.held != Some(tab as u32) {
                s.quad(slot, 6., TABS[tab % TABS.len()]);
                let (x, y) = (slot.x + 12., slot.y + 6.);
                s.label(x, y, 13., false, 0x101010, &format!("Tab {tab}"));
                s.hit(slot, Action::Tab(tab as u32));
            }
            slot.x += width + gap;
            if slot.x + width > area.x + area.w {
                (slot.x, slot.y) = (area.x + gap, slot.y + height + gap);
            }
        }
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
            windows.show(Action::Window(page.number), || {
                let options = described(page.number);
                match page.position {
                    Some((x, y)) => options.position(x, y),
                    None => options,
                }
            });
        }
    }
    fn in_window(&mut self, window: Option<Action>) {
        self.at = match window {
            Some(Action::Window(number)) => number,
            _ => 0,
        };
    }
    fn close_asked(&mut self) -> bool {
        // Its tabs go with it: they are not carried.
        let at = self.at;
        self.pages.retain(|page| page.number != at);
        true
    }
    fn window_changed(&mut self, state: &WindowState) -> bool {
        if self.carries != state.carry {
            self.carries = state.carry;
            println!("carries {}", state.carry);
        }
        false
    }
    fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.listen();
        None
    }
    fn event(&mut self, on: Action, event: Event) -> bool {
        match (on, event) {
            (Action::Tab(tab), Event::Drag(drag)) => match (drag.phase, self.pressed) {
                (DragPhase::Start, _) => self.pressed = Some((tab, drag.point)),
                // A tab is carried once it is clear that it was not only pressed.
                (DragPhase::Move, Some((_, (x, y))))
                    if (drag.point.0 - x).hypot(drag.point.1 - y) > 6. =>
                {
                    self.pressed = None;
                    self.held = Some(tab);
                    self.begin(tab, (x - drag.bounds.x, y - drag.bounds.y));
                    println!("begin {tab}");
                }
                (DragPhase::End | DragPhase::Cancel, _) => self.pressed = None,
                _ => {}
            },
            (Action::Shelf(shelf), Event::Carry { phase, .. }) => {
                let number = match shelf {
                    Shelf::Page(number) | Shelf::Side(number) => number,
                };
                let takes = self.page(number).is_some_and(|page| !page.refuses);
                match phase {
                    CarryPhase::Over => {
                        let here = takes.then_some(shelf);
                        if self.over != here {
                            self.over = here;
                            println!("over {shelf}");
                        }
                        return takes;
                    }
                    CarryPhase::Leave => {
                        self.over = None;
                        println!("gone {shelf}");
                    }
                    CarryPhase::Drop => {
                        println!("drop {shelf}");
                        if let Some(tab) = self.held {
                            self.put(tab, shelf);
                        }
                    }
                }
            }
            _ => return false,
        }
        true
    }
    fn take_carry(&mut self) -> Option<Carry> {
        self.carry.take()
    }
    fn render_carried(&mut self, s: &mut Scene<Action>, r: Rect) -> Option<Duration> {
        let (taken, not) = CARRIED;
        s.window_outline(6.);
        s.quad(r, 6., if self.over.is_some() { taken } else { not });
        let tab = self.held.unwrap_or(0);
        let inner = Rect::new(r.x + 4., r.y + 4., 10., r.h - 8.);
        s.quad(inner, 2., TABS[tab as usize % TABS.len()]);
        s.label(20., 6., 13., false, 0x101010, &format!("Tab {tab}"));
        None
    }
    fn carry_ended(&mut self, end: CarryEnd) -> bool {
        match end {
            CarryEnd::Taken => println!("ended taken"),
            CarryEnd::Given => println!("ended given"),
            CarryEnd::Left {
                position: Some((x, y)),
            } => println!("ended left {x} {y}"),
            CarryEnd::Left { .. } => println!("ended left"),
            _ => println!("ended cancelled"),
        }
        self.over = None;
        if let (Some(tab), CarryEnd::Left { position }) = (self.held.take(), end) {
            let number = self.unused();
            self.pages.push(Page::new(number, false, position));
            self.put(tab, Shelf::Page(number));
        }
        self.tidy();
        true
    }
    fn render(&mut self, s: &mut Scene<Action>, r: Rect) -> Option<Duration> {
        let at = self.at;
        s.quad(Rect::new(r.x, r.y, r.w, STRIP), 0., 0x4060a0);
        s.label(12., 7., 15., false, 0xffffff, &format!("Window {at}"));
        s.window_drag(Rect::new(r.x, r.y, r.w, STRIP));
        let area = Rect::new(r.x, r.y + STRIP, r.w, r.h - STRIP);
        self.shelf(s, Shelf::Page(at), area);
        let page = self.page(at).expect("the window at hand is open");
        page.drawn = true;
        if page.side {
            let beside = Rect::new(r.w, STRIP, 96., 130.);
            s.satellite(Action::Shelf(Shelf::Side(at)), beside, 0.);
        }
        None
    }
    fn render_satellite(&mut self, id: Action, s: &mut Scene<Action>, r: Rect) -> Option<Duration> {
        if let Action::Shelf(shelf) = id {
            self.shelf(s, shelf, r);
        }
        None
    }
    fn frame_finished(&mut self) {
        let at = self.at;
        if let Some(page) = self.page(at)
            && page.drawn
            && !std::mem::replace(&mut page.presented, true)
        {
            println!("first {at}");
        }
    }
}

#[cfg(not(target_os = "android"))]
fn described(number: u32) -> WindowOptions {
    WindowOptions::new(format!("Window {number}"))
        .app_id("dev.xen.Carry")
        .size(260., 200.)
        .decorations(false)
}

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    let mut first = described(0);
    if let Some(backend) = std::env::args().nth(1) {
        first = first.renderer(Renderer::Exact(Backend::from_name(&backend)?));
    }
    run_with_options(
        first,
        Demo {
            lines: channel().1,
            pages: vec![Page::new(0, true, None)],
            at: 0,
            carries: false,
            tabs: vec![Shelf::Page(0), Shelf::Page(0), Shelf::Side(0)],
            pressed: None,
            held: None,
            carry: None,
            gives: None,
            early: false,
            over: None,
        },
    )
}

#[cfg(target_os = "android")]
fn main() {}
