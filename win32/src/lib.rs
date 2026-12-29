#![cfg(windows)]
#![warn(missing_docs)]
//! Win32 windows and the loop that hears them (D-0041, D-0050).
//!
//! Every call into the Win32 API is `unsafe`, and so are the procedures the system calls back. Both live here,
//! behind an interface that has none, so that the engine keeps `#![forbid(unsafe_code)]`. This crate holds no
//! engine logic and no policy: it decodes what the system reports into [`Message`]s, each with the window it is of,
//! and carries out what it is asked.
//!
//! The procedures never call the [`Handler`] while the handler runs. What the system reports is queued and handed
//! over in order once the handler is free, so a request the handler makes of a window from inside a report
//! (maximize, resize, close) cannot re-enter it. What the system wants answered at once (the smallest size, the
//! cursor, whether held files would be taken) is answered from values the handler left with the window.
//!
//! A thread runs one loop for all the windows it made. What is said to the loop and to no window of the handler's (a
//! wake from another thread, the timer that brings the handler's turn while the system holds the loop) comes to a
//! window of the loop's own, which is never shown: it is there before the first of the others and after any of them.
//!
//! A window can belong to another of its thread (D-0056): it lies over that one, is listed nowhere, and is moved, put away
//! and brought back with it. The system does most of that for a window that has an owner. It moves none with its owner,
//! and that is done here, before the compositor could show one of them without the other.
//!
//! What a pointer carries over the windows of a loop (D-0051), and to other programs (D-0055), is followed by the loop
//! itself, whichever window or program the pointer is over.
//!
//! Where the system only waits to see what a press on a frame becomes, it takes nothing but the mouse out of the queue.
//! What another thread *sends* reaches a window all the same, as soon as the window's thread asks for a message of any
//! kind; so wakes are sent, and so is the handler's turn there.

mod canvas;
mod carry;
mod clipboard;
mod com;
mod files;
mod gives;
mod pane;
mod text;

pub use canvas::Canvas;
pub use carry::{Carried, Carry, Hand, Spot, carried_at, paint_carried, show_carried};
pub use clipboard::{
    Cut, Image, clear_cut, has_files, has_image, read_files, read_image, read_text, write_files,
    write_image, write_text,
};
pub use gives::{Form, Gives};
pub use pane::Pane;
pub use text::{Held, Printed, has_altgr, held, printed};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    Win32WindowHandle, WindowHandle,
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ffi::c_void,
    io,
    mem::{size_of, zeroed},
    num::NonZeroIsize,
    os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
    path::PathBuf,
    ptr::{null, null_mut},
    rc::Rc,
    sync::{
        Arc, LazyLock, Mutex, Once,
        atomic::{
            AtomicBool, AtomicIsize, AtomicU32,
            Ordering::{AcqRel, Relaxed, Release},
        },
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_SUCCESS, FILETIME, HANDLE, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT,
        S_OK, WAIT_OBJECT_0, WPARAM,
    },
    Graphics::{
        Dwm::{
            DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DWMWA_CLOAK,
            DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_TRANSITIONS_FORCEDISABLED,
            DWMWA_USE_IMMERSIVE_DARK_MODE, DwmEnableBlurBehindWindow, DwmGetWindowAttribute,
            DwmSetWindowAttribute,
        },
        Gdi::{
            ClientToScreen, CreateRectRgn, DeleteObject, EnumDisplayMonitors, GetMonitorInfoW, HDC,
            HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromRect,
            MonitorFromWindow, RDW_INVALIDATE, RDW_NOCHILDREN, RedrawWindow, ValidateRect,
        },
    },
    System::{
        LibraryLoader::{GetModuleHandleW, GetProcAddress},
        Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        Threading::{
            CloseThreadpoolTimer, CreateThreadpoolTimer, CreateWaitableTimerExW,
            GetCurrentProcessId, GetCurrentThreadId, INFINITE, OpenThread, PTP_CALLBACK_INSTANCE,
            PTP_TIMER, SetThreadpoolTimer, SetWaitableTimer, THREAD_SYNCHRONIZE,
            WaitForSingleObject, WaitForThreadpoolTimerCallbacks,
        },
    },
    UI::{
        HiDpi::{
            AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor,
            GetDpiForWindow, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI,
            SetProcessDpiAwarenessContext,
        },
        Input::{
            KeyboardAndMouse::{
                GetFocus, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
            },
            Pointer::{
                GetPointerInfo, GetPointerPenInfo, GetPointerType, POINTER_INFO, POINTER_PEN_INFO,
            },
        },
        WindowsAndMessaging::*,
    },
};

/// The class of the windows, and the one of the loop's own window.
const WINDOW: *const u16 = windows_sys::w!("XenWindow");
const EAR: *const u16 = windows_sys::w!("XenLoop");
/// A message of this crate's own, to the loop's window: another thread asks the loop for its turn.
const WAKE: u32 = WM_APP + 1;
/// A message of this crate's own: the window's owner let go of it on another thread.
const GONE: u32 = WM_APP + 2;
/// The timer of the loop's window that brings the handler's turn while the system holds the loop.
const HELD: usize = 0x58454E;
/// The same turn as a message of this crate's own, where the system takes no timer's message.
const TURN: u32 = WM_APP + 3;
/// The least time to that turn from the one before, in milliseconds: the system has its own in between.
const SOON: u32 = 10;
/// The longest the loop hears messages before the handler has its turn.
const HEARING: Duration = Duration::from_millis(8);
/// Whatever can wait in the queue of a thread, contacts and pens among it.
const ANYTHING: u32 = QS_ALLINPUT | QS_TOUCH | QS_POINTER;
const WM_MOUSELEAVE: u32 = 0x02A3;
const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 2;
const TIMER_ALL_ACCESS: u32 = 0x1F_0003;
const POINTER_FLAG_INCONTACT: u32 = 0x4;
const POINTER_FLAG_PRIMARY: u32 = 0x2000;
const PEN_FLAG_BARREL: u32 = 0x1;
const PEN_FLAG_INVERTED: u32 = 0x2;
const PEN_FLAG_ERASER: u32 = 0x4;
const PT_TOUCH: i32 = 2;
const PT_PEN: i32 = 3;
/// A window is moved or sized, and nothing else about it changes.
const STILL: u32 = SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
/// What the system adds as it asks where a window goes that is maximized, minimized or restored.
const SWP_STATECHANGED: u32 = 0x8000;
/// What a mouse message carries when the system made it up from a contact or a pen.
const FROM_CONTACT: usize = 0xFF51_5700;

/// What a window is from the moment it is made.
#[derive(Clone, Copy, Debug)]
pub struct Open<'a> {
    /// What its owner calls it. Every report of the window comes with it.
    pub key: u32,
    /// The name in the title bar and the task bar.
    pub title: &'a str,
    /// Whether the system draws the frame. A window without one keeps its shadow, its place in the snap layouts
    /// and its animations: only the frame's pixels go.
    pub framed: bool,
    /// Whether the person may resize it.
    pub resizable: bool,
    /// The window of this thread it belongs to, which outlives it. It lies over that one, goes wherever that one goes,
    /// has the scale of that one and is in no list of windows. It is all client area, whatever `framed` and
    /// `resizable` say.
    pub owner: Option<&'a Window>,
}

/// How a window is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// As it was, taking the keyboard.
    Normal,
    /// As it was, leaving the keyboard where it is. One that belongs to another comes over that one and all that belongs
    /// to it, and stays under whatever lies over them.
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

/// What of a pen is on the screen or over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nib {
    /// Its tip, and nothing else of it is held.
    Tip,
    /// Its tip, with the button on the barrel held: put down so, it asks for a menu.
    Barrel,
    /// The end that erases.
    Eraser,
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

/// What the mouse did. Places are in pixels of the client area: of where that stood as the first button went down, for as
/// long as one is down. A window that is moved by the pointer in it would feed back into the measure otherwise.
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
    /// The window moved on the screen, or the screens are others now, or what bars keep of them.
    Moved,
    /// The person changed something in the system's settings: [`dark`] may say something else now.
    Settings,
    /// The window it belongs to went from the screen and took it along, or brought it back.
    Shown(bool),
    /// The window took or lost the keyboard. What the input method was composing is not told of after that: it is for its
    /// owner to keep it or not.
    Focus(bool),
    /// The mouse did something.
    Mouse(Mouse),
    /// A contact or a pen did something. The place is in pixels of the client area: of where that stood as this one went
    /// down, for as long as it is down.
    #[allow(missing_docs)]
    Contact {
        /// The system's number for it, for as long as it lasts.
        id: u32,
        /// What of a pen it is, if it is one.
        pen: Option<Nib>,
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
    /// The input method reported.
    Composing(Composing),
    /// Files are held over the window, left it or were dropped.
    Files(Files),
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

/// What hears the windows of a loop. None of these is called while another of them runs.
pub trait Handler {
    /// Takes one report of the window its owner calls `key`. With `more`, others wait behind it, and what all of them
    /// come to can be shown together, in the [turn](Self::turn) that follows.
    fn message(&mut self, key: u32, message: Message, more: bool);
    /// [`Waker::wake`] was called.
    fn woken(&mut self);
    /// The keyboard layout changed, for every window alike.
    fn layout(&mut self);
    /// Something happened to what is [carried](Window::carry).
    fn carried(&mut self, carried: Carried);
    /// The handler's turn once it took every report there was. With `true` it asks to hear first what the system has
    /// to say by now, and for another turn after that, before it [rests](Self::idle).
    fn turn(&mut self) -> bool;
    /// Every report was taken and the handler had its turn: what it does when nothing is said, and then how long the
    /// loop may sleep.
    fn idle(&mut self) -> Wait;
}

/// A screen, or the part of it that windows may fill, in physical pixels of the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    /// The top left corner.
    pub position: (i32, i32),
    /// The size.
    pub size: (u32, u32),
}

