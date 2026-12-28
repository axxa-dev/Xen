//! Drive the `front` example on Windows: a window of one program comes to the front because of what a person pressed in
//! another (D-0061); see docs/development.md.
//!
//! The counterpart of `bench/front.py`. The mouse is driven through the system's own input queue, both programs say on
//! their standard output which of their windows has the keyboard, the system is asked which window is in front, and what
//! covers what is read off the screen. The first program starts the second, has it ask something in a new window, has it
//! show one that was made ready, and has it bring forward the window it has, from behind and from the task bar. Without
//! leave nothing of the second may cover what the person is doing. Run it on the desktop a person is signed in to:
//! `front-probe path\to\front.exe [software|gl|vulkan]`.
//!
//! The hand does not rest once it has pressed: the system takes leave back as soon as the person does something else, and
//! to move the mouse is not that. For as long as the probe runs a black window lies behind the example's.

#[cfg(not(windows))]
fn main() {
    eprintln!("front-probe drives Win32 windows and runs on Windows only");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let Some((binary, words)) = words.split_first() else {
        eprintln!("usage: front-probe path\\to\\front.exe [software|gl|vulkan]");
        std::process::exit(2);
    };
    let backend = words.first().map_or("software", String::as_str);
    if let Err(error) = probe::all(binary, backend) {
        println!("FAILED {backend}: {error}");
        std::process::exit(1);
    }
    println!("front: {backend} windows come to the front by leave, and by nothing else");
}

#[cfg(windows)]
mod probe {
    use std::{
        ptr::null_mut,
        time::{Duration, Instant},
    };
    use window_probe::{
        Outcome, check,
        desktop::{Other, Restless, button, colour, placed, point, raise, send, under},
        example::App,
        pause,
    };
    use windows_sys::{
        Win32::{
            Foundation::{HWND, POINT},
            Graphics::Gdi::ClientToScreen,
            UI::{
                HiDpi::{
                    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
                },
                WindowsAndMessaging::{
                    FindWindowW, GetForegroundWindow, IsIconic, IsWindowVisible, PostMessageW,
                    SC_MINIMIZE, SC_RESTORE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
                    SetWindowPos, WM_SYSCOMMAND,
                },
            },
        },
        w,
    };

    /// A window of the example: its title, what it calls itself, and its colour.
    #[derive(Clone, Copy)]
    struct Kind(&'static str, &'static str, u32);
    const FIRST: Kind = Kind("First", "first", 0x203040);
    const SECOND: Kind = Kind("Second", "second", 0x703020);
    const QUESTION: Kind = Kind("Question", "question", 0x207030);
    const SEARCH: Kind = Kind("Search", "search", 0x205070);

    /// The height of a strip, and of a row of the first program's page.
    const ROW: i32 = 40;
    const START: i32 = 0;
    const ASK: i32 = 1;
    const SHOW: i32 = 2;
    const LEAVE: i32 = 3;
    const LOOK: i32 = 4;
    /// Where the first window stands, and where every other is put from its corner: over its right side, clear of where it
    /// is pressed.
    const CORNER: (i32, i32) = (120, 120);
    const OVER: (i32, i32) = (250, 60);
    /// A place in the strip of another window that lies beyond the first one.
    const BEYOND: (i32, i32) = (200, ROW / 2);
    /// A place of the first window that the others cover, and that is of one colour in all of them.
    const SHARED: (i32, i32) = (353, 170);

    fn window(kind: Kind) -> Option<HWND> {
        let title: Vec<u16> = kind.0.encode_utf16().chain([0]).collect();
        // SAFETY: a question about the desktop, with a name that ends and lives through the call.
        let hwnd = unsafe { FindWindowW(w!("XenWindow"), title.as_ptr()) };
        (!hwnd.is_null()).then_some(hwnd)
    }

    fn open(kind: Kind) -> Outcome<HWND> {
        window(kind).ok_or_else(|| format!("there is no window {}", kind.0))
    }

    /// A place of a window's own on the desktop.
    fn at(kind: Kind, (x, y): (i32, i32)) -> Outcome<(i32, i32)> {
        let mut place = POINT { x, y };
        // SAFETY: fills the point given, for a window by its number.
        unsafe { ClientToScreen(open(kind)?, &mut place) };
        Ok((place.x, place.y))
    }

