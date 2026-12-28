//! Two programs, and windows of the second that come to the front because of what a person did in the first (D-0061):
//! `cargo run --example front [metal|vulkan|gl|software] [frameless]`.
//!
//! The first starts the second, has it ask something in a new window, bring forward the one it has, or show one that it
//! made ready. Started once more it hands on what it was started with to the one that runs, and ends. A desktop puts a
//! window before what the person is doing only if it has a reason to, which is the leave of the first; without it, as a
//! button has it, most only mark the window. The second is this same program, told what to do on its standard input:
//! `ask`, `show` or `look`, and the leave after it. A window of it that is done with closes, or hides until it is wanted
//! again, and has the first window of its program come. Both say on their standard output which window has the keyboard.
//! `bench/front.py` drives it.
#[cfg(not(target_os = "android"))]
use std::{
    io::Write as _,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, PoisonError},
};
#[cfg(not(target_os = "android"))]
use xen::*;

/// What starts the second program from the first, and what starts it while it runs.
#[cfg(not(target_os = "android"))]
const SECOND: &str = "second";
#[cfg(not(target_os = "android"))]
const AGAIN: &str = "again";
#[cfg(not(target_os = "android"))]
const ROW: f32 = 40.;

#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Start,
    Ask,
    Show,
    /// Whether the second is given leave.
    Leave,
    Look,
    /// The question of this number, and the button in it.
    Question(u32),
    Answer(u32),
    /// The window that is ready to look for something in, and the button in it.
    Search,
    Found,
}

#[cfg(not(target_os = "android"))]
type Second = Arc<Mutex<Option<Child>>>;

/// Has the second program do this, by the leave to come here if it is given one.
#[cfg(not(target_os = "android"))]
fn tell(second: &Second, what: &str, leave: Option<&Handover>) {
    let mut second = second.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(input) = second.as_mut().and_then(|child| child.stdin.as_mut()) {
        let leave = leave.map_or("", Handover::as_str);
        // It may have ended meanwhile.
        let _ = writeln!(input, "{what} {leave}");
    }
}

#[cfg(not(target_os = "android"))]
struct Program {
    /// Whether it is the first of the two.
    first: bool,
    redraw: Option<Redraw>,
    second: Second,
    gives_leave: bool,
    lines: Option<std::sync::mpsc::Receiver<String>>,
    questions: Vec<u32>,
    asked: u32,
    searches: bool,
    /// The window that is to come to the front, the first being `None`.
    comes: Option<Option<Hit>>,
    window: Option<Hit>,
}

#[cfg(not(target_os = "android"))]
impl Program {
    fn name(&self) -> String {
        match (self.window, self.first) {
            (Some(Hit::Question(number)), _) => format!("question {number}"),
            (Some(Hit::Search), _) => "search".to_owned(),
            (_, true) => "first".to_owned(),
            (_, false) => SECOND.to_owned(),
        }
    }

    /// Starts the second program, whose first window comes to the front, or that of the one that runs already.
    fn start(&self) {
        let Some(redraw) = &self.redraw else { return };
        let (second, gives) = (self.second.clone(), self.gives_leave);
        redraw.hand_over(None, move |leave| {
            let Ok(this) = std::env::current_exe() else {
                return;
            };
            let mut program = Command::new(this);
            if let Some(leave) = leave.filter(|_| gives) {
                leave.give_to(&mut program);
            }
            let running = second.lock().unwrap_or_else(PoisonError::into_inner);
            if running.is_some() {
                program.arg(AGAIN);
                // It says what it was started with, as it would to the one that runs, and ends.
                let second = second.clone();
                std::thread::spawn(move || {
                    let said = program.output().map(|said| said.stdout).unwrap_or_default();
                    let leave = Handover::from_text(String::from_utf8_lossy(&said).trim_end());
                    tell(&second, "show", leave.as_ref());
                });
                return;
            }
            drop(running);
            program.arg(SECOND).args(std::env::args().skip(1));
            program.stdin(Stdio::piped());
            match program.spawn() {
                Ok(child) => {
                    *second.lock().unwrap_or_else(PoisonError::into_inner) = Some(child);
                }
                Err(error) => eprintln!("the second program does not start: {error}"),
            }
        });
    }

    /// The leave is for a program that runs already, and goes there with what it is for.
    fn have_it(&self, what: &'static str) {
        let running = self.second.lock().unwrap_or_else(PoisonError::into_inner);
        let to = running.as_ref().map(Child::id);
        drop(running);
        let (Some(redraw), Some(_)) = (&self.redraw, to) else {
            return;
        };
        if self.gives_leave {
            let second = self.second.clone();
            redraw.hand_over(to, move |leave| tell(&second, what, leave.as_ref()));
        } else {
            tell(&self.second, what, None);
        }
    }
}