impl From<RECT> for Screen {
    fn from(area: RECT) -> Self {
        let long = |from: i32, to: i32| to.saturating_sub(from).max(0) as u32;
        Self {
            position: (area.left, area.top),
            size: (long(area.left, area.right), long(area.top, area.bottom)),
        }
    }
}

/// What the task bar and others like it leave of each screen.
pub fn work_areas() -> Vec<Screen> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> i32 {
        // SAFETY: the system passes on the pointer given below, alive through the call and used by nobody else.
        let found = unsafe { &mut *(found as *mut Vec<Screen>) };
        found.push(told(monitor).rcWork.into());
        1
    }
    let mut found = Vec::new();
    // SAFETY: calls the function given for each screen before it returns, on this thread.
    unsafe { EnumDisplayMonitors(null_mut(), null(), Some(each), &raw mut found as LPARAM) };
    found
}

/// What the system says of a screen.
fn told(monitor: HMONITOR) -> MONITORINFO {
    // SAFETY: fills the structure given, whose size is set.
    unsafe {
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut info);
        info
    }
}

/// What the procedure and the window's owner share.
struct Shared {
    /// What its owner calls it.
    key: u32,
    /// Whether its owner let go of it: nothing more is reported of it.
    gone: AtomicBool,
    framed: bool,
    /// The least and the most the client area may be, in logical units as the bits of an `f32`; a zero width is
    /// no limit.
    least: [AtomicU32; 2],
    most: [AtomicU32; 2],
    cursor: AtomicIsize,
    /// Whether held files would be taken where they last were.
    accepts: AtomicBool,
    /// The mouse buttons held, one bit each.
    buttons: AtomicU32,
    /// Where the client area stood on the desktop as each pointer went down that is down still, by the system's number for
    /// it. The mouse has none.
    stood: Mutex<Vec<(Option<u32>, POINT)>>,
    /// Whether the mouse is over the client area.
    inside: AtomicBool,
    /// Whether it was told last that the window has the keyboard.
    keyboard: AtomicBool,
    /// Whether the input method composes, and whether that was given up: what it still says of it is not told.
    composes: AtomicBool,
    given_up: AtomicBool,
    /// The first half of a character outside the basic plane, until its second half comes.
    half: AtomicU32,
    /// The style and the place to return to from covering the screen.
    windowed: Mutex<Option<(isize, WINDOWPLACEMENT)>>,
    /// The panes in it.
    panes: Mutex<Vec<isize>>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared").field("key", &self.key).finish()
    }
}

impl Shared {
    /// Whether the window covers its screen without a frame.
    fn covers(&self) -> bool {
        let windowed = self.windowed.try_lock();
        windowed.is_ok_and(|windowed| windowed.is_some())
    }

    /// The system's number for a contact or a pen that is down in the window.
    fn contact(&self, hand: Hand) -> Option<u32> {
        let stood = (self.stood.lock()).unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut down = stood.iter().filter_map(|(id, _)| *id);
        match hand {
            Hand::Mouse => None,
            Hand::Contact(id) => down.find(|one| *one == id),
            Hand::Pen => down.find(|id| pointer_kind(*id) == Some(PT_PEN)),
        }
    }

    /// Where a place on the desktop is on the client area of this window, `hwnd`, for a pointer that is `down` from this
    /// report on or is not.
    fn measure(&self, hwnd: HWND, pointer: Option<u32>, at: POINT, down: bool) -> (i32, i32) {
        let mut stood = (self.stood.lock()).unwrap_or_else(|poisoned| poisoned.into_inner());
        let corner = match stood.iter().position(|(one, _)| *one == pointer) {
            Some(known) if down => stood[known].1,
            Some(known) => stood.swap_remove(known).1,
            None => {
                let corner = corner(hwnd);
                if down {
                    stood.push((pointer, corner));
                }
                corner
            }
        };
        (at.x - corner.x, at.y - corner.y)
    }
}

/// A window, owned: it is destroyed when it is dropped, and nothing more is reported of it.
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

/// Asks a thread's loop for its turn, from any thread.
#[derive(Clone, Debug)]
pub struct Waker {
    /// The loop's own window.
    ear: isize,
    /// Whether a wake is on its way.
    woken: Arc<AtomicBool>,
}

impl Waker {
    /// Has the loop call [`Handler::woken`]. Calls before that are one.
    pub fn wake(&self) {
        // SAFETY: takes a window by its number, from any thread; for one that is gone it fails. What was written before
        // the call is seen by whoever finds the flag set.
        if !self.woken.swap(true, AcqRel)
            && unsafe { SendNotifyMessageW(self.ear as HWND, WAKE, 0, 0) } == 0
        {
            self.woken.store(false, Release);
        }
    }
}

/// Lets another program put a window in front because of what the person did last in this one: the one whose process has
/// this number, or whichever asks first. The system refuses that to a program the person is not using.
pub fn let_forward(process: Option<u32>) -> bool {
    // SAFETY: a request about a process by its number.
    unsafe { AllowSetForegroundWindow(process.unwrap_or(ASFW_ANY)) != 0 }
}

/// Another thread of this process, which has a window of its own. A library that speaks with a driver may keep one, and
/// take the window down there after it was let go: a process that ends meanwhile cuts the driver off in the middle of it.
pub struct Neighbour(OwnedHandle);

impl Neighbour {
    /// Those that have a window now whose class has a name that begins so.
    pub fn of(class: &str) -> Vec<Self> {
        struct Search<'a> {
            class: &'a str,
            found: Vec<u32>,
        }
        unsafe extern "system" fn each(window: HWND, search: LPARAM) -> i32 {
            // SAFETY: the system passes on the pointer given below, alive through the call and used by nobody else. The
            // others are questions about a window, which fill what they are given and no more than its length.
            unsafe {
                let search = &mut *(search as *mut Search);
                let (mut process, mut name) = (0, [0; 256]);
                let thread = GetWindowThreadProcessId(window, &mut process);
                if process == GetCurrentProcessId() && thread != GetCurrentThreadId() {
                    let length = GetClassNameW(window, name.as_mut_ptr(), name.len() as i32);
                    let name = String::from_utf16_lossy(&name[..length.max(0) as usize]);
                    if name.starts_with(search.class) && !search.found.contains(&thread) {
                        search.found.push(thread);
                    }
                }
            }
            1
        }
        let mut search = Search {
            class,
            found: Vec::new(),
        };
        // SAFETY: calls the function given for each window before it returns, on this thread.
        unsafe { EnumWindows(Some(each), &raw mut search as LPARAM) };
        let open = |thread| {
            // SAFETY: a thread by its number, to wait for it and nothing else. The handle is this function's to give away.
            unsafe {
                let handle = OpenThread(THREAD_SYNCHRONIZE, 0, thread);
                (!handle.is_null()).then(|| Self(OwnedHandle::from_raw_handle(handle)))
            }
        };
        search.found.into_iter().filter_map(open).collect()
    }

    /// Waits until the thread is over, for `longest` at most, and says whether it is.
    pub fn over(&self, longest: Duration) -> bool {
        let longest = longest.as_millis().min(u128::from(INFINITE - 1)) as u32;
        // SAFETY: a handle that is open for as long as this value is there.
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), longest) == WAIT_OBJECT_0 }
    }
}

/// What wakes this thread's loop, which may have no window yet and may not run yet.
pub fn waker() -> io::Result<Waker> {
    LOOP.with(|state| {
        let mut kept = state.waker.borrow_mut();
        if let Some(waker) = &*kept {
            return Ok(waker.clone());
        }
        // SAFETY: the class is registered. A window made under this parent is on no desktop: it hears what is said to
        // it by its number and nothing else.
        let ear = unsafe {
            CreateWindowExW(
                0,
                EAR,
                null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                process(),
                null(),
            )
        };
        if ear.is_null() {
            return Err(io::Error::last_os_error());
        }
        let waker = Waker {
            ear: ear as isize,
            woken: Arc::new(AtomicBool::new(false)),
        };
        Ok(kept.insert(waker).clone())
    })
}

/// What waits for the handler to be free.
enum Waiting {
    /// A report of a window, by its number and what its owner calls it, and whether others wait behind it.
    Report(isize, u32, Message, bool),
    /// Another thread asked for the loop's turn.
    Wake,
    /// The keyboard layout changed.
    Layout,
    /// What is carried went on, or ended.
    Carried(Carried),
}

/// What the system holds a loop for.
#[derive(Clone, Copy)]
struct Hold {
    /// The window, by its number.
    hwnd: isize,
    /// Whether it only waits to see what a press on the frame becomes.
    press: bool,
}

/// The windows that are being moved by this crate, and not by the system.
#[derive(Clone, Copy, PartialEq)]
enum Moves {
    /// None: what moves is moved by the system.
    None,
    /// One that belongs to another, as its user asked.
    One,
    /// One and all that belongs to it. The handler hears of it once all of them have moved: what it does meanwhile would
    /// stand between them.
    All,
}