    /// Whether the system has this window in front of all others.
    fn leads(kind: Kind) -> bool {
        // SAFETY: a question about the desktop.
        window(kind).is_some_and(|hwnd| hwnd == unsafe { GetForegroundWindow() })
    }

    /// Has a window stand there. What it covers, and what covers it, stays as it is.
    fn put(kind: Kind, (x, y): (i32, i32)) -> Outcome {
        let still = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: a request about a window by its number.
        unsafe { SetWindowPos(open(kind)?, null_mut(), x, y, 0, 0, still) };
        pause(100);
        Ok(())
    }

    /// Has a window stand over the right side of the first one, before it or behind it as it is.
    fn beside(kind: Kind) -> Outcome {
        put(kind, (CORNER.0 + OVER.0, CORNER.1 + OVER.1))
    }

    fn minimized(kind: Kind) -> Outcome<bool> {
        // SAFETY: a question about a window by its number.
        Ok(unsafe { IsIconic(open(kind)?) } != 0)
    }

    /// Puts a window in the task bar, as its button there does.
    fn minimize(kind: Kind) -> Outcome {
        // SAFETY: posts to a window by its number.
        unsafe { PostMessageW(open(kind)?, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0) };
        let deadline = Instant::now() + Duration::from_secs(3);
        while !minimized(kind)? {
            if Instant::now() > deadline {
                return Err(format!("{} does not go to the task bar", kind.0));
            }
            pause(20);
        }
        pause(200);
        Ok(())
    }

    /// A hand that goes on moving over the first program's page.
    fn moving() -> Outcome<Restless> {
        let (x, y) = at(FIRST, (60, ROW + 5 * (ROW + 8) + 4))?;
        Ok(Restless::new(move |turn| {
            let step = (turn % 20) as i32;
            send(&[placed(x + step.min(20 - step), y)]);
        }))
    }

    struct Front(App);

    impl Front {
        fn click(&mut self, place: (i32, i32)) -> Outcome {
            let (x, y) = at(FIRST, place)?;
            point(x, y);
            button(true);
            button(false);
            Ok(())
        }

        /// The person works in the first program, and nowhere else since: its strip is pressed, and then a row.
        fn press(&mut self, row: i32) -> Outcome<Restless> {
            let strip = (200, ROW / 2);
            raise(open(FIRST)?);
            self.click(strip)?;
            self.0.settle();
            if !leads(FIRST) || colour(at(FIRST, SHARED)?)? != FIRST.2 {
                return Err(format!(
                    "the first program is pressed and does not come to the front: {} lies there",
                    under(at(FIRST, strip)?)
                ));
            }
            self.click((60, ROW + row * (ROW + 8) + ROW / 2))?;
            moving()
        }

        /// A window comes to the front because of that: it says that it has the keyboard, the system has it in front, and
        /// it covers the first one. The answer is what it calls itself.
        fn comes(&mut self, what: &str, kind: Kind, row: i32) -> Outcome<String> {
            let asked = Instant::now();
            let hand = self.press(row)?;
            let says = |line: &str| line.starts_with(kind.1) && line.ends_with("focused true");
            let line = self
                .0
                .until(&format!("{what}: {} has the keyboard", kind.1), says)?;
            let took = asked.elapsed().as_millis();
            drop(hand);
            self.0.settle();
            beside(kind)?;
            let seen = colour(at(FIRST, SHARED)?)?;
            check(
                leads(kind) && !minimized(kind)? && seen == kind.2,
                &format!(
                    "{what}: {line}, in front: {}, seen {seen:06x}, {took} ms",
                    leads(kind)
                ),
            )?;
            Ok(line.trim_end_matches(" focused true").to_owned())
        }

        /// Nothing comes before the first program: it keeps the keyboard, and is seen all the while.
        fn stays(&mut self, what: &str, row: i32) -> Outcome {
            let hand = self.press(row)?;
            let place = at(FIRST, SHARED)?;
            let (began, mut looks) = (Instant::now(), 0);
            let mut told = Vec::new();
            while began.elapsed() < Duration::from_millis(1500) {
                told.extend(self.0.take(Duration::from_millis(15)));
                let seen = colour(place)?;
                looks += 1;
                if !leads(FIRST) || seen != FIRST.2 {
                    let after = began.elapsed().as_millis();
                    let first = leads(FIRST);
                    return Err(format!(
                        "{what}: after {after} ms the first is in front: {first}, and {seen:06x} is seen; said {told:?}"
                    ));
                }
            }
            drop(hand);
            told.retain(|line| line.contains("focused"));
            check(
                told.is_empty(),
                &format!("{what}: the first stays before it, in all of {looks} pictures {told:?}"),
            )
        }

