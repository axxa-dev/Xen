//! The mouse and the keyboard, driven through the system's own input queue, and what the screen shows.

use crate::{Outcome, pause};
use std::{
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::channel,
    },
    thread::JoinHandle,
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLACK_BRUSH, BitBlt, CAPTUREBLT,
        CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
        GetDIBits, GetStockObject, ReleaseDC, SRCCOPY, SelectObject, WHITE_BRUSH,
    },
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
            KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
            MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
            MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput,
        },
        Input::Pointer::{
            InitializeTouchInjection, InjectTouchInput, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT,
            POINTER_FLAG_INRANGE, POINTER_FLAG_UP, POINTER_FLAG_UPDATE, POINTER_FLAGS,
            POINTER_TOUCH_INFO, TOUCH_FEEDBACK_NONE,
        },
        Shell::{ABE_RIGHT, ABM_NEW, ABM_REMOVE, ABM_SETPOS, APPBARDATA, SHAppBarMessage},
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GA_ROOT, GetAncestor, GetClassNameW,
            GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowRect, GetWindowTextW,
            HWND_NOTOPMOST, HWND_TOPMOST, PT_TOUCH, PostThreadMessageW, RegisterClassExW,
            SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
            SPI_GETDRAGFULLWINDOWS, SPI_GETWORKAREA, SPI_SETDRAGFULLWINDOWS, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, SystemParametersInfoW, WM_APP, WM_QUIT,
            WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE, WindowFromPoint,
        },
    },
};

pub const KEY_A: u16 = 0x1E;
pub const KEY_B: u16 = 0x30;
pub const ALT: u16 = 0x38;
pub const F4: u16 = 0x3E;
pub const SPACE: u16 = 0x39;
pub const ESCAPE: u16 = 0x01;
// Keys that say another byte before their own.
pub const WINDOWS: u16 = 0xE05B;
pub const LEFT: u16 = 0xE04B;
pub const RIGHT: u16 = 0xE04D;
/// A button of the mouse that goes down and up.
pub const PRESSED: [INPUT; 2] = [
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0),
    mouse(MOUSEEVENTF_LEFTUP, 0, 0),
];

/// Has a window be dragged with its contents, and puts back at the end what the desktop did before.
pub struct Dragged(i32);