/// What one thread's loop keeps.
struct Loop {
    /// What wakes the loop; it names the loop's own window.
    waker: RefCell<Option<Waker>>,
    queue: RefCell<VecDeque<Waiting>>,
    handler: RefCell<Option<Rc<RefCell<dyn Handler>>>>,
    /// Whether the handler was told something since its last turn began.
    heard: Cell<bool>,
    /// The windows of its user, by their numbers and what they are called.
    windows: RefCell<Vec<(isize, u32)>>,
    /// What this crate is moving.
    moves: Cell<Moves>,
    /// The window that is under the pointer in the place of a picture, and the dots to the inch of the screen there. It
    /// has those, and not the ones of the screen most of it is on: its size follows from them, and most of it would be on
    /// the other screen again.
    carried: Cell<(isize, u32)>,
    /// Whether a window is taking the size that goes with another screen. What comes of that is not another screen.
    scaling: Cell<bool>,
    /// The windows the system is holding the loop for, the innermost last.
    held: RefCell<Vec<Hold>>,
    /// What sends the handler's turn where the system waits for the mouse alone, once there was a need for it.
    sender: Cell<PTP_TIMER>,
    /// Whether others wait in the thread's queue behind the message at hand.
    more: Cell<bool>,
    quit: Cell<bool>,
}

thread_local! {
    static LOOP: Loop = const {
        Loop {
            waker: RefCell::new(None),
            queue: RefCell::new(VecDeque::new()),
            handler: RefCell::new(None),
            heard: Cell::new(false),
            windows: RefCell::new(Vec::new()),
            moves: Cell::new(Moves::None),
            carried: Cell::new((0, 0)),
            scaling: Cell::new(false),
            held: RefCell::new(Vec::new()),
            sender: Cell::new(0),
            more: Cell::new(false),
            quit: Cell::new(false),
        }
    };
}

impl Loop {
    /// Whether something waits for the handler.
    fn waits(&self) -> bool {
        !self.queue.borrow().is_empty()
    }

    /// Whether a report of a window does, or of what is carried.
    fn reports(&self) -> bool {
        let report = |one: &Waiting| matches!(one, Waiting::Report(..) | Waiting::Carried(_));
        self.queue.borrow().iter().any(report)
    }

    /// Hands the handler all that waits for it.
    fn deliver(&self, handler: &mut dyn Handler) {
        loop {
            let next = self.queue.borrow_mut().pop_front();
            let Some(next) = next else { break };
            self.heard.set(true);
            match next {
                Waiting::Report(_, key, message, more) => handler.message(key, message, more),
                Waiting::Wake => handler.woken(),
                Waiting::Layout => handler.layout(),
                Waiting::Carried(carried) => handler.carried(carried),
            }
        }
    }

    /// Has the handler's next turn come after so many milliseconds, or not at all, while the system holds the loop.
    fn tick(&self, after: Option<u32>) {
        let Some(ear) = self.waker.borrow().as_ref().map(|waker| waker.ear) else {
            return;
        };
        let press = self.held.borrow().last().is_some_and(|hold| hold.press);
        // SAFETY: sets or clears a timer on a window of this thread, by its number. The other timer's function lives as
        // long as the program and is handed a number; the time it is set for lives through the call.
        unsafe {
            match after {
                None => {
                    KillTimer(ear as HWND, HELD);
                }
                Some(after) if !press => {
                    SetTimer(ear as HWND, HELD, after, None);
                }
                Some(after) => {
                    if self.sender.get() == 0 {
                        let ear = ear as *mut c_void;
                        self.sender
                            .set(CreateThreadpoolTimer(Some(ticked), ear, null()));
                    }
                    // In units of 100 ns, negative for a time from now.
                    let due = -10_000 * i64::from(after);
                    let due = FILETIME {
                        dwLowDateTime: due as u32,
                        dwHighDateTime: (due >> 32) as u32,
                    };
                    if self.sender.get() != 0 {
                        SetThreadpoolTimer(self.sender.get(), &due, 0, 0);
                    }
                }
            }
        }
    }

    /// The system holds the loop for this window from now on.
    fn hold(&self, hwnd: HWND, press: bool) {
        let hwnd = hwnd as isize;
        self.held.borrow_mut().push(Hold { hwnd, press });
    }

    /// The system let go of what it held for this window last, or of everything because the window is gone.
    fn unhold(&self, hwnd: HWND, gone: bool) {
        let of_this = |hold: &Hold| hold.hwnd == hwnd as isize;
        let mut held = self.held.borrow_mut();
        if gone {
            held.retain(|hold| !of_this(hold));
        } else if let Some(last) = held.iter().rposition(of_this) {
            held.remove(last);
        }
        let over = held.is_empty();
        drop(held);
        if over {
            self.tick(None);
        }
    }
}

/// Sends a loop the handler's turn.
///
/// # Safety
/// Called by the system with what its timer was handed: the loop's own window.
unsafe extern "system" fn ticked(_: PTP_CALLBACK_INSTANCE, ear: *mut c_void, _: PTP_TIMER) {
    // SAFETY: takes a window by its number, from any thread; for one that is gone it fails.
    unsafe { SendNotifyMessageW(ear, TURN, 0, 0) };
}

/// Keeps a report of a window until the handler is free.
fn push(hwnd: HWND, shared: &Shared, message: Message) {
    if !shared.gone.load(Relaxed) {
        let _ = LOOP.try_with(|state| {
            let more = state.more.get();
            let report = Waiting::Report(hwnd as isize, shared.key, message, more);
            state.queue.borrow_mut().push_back(report);
        });
    }
}

/// Keeps what happened to what is carried until the handler is free.
fn push_carried(carried: Carried) {
    LOOP.with(|state| {
        let mut queue = state.queue.borrow_mut();
        queue.push_back(Waiting::Carried(carried));
    });
}

/// Hands the handler what is queued, unless it is running: then the call that runs it hands it over.
fn drain() {
    let _ = LOOP.try_with(|state| {
        if state.moves.get() == Moves::All {
            return;
        }
        let Some(handler) = state.handler.borrow().clone() else {
            return;
        };
        let Ok(mut handler) = handler.try_borrow_mut() else {
            return;
        };
        let handler = &mut *handler;
        state.deliver(handler);
        let Some(hold) = state.held.borrow().last().copied() else {
            return;
        };
        // The system holds the loop: the handler's turn comes here, and a timer brings the next one.
        handler.turn();
        state.deliver(handler);
        let wait = handler.idle();
        if wait == Wait::Quit {
            state.quit.set(true);
            state.tick(None);
            // Ends the move, the resize or the menu the system holds the loop for.
            // SAFETY: gives up the mouse and speaks to a window by its number.
            unsafe {
                ReleaseCapture();
                SendMessageW(hold.hwnd as HWND, WM_CANCELMODE, 0, 0);
            }
            return;
        }
        state.tick(match wait {
            // The window it was held for is gone.
            _ if state.held.borrow().is_empty() => None,
            // What its turn led to was reported meanwhile.
            _ if state.waits() => Some(SOON),
            Wait::Until(at) => {
                let left = at.saturating_duration_since(Instant::now()).as_millis();
                Some(left.clamp(SOON.into(), 60_000) as u32)
            }
            Wait::Message => None,
            Wait::Poll | Wait::Quit => Some(SOON),
        });
    });
}

/// What a run leaves in the thread. It goes however the run ends, the handler first: by the end of the thread, what a
/// handler needs to let go of its windows may be gone.
struct Run {
    timer: HANDLE,
}

impl Drop for Run {
    fn drop(&mut self) {
        if !self.timer.is_null() {
            // SAFETY: the timer the run made, closed once.
            unsafe { CloseHandle(self.timer) };
        }
        carry::clear();
        let (waker, sender) = LOOP.with(|state| {
            state.handler.replace(None);
            state.queue.borrow_mut().clear();
            state.held.borrow_mut().clear();
            (state.waker.take(), state.sender.replace(0))
        });
        if sender != 0 {
            // SAFETY: the timer this loop made, stopped and then closed once its function no longer runs.
            unsafe {
                SetThreadpoolTimer(sender, null(), 0, 0);
                WaitForThreadpoolTimerCallbacks(sender, 1);
                CloseThreadpoolTimer(sender);
            }
        }
        if let Some(waker) = waker {
            // Nothing hears a wake any more: one is taken to be on its way for good.
            waker.woken.store(true, Relaxed);
            // SAFETY: a window this thread made.
            unsafe { DestroyWindow(waker.ear as HWND) };
        }
    }
}

