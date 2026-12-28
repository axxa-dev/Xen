//! Check on Windows that a frame which changes no pixel is not presented, and that the window still shows what it
//! should after everything the system can do to it; see docs/development.md.
//!
//! The counterpart of `bench/repaint.py`: it starts the `pulse` example built with `frame-metrics`, which names
//! every presentation on its standard error, moves the mouse through the system's own input queue, and reads the
//! window's pixels off the screen. Run it on the desktop a person is signed in to:
//! `repaint-probe path\to\pulse.exe [software|gl|vulkan] [held]`. With `held` it only counts the frames an
//! animation presents in a second, left alone and while the system moves the window: the figures to compare
//! between two builds.

#[cfg(not(windows))]
fn main() {
    eprintln!("repaint-probe drives a Win32 window and runs on Windows only");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    let mut words = std::env::args().skip(1);
    let Some(binary) = words.next() else {
        eprintln!("usage: repaint-probe path\\to\\pulse.exe [software|gl|vulkan] [held]");
        std::process::exit(2);
    };
    let backend = words.next().unwrap_or_else(|| "software".to_owned());
    let outcome = if words.next().as_deref() == Some("held") {
        probe::held(&binary, &backend)
    } else {
        probe::exercise(&binary, &backend).and_then(|(unchanged, renderer)| {
            println!("{backend} exact; stationary-content hover presents: {unchanged}; {renderer}");
            probe::held(&binary, &backend)
        })
    };
    match outcome {
        Ok((free, held)) => println!(
            "{backend} animation presents in a second: {free}; while the system moves the window: {held}"
        ),
        Err(error) => {
            println!("FAILED {backend}: {error}");
            std::process::exit(1);
        }
    }
}

