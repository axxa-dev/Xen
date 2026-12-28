//! The `windows` example: it names several windows from its state (D-0050) and is told on its standard input which. It says
//! on its standard output what reached which of them, and names on its standard error every device it opens and every
//! frame it presents, if it is built with `--features frame-metrics`.

use crate::{
    Outcome, check,
    desktop::{
        ALT, ESCAPE, F4, Restless, SPACE, button, colour, glide, placed, point, pointer, press,
        raise, send, under,
    },
    ok, pause,
};
use std::{
    collections::BTreeMap,
    io::{BufRead as _, BufReader, Write as _},
    mem::{size_of, zeroed},
    process::{Child, ChildStdin, Command, Stdio},
    ptr::null_mut,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    Graphics::Gdi::ClientToScreen,
    UI::WindowsAndMessaging::{
        EnumWindows, GUI_INMENUMODE, GUI_INMOVESIZE, GUITHREADINFO, GetClientRect,
        GetGUIThreadInfo, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    },
};

/// By number, as the example paints them.
pub const COLOURS: [u32; 6] = [0x203040, 0x703020, 0x207030, 0x602070, 0x707020, 0x207070];
pub const SIZE: (i32, i32) = (360, 240);
/// A place of a page away from its text, its buttons and its edges.
pub const CLEAR: (i32, i32) = (300, 200);

/// The example, what it said last of each window, and what it named on its standard error.
pub struct App {
    pub child: Child,
    /// The process its windows are of.
    pub process: u32,
    input: ChildStdin,
    lines: Receiver<String>,
    /// The last state of each window, by its number.
    states: BTreeMap<u32, String>,
    pub said: Vec<String>,
    pub devices: Arc<AtomicUsize>,
    /// When each frame was presented, of whichever window.
    pub frames: Arc<Mutex<Vec<Instant>>>,
    frameless: bool,
    /// How many sizes a window was given by [`App::goes_on`]: no two in a row are the same.
    sizes: i32,
}