/// Runs the loop of this thread's windows until `handler` asks to quit, and gives the handler back.
pub fn run<H: Handler + 'static>(handler: H) -> H {
    let handler = Rc::new(RefCell::new(handler));
    LOOP.with(|state| {
        let shared: Rc<RefCell<dyn Handler>> = handler.clone();
        state.handler.replace(Some(shared));
        state.quit.set(false);
    });
    // SAFETY: a timer of this thread's own, closed with the run; a system too old for the precise kind gives none.
    let timer: HANDLE = unsafe {
        CreateWaitableTimerExW(
            null(),
            null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS,
        )
    };
    let run = Run { timer };
    // SAFETY: a structure of plain data.
    let mut message: MSG = unsafe { zeroed() };
    loop {
        // SAFETY: the message structure is plain data the system fills; each message is dispatched to the
        // procedure of the window it names.
        let quit = unsafe {
            let began = Instant::now();
            loop {
                if PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) == 0 {
                    break false;
                }
                if message.message == WM_QUIT {
                    break true;
                }
                // The upper half is what waits there now, whether or not it was seen before.
                let more = GetQueueStatus(ANYTHING) >> 16 != 0;
                LOOP.with(|state| state.more.set(more));
                TranslateMessage(&message);
                DispatchMessageW(&message);
                LOOP.with(|state| state.more.set(false));
                // What came while the last one was answered waits for the handler's turn, and so does what comes faster
                // than it is answered: input that never rests in one window keeps no other waiting.
                if !more || began.elapsed() > HEARING {
                    break false;
                }
            }
        };
        drain();
        if quit || LOOP.with(|state| state.quit.get()) {
            break;
        }
        // What the handler asks of its windows in its turn may be reported before the turn is over. A wake keeps it from
        // nothing: one that comes in every turn would do so for good.
        LOOP.with(|state| state.heard.set(false));
        let again = handler.borrow_mut().turn();
        if again || LOOP.with(Loop::reports) {
            continue;
        }
        let wait = handler.borrow_mut().idle();
        // That another program took the keyboard is said to a thread as it asks for a message, and is none itself: the
        // system does not name it among what waits, and a wait that begins after it is not ended by it.
        // SAFETY: as above; the message is left where it is.
        unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE) };
        if LOOP.with(|state| state.waits() || state.heard.get()) {
            continue;
        }
        // SAFETY: waits on this thread's queue, and on the timer when there is one.
        unsafe {
            match wait {
                Wait::Quit => break,
                Wait::Poll => {}
                Wait::Message => {
                    MsgWaitForMultipleObjectsEx(0, null(), INFINITE, ANYTHING, MWMO_INPUTAVAILABLE);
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
                            ANYTHING,
                            MWMO_INPUTAVAILABLE,
                        );
                    } else {
                        MsgWaitForMultipleObjectsEx(
                            0,
                            null(),
                            left.as_millis().clamp(1, 60_000) as u32,
                            ANYTHING,
                            MWMO_INPUTAVAILABLE,
                        );
                    }
                }
            }
        }
    }
    drop(run);
    match Rc::try_unwrap(handler) {
        Ok(handler) => handler.into_inner(),
        // The loop's own reference was just dropped, and the procedure holds one only while it runs.
        Err(_) => unreachable!("the handler is still shared after its loop ended"),
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The style of a window and the extended one.
fn style(open: &Open) -> (u32, u32) {
    // Its panes are not cut out of it: it is painted under them.
    if open.owner.is_some() {
        return (WS_POPUP | WS_CLIPSIBLINGS, 0);
    }
    let mut style = WS_OVERLAPPEDWINDOW | WS_CLIPSIBLINGS;
    if !open.resizable {
        style &= !(WS_THICKFRAME | WS_MAXIMIZEBOX);
    }
    (style, WS_EX_APPWINDOW)
}

/// Readies the process for windows, before the first of them, and names the module they belong to.
fn process() -> HMODULE {
    static PROCESS: Once = Once::new();
    // SAFETY: these calls are made once for the process, with class structures that live through the call and
    // procedures that live as long as the program.
    unsafe {
        let instance = GetModuleHandleW(null());
        PROCESS.call_once(|| {
            // Refused when the program's manifest already said how it scales: then the manifest stands.
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let mut description: WNDCLASSEXW = zeroed();
            description.cbSize = size_of::<WNDCLASSEXW>() as u32;
            description.hInstance = instance;
            // A context of its own, which OpenGL asks of the windows it draws in.
            description.style = CS_OWNDC;
            description.lpfnWndProc = Some(pane::procedure);
            description.lpszClassName = pane::PANE;
            RegisterClassExW(&description);
            description.style = 0;
            description.lpfnWndProc = Some(procedure);
            description.lpszClassName = WINDOW;
            RegisterClassExW(&description);
            description.lpfnWndProc = Some(ear);
            description.lpszClassName = EAR;
            RegisterClassExW(&description);
            description.lpfnWndProc = Some(carry::picture);
            description.lpszClassName = carry::PICTURE;
            RegisterClassExW(&description);
        });
        instance
    }
}

impl Window {
    /// Makes a window of this thread, hidden, with no size asked of it yet. The thread that makes it runs its
    /// loop ([`run`]).
    pub fn open(open: &Open) -> io::Result<Self> {
        // The loop has a window of its own by the time it has one of these.
        waker()?;
        let shared = Arc::new(Shared {
            key: open.key,
            gone: AtomicBool::new(false),
            framed: open.framed,
            least: [AtomicU32::new(0), AtomicU32::new(0)],
            most: [AtomicU32::new(0), AtomicU32::new(0)],
            cursor: AtomicIsize::new(cursor(Shape::Arrow)),
            accepts: AtomicBool::new(false),
            buttons: AtomicU32::new(0),
            stood: Mutex::new(Vec::new()),
            inside: AtomicBool::new(false),
            keyboard: AtomicBool::new(false),
            composes: AtomicBool::new(false),
            given_up: AtomicBool::new(false),
            half: AtomicU32::new(0),
            windowed: Mutex::new(None),
            panes: Mutex::new(Vec::new()),
        });
        let title = wide(open.title);
        let (style, extended) = style(open);
        let owner = open.owner.map_or(null_mut(), Self::hwnd);
        // SAFETY: the class is registered, the title is terminated and lives through the call, and the pointer
        // handed over is borrowed by the procedure only to take a reference of its own.
        let hwnd = unsafe {
            CreateWindowExW(
                extended,
                WINDOW,
                title.as_ptr(),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                owner,
                null_mut(),
                process(),
                Arc::as_ptr(&shared).cast(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: calls on the window just made, on its own thread, with a value that lives through the call and has the
        // size said.
        unsafe {
            LOOP.with(|state| state.windows.borrow_mut().push((hwnd as isize, open.key)));
            if !owner.is_null() {
                // It comes and goes with its owner, not in a movement of its own.
                let still = 1i32;
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_TRANSITIONS_FORCEDISABLED as u32,
                    (&raw const still).cast(),
                    size_of::<i32>() as u32,
                );
            } else if !open.framed {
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
            files::register(hwnd, shared.clone());
            // No field has the keyboard yet: the input method stays out of the way of the keys.
            text::enable(hwnd, false);
        }
        Ok(Self {
            hwnd: hwnd as isize,
            // SAFETY: asks which thread this is.
            thread: unsafe { GetCurrentThreadId() },
            shared,
        })
    }

    fn hwnd(&self) -> HWND {
        self.hwnd as HWND
    }

    /// Has the system paint its frame around the window dark, or light. One from before there were dark ones keeps it
    /// light.
    pub fn darken(&self, dark: bool) {
        let dark = i32::from(dark);
        // SAFETY: a request about a window by its number, with a value that lives through the call and has the size said.
        unsafe {
            DwmSetWindowAttribute(
                self.hwnd(),
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&raw const dark).cast(),
                size_of::<i32>() as u32,
            )
        };
    }

    /// Dots to the inch of the screen the window is on; 96 is one physical pixel to a logical unit. One that belongs to
    /// another has the scale of that one, also where it hangs over to another screen: the two are measured together. One
    /// that is [held](Self::hold) has that of the screen under the pointer.
    pub fn dpi(&self) -> u32 {
        // SAFETY: questions about a window by its number; a window that is gone answers 0.
        unsafe {
            let first = GetAncestor(self.hwnd(), GA_ROOTOWNER);
            match carried_dots(first).unwrap_or_else(|| GetDpiForWindow(first)) {
                0 => 96,
                dpi => dpi,
            }
        }
    }

    /// The client area, in physical pixels: none while the window is in the task bar only.
    pub fn client_size(&self) -> (u32, u32) {
        if self.is_minimized() {
            return (0, 0);
        }
        let mut area = RECT::default();
        // SAFETY: fills the rectangle given.
        unsafe { GetClientRect(self.hwnd(), &mut area) };
        (area.right.max(0) as u32, area.bottom.max(0) as u32)
    }

    /// The top left corner of the client area on the desktop, in physical pixels.
    pub fn corner(&self) -> (i32, i32) {
        let corner = corner(self.hwnd());
        (corner.x, corner.y)
    }

    /// The outer top left corner on the desktop, in physical pixels.
    pub fn position(&self) -> (i32, i32) {
        self.outer().0
    }

    /// That corner, and the size with the frame.
    pub fn outer(&self) -> ((i32, i32), (u32, u32)) {
        let mut outer = RECT::default();
        // SAFETY: fills the rectangle given.
        unsafe { GetWindowRect(self.hwnd(), &mut outer) };
        let outer = Screen::from(outer);
        (outer.position, outer.size)
    }

    /// What the system says of the screen most of the window is on.
    fn monitor(&self) -> MONITORINFO {
        // SAFETY: a question about a window by its number.
        told(unsafe { MonitorFromWindow(self.hwnd(), MONITOR_DEFAULTTONEAREST) })
    }

    /// The screen most of the window is on.
    pub fn screen(&self) -> Screen {
        self.monitor().rcMonitor.into()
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

    /// Moves and sizes a window in one step, with its frame, in physical pixels of the desktop. One that belongs to
    /// another nothing else moves, but a move of the one it belongs to.
    pub fn stand(&self, (x, y): (i32, i32), (width, height): (u32, u32)) {
        let pixels = |length: u32| length.min(i32::MAX as u32) as i32;
        let (width, height) = (pixels(width), pixels(height));
        // SAFETY: a request about a window by its number.
        moving(Moves::One, || unsafe {
            SetWindowPos(self.hwnd(), null_mut(), x, y, width, height, STILL)
        });
    }

    /// The least and the most the client area may be while the person resizes it, in logical units.
    pub fn limit(&self, least: Option<(f32, f32)>, most: Option<(f32, f32)>) {
        for (kept, limit) in [(&self.shared.least, least), (&self.shared.most, most)] {
            let (width, height) = limit.unwrap_or((0., 0.));
            kept[0].store(width.max(0.).to_bits(), Relaxed);
            kept[1].store(height.max(0.).to_bits(), Relaxed);
        }
    }

    /// Shows, hides, maximizes, minimizes or restores the window. What belongs to it goes and comes with it.
    pub fn show(&self, show: Show) {
        let command = match show {
            Show::Normal => SW_SHOW,
            Show::Inactive => SW_SHOWNOACTIVATE,
            Show::Maximized => SW_SHOWMAXIMIZED,
            Show::Minimized => SW_MINIMIZE,
            Show::Restored => SW_RESTORE,
            Show::Hidden => SW_HIDE,
        };
        // SAFETY: questions and requests about windows by their numbers; there may be no owner. What a window took along
        // is all that comes back with it.
        unsafe {
            let hwnd = self.hwnd();
            if show == Show::Hidden {
                ShowOwnedPopups(hwnd, 0);
            }
            if show == Show::Inactive && !owner(hwnd).is_null() {
                show_above_owner(hwnd);
            } else {
                ShowWindow(hwnd, command);
            }
            // The system does this for a window that is put in the task bar and comes back from there, and for no other.
            for one in [hwnd, owner(hwnd)] {
                if !one.is_null() {
                    let seen = IsWindowVisible(one) != 0 && IsIconic(one) == 0;
                    ShowOwnedPopups(one, seen.into());
                }
            }
        }
    }

    /// Keeps the window unseen while it is shown, or lets it be seen: what was drawn in it by then is there when it
    /// appears. The system does the same with what belongs to it, whatever was asked for that before.
    pub fn veil(&self, veiled: bool) {
        veil(self.hwnd(), veiled);
    }

    /// Has the compositor take the top byte of each pixel for how opaque it is, with the colours multiplied by it, or
    /// leave that byte alone.
    pub fn see_through(&self, through: bool) {
        // SAFETY: a region is made that covers nothing, which has the compositor blur nothing and read all of the window,
        // and is freed after the request about the window, by its number.
        unsafe {
            let nothing = CreateRectRgn(0, 0, -1, -1);
            let behind = DWM_BLURBEHIND {
                dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                fEnable: through.into(),
                hRgnBlur: nothing,
                fTransitionOnMaximized: 0,
            };
            DwmEnableBlurBehindWindow(self.hwnd(), &behind);
            DeleteObject(nothing);
        }
    }

    /// Whether the window fills the work area.
    pub fn is_maximized(&self) -> bool {
        // SAFETY: a question about a window by its number.
        unsafe { IsZoomed(self.hwnd()) != 0 }
    }

    /// The sides with which it stands at the end of the part of its screen that windows have, left, top, right and
    /// bottom, once a person had the system put it there: into one half, or a corner. None for any other window, and where
    /// the system is too old to say.
    pub fn snapped(&self) -> [bool; 4] {
        type IsWindowArranged = unsafe extern "system" fn(HWND) -> i32;
        static ASKS: LazyLock<Option<IsWindowArranged>> = LazyLock::new(|| {
            // SAFETY: names that end in a zero, of a library every program with a window has and never lets go of. No
            // header has the function; it is documented as declared here, and found by its name.
            unsafe {
                let library = GetModuleHandleW(windows_sys::w!("user32.dll"));
                let found = GetProcAddress(library, windows_sys::s!("IsWindowArranged"))?;
                Some(std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    IsWindowArranged,
                >(found))
            }
        });
        let mut seen = RECT::default();
        // SAFETY: questions about a window by its number, and one rectangle that is filled with where it is seen. The frame
        // that is there to be taken hold of lies outside of that.
        let known = unsafe {
            ASKS.is_some_and(|asks| asks(self.hwnd()) != 0)
                && DwmGetWindowAttribute(
                    self.hwnd(),
                    DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                    (&raw mut seen).cast(),
                    size_of::<RECT>() as u32,
                ) == S_OK
        };
        let ends = self.monitor().rcWork;
        [
            known && seen.left <= ends.left,
            known && seen.top <= ends.top,
            known && seen.right >= ends.right,
            known && seen.bottom >= ends.bottom,
        ]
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
                    SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW as isize));
                    // Shown, it takes the keyboard with the screen; hidden, neither.
                    let quiet = if self.is_visible() { 0 } else { SWP_NOACTIVATE };
                    cover(hwnd, SWP_NOOWNERZORDER | SWP_FRAMECHANGED | quiet);
                }
                // Hidden meanwhile, it stays so. To put a placement back is to show the window or to hide it, and
                // either brings it the keyboard.
                (false, Some((style, placement))) if !self.is_visible() => {
                    drop(windowed);
                    let style = style & !((WS_VISIBLE | WS_MAXIMIZE) as isize);
                    SetWindowLongPtrW(hwnd, GWL_STYLE, style);
                    // The place is counted from the corner of the part of the screen windows may fill.
                    let at = placement.rcNormalPosition;
                    let MONITORINFO {
                        rcMonitor: screen,
                        rcWork: work,
                        ..
                    } = self.monitor();
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        at.left + work.left - screen.left,
                        at.top + work.top - screen.top,
                        at.right - at.left,
                        at.bottom - at.top,
                        SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                }
                (false, Some((style, placement))) => {
                    drop(windowed);
                    SetWindowLongPtrW(hwnd, GWL_STYLE, style | WS_VISIBLE as isize);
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

    /// Brings the window to the front, from the task bar if it is there, and asks for the keyboard. The system grants it
    /// to the program the person is using, and to one that has the [leave](let_forward) of that one. Any other window
    /// stays where it is, and is marked in the task bar.
    pub fn focus(&self) {
        // SAFETY: a request about a window by its number.
        let granted = unsafe { SetForegroundWindow(self.hwnd()) } != 0;
        // One that is restored before it is asked for comes to the front without leave.
        if granted && self.is_minimized() {
            self.show(Show::Restored);
        }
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
        redraw(self.hwnd());
    }

    /// Lets the input method compose for this window, or keeps it out of the way of the keys. What it composes then is given
    /// up, and nothing more is told of it.
    pub fn compose(&self, enabled: bool) {
        if !enabled {
            give_up(self.hwnd(), &self.shared);
        }
        // SAFETY: a request about a window by its number.
        unsafe { text::enable(self.hwnd(), enabled) };
    }

    /// Tells the input method where the caret is, in physical pixels of the client area: it places what it
    /// shows beside that rectangle.
    pub fn caret(&self, x: i32, y: i32, width: i32, height: i32) {
        // SAFETY: a request about a window by its number.
        unsafe { text::place(self.hwnd(), x, y, width, height) };
    }

    /// Has the pointer that is down in this window carry something over all windows of the loop, and other programs, from
    /// now on. The window hears no more of that pointer. What comes of it is told as [`Carried`], and that ends once, also
    /// if it did not begin; the window may be gone by then.
    pub fn carry(&self, held: Carry) {
        carry::begin(self, held);
    }

    /// Has every pointer go through the window to what is under it, in every program, or come over it again.
    pub fn let_through(&self, through: bool) {
        // SAFETY: questions and requests about a window by its number.
        unsafe {
            let hwnd = self.hwnd();
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let both = (WS_EX_LAYERED | WS_EX_TRANSPARENT) as isize;
            let wanted = if through { style | both } else { style & !both };
            if wanted != style {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, wanted);
                if through {
                    // Without this one that is layered is not seen at all.
                    SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
                }
            }
        }
    }

    /// Moves the window, over the others, to where the point `grip` of its client area, in logical units, is at `at` on the
    /// desktop, in physical pixels. It has the scale of the screen there until it is [let down](Self::let_down). One that
    /// belongs to another stays where that has it.
    pub fn hold(&self, grip: (i32, i32), at: (i32, i32)) {
        let hwnd = self.hwnd();
        if !owner(hwnd).is_null() {
            return;
        }
        let before = self.dpi();
        let dots = dots_at(POINT { x: at.0, y: at.1 });
        let _ = LOOP.try_with(|state| state.carried.set((self.hwnd, dots)));
        let (position, corner) = (self.position(), self.corner());
        let frame = (corner.0 - position.0, corner.1 - position.1);
        let pixels = |units: i32| (units as f32 * dots as f32 / 96.).round() as i32;
        let size = (dots != before).then(|| {
            let (width, height) = self.client_size();
            let scaled = |length: u32| (length as f32 * dots as f32 / before as f32).round();
            outer(
                hwnd,
                &self.shared,
                scaled(width) as u32,
                scaled(height) as u32,
            )
        });
        let (width, height) = size.unwrap_or_default();
        let keeps = if size.is_none() { SWP_NOSIZE } else { 0 };
        // SAFETY: a request about a window by its number.
        unsafe {
            SetWindowPos(
                hwnd,
                HWND_TOP,
                at.0 - pixels(grip.0) - frame.0,
                at.1 - pixels(grip.1) - frame.1,
                width,
                height,
                keeps | SWP_NOACTIVATE,
            )
        };
        if size.is_some() {
            push(hwnd, &self.shared, Message::Size { minimized: false });
        }
    }

    /// The window is not under the pointer any more, which is at `at` now, in physical pixels of the desktop. It has the
    /// scale of the screen most of it is on again, and the size that goes with that.
    pub fn let_down(&self, at: (i32, i32)) {
        let hwnd = self.hwnd();
        let carried = LOOP.try_with(|state| state.carried.take());
        let Some((_, dots)) = carried.ok().filter(|(one, _)| *one == self.hwnd) else {
            return;
        };
        let at = POINT { x: at.0, y: at.1 };
        // SAFETY: questions about the desktop, with structures that live through the calls.
        let (home, screen) = unsafe {
            let home = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
            let most = |area: &RECT| dots_of(MonitorFromRect(area, MONITOR_DEFAULTTONEAREST));
            (told(home).rcMonitor, most)
        };
        let mut outer = RECT::default();
        // SAFETY: fills the rectangle given.
        unsafe { GetWindowRect(hwnd, &mut outer) };
        let stays = set_down(outer, dots, at, home, screen);
        scaling(|| {
            // SAFETY: a request about a window by its number.
            unsafe {
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    stays.left,
                    stays.top,
                    stays.right - stays.left,
                    stays.bottom - stays.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            }
        });
        if self.dpi() != dots {
            push(hwnd, &self.shared, Message::Size { minimized: false });
        }
    }

    /// A contact that is down in the window is taken for something else.
    fn lose_contact(&self, id: u32) {
        self.shared
            .measure(self.hwnd(), Some(id), POINT::default(), false);
        let lost = Message::Contact {
            id,
            pen: (pointer_kind(id) == Some(PT_PEN)).then_some(Nib::Tip),
            phase: Phase::Leave,
            x: 0,
            y: 0,
            primary: false,
        };
        push(self.hwnd(), &self.shared, lost);
    }

    /// Answers whether the files last reported over the window would be taken there.
    pub fn accept_files(&self, accepted: bool) {
        self.shared.accepts.store(accepted, Relaxed);
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.shared.gone.store(true, Relaxed);
        // What was heard of it and not taken yet goes too: its owner may call the next window by the same key.
        let of_this =
            |waiting: &Waiting| matches!(waiting, Waiting::Report(hwnd, ..) if *hwnd == self.hwnd);
        let _ = LOOP.try_with(|state| {
            state.queue.borrow_mut().retain(|waiting| !of_this(waiting));
            let mut windows = state.windows.borrow_mut();
            windows.retain(|(one, _)| *one != self.hwnd);
        });
        // SAFETY: a window is destroyed by the thread that made it; any other asks that thread to.
        unsafe {
            if GetCurrentThreadId() == self.thread {
                close(self.hwnd());
            } else {
                PostMessageW(self.hwnd(), GONE, 0, 0);
            }
        }
    }
}

/// Destroys a window of this thread that its owner let go of, unless it is still needed for a while.
fn close(hwnd: HWND) {
    if !carry::keep(hwnd) {
        // SAFETY: a request about a window by its number, on its own thread.
        unsafe { DestroyWindow(hwnd) };
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the window exists for as long as `self`, which the handle borrows.
        Ok(unsafe { WindowHandle::borrow_raw(handle(self.hwnd)?) })
    }
}

/// What others call a window of this program by.
fn handle(hwnd: isize) -> Result<RawWindowHandle, HandleError> {
    let hwnd = NonZeroIsize::new(hwnd).ok_or(HandleError::Unavailable)?;
    let mut handle = Win32WindowHandle::new(hwnd);
    // SAFETY: asks for the module of this program.
    handle.hinstance = NonZeroIsize::new(unsafe { GetModuleHandleW(null()) } as isize);
    Ok(RawWindowHandle::Win32(handle))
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

/// The top left corner of a window's client area on the desktop.
fn corner(hwnd: HWND) -> POINT {
    let mut corner = POINT::default();
    // SAFETY: a question about a window by its number, which fills the point given.
    unsafe { ClientToScreen(hwnd, &mut corner) };
    corner
}

/// Has the input method give up what it composes for a window. It would settle that by itself as it loses the keyboard, or
/// as it is let compose again, and say so: that would be written a second time, or into another field.
fn give_up(hwnd: HWND, shared: &Shared) {
    if shared.composes.load(Relaxed) {
        shared.given_up.store(true, Relaxed);
        // SAFETY: a request about a window by its number.
        unsafe { text::cancel(hwnd) };
    }
}

/// Whether the system has this window in front of all others.
fn leads(hwnd: HWND) -> bool {
    // SAFETY: a question about the desktop.
    unsafe { GetForegroundWindow() == hwnd }
}

/// Tells whether the window has the keyboard, if that is news. The system gives a window that asks for the front and is
/// refused, or opens behind the program the person is using, the focus of its thread all the same: what is typed goes to
/// that program.
fn has_keyboard(hwnd: HWND, shared: &Shared, focused: bool) {
    let has = focused && leads(hwnd);
    if shared.keyboard.swap(has, Relaxed) != has {
        push(hwnd, shared, Message::Focus(has));
    }
}

/// Lights the frames of this window and of those it belongs to as far as the window in front, which is `active` now,
/// belongs to them. That one itself is lit by the system.
fn light(hwnd: HWND, active: HWND) {
    let mut one = hwnd;
    while !one.is_null() {
        if one != active {
            let lit = belongs(active, one);
            // SAFETY: a request about a window of this thread by its number.
            unsafe { DefWindowProcW(one, WM_NCACTIVATE, lit.into(), -1) };
        }
        one = owner(one);
    }
}

/// The loop's own window; null before there is one.
fn own_window() -> HWND {
    LOOP.with(|state| {
        let waker = state.waker.borrow();
        waker.as_ref().map_or(null_mut(), |waker| waker.ear as HWND)
    })
}

/// What a window of this loop is called by its owner; `None` for any other window.
fn known(hwnd: HWND) -> Option<u32> {
    LOOP.with(|state| {
        let windows = state.windows.borrow();
        let mut found = windows.iter().filter(|(one, _)| *one == hwnd as isize);
        found.next().map(|(_, key)| *key)
    })
}

/// Has the system ask a window for a frame, and none of its panes: they ask the window in their turn. A request that names
/// nothing as lost would be over once the loop has looked whether something waits.
fn redraw(hwnd: HWND) {
    // SAFETY: a request about a window by its number, for all of its client area.
    unsafe { RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_NOCHILDREN) };
}

/// Whether the person chose in the system's settings that programs are dark. `None` where it has no such choice.
pub fn dark() -> Option<bool> {
    let mut light = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: both names are terminated, and the value lives through the call and has the size said.
    let said = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            windows_sys::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            windows_sys::w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut light).cast(),
            &raw mut size,
        )
    };
    (said == ERROR_SUCCESS).then_some(light == 0)
}

