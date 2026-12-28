//! How soon a window is there, and how long its loop is held until the renderer it asked for draws it
//! ([D-0062](../docs/decisions/0062-software-first.md)): `first [metal|vulkan|gl|software|auto] [starts N] [leaves N]`.
//!
//! It starts itself: N times (20) with the renderer it is given, the first frame waiting for the driver and not waiting for
//! it in turn, and prints the median and the worst of what each start took: until the first frame, until the first by the
//! renderer that stays, the longest the loop was held, and the longest since that renderer was named, which is what the
//! change to it takes. `leaves N` closes the window N times instead, each time a little later, and has every run end by
//! itself. Every start has to tell its application of the renderer once.
//!
//! `bench/first.py` runs it on private compositors, with a busy machine too, and looks at the screen meanwhile, as
//! `bench/macos/first.sh` does on macOS. Such a look is worth something if it finds what is wrong: with `blinks` the first
//! frame by the renderer that stays is black, for a tenth of a second.
#[cfg(not(target_os = "android"))]
use std::{
    process::{Command, Stdio},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
#[cfg(not(target_os = "android"))]
use xen::*;

/// When the program was started, in nanoseconds of the clock on the wall.
#[cfg(not(target_os = "android"))]
const SINCE: &str = "FIRST_SINCE";

/// How long a window stays once it is drawn by the renderer that stays.
#[cfg(not(target_os = "android"))]
const STAYS: Duration = Duration::from_millis(300);

/// Asks the loop for an answer, and again as soon as it had one: the longest it had to wait is how long something held
/// the loop.
#[cfg(not(target_os = "android"))]
#[derive(Default)]
struct Pulse {
    asked: Mutex<Option<Instant>>,
    answered: Condvar,
}

#[cfg(not(target_os = "android"))]
impl Pulse {
    fn beat(&self, redraw: &Redraw) {
        let mut asked = self.asked.lock().unwrap();
        *asked = Some(Instant::now());
        redraw.request();
        while asked.is_some() {
            asked = self.answered.wait(asked).unwrap();
        }
    }

    fn answer(&self) -> Option<Duration> {
        let asked = self.asked.lock().unwrap().take()?;
        self.answered.notify_one();
        Some(asked.elapsed())
    }
}

/// The window that is timed.
#[cfg(not(target_os = "android"))]
#[derive(Default)]
struct Page {
    since: Duration,
    pulse: Arc<Pulse>,
    /// The longest the loop was held, and the longest since the renderer that stays was named.
    held: Duration,
    changing: Duration,
    /// What it was told of its renderer, and how many frames it had drawn by then.
    told: Vec<(RendererStatus, u32)>,
    frames: u32,
    /// When the first frame was drawn, and the first by the renderer that stays.
    first: Option<Duration>,
    settled: Option<Instant>,
    drawn: Option<Duration>,
    /// Closes so long after it was started, whatever draws it by then.
    leaves: Option<Duration>,
    /// Its corners are cut away.
    cut: bool,
    /// Draws one black frame, which stays for a tenth of a second.
    blinks: bool,
    /// Draws on for a few frames once the renderer that stays draws it: what the one before left is let go of then.
    again: bool,
    closing: bool,
}

#[cfg(not(target_os = "android"))]
fn clock() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap()
}

#[cfg(not(target_os = "android"))]
impl Page {
    fn age(&self) -> Duration {
        clock().saturating_sub(self.since)
    }
}

#[cfg(not(target_os = "android"))]
impl Render for Page {
    type Action = ();

    fn mounted(&mut self, redraw: Redraw) {
        let pulse = self.pulse.clone();
        std::thread::spawn(move || {
            loop {
                pulse.beat(&redraw);
                std::thread::sleep(Duration::from_micros(500));
            }
        });
    }

    fn woken(&mut self) -> Changed<()> {
        if let Some(took) = self.pulse.answer() {
            self.held = self.held.max(took);
            if !self.told.is_empty() {
                self.changing = self.changing.max(took);
            }
        }
        self.closing = match self.leaves {
            Some(after) => self.age() >= after,
            None => self.settled.is_some_and(|at| at.elapsed() >= STAYS),
        };
        Changed::Nothing
    }

    fn take_window_command(&mut self) -> Option<WindowCommand> {
        std::mem::take(&mut self.closing).then_some(WindowCommand::Close)
    }

    fn renderer_changed(&mut self, status: RendererStatus) {
        self.told.push((status, self.frames));
        self.drawn = None;
        self.settled = None;
        self.changing = Duration::ZERO;
    }

    fn frame_finished(&mut self) {
        self.frames += 1;
        let age = self.age();
        self.first.get_or_insert(age);
        if !self.told.is_empty() && self.drawn.is_none() {
            self.drawn = Some(age);
            self.settled = Some(Instant::now());
        }
    }

