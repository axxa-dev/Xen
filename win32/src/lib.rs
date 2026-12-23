#![cfg(windows)]
#![warn(missing_docs)]
//! A Win32 window and the loop that hears it (D-0041).
//!
//! Every call into the Win32 API is `unsafe`, and so is the procedure the system calls back. Both live here,
//! behind an interface that has none, so that the engine keeps `#![forbid(unsafe_code)]`. This crate holds no
//! engine logic and no policy: it decodes what the system reports into [`Message`]s and carries out what it is
//! asked.
//!
//! The procedure never calls the [`Handler`] while the handler runs. What the system reports is queued and handed
//! over in order once the handler is free, so a request the handler makes of its window from inside a report
//! (maximize, resize, close) cannot re-enter it. What the system wants answered at once (the smallest size, the
//! cursor, whether held files would be taken) is answered from values the handler left with the window.

mod files;
mod text;

pub use text::{Held, Printed, has_altgr, held, printed};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    Win32WindowHandle, WindowHandle,
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    io,
    mem::{size_of, zeroed},
    num::NonZeroIsize,
    path::PathBuf,
    ptr::{null, null_mut},
    rc::Rc,
    sync::{
        Arc, Mutex, Once,
        atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed},
    },
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::{DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DwmEnableBlurBehindWindow},
        Gdi::{
            CreateRectRgn, DeleteObject, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST,
            MONITORINFO, MonitorFromWindow, ScreenToClient, ValidateRect,
        },
    },
    System::{
        LibraryLoader::GetModuleHandleW,
        Threading::{CreateWaitableTimerExW, GetCurrentThreadId, INFINITE, SetWaitableTimer},
    },
    UI::{
        HiDpi::{
            AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
            GetSystemMetricsForDpi, SetProcessDpiAwarenessContext,
        },
        Input::{
            KeyboardAndMouse::{
                ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
            },
            Pointer::{
                GetPointerInfo, GetPointerPenInfo, GetPointerType, POINTER_INFO, POINTER_PEN_INFO,
            },
        },
        WindowsAndMessaging::*,
    },
};

/// A message of this crate's own: another thread asks the loop for its turn.
const WAKE: u32 = WM_APP + 1;
/// A message of this crate's own: the window's last owner let go of it on another thread.
const GONE: u32 = WM_APP + 2;
/// The timer that gives the handler its turn while the system holds the loop (a move, a resize, a menu).
const HELD: usize = 0x58454E;
const WM_MOUSELEAVE: u32 = 0x02A3;
const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 2;
const TIMER_ALL_ACCESS: u32 = 0x1F_0003;
const POINTER_FLAG_INCONTACT: u32 = 0x4;
const POINTER_FLAG_PRIMARY: u32 = 0x2000;
const PEN_FLAG_INVERTED: u32 = 0x2;
const PEN_FLAG_ERASER: u32 = 0x4;
const PT_TOUCH: i32 = 2;
const PT_PEN: i32 = 3;
/// What a mouse message carries when the system made it up from a contact or a pen.
const FROM_CONTACT: usize = 0xFF51_5700;

/// What a window is from the moment it is made.
#[derive(Clone, Copy, Debug)]
pub struct Open<'a> {
    /// The name in the title bar and the task bar.
    pub title: &'a str,
    /// Whether the system draws the frame. A window without one keeps its shadow, its place in the snap layouts
    /// and its animations: only the frame's pixels go.
    pub framed: bool,
    /// Whether the person may resize it.
    pub resizable: bool,
    /// Whether what is behind the window shows where it paints nothing.
    pub transparent: bool,
}

/// How a window is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// As it was, taking the keyboard.
    Normal,
    /// As it was, leaving the keyboard where it is.
    Inactive,
    /// Filling the work area.
    Maximized,
    /// In the task bar only.
    Minimized,
    /// Back from maximized or minimized.
    Restored,
    /// Not at all.
    Hidden,
}

/// The cursors every system has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Shape {
    Arrow,
    Hand,
    Beam,
    Move,
    No,
    Cross,
    Wait,
    Working,
    Help,
    Horizontal,
    Vertical,
    Falling,
    Rising,
}

/// An edge or a corner of a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// A button of the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    /// An extra button: 1 is the back button of most mice, 2 the forward button.
    Extra(u16),
}

/// What the mouse did. Places are in pixels of the client area.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(missing_docs)]
pub enum Mouse {
    /// It came over the client area.
    Enter {
        x: i32,
        y: i32,
    },
    Move {
        x: i32,
        y: i32,
    },
    /// It left the client area.
    Leave,
    /// The system took it while a button was held: a move or a resize began, or another window captured it.
    Taken,
    Button {
        button: MouseButton,
        pressed: bool,
        x: i32,
        y: i32,
    },
    /// The wheel turned by this many notches: right and away from the person are positive.
    Wheel {
        x: f32,
        y: f32,
    },
}

/// Where in its life a contact or a pen is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// It touched the surface.
    Down,
    /// It moved, touching or hovering.
    Move,
    /// It lifted.
    Up,
    /// It went out of range, or the system took it.
    Leave,
}

/// What an input method says of the text it composes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Composing {
    /// The text being composed, in place of the one before it; empty when the composition ended.
    Text(String),
    /// Text it settled on.
    Settled(String),
}