/// Keeps a window unseen while it is shown, or lets it be seen.
fn veil(hwnd: HWND, veiled: bool) {
    let veiled = i32::from(veiled);
    // SAFETY: a request about a window by its number, with a value that lives through the call and has the size said. A
    // system without this refuses it, and the window is seen as soon as it is shown.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK as u32,
            (&raw const veiled).cast(),
            size_of::<i32>() as u32,
        )
    };
}

/// What kind of pointer the system calls by this number, while there is one.
fn pointer_kind(id: u32) -> Option<i32> {
    let mut kind = 0;
    // SAFETY: a question that fills the number given.
    let known = unsafe { GetPointerType(id, &mut kind) } != 0;
    known.then_some(kind)
}

/// The window this one belongs to; null if it belongs to none.
fn owner(hwnd: HWND) -> HWND {
    // SAFETY: a question about a window by its number.
    unsafe { GetWindow(hwnd, GW_OWNER) }
}

/// Dots to the inch of the screen that is at this place of the desktop, or is nearest to it.
fn dots_at(at: POINT) -> u32 {
    // SAFETY: a question about the desktop.
    dots_of(unsafe { MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST) })
}

/// Dots to the inch of a screen.
fn dots_of(screen: HMONITOR) -> u32 {
    let (mut x, mut y) = (0, 0);
    // SAFETY: fills the numbers given. The two are always the same.
    match unsafe { GetDpiForMonitor(screen, MDT_EFFECTIVE_DPI, &mut x, &mut y) } {
        S_OK if x > 0 => x,
        _ => 96,
    }
}

