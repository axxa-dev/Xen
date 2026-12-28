//! Drive the `carry` and `windows` examples on Windows, where something is carried from one window to another (D-0051), to
//! another program (D-0055), or is a window itself; see docs/development.md.
//!
//! The counterpart of `bench/carry.py` and `bench/follow.py`. The mouse and the keyboard are driven through the system's
//! own input queue, the examples say on their standard output what they were told, and what is under the pointer is read
//! off the screen. The other program is the `window` example, which takes files: it is let go over, passed, left with
//! Escape, held up, ended, and stands above what the application may ask. Run it on the desktop a person is signed in to:
//! `carry-probe path\to\folder [software|gl|vulkan] [finger]`, with the three programs in that folder. The last of the
//! runs is with a finger, which the system is told of as a screen would; with `finger` it is the only one.
//!
//! For as long as the probe runs a black window lies behind the examples'.

#[cfg(not(windows))]
fn main() {
    eprintln!("carry-probe drives Win32 windows and runs on Windows only");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let Some((folder, words)) = words.split_first() else {
        eprintln!("usage: carry-probe path\\to\\folder [software|gl|vulkan] [finger]");
        std::process::exit(2);
    };
    if folder == probe::LOWERED {
        std::process::exit(probe::lowered(words));
    }
    if folder == window_probe::keeper::KEEPER {
        std::process::exit(window_probe::keeper::run(probe::KEPT));
    }
    let backend = words.first().map_or("software", String::as_str);
    let finger = words.get(1).is_some_and(|word| word == "finger");
    if let Err(error) = probe::all(folder, backend, finger) {
        println!("FAILED {backend}: {error}");
        std::process::exit(1);
    }
    println!("carry: {backend} carries tabs and windows, and every carrying ended once");
}

#[cfg(windows)]
mod probe {
    use std::{
        mem::{size_of, zeroed},
        process::Command,
        ptr::null_mut,
        time::{Duration, Instant},
    };
    use window_probe::{
        Outcome, check,
        desktop::{
            Dragged, ESCAPE, Finger, KEY_A, KEY_B, Other, PRESSED, button, colour, glide, placed,
            point, pointer, press, raise, second_button, seen, send,
        },
        example::{App, CLEAR, COLOURS, SIZE},
        keeper::KEEPER,
        ok, pause,
    };
    use windows_sys::{
        Win32::{
            Foundation::{CloseHandle, HWND, LPARAM},
            Security::{
                Authorization::ConvertStringSidToSidW, GetLengthSid, SID_AND_ATTRIBUTES,
                SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
                TokenIntegrityLevel,
            },
            System::Threading::{
                GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources, OpenProcessToken, OpenThread,
                ResumeThread, SuspendThread, THREAD_SUSPEND_RESUME,
            },
            UI::{
                HiDpi::{
                    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
                },
                WindowsAndMessaging::{
                    EnumWindows, GetWindowThreadProcessId, HWND_TOP, IsWindowVisible, PostMessageW,
                    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos,
                    WM_CLOSE,
                },
            },
        },
        w,
    };

    /// The word that has this program start another below what it may do itself.
    pub const LOWERED: &str = "lowered";
    /// The colours of the tabs, and of a carried one where it would be taken and where not.
    const TABS: [u32; 3] = [0xf0b030, 0x30c0f0, 0xc0f030];
    const TAKEN: u32 = 0xf0f0f0;
    const NOT: u32 = 0x909090;
    /// A place of a shelf that no tab is on.
    const FREE: (i32, i32) = (230, 170);
    /// Where no window of the example is, and room for one that opens there.
    const BARE: (i32, i32) = (930, 90);
    /// Where the other program stands, and the middle of it.
    const THERE: (i32, i32, i32, i32) = (860, 380, 380, 300);
    const MIDDLE: (i32, i32) = (1050, 560);
    /// Where a program stands that keeps what it is offered.
    pub const KEPT: (i32, i32, i32, i32) = (900, 60, 200, 120);
    /// Something every system has.
    const FILE: &str = "C:\\Windows\\win.ini";
    /// Where a window is taken by its strip, and a place of its page that is free of text.
    const GRIP: (i32, i32) = (130, 20);
    const PAGE: (i32, i32) = (150, 110);

    fn go(to: (i32, i32)) {
        glide(pointer(), to);
        pause(60);
    }