#[cfg(not(target_os = "android"))]
impl Render for Program {
    type Action = Hit;
    fn mounted(&mut self, redraw: Redraw) {
        self.redraw = Some(redraw.clone());
        if self.first {
            return;
        }
        let (send, lines) = std::sync::mpsc::channel();
        self.lines = Some(lines);
        std::thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                // Before the application hears what its window is to come for.
                let leave = line.split_once(' ').map(|(_, leave)| leave);
                if let Some(leave) = leave.and_then(Handover::from_text) {
                    redraw.handed(leave);
                }
                if send.send(line).is_err() {
                    return;
                }
                redraw.request();
            }
            // Without the first there is nothing to do here.
            std::process::exit(0);
        });
    }
    fn woken(&mut self) -> Changed<Hit> {
        for line in self.lines.iter().flat_map(|lines| lines.try_iter()) {
            if line.starts_with("ask") {
                self.asked += 1;
                self.questions.push(self.asked);
            } else if line.starts_with("look") {
                // It is shown and asked for at once. Nobody sees it yet, so it comes as it appears.
                self.searches = true;
                self.comes = Some(Some(Hit::Search));
            } else {
                self.comes = Some(None);
            }
        }
        Changed::All
    }
    fn take_window_command(&mut self) -> Option<WindowCommand> {
        let comes = self.comes.take_if(|window| *window == self.window);
        comes.map(|_| WindowCommand::Focus)
    }
    fn windows(&self, windows: &mut Windows<Hit>) {
        for number in &self.questions {
            windows.show(Hit::Question(*number), || {
                WindowOptions::new("Question")
                    .size(320., 160.)
                    .decorations(false)
            });
        }
        let search = || {
            let options = WindowOptions::new("Search").size(320., 130.);
            options.decorations(false)
        };
        match (self.first, self.searches) {
            (true, _) => {}
            (false, true) => windows.show(Hit::Search, search),
            (false, false) => windows.ready(Hit::Search, search),
        }
    }
    fn in_window(&mut self, window: Option<Hit>) {
        self.window = window;
    }
    fn close_asked(&mut self) -> bool {
        if let Some(Hit::Question(number)) = self.window {
            self.questions.retain(|one| *one != number);
        }
        self.searches &= self.window != Some(Hit::Search);
        true
    }
    fn focus_changed(&mut self, focused: bool) -> bool {
        println!("{} focused {focused}", self.name());
        true
    }
    fn event(&mut self, hit: Hit, event: Event) -> bool {
        if event != Event::Press {
            return false;
        }
        match hit {
            Hit::Start => self.start(),
            Hit::Ask => self.have_it("ask"),
            Hit::Show => self.have_it("show"),
            Hit::Leave => self.gives_leave = !self.gives_leave,
            Hit::Look => self.have_it("look"),
            // The one it was pressed in closes, and the other takes its place.
            Hit::Answer(number) => {
                self.questions.retain(|one| *one != number);
                self.comes = Some(None);
            }
            Hit::Found => {
                self.searches = false;
                self.comes = Some(None);
            }
            Hit::Question(_) | Hit::Search => return false,
        }
        true
    }
    fn render(&mut self, s: &mut Scene<Hit>, r: Rect) -> Option<std::time::Duration> {
        let leave = match self.gives_leave {
            true => "It has leave to come here",
            false => "It has no leave to come here",
        };
        let (ground, rows): (u32, &[(Hit, &str)]) = match (self.window, self.first) {
            (Some(Hit::Question(number)), _) => (0x207030, &[(Hit::Answer(number), "Yes")][..]),
            (Some(Hit::Search), _) => (0x205070, &[(Hit::Found, "Found it")]),
            (_, true) => (
                0x203040,
                &[
                    (Hit::Start, "Start the other program"),
                    (Hit::Ask, "Have it ask something"),
                    (Hit::Show, "Bring its window here"),
                    (Hit::Leave, leave),
                    (Hit::Look, "Have it look for something"),
                ],
            ),
            (_, false) => (0x703020, &[]),
        };
        s.quad(r, 0., ground);
        s.window_drag(Rect::new(r.x, r.y, r.w, ROW));
        s.label(r.x + 14., r.y + 12., 15., false, 0xffffff, &self.name());
        for (at, (hit, text)) in rows.iter().enumerate() {
            let row = Rect::new(
                r.x + 14.,
                r.y + ROW + at as f32 * (ROW + 8.),
                r.w - 28.,
                ROW,
            );
            let lit = s.feedback.hovered == Some(*hit) || s.feedback.focused == Some(*hit);
            s.quad(row, 6., if lit { 0x5080b0 } else { 0x406080 });
            s.label(row.x + 12., row.y + 11., 15., false, 0xffffff, text);
            s.control(row, *hit);
        }
        None
    }
}

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    let mut words = std::env::args().skip(1).peekable();
    if words.next_if(|word| word == AGAIN).is_some() {
        let leave = Handover::at_start();
        println!("{}", leave.as_ref().map_or("", Handover::as_str));
        return Ok(());
    }
    let first = words.next_if(|word| word == SECOND).is_none();
    // Two applications to the desktop: some let any window of the one a person uses come to the front.
    let (name, id) = match first {
        true => ("First", "dev.xen.First"),
        false => ("Second", "dev.xen.Second"),
    };
    let mut options = WindowOptions::new(name).app_id(id).size(360., 300.);
    for word in words {
        options = match word.as_str() {
            "frameless" => options.decorations(false),
            backend => options.renderer(Renderer::Exact(Backend::from_name(backend)?)),
        };
    }
    run_with_options(
        options,
        Program {
            first,
            redraw: None,
            second: Second::default(),
            gives_leave: true,
            lines: None,
            questions: Vec::new(),
            asked: 0,
            searches: false,
            comes: None,
            window: None,
        },
    )
}

#[cfg(target_os = "android")]
fn main() {}