#[cfg(windows)]
mod probe {
    use std::{
        io::{BufRead as _, BufReader},
        mem::{size_of, zeroed},
        process::{Child, Command, Stdio},
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        time::{Duration, Instant},
    };
    use window_probe::desktop::{raise, under};
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, ClientToScreen,
            CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject,
            GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
        },
        UI::{
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
                SetProcessDpiAwarenessContext,
            },
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
                MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT,
                SendInput,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, DispatchMessageW, EnumWindows, GetClientRect,
                GetSystemMetrics, GetWindowRect, GetWindowThreadProcessId, HWND_TOP, IsIconic,
                IsWindowVisible, MSG, PM_REMOVE, PeekMessageW, PostMessageW, SM_CXVIRTUALSCREEN,
                SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_MINIMIZE, SW_RESTORE,
                SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos,
                ShowWindow, TranslateMessage, WM_CLOSE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
            },
        },
    };

    type Outcome<T = ()> = Result<T, String>;

    /// The style of the system's own static control that fills its window with white.
    const WHITE: u32 = 0x6;

    /// The example, what it wrote that is not a presentation, and how many presentations it named.
    struct App {
        child: Child,
        frames: Arc<AtomicUsize>,
        notes: Arc<Mutex<Vec<String>>>,
    }

    impl App {
        /// Starts the example with what `PULSE_REPAINT` names: `hover` composes a frame for every move of the
        /// pointer without changing a pixel, `animate` changes one row on every frame.
        fn start(binary: &str, backend: &str, repaint: &str) -> Outcome<Self> {
            let mut child = Command::new(binary)
                .arg(backend)
                .env("PULSE_REPAINT", repaint)
                .env("PULSE_TEXT", "1")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|error| format!("{binary} did not start: {error}"))?;
            let frames = Arc::new(AtomicUsize::new(0));
            let notes = Arc::new(Mutex::new(Vec::new()));
            let (count, kept) = (frames.clone(), notes.clone());
            let errors = BufReader::new(child.stderr.take().unwrap());
            std::thread::spawn(move || {
                for line in errors.lines().map_while(Result::ok) {
                    if line.starts_with("frame_ns ") {
                        count.fetch_add(1, Ordering::Relaxed);
                    } else {
                        kept.lock().unwrap().push(line);
                    }
                }
            });
            Ok(Self {
                child,
                frames,
                notes,
            })
        }

        fn frames(&self) -> usize {
            self.frames.load(Ordering::Relaxed)
        }

        fn said(&self) -> String {
            self.notes.lock().unwrap().join(" | ")
        }

        /// The window, once the example has presented a frame in it.
        fn window(&self) -> Outcome<HWND> {
            let hwnd = window_of(self.child.id())?;
            // To the corner of the desktop, so that a small screen shows all of it it can; and in front.
            // SAFETY: requests about a window that exists.
            unsafe {
                SetWindowPos(hwnd, HWND_TOP, 0, 0, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
                SetForegroundWindow(hwnd);
            }
            raise(hwnd);
            let deadline = Instant::now() + Duration::from_secs(20);
            while self.frames() == 0 {
                if Instant::now() > deadline {
                    return Err(format!("no frame was presented: {}", self.said()));
                }
                pause(50);
            }
            pause(800);
            // The pixels are read off the screen: those of a window that lies over this one never change.
            let (x, y, width, height) = client(hwnd);
            let seen = under((x + width / 2, y + height / 2));
            if !seen.starts_with("XenWindow ") {
                return Err(format!("{seen} lies over the window"));
            }
            Ok(hwnd)
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn pause(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    /// The visible window of a process, once it has one.
    fn window_of(process: u32) -> Outcome<HWND> {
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
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let mut search = Search {
                process,
                found: std::ptr::null_mut(),
            };
            // SAFETY: the callback borrows `search` only during the call.
            unsafe { EnumWindows(Some(each), &raw mut search as LPARAM) };
            if !search.found.is_null() {
                return Ok(search.found);
            }
            if Instant::now() > deadline {
                return Err("the example opened no window".into());
            }
            pause(50);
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
        send(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            part(x, left, width),
            part(y, top, height),
        );
    }

    fn send(flags: u32, x: i32, y: i32) {
        let input = INPUT {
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
        };
        // SAFETY: one input, alive through the call, of the size given.
        unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
        pause(15);
    }

    fn click(x: i32, y: i32) {
        point(x, y);
        send(MOUSEEVENTF_LEFTDOWN, 0, 0);
        send(MOUSEEVENTF_LEFTUP, 0, 0);
    }

    /// The window's client area on the desktop: left, top, width, height.
    fn client(hwnd: HWND) -> (i32, i32, i32, i32) {
        let mut area = RECT::default();
        let mut origin = POINT::default();
        // SAFETY: both calls fill the structures given.
        unsafe {
            GetClientRect(hwnd, &mut area);
            ClientToScreen(hwnd, &mut origin);
        }
        (origin.x, origin.y, area.right, area.bottom)
    }

    /// The pixels the screen shows in an area of the desktop, a row after another, without the pointer.
    fn pixels((x, y, width, height): (i32, i32, i32, i32)) -> Outcome<Vec<u32>> {
        let mut pixels = vec![0u32; (width * height) as usize];
        // SAFETY: every object made here is released here; the buffer holds `width * height` pixels of 32 bits,
        // which is what the header asks for.
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let memory = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let previous = SelectObject(memory, bitmap);
            let copied = BitBlt(
                memory,
                0,
                0,
                width,
                height,
                screen,
                x,
                y,
                SRCCOPY | CAPTUREBLT,
            );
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
            let rows = GetDIBits(
                memory,
                bitmap,
                0,
                height as u32,
                pixels.as_mut_ptr().cast(),
                &mut info,
                DIB_RGB_COLORS,
            );
            DeleteObject(bitmap);
            DeleteDC(memory);
            ReleaseDC(std::ptr::null_mut(), screen);
            if copied == 0 || rows != height {
                return Err("the screen could not be read".into());
            }
        }
        // The top byte is not a colour.
        for pixel in &mut pixels {
            *pixel &= 0xff_ffff;
        }
        Ok(pixels)
    }

    /// The part of a picture `width` wide that starts at its top left corner.
    fn corner(pixels: &[u32], width: i32, (w, h): (i32, i32)) -> Vec<u32> {
        (0..h)
            .flat_map(|row| {
                let start = (row * width) as usize;
                pixels[start..start + w as usize].iter().copied()
            })
            .collect()
    }

    /// A picture of a client area without its two lower corners. Where a graphics card composes the desktop, the system
    /// rounds a framed window by 8 units, and what lies behind it shows there.
    fn uncut(mut pixels: Vec<u32>, width: i32, scale: f32) -> Vec<u32> {
        let (rows, radius) = (pixels.len() as i32 / width, (8. * scale).ceil() as i32);
        for row in rows - radius..rows {
            for column in (0..radius).chain(width - radius..width) {
                pixels[(row * width + column) as usize] = 0;
            }
        }
        pixels
    }

    /// Lets the windows of this thread answer what the system sent them.
    fn pump() {
        // SAFETY: the message is filled by the system and handed back to it.
        unsafe {
            let mut message: MSG = zeroed();
            while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    pub(super) fn exercise(binary: &str, backend: &str) -> Outcome<(usize, String)> {
        // SAFETY: a setting of this process, made before it has a window.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let app = App::start(binary, backend, "hover")?;
        let hwnd = app.window()?;
        // SAFETY: a question about a window that exists.
        let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.;
        let shot = |area: (i32, i32, i32, i32)| {
            point(1, 1);
            pause(420);
            pixels(area).map(|seen| uncut(seen, area.2, scale))
        };
        let same = |reference: &[u32], current: &[u32], step: &str| {
            let differing = |at: &usize| reference[*at] != current[*at];
            match (0..reference.len()).find(differing) {
                None => Ok(()),
                Some(first) => {
                    // As many columns as the window has now.
                    let width = client(hwnd).2.max(1) as usize;
                    Err(format!(
                        "pixel mismatch after {step}: {} pixels differ, the first at column {} of row {}",
                        (first..reference.len()).filter(differing).count(),
                        first % width,
                        first / width
                    ))
                }
            }
        };
        let area = client(hwnd);
        let (x, y, width, height) = area;
        let reference = shot(area)?;
        let sweep = || {
            for step in 0..18 {
                point(x + 55 + step * 7, y + 81);
            }
        };
        let start = app.frames();
        sweep();
        same(
            &reference,
            &shot(area)?,
            "a pointer moving over what does not change",
        )?;
        let unchanged = app.frames() - start;
        if unchanged != 0 {
            return Err(format!("{unchanged} unnecessary presents"));
        }

        // Another window over a part of it, then gone.
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: the class is the system's own and its name lives through the call.
        let cover = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP | WS_VISIBLE | WHITE,
                x + 215,
                y + 145,
                445,
                330,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if cover.is_null() {
            return Err("no window to cover the example with".into());
        }
        pump();
        pause(200);
        pump();
        if shot(area)? == reference {
            return Err("the example was not covered".into());
        }
        sweep();
        // SAFETY: a window this thread made.
        unsafe { DestroyWindow(cover) };
        pump();
        sweep();
        same(&reference, &shot(area)?, "being uncovered")?;

        // Smaller by the system's own means.
        let start = app.frames();
        let mut outer = RECT::default();
        // SAFETY: fills the structure given; then a request about a window that exists.
        unsafe {
            GetWindowRect(hwnd, &mut outer);
            SetWindowPos(
                hwnd,
                HWND_TOP,
                0,
                0,
                outer.right - outer.left - 100,
                outer.bottom - outer.top - 80,
                SWP_NOMOVE | SWP_NOZORDER,
            );
        }
        pause(600);
        let area = client(hwnd);
        if (area.2, area.3) != (width - 100, height - 80) {
            return Err(format!("the client area became {}x{}", area.2, area.3));
        }
        let cropped = uncut(corner(&reference, width, (area.2, area.3)), area.2, scale);
        let resized = shot(area)?;
        same(&cropped, &resized, "a resize")?;
        if app.frames() == start {
            return Err("no presentation on resize".into());
        }

        // Put away and brought back.
        // SAFETY: requests about a window that exists.
        unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
        pause(700);
        // SAFETY: a question about a window that exists.
        if unsafe { IsIconic(hwnd) } == 0 || shot(area)? == cropped {
            return Err("the window did not minimize".into());
        }
        // SAFETY: as above.
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
        pause(700);
        sweep();
        if client(hwnd) != area {
            return Err("the window came back elsewhere".into());
        }
        same(&cropped, &shot(area)?, "a restore")?;

        // A press changes one row; a second press puts it back.
        click(x + 80, y + 100);
        pause(200);
        let changed = shot(area)?;
        let rows: Vec<i32> = (0..area.3)
            .filter(|row| {
                let at = (row * area.2) as usize;
                changed[at..at + area.2 as usize] != cropped[at..at + area.2 as usize]
            })
            .collect();
        if rows.is_empty() || rows.len() > 40 || rows[rows.len() - 1] - rows[0] >= 40 {
            return Err(format!("a press changed {} rows", rows.len()));
        }
        click(x + 80, y + 100);
        pause(200);
        same(&cropped, &shot(area)?, "an edit put back")?;
        // SAFETY: a request to a window that exists.
        unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
        let renderer = app
            .notes
            .lock()
            .unwrap()
            .iter()
            .find(|note| note.starts_with("renderer"))
            .cloned();
        Ok((unchanged, renderer.unwrap_or_default()))
    }

    /// How many frames an animating example presents in a second, left alone and then while the system holds its
    /// loop to move the window: the mouse is down on the caption and travelling.
    pub(super) fn held(binary: &str, backend: &str) -> Outcome<(usize, usize)> {
        // SAFETY: a setting of this process; a second call changes nothing.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let app = App::start(binary, backend, "animate")?;
        let hwnd = app.window()?;
        let (x, y, width, _) = client(hwnd);
        point(x + width / 2, y - 12);
        let start = app.frames();
        pause(1000);
        let free = app.frames() - start;
        send(MOUSEEVENTF_LEFTDOWN, 0, 0);
        pause(300);
        let start = app.frames();
        let began = Instant::now();
        let mut step = 0;
        while began.elapsed() < Duration::from_secs(1) {
            step += 1;
            point(x + width / 2 + step % 40, y - 12 + step % 30);
            pause(18);
        }
        let held = app.frames() - start;
        send(MOUSEEVENTF_LEFTUP, 0, 0);
        // SAFETY: a request to a window that exists.
        unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
        if free < 10 || held < 10 {
            return Err(format!(
                "an animation presents {free} frames in a second, and {held} while the system moves the window"
            ));
        }
        Ok((free, held))
    }
}