    // Something of each kind a renderer has a part of its own for, and nothing that moves.
    fn render(&mut self, s: &mut Scene<()>, r: Rect) -> Option<Duration> {
        if self.cut {
            s.window_outline(24.);
        }
        if self.blinks && self.told.last().is_some_and(|(_, by)| self.frames == *by) {
            s.quad(r, 0., 0);
            return Some(Duration::from_millis(100));
        }
        s.quad(r, 0., 0x203040);
        s.label(24., 20., 24., true, 0xffffff, "The first window");
        let card = Rect::new(24., 70., r.w - 48., 120.);
        s.quad(card, 14., 0x2f4a63);
        s.label(
            40.,
            90.,
            15.,
            false,
            0xd0e0f0,
            "There at once, whatever the driver does",
        );
        s.opacity(0.6, |s| {
            s.quad(Rect::new(40., 120., 120., 50.), 8., 0xe0a040);
            s.quad(Rect::new(100., 130., 120., 50.), 8., 0x40a0e0);
        });
        for at in 0..12 {
            let shade = 0x10 + at * 0x12;
            let x = 24. + at as f32 * 30.;
            s.quad(
                Rect::new(x, 210., 30., 40.),
                0.,
                shade << 16 | 0x4000 | (0xff - shade),
            );
        }
        let by = self.told.last().filter(|_| self.again);
        by.is_some_and(|(_, by)| self.frames < by + 6)
            .then_some(Duration::ZERO)
    }
}

/// The run lets go of its application as it ends, and that is when this says what it knows.
#[cfg(not(target_os = "android"))]
impl Drop for Page {
    fn drop(&mut self) {
        let ms = |at: Option<Duration>| at.unwrap_or_default().as_secs_f64() * 1000.;
        let (first, drawn) = (ms(self.first), ms(self.drawn));
        let (held, changing) = (ms(Some(self.held)), ms(Some(self.changing)));
        println!("times {first} {drawn} {held} {changing}");
        for (status, frames) in &self.told {
            println!(
                "told {:?} software={} failures={:?} after {frames} frames",
                status.active, status.software_adapter, status.failures
            );
        }
    }
}

/// One start: `early` or not, `cut` or not, `blinks` or not, `again` or not, and so many milliseconds until it closes.
#[cfg(not(target_os = "android"))]
fn one(renderer: Renderer, words: &[&str]) -> Result<(), String> {
    let since = std::env::var(SINCE).ok().and_then(|text| text.parse().ok());
    let mut page = Page::default();
    page.since = since.map_or_else(clock, Duration::from_nanos);
    page.leaves = words
        .iter()
        .find_map(|word| word.parse().ok())
        .map(Duration::from_millis);
    page.cut = words.contains(&"cut");
    page.blinks = words.contains(&"blinks");
    page.again = words.contains(&"again");
    let mut options = WindowOptions::new("First")
        .size(420., 280.)
        .renderer(renderer)
        .present_unchanged(page.again)
        .software_first(words.contains(&"early"));
    if page.cut {
        options = options.transparent(true).decorations(false);
    }
    run_with_options(options, page)
}

/// The median and the worst.
#[cfg(not(target_os = "android"))]
fn middle(mut values: Vec<f64>) -> String {
    values.sort_by(f64::total_cmp);
    let worst = values.last().copied().unwrap_or_default();
    format!("{:6.1} ({worst:6.1})", values[values.len() / 2])
}

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let number = |word: &str| -> Result<u32, String> { word.parse().map_err(|_| word.to_owned()) };
    let (backend, rest) = match words.split_first() {
        Some((first, rest)) if number(first).is_err() && *first != "starts" => (*first, rest),
        _ => ("auto", &words[..]),
    };
    let renderer = match backend {
        "auto" => Renderer::Auto,
        name => Renderer::Exact(Backend::from_name(name)?),
    };
    let (starts, leaves) = match rest {
        ["one", words @ ..] => return one(renderer, words),
        ["leaves", times] => (number(times)?, true),
        ["starts", times] => (number(times)?, false),
        [] => (20, false),
        _ => return Err(format!("not understood: {rest:?}")),
    };
    let this = std::env::current_exe().map_err(|error| error.to_string())?;
    let mut kept = [const { Vec::new() }; 2];
    for at in 0..starts * 2 {
        // Which of the two goes first changes from pair to pair.
        let early = (at % 2 == 0) == (at % 4 < 2);
        let mut child = Command::new(&this);
        child.args([backend, "one", if early { "early" } else { "waits" }]);
        if leaves {
            child.arg((at / 2 * 3).to_string());
        }
        child.env(SINCE, clock().as_nanos().to_string());
        let child = child.stdout(Stdio::piped()).stderr(Stdio::inherit());
        let said = child.output().map_err(|error| error.to_string())?;
        let text = String::from_utf8_lossy(&said.stdout);
        if !said.status.success() {
            return Err(format!("start {at}: {}\n{text}", said.status));
        }
        let told: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with("told"))
            .collect();
        if told.len() != 1 && !leaves {
            return Err(format!("start {at}: told {} times\n{text}", told.len()));
        }
        let times = text.lines().find_map(|line| line.strip_prefix("times "));
        let times = times.unwrap_or_default().split(' ');
        let times: Vec<f64> = times.filter_map(|word| word.parse().ok()).collect();
        kept[usize::from(early)].push((times, told.concat()));
    }
    for (how, runs) in ["waits", "early"].into_iter().zip(kept) {
        let column = |at: usize| middle(runs.iter().map(|(times, _)| times[at]).collect());
        println!(
            "{backend} {how}: first frame {} ms, by the renderer that stays {} ms, loop held {} ms, by the change {} ms, {} runs; {}",
            column(0),
            column(1),
            column(2),
            column(3),
            runs.len(),
            runs.last().map_or("", |(_, told)| told),
        );
    }
    Ok(())
}

#[cfg(target_os = "android")]
fn main() {}
