//! Drive the `windows` example on Windows; see docs/development.md.
//!
//! The counterpart of `bench/windows.py`: the example names several windows from its state (D-0050) and is told on
//! its standard input which. The mouse and the keyboard are driven through the system's own input queue, the example
//! says on its standard output which window they reached, and what a window shows is read off the screen: each has a
//! colour of its own. Run it on the desktop a person is signed in to:
//! `windows-probe path\to\windows.exe [software|gl|vulkan] [frameless] [one] [times]`, with the example built with
//! `--features frame-metrics`, so that it names on its standard error every device it opens and every frame it
//! presents. `one` stops after the first of three runs: a window alone, several, and several that lose their device.
//! `times` is how often a window is shown again to see it appear, ten if it is left out.
//!
//! A desktop can be set to drag an outline of a window rather than the window, and then draws in no window until the
//! outline is let go. For as long as the probe runs the window itself is dragged; the setting is put back at the end
//! and never saved. What such a desktop still allows, that every window goes on while a menu is open, is a check of
//! its own.

#[cfg(not(windows))]
fn main() {
    eprintln!("windows-probe drives Win32 windows and runs on Windows only");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let Some((binary, words)) = words.split_first() else {
        eprintln!(
            "usage: windows-probe path\\to\\windows.exe [software|gl|vulkan] [frameless] [one] [times]"
        );
        std::process::exit(2);
    };
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    if let Err(error) = probe::all(binary, &words) {
        println!("FAILED {error}");
        std::process::exit(1);
    }
    println!("windows: every window answered for itself");
}