    fn near(a: (i32, i32), b: (i32, i32)) -> bool {
        (a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 1
    }

    /// Waits until something holds, and says what was there if it does not.
    fn wait<T: std::fmt::Debug>(
        what: &str,
        look: impl Fn() -> Outcome<T>,
        holds: impl Fn(&T) -> bool,
    ) -> Outcome<T> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let found = look();
            match found {
                Ok(found) if holds(&found) => return Ok(found),
                found if Instant::now() > deadline => return Err(format!("{what}: {found:?}")),
                _ => pause(20),
            }
        }
    }

    /// Reads one place of the desktop again and again while `act` goes on, and a little longer. The answer is how often it
    /// was read, and how often another colour than this was there.
    fn watched(
        at: (i32, i32),
        wanted: u32,
        act: impl FnOnce() -> Outcome,
    ) -> Outcome<(usize, usize)> {
        use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
        let over = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let eye = scope.spawn(|| {
                let (mut read, mut other) = (0, 0);
                while !over.load(Relaxed) {
                    read += 1;
                    other += usize::from(colour(at)? != wanted);
                }
                Ok((read, other))
            });
            let done = act();
            pause(200);
            over.store(true, Relaxed);
            let read = eye.join().map_err(|_| "the screen was not read")?;
            done.and(read)
        })
    }

    /// Has a window of an example stand with its corner there.
    fn put_at(app: &App, number: u32, (x, y): (i32, i32)) -> Outcome {
        let still = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: a request about a window by its number.
        unsafe { SetWindowPos(app.window(number)?, null_mut(), x, y, 0, 0, still) };
        pause(100);
        Ok(())
    }

    /// The `carry` example, whose windows are shelves.
    struct Shelves {
        app: App,
        /// Where in the tab it was pressed.
        grip: (i32, i32),
    }

    impl Shelves {
        fn says(&mut self, line: &str) -> Outcome {
            self.app.until(line, |said| said == line).map(drop)
        }

        /// Where a tab is seen.
        fn tab(&self, number: u32) -> Outcome<(i32, i32, i32, i32)> {
            let whole = |area: &Option<(i32, i32, i32, i32)>| {
                area.is_some_and(|(.., width, height)| (width, height) == (72, 28))
            };
            let look = || seen(TABS[number as usize]);
            let area = wait(&format!("tab {number}"), look, whole)?;
            area.ok_or_else(|| "no tab".to_owned())
        }

        /// Presses a tab and carries it off.
        fn take(&mut self, number: u32) -> Outcome {
            let (left, top, width, height) = self.tab(number)?;
            self.grip = (width - 8, height - 5);
            let at = (left + self.grip.0, top + self.grip.1);
            point(at.0, at.1);
            button(true);
            glide(at, (at.0 + 14, at.1 + 8));
            self.says(&format!("begin {number}"))
        }

        fn over(&mut self, page: u32) -> Outcome {
            go(self.app.at(page, FREE)?);
            self.says(&format!("over page {page}"))
        }

        /// What is carried is seen under the pointer in this colour, held where it was taken: beside its name, and no
        /// further than it is large.
        fn held(&self, value: u32) -> Outcome {
            let at = pointer();
            let corner = (at.0 - self.grip.0, at.1 - self.grip.1);
            let look = || {
                let places = [
                    (66, 14),
                    (40, 2),
                    (40, 25),
                    (-2, 14),
                    (73, 14),
                    (40, -2),
                    (40, 29),
                ];
                let seen = places.map(|(x, y)| colour((corner.0 + x, corner.1 + y)));
                seen.into_iter().collect::<Outcome<Vec<_>>>()
            };
            let there = |seen: &Vec<u32>| {
                let (within, around) = seen.split_at(3);
                within.iter().all(|one| *one == value) && !around.contains(&value)
            };
            wait("what is carried, under the pointer", look, there).map(drop)
        }

        /// Reads until it ended, and requires that this is the only end. The answer is the line.
        fn ends(&mut self, how: &str) -> Outcome<String> {
            let begins = format!("ended {how}");
            let line = self.app.until(&begins, |line| line.starts_with("ended"))?;
            if !line.starts_with(&begins) {
                return Err(format!("{line:?}, not {begins:?}"));
            }
            let more = self.app.settle();
            match more.iter().find(|line| line.starts_with("ended")) {
                Some(again) => Err(format!("{line:?}, and again {again:?}")),
                None => Ok(line),
            }
        }

        fn put(&mut self, number: u32, page: u32) -> Outcome {
            self.over(page)?;
            button(false);
            self.says(&format!("drop page {page}"))?;
            self.says(&format!("tab {number} page {page}"))?;
            self.ends("taken").map(drop)
        }

        /// Lets go where nobody takes it: the tab becomes a window, which is not kept. The answer is how long it took.
        fn left(&mut self) -> Outcome<Duration> {
            let (at, began, from) = (pointer(), Instant::now(), self.app.said.len());
            button(false);
            let line = self
                .app
                .until("it is let go", |line| line.starts_with("ended"))?;
            let took = began.elapsed();
            if line != format!("ended left {} {}", at.0, at.1) {
                return Err(format!("{line:?} at {at:?}"));
            }
            self.app
                .until("a window for it", |line| line.starts_with("first"))?;
            let more = self.app.settle();
            if more.iter().any(|line| line.starts_with("ended"))
                || self.app.said[from..]
                    .iter()
                    .any(|line| line.starts_with("drop"))
            {
                return Err(format!("said {:?}", &self.app.said[from..]));
            }
            Ok(took)
        }

        /// Has every tab on the first window and no other window but the second.
        fn tidy(&mut self) -> Outcome {
            for line in [
                "drop 2",
                "drop 3",
                "put 0 page 0",
                "put 1 page 0",
                "put 2 page 0",
            ] {
                self.app.tell(line)?;
            }
            self.app.settle();
            Ok(())
        }

        fn open(&mut self, page: u32, corner: (i32, i32)) -> Outcome {
            self.app.tell(&format!("open {page}"))?;
            self.says(&format!("first {page}"))?;
            put_at(&self.app, page, corner)?;
            self.app.settle();
            Ok(())
        }

        fn escape(&mut self) -> Outcome {
            press(ESCAPE, true);
            press(ESCAPE, false);
            self.ends("cancelled")?;
            button(false);
            let more = self.app.settle();
            check(
                more.is_empty(),
                &format!("Escape ends it, and nothing after that: {more:?}"),
            )
        }

        /// How many of the system's objects for drawing the example has.
        fn objects(&self) -> u32 {
            use std::os::windows::io::AsRawHandle as _;
            // SAFETY: a question about a process this one started.
            unsafe { GetGuiResources(self.app.child.as_raw_handle(), GR_GDIOBJECTS) }
        }

        /// From shelf to shelf, and every end.
        fn own(&mut self) -> Outcome {
            // The first way there and back, over another program, makes what stays.
            for page in [1, 0] {
                self.take(0)?;
                self.put(0, page)?;
            }
            let before = self.objects();
            for page in [0, 1, 1, 0, 1, 0] {
                self.take(0)?;
                self.over(page)?;
                self.held(TAKEN)?;
                self.put_down(0, page)?;
            }
            ok("a tab goes from each shelf to each, and is seen under the pointer on its way");
            let after = self.objects();
            check(
                after <= before,
                &format!(
                    "what is seen of it is given back: {before} objects of the system, then {after}"
                ),
            )?;

            self.take(1)?;
            self.over(1)?;
            self.escape()?;

            let mut longest = Duration::ZERO;
            for rests in [true, false] {
                self.take(1)?;
                go(BARE);
                if rests {
                    self.held(NOT)?;
                }
                longest = longest.max(self.left()?);
                self.take(1)?;
                self.put(1, 0)?;
            }
            check(
                longest < Duration::from_millis(100),
                &format!("let go over nothing it is told so after {longest:?}"),
            )?;

            self.app.tell("refuse 1 on")?;
            self.take(1)?;
            go(self.app.at(1, FREE)?);
            self.held(NOT)?;
            self.left()?;
            self.app.tell("refuse 1 off")?;
            self.tidy()?;
            ok("a shelf that does not take it is not given it");

            self.open(3, (450, 400))?;
            self.take(1)?;
            self.over(3)?;
            self.app.tell("drop 3")?;
            pause(300);
            self.put(1, 1)?;
            ok("the window under it closes, and it goes on");

            self.take(1)?;
            self.app.tell("open 3")?;
            self.says("first 3")?;
            pause(200);
            self.put(1, 3)?;
            put_at(&self.app, 3, (450, 400))?;
            ok("another window opens and takes the keyboard, and it goes on");

            self.take(1)?;
            self.over(1)?;
            self.app.tell("drop 3")?;
            pause(300);
            go(BARE);
            self.says("gone page 1")?;
            self.put(1, 0)?;
            ok("the window it was taken from closes, and it goes on, also over other programs");

            let other = Other::program((BARE.0, BARE.1 - 40, 200, 100))?;
            self.take(1)?;
            // SAFETY: a request about a window by its number.
            let came = unsafe { SetForegroundWindow(other.hwnd) } != 0;
            pause(200);
            go(BARE);
            self.put(1, 1)?;
            drop(other);
            check(came, "another program comes to the front, and it goes on")?;

            self.app.tell("carry")?;
            self.ends("cancelled")?;
            ok("nothing is carried while nothing is pressed");

            let (left, top, width, height) = self.tab(1)?;
            let at = (left + width - 8, top + height - 5);
            point(at.0, at.1);
            button(true);
            second_button(true);
            glide(at, (at.0 + 14, at.1 + 8));
            self.says("begin 1")?;
            second_button(false);
            self.put(1, 0)?;
            ok("a second button changes nothing");
            self.take(2)?;
            self.put(2, 1)?;
            self.tidy()
        }

        fn put_down(&mut self, number: u32, page: u32) -> Outcome {
            button(false);
            self.says(&format!("tab {number} page {page}"))?;
            self.ends("taken").map(drop)
        }

        /// To another program, which takes files.
        fn others(&mut self, folder: &str, backend: &str) -> Outcome {
            let mut other = App::start(&format!("{folder}\\window.exe"), &[backend], None)?;
            let hwnd = stand(&other)?;
            other.settle();
            let over = |line: &str| line == "files over";
            let gone = |line: &str| line == "files gone";
            for early in ["off", "on"] {
                for line in [
                    "give nothing",
                    &format!("give file {FILE}"),
                    "give text words",
                ] {
                    self.app.tell(line)?;
                }
                self.app.tell(&format!("early {early}"))?;
                self.take(0)?;
                go(MIDDLE);
                other.until("it is over the other program", over)?;
                button(false);
                self.ends("given")?;
                let said =
                    other.until("it has the file", |line| line.starts_with("files dropped"))?;
                check(
                    said.contains("win.ini"),
                    &format!("early {early}: it says {said}"),
                )?;
                self.tab(0)?;
            }
            self.take(0)?;
            go(MIDDLE);
            other.until("it is over it again", over)?;
            self.over(1)?;
            other.until("it left it", gone)?;
            self.put_down(0, 1)?;
            self.take(0)?;
            go(MIDDLE);
            other.until("it is over it once more", over)?;
            self.escape()?;
            other.until("it left it with Escape", gone)?;
            self.tidy()?;

            for line in ["give nothing", "give text words"] {
                self.app.tell(line)?;
            }
            self.take(0)?;
            go(MIDDLE);
            let took = self.left()?;
            self.tidy()?;
            check(
                took < Duration::from_millis(100),
                &format!("a program that does not take a text is not given it, after {took:?}"),
            )?;

            // A program that is passed on the way may keep what it was offered. It gets nothing, also once the next one
            // was given it. With early answers it has it for as long as the pointer is over it, and no longer.
            let itself = std::env::current_exe().map_err(|error| error.to_string())?;
            for early in ["off", "on"] {
                let mut keeper = App::start(&itself.to_string_lossy(), &[KEEPER], None)?;
                keeper.until("it stands", |line| line == "stands")?;
                for line in [
                    &format!("early {early}"),
                    "give nothing",
                    &format!("give file {FILE}"),
                ] {
                    self.app.tell(line)?;
                }
                other.settle();
                self.take(0)?;
                go((KEPT.0 + KEPT.2 / 2, KEPT.1 + KEPT.3 / 2));
                keeper.until("it is offered it", |line| line == "keeps")?;
                pause(100);
                go(MIDDLE);
                other.until("the next one is", over)?;
                let mut says = || {
                    keeper.tell("say")?;
                    keeper.until("what it got", |line| line.starts_with("asked"))
                };
                let passed = says()?;
                button(false);
                self.ends("given")?;
                other.until("it has the file", |line| line.starts_with("files dropped"))?;
                pause(500);
                let since = says()?;
                let got = |said: &str| said.rsplit_once(" got ").map(|(_, got)| got.to_owned());
                check(
                    passed != since
                        && got(&passed) == got(&since)
                        && (early == "off") == (got(&since).as_deref() == Some("0")),
                    &format!("early {early}: a program that was passed: {passed}, later {since}"),
                )?;
                drop(keeper);
                self.tab(0)?;
            }

            // Held up, it answers nothing.
            self.app.tell(&format!("give file {FILE}"))?;
            other.settle();
            let still = Still::new(hwnd)?;
            self.take(0)?;
            go(MIDDLE);
            let began = Instant::now();
            self.app.tell("put 1 page 0")?;
            self.says("tab 1 page 0")?;
            let answers = began.elapsed();
            self.over(1)?;
            go(MIDDLE);
            let took = self.left()?;
            self.tidy()?;
            check(
                answers < Duration::from_millis(100) && took < Duration::from_millis(700),
                &format!(
                    "over a program that hangs it goes on ({answers:?}), and ends in {took:?}"
                ),
            )?;
            drop(still);
            let heard = other.settle();
            check(
                !heard.iter().any(|line| line.starts_with("files dropped")),
                &format!("which gets nothing once it is back: {heard:?}"),
            )?;
            self.take(0)?;
            go(MIDDLE);
            other.until("it is over it when it is back", over)?;
            let _ = other.child.kill();
            let _ = other.child.wait();
            self.left()?;
            self.tidy()?;
            ok("the other program ends under it, and it ends as over nothing");
            Ok(())
        }
    }

    /// The window of a program that is held up for as long as this lasts.
    struct Still(windows_sys::Win32::Foundation::HANDLE);

    impl Still {
        fn new(hwnd: HWND) -> Outcome<Self> {
            // SAFETY: opens the thread of a window and stops it.
            unsafe {
                let thread = GetWindowThreadProcessId(hwnd, null_mut());
                let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, thread);
                if thread.is_null() || SuspendThread(thread) == u32::MAX {
                    return Err("the other program could not be held up".into());
                }
                Ok(Self(thread))
            }
        }
    }

    impl Drop for Still {
        fn drop(&mut self) {
            // SAFETY: the thread opened above goes on, and is let go of.
            unsafe {
                ResumeThread(self.0);
                CloseHandle(self.0);
            }
        }
    }

    /// Puts the first window of a program where it is to be.
    fn stand(app: &App) -> Outcome<HWND> {
        struct Search(u32, isize);
        unsafe extern "system" fn each(hwnd: HWND, search: LPARAM) -> i32 {
            // SAFETY: the system passes a window and the pointer given below, alive through the call.
            unsafe {
                let search = &mut *(search as *mut Search);
                let mut process = 0;
                GetWindowThreadProcessId(hwnd, &mut process);
                if process == search.0 && IsWindowVisible(hwnd) != 0 {
                    search.1 = hwnd as isize;
                    return 0;
                }
            }
            1
        }
        let look = || {
            let mut search = Search(app.process, 0);
            // SAFETY: the callback borrows `search` only during the call.
            unsafe { EnumWindows(Some(each), &raw mut search as LPARAM) };
            Ok(search.1)
        };
        let hwnd = wait("the window of the other program", look, |hwnd| *hwnd != 0)? as HWND;
        pause(300);
        let (x, y, w, h) = THERE;
        // SAFETY: a request about a window by its number.
        unsafe { SetWindowPos(hwnd, HWND_TOP, x, y, w, h, SWP_NOACTIVATE) };
        pause(300);
        Ok(hwnd)
    }

    fn shelves(app: App) -> Outcome<Shelves> {
        let mut this = Shelves { app, grip: (0, 0) };
        this.says("first 0")?;
        this.app.settle();
        raise(this.app.window(0)?);
        put_at(&this.app, 0, (40, 60))?;
        this.app.settle();
        Ok(this)
    }

    fn carry(folder: &str, backend: &str) -> Outcome {
        let example = format!("{folder}\\carry.exe");
        let mut this = shelves(App::start(&example, &[backend, "frameless"], None)?)?;
        check(
            this.app.said.iter().any(|line| line == "carries true"),
            "the host carries",
        )?;
        this.open(1, (450, 60))?;
        this.own()?;
        this.others(folder, backend)?;
        drop(this);

        // An application may ask nothing of a program that stands above it.
        let itself = std::env::current_exe().map_err(|error| error.to_string())?;
        let words = [LOWERED, &example, backend, "frameless"];
        let mut app = App::start(&itself.to_string_lossy(), &words, None)?;
        let line = app.until("its process", |line| line.starts_with("process "))?;
        app.process = line[8..].parse().map_err(|_| line.clone())?;
        let mut this = shelves(app)?;
        let mut above = App::start(&format!("{folder}\\window.exe"), &[backend], None)?;
        stand(&above)?;
        above.settle();
        this.app.tell(&format!("give file {FILE}"))?;
        this.take(0)?;
        go(MIDDLE);
        let took = this.left()?;
        let heard = above.settle();
        for page in [0, 1] {
            // SAFETY: posts to a window by its number.
            unsafe { PostMessageW(this.app.window(page)?, WM_CLOSE, 0, 0) };
        }
        this.app.ended()?;
        check(
            heard.iter().all(|line| !line.starts_with("files"))
                && took < Duration::from_millis(100),
            &format!("a program above this one hears nothing, and it ends in {took:?}: {heard:?}"),
        )
    }

    /// The `windows` example, whose windows are carried themselves.
    struct Follow(App);

    impl Follow {
        fn corner(&self, number: u32) -> Outcome<(i32, i32)> {
            self.0.at(number, (0, 0))
        }

        fn shows(&self, number: u32) -> Outcome {
            let look = || self.0.at(number, PAGE).and_then(colour);
            let colour = COLOURS[number as usize];
            wait(&format!("window {number}"), look, |seen| *seen == colour).map(drop)
        }

        /// A window is under the pointer, held at the grip.
        fn follows(&self, number: u32) -> Outcome {
            self.held(number, pointer())
        }

        fn held(&self, number: u32, at: (i32, i32)) -> Outcome {
            let look = || self.0.at(number, GRIP);
            let what = format!("window {number} is held where it was taken, at {at:?}");
            wait(&what, look, |grip| near(*grip, at))?;
            self.shows(number)
        }

        /// Takes a window by its strip, which is at this place of the desktop.
        fn hold(&mut self, number: u32, at: (i32, i32)) -> Outcome {
            self.0.settle();
            point(at.0, at.1);
            button(true);
            glide(at, (at.0 + 24, at.1 + 12));
            let line = format!("{number} carried");
            self.0.until(&line, |said| said == line).map(drop)
        }

        fn says(&mut self, line: &str) -> Outcome {
            self.0.until(line, |said| said == line).map(drop)
        }

        fn ends(&mut self, number: u32, how: &str, stands: &str) -> Outcome {
            let ended = format!("{number} ended ");
            let line = self.0.until(&ended, |line| line.starts_with(&ended))?;
            let begins = format!("{number} stands ");
            let stood = self.0.until(&begins, |line| line.starts_with(&begins))?;
            let once = !self.0.settle().iter().any(|line| line.starts_with(&ended));
            let right =
                line[ended.len()..].starts_with(how) && stood[begins.len()..].starts_with(stands);
            check(right && once, &format!("{line}, once; {stood}"))
        }

        fn against(&self, number: u32, place: (i32, i32)) -> Outcome {
            let (at, wanted) = (|| self.corner(number), self.0.at(0, place)?);
            let what = format!("window {number} stands at {place:?} of the first one, {wanted:?}");
            wait(&what, at, |corner| *corner == wanted)?;
            self.shows(number)
        }

        /// The window that is held over the right side of the first one stands against that side, as high as it is held.
        fn beside(&self) -> Outcome {
            let high = pointer().1 - self.corner(0)?.1 - GRIP.1;
            self.against(1, (SIZE.0, high))
        }

        /// The colour of a window inside another is seen at this place of the first one.
        fn inside(&self, number: u32, place: (i32, i32)) -> Outcome {
            let at = self.0.at(0, place)?;
            let colour_there = COLOURS[number as usize];
            let what = format!("window {number} inside, at {at:?}");
            wait(&what, || colour(at), |seen| *seen == colour_there).map(drop)
        }

        fn types(&mut self, key: u16, wanted: &str) -> Outcome {
            // What a field says as it gets the keyboard was said before.
            self.0.settle();
            let line = self.0.typed(key)?;
            check(line == wanted, &format!("it is typed in: {line}"))
        }
    }

    fn follow(folder: &str, backend: &str) -> Outcome {
        let example = format!("{folder}\\windows.exe");
        let mut this = Follow(App::start(&example, &[backend, "frameless"], None)?);
        this.0.first(0)?;
        this.0.settle();
        put_at(&this.0, 0, (100, 120))?;
        this.0.tell("carry on")?;
        check(this.0.is(0, "carries=1"), "the host carries windows")?;
        this.0.tell("show 1")?;
        this.0.tell(&format!("1 on 0 {} 40 160 140", SIZE.0))?;
        this.against(1, (SIZE.0, 40))?;
        let page = this.0.at(1, PAGE)?;
        point(page.0, page.1);
        button(true);
        button(false);
        this.types(KEY_A, "1 text \"a\"")?;

        // Pulled out of its place it is under the pointer, and the others go on.
        this.0.tell("0 spin on")?;
        let strip = this.0.at(1, GRIP)?;
        this.hold(1, strip)?;
        for spot in [(800, 200), (900, 600), (700, 500)] {
            go(spot);
            this.follows(1)?;
        }
        let pace = this.0.pace(0, 1)?;
        this.0.tell("0 spin off")?;
        check(
            pace >= 40,
            &format!("it follows, and another draws {pace} frames a second"),
        )?;
        button(false);
        this.ends(1, "Left", "Alone")?;
        this.follows(1)?;

        // Alone, it goes back to where it stood if the person thinks better of it.
        let stood = this.corner(1)?;
        let (page, strip) = (this.0.at(1, PAGE)?, this.0.at(1, GRIP)?);
        let mut seen = watched(page, COLOURS[1], || this.hold(1, strip))?;
        for _ in 0..2 {
            if seen.1 == 0 {
                break;
            }
            // A picture in thousands is odd on a machine that is busy. What the host does is seen every time.
            press(ESCAPE, true);
            press(ESCAPE, false);
            button(false);
            seen = watched(page, COLOURS[1], || this.hold(1, strip))?;
        }
        let (read, other) = seen;
        check(
            other == 0,
            &format!("it is seen in all of {read} pictures as it is taken, but {other}"),
        )?;
        go((900, 300));
        this.follows(1)?;
        press(ESCAPE, true);
        press(ESCAPE, false);
        this.ends(1, "Cancelled", "Alone")?;
        button(false);
        wait("back where it stood", || this.corner(1), |at| *at == stood)?;
        ok("Escape puts it back where it stood");

        // Against a side while it is held there, out again, and back.
        this.hold(1, this.0.at(1, GRIP)?)?;
        go((900, 600));
        this.follows(1)?;
        let side = this.0.at(0, (SIZE.0 - 40, 100))?;
        go(side);
        this.says("1 over 0")?;
        this.beside()?;
        go((900, 300));
        this.says("1 gone 0")?;
        this.follows(1)?;
        go(side);
        this.beside()?;
        button(false);
        this.ends(1, "Taken", "On(0")?;
        this.beside()?;
        this.types(KEY_B, "1 text \"ab\"")?;

        // Into the page, and out of it with Escape: it is back inside.
        this.hold(1, this.0.at(1, GRIP)?)?;
        go(this.0.at(0, (170, 110))?);
        this.says("1 over 0")?;
        button(false);
        this.ends(1, "Taken", "In(0")?;
        this.inside(1, (240, 200))?;
        this.types(KEY_A, "1 text \"aba\"")?;
        this.hold(1, this.0.at(0, (220, 110))?)?;
        go((900, 600));
        this.follows(1)?;
        press(ESCAPE, true);
        press(ESCAPE, false);
        this.ends(1, "Cancelled", "In(0")?;
        button(false);
        this.inside(1, (240, 200))?;

        // What is attached to it goes along, and neither is a place to let go over.
        this.0.tell(&format!("1 on 0 {} 40 160 140", SIZE.0))?;
        this.0.tell("show 2")?;
        this.0.tell("2 on 1 160 20 160 140")?;
        this.against(2, (SIZE.0 + 160, 60))?;
        this.hold(1, this.0.at(1, GRIP)?)?;
        go((700, 600));
        this.follows(1)?;
        let beside = this.0.at(1, (160, 20))?;
        check(
            this.corner(2)? == beside,
            &format!("what is attached to it goes along, to {beside:?}"),
        )?;
        let page = this.0.at(1, PAGE)?;
        let (read, other) = watched(page, COLOURS[1], || {
            button(false);
            this.ends(1, "Left", "Alone")
        })?;
        check(
            other == 0,
            &format!("and in all of {read} as it is let go, but {other}"),
        )?;
        this.shows(2)?;
        for line in ["drop 2", "drop 1", "0 close"] {
            this.0.tell(line)?;
        }
        this.0.ended()
    }

    /// A window that is pulled out of its place and let go in one movement of the hand. The system is given all of it at
    /// once, and the host may hear it in one turn.
    fn flicked(folder: &str, backend: &str) -> Outcome {
        let example = format!("{folder}\\windows.exe");
        let mut this = Follow(App::start(&example, &[backend, "frameless"], None)?);
        this.0.first(0)?;
        this.0.settle();
        raise(this.0.window(0)?);
        put_at(&this.0, 0, (100, 120))?;
        this.0.tell("carry on")?;
        this.0.tell("show 1")?;
        let flick = |this: &mut Follow, (x, y): (i32, i32)| -> Outcome {
            this.0.tell(&format!("1 on 0 {} 40 160 140", SIZE.0))?;
            this.against(1, (SIZE.0, 40))?;
            this.0.settle();
            let strip = this.0.at(1, GRIP)?;
            point(strip.0, strip.1);
            send(&[PRESSED[0], placed(x, y), PRESSED[1]]);
            Ok(())
        };
        for spot in [(800, 200), (900, 600), (300, 560), (860, 380), (700, 500)] {
            flick(&mut this, spot)?;
            this.ends(1, "Left", "Alone")?;
            this.follows(1)?;
        }
        // And to another place at the side it was taken from.
        let side = this.0.at(0, (SIZE.0 - 40, 100))?;
        flick(&mut this, side)?;
        this.ends(1, "Taken", "On(0")?;
        this.beside()?;
        for line in ["drop 1", "0 close"] {
            this.0.tell(line)?;
        }
        this.0.ended()
    }

    /// A finger presses, and pulls a window out of its place, over what other programs show too.
    fn touched(folder: &str, backend: &str) -> Outcome {
        let example = format!("{folder}\\windows.exe");
        let mut this = Follow(App::start(&example, &[backend, "frameless"], None)?);
        this.0.first(0)?;
        this.0.settle();
        raise(this.0.window(0)?);
        put_at(&this.0, 0, (100, 120))?;
        let mut finger = Finger::new()?;
        let page = this.0.at(0, CLEAR)?;
        for _ in 0..2 {
            finger.down(page)?;
            finger.up()?;
            let line = this.0.until("a press by a finger", |line| {
                line.contains(" press ") || line.contains(" cancel")
            })?;
            check(line.starts_with("0 press "), &format!("a finger: {line}"))?;
        }
        this.0.tell("carry on")?;
        this.0.tell("show 1")?;
        for spot in [(800, 200), (900, 600)] {
            this.0.tell(&format!("1 on 0 {} 40 160 140", SIZE.0))?;
            this.against(1, (SIZE.0, 40))?;
            this.0.settle();
            let strip = this.0.at(1, GRIP)?;
            finger.down(strip)?;
            finger.moves((strip.0 + 24, strip.1 + 12))?;
            this.says("1 carried")?;
            for at in [(700, 500), spot] {
                finger.moves(at)?;
                this.held(1, at)?;
            }
            finger.up()?;
            this.ends(1, "Left", "Alone")?;
            this.held(1, spot)?;
        }
        for line in ["drop 1", "0 close"] {
            this.0.tell(line)?;
        }
        this.0.ended()
    }

    pub fn all(folder: &str, backend: &str, finger: bool) -> Outcome {
        // SAFETY: said before this process has a window: places are physical pixels.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let _whole = Dragged::whole();
        let _behind = Other::everywhere()?;
        if finger {
            return touched(folder, backend);
        }
        let done = carry(folder, backend)
            .and_then(|()| follow(folder, backend))
            .and_then(|()| flicked(folder, backend))
            .and_then(|()| touched(folder, backend));
        // Whatever went wrong, nothing stays pressed.
        button(false);
        done
    }

    /// Starts a program below what an elevated one may do, says which process that is, and waits for it.
    pub fn lowered(words: &[String]) -> i32 {
        // SAFETY: this process's own token is given the level of a program that is not elevated. The structures live
        // through the calls.
        unsafe {
            let (mut token, mut level) = (null_mut(), null_mut());
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_ADJUST_DEFAULT | TOKEN_QUERY,
                &mut token,
            );
            ConvertStringSidToSidW(w!("S-1-16-8192"), &mut level);
            let mut label: TOKEN_MANDATORY_LABEL = zeroed();
            label.Label = SID_AND_ATTRIBUTES {
                Sid: level,
                // The attribute of a level.
                Attributes: 0x20,
            };
            let size = size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(level);
            if SetTokenInformation(token, TokenIntegrityLevel, (&raw const label).cast(), size) == 0
            {
                return 3;
            }
        }
        let Ok(mut child) = Command::new(&words[0]).args(&words[1..]).spawn() else {
            return 4;
        };
        println!("process {}", child.id());
        child
            .wait()
            .ok()
            .and_then(|status| status.code())
            .unwrap_or(5)
    }
}
