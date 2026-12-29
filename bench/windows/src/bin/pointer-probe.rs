//! A pen and a finger over the example `pointers` on Windows, which says all that they do to it: see docs/development.md.
//!
//! The system is told of both as the driver of a screen that feels them would tell it. Run it on the desktop a person is
//! signed in to: `pointer-probe path\to\pointers.exe [software|gl|vulkan]`.

#[cfg(windows)]
fn main() {
    let mut words = std::env::args().skip(1);
    let Some(binary) = words.next() else {
        eprintln!("usage: pointer-probe path\\to\\pointers.exe [software|gl|vulkan]");
        std::process::exit(2);
    };
    let backend = words.next().unwrap_or_else(|| "software".into());
    match probe::all(&binary, &backend) {
        Ok(()) => println!("{backend}: a pen and a finger work"),
        Err(error) => {
            eprintln!("{backend}: {error}");
            std::process::exit(1);
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("this probe runs on Windows");
    std::process::exit(2);
}

#[cfg(windows)]
mod probe {
    use std::{
        io::{BufRead as _, BufReader},
        mem::zeroed,
        process::{Child, Command, Stdio},
        sync::mpsc::{Receiver, channel},
        time::{Duration, Instant},
    };
    use window_probe::{Outcome, check, desktop::Finger, ok, pause};
    use windows_sys::Win32::{
        Foundation::POINT,
        UI::{
            Controls::{
                CreateSyntheticPointerDevice, DestroySyntheticPointerDevice,
                HSYNTHETICPOINTERDEVICE, POINTER_FEEDBACK_NONE, POINTER_TYPE_INFO,
            },
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Input::Pointer::{
                InjectSyntheticPointerInput, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT,
                POINTER_FLAG_INRANGE, POINTER_FLAG_UP, POINTER_FLAG_UPDATE, POINTER_FLAGS,
            },
            WindowsAndMessaging::{
                GetSystemMetrics, PEN_FLAG_BARREL, PEN_MASK_PRESSURE, PT_PEN, SM_CXSCREEN,
                SM_CYSCREEN,
            },
        },
    };

    struct Program {
        child: Child,
        lines: Receiver<String>,
        said: Vec<String>,
    }

    impl Program {
        fn start(binary: &str, backend: &str) -> Outcome<Self> {
            // A renderer that changes under a pen at rest is a window of its own on Windows: the pen leaves for it.
            let mut child = Command::new(binary)
                .env("XEN_SOFTWARE_FIRST", "0")
                .arg(backend)
                .stdout(Stdio::piped())
                .spawn()
                .map_err(|error| format!("{binary}: {error}"))?;
            let out = child.stdout.take().ok_or("no standard output")?;
            let (send, lines) = channel();
            std::thread::spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if send.send(line).is_err() {
                        break;
                    }
                }
            });
            Ok(Self {
                child,
                lines,
                said: Vec::new(),
            })
        }

        /// Waits for a line that begins with this, and forgets what was said until then.
        fn says(&mut self, wanted: &str) -> Outcome {
            let until = Instant::now() + Duration::from_secs(10);
            loop {
                let left = until.saturating_duration_since(Instant::now());
                match self.lines.recv_timeout(left) {
                    Ok(line) if line.starts_with(wanted) => {
                        self.said.clear();
                        ok(&line);
                        return Ok(());
                    }
                    Ok(line) => self.said.push(line),
                    Err(_) => return Err(format!("no {wanted:?}, but {:?}", self.said)),
                }
            }
        }

        /// All that is said in the time after something was done.
        fn after(&mut self) -> Vec<String> {
            pause(300);
            std::mem::take(&mut self.said)
                .into_iter()
                .chain(self.lines.try_iter())
                .collect()
        }
    }

    impl Drop for Program {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// A pen over the screen, which need not be one that feels any.
    struct Pen {
        device: HSYNTHETICPOINTERDEVICE,
        at: (i32, i32),
        barrel: bool,
    }

    impl Pen {
        fn new() -> Outcome<Self> {
            // SAFETY: a request for this process.
            let device = unsafe { CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_NONE) };
            if device.is_null() {
                let error = std::io::Error::last_os_error();
                return Err(format!("the system takes no pen: {error}"));
            }
            Ok(Self {
                device,
                at: (0, 0),
                barrel: false,
            })
        }

        fn says(&self, flags: POINTER_FLAGS) -> Outcome {
            // SAFETY: one pen, whose other fields may be zero, alive through the call, and a device that is still there.
            let taken = unsafe {
                let mut told: POINTER_TYPE_INFO = zeroed();
                told.r#type = PT_PEN;
                let pen = &mut told.Anonymous.penInfo;
                pen.pointerInfo.pointerType = PT_PEN;
                pen.pointerInfo.pointerFlags = flags;
                pen.pointerInfo.ptPixelLocation = POINT {
                    x: self.at.0,
                    y: self.at.1,
                };
                pen.penFlags = if self.barrel { PEN_FLAG_BARREL } else { 0 };
                pen.penMask = PEN_MASK_PRESSURE;
                pen.pressure = if flags & POINTER_FLAG_INCONTACT != 0 {
                    512
                } else {
                    0
                };
                InjectSyntheticPointerInput(self.device, &told, 1)
            };
            if taken == 0 {
                let error = std::io::Error::last_os_error();
                return Err(format!("a pen at {:?} is not taken: {error}", self.at));
            }
            pause(20);
            Ok(())
        }

        fn over(&mut self, at: (i32, i32)) -> Outcome {
            self.at = at;
            self.says(POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE)
        }

        fn down(&mut self) -> Outcome {
            self.says(POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT)
        }

        fn drags(&mut self, to: (i32, i32)) -> Outcome {
            self.at = to;
            self.says(POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT)
        }

        fn up(&mut self) -> Outcome {
            self.says(POINTER_FLAG_UP | POINTER_FLAG_INRANGE)
        }

        fn away(&mut self) -> Outcome {
            self.says(POINTER_FLAG_UPDATE)
        }
    }

    impl Drop for Pen {
        fn drop(&mut self) {
            // SAFETY: the device is this one's, and nothing uses it any more.
            unsafe { DestroySyntheticPointerDevice(self.device) };
        }
    }

    pub fn all(binary: &str, backend: &str) -> Outcome {
        // SAFETY: said before this process has a window: places are physical pixels.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        // SAFETY: questions about the screen.
        let (width, height) =
            unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        // The middle of each of the four parts of the window.
        let part = |at: i32| (width * (2 * at + 1) / 8, height / 2);
        let (plain, list, every) = (part(0), part(1), part(2));
        let mut program = Program::start(binary, backend)?;
        program.says("frame ")?;
        // It asked for the whole screen, and may be still on its way there.
        pause(1500);
        program.after();

        let mut pen = Pen::new()?;
        pen.over(plain)?;
        pen.over((plain.0 + 9, plain.1))?;
        program.says("Plain Hover { phase: Enter")?;
        program.says("lit Some(Plain)")?;

        pen.barrel = true;
        pen.down()?;
        pen.up()?;
        pen.barrel = false;
        program.says("Plain Secondary")?;
        let more = program.after();
        check(
            !more.iter().any(|line| line.contains("Press")),
            &format!("the button of the pen asks for a menu and presses nothing: {more:?}"),
        )?;

        for _ in 0..2 {
            pen.down()?;
            pen.up()?;
            program.says("down Pen")?;
            program.says("Plain Press")?;
        }

        pen.over(every)?;
        program.says("Plain Hover { phase: Leave")?;
        for (barrel, button) in [(true, "Secondary"), (false, "Primary")] {
            pen.barrel = barrel;
            pen.down()?;
            // The button on the barrel may come up before the tip does. What was pressed is what is let go.
            pen.barrel = false;
            pen.up()?;
            program.says(&format!("Every Button {button} Down"))?;
            program.says(&format!("Every Button {button} Up"))?;
        }

        pen.over(list)?;
        pen.down()?;
        for step in 1..=5 {
            pen.drags((list.0, list.1 - 12 * step))?;
        }
        pen.up()?;
        program.says("List Scroll(Pixels")?;

        pen.over(plain)?;
        program.says("Plain Hover { phase: Enter")?;
        pen.away()?;
        program.says("Plain Hover { phase: Leave")?;

        let mut finger = Finger::new()?;
        finger.down(plain)?;
        finger.up()?;
        program.says("touch ")?;
        program.says("Plain Press")
    }
}