#[cfg(windows)]
mod probe {
    use std::{
        collections::BTreeMap,
        io::{BufRead as _, BufReader, Write as _},
        mem::{size_of, zeroed},
        process::{Child, ChildStdin, Command, Stdio},
        ptr::null_mut,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
            mpsc::{Receiver, channel},
        },
        thread::JoinHandle,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, ClientToScreen,
            CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject,
            GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
                KEYEVENTF_SCANCODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
                MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput,
            },
            WindowsAndMessaging::{
                CURSORINFO, EnumWindows, GUI_INMENUMODE, GUI_INMOVESIZE, GUITHREADINFO,
                GetClientRect, GetCursorInfo, GetGUIThreadInfo, GetSystemMetrics, GetWindowTextW,
                GetWindowThreadProcessId, IDC_ARROW, IDC_SIZEWE, IsWindowVisible, LoadCursorW,
                PostMessageW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
                SM_YVIRTUALSCREEN, SPI_GETANIMATION, SPI_GETDRAGFULLWINDOWS,
                SPI_SETDRAGFULLWINDOWS, SW_RESTORE, ShowWindow, SystemParametersInfoW, WM_CLOSE,
            },
        },
    };

    type Outcome<T = ()> = Result<T, String>;

    /// By number, as the example paints them.
    const COLOURS: [u32; 6] = [0x203040, 0x703020, 0x207030, 0x602070, 0x707020, 0x207070];
    const SIZE: (i32, i32) = (360, 240);
    /// A place of a page away from its text, its buttons and its edges.
    const CLEAR: (i32, i32) = (300, 200);
    const KEY_A: u16 = 0x1E;
    const KEY_B: u16 = 0x30;
    const ALT: u16 = 0x38;
    const F4: u16 = 0x3E;
    const SPACE: u16 = 0x39;
    const ESCAPE: u16 = 0x01;
    /// A button of the mouse that goes down and up.
    const PRESSED: [INPUT; 2] = [
        mouse(MOUSEEVENTF_LEFTDOWN, 0, 0),
        mouse(MOUSEEVENTF_LEFTUP, 0, 0),
    ];
    /// Nothing a person waits for may take longer.
    const LIMIT: Duration = Duration::from_millis(100);

    /// The example, what it said last of each window, and what it named on its standard error.
    struct App {
        child: Child,
        input: ChildStdin,
        lines: Receiver<String>,
        /// The last state of each window, by its number.
        states: BTreeMap<u32, String>,
        said: Vec<String>,
        devices: Arc<AtomicUsize>,
        /// When each frame was presented, of whichever window.
        frames: Arc<Mutex<Vec<Instant>>>,
        frameless: bool,
        /// How many sizes a window was given by [`App::goes_on`]: no two in a row are the same.
        sizes: i32,
    }

    impl App {
        fn start(binary: &str, words: &[&str], loses: Option<u32>) -> Outcome<Self> {
            let loses = loses.map(|frame| ("XEN_LOSE_DEVICE", frame.to_string()));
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

        fn tell(&mut self, line: &str) -> Outcome {
            writeln!(self.input, "{line}")
                .and_then(|()| self.input.flush())
                .map_err(|error| format!("telling {line:?}: {error}"))
        }

        /// One more line, or `None` when none came in time.
        fn take(&mut self, timeout: Duration) -> Option<String> {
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
        fn until(&mut self, what: &str, holds: impl Fn(&str) -> bool) -> Outcome<String> {
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                match self.take(left).filter(|_| !left.is_zero()) {
                    Some(line) if holds(&line) => return Ok(line),
                    Some(_) => {}
                    None => {
                        let last = &self.said[self.said.len().saturating_sub(5)..];
                        return Err(format!("{what}: not reported; last lines {last:?}"));
                    }
                }
            }
        }

        /// Reads until nothing is said for a while, and returns what was.
        fn settle(&mut self) -> Vec<String> {
            let start = self.said.len();
            while self.take(Duration::from_millis(300)).is_some() {}
            self.said[start..].to_vec()
        }

        /// Waits for a window's first frame, and returns the milliseconds from its being named.
        fn first(&mut self, number: u32) -> Outcome<f64> {
            let start = format!("{number} first ");
            let line = self.until(&format!("the first frame of {number}"), |line| {
                line.starts_with(&start)
            })?;
            line[start.len()..]
                .parse()
                .map_err(|_| format!("{line:?} names no time"))
        }

        /// Whether the last state of a window has this word in it.
        fn is(&self, number: u32, word: &str) -> bool {
            let state = self.states.get(&number).map_or("", String::as_str);
            state.split(' ').any(|one| one == word)
        }

        fn focused(&self) -> Vec<u32> {
            let of = |number: &&u32| self.is(**number, "focused=1");
            self.states.keys().filter(of).copied().collect()
        }

        /// The system's window of this number.
        fn window(&self, number: u32) -> Outcome<HWND> {
            window_of(self.child.id(), &format!("Window {number}"))
                .ok_or_else(|| format!("there is no window {number}"))
        }

        /// Which of the example's windows are shown.
        fn shown(&self) -> Vec<u32> {
            let shown = |number: &u32| {
                self.window(*number)
                    // SAFETY: a question about a window by its number.
                    .is_ok_and(|hwnd| unsafe { IsWindowVisible(hwnd) } != 0)
            };
            (0..COLOURS.len() as u32).filter(shown).collect()
        }

        /// Waits until exactly these windows are shown and each is seen in its colour.
        fn see(&mut self, what: &str, numbers: &[u32]) -> Outcome {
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
        fn see_only(&mut self, number: u32) -> Outcome {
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
        fn at(&self, number: u32, (x, y): (i32, i32)) -> Outcome<(i32, i32)> {
            let mut point = POINT { x, y };
            // SAFETY: fills the point given, for a window by its number.
            unsafe { ClientToScreen(self.window(number)?, &mut point) };
            Ok((point.x, point.y))
        }

        fn client(&self, number: u32) -> Outcome<(i32, i32)> {
            let mut area = RECT::default();
            // SAFETY: fills the rectangle given.
            unsafe { GetClientRect(self.window(number)?, &mut area) };
            Ok((area.right, area.bottom))
        }

        /// Where a window is taken hold of to be moved: its caption, or the strip it paints itself.
        fn grip(&self, number: u32) -> Outcome<(i32, i32)> {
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
        fn stand(&mut self, number: u32) -> Outcome {
            self.settle();
            let goal = [(30, 50), (450, 50), (870, 50), (30, 400), (450, 400)][number as usize];
            self.bring(number, goal)?;
            self.settle();
            Ok(())
        }

        /// Drags a window until its page begins at this place of the desktop.
        fn bring(&mut self, number: u32, goal: (i32, i32)) -> Outcome {
            let from = self.at(number, (0, 0))?;
            let grip = self.grip(number)?;
            point(grip.0, grip.1);
            button(true);
            glide(grip, (grip.0 + goal.0 - from.0, grip.1 + goal.1 - from.1));
            pause(60);
            button(false);
            pause(100);
            let to = self.at(number, (0, 0))?;
            // The system rounds the mouse's travel in its own way.
            check(
                (to.0 - goal.0).abs() < 3 && (to.1 - goal.1).abs() < 3,
                &format!("window {number} is dragged to {goal:?}: {to:?}"),
            )
        }

        /// Presses on a window's page. The answer is what the example said of it.
        fn click(&mut self, number: u32) -> Outcome<String> {
            let (x, y) = self.at(number, CLEAR)?;
            point(x, y);
            button(true);
            button(false);
            self.until(&format!("a press on {number}"), |line| {
                line.contains(" press ")
            })
        }

        /// Types a key. The answer is what the example said of the text.
        fn typed(&mut self, key: u16) -> Outcome<String> {
            press(key, true);
            press(key, false);
            self.until("text", |line| line.contains(" text "))
        }

        /// Has window `number` change its size again and again while `held` lasts, and requires that each size is taken
        /// at once and the last one seen. The answer is how many there were and the longest any took.
        fn goes_on(&mut self, number: u32, held: Duration) -> Outcome<(usize, Duration)> {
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
        fn presented(&self) -> usize {
            self.frames.lock().unwrap().len()
        }

        /// How many frames a window that spins draws in a second, in the least of so many.
        fn pace(&mut self, number: u32, seconds: usize) -> Outcome<u32> {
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
        fn spins(&mut self, from: Instant) -> (f64, Duration) {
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
        fn holds(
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
        fn in_hand(&self, number: u32, what: u32) -> Outcome<bool> {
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
        fn dismiss(&mut self, number: u32) -> Outcome {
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
        fn rest(&mut self) -> Outcome<f64> {
            use std::os::windows::io::AsRawHandle as _;
            use windows_sys::Win32::System::Threading::GetProcessTimes;
            let handle = self.child.as_raw_handle();
            let spent = || {
                // SAFETY: fills the four times given, for a process this one started.
                let (kernel, user) = unsafe {
                    let (mut a, mut b, mut kernel, mut user) =
                        (zeroed(), zeroed(), zeroed(), zeroed());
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
            pause(1500);
            if self.presented() != frames {
                return Err("a frame was presented at rest".into());
            }
            Ok((spent() - before) as f64 / 10_000. / 1.5)
        }

        /// Waits for the example to end by itself.
        fn ended(&mut self) -> Outcome {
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

    /// Has a window be dragged with its contents, and puts back at the end what the desktop did before.
    struct Dragged(i32);

    impl Dragged {
        fn whole() -> Self {
            let mut before = 0i32;
            // SAFETY: fills the number given, then sets the same for this session, saving nothing.
            unsafe {
                SystemParametersInfoW(SPI_GETDRAGFULLWINDOWS, 0, (&raw mut before).cast(), 0);
                SystemParametersInfoW(SPI_SETDRAGFULLWINDOWS, 1, null_mut(), 0);
            }
            println!("     the desktop drags windows whole for this run; before: {before}");
            Self(before)
        }
    }

    impl Drop for Dragged {
        fn drop(&mut self) {
            // SAFETY: as above.
            unsafe { SystemParametersInfoW(SPI_SETDRAGFULLWINDOWS, self.0 as u32, null_mut(), 0) };
        }
    }

    /// Does something again and again, a millisecond apart, until it is dropped.
    struct Restless {
        over: Arc<AtomicBool>,
        hand: Option<JoinHandle<()>>,
    }

    impl Restless {
        fn new(act: impl Fn(u32) + Send + 'static) -> Self {
            let over = Arc::new(AtomicBool::new(false));
            let stop = over.clone();
            let hand = std::thread::spawn(move || {
                for turn in 0.. {
                    if stop.load(Relaxed) {
                        break;
                    }
                    act(turn);
                    pause(1);
                }
            });
            Self {
                over,
                hand: Some(hand),
            }
        }
    }

    impl Drop for Restless {
        fn drop(&mut self) {
            self.over.store(true, Relaxed);
            if let Some(hand) = self.hand.take() {
                let _ = hand.join();
            }
        }
    }

    fn pause(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    /// The top-level window of a process with this title, shown or not.
    fn window_of(process: u32, title: &str) -> Option<HWND> {
        struct Search {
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

    /// Puts these in the system's input queue, with nothing between them.
    fn send(inputs: &[INPUT]) {
        // SAFETY: so many inputs, alive through the call, of the size given.
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<INPUT>() as i32,
            )
        };
    }

    const fn mouse(flags: u32, x: i32, y: i32) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: x,
                    dy: y,
                    mouseData: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    /// Moves the mouse to a place on the desktop, in pixels.
    fn point(x: i32, y: i32) {
        send(&[placed(x, y)]);
        pause(15);
    }

    /// The mouse coming to a place on the desktop.
    fn placed(x: i32, y: i32) -> INPUT {
        // SAFETY: questions about the desktop.
        let (left, top, width, height) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        };
        // The system takes a place as a fraction of the desktop, in 65536ths.
        let part = |at: i32, from: i32, span: i32| {
            ((i64::from(at - from) * 65536 + i64::from(span) / 2) / i64::from(span.max(1))) as i32
        };
        mouse(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            part(x, left, width),
            part(y, top, height),
        )
    }

    /// Moves the mouse from one place to another as a hand does.
    fn glide(from: (i32, i32), to: (i32, i32)) {
        for step in 1..=10 {
            point(
                from.0 + (to.0 - from.0) * step / 10,
                from.1 + (to.1 - from.1) * step / 10,
            );
        }
    }

    fn button(down: bool) {
        let flags = if down {
            MOUSEEVENTF_LEFTDOWN
        } else {
            MOUSEEVENTF_LEFTUP
        };
        send(&[mouse(flags, 0, 0)]);
        pause(15);
    }

    fn press(scan: u16, down: bool) {
        send(&[key(scan, down)]);
        pause(15);
    }

    /// A key by its scan code.
    fn key(scan: u16, down: bool) -> INPUT {
        let up = if down { 0 } else { KEYEVENTF_KEYUP };
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: scan,
                    dwFlags: KEYEVENTF_SCANCODE | up,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    /// Whether the mouse has this one of the system's cursors.
    fn has_cursor(name: windows_sys::core::PCWSTR) -> bool {
        // SAFETY: fills the structure given, whose size is set, and names one of the system's own cursors.
        unsafe {
            let mut info: CURSORINFO = zeroed();
            info.cbSize = size_of::<CURSORINFO>() as u32;
            GetCursorInfo(&mut info);
            info.hCursor == LoadCursorW(null_mut(), name)
        }
    }

    fn colour(at: (i32, i32)) -> Outcome<u32> {
        Ok(pixels((at.0, at.1, 1, 1))?[0])
    }

    /// The pixels the screen shows in an area of the desktop, a row after another, without the pointer.
    fn pixels((x, y, width, height): (i32, i32, i32, i32)) -> Outcome<Vec<u32>> {
        let mut pixels = vec![0u32; (width * height) as usize];
        // SAFETY: every object made here is released here; the buffer holds `width * height` pixels of 32 bits,
        // which is what the header asks for.
        let read = unsafe {
            let screen = GetDC(null_mut());
            let memory = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let previous = SelectObject(memory, bitmap);
            let rule = SRCCOPY | CAPTUREBLT;
            let copied = BitBlt(memory, 0, 0, width, height, screen, x, y, rule);
            SelectObject(memory, previous);
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative: the first row is the top one.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..zeroed()
            };
            let into = pixels.as_mut_ptr().cast();
            let rows = GetDIBits(
                memory,
                bitmap,
                0,
                height as u32,
                into,
                &mut info,
                DIB_RGB_COLORS,
            );
            DeleteObject(bitmap);
            DeleteDC(memory);
            ReleaseDC(null_mut(), screen);
            copied != 0 && rows == height
        };
        if !read {
            return Err("the screen could not be read".into());
        }
        // The top byte is not a colour.
        for pixel in &mut pixels {
            *pixel &= 0xff_ffff;
        }
        Ok(pixels)
    }

    fn ok(what: &str) {
        println!("ok   {what}");
    }

    fn check(holds: bool, what: &str) -> Outcome {
        if holds {
            ok(what);
            Ok(())
        } else {
            Err(what.to_owned())
        }
    }

    /// Whether the desktop animates a window that opens: then what is seen first is a picture of it on its way.
    fn animated() -> bool {
        #[repr(C)]
        struct Info {
            size: u32,
            on: i32,
        }
        let mut info = Info {
            size: size_of::<Info>() as u32,
            on: 0,
        };
        // SAFETY: fills the structure given, whose size is set.
        unsafe { SystemParametersInfoW(SPI_GETANIMATION, info.size, (&raw mut info).cast(), 0) };
        info.on != 0
    }

    /// How much of two pictures differs, from 0 to 1. Something faint over a window, such as what the desktop offered it
    /// and is taking away, is no difference.
    fn apart(one: &[u32], other: &[u32]) -> f64 {
        let differ = |(one, other): &(&u32, &u32)| {
            let channel = |of: u32, shift: u32| (of >> shift & 255) as i32;
            let mut channels = [0, 8, 16].into_iter();
            channels.any(|shift| (channel(**one, shift) - channel(**other, shift)).abs() > 12)
        };
        one.iter().zip(other).filter(differ).count() as f64 / one.len() as f64
    }

    fn alike(one: &[u32], other: &[u32]) -> bool {
        apart(one, other) < 0.01
    }

    /// Names window 2 in this way `count` times, each time after `before`, and looks at its place on the screen
    /// meanwhile. The answer is how often the first thing seen of it was the finished window, and the milliseconds to
    /// its first frame as the example counts them and to its being seen.
    fn appears(app: &mut App, before: &str, count: usize) -> Outcome<(usize, Vec<f64>, Vec<f64>)> {
        let (mut finished, mut first, mut seen) = (0, Vec::new(), Vec::new());
        app.settle();
        // Beside the buttons of its caption the desktop would lay what it offers a window over it.
        let clear = app.at(2, CLEAR)?;
        point(clear.0, clear.1);
        // Its rounded corners show some of what is behind it.
        let corner = app.at(2, (10, 10))?;
        let area = (corner.0, corner.1, SIZE.0 - 20, SIZE.1 - 20);
        let done = pixels(area)?;
        for _ in 0..count {
            app.tell(before)?;
            app.settle();
            let without = pixels(area)?;
            if alike(&without, &done) {
                return Err(format!("window 2 is still seen after {before:?}"));
            }
            let named = Instant::now();
            app.tell("show 2")?;
            if before.starts_with("drop") {
                // It opens where the system puts a new one, which says nothing of this place.
                first.push(app.first(2)?);
                let deadline = Instant::now() + Duration::from_secs(2);
                let clear = app.at(2, CLEAR)?;
                while colour(clear)? != COLOURS[2] && Instant::now() < deadline {}
                seen.push(named.elapsed().as_secs_f64() * 1000.);
                app.settle();
                continue;
            }
            let picture = loop {
                // What is behind it may change meanwhile, but not all of it.
                let picture = pixels(area)?;
                if apart(&picture, &without) > 0.5 {
                    break picture;
                }
                if named.elapsed() > Duration::from_secs(2) {
                    return Err("window 2 was named and is not seen".into());
                }
            };
            seen.push(named.elapsed().as_secs_f64() * 1000.);
            if alike(&picture, &done) {
                finished += 1;
            } else {
                let middle = picture[picture.len() / 2 + area.2 as usize / 2];
                println!("     seen before it was finished: {middle:06x} in its middle");
            }
            first.push(app.first(2)?);
            app.settle();
            if !alike(&pixels(area)?, &done) {
                return Err("window 2 came back looking otherwise".into());
            }
        }
        Ok((finished, first, seen))
    }

    fn milliseconds(time: Duration) -> f64 {
        time.as_secs_f64() * 1000.
    }

    fn middle(mut values: Vec<f64>) -> String {
        values.sort_by(f64::total_cmp);
        let last = values.last().copied().unwrap_or_default();
        format!("{:.1} ms, at most {last:.1}", values[values.len() / 2])
    }

    /// One window that always has something new to show, whatever the system holds the loop for, until its person closes
    /// it.
    fn alone(binary: &str, words: &[&str]) -> Outcome {
        let mut app = App::start(binary, words, None)?;
        app.first(0)?;
        app.stand(0)?;
        app.tell("0 spin on")?;
        pause(300);
        let (free, longest) = app.spins(Instant::now());
        println!(
            "     a window alone: {free:.0} frames a second, {:.0} ms apart at most",
            milliseconds(longest)
        );
        let mut late = Vec::new();
        app.holds(0, |app, held, from| {
            let (pace, longest) = app.spins(from);
            println!(
                "     {held}: {pace:.0} frames a second, {:.0} ms apart at most",
                milliseconds(longest)
            );
            if longest >= LIMIT {
                late.push(format!("{held}: {:.0} ms", milliseconds(longest)));
            }
            Ok(())
        })?;
        check(
            late.is_empty(),
            &format!("a window alone goes on while the system holds the loop {late:?}"),
        )?;
        app.tell("0 spin off")?;
        app.settle();
        app.dismiss(0)?;
        app.ended()?;
        ok("and the run ends as it is closed");
        Ok(())
    }

    /// Windows whose device is lost with a frame of one of them.
    fn lost(binary: &str, words: &[&str]) -> Outcome {
        let mut app = App::start(binary, words, Some(60))?;
        app.first(0)?;
        app.stand(0)?;
        app.tell("show 1")?;
        app.first(1)?;
        app.stand(1)?;
        app.tell("ready 2")?;
        app.settle();
        app.tell("0 spin on")?;
        app.tell("1 spin on")?;
        app.until("the renderer after the device was lost", |line| {
            line.starts_with("renderer")
        })?;
        let paces = (app.pace(0, 1)?, app.pace(1, 1)?);
        println!(
            "     after the device was lost: {} and {} frames a second",
            paces.0, paces.1
        );
        app.tell("0 spin off")?;
        app.tell("1 spin off")?;
        app.tell("show 2")?;
        app.first(2)?;
        app.stand(2)?;
        app.see("windows whose device was lost are seen", &[0, 1, 2])?;
        for number in [0, 1, 2] {
            let pressed = app.click(number)?.starts_with(&format!("{number} press "));
            let typed = app.typed(KEY_A)? == format!("{number} text \"a\"");
            check(pressed && typed, &format!("window {number} is heard"))?;
        }
        app.settle();
        let devices = app.devices.load(Relaxed);
        let renderer = app.said.iter().filter(|line| line.starts_with("renderer"));
        let renderer: Vec<_> = renderer.map(String::as_str).collect();
        println!("     {}; devices opened: {devices}", renderer.join("; "));
        check(devices == 2, "one device took the place of the one lost")?;
        for number in [0, 1, 2] {
            app.dismiss(number)?;
        }
        app.ended()
    }

    /// One run from its first window to its last.
    fn scenario(binary: &str, words: &[&str], count: usize) -> Outcome {
        let mut app = App::start(binary, words, None)?;
        let mut first = vec![(0, app.first(0)?)];
        app.settle();
        check(app.is(0, "windows=1"), "the host opens free windows")?;
        app.stand(0)?;
        app.see("the first window is seen", &[0])?;

        // A window is named: it opens, with a size, a scene and a focus of its own.
        app.tell("show 1")?;
        first.push((1, app.first(1)?));
        app.settle();
        check(app.is(1, "size=360x240"), "a second window has its size")?;
        app.stand(1)?;
        app.see("both are seen", &[0, 1])?;

        // What a person does reaches the window it was done to; what they share is one.
        check(app.click(0)? == "0 press 1", "a press reaches the first")?;
        app.settle();
        check(app.focused() == [0], "and brings it the keyboard")?;
        check(app.typed(KEY_A)? == "0 text \"a\"", "where a key is typed")?;
        app.settle();
        check(app.click(1)? == "1 press 2", "a press reaches the second")?;
        app.settle();
        check(app.focused() == [1], "and brings it the keyboard")?;
        let told = |line: &str| app.said.iter().rposition(|said| said.starts_with(line));
        let (lost, gained) = (
            told("0 state size=360x240 focused=0"),
            told("1 state size=360x240 focused=1"),
        );
        check(
            lost.is_some() && lost < gained,
            "the first is told it lost it before the second is told it has it",
        )?;
        check(app.typed(KEY_B)? == "1 text \"b\"", "where a key is typed")?;
        app.settle();
        app.click(0)?;
        check(app.typed(KEY_B)? == "0 text \"ab\"", "each keeps its text")?;

        // A press that began in one belongs to it wherever it is let go, and the pointer has each window's own shape.
        let (from, to) = (app.at(0, CLEAR)?, app.at(1, CLEAR)?);
        app.settle();
        point(from.0, from.1);
        button(true);
        glide(from, to);
        button(false);
        let said = app.settle();
        check(
            !said.iter().any(|line| line.contains(" press ")),
            "a press let go over another window is a press on neither",
        )?;
        let edge = app.at(0, (3, 180))?;
        point(edge.0, edge.1);
        pause(60);
        check(has_cursor(IDC_SIZEWE), "an edge of one has its cursor")?;
        point(to.0, to.1);
        pause(60);
        check(has_cursor(IDC_ARROW), "and the page of the other its own")?;

        // What is asked of one is not the other's.
        app.tell("1 size 420 300")?;
        app.until("the size of 1", |line| {
            line.starts_with("1 state size=420x300")
        })?;
        app.settle();
        check(
            app.client(1)? == (420, 300) && app.client(0)? == SIZE,
            "a size asked of one is not the other's",
        )?;
        app.tell("1 size 360 240")?;
        for (word, state) in [("maximize", "maximized"), ("fullscreen", "fullscreen")] {
            app.tell(&format!("1 {word} on"))?;
            app.settle();
            let (on, off) = (format!("{state}=1"), format!("{state}=0"));
            let alone = app.is(1, &on) && app.is(0, &off);
            app.tell(&format!("1 {word} off"))?;
            app.settle();
            check(
                alone && app.is(1, &off) && app.is(1, "size=360x240"),
                &format!("one is {state} and a window again, the other neither"),
            )?;
        }
        app.see("both are where they were", &[0, 1])?;
        app.tell("0 focus")?;
        app.settle();
        check(
            app.focused() == [0],
            "the keyboard goes where it is asked to",
        )?;

        // One made ready is not seen, and appears finished.
        app.tell("ready 2")?;
        app.settle();
        check(app.window(2).is_ok(), "a window is made ready")?;
        app.see("and is not seen", &[0, 1])?;
        for asked in [
            "maximize on",
            "maximize off",
            "fullscreen on",
            "fullscreen off",
            "minimize",
            "focus",
        ] {
            app.tell(&format!("2 {asked}"))?;
        }
        app.settle();
        app.see("nor whatever is asked of it", &[0, 1])?;
        check(app.focused() == [0], "and it takes no keyboard")?;
        app.tell("show 2")?;
        first.push((2, app.first(2)?));
        app.stand(2)?;
        app.see("then it is", &[0, 1, 2])?;
        let (finished, took, seen) = appears(&mut app, "ready 2", count)?;
        println!(
            "     hidden and shown again: a first frame in {}; seen in {}",
            middle(took),
            middle(seen)
        );
        if animated() {
            println!("skip the desktop animates windows: {finished} of {count} appeared at once");
        } else {
            check(
                finished == count,
                &format!("a window that was ready appears finished: {finished} of {count}"),
            )?;
        }
        let (_, took, seen) = appears(&mut app, "drop 2", count)?;
        println!(
            "     closed and opened again: a first frame in {}; seen in {}",
            middle(took),
            middle(seen)
        );
        app.stand(2)?;

        // One no longer named goes, and nothing more is said of it.
        app.tell("drop 2")?;
        pause(50);
        app.see("one no longer named goes", &[0, 1])?;
        let late = app.settle();
        check(
            !late.iter().any(|line| line.starts_with("2 ")),
            "and nothing more is said of it",
        )?;
        for _ in 0..5 {
            app.tell("show 3")?;
            app.tell("drop 3")?;
        }
        app.settle();
        app.see("named and let go of in one breath", &[0, 1])?;
        let before = app.rest()?;
        check(
            before < 5.,
            &format!("at rest: {before:.2} ms at work in a second"),
        )?;

        // The system holds the loop for one window, and the other goes on: it is asked for one size after another, and
        // then has something new to show all the time.
        app.click(0)?;
        app.holds(0, |app, held, _| {
            let (sizes, answered) = app.goes_on(1, Duration::from_millis(700))?;
            let from = Instant::now();
            app.tell("1 spin on")?;
            let (pace, longest) = app.spins(from);
            app.tell("1 spin off")?;
            check(
                answered < LIMIT && longest < LIMIT,
                &format!(
                    "with one {held} the other goes on: {sizes} sizes, {:.0} ms at most; {pace:.0} frames a second, \
                     {:.0} ms apart at most",
                    milliseconds(answered),
                    milliseconds(longest)
                ),
            )
        })?;
        app.tell("1 size 360 240")?;
        app.settle();

        // Two that always have something new to show share the thread that draws them.
        app.tell("0 spin on")?;
        app.tell("1 spin on")?;
        let both = (app.pace(0, 2)?, app.pace(1, 2)?);
        app.tell("1 size 700 420")?;
        pause(300);
        app.bring(1, (14, 40))?;
        app.see_only(1)?;
        let covered = app.pace(1, 2)?;
        app.tell("0 minimize")?;
        pause(300);
        let minimized = app.pace(1, 2)?;
        check(
            covered.min(minimized) * 5 >= both.0.min(both.1) * 4,
            &format!(
                "frames a second: {} and {}; one alone, the other covered {covered}, minimized {minimized}",
                both.0, both.1
            ),
        )?;
        app.tell("0 spin off")?;
        app.tell("1 spin off")?;
        app.tell("1 size 360 240")?;
        pause(100);
        app.stand(1)?;
        // SAFETY: a request about a window by its number: what a press on its task bar button does.
        unsafe { ShowWindow(app.window(0)?, SW_RESTORE) };
        app.see("both are where they were", &[0, 1])?;

        // Much at once is shown as soon as one thing is, not a frame for each later.
        app.settle();
        let line = app.click(0)?;
        let count = line.rsplit(' ').next().map(str::parse::<usize>);
        let Some(Ok(count)) = count else {
            return Err(format!("{line:?} counts no presses"));
        };
        let last = format!("0 press {}", count + 30);
        app.settle();
        let before = app.presented();
        let began = Instant::now();
        send(&PRESSED.repeat(30));
        app.until("the last of many presses", |line| line == last)?;
        app.settle();
        let (frames, shown) = {
            let frames = app.frames.lock().unwrap();
            let last = frames.last().copied().unwrap_or(began);
            (frames.len() - before, last.duration_since(began))
        };
        check(
            shown < LIMIT,
            &format!(
                "30 presses at once are shown after {:.0} ms, in {frames} frames",
                milliseconds(shown)
            ),
        )?;

        // Presses that never rest in one window, each with something new to show, keep the other from nothing.
        app.tell("1 spin on")?;
        let calm = app.pace(1, 1)?;
        let before = app.presented();
        let began = Instant::now();
        let hand = Restless::new(|_| send(&PRESSED));
        let pace = app.pace(1, 1);
        drop(hand);
        let (pace, drawn) = (pace?, app.presented() - before);
        let drawn = drawn as f64 / began.elapsed().as_secs_f64();
        app.tell("1 spin off")?;
        app.settle();
        check(
            f64::from(pace) * LIMIT.as_secs_f64() >= 1.,
            &format!(
                "while presses never rest in one the other draws {pace} frames a second, {calm} otherwise; both of them \
                 {drawn:.0}"
            ),
        )?;

        // One closes in the hand that drags it.
        app.tell("show 2")?;
        app.first(2)?;
        app.stand(2)?;
        let grip = app.grip(2)?;
        point(grip.0, grip.1);
        button(true);
        glide(grip, (grip.0 - 20, grip.1 + 20));
        app.tell("drop 2")?;
        pause(300);
        let gone = app.see("one closes while it is dragged", &[0, 1]);
        button(false);
        gone?;
        app.click(0)?;
        let after = app.rest()?;
        check(
            after < 5.,
            &format!("and the loop rests as before: {after:.2} ms at work in a second"),
        )?;

        // The person closes one only if the application lets it go.
        app.tell("keep 1 on")?;
        app.click(1)?;
        let shortcut = || {
            press(ALT, true);
            press(F4, true);
            press(F4, false);
            press(ALT, false);
        };
        shortcut();
        app.until("window 1 is asked", |line| line == "1 asked")?;
        app.settle();
        app.see("one that refuses to close stays", &[0, 1])?;
        app.tell("keep 1 off")?;
        app.settle();
        shortcut();
        app.until("window 1 is asked again", |line| line == "1 asked")?;
        app.see("and goes when it does not", &[0])?;
        app.settle();
        check(
            app.click(0)?.starts_with("0 press "),
            "the other goes on as before",
        )?;

        // One is closed by its button, while the others go on.
        app.tell("show 3")?;
        first.push((3, app.first(3)?));
        app.stand(3)?;
        app.dismiss(3)?;
        app.see("one that is closed by its person goes", &[0])?;
        app.settle();

        // The window the run began with closes like any other, and the run ends with its last window.
        app.tell("show 4")?;
        first.push((4, app.first(4)?));
        app.stand(4)?;
        // SAFETY: posts to a window by its number: what the close button does.
        unsafe { PostMessageW(app.window(0)?, WM_CLOSE, 0, 0) };
        app.until("window 0 is asked", |line| line == "0 asked")?;
        app.see("the first one closes and another stays", &[4])?;
        app.settle();
        check(app.click(4)?.starts_with("4 press "), "which is pressed")?;
        check(app.typed(KEY_A)? == "4 text \"a\"", "and typed in")?;
        check(
            matches!(app.child.try_wait(), Ok(None)),
            "the run is not over",
        )?;
        app.dismiss(4)?;
        app.ended()?;
        ok("it ends as its last window is closed");

        let devices = app.devices.load(Relaxed);
        let renderer = app.said.iter().filter(|line| line.starts_with("renderer"));
        let renderer: Vec<_> = renderer.map(String::as_str).collect();
        println!("     {}; devices opened: {devices}", renderer.join("; "));
        let one = usize::from(words.first() != Some(&"software"));
        check(
            devices == one && renderer.len() == 1,
            "all windows were drawn on one device",
        )?;
        let first: Vec<_> = first
            .iter()
            .map(|(number, took)| format!("{number}:{took:.1}"))
            .collect();
        println!("     first frames, in milliseconds: {}", first.join(" "));
        Ok(())
    }

    pub fn all(binary: &str, words: &[&str]) -> Outcome {
        // SAFETY: said once, before any window: places are then in physical pixels, as the host counts them.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let times = words.iter().find_map(|word| word.parse().ok());
        let own = |word: &&&str| **word != "one" && word.parse::<usize>().is_err();
        let mut given: Vec<&str> = words.iter().filter(own).copied().collect();
        if given.first().is_none_or(|word| *word == "frameless") {
            given.insert(0, "software");
        }
        println!("== {}", given.join(" "));
        let _dragged = Dragged::whole();
        alone(binary, &given)?;
        if words.contains(&"one") {
            return Ok(());
        }
        scenario(binary, &given, times.unwrap_or(10))?;
        if given[0] == "software" {
            return Ok(());
        }
        lost(binary, &given)
    }
}