/// Files held over the window. Places are in pixels of the client area.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Files {
    /// They are held here. [`Window::accept_files`] answers whether they would be taken.
    Over {
        x: i32,
        y: i32,
    },
    /// They left without being dropped.
    Left,
    Dropped {
        paths: Vec<PathBuf>,
        x: i32,
        y: i32,
    },
}

/// What the system reports of a window.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// The person asked for the window to close, or the system destroyed it.
    Close,
    /// The window is to be drawn.
    Paint,
    /// The client area, its scale or the window's state (maximized, minimized) changed.
    Size {
        /// Whether the window is now in the task bar only.
        minimized: bool,
    },
    /// The window moved on the screen.
    Moved,
    /// The window took or lost the keyboard.
    Focus(bool),
    /// The mouse did something.
    Mouse(Mouse),
    /// A contact or a pen did something. The place is in pixels of the client area.
    #[allow(missing_docs)]
    Contact {
        /// The system's number for it, for as long as it lasts.
        id: u32,
        /// `Some` for a pen, with whether its eraser end is the one in use.
        pen: Option<bool>,
        phase: Phase,
        x: i32,
        y: i32,
        /// Whether it is the first of the contacts now down.
        primary: bool,
    },
    /// A key went down or came up.
    Key {
        /// The virtual key.
        vkey: u16,
        /// The scan code, with `0xE000` added for a key of the extended set.
        scan: u16,
        /// Down, rather than up.
        pressed: bool,
        /// Whether the key was already down.
        repeat: bool,
        /// What the layout typed for it, control characters included.
        text: String,
        /// The accent of a key that began a sequence composing one character.
        dead: Option<char>,
        /// The modifiers held as the key changed.
        held: Held,
    },
    /// Text that no key of this window typed: another program, the emoji panel, a code entered by number.
    Text(String),
    /// The keyboard layout changed.
    Layout,
    /// The input method reported.
    Composing(Composing),
    /// Files are held over the window, left it or were dropped.
    Files(Files),
    /// [`Waker::wake`] was called.
    Wake,
}

/// How long the loop may sleep once the system has nothing more to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// Not at all.
    Poll,
    /// Until this instant, or a message.
    Until(Instant),
    /// Until a message.
    Message,
    /// The loop ends.
    Quit,
}

/// What hears a window.
pub trait Handler {
    /// Takes one report. Never called while it or [`idle`](Self::idle) runs.
    fn message(&mut self, message: Message);
    /// The handler's turn once every report was taken.
    fn idle(&mut self) -> Wait;
}

/// The screen a window stands on, in physical pixels of the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    /// The top left corner.
    pub position: (i32, i32),
    /// The size.
    pub size: (u32, u32),
}

/// What the procedure and the window's owners share.
struct Shared {
    framed: bool,
    /// The least and the most the client area may be, in logical units as the bits of an `f32`; a zero width is
    /// no limit.
    least: [AtomicU32; 2],
    most: [AtomicU32; 2],
    cursor: AtomicIsize,
    /// Whether held files would be taken where they last were.
    accepts: Arc<AtomicBool>,
    /// Whether a wake is on its way.
    woken: Arc<AtomicBool>,
    /// The mouse buttons held, one bit each.
    buttons: AtomicU32,
    /// Whether the mouse is over the client area.
    inside: AtomicBool,
    /// The first half of a character outside the basic plane, until its second half comes.
    half: AtomicU32,
    /// The style and the place to return to from covering the screen.
    windowed: Mutex<Option<(isize, WINDOWPLACEMENT)>>,
}

/// A window, owned: it is destroyed when its last owner lets go.
pub struct Window {
    hwnd: isize,
    /// The thread that made it, the only one that may destroy it.
    thread: u32,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Window {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Window").field("hwnd", &self.hwnd).finish()
    }
}

/// Asks the loop of a window for its turn, from any thread.
#[derive(Clone, Debug)]
pub struct Waker {
    hwnd: isize,
    woken: Arc<AtomicBool>,
}

impl Waker {
    /// Has the loop report [`Message::Wake`]. Calls before that report is taken are one.
    pub fn wake(&self) {
        if !self.woken.swap(true, Relaxed) {
            // SAFETY: posting takes a window by its number and is allowed from any thread; a window that is gone
            // makes the call fail.
            if unsafe { PostMessageW(self.hwnd as HWND, WAKE, 0, 0) } == 0 {
                self.woken.store(false, Relaxed);
            }
        }
    }
}

/// What one thread's loop keeps.
struct Loop {
    queue: RefCell<VecDeque<Message>>,
    handler: RefCell<Option<Rc<RefCell<dyn Handler>>>>,
    /// The window the system is holding the loop for.
    held: Cell<Option<isize>>,
    quit: Cell<bool>,
}

thread_local! {
    static LOOP: Loop = const {
        Loop {
            queue: RefCell::new(VecDeque::new()),
            handler: RefCell::new(None),
            held: Cell::new(None),
            quit: Cell::new(false),
        }
    };
}

fn push(message: Message) {
    let _ = LOOP.try_with(|state| state.queue.borrow_mut().push_back(message));
}