/// Dots to the inch of a window that is under the pointer in the place of a picture.
fn carried_dots(hwnd: HWND) -> Option<u32> {
    let carried = LOOP.try_with(|state| state.carried.get()).ok();
    let carried = carried.filter(|(one, _)| *one != 0 && *one == hwnd as isize);
    carried.map(|(_, dots)| dots)
}

/// Gives a window the size that goes with another screen. Returns what `act` does, or `None` if that is what is being done.
fn scaling<R>(act: impl FnOnce() -> R) -> Option<R> {
    let begun = |now| LOOP.try_with(|state| state.scaling.replace(now));
    if begun(true).unwrap_or(true) {
        return None;
    }
    let done = act();
    let _ = begun(false);
    Some(done)
}

/// Where a window stays that was carried, once the pointer lets go of it at `at`. It is at `outer` with `dots` to the inch,
/// those of the screen the pointer is on, which lies at `home`. `most` says how many the screen has that most of an area
/// is on.
///
/// Its scale is that of the screen most of it is on from then on. So it has the size that goes with that, with the same
/// point of it under the pointer. If most of it is on the other screen again with that size, there is no place here where
/// it could stay: it keeps its size, and is moved onto the screen of the pointer for as much as it takes.
fn set_down(outer: RECT, dots: u32, at: POINT, home: RECT, most: impl Fn(&RECT) -> u32) -> RECT {
    let there = most(&outer);
    if there == dots {
        return outer;
    }
    let scaled = |from: i32, at: i32| {
        let far = f64::from(from - at) * f64::from(there) / f64::from(dots);
        at + far.round() as i32
    };
    let about = RECT {
        left: scaled(outer.left, at.x),
        top: scaled(outer.top, at.y),
        right: scaled(outer.right, at.x),
        bottom: scaled(outer.bottom, at.y),
    };
    if most(&about) == there {
        return about;
    }
    // Its middle is on that screen then, and so is more than half of it.
    let onto = |from: i32, to: i32, low: i32, high: i32| {
        let middle = from + (to - from) / 2;
        middle.clamp(low, (high - 1).max(low)) - middle
    };
    let x = onto(outer.left, outer.right, home.left, home.right);
    let y = onto(outer.top, outer.bottom, home.top, home.bottom);
    RECT {
        left: outer.left + x,
        top: outer.top + y,
        right: outer.right + x,
        bottom: outer.bottom + y,
    }
}