        /// The person takes a window that was refused the front, with a press or by its button in the task bar: it says that
        /// it has the keyboard then, and once.
        fn takes(&mut self, kind: Kind) -> Outcome {
            if minimized(kind)? {
                // SAFETY: posts to a window by its number.
                unsafe { PostMessageW(open(kind)?, WM_SYSCOMMAND, SC_RESTORE as usize, 0) };
            } else {
                let (x, y) = at(kind, BEYOND)?;
                point(x, y);
                button(true);
                button(false);
            }
            let says = |line: &str| line.starts_with(kind.1) && line.ends_with("focused true");
            let line = self.0.until("the person takes it", says)?;
            // The first program says that it has lost the keyboard in its own time.
            let mut more = self.0.settle();
            more.retain(|line| line.starts_with(kind.1) && line.contains("focused"));
            check(
                leads(kind) && more.is_empty(),
                &format!(
                    "the person takes it: {line}, in front: {}, and then {more:?}",
                    leads(kind)
                ),
            )
        }

        fn scenario(&mut self) -> Outcome {
            let deadline = Instant::now() + Duration::from_secs(20);
            while window(FIRST).is_none() && Instant::now() < deadline {
                pause(50);
            }
            self.0.settle();
            put(FIRST, CORNER)?;

            self.comes("it is started", SECOND, START)?;
            let question = self.comes("it asks something in a new window", QUESTION, ASK)?;
            check(question == "question 1", &question)?;
            self.done(QUESTION)?;
            self.comes("it shows one that it had ready", SEARCH, LOOK)?;
            self.done(SEARCH)?;
            self.comes("and the same again, which was hidden", SEARCH, LOOK)?;
            self.done(SEARCH)?;
            self.comes("it comes from behind", SECOND, SHOW)?;
            minimize(SECOND)?;
            self.comes("it comes from the task bar", SECOND, SHOW)?;

            drop(self.press(LEAVE)?);
            self.0.settle();
            beside(SECOND)?;
            self.stays("without leave, from behind", SHOW)?;
            self.takes(SECOND)?;
            minimize(SECOND)?;
            self.stays("without leave, from the task bar", SHOW)?;
            check(minimized(SECOND)?, "it stays in the task bar")?;
            self.takes(SECOND)?;
            self.stays("without leave, in a new window", ASK)?;
            beside(QUESTION)?;
            let seen = colour(at(FIRST, SHARED)?)?;
            check(
                leads(FIRST) && seen == FIRST.2,
                &format!("the new window lies behind the first: {seen:06x} is seen"),
            )?;
            self.takes(QUESTION)?;

            drop(self.press(LEAVE)?);
            self.0.settle();
            self.comes("with leave again", SECOND, SHOW)?;
            Ok(())
        }

        /// Presses the button of a window that is done with then: it closes, or hides.
        fn done(&mut self, kind: Kind) -> Outcome {
            let (x, y) = at(kind, (60, ROW + ROW / 2))?;
            point(x, y);
            button(true);
            button(false);
            let deadline = Instant::now() + Duration::from_secs(3);
            // SAFETY: a question about a window by its number.
            while window(kind).is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd) } != 0) {
                if Instant::now() > deadline {
                    return Err(format!("{} is done with and does not go", kind.0));
                }
                pause(20);
            }
            self.0.settle();
            Ok(())
        }
    }

    pub fn all(binary: &str, backend: &str) -> Outcome {
        // SAFETY: said before this process has a window: places are physical pixels.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if window(FIRST).or(window(SECOND)).is_some() {
            return Err("the example runs already".into());
        }
        let _behind = Other::everywhere()?;
        let mut front = Front(App::start(binary, &[backend, "frameless"], None)?);
        let done = front.scenario();
        // Whatever went wrong, nothing stays pressed.
        button(false);
        drop(front);
        let deadline = Instant::now() + Duration::from_secs(5);
        while window(SECOND).is_some() && Instant::now() < deadline {
            pause(20);
        }
        done?;
        check(
            window(SECOND).is_none(),
            "the second program ends with the first",
        )
    }
}