/// Hands the handler what is queued, unless it is running: then the call that runs it hands it over.
fn drain() {
    let _ = LOOP.try_with(|state| {
        let Some(handler) = state.handler.borrow().clone() else {
            return;
        };
        let Ok(mut handler) = handler.try_borrow_mut() else {
            return;
        };
        loop {
            let next = state.queue.borrow_mut().pop_front();
            let Some(message) = next else { break };
            handler.message(message);
        }
        // The system holds the loop: the handler's turn comes here, and a timer brings the next one.
        let Some(hwnd) = state.held.get() else {
            return;
        };
        let wait = handler.idle();
        let hwnd = hwnd as HWND;
        // SAFETY: timers are set and cleared on a window of this thread, by its number.
        unsafe {
            match wait {
                Wait::Poll => {
                    SetTimer(hwnd, HELD, USER_TIMER_MINIMUM, None);
                }
                Wait::Until(at) => {
                    let left = at.saturating_duration_since(Instant::now()).as_millis();
                    SetTimer(
                        hwnd,
                        HELD,
                        left.clamp(USER_TIMER_MINIMUM.into(), 60_000) as u32,
                        None,
                    );
                }
                Wait::Message => {
                    KillTimer(hwnd, HELD);
                }
                Wait::Quit => {
                    state.quit.set(true);
                    KillTimer(hwnd, HELD);
                    // Ends the move, the resize or the menu the system holds the loop for.
                    ReleaseCapture();
                    SendMessageW(hwnd, WM_CANCELMODE, 0, 0);
                }
            }
        }
    });
}