/// Has a window cover the screen it is on.
fn cover(hwnd: HWND, flags: u32) {
    // SAFETY: a question and a request about a window by its number.
    unsafe {
        let RECT {
            left,
            top,
            right,
            bottom,
        } = told(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)).rcMonitor;
        SetWindowPos(hwnd, HWND_TOP, left, top, right - left, bottom - top, flags);
    }
}

/// Shows a window that belongs to another right above that one and whatever else belongs to it. The system would put it
/// above every window there is, the one a person works in as well.
fn show_above_owner(hwnd: HWND) {
    const FLAGS: u32 =
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW;
    let owner = owner(hwnd);
    // SAFETY: questions about windows by their numbers.
    let over = |one: HWND| unsafe { GetWindow(one, GW_HWNDPREV) };
    let mut above = over(owner);
    while belongs(above, owner) {
        above = over(above);
    }
    // SAFETY: a request about a window by its number. Where there is none above, it goes before all others.
    unsafe { SetWindowPos(hwnd, above, 0, 0, 0, 0, FLAGS) };
}

/// Whether a window is another or belongs to it, to one that does, and so on.
fn belongs(mut hwnd: HWND, to: HWND) -> bool {
    while !hwnd.is_null() && hwnd != to {
        hwnd = owner(hwnd);
    }
    hwnd == to
}

/// Moves windows with a request of this crate's own.
fn moving<R>(what: Moves, request: impl FnOnce() -> R) -> R {
    let moves = |what| LOOP.try_with(|state| state.moves.replace(what));
    let before = moves(what);
    let done = request();
    let _ = moves(before.unwrap_or(Moves::None));
    done
}

/// Takes along what belongs to a window that is about to be moved. All of them go in one request, and the compositor shows
/// that at once: asked for one after another, some of its pictures have one moved and not yet the others. What was asked for
/// is left with nothing to do. Whatever is more than a move is left as it is.
fn take_along(hwnd: HWND, change: &mut WINDOWPOS) {
    const MORE: u32 =
        SWP_NOMOVE | SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_HIDEWINDOW | SWP_STATECHANGED;
    let along: Vec<_> = LOOP
        .try_with(|state| {
            let windows = state.windows.borrow();
            let others = windows.iter().map(|(one, _)| *one as HWND);
            let along = others.filter(|one| *one != hwnd && belongs(*one, hwnd));
            along.collect()
        })
        .unwrap_or_default();
    if along.is_empty() || change.flags & MORE != 0 {
        return;
    }
    // SAFETY: questions about windows by their numbers, filling the rectangle given, and a request about them. One that
    // cannot be made has moved nothing: the system goes on with what it was asked for.
    unsafe {
        let mut outer = RECT::default();
        GetWindowRect(hwnd, &mut outer);
        let size = (outer.right - outer.left, outer.bottom - outer.top);
        let sized = change.flags & SWP_NOSIZE == 0 && (change.cx, change.cy) != size;
        let by = (change.x - outer.left, change.y - outer.top);
        if sized || by == (0, 0) || IsIconic(hwnd) != 0 {
            return;
        }
        let mut request = BeginDeferWindowPos(along.len() as i32 + 1);
        for one in std::iter::once(hwnd).chain(along) {
            GetWindowRect(one, &mut outer);
            let (x, y) = (outer.left + by.0, outer.top + by.1);
            request = DeferWindowPos(request, one, null_mut(), x, y, 0, 0, STILL | SWP_NOSIZE);
        }
        if moving(Moves::All, || EndDeferWindowPos(request)) != 0 {
            change.flags |= SWP_NOMOVE | SWP_NOSIZE;
        }
    }
}

/// Where a mouse message for this window says the mouse is, on the desktop.
fn point(hwnd: HWND, lparam: LPARAM) -> POINT {
    let mut at = POINT {
        x: (lparam & 0xFFFF) as i16 as i32,
        y: ((lparam >> 16) & 0xFFFF) as i16 as i32,
    };
    // SAFETY: a question about a window by its number, and a point that lives through the call.
    unsafe { ClientToScreen(hwnd, &mut at) };
    at
}

/// Whether the mouse message being handled was made up by the system from a contact or a pen, which this
/// procedure hears as what it is.
fn from_contact() -> bool {
    // SAFETY: asks about the message this thread is handling.
    (unsafe { GetMessageExtraInfo() } as usize & 0xFFFF_FF00) == FROM_CONTACT
}

/// The button that a message of the mouse is about, and the bit it is counted by.
fn mouse_button(message: u32, wparam: WPARAM) -> (MouseButton, u32) {
    match message {
        WM_LBUTTONDOWN | WM_LBUTTONUP => (MouseButton::Left, 1),
        WM_RBUTTONDOWN | WM_RBUTTONUP => (MouseButton::Right, 2),
        WM_MBUTTONDOWN | WM_MBUTTONUP => (MouseButton::Middle, 4),
        _ => {
            let extra = (wparam >> 16) & 3;
            (MouseButton::Extra(extra as u16), 8 << extra)
        }
    }
}

/// The procedure of the loop's own window.
///
/// # Safety
/// Called by the system, on the thread that made the window, with what the message says its arguments are.
unsafe extern "system" fn ear(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WAKE => {
            let _ = LOOP.try_with(|state| {
                if let Some(waker) = &*state.waker.borrow() {
                    waker.woken.swap(false, AcqRel);
                }
                state.queue.borrow_mut().push_back(Waiting::Wake);
            });
        }
        // The handler's turn comes with the drain below.
        TURN => {}
        carry::ANSWER => carry::answered(wparam as u32),
        WM_TIMER if wparam == carry::LATE => carry::settle(),
        WM_TIMER if wparam == HELD => {}
        // SAFETY: leaves the answer to the system, with the arguments it gave.
        _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
    drain();
    0
}