impl App {
    /// Starts it with these `words`. It loses its graphics device with the frames whose numbers `loses` has.
    pub fn start(binary: &str, words: &[&str], loses: Option<&str>) -> Outcome<Self> {
        let loses = loses.map(|frames| ("XEN_LOSE_DEVICE", frames));
        let mut child = Command::new(binary)
            .args(words)
            .envs(loses)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("{binary}: {error}"))?;
        let input = child.stdin.take().ok_or("no standard input")?;
        let output = child.stdout.take().ok_or("no standard output")?;
        let errors = child.stderr.take().ok_or("no standard error")?;
        let (send, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        let devices = Arc::new(AtomicUsize::new(0));
        let frames = Arc::new(Mutex::new(Vec::new()));
        let (opened, presented) = (devices.clone(), frames.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(errors).lines().map_while(Result::ok) {
                if line.starts_with("frame_ns ") {
                    presented.lock().unwrap().push(Instant::now());
                } else if line.starts_with("adapter ") {
                    opened.fetch_add(1, Relaxed);
                } else {
                    println!("     {line}");
                }
            }
        });
        Ok(Self {
            process: child.id(),
            child,
            input,
            lines,
            states: BTreeMap::new(),
            said: Vec::new(),
            devices,
            frames,
            frameless: words.contains(&"frameless"),
            sizes: 0,
        })
    }

    pub fn tell(&mut self, line: &str) -> Outcome {
        writeln!(self.input, "{line}")
            .and_then(|()| self.input.flush())
            .map_err(|error| format!("telling {line:?}: {error}"))
    }

    /// One more line, or `None` when none came in time.
    pub fn take(&mut self, timeout: Duration) -> Option<String> {
        let line = self.lines.recv_timeout(timeout).ok()?;
        if let Some((number, state)) = line.split_once(" state ")
            && let Ok(number) = number.parse()
        {
            self.states.insert(number, state.to_owned());
        }
        self.said.push(line.clone());
        Some(line)
    }

    /// Reads until a line satisfies `holds`, and returns it.
    pub fn until(&mut self, what: &str, holds: impl Fn(&str) -> bool) -> Outcome<String> {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.take(left).filter(|_| !left.is_zero()) {
                Some(line) if holds(&line) => return Ok(line),
                Some(_) => {}
                None => {
                    let last = &self.said[self.said.len().saturating_sub(5)..];
                    return Err(format!(
                        "{what}: not reported; {} lies under the pointer; last lines {last:?}",
                        under(pointer())
                    ));
                }
            }
        }
    }

    /// Reads until nothing is said for a while, and returns what was.
    pub fn settle(&mut self) -> Vec<String> {
        let start = self.said.len();
        while self.take(Duration::from_millis(300)).is_some() {}
        self.said[start..].to_vec()
    }

    /// Waits for a window's first frame, and returns the milliseconds from its being named.
    pub fn first(&mut self, number: u32) -> Outcome<f64> {
        let start = format!("{number} first ");
        let line = self.until(&format!("the first frame of {number}"), |line| {
            line.starts_with(&start)
        })?;
        line[start.len()..]
            .parse()
            .map_err(|_| format!("{line:?} names no time"))
    }

    /// Whether the last state of a window has this word in it.
    pub fn is(&self, number: u32, word: &str) -> bool {
        let state = self.states.get(&number).map_or("", String::as_str);
        state.split(' ').any(|one| one == word)
    }

    /// What the last state of a window says of this.
    pub fn told(&self, number: u32, of: &str) -> Option<&str> {
        let mut words = self.states.get(&number)?.split(' ');
        words.find_map(|word| word.strip_prefix(of)?.strip_prefix('='))
    }

    /// The windows whose last state has this word in it.
    pub fn those(&self, word: &str) -> Vec<u32> {
        let of = |number: &&u32| self.is(**number, word);
        self.states.keys().filter(of).copied().collect()
    }

    pub fn focused(&self) -> Vec<u32> {
        self.those("focused=1")
    }

    /// The system's window of this number.
    pub fn window(&self, number: u32) -> Outcome<HWND> {
        window_of(self.process, &format!("Window {number}"))
            .ok_or_else(|| format!("there is no window {number}"))
    }

    /// Which of the example's windows are shown.
    pub fn shown(&self) -> Vec<u32> {
        let shown = |number: &u32| {
            self.window(*number)
                // SAFETY: a question about a window by its number.
                .is_ok_and(|hwnd| unsafe { IsWindowVisible(hwnd) } != 0)
        };
        (0..COLOURS.len() as u32).filter(shown).collect()
    }

    /// Waits until exactly these windows are shown and each is seen in its colour.
    pub fn see(&mut self, what: &str, numbers: &[u32]) -> Outcome {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let mut wrong = self.shown() != numbers;
            for number in numbers {
                let seen = self.at(*number, CLEAR).and_then(colour);
                wrong |= seen != Ok(COLOURS[*number as usize]);
            }
            if !wrong {
                ok(what);
                return Ok(());
            }
            if Instant::now() > deadline {
                let seen: Vec<_> = numbers
                    .iter()
                    .map(|number| self.at(*number, CLEAR).and_then(colour))
                    .collect();
                return Err(format!(
                    "{what}: shown {:?}, not {numbers:?}; colours {seen:x?}",
                    self.shown()
                ));
            }
            pause(20);
        }
    }

    /// Requires that this window is the only one seen where the first ones stand.
    pub fn see_only(&mut self, number: u32) -> Outcome {
        for place in [(380, 100), (40, 280), (210, 285), (380, 280)] {
            let deadline = Instant::now() + Duration::from_secs(2);
            while colour(place)? != COLOURS[number as usize] {
                if Instant::now() > deadline {
                    let seen = colour(place)?;
                    return Err(format!(
                        "{seen:06x} is seen at {place:?}, not window {number}"
                    ));
                }
                pause(20);
            }
        }
        Ok(())
    }

    /// A place of a window's client area on the desktop.
    pub fn at(&self, number: u32, (x, y): (i32, i32)) -> Outcome<(i32, i32)> {
        let mut point = POINT { x, y };
        // SAFETY: fills the point given, for a window by its number.
        unsafe { ClientToScreen(self.window(number)?, &mut point) };
        Ok((point.x, point.y))
    }

    pub fn client(&self, number: u32) -> Outcome<(i32, i32)> {
        let mut area = RECT::default();
        // SAFETY: fills the rectangle given.
        unsafe { GetClientRect(self.window(number)?, &mut area) };
        Ok((area.right, area.bottom))
    }

    /// Where a window is taken hold of to be moved: its caption, or the strip it paints itself.
    pub fn grip(&self, number: u32) -> Outcome<(i32, i32)> {
        self.at(
            number,
            if self.frameless {
                (180, 20)
            } else {
                (180, -14)
            },
        )
    }

    /// Drags a window to a place of its own, so that none covers another.
    pub fn stand(&mut self, number: u32) -> Outcome {
        self.settle();
        let goal = [(30, 50), (450, 50), (870, 50), (30, 400), (450, 400)][number as usize];
        self.bring(number, goal)?;
        self.settle();
        Ok(())
    }

    /// Drags a window until its page begins at this place of the desktop. A window that is busy as it is pressed is taken
    /// a step later, and stays behind by that: then it is dragged once more. It goes a long way round, because the system
    /// takes a short one for a press.
    pub fn bring(&mut self, number: u32, goal: (i32, i32)) -> Outcome {
        // The system rounds the mouse's travel in its own way.
        let there = |to: (i32, i32)| (to.0 - goal.0).abs() < 3 && (to.1 - goal.1).abs() < 3;
        let mut to = self.at(number, (0, 0))?;
        for _ in 0..3 {
            let (from, grip) = (to, self.grip(number)?);
            raise(self.window(number)?);
            point(grip.0, grip.1);
            button(true);
            let round = (grip.0 + 60, grip.1 + 60);
            glide(grip, round);
            glide(round, (grip.0 + goal.0 - from.0, grip.1 + goal.1 - from.1));
            pause(60);
            button(false);
            let deadline = Instant::now() + Duration::from_secs(1);
            to = self.at(number, (0, 0))?;
            while !there(to) && Instant::now() < deadline {
                pause(20);
                to = self.at(number, (0, 0))?;
            }
            if there(to) {
                break;
            }
        }
        if there(to) {
            ok(&format!("window {number} is dragged to {goal:?}: {to:?}"));
            return Ok(());
        }
        let grip = self.grip(number)?;
        let last = &self.said[self.said.len().saturating_sub(5)..];
        Err(format!(
            "window {number} is not dragged to {goal:?} and stands at {to:?}; {} lies at {grip:?}; last lines {last:?}",
            under(grip)
        ))
    }

    /// Presses on a window's page. The answer is what the example said of it.
    pub fn click(&mut self, number: u32) -> Outcome<String> {
        let (x, y) = self.at(number, CLEAR)?;
        point(x, y);
        button(true);
        button(false);
        self.until(&format!("a press on {number}"), |line| {
            line.contains(" press ")
        })
    }

    /// Types a key. The answer is what the example said of the text.
    pub fn typed(&mut self, key: u16) -> Outcome<String> {
        press(key, true);
        press(key, false);
        self.until("text", |line| line.contains(" text "))
    }

    /// Has window `number` change its size again and again while `held` lasts, and requires that each size is taken
    /// at once and the last one seen. The answer is how many there were and the longest any took.
    pub fn goes_on(&mut self, number: u32, held: Duration) -> Outcome<(usize, Duration)> {
        let (began, before, mut longest) = (Instant::now(), self.sizes, Duration::ZERO);
        let mut wide = 0;
        while began.elapsed() < held {
            self.sizes += 1;
            wide = 371 + self.sizes % 30;
            let asked = Instant::now();
            self.tell(&format!("{number} size {wide} {}", SIZE.1))?;
            let taken = format!("{number} state size={wide}x{}", SIZE.1);
            self.until(&format!("the size {wide} of window {number}"), |line| {
                line.starts_with(&taken)
            })?;
            longest = longest.max(asked.elapsed());
        }
        // Its right side is where a window of the first size had nothing.
        let edge = self.at(number, (wide - 5, 180))?;
        let deadline = Instant::now() + Duration::from_millis(500);
        while colour(edge)? != COLOURS[number as usize] {
            if Instant::now() > deadline {
                return Err(format!(
                    "window {number} took its last size and is not drawn"
                ));
            }
            pause(5);
        }
        Ok(((self.sizes - before) as usize, longest))
    }

    /// How many frames were presented so far, of all windows.
    pub fn presented(&self) -> usize {
        self.frames.lock().unwrap().len()
    }

    /// How many frames a window that spins draws in a second, in the least of so many.
    pub fn pace(&mut self, number: u32, seconds: usize) -> Outcome<u32> {
        // What waits to be read was said before now, and the second under way began before.
        while self.take(Duration::ZERO).is_some() {}
        let start = format!("{number} pace ");
        let mut least = u32::MAX;
        for second in 0..=seconds {
            let line = self.until(&format!("a second of window {number}"), |line| {
                line.starts_with(&start)
            })?;
            let frames = line[start.len()..]
                .parse()
                .map_err(|_| format!("{line:?} counts no frames"))?;
            if second > 0 {
                least = least.min(frames);
            }
        }
        Ok(least)
    }

    /// How many frames a second the only window that spins draws in the two after `from`, and the longest it waits for
    /// one. A frame does not say whose it is, so the others are still.
    pub fn spins(&mut self, from: Instant) -> (f64, Duration) {
        let to = from + Duration::from_secs(2);
        while Instant::now() < to {
            self.take(Duration::from_millis(5));
        }
        let frames = self.frames.lock().unwrap();
        let within = frames.iter().filter(|at| (from..to).contains(at));
        let (mut count, mut last, mut longest) = (0, from, Duration::ZERO);
        for at in within {
            count += 1;
            longest = longest.max(*at - last);
            last = *at;
        }
        (f64::from(count) / 2., longest.max(to - last))
    }

    /// Does what `during` does while the system holds the loop for window `held`, in each way there is.
    pub fn holds(
        &mut self,
        held: u32,
        mut during: impl FnMut(&mut Self, &str, Instant) -> Outcome,
    ) -> Outcome {
        let grip = self.grip(held)?;
        point(grip.0, grip.1);
        let now = Instant::now();
        button(true);
        let still = during(self, "pressed on its caption and not moved", now);
        let hand = Restless::new(move |turn| {
            let step = (turn % 60) as i32;
            send(&[placed(grip.0 + step.min(60 - step), grip.1)]);
        });
        let dragged = during(self, "dragged by a hand that never rests", Instant::now());
        let moves = self.in_hand(held, GUI_INMOVESIZE);
        drop(hand);
        point(grip.0, grip.1);
        button(false);
        still?;
        dragged?;
        check(moves?, "the system was moving it")?;
        self.settle();
        if !self.frameless {
            let close = self.at(held, (self.client(held)?.0 - 18, -14))?;
            point(close.0, close.1);
            let now = Instant::now();
            button(true);
            let pressed = during(self, "held down by its close button", now);
            glide(close, self.at(held, CLEAR)?);
            button(false);
            pressed?;
            self.settle();
        }
        let now = Instant::now();
        press(ALT, true);
        press(SPACE, true);
        press(SPACE, false);
        press(ALT, false);
        pause(200);
        let menu = during(self, "showing its menu", now);
        let shows = self.in_hand(held, GUI_INMENUMODE);
        // The first press closes the menu and leaves the keyboard with the caption.
        for _ in 0..2 {
            press(ESCAPE, true);
            press(ESCAPE, false);
        }
        menu?;
        check(shows?, "the system was showing it")?;
        self.settle();
        check(
            !self.in_hand(held, GUI_INMOVESIZE | GUI_INMENUMODE)?,
            "and holds the loop no longer",
        )
    }

    /// Whether the system does this with a window now.
    pub fn in_hand(&self, number: u32, what: u32) -> Outcome<bool> {
        let window = self.window(number)?;
        // SAFETY: questions about a window and its thread by their numbers, filling a structure whose size is set.
        unsafe {
            let mut info: GUITHREADINFO = zeroed();
            info.cbSize = size_of::<GUITHREADINFO>() as u32;
            GetGUIThreadInfo(GetWindowThreadProcessId(window, null_mut()), &mut info);
            Ok(info.flags & what != 0)
        }
    }

    /// Closes a window as a person does: by its close button, or by the keyboard where it has none.
    pub fn dismiss(&mut self, number: u32) -> Outcome {
        if self.frameless {
            self.click(number)?;
            press(ALT, true);
            press(F4, true);
            press(F4, false);
            press(ALT, false);
        } else {
            let close = self.at(number, (self.client(number)?.0 - 18, -14))?;
            point(close.0, close.1);
            button(true);
            button(false);
        }
        let asked = format!("{number} asked");
        self.until(&format!("window {number} is asked"), |line| line == asked)?;
        Ok(())
    }

    /// The process's own time at work in a second in which nothing happens, in milliseconds.
    pub fn rest(&mut self) -> Outcome<f64> {
        use std::os::windows::io::AsRawHandle as _;
        use windows_sys::Win32::System::Threading::GetProcessTimes;
        let handle = self.child.as_raw_handle();
        let spent = || {
            // SAFETY: fills the four times given, for a process this one started.
            let (kernel, user) = unsafe {
                let (mut a, mut b, mut kernel, mut user) = (zeroed(), zeroed(), zeroed(), zeroed());
                GetProcessTimes(handle, &mut a, &mut b, &mut kernel, &mut user);
                (kernel, user)
            };
            let ticks = |time: windows_sys::Win32::Foundation::FILETIME| {
                (u64::from(time.dwHighDateTime) << 32) + u64::from(time.dwLowDateTime)
            };
            ticks(kernel) + ticks(user)
        };
        self.settle();
        let (before, frames) = (spent(), self.presented());
        // The system counts this time in steps of 16 ms, and one of them says nothing yet.
        let seconds = 6;
        pause(seconds * 1000);
        if self.presented() != frames {
            return Err("a frame was presented at rest".into());
        }
        Ok((spent() - before) as f64 / 10_000. / seconds as f64)
    }

    /// Waits for the example to end by itself.
    pub fn ended(&mut self) -> Outcome {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => return Err(format!("the example ended with {status}")),
                Ok(None) if Instant::now() < deadline => pause(20),
                Ok(None) => return Err("the example did not end with its last window".into()),
                Err(error) => return Err(error.to_string()),
            }
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The top-level window of a process with this title, shown or not.
pub fn window_of(process: u32, title: &str) -> Option<HWND> {
    pub struct Search {
        process: u32,
        title: Vec<u16>,
        found: Option<HWND>,
    }
    unsafe extern "system" fn each(hwnd: HWND, search: LPARAM) -> i32 {
        // SAFETY: the system passes a window and the pointer `window_of` gave, alive through the call.
        unsafe {
            let search = &mut *(search as *mut Search);
            let mut owner = 0;
            GetWindowThreadProcessId(hwnd, &mut owner);
            let mut title = [0u16; 64];
            let length = GetWindowTextW(hwnd, title.as_mut_ptr(), 64).max(0) as usize;
            if owner == search.process && title[..length] == search.title[..] {
                search.found = Some(hwnd);
                return 0;
            }
        }
        1
    }
    let mut search = Search {
        process,
        title: title.encode_utf16().collect(),
        found: None,
    };
    // SAFETY: the callback borrows `search` only during the call.
    unsafe { EnumWindows(Some(each), &raw mut search as LPARAM) };
    search.found
}