/// Runs the loop of this thread's windows until `handler` asks to quit, and gives the handler back.
pub fn run<H: Handler + 'static>(handler: H) -> H {
    let handler = Rc::new(RefCell::new(handler));
    LOOP.with(|state| {
        let shared: Rc<RefCell<dyn Handler>> = handler.clone();
        state.handler.replace(Some(shared));
        state.quit.set(false);
    });
    // SAFETY: a timer of this thread's own, closed below; a system too old for the precise kind gives none.
    let timer: HANDLE = unsafe {
        CreateWaitableTimerExW(
            null(),
            null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS,
        )
    };
    loop {
        // SAFETY: the message structure is plain data the system fills; each message is dispatched to the
        // procedure of the window it names.
        let quit = unsafe {
            let mut message: MSG = zeroed();
            let mut quit = false;
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if message.message == WM_QUIT {
                    quit = true;
                    break;
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            quit
        };
        drain();
        if quit || LOOP.with(|state| state.quit.get()) {
            break;
        }
        let wait = handler.borrow_mut().idle();
        // What the handler asked of its window in its turn may have been reported meanwhile.
        if LOOP.with(|state| !state.queue.borrow().is_empty()) {
            continue;
        }
        // SAFETY: waits on this thread's queue, and on the timer when there is one.
        unsafe {
            match wait {
                Wait::Quit => break,
                Wait::Poll => {}
                Wait::Message => {
                    MsgWaitForMultipleObjectsEx(
                        0,
                        null(),
                        INFINITE,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    );
                }
                Wait::Until(at) => {
                    let left = at.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        continue;
                    }
                    // In units of 100 ns, negative for a time from now.
                    let due = -((left.as_nanos() / 100).clamp(1, i64::MAX as u128) as i64);
                    if !timer.is_null() && SetWaitableTimer(timer, &due, 0, None, null(), 0) != 0 {
                        MsgWaitForMultipleObjectsEx(
                            1,
                            &timer,
                            INFINITE,
                            QS_ALLINPUT,
                            MWMO_INPUTAVAILABLE,
                        );
                    } else {
                        MsgWaitForMultipleObjectsEx(
                            0,
                            null(),
                            left.as_millis().clamp(1, 60_000) as u32,
                            QS_ALLINPUT,
                            MWMO_INPUTAVAILABLE,
                        );
                    }
                }
            }
        }
    }
    if !timer.is_null() {
        // SAFETY: the timer made above, closed once.
        unsafe { CloseHandle(timer) };
    }
    LOOP.with(|state| {
        state.handler.replace(None);
        state.queue.borrow_mut().clear();
        state.held.set(None);
    });
    match Rc::try_unwrap(handler) {
        Ok(handler) => handler.into_inner(),
        // The loop's own reference was just dropped, and the procedure holds one only while it runs.
        Err(_) => unreachable!("the handler is still shared after its loop ended"),
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn style(open: &Open) -> u32 {
    let mut style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
    if !open.resizable {
        style &= !(WS_THICKFRAME | WS_MAXIMIZEBOX);
    }
    style
}

impl Window {
    /// Makes a window of this thread, hidden, with no size asked of it yet. The thread that makes it runs its
    /// loop ([`run`]).
    pub fn open(open: &Open) -> io::Result<Arc<Self>> {
        static PROCESS: Once = Once::new();
        let class = windows_sys::w!("XenWindow");
        // SAFETY: both calls are made once for the process, with a class structure that lives through the call
        // and a procedure that lives as long as the program.
        let instance = unsafe {
            let instance = GetModuleHandleW(null());
            PROCESS.call_once(|| {
                // Refused when the program's manifest already said how it scales: then the manifest stands.
                SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let mut description: WNDCLASSEXW = zeroed();
                description.cbSize = size_of::<WNDCLASSEXW>() as u32;
                // A context of its own, which OpenGL asks of the windows it draws in.
                description.style = CS_OWNDC;
                description.lpfnWndProc = Some(procedure);
                description.hInstance = instance;
                description.lpszClassName = class;
                RegisterClassExW(&description);
            });
            instance
        };
        let shared = Arc::new(Shared {
            framed: open.framed,
            least: [AtomicU32::new(0), AtomicU32::new(0)],
            most: [AtomicU32::new(0), AtomicU32::new(0)],
            cursor: AtomicIsize::new(cursor(Shape::Arrow)),
            accepts: Arc::new(AtomicBool::new(false)),
            woken: Arc::new(AtomicBool::new(false)),
            buttons: AtomicU32::new(0),
            inside: AtomicBool::new(false),
            half: AtomicU32::new(0),
            windowed: Mutex::new(None),
        });
        let title = wide(open.title);
        // SAFETY: the class is registered, the title is terminated and lives through the call, and the pointer
        // handed over is borrowed by the procedure only to take a reference of its own.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_APPWINDOW,
                class,
                title.as_ptr(),
                style(open),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                null_mut(),
                null_mut(),
                instance,
                Arc::as_ptr(&shared).cast(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: calls on the window just made, on its own thread.
        unsafe {
            if !open.framed {
                // Has the system ask again how much of the window is frame.
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            if open.transparent {
                // A blur region that covers nothing: the compositor then takes the window's alpha as it is.
                let nothing = CreateRectRgn(0, 0, -1, -1);
                let behind = DWM_BLURBEHIND {
                    dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                    fEnable: 1,
                    hRgnBlur: nothing,
                    fTransitionOnMaximized: 0,
                };
                DwmEnableBlurBehindWindow(hwnd, &behind);
                DeleteObject(nothing);
            }
            files::register(hwnd, shared.accepts.clone());
            // No field has the keyboard yet: the input method stays out of the way of the keys.
            text::enable(hwnd, false);
        }
        Ok(Arc::new(Self {
            hwnd: hwnd as isize,
            // SAFETY: asks which thread this is.
            thread: unsafe { GetCurrentThreadId() },
            shared,
        }))
    }

    fn hwnd(&self) -> HWND {
        self.hwnd as HWND
    }

    /// What wakes this window's loop.
    pub fn waker(&self) -> Waker {
        Waker {
            hwnd: self.hwnd,
            woken: self.shared.woken.clone(),
        }
    }

    /// Dots to the inch of the screen the window is on; 96 is one physical pixel to a logical unit.
    pub fn dpi(&self) -> u32 {
        // SAFETY: a question about a window by its number; a window that is gone answers 0.
        match unsafe { GetDpiForWindow(self.hwnd()) } {
            0 => 96,
            dpi => dpi,
        }
    }

    /// The client area, in physical pixels.
    pub fn client_size(&self) -> (u32, u32) {
        let mut area = RECT::default();
        // SAFETY: fills the rectangle given.
        unsafe { GetClientRect(self.hwnd(), &mut area) };
        (area.right.max(0) as u32, area.bottom.max(0) as u32)
    }

    /// The outer top left corner on the desktop, in physical pixels.
    pub fn position(&self) -> (i32, i32) {
        let mut outer = RECT::default();
        // SAFETY: fills the rectangle given.
        unsafe { GetWindowRect(self.hwnd(), &mut outer) };
        (outer.left, outer.top)
    }

    /// The screen most of the window is on.
    pub fn screen(&self) -> Screen {
        // SAFETY: asks for the monitor of a window and fills the structure given, whose size is set.
        let area = unsafe {
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(
                MonitorFromWindow(self.hwnd(), MONITOR_DEFAULTTONEAREST),
                &mut info,
            );
            info.rcMonitor
        };
        Screen {
            position: (area.left, area.top),
            size: (
                (area.right - area.left).max(0) as u32,
                (area.bottom - area.top).max(0) as u32,
            ),
        }
    }

    /// Gives the client area this many physical pixels.
    pub fn resize(&self, width: u32, height: u32) {
        let (width, height) = outer(self.hwnd(), &self.shared, width, height);
        // SAFETY: a request about a window by its number.
        unsafe {
            SetWindowPos(
                self.hwnd(),
                null_mut(),
                0,
                0,
                width,
                height,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
    }

    /// Moves the outer top left corner, in physical pixels of the desktop.
    pub fn move_to(&self, x: i32, y: i32) {
        // SAFETY: a request about a window by its number.
        unsafe {
            SetWindowPos(
                self.hwnd(),
                null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
    }

    /// The least and the most the client area may be while the person resizes it, in logical units.
    pub fn limit(&self, least: Option<(f32, f32)>, most: Option<(f32, f32)>) {
        for (kept, limit) in [(&self.shared.least, least), (&self.shared.most, most)] {
            let (width, height) = limit.unwrap_or((0., 0.));
            kept[0].store(width.max(0.).to_bits(), Relaxed);
            kept[1].store(height.max(0.).to_bits(), Relaxed);
        }
    }

    /// Shows, hides, maximizes, minimizes or restores the window.
    pub fn show(&self, show: Show) {
        let command = match show {
            Show::Normal => SW_SHOW,
            Show::Inactive => SW_SHOWNOACTIVATE,
            Show::Maximized => SW_SHOWMAXIMIZED,
            Show::Minimized => SW_MINIMIZE,
            Show::Restored => SW_RESTORE,
            Show::Hidden => SW_HIDE,
        };
        // SAFETY: a request about a window by its number.
        unsafe { ShowWindow(self.hwnd(), command) };
    }

    /// Whether the window fills the work area.
    pub fn is_maximized(&self) -> bool {
        // SAFETY: a question about a window by its number.
        unsafe { IsZoomed(self.hwnd()) != 0 }
    }

    /// Whether the window is in the task bar only.
    pub fn is_minimized(&self) -> bool {
        // SAFETY: a question about a window by its number.
        unsafe { IsIconic(self.hwnd()) != 0 }
    }

    /// Whether the window is shown.
    pub fn is_visible(&self) -> bool {
        // SAFETY: a question about a window by its number.
        unsafe { IsWindowVisible(self.hwnd()) != 0 }
    }

    /// Whether the window covers its screen without a frame.
    pub fn is_fullscreen(&self) -> bool {
        self.shared
            .windowed
            .lock()
            .is_ok_and(|windowed| windowed.is_some())
    }

    /// Covers the screen the window is on, without a frame, or returns to the window it was.
    pub fn set_fullscreen(&self, fullscreen: bool) {
        let Ok(mut windowed) = self.shared.windowed.lock() else {
            return;
        };
        let hwnd = self.hwnd();
        // SAFETY: questions and requests about a window by its number, with structures that live through the
        // calls. The lock is not held by the procedure, which only asks whether there is a value.
        unsafe {
            match (fullscreen, windowed.take()) {
                (true, None) => {
                    let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
                    let mut placement: WINDOWPLACEMENT = zeroed();
                    placement.length = size_of::<WINDOWPLACEMENT>() as u32;
                    GetWindowPlacement(hwnd, &mut placement);
                    *windowed = Some((style, placement));
                    drop(windowed);
                    let screen = self.screen();
                    SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW as isize));
                    SetWindowPos(
                        hwnd,
                        HWND_TOP,
                        screen.position.0,
                        screen.position.1,
                        screen.size.0 as i32,
                        screen.size.1 as i32,
                        SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
                    );
                }
                (false, Some((style, placement))) => {
                    drop(windowed);
                    SetWindowLongPtrW(hwnd, GWL_STYLE, style);
                    SetWindowPlacement(hwnd, &placement);
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE
                            | SWP_NOSIZE
                            | SWP_NOZORDER
                            | SWP_NOOWNERZORDER
                            | SWP_FRAMECHANGED,
                    );
                }
                (_, already) => *windowed = already,
            }
        }
    }

    /// Keeps the window above ordinary ones, or among them.
    pub fn set_topmost(&self, topmost: bool) {
        // SAFETY: a request about a window by its number.
        unsafe {
            SetWindowPos(
                self.hwnd(),
                if topmost {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                },
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        };
    }

    /// Asks for the keyboard. The system grants it to the program the person is using.
    pub fn focus(&self) {
        // SAFETY: a request about a window by its number.
        unsafe { SetForegroundWindow(self.hwnd()) };
    }

    /// Flashes the window's button in the task bar until the window comes to the front.
    pub fn flash(&self) {
        let flash = FLASHWINFO {
            cbSize: size_of::<FLASHWINFO>() as u32,
            hwnd: self.hwnd(),
            dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
            uCount: 0,
            dwTimeout: 0,
        };
        // SAFETY: the structure lives through the call and its size is set.
        unsafe { FlashWindowEx(&flash) };
    }

    /// Names the window.
    pub fn set_title(&self, title: &str) {
        let title = wide(title);
        // SAFETY: the text is terminated and lives through the call.
        unsafe { SetWindowTextW(self.hwnd(), title.as_ptr()) };
    }

    /// The cursor shown while the mouse is over the client area.
    pub fn set_cursor(&self, shape: Shape) {
        let cursor = cursor(shape);
        if self.shared.cursor.swap(cursor, Relaxed) != cursor && self.shared.inside.load(Relaxed) {
            // SAFETY: shows a cursor of the system's own; on another thread than the window's it shows
            // nothing, and the next move of the mouse does.
            unsafe { SetCursor(cursor as HCURSOR) };
        }
    }

    /// Lets the system move the window with the press in progress.
    pub fn drag(&self) {
        self.grab(HTCAPTION);
    }

    /// Lets the system resize the window by `edge` with the press in progress.
    pub fn drag_edge(&self, edge: Edge) {
        self.grab(match edge {
            Edge::Top => HTTOP,
            Edge::Bottom => HTBOTTOM,
            Edge::Left => HTLEFT,
            Edge::Right => HTRIGHT,
            Edge::TopLeft => HTTOPLEFT,
            Edge::TopRight => HTTOPRIGHT,
            Edge::BottomLeft => HTBOTTOMLEFT,
            Edge::BottomRight => HTBOTTOMRIGHT,
        });
    }

    /// Hands the press in progress to the system as one on a part of the frame. The message is posted: the
    /// system then holds the loop from the loop itself, where the handler is free to draw meanwhile.
    fn grab(&self, part: u32) {
        // SAFETY: gives up the mouse, asks where it is and posts to a window by its number.
        unsafe {
            let mut at = POINT::default();
            GetCursorPos(&mut at);
            ReleaseCapture();
            let place = ((at.y as u16 as isize) << 16) | at.x as u16 as isize;
            PostMessageW(self.hwnd(), WM_NCLBUTTONDOWN, part as usize, place);
        }
    }

    /// Has the system report [`Message::Paint`].
    pub fn redraw(&self) {
        // SAFETY: a request about a window by its number, for all of its client area.
        unsafe { InvalidateRect(self.hwnd(), null(), 0) };
    }

    /// Lets the input method compose for this window, or keeps it out of the way of the keys.
    pub fn compose(&self, enabled: bool) {
        // SAFETY: a request about a window by its number.
        unsafe { text::enable(self.hwnd(), enabled) };
    }

    /// Tells the input method where the caret is, in physical pixels of the client area: it places what it
    /// shows beside that rectangle.
    pub fn caret(&self, x: i32, y: i32, width: i32, height: i32) {
        // SAFETY: a request about a window by its number.
        unsafe { text::place(self.hwnd(), x, y, width, height) };
    }

    /// Answers whether the files last reported over the window would be taken there.
    pub fn accept_files(&self, accepted: bool) {
        self.shared.accepts.store(accepted, Relaxed);
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: a window is destroyed by the thread that made it; any other asks that thread to.
        unsafe {
            if GetCurrentThreadId() == self.thread {
                DestroyWindow(self.hwnd());
            } else {
                PostMessageW(self.hwnd(), GONE, 0, 0);
            }
        }
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let hwnd = NonZeroIsize::new(self.hwnd).ok_or(HandleError::Unavailable)?;
        let mut handle = Win32WindowHandle::new(hwnd);
        // SAFETY: asks for the module of this program.
        handle.hinstance = NonZeroIsize::new(unsafe { GetModuleHandleW(null()) } as isize);
        // SAFETY: the window exists for as long as `self`, which the handle borrows.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

/// The system's cursor of a shape, as a number.
fn cursor(shape: Shape) -> isize {
    let name = match shape {
        Shape::Arrow => IDC_ARROW,
        Shape::Hand => IDC_HAND,
        Shape::Beam => IDC_IBEAM,
        Shape::Move => IDC_SIZEALL,
        Shape::No => IDC_NO,
        Shape::Cross => IDC_CROSS,
        Shape::Wait => IDC_WAIT,
        Shape::Working => IDC_APPSTARTING,
        Shape::Help => IDC_HELP,
        Shape::Horizontal => IDC_SIZEWE,
        Shape::Vertical => IDC_SIZENS,
        Shape::Falling => IDC_SIZENWSE,
        Shape::Rising => IDC_SIZENESW,
    };
    // SAFETY: loads one of the system's own cursors, which are never freed.
    unsafe { LoadCursorW(null_mut(), name) as isize }
}

/// The outer size of a window whose client area is `width` by `height`.
fn outer(hwnd: HWND, shared: &Shared, width: u32, height: u32) -> (i32, i32) {
    let mut area = RECT {
        left: 0,
        top: 0,
        right: width.min(i32::MAX as u32) as i32,
        bottom: height.min(i32::MAX as u32) as i32,
    };
    if shared.framed {
        // SAFETY: questions about a window by its number, and a rectangle that lives through the call.
        unsafe {
            AdjustWindowRectExForDpi(
                &mut area,
                GetWindowLongPtrW(hwnd, GWL_STYLE) as u32,
                0,
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32,
                GetDpiForWindow(hwnd),
            );
        }
    }
    (area.right - area.left, area.bottom - area.top)
}

/// Where a mouse message says the mouse is.
fn point(lparam: LPARAM) -> (i32, i32) {
    (
        (lparam & 0xFFFF) as i16 as i32,
        ((lparam >> 16) & 0xFFFF) as i16 as i32,
    )
}

/// Whether the mouse message being handled was made up by the system from a contact or a pen, which this
/// procedure hears as what it is.
fn from_contact() -> bool {
    // SAFETY: asks about the message this thread is handling.
    (unsafe { GetMessageExtraInfo() } as usize & 0xFFFF_FF00) == FROM_CONTACT
}

/// The procedure of every window of this crate.
///
/// # Safety
/// Called by the system, on the thread that made the window, with what the message says its arguments are.
unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: at creation the pointer is the one `Window::open` passed, alive through that call; afterwards the
    // window's own reference keeps what it points to alive until the window's last message, where it is given up.
    unsafe {
        if message == WM_NCCREATE {
            let shared = (*(lparam as *const CREATESTRUCTW)).lpCreateParams as *const Shared;
            Arc::increment_strong_count(shared);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, shared as isize);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        let shared = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shared;
        if shared.is_null() {
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        if message == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Arc::from_raw(shared));
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        // A reference for this call: what the message leads to may destroy the window before it returns.
        Arc::increment_strong_count(shared);
        let shared = Arc::from_raw(shared);
        let answer = heard(hwnd, &shared, message, wparam, lparam);
        drain();
        answer.unwrap_or_else(|| DefWindowProcW(hwnd, message, wparam, lparam))
    }
}

/// Decodes one message. `None` leaves the answer to the system.
///
/// # Safety
/// `hwnd` is a window of this thread and the arguments are those of `message`.
unsafe fn heard(
    hwnd: HWND,
    shared: &Shared,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    // SAFETY: every pointer read is the one the message is documented to carry, and every call is about the
    // window the message is for.
    unsafe {
        match message {
            WM_CLOSE => push(Message::Close),
            WM_DESTROY => {
                files::revoke(hwnd);
                push(Message::Close);
            }
            GONE => {
                DestroyWindow(hwnd);
            }
            WAKE => {
                shared.woken.store(false, Relaxed);
                push(Message::Wake);
            }
            WM_PAINT => {
                ValidateRect(hwnd, null());
                push(Message::Paint);
            }
            WM_ERASEBKGND => return Some(1),
            WM_SIZE => push(Message::Size {
                minimized: wparam == SIZE_MINIMIZED as usize,
            }),
            WM_MOVE => push(Message::Moved),
            WM_DPICHANGED => {
                // The place the system suggests keeps the window the same size to the eye on its new screen.
                let suggested = &*(lparam as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                push(Message::Size { minimized: false });
            }
            WM_GETMINMAXINFO => {
                if shared
                    .windowed
                    .try_lock()
                    .is_ok_and(|windowed| windowed.is_some())
                {
                    return None;
                }
                let limits = &mut *(lparam as *mut MINMAXINFO);
                let scale = match GetDpiForWindow(hwnd) {
                    0 => 1.,
                    dpi => dpi as f32 / 96.,
                };
                for (kept, limit) in [
                    (&shared.least, &mut limits.ptMinTrackSize),
                    (&shared.most, &mut limits.ptMaxTrackSize),
                ] {
                    let width = f32::from_bits(kept[0].load(Relaxed));
                    let height = f32::from_bits(kept[1].load(Relaxed));
                    if width > 0. {
                        let (x, y) = outer(
                            hwnd,
                            shared,
                            (width * scale).round() as u32,
                            (height * scale).round() as u32,
                        );
                        *limit = POINT { x, y };
                    }
                }
            }
            WM_NCCALCSIZE if !shared.framed && wparam != 0 => {
                // The whole window is client area. A maximized window hangs over the screen by the width of
                // the frame it would have, so that much is left out.
                if IsZoomed(hwnd) != 0 {
                    let dpi = GetDpiForWindow(hwnd);
                    let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    let x = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + pad;
                    let y = GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + pad;
                    let area = &mut (*(lparam as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                    area.left += x;
                    area.right -= x;
                    area.top += y;
                    area.bottom -= y;
                }
            }
            WM_NCHITTEST if !shared.framed => return Some(HTCLIENT as LRESULT),
            // Keeps the system from painting a frame of its own over the client area.
            WM_NCACTIVATE if !shared.framed => {
                return Some(DefWindowProcW(hwnd, message, wparam, -1));
            }
            WM_SETCURSOR if (lparam & 0xFFFF) as u32 == HTCLIENT => {
                SetCursor(shared.cursor.load(Relaxed) as HCURSOR);
                return Some(1);
            }
            WM_SETFOCUS => push(Message::Focus(true)),
            WM_KILLFOCUS => push(Message::Focus(false)),
            WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => {
                let _ = LOOP.try_with(|state| state.held.set(Some(hwnd as isize)));
                return None;
            }
            WM_EXITSIZEMOVE | WM_EXITMENULOOP => {
                let _ = LOOP.try_with(|state| state.held.set(None));
                KillTimer(hwnd, HELD);
                return None;
            }
            // The handler's turn comes with the drain that follows every message.
            WM_TIMER if wparam == HELD => {}
            // Alt or F10 alone would hand the keyboard to a menu bar this window does not have.
            WM_SYSCOMMAND if wparam & 0xFFF0 == SC_KEYMENU as usize && lparam == 0 => {}
            WM_INPUTLANGCHANGE => {
                push(Message::Layout);
                return None;
            }
            WM_MOUSEMOVE => {
                if from_contact() {
                    return Some(0);
                }
                let (x, y) = point(lparam);
                if !shared.inside.swap(true, Relaxed) {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut track);
                    push(Message::Mouse(Mouse::Enter { x, y }));
                }
                push(Message::Mouse(Mouse::Move { x, y }));
            }
            WM_MOUSELEAVE => {
                shared.inside.store(false, Relaxed);
                push(Message::Mouse(Mouse::Leave));
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN
            | WM_MBUTTONUP | WM_XBUTTONDOWN | WM_XBUTTONUP => {
                if from_contact() {
                    return Some(0);
                }
                let (button, bit) = match message {
                    WM_LBUTTONDOWN | WM_LBUTTONUP => (MouseButton::Left, 1),
                    WM_RBUTTONDOWN | WM_RBUTTONUP => (MouseButton::Right, 2),
                    WM_MBUTTONDOWN | WM_MBUTTONUP => (MouseButton::Middle, 4),
                    _ => {
                        let extra = (wparam >> 16) & 3;
                        (MouseButton::Extra(extra as u16), 8 << extra)
                    }
                };
                let pressed = matches!(
                    message,
                    WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
                );
                // The mouse stays with the window from the first button down to the last one up, so a drag
                // that leaves the window is still heard.
                if pressed {
                    if shared.buttons.fetch_or(bit, Relaxed) == 0 {
                        SetCapture(hwnd);
                    }
                } else if shared.buttons.fetch_and(!bit, Relaxed) == bit {
                    ReleaseCapture();
                }
                let (x, y) = point(lparam);
                push(Message::Mouse(Mouse::Button {
                    button,
                    pressed,
                    x,
                    y,
                }));
                return Some(matches!(message, WM_XBUTTONDOWN | WM_XBUTTONUP) as LRESULT);
            }
            WM_CAPTURECHANGED => {
                if shared.buttons.swap(0, Relaxed) != 0 {
                    push(Message::Mouse(Mouse::Taken));
                }
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                let notches = ((wparam >> 16) & 0xFFFF) as i16 as f32 / WHEEL_DELTA as f32;
                push(Message::Mouse(if message == WM_MOUSEWHEEL {
                    Mouse::Wheel { x: 0., y: notches }
                } else {
                    Mouse::Wheel { x: notches, y: 0. }
                }));
            }
            WM_POINTERDOWN
            | WM_POINTERUPDATE
            | WM_POINTERUP
            | WM_POINTERLEAVE
            | WM_POINTERCAPTURECHANGED => {
                let id = (wparam & 0xFFFF) as u32;
                let mut kind = 0;
                // A mouse or a touchpad comes as mouse messages; the system makes them when this is left to it.
                if GetPointerType(id, &mut kind) == 0 || !matches!(kind, PT_TOUCH | PT_PEN) {
                    return None;
                }
                let mut info: POINTER_INFO = zeroed();
                if GetPointerInfo(id, &mut info) == 0 {
                    return None;
                }
                let mut at = info.ptPixelLocation;
                ScreenToClient(hwnd, &mut at);
                let pen = (kind == PT_PEN).then(|| {
                    let mut pen: POINTER_PEN_INFO = zeroed();
                    GetPointerPenInfo(id, &mut pen) != 0
                        && pen.penFlags & (PEN_FLAG_ERASER | PEN_FLAG_INVERTED) != 0
                });
                let touching = info.pointerFlags & POINTER_FLAG_INCONTACT != 0;
                push(Message::Contact {
                    id,
                    pen,
                    phase: match message {
                        WM_POINTERDOWN => Phase::Down,
                        WM_POINTERUP => Phase::Up,
                        WM_POINTERUPDATE => Phase::Move,
                        // A contact that lifted has said so; only a pen can leave without lifting.
                        _ if touching || pen.is_some() => Phase::Leave,
                        _ => return Some(0),
                    },
                    x: at.x,
                    y: at.y,
                    primary: info.pointerFlags & POINTER_FLAG_PRIMARY != 0,
                });
            }
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
                let pressed = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
                let (mut units, dead) = if pressed {
                    text::typed(hwnd)
                } else {
                    (Vec::new(), None)
                };
                // A character outside the basic plane is two units, and text sent as if typed sends each with a
                // key of its own: the first waits for the second.
                if pressed {
                    let first = shared.half.swap(0, Relaxed);
                    if first != 0 {
                        units.insert(0, first as u16);
                    }
                    if let Some(last) = units.pop_if(|unit| (0xD800..0xDC00).contains(unit)) {
                        shared.half.store(last.into(), Relaxed);
                    }
                }
                let text = String::from_utf16_lossy(&units);
                let vkey = wparam as u16;
                // A key the input method took comes back as a composition, and text sent as if typed is all
                // there is to the key that carries it.
                let silent = vkey == text::PROCESSED || (vkey == text::PACKET && text.is_empty());
                if !silent {
                    push(Message::Key {
                        vkey,
                        scan: ((lparam >> 16) & 0xFF) as u16
                            | if lparam & (1 << 24) != 0 { 0xE000 } else { 0 },
                        pressed,
                        repeat: pressed && lparam & (1 << 30) != 0,
                        text,
                        dead,
                        held: text::held(),
                    });
                }
                // The system's own chords (Alt+F4, Alt+Space) are left to it.
                if matches!(message, WM_SYSKEYDOWN | WM_SYSKEYUP) {
                    return None;
                }
            }
            WM_CHAR | WM_SYSCHAR => {
                let unit = wparam as u32;
                if (0xD800..0xDC00).contains(&unit) {
                    shared.half.store(unit, Relaxed);
                    return Some(0);
                }
                let first = shared.half.swap(0, Relaxed);
                let units = [first as u16, unit as u16];
                let whole = (0xDC00..0xE000).contains(&unit) && first != 0;
                push(Message::Text(String::from_utf16_lossy(
                    &units[if whole { 0 } else { 1 }..],
                )));
            }
            WM_IME_SETCONTEXT => {
                // The composition is painted by the handler, in the field: the system's own window for it
                // stays away.
                return Some(DefWindowProcW(
                    hwnd,
                    message,
                    wparam,
                    lparam & !(text::SHOW_COMPOSITION),
                ));
            }
            WM_IME_STARTCOMPOSITION | WM_IME_CHAR => {}
            WM_IME_COMPOSITION => {
                for said in text::composed(hwnd, lparam) {
                    push(Message::Composing(said));
                }
            }
            WM_IME_ENDCOMPOSITION => push(Message::Composing(Composing::Text(String::new()))),
            _ => return None,
        }
    }
    Some(0)
}