/// The procedure of every window its user makes with this crate.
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
        answer.unwrap_or_else(|| {
            // What a loop of the system's own hears in this call has nothing of this loop's behind it.
            let _ = LOOP.try_with(|state| state.more.set(false));
            // The system waits here to see what a press on the frame becomes: a move, a resize, a press on a button of
            // the caption or nothing.
            let press = matches!(message, WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN);
            if press {
                let _ = LOOP.try_with(|state| state.hold(hwnd, true));
                drain();
            }
            let answer = DefWindowProcW(hwnd, message, wparam, lparam);
            if press {
                let _ = LOOP.try_with(|state| state.unhold(hwnd, false));
            }
            answer
        })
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
    let push = |message| push(hwnd, shared, message);
    // SAFETY: every pointer read is the one the message is documented to carry, and every call is about the
    // window the message is for.
    unsafe {
        match message {
            WM_CLOSE => push(Message::Close),
            WM_DESTROY => {
                files::revoke(hwnd);
                let _ = LOOP.try_with(|state| state.unhold(hwnd, true));
                push(Message::Close);
            }
            GONE => close(hwnd),
            WM_PAINT => {
                ValidateRect(hwnd, null());
                push(Message::Paint);
            }
            WM_ERASEBKGND => return Some(1),
            WM_SIZE => {
                let minimized = wparam == SIZE_MINIMIZED as usize;
                if !minimized {
                    pane::fit(hwnd, shared);
                }
                push(Message::Size { minimized });
            }
            WM_MOVE => push(Message::Moved),
            WM_DISPLAYCHANGE => {
                if shared.covers() {
                    cover(hwnd, STILL);
                }
                push(Message::Moved);
            }
            WM_SETTINGCHANGE if wparam == SPI_SETWORKAREA as usize => push(Message::Moved),
            WM_SETTINGCHANGE => push(Message::Settings),
            WM_WINDOWPOSCHANGING => {
                let change = &mut *(lparam as *mut WINDOWPOS);
                let belongs = !owner(hwnd).is_null();
                match LOOP.try_with(|state| state.moves.get()) {
                    // Nobody else moves or sizes it. The system would, to the size it suggests as the scale changes.
                    Ok(Moves::None) if belongs => change.flags |= SWP_NOMOVE | SWP_NOSIZE,
                    Ok(Moves::All) if belongs => change.flags |= SWP_NOSIZE,
                    Ok(Moves::None | Moves::One) => take_along(hwnd, change),
                    _ => {}
                }
                return None;
            }
            WM_WINDOWPOSCHANGED if !owner(hwnd).is_null() => {
                let done = (*(lparam as *const WINDOWPOS)).flags;
                if done & (SWP_SHOWWINDOW | SWP_HIDEWINDOW) != 0 {
                    push(Message::Shown(done & SWP_SHOWWINDOW != 0));
                }
                return None;
            }
            // It has the scale of the window it belongs to, or of the screen under the pointer that holds it, wherever it
            // is itself.
            WM_DPICHANGED if !owner(hwnd).is_null() || carried_dots(hwnd).is_some() => {}
            WM_DPICHANGED if shared.covers() => {
                cover(hwnd, STILL);
                push(Message::Size { minimized: false });
            }
            WM_DPICHANGED => {
                // The place the system suggests keeps the window the same size to the eye on its new screen.
                let suggested = &*(lparam as *const RECT);
                scaling(|| {
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    )
                });
                push(Message::Size { minimized: false });
            }
            WM_GETMINMAXINFO => {
                if shared.covers() {
                    return None;
                }
                let limits = &mut *(lparam as *mut MINMAXINFO);
                let scale = match carried_dots(hwnd).unwrap_or_else(|| GetDpiForWindow(hwnd)) {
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
            WM_NCACTIVATE => {
                // A window that was refused the front has the focus of its thread from then on. This is all it hears once
                // the person takes it.
                if wparam != 0 && GetFocus() == hwnd && leads(hwnd) {
                    light(hwnd, hwnd);
                    has_keyboard(hwnd, shared, true);
                }
                // Keeps the system from painting a frame of its own over the client area.
                return (!shared.framed).then(|| DefWindowProcW(hwnd, message, wparam, -1));
            }
            // The frame the system paints is lit while the keyboard is in the window or in what belongs to it. The window
            // that has it now is lit by the system.
            WM_ACTIVATE => {
                let lost = wparam & 0xFFFF == WA_INACTIVE as usize;
                let active = if lost {
                    lparam as HWND
                } else if leads(hwnd) {
                    hwnd
                } else {
                    null_mut()
                };
                light(hwnd, active);
                return None;
            }
            WM_SETCURSOR if (lparam & 0xFFFF) as u32 == HTCLIENT => {
                SetCursor(shared.cursor.load(Relaxed) as HCURSOR);
                return Some(1);
            }
            WM_SETFOCUS => has_keyboard(hwnd, shared, true),
            WM_KILLFOCUS => {
                give_up(hwnd, shared);
                has_keyboard(hwnd, shared, false);
            }
            WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => {
                let _ = LOOP.try_with(|state| state.hold(hwnd, false));
                return None;
            }
            WM_EXITSIZEMOVE | WM_EXITMENULOOP => {
                let _ = LOOP.try_with(|state| state.unhold(hwnd, false));
                return None;
            }
            // Alt or F10 alone would hand the keyboard to a menu bar this window does not have.
            WM_SYSCOMMAND if wparam & 0xFFF0 == SC_KEYMENU as usize && lparam == 0 => {}
            WM_INPUTLANGCHANGE => {
                let _ = LOOP.try_with(|state| state.queue.borrow_mut().push_back(Waiting::Layout));
                return None;
            }
            WM_MOUSEMOVE => {
                if from_contact() {
                    return Some(0);
                }
                let down = shared.buttons.load(Relaxed) != 0;
                let (x, y) = shared.measure(hwnd, None, point(hwnd, lparam), down);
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
                let (button, bit) = mouse_button(message, wparam);
                let pressed = matches!(
                    message,
                    WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
                );
                // The mouse stays with the window from the first button down to the last one up, so a drag
                // that leaves the window is still heard.
                if pressed {
                    carry::settle();
                    if shared.buttons.fetch_or(bit, Relaxed) == 0 {
                        SetCapture(hwnd);
                    }
                } else if shared.buttons.fetch_and(!bit, Relaxed) == bit {
                    ReleaseCapture();
                }
                let down = shared.buttons.load(Relaxed) != 0;
                let (x, y) = shared.measure(hwnd, None, point(hwnd, lparam), down);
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
                    shared.measure(hwnd, None, POINT::default(), false);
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
                // A mouse or a touchpad comes as mouse messages; the system makes them when this is left to it.
                let kind = pointer_kind(id).filter(|kind| matches!(*kind, PT_TOUCH | PT_PEN))?;
                pane::hears(id, message);
                let mut info: POINTER_INFO = zeroed();
                if GetPointerInfo(id, &mut info) == 0 {
                    return None;
                }
                if carry::contact(id, message, info.ptPixelLocation) {
                    return Some(0);
                }
                if message == WM_POINTERDOWN {
                    carry::settle();
                }
                let pen = (kind == PT_PEN).then(|| {
                    let mut pen: POINTER_PEN_INFO = zeroed();
                    if GetPointerPenInfo(id, &mut pen) == 0 {
                        Nib::Tip
                    } else if pen.penFlags & (PEN_FLAG_ERASER | PEN_FLAG_INVERTED) != 0 {
                        Nib::Eraser
                    } else if pen.penFlags & PEN_FLAG_BARREL != 0 {
                        Nib::Barrel
                    } else {
                        Nib::Tip
                    }
                });
                let touching = info.pointerFlags & POINTER_FLAG_INCONTACT != 0;
                let down = touching && matches!(message, WM_POINTERDOWN | WM_POINTERUPDATE);
                let (x, y) = shared.measure(hwnd, Some(id), info.ptPixelLocation, down);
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
                    x,
                    y,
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
            WM_IME_STARTCOMPOSITION => {
                shared.composes.store(true, Relaxed);
                shared.given_up.store(false, Relaxed);
            }
            WM_IME_CHAR => {}
            WM_IME_COMPOSITION if shared.given_up.load(Relaxed) => {}
            WM_IME_COMPOSITION => {
                for said in text::composed(hwnd, lparam) {
                    push(Message::Composing(said));
                }
            }
            WM_IME_ENDCOMPOSITION => {
                shared.composes.store(false, Relaxed);
                if !shared.given_up.swap(false, Relaxed) {
                    push(Message::Composing(Composing::Text(String::new())));
                }
            }
            _ => return None,
        }
    }
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn area(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    /// Two screens beside each other: the first has twice as many dots.
    const FINE: RECT = area(-3840, 0, 0, 2160);
    const COARSE: RECT = area(0, 0, 1920, 1080);

    fn most(of: &RECT) -> u32 {
        let on = |screen: RECT| {
            let wide = of.right.min(screen.right) - of.left.max(screen.left);
            let high = of.bottom.min(screen.bottom) - of.top.max(screen.top);
            i64::from(wide.max(0)) * i64::from(high.max(0))
        };
        if on(FINE) >= on(COARSE) { 192 } else { 96 }
    }

    /// Lets go of a window 900 x 600 units, held at 100, 20, with the pointer at `x`.
    fn put(x: i32) -> (RECT, u32) {
        let at = POINT { x, y: 300 };
        let (home, dots) = if x < 0 { (FINE, 192) } else { (COARSE, 96) };
        let unit = dots as i32 / 96;
        let (left, top) = (x - 100 * unit, 300 - 20 * unit);
        let outer = area(left, top, left + 900 * unit, top + 600 * unit);
        let stays = set_down(outer, dots, at, home, most);
        (stays, most(&stays))
    }

    #[test]
    fn another_thread_with_a_window_is_found_and_waited_for() {
        let (made, there) = std::sync::mpsc::channel();
        let (end, ends) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            let class = windows_sys::w!("Static");
            let none = null_mut();
            // SAFETY: a window of a class of the system's own, which is never shown and ends on the thread that made it.
            let window = unsafe {
                CreateWindowExW(0, class, null(), 0, 0, 0, 1, 1, none, none, none, null())
            };
            made.send(!window.is_null()).unwrap();
            let () = ends.recv().unwrap();
            // SAFETY: as above.
            unsafe { DestroyWindow(window) };
        });
        assert_eq!(there.recv(), Ok(true));
        assert!(Neighbour::of("Statuary").is_empty());
        let found = Neighbour::of("Stat");
        assert_eq!(found.len(), 1);
        assert!(!found[0].over(Duration::from_millis(20)));
        end.send(()).unwrap();
        assert!(found[0].over(Duration::from_secs(5)));
        thread.join().unwrap();
        assert!(Neighbour::of("Stat").is_empty());
    }

    #[test]
    fn a_window_that_is_let_go_has_the_size_that_goes_with_the_screen_it_is_on() {
        for x in -3000..1900 {
            let (stays, dots) = put(x);
            let unit = dots as i32 / 96;
            let size = (stays.right - stays.left, stays.bottom - stays.top);
            assert_eq!(size, (900 * unit, 600 * unit), "{x}: at {}", stays.left);
        }
    }

    #[test]
    fn it_stays_under_the_pointer_wherever_that_can_be() {
        for (x, left, dots) in [
            // All of it is on the screen of the pointer, or most of it.
            (-3000, -3200, 192),
            (-1000, -1200, 192),
            (500, 400, 96),
            // Most of it is on the other one, also with the size it has there.
            (-50, -150, 96),
            (-300, -400, 96),
            // Most of it would be on this one again with that size: it is moved until it is so with the size it has.
            (-500, -901, 192),
        ] {
            let (stays, on) = put(x);
            assert_eq!((stays.left, on), (left, dots), "{x}");
        }
    }
}
