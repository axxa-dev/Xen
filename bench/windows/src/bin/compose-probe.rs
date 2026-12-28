//! Compose with the system's Japanese input method in the `fields` example; see docs/development.md.
//!
//! The counterpart of `bench/compose.py`: what is composed in a field stays there, and a password is typed as it is, into a
//! field for one and into a row that takes it as a terminal does, for as long as that is asked for one. Run it on the
//! desktop a person is signed in to who has Japanese among their languages, with its basic typing installed:
//! `compose-probe path\to\fields.exe [software|gl|vulkan]`.

#[cfg(not(windows))]
fn main() {
    eprintln!("compose-probe drives Win32 windows and runs on Windows only");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let Some((binary, words)) = words.split_first() else {
        eprintln!("usage: compose-probe path\\to\\fields.exe [software|gl|vulkan]");
        std::process::exit(2);
    };
    let backend = words.first().map_or("software", String::as_str);
    if let Err(error) = probe::all(binary, backend) {
        println!("FAILED {backend}: {error}");
        std::process::exit(1);
    }
    println!("compose: {backend} takes a text from an input method, and a password from the keys");
}

#[cfg(windows)]
mod probe {
    use std::time::{Duration, Instant};
    use window_probe::{
        Outcome, check,
        desktop::{KEY_A, Other, button, point, press, raise},
        example::{App, window_of},
        ok, pause,
    };
    use windows_sys::Win32::{
        Foundation::{HWND, POINT},
        Graphics::Gdi::ClientToScreen,
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Input::{
                Ime::{
                    IME_CMODE_FULLSHAPE, IME_CMODE_NATIVE, IME_CMODE_ROMAN, ImmGetDefaultIMEWnd,
                },
                KeyboardAndMouse::{GetKeyboardLayout, LoadKeyboardLayoutW},
            },
            WindowsAndMessaging::{
                GetWindowThreadProcessId, PostMessageW, SendMessageW, WM_IME_CONTROL,
                WM_INPUTLANGCHANGEREQUEST,
            },
        },
    };

    const KEY_K: u16 = 0x25;
    const ENTER: u16 = 0x1C;
    const TEXT: usize = 0;
    const PASSWORD: usize = 1;
    const TERMINAL: usize = 2;
    /// The row that has the terminal ask for a password, or no more.
    const ASKS: usize = 3;
    const ROWS: [&str; 3] = ["text", "password", "terminal"];
    /// What `K` and `A` compose.
    const KA: &str = "\u{304B}";
    // What the window of an input method can be asked for, in no header for this language.
    const SET_CONVERSION_MODE: usize = 2;
    const SET_OPEN: usize = 6;

    struct Fields {
        app: App,
        hwnd: HWND,
        said: [String; 3],
    }

    impl Fields {
        fn press(&mut self, row: usize) -> Outcome {
            let mut at = POINT {
                x: 40,
                y: 25 + 40 * row as i32,
            };
            // SAFETY: fills the point given, for a window by its number.
            unsafe { ClientToScreen(self.hwnd, &mut at) };
            point(at.x - 8, at.y);
            point(at.x, at.y);
            button(true);
            button(false);
            self.app.settle();
            Ok(())
        }

        /// Waits until a row says that it has this text, and that so much of it is still being composed.
        fn has(&mut self, row: usize, text: &str, composed: &str) -> Outcome {
            let line = format!("{}\t{text}\t{composed}", ROWS[row]);
            self.app
                .until(&format!("{line:?}"), |said| said == line)
                .map(drop)
        }

        /// Types two keys into a row, which are one letter for the input method and two for a password.
        fn takes(&mut self, row: usize, secret: bool) -> Outcome {
            for key in [KEY_K, KEY_A] {
                press(key, true);
                press(key, false);
                pause(60);
            }
            if secret {
                self.said[row] += "ka";
                let text = self.said[row].clone();
                self.has(row, &text, "")?;
                ok(&format!("{}: typed as it is, {text:?}", ROWS[row]));
                return Ok(());
            }
            self.said[row] += KA;
            let text = self.said[row].clone();
            self.has(row, &text, KA)?;
            press(ENTER, true);
            press(ENTER, false);
            self.has(row, &text, "")?;
            ok(&format!("{}: composed, {text:?}", ROWS[row]));
            Ok(())
        }
    }

    /// Has the window's keys go to the Japanese input method, which begins with the letters of a word.
    fn japanese(hwnd: HWND) -> Outcome {
        // SAFETY: a name that ends in a zero, and requests about a window by its number.
        unsafe {
            let layout = LoadKeyboardLayoutW(windows_sys::w!("00000411"), 0);
            PostMessageW(hwnd, WM_INPUTLANGCHANGEREQUEST, 0, layout as isize);
            let thread = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
            let deadline = Instant::now() + Duration::from_secs(5);
            while GetKeyboardLayout(thread) as usize & 0xffff != 0x0411 {
                if Instant::now() > deadline {
                    return Err("the person has no Japanese keyboard".into());
                }
                pause(20);
            }
            pause(500);
            let method = ImmGetDefaultIMEWnd(hwnd);
            let mode = IME_CMODE_NATIVE | IME_CMODE_FULLSHAPE | IME_CMODE_ROMAN;
            SendMessageW(method, WM_IME_CONTROL, SET_OPEN, 1);
            SendMessageW(method, WM_IME_CONTROL, SET_CONVERSION_MODE, mode as isize);
        }
        Ok(())
    }

    pub fn all(binary: &str, backend: &str) -> Outcome {
        // SAFETY: said once, before any window: places are then in physical pixels, as the host counts them.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let _behind = Other::everywhere()?;
        let app = App::start(binary, &[backend], None)?;
        let deadline = Instant::now() + Duration::from_secs(20);
        let hwnd = loop {
            match window_of(app.process, "Fields") {
                Some(hwnd) => break hwnd,
                None if Instant::now() > deadline => return Err("the window is not there".into()),
                None => pause(50),
            }
        };
        pause(500);
        raise(hwnd);
        let mut fields = Fields {
            app,
            hwnd,
            said: Default::default(),
        };
        fields.press(TEXT)?;
        japanese(hwnd)?;
        fields.takes(TEXT, false)?;
        fields.press(PASSWORD)?;
        fields.takes(PASSWORD, true)?;
        fields.press(TEXT)?;
        fields.takes(TEXT, false)?;
        // A row that asks for a password while it is written in.
        fields.press(TERMINAL)?;
        fields.takes(TERMINAL, false)?;
        fields.press(ASKS)?;
        fields.takes(TERMINAL, true)?;
        fields.press(ASKS)?;
        fields.takes(TERMINAL, false)?;
        check(
            matches!(fields.app.child.try_wait(), Ok(None)),
            "the program goes on",
        )
    }
}
