//! Drive the `window` example on Windows; see docs/development.md.
//!
//! The counterpart of `bench/window.py`: the example is told what to do on its standard input, the mouse and the
//! keyboard are driven through the system's own input queue, and what the host reports is read from the example's
//! standard output. Run it on the desktop a person is signed in to: `window-probe path\to\window.exe [backend] [part]`,
//! where a part is one of `framed`, `frameless`, `popup` and `dark`, and all of them if none is named. `dark` changes what
//! the person chose in the system's settings, and puts it back.

#[cfg(not(windows))]
fn main() {
    eprintln!("window-probe drives a Win32 window and runs on Windows only");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    let mut words = std::env::args().skip(1);
    let Some(binary) = words.next() else {
        eprintln!(
            "usage: window-probe path\\to\\window.exe [software|gl|vulkan] [framed|frameless|popup|dark]"
        );
        std::process::exit(2);
    };
    let backend = words.next().unwrap_or_else(|| "software".to_owned());
    if let Err(error) = probe::all(&binary, &backend, words.next().as_deref()) {
        println!("FAILED {error}");
        std::process::exit(1);
    }
    println!("window: every operation answered");
}

#[cfg(windows)]
mod probe {
    use std::{
        io::{BufRead as _, BufReader, Write as _},
        mem::{size_of, zeroed},
        process::{Child, ChildStdin, Command, Stdio},
        sync::mpsc::{Receiver, channel},
        time::{Duration, Instant},
    };
    use window_probe::desktop::{raise, under};
    use windows_sys::Win32::{
        Foundation::{ERROR_SUCCESS, HWND, LPARAM, POINT, RECT},
        Graphics::Gdi::{
            ClientToScreen, GetDC, GetMonitorInfoW, GetPixel, MONITOR_DEFAULTTONEAREST,
            MONITORINFO, MonitorFromWindow, ReleaseDC,
        },
        System::Registry::{
            HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegDeleteKeyValueW, RegGetValueW,
            RegSetKeyValueW,
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
                KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE,
                MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE,
                MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput,
            },
            WindowsAndMessaging::{
                EnumWindows, GWL_EXSTYLE, GetClientRect, GetCursorPos, GetForegroundWindow,
                GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
                GetWindowThreadProcessId, HWND_BROADCAST, IsWindowVisible, PostMessageW,
                SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
                SMTO_ABORTIFHUNG, SPI_GETDRAGFULLWINDOWS, SW_RESTORE, SendMessageTimeoutW,
                ShowWindow, SystemParametersInfoW, WM_CLOSE, WM_SETTINGCHANGE, WS_EX_TOPMOST,
            },
        },
    };

    type Outcome<T = ()> = Result<T, String>;

    /// What the example last said of its window.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct State {
        size: (f32, f32),
        position: Option<(i32, i32)>,
        scale: f32,
        maximized: bool,
        minimized: bool,
        fullscreen: bool,
        focused: bool,
        visible: bool,
        dark: Option<bool>,
    }

    /// Reads `window size=WxH position=X,Y scale=S maximized=0 …`.
    fn state(line: &str) -> Option<State> {
        let mut state = State::default();
        for word in line.strip_prefix("window ")?.split(' ') {
            let (name, value) = word.split_once('=')?;
            let on = value == "1";
            match name {
                "size" => {
                    let (width, height) = value.split_once('x')?;
                    state.size = (width.parse().ok()?, height.parse().ok()?);
                }
                "position" => {
                    state.position = value
                        .split_once(',')
                        .and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)));
                }
                "scale" => state.scale = value.parse().ok()?,
                "maximized" => state.maximized = on,
                "minimized" => state.minimized = on,
                "fullscreen" => state.fullscreen = on,
                "focused" => state.focused = on,
                "visible" => state.visible = on,
                "dark" => {
                    state.dark = [("yes", true), ("no", false)]
                        .into_iter()
                        .find_map(|(name, dark)| (name == value).then_some(dark))
                }
                "buttons" => {}
                _ => return None,
            }
        }
        Some(state)
    }

    /// The example, with what it reported so far.
    struct App {
        child: Child,
        input: ChildStdin,
        lines: Receiver<String>,
        state: Option<State>,
        hwnd: HWND,
    }

    impl App {
        fn start(binary: &str, words: &[&str]) -> Outcome<Self> {
            let mut child = Command::new(binary)
                .args(words)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .map_err(|error| format!("{binary}: {error}"))?;
            let input = child.stdin.take().ok_or("no standard input")?;
            let output = child.stdout.take().ok_or("no standard output")?;
            let (send, lines) = channel();
            std::thread::spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    if send.send(line).is_err() {
                        break;
                    }
                }
            });
            let mut app = Self {
                child,
                input,
                lines,
                state: None,
                hwnd: std::ptr::null_mut(),
            };
            app.until("the window opens", |state, _| state.visible)?;
            let id = app.child.id();
            let deadline = Instant::now() + Duration::from_secs(10);
            while app.hwnd.is_null() {
                app.hwnd = window_of(id);
                if Instant::now() > deadline {
                    return Err("the example opened no window".into());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            raise(app.hwnd);
            Ok(app)
        }

        fn tell(&mut self, line: &str) -> Outcome {
            writeln!(self.input, "{line}")
                .and_then(|()| self.input.flush())
                .map_err(|error| format!("telling {line:?}: {error}"))
        }

        /// One more report, or `None` when none came in time. A report of the window updates `state`.
        fn take(&mut self, timeout: Duration) -> Option<String> {
            let line = self.lines.recv_timeout(timeout).ok()?;
            if let Some(state) = state(&line) {
                self.state = Some(state);
            }
            Some(line)
        }

        /// Reads reports until `holds(state, last line)`.
        fn until(&mut self, what: &str, holds: impl Fn(&State, &str) -> bool) -> Outcome<State> {
            let deadline = Instant::now() + Duration::from_secs(8);
            let mut seen: Vec<String> = Vec::new();
            loop {
                if let Some(state) = self.state
                    && holds(&state, seen.last().map_or("", String::as_str))
                {
                    return Ok(state);
                }
                let left = deadline.saturating_duration_since(Instant::now());
                match self.take(left).filter(|_| !left.is_zero()) {
                    Some(line) => seen.push(line),
                    None => {
                        let last = &seen[seen.len().saturating_sub(4)..];
                        return Err(format!(
                            "{what}: not reported; state {:?}; last lines {last:?}",
                            self.state
                        ));
                    }
                }
            }
        }

        /// Reads reports until one line satisfies `holds`, and returns it.
        fn line(&mut self, what: &str, holds: impl Fn(&str) -> bool) -> Outcome<String> {
            let deadline = Instant::now() + Duration::from_secs(8);
            let mut seen: Vec<String> = Vec::new();
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                match self.take(left).filter(|_| !left.is_zero()) {
                    Some(line) if holds(&line) => return Ok(line),
                    Some(line) => seen.push(line),
                    None => {
                        let last = &seen[seen.len().saturating_sub(4)..];
                        return Err(format!(
                            "{what}: not reported; {} lies under the pointer; last lines {last:?}",
                            under(pointer())
                        ));
                    }
                }
            }
        }

        /// Reads until the window says nothing for a while, and counts what it said.
        fn settle(&mut self) -> (State, usize) {
            let mut said = 0;
            while self.take(Duration::from_millis(400)).is_some() {
                said += 1;
            }
            (self.state.unwrap_or_default(), said)
        }

        /// A place of the client area, given in logical units, on the desktop.
        fn at(&self, x: f32, y: f32) -> (i32, i32) {
            let scale = self.state.map_or(1., |state| state.scale);
            let mut point = POINT {
                x: (x * scale).round() as i32,
                y: (y * scale).round() as i32,
            };
            // SAFETY: fills the point given, for a window by its number.
            unsafe { ClientToScreen(self.hwnd, &mut point) };
            (point.x, point.y)
        }

        fn outer(&self) -> RECT {
            let mut outer = RECT::default();
            // SAFETY: fills the rectangle given.
            unsafe { GetWindowRect(self.hwnd, &mut outer) };
            outer
        }

        fn client(&self) -> (i32, i32) {
            let mut area = RECT::default();
            // SAFETY: fills the rectangle given.
            unsafe { GetClientRect(self.hwnd, &mut area) };
            (area.right, area.bottom)
        }

        fn title(&self) -> String {
            let mut units = [0u16; 256];
            // SAFETY: fills the buffer given, whose length is the one said.
            let length = unsafe { GetWindowTextW(self.hwnd, units.as_mut_ptr(), 256) };
            String::from_utf16_lossy(&units[..length.max(0) as usize])
        }

        /// Waits for the example to end by itself.
        fn ended(&mut self, what: &str) -> Outcome {
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                match self.child.try_wait() {
                    Ok(Some(status)) if status.success() => return Ok(()),
                    Ok(Some(status)) => {
                        return Err(format!("{what}: the example ended with {status}"));
                    }
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Ok(None) => return Err(format!("{what}: the example did not end")),
                    Err(error) => return Err(format!("{what}: {error}")),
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

    /// The visible top-level window of a process.
    fn window_of(process: u32) -> HWND {
        struct Search {
            process: u32,
            found: HWND,
        }
        unsafe extern "system" fn each(hwnd: HWND, search: LPARAM) -> i32 {
            // SAFETY: the system passes a window and the pointer `window_of` gave, alive through the call.
            unsafe {
                let search = &mut *(search as *mut Search);
                let mut owner = 0;
                GetWindowThreadProcessId(hwnd, &mut owner);
                if owner == search.process && IsWindowVisible(hwnd) != 0 {
                    search.found = hwnd;
                    return 0;
                }
            }
            1
        }
        let mut search = Search {
            process,
            found: std::ptr::null_mut(),
        };
        // SAFETY: the callback borrows `search` only during the call.
        unsafe { EnumWindows(Some(each), &raw mut search as LPARAM) };
        search.found
    }

    fn send(inputs: &[INPUT]) {
        // SAFETY: the inputs live through the call and their count and size are the ones given.
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<INPUT>() as i32,
            )
        };
        std::thread::sleep(Duration::from_millis(30));
    }

    fn mouse(flags: u32, x: i32, y: i32) -> INPUT {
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
        send(&[mouse(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            part(x, left, width),
            part(y, top, height),
        )]);
    }

    fn button(down: bool) {
        send(&[mouse(
            if down {
                MOUSEEVENTF_LEFTDOWN
            } else {
                MOUSEEVENTF_LEFTUP
            },
            0,
            0,
        )]);
    }

    /// Where the mouse is on the desktop, in pixels.
    fn pointer() -> (i32, i32) {
        let mut at = POINT::default();
        // SAFETY: fills the point given.
        unsafe { GetCursorPos(&mut at) };
        (at.x, at.y)
    }

    /// Presses at one place, travels in steps and lets go. The answer is how far the mouse went, which the
    /// system rounds in its own way.
    fn drag(from: (i32, i32), by: (i32, i32)) -> (i32, i32) {
        point(from.0, from.1);
        let start = pointer();
        button(true);
        for step in 1..=10 {
            point(from.0 + by.0 * step / 10, from.1 + by.1 * step / 10);
        }
        std::thread::sleep(Duration::from_millis(100));
        let end = pointer();
        button(false);
        (end.0 - start.0, end.1 - start.1)
    }

    /// A key by its scan code, with `0xE000` added for a key of the extended set.
    fn key(scan: u16, down: bool) {
        let mut flags = KEYEVENTF_SCANCODE;
        if scan & 0xFF00 == 0xE000 {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        send(&[INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: scan & 0xFF,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }]);
    }

    /// Text sent as if it were typed, the way the emoji panel and other programs send it.
    fn text(text: &str) {
        let mut inputs = Vec::new();
        for unit in text.encode_utf16() {
            for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: 0,
                            wScan: unit,
                            dwFlags: flags,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
            }
        }
        send(&inputs);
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

    /// The screen the window is on and the part of it windows may fill.
    fn screen(hwnd: HWND) -> (RECT, RECT) {
        // SAFETY: fills the structure given, whose size is set.
        unsafe {
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
            (info.rcMonitor, info.rcWork)
        }
    }

    const KEY_A: u16 = 0x1E;
    const SHIFT: u16 = 0x2A;
    const CONTROL: u16 = 0x1D;
    const ENTER: u16 = 0x1C;
    const LEFT: u16 = 0xE04B;

    fn framed(binary: &str, backend: &str) -> Outcome {
        let mut app = App::start(binary, &[backend])?;
        check(app.title() == "Window", "the title is the one asked for")?;
        let opened = app.settle().0;
        check(
            opened.size == (480., 320.),
            "the client area is the size asked for",
        )?;

        // A press on the client area takes the keyboard and reaches the scene.
        let (x, y) = app.at(240., 200.);
        point(x, y);
        button(true);
        button(false);
        app.line("a press", |line| line == "press")?;
        app.until("the keyboard", |state, _| state.focused)?;
        ok("a press takes the keyboard and is heard");

        key(KEY_A, true);
        let down = app.line("a key", |line| line.starts_with("key down"))?;
        check(
            down.contains(r#"key: Character("a")"#)
                && down.contains(r#"text: Some("a")"#)
                && down.contains("code: Some(KeyA)")
                && down.contains("repeat: false"),
            "a key is the letter the layout prints, at its place",
        )?;
        app.line("the letter", |line| line == r#"text "a""#)?;
        key(KEY_A, true);
        let again = app.line("a held key", |line| line.starts_with("key down"))?;
        check(
            again.contains("repeat: true"),
            "a held key repeats without coming up",
        )?;
        key(KEY_A, false);
        app.line("a key up", |line| line.starts_with("key up"))?;
        app.settle();

        key(SHIFT, true);
        key(KEY_A, true);
        let raised = app.line("a shifted key", |line| line.contains("Character("))?;
        key(KEY_A, false);
        key(SHIFT, false);
        check(
            raised.contains(r#"key: Character("A")"#) && raised.contains("Modifiers(1)"),
            "shift raises a letter",
        )?;
        app.settle();

        key(CONTROL, true);
        key(KEY_A, true);
        let chord = app.line("a chord", |line| line.contains("Character("))?;
        key(KEY_A, false);
        key(CONTROL, false);
        check(
            chord.contains(r#"key: Character("a")"#)
                && chord.contains(r#"text: Some("a")"#)
                && chord.contains("Modifiers(2)"),
            "control leaves the letter a letter",
        )?;
        app.settle();

        key(LEFT, true);
        let arrow = app.line("an arrow", |line| line.starts_with("key down"))?;
        key(LEFT, false);
        check(
            arrow.contains("Named(ArrowLeft)") && arrow.contains("code: Some(ArrowLeft)"),
            "a key of the extended set is the one it is",
        )?;
        key(ENTER, true);
        let enter = app.line("enter", |line| line.starts_with("key down"))?;
        key(ENTER, false);
        check(enter.contains("Named(Enter)"), "enter is named")?;
        app.settle();

        text("é😀");
        app.line("sent text", |line| {
            line.starts_with("text ") && line.contains("é😀")
        })?;
        ok("text another program sends is typed");
        app.settle();

        // What the window is asked from inside.
        app.tell("title Probe")?;
        std::thread::sleep(Duration::from_millis(300));
        check(app.title() == "Probe", "the title changes")?;
        let before = app.settle().0;
        let (monitor, work) = screen(app.hwnd);
        app.tell("maximize on")?;
        app.until("maximized", |state, _| state.maximized)?;
        let maximized = app.settle().0;
        let scale = maximized.scale;
        check(
            (maximized.size.0 * scale).round() as i32 == work.right - work.left,
            "maximized, the window is as wide as the work area",
        )?;
        app.tell("maximize off")?;
        app.until("restored", |state, _| !state.maximized)?;
        check(
            app.settle().0.size == before.size,
            "restored to the size it had",
        )?;

        app.tell("fullscreen on")?;
        app.until("fullscreen", |state, _| state.fullscreen)?;
        app.settle();
        let outer = app.outer();
        check(
            (outer.left, outer.top, outer.right, outer.bottom)
                == (monitor.left, monitor.top, monitor.right, monitor.bottom)
                && app.client() == (monitor.right - monitor.left, monitor.bottom - monitor.top),
            "covers the screen",
        )?;
        app.tell("fullscreen off")?;
        app.until("a window again", |state, _| !state.fullscreen)?;
        check(
            app.settle().0.size == before.size,
            "a window again, the size it had",
        )?;

        app.tell("size 600 400")?;
        app.until("the size", |state, _| state.size == (600., 400.))?;
        ok("takes the size asked for");
        app.tell("position 120 90")?;
        app.until("the place", |state, _| state.position == Some((120, 90)))?;
        ok("takes the place asked for");
        app.tell("level top")?;
        std::thread::sleep(Duration::from_millis(300));
        // SAFETY: a question about a window by its number.
        let style = unsafe { GetWindowLongPtrW(app.hwnd, GWL_EXSTYLE) } as u32;
        check(
            style & WS_EX_TOPMOST != 0,
            "stays above the others when asked",
        )?;
        app.tell("level normal")?;

        app.tell("minimize")?;
        app.until("minimized", |state, _| state.minimized)?;
        ok("minimized, and says so");
        // SAFETY: a request about a window by its number: what a press on its task bar button does.
        unsafe { ShowWindow(app.hwnd, SW_RESTORE) };
        app.until("back", |state, _| !state.minimized)?;
        ok("back from the task bar, and says so");
        app.settle();

        // The strip moves the window by the mouse's travel; the handler keeps its turn while the system moves it.
        let start = app.settle().0.position.ok_or("the window has no place")?;
        let travel = drag(app.at(300., 20.), (80, 40));
        let moved = app.settle().0.position.ok_or("the window has no place")?;
        check(
            (moved.0 - start.0, moved.1 - start.1) == travel,
            &format!(
                "a press on the strip moves the window by the mouse's travel: {start:?} to {moved:?}, {travel:?}"
            ),
        )?;

        // A corner resizes it, and the window is told of each size on the way, not only of the last.
        let size = app.settle().0.size;
        let travel = drag(app.at(size.0 - 3., size.1 - 3.), (60, 40));
        let (resized, said) = app.settle();
        check(
            resized.size
                == (
                    size.0 + travel.0 as f32 / scale,
                    size.1 + travel.1 as f32 / scale,
                ),
            &format!(
                "a press on a corner resizes the window by the mouse's travel: {:?}, {travel:?}",
                resized.size
            ),
        )?;
        // A system set to drag an outline tells the window of its size once, when the outline is let go.
        let mut live = 0i32;
        // SAFETY: fills the number given.
        unsafe { SystemParametersInfoW(SPI_GETDRAGFULLWINDOWS, 0, (&raw mut live).cast(), 0) };
        if live != 0 {
            check(
                said >= 3,
                &format!("the window follows the resize as it happens: {said} reports"),
            )?;
        } else {
            println!("skip the system drags an outline, so the resize is one report: {said}");
        }
        drag(
            app.at(resized.size.0 - 3., resized.size.1 - 3.),
            (-900, -900),
        );
        check(
            app.settle().0.size == (200., 120.),
            "the window is never smaller than the least it may be",
        )?;

        // SAFETY: posts to a window by its number: what the close button does.
        unsafe { PostMessageW(app.hwnd, WM_CLOSE, 0, 0) };
        app.ended("a request to close")?;
        ok("a request to close ends the run");
        Ok(())
    }

    fn frameless(binary: &str, backend: &str) -> Outcome {
        let mut app = App::start(binary, &[backend, "frameless"])?;
        app.settle();
        let outer = app.outer();
        check(
            app.client() == (outer.right - outer.left, outer.bottom - outer.top),
            "a window that paints its own frame is all client area",
        )?;
        let start = app.settle().0.position.ok_or("the window has no place")?;
        let travel = drag(app.at(300., 20.), (-40, 60));
        let moved = app.settle().0.position.ok_or("the window has no place")?;
        check(
            (moved.0 - start.0, moved.1 - start.1) == travel,
            &format!(
                "its strip moves it by the mouse's travel: {start:?} to {moved:?}, {travel:?}"
            ),
        )?;
        let (_, work) = screen(app.hwnd);
        app.tell("maximize on")?;
        app.until("maximized", |state, _| state.maximized)?;
        let maximized = app.settle().0;
        check(
            (
                (maximized.size.0 * maximized.scale).round() as i32,
                (maximized.size.1 * maximized.scale).round() as i32,
            ) == (work.right - work.left, work.bottom - work.top),
            "maximized, it fills the work area and no more",
        )?;
        app.tell("close")?;
        app.ended("the application's own close")?;
        ok("the application closes its window");
        Ok(())
    }

    fn quiet(binary: &str, backend: &str) -> Outcome {
        // SAFETY: asks which window has the keyboard.
        let before = unsafe { GetForegroundWindow() };
        let mut app = App::start(binary, &[backend, "popup"])?;
        let state = app.settle().0;
        // SAFETY: asks which window has the keyboard.
        let after = unsafe { GetForegroundWindow() };
        check(
            !state.focused && after == before && after != app.hwnd,
            "a notice opens without taking the keyboard",
        )?;
        check(
            state.position == Some((40, 40)),
            "and opens where it was asked to",
        )?;
        app.tell("close")?;
        app.ended("the notice")
    }

    const THEMES: *const u16 =
        windows_sys::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    const LIGHT: *const u16 = windows_sys::w!("AppsUseLightTheme");

    /// What the person had chosen, which is put back at the end.
    struct Theme(Option<u32>);

    impl Theme {
        fn kept() -> Self {
            let (mut light, mut size) = (0u32, size_of::<u32>() as u32);
            // SAFETY: the names are terminated, and the value lives through the call and has the size said.
            let said = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    THEMES,
                    LIGHT,
                    RRF_RT_REG_DWORD,
                    std::ptr::null_mut(),
                    (&raw mut light).cast(),
                    &raw mut size,
                )
            };
            Self((said == ERROR_SUCCESS).then_some(light))
        }

        /// Does what the system's own settings do as a person chooses there.
        fn choose(light: Option<u32>) {
            // SAFETY: the names are terminated, and what is given lives through the calls and has the size said.
            unsafe {
                match light {
                    Some(light) => RegSetKeyValueW(
                        HKEY_CURRENT_USER,
                        THEMES,
                        LIGHT,
                        REG_DWORD,
                        (&raw const light).cast(),
                        size_of::<u32>() as u32,
                    ),
                    None => RegDeleteKeyValueW(HKEY_CURRENT_USER, THEMES, LIGHT),
                };
                SendMessageTimeoutW(
                    HWND_BROADCAST,
                    WM_SETTINGCHANGE,
                    0,
                    windows_sys::w!("ImmersiveColorSet") as LPARAM,
                    SMTO_ABORTIFHUNG,
                    1000,
                    std::ptr::null_mut(),
                );
            }
        }
    }

    impl Drop for Theme {
        fn drop(&mut self) {
            Self::choose(self.0);
        }
    }

    /// How bright the system paints its frame around the window, between the title and the buttons: 0 to 255.
    fn brightness(app: &App) -> u32 {
        std::thread::sleep(Duration::from_millis(700));
        let outer = app.outer();
        // SAFETY: reads a pixel of the screen.
        let colour = unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let middle = (outer.left + outer.right) / 2;
            let colour = GetPixel(screen, middle, outer.top + 12);
            ReleaseDC(std::ptr::null_mut(), screen);
            colour
        };
        (0..3).map(|at| colour >> (8 * at) & 0xff).sum::<u32>() / 3
    }

    fn chosen(binary: &str, backend: &str) -> Outcome {
        let _kept = Theme::kept();
        Theme::choose(Some(0));
        let mut app = App::start(binary, &[backend])?;
        let first = app.state.and_then(|state| state.dark);
        check(
            first == Some(true),
            "a window is told at first that the person chose dark",
        )?;
        let dark = brightness(&app);
        Theme::choose(Some(1));
        app.until("light", |state, _| state.dark == Some(false))?;
        ok("and that they chose light, while it is open");
        let light = brightness(&app);
        if dark == light {
            println!("skip the system paints one frame for both: {dark}");
        } else {
            check(
                dark < 100 && light > 155,
                &format!("the frame goes with it: {dark} dark, {light} light"),
            )?;
        }
        app.tell("close")?;
        app.ended("the application's own close")
    }

    pub fn all(binary: &str, backend: &str, only: Option<&str>) -> Outcome {
        // SAFETY: said once, before any window: places are then in physical pixels, as the host counts them.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        println!("== {backend}");
        type Part = fn(&str, &str) -> Outcome;
        let parts: [(&str, Part); 4] = [
            ("framed", framed),
            ("frameless", frameless),
            ("popup", quiet),
            ("dark", chosen),
        ];
        for (name, part) in parts {
            if only.is_none_or(|only| only == name) {
                println!("== {name}");
                part(binary, backend)?;
            }
        }
        Ok(())
    }
}