impl Dragged {
    pub fn whole() -> Self {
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
pub struct Restless {
    over: Arc<AtomicBool>,
    hand: Option<JoinHandle<()>>,
}

impl Restless {
    pub fn new(act: impl Fn(u32) + Send + 'static) -> Self {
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

/// A plain window that is none of the example's, from its opening until it is dropped. It is black, unless it is to be
/// bright.
pub struct Other {
    pub hwnd: HWND,
    thread: u32,
    loops: Option<JoinHandle<()>>,
}

impl Other {
    /// Over the whole desktop, so that nothing but the example has a colour that is looked for. A press on it changes
    /// nothing.
    pub fn everywhere() -> Outcome<Self> {
        Self::behind(false)
    }

    /// The same in white: what is seen through a window shows.
    pub fn bright() -> Outcome<Self> {
        Self::behind(true)
    }

    fn behind(bright: bool) -> Outcome<Self> {
        let this = Self::open(desktop(), WS_EX_NOACTIVATE, bright)?;
        raise(this.hwnd);
        Ok(this)
    }

    /// The window of another program, which comes to the front and takes the keyboard if it is pressed.
    pub fn program(area: (i32, i32, i32, i32)) -> Outcome<Self> {
        Self::open(area, 0, false)
    }

    fn open(
        (x, y, width, height): (i32, i32, i32, i32),
        style: u32,
        bright: bool,
    ) -> Outcome<Self> {
        let (send, opened) = channel();
        let loops = std::thread::spawn(move || {
            let (class, brush) = if bright {
                (windows_sys::w!("XenProbeBright"), WHITE_BRUSH)
            } else {
                (windows_sys::w!("XenProbeOther"), BLACK_BRUSH)
            };
            // SAFETY: the class names a procedure of the system's, which a second registration leaves as it is; the
            // structures live through the calls, and the window ends with the thread that made it.
            unsafe {
                let mut description: WNDCLASSEXW = zeroed();
                description.cbSize = size_of::<WNDCLASSEXW>() as u32;
                description.lpfnWndProc = Some(DefWindowProcW);
                description.hbrBackground = GetStockObject(brush);
                description.lpszClassName = class;
                RegisterClassExW(&description);
                let hwnd = CreateWindowExW(
                    style | WS_EX_TOOLWINDOW,
                    class,
                    null(),
                    WS_POPUP | WS_VISIBLE,
                    x,
                    y,
                    width,
                    height,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null(),
                );
                let _ = send.send((hwnd as isize, GetCurrentThreadId()));
                let mut message = zeroed();
                while !hwnd.is_null() && GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                    DispatchMessageW(&message);
                }
            }
        });
        let (hwnd, thread) = opened.recv().map_err(|error| error.to_string())?;
        if hwnd == 0 {
            return Err("no window of another program could be opened".into());
        }
        Ok(Self {
            hwnd: hwnd as HWND,
            thread,
            loops: Some(loops),
        })
    }
}

impl Drop for Other {
    fn drop(&mut self) {
        // SAFETY: posts to a thread by its number, which runs until it hears this.
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
        if let Some(loops) = self.loops.take() {
            let _ = loops.join();
        }
    }
}

/// A bar of another program along the right edge of the screen, which windows are to leave free, until it is dropped.
pub struct Bar(Other);

impl Bar {
    pub fn right(width: i32) -> Outcome<Self> {
        let (left, top, wide, high) = desktop();
        let this = Self(Other::program((left + wide - width, top, width, high))?);
        for message in [ABM_NEW, ABM_SETPOS] {
            this.tell(message);
        }
        Ok(this)
    }

    fn tell(&self, message: u32) {
        let mut area = RECT::default();
        // SAFETY: questions and requests about a window by its number, with structures whose size is set, alive through
        // the calls.
        unsafe {
            GetWindowRect(self.0.hwnd, &mut area);
            let mut bar: APPBARDATA = zeroed();
            bar.cbSize = size_of::<APPBARDATA>() as u32;
            bar.hWnd = self.0.hwnd;
            bar.uCallbackMessage = WM_APP;
            bar.uEdge = ABE_RIGHT;
            bar.rc = area;
            SHAppBarMessage(message, &mut bar);
        }
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        self.tell(ABM_REMOVE);
    }
}

/// What bars leave of the screen: its left, its top, its width and its height.
pub fn work_area() -> (i32, i32, i32, i32) {
    let mut area = RECT::default();
    // SAFETY: fills the rectangle given.
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0) };
    (
        area.left,
        area.top,
        area.right - area.left,
        area.bottom - area.top,
    )
}

/// Puts these in the system's input queue, with nothing between them.
pub fn send(inputs: &[INPUT]) {
    // SAFETY: so many inputs, alive through the call, of the size given.
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
}

pub const fn mouse(flags: u32, x: i32, y: i32) -> INPUT {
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
pub fn point(x: i32, y: i32) {
    send(&[placed(x, y)]);
    pause(15);
}

/// The bounds of the whole desktop: its left, its top, its width and its height.
pub fn desktop() -> (i32, i32, i32, i32) {
    // SAFETY: questions about the desktop.
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

/// The mouse coming to a place on the desktop.
pub fn placed(x: i32, y: i32) -> INPUT {
    let (left, top, width, height) = desktop();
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

/// Puts a window before every ordinary one. A program that is started opens its first window behind the program that was
/// in front, unless the system lets it come forward, and that one may come to the front again a moment later. The
/// keyboard stays where it is.
#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "a window's number is no address, and the system knows which are windows"
)]
pub fn raise(hwnd: HWND) {
    for place in [HWND_TOPMOST, HWND_NOTOPMOST] {
        let still = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: a request about a window by its number.
        unsafe { SetWindowPos(hwnd, place, 0, 0, 0, 0, still) };
    }
}

/// The class and the title of the window a press at this place goes to.
pub fn under((x, y): (i32, i32)) -> String {
    let mut names = [[0; 64]; 2];
    // SAFETY: questions about the desktop, and each name is as long as is said.
    unsafe {
        let hwnd = GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT);
        GetClassNameW(hwnd, names[0].as_mut_ptr(), 64);
        GetWindowTextW(hwnd, names[1].as_mut_ptr(), 64);
    }
    names
        .map(|name| {
            let end = name
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(name.len());
            String::from_utf16_lossy(&name[..end])
        })
        .join(" ")
}

/// Where the mouse is on the desktop. The system rounds its travel in its own way.
pub fn pointer() -> (i32, i32) {
    let mut at = POINT::default();
    // SAFETY: fills the point given.
    unsafe { GetCursorPos(&mut at) };
    (at.x, at.y)
}

/// Moves the mouse from one place to another as a hand does.
pub fn glide(from: (i32, i32), to: (i32, i32)) {
    for step in 1..=10 {
        point(
            from.0 + (to.0 - from.0) * step / 10,
            from.1 + (to.1 - from.1) * step / 10,
        );
    }
}

pub fn button(down: bool) {
    let flags = if down {
        MOUSEEVENTF_LEFTDOWN
    } else {
        MOUSEEVENTF_LEFTUP
    };
    send(&[mouse(flags, 0, 0)]);
    pause(15);
}

/// The button that asks for a menu.
pub fn second_button(down: bool) {
    let flags = if down {
        MOUSEEVENTF_RIGHTDOWN
    } else {
        MOUSEEVENTF_RIGHTUP
    };
    send(&[mouse(flags, 0, 0)]);
    pause(15);
}

/// A finger on the screen, which need not be one that feels any. The mouse stays where it is.
pub struct Finger {
    pub at: (i32, i32),
    down: bool,
}

impl Finger {
    pub fn new() -> Outcome<Self> {
        // SAFETY: a request for this process.
        if unsafe { InitializeTouchInjection(1, TOUCH_FEEDBACK_NONE) } == 0 {
            return Err(format!(
                "the system takes no touches: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(Self {
            at: (0, 0),
            down: false,
        })
    }

    fn says(&self, flags: POINTER_FLAGS) -> Outcome {
        // SAFETY: one contact, whose other fields may be zero, alive through the call.
        let taken = unsafe {
            let mut contact: POINTER_TOUCH_INFO = zeroed();
            contact.pointerInfo.pointerType = PT_TOUCH;
            contact.pointerInfo.pointerFlags = flags;
            contact.pointerInfo.ptPixelLocation = POINT {
                x: self.at.0,
                y: self.at.1,
            };
            InjectTouchInput(1, &contact)
        };
        if taken == 0 {
            let error = std::io::Error::last_os_error();
            return Err(format!("a touch at {:?} is not taken: {error}", self.at));
        }
        pause(15);
        Ok(())
    }

    pub fn down(&mut self, at: (i32, i32)) -> Outcome {
        (self.at, self.down) = (at, true);
        self.says(POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT)
    }

    pub fn moves(&mut self, to: (i32, i32)) -> Outcome {
        let from = self.at;
        for step in 1..=10 {
            self.at = (
                from.0 + (to.0 - from.0) * step / 10,
                from.1 + (to.1 - from.1) * step / 10,
            );
            self.says(POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT)?;
        }
        Ok(())
    }

    pub fn up(&mut self) -> Outcome {
        self.down = false;
        self.says(POINTER_FLAG_UP)
    }
}

impl Drop for Finger {
    fn drop(&mut self) {
        if self.down {
            let _ = self.up();
        }
    }
}

pub fn press(scan: u16, down: bool) {
    send(&[key(scan, down)]);
    pause(15);
}

/// A key by its scan code.
pub fn key(scan: u16, down: bool) -> INPUT {
    let up = if down { 0 } else { KEYEVENTF_KEYUP };
    let more = if scan > 0xff {
        KEYEVENTF_EXTENDEDKEY
    } else {
        0
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: scan & 0xff,
                dwFlags: KEYEVENTF_SCANCODE | more | up,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// The bounds of a colour on the desktop: its left, its top, its width and its height.
pub fn seen(colour: u32) -> Outcome<Option<(i32, i32, i32, i32)>> {
    let all = desktop();
    let picture = pixels(all)?;
    let (mut left, mut top, mut right, mut bottom) = (i32::MAX, i32::MAX, -1, -1);
    for (y, row) in (0..).zip(picture.chunks(all.2 as usize)) {
        if let Some(first) = row.iter().position(|pixel| *pixel == colour) {
            let last = row.iter().rposition(|pixel| *pixel == colour);
            left = left.min(first as i32);
            right = right.max(last.unwrap_or(first) as i32 + 1);
            top = top.min(y);
            bottom = y + 1;
        }
    }
    let area = (all.0 + left, all.1 + top, right - left, bottom - top);
    Ok((right > 0).then_some(area))
}

pub fn colour(at: (i32, i32)) -> Outcome<u32> {
    Ok(pixels((at.0, at.1, 1, 1))?[0])
}

/// The pixels the screen shows in an area of the desktop, a row after another, without the pointer.
pub fn pixels((x, y, width, height): (i32, i32, i32, i32)) -> Outcome<Vec<u32>> {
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

/// How much of two pictures differs, from 0 to 1. Something faint over a window, such as what the desktop offered it
/// and is taking away, is no difference.
pub fn apart(one: &[u32], other: &[u32]) -> f64 {
    let differ = |(one, other): &(&u32, &u32)| {
        let channel = |of: u32, shift: u32| (of >> shift & 255) as i32;
        let mut channels = [0, 8, 16].into_iter();
        channels.any(|shift| (channel(**one, shift) - channel(**other, shift)).abs() > 12)
    };
    one.iter().zip(other).filter(differ).count() as f64 / one.len() as f64
}

pub fn alike(one: &[u32], other: &[u32]) -> bool {
    apart(one, other) < 0.01
}
