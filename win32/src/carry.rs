//! Something that a pointer carries over the windows of a loop (D-0051), and to other programs (D-0055).
//!
//! The loop follows the pointer itself, from the window it is down in to the end, whichever window or program it is over.
//! What is seen under it is a window that it goes through, and that window has the mouse as well: so the one it went down
//! in may close. Only over a window of another program, and only if there is something to give, is anybody else told
//! (`gives.rs`). What comes of that ends it here, or does not come in time.

use crate::{
    Canvas, Shape, Window, corner, cursor, dots_at, drain,
    gives::{Gives, Messenger},
    known, mouse_button, own_window, point, process, push_carried, veil,
};
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    sync::{Arc, atomic::Ordering::Relaxed},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
    Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION},
    System::SystemServices::{MK_LBUTTON, MK_MBUTTON, MK_RBUTTON, MK_XBUTTON1, MK_XBUTTON2},
    UI::{
        Input::{
            KeyboardAndMouse::{
                GetAsyncKeyState, GetCapture, RegisterHotKey, SetCapture, UnregisterHotKey,
                VK_ESCAPE, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
            },
            Pointer::{GetPointerInfo, POINTER_INFO},
        },
        WindowsAndMessaging::*,
    },
};

/// The class of the window under the pointer.
pub(crate) const PICTURE: *const u16 = windows_sys::w!("XenPicture");
/// A message of this crate's own to that window: it lost the mouse, and is to ask for it again.
const AGAIN: u32 = WM_APP + 1;
/// What it registers the key by that cancels.
const ESCAPE: i32 = 1;
/// A message of this crate's own to the loop's window: whether a program takes what was let go over it.
pub(crate) const ANSWER: u32 = WM_APP + 4;
/// The timer of the loop's window that ends the wait for that, and how long it is, in milliseconds. A program that says
/// nothing for so long has not taken it.
pub(crate) const LATE: usize = 0x58454F;
const ANSWERS: u32 = 500;

/// The pointer that carries: one that is down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    /// The mouse, by the first of its buttons that is down.
    Mouse,
    /// A contact, by the system's number for it.
    Contact(u32),
    /// The pen.
    Pen,
}

/// How something is carried.
#[derive(Clone, Debug)]
pub struct Carry {
    /// The pointer that carries it.
    pub hand: Hand,
    /// The point of the picture that is under the pointer, in logical units.
    pub grip: (i32, i32),
    /// The shape of the pointer meanwhile, if it is the mouse.
    pub shape: Shape,
    /// What other programs are given. With nothing they are told of nothing.
    pub gives: Option<Gives>,
}

/// Where the pointer is with what it carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    /// The place on the desktop, in physical pixels.
    pub at: (i32, i32),
    /// The window of the loop whose client area it is over, by what its owner calls it, and the place there in pixels.
    pub over: Option<(u32, (i32, i32))>,
}

/// What happens to what is carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carried {
    /// The pointer is there now.
    Over(Spot),
    /// Its picture is on a screen of so many dots to the inch from now on.
    Dots(u32),
    /// It was let go there, over a window of the loop or where nobody takes it, and that is the end.
    Dropped(Spot),
    /// It was let go over another program, which takes it, and that is the end.
    Given,
    /// Nobody let go: a person pressed Escape, the system took the pointer, or it did not begin. That is the end.
    Cancelled,
}

/// What is down for as long as it is carried.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Holds {
    /// A button of the mouse, as its window counts them.
    Button(u32),
    Contact(u32),
}

struct Drag {
    /// The window of the picture.
    hwnd: isize,
    holds: Holds,
    /// The window the pointer went down in, and whether its owner has let go of it since.
    pressed: isize,
    kept: bool,
    /// The point under the pointer, in logical units, and dots to the inch where the picture is.
    grip: (i32, i32),
    dots: u32,
    at: POINT,
    said: Option<Spot>,
    canvas: Option<Canvas>,
    gives: Option<Arc<Gives>>,
    /// Who tells another program of it, and which one that is.
    messenger: Option<(Messenger, u32)>,
    /// It ended for the handler. What is down is still heard to its end here: a window would be told that something came
    /// up which never went down in it.
    over: bool,
}

struct State {
    drag: Option<Drag>,
    /// What was let go over another program, which has yet to say whether it takes it, and where that was.
    offered: Option<(Messenger, POINT)>,
    /// What another program took, and may still read.
    given: Option<Messenger>,
    messengers: u32,
}

thread_local! {
    static STATE: RefCell<State> = const {
        RefCell::new(State { drag: None, offered: None, given: None, messengers: 0 })
    };
}

/// Whether something is carried here, or waits for another program's answer.
pub(crate) fn carries() -> bool {
    STATE.with(|state| {
        let state = state.borrow();
        state.drag.is_some() || state.offered.is_some()
    })
}

/// Where the pointer is on the desktop, in physical pixels, if it carries something.
pub fn carried_at() -> Option<(i32, i32)> {
    going(|drag| (drag.at.x, drag.at.y))
}

/// Does something with what is carried, if it has not ended.
fn going<R>(act: impl FnOnce(&mut Drag) -> R) -> Option<R> {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let drag = state.drag.as_mut().filter(|drag| !drag.over);
        drag.map(act)
    })
}

impl State {
    /// Tells the program there that the pointer is at `at`, or whoever was told last that it is gone.
    ///
    /// Each has a messenger of its own. A program may keep what it was offered and ask again at any time, and the system
    /// does not say who asks: of one that was passed the messenger is gone by then, and nothing is given.
    fn tell(&mut self, at: POINT, program: Option<u32>) {
        let Some(drag) = &mut self.drag else { return };
        match (&drag.messenger, program) {
            (Some((messenger, whose)), Some(program)) if *whose == program => messenger.follow(at),
            _ => {
                drag.messenger = None;
                if let Some((program, gives)) = program.zip(drag.gives.as_ref()) {
                    self.messengers = self.messengers.wrapping_add(1);
                    let (ear, number) = (own_window() as isize, self.messengers);
                    let messenger = Messenger::start(gives.clone(), at, ear, number);
                    drag.messenger = messenger.map(|messenger| (messenger, program));
                }
            }
        }
    }
}

/// Has the pointer that is down in this window carry something from now on. How it ends is told in any case.
pub(crate) fn begin(window: &Window, held: Carry) {
    // The end of what was carried before was told, and what was down then may have come up unheard.
    put_away();
    if start(window, held).is_none() {
        push_carried(Carried::Cancelled);
    }
}

fn start(window: &Window, held: Carry) -> Option<()> {
    // SAFETY: questions about the pointer, which fill the structures given, and calls about a window made here, of a class
    // that is registered.
    unsafe {
        let mut at = POINT::default();
        let holds = match (held.hand, window.shared.contact(held.hand)) {
            (Hand::Mouse, _) => {
                GetCursorPos(&mut at);
                let buttons = window.shared.buttons.load(Relaxed);
                (buttons != 0).then_some(Holds::Button(buttons & buttons.wrapping_neg()))?
            }
            (_, id) => {
                let id = id?;
                let mut info: POINTER_INFO = std::mem::zeroed();
                (GetPointerInfo(id, &mut info) != 0).then_some(())?;
                at = info.ptPixelLocation;
                Holds::Contact(id)
            }
        };
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            PICTURE,
            null(),
            WS_POPUP,
            at.x,
            at.y,
            1,
            1,
            null_mut(),
            null_mut(),
            process(),
            null(),
        );
        (!hwnd.is_null()).then_some(())?;
        let dots = window.dpi();
        let drag = Drag {
            hwnd: hwnd as isize,
            holds,
            pressed: window.hwnd,
            kept: false,
            grip: held.grip,
            dots,
            at,
            said: None,
            canvas: None,
            gives: held.gives.map(Arc::new),
            messenger: None,
            over: false,
        };
        STATE.with(|state| state.borrow_mut().drag = Some(drag));
        // It is not seen before it has a picture.
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        match holds {
            Holds::Button(_) => {
                SetCapture(hwnd);
                if GetCapture() != hwnd {
                    put_away();
                    return None;
                }
                SetCursor(cursor(held.shape) as HCURSOR);
            }
            Holds::Contact(id) => window.lose_contact(id),
        }
        // Whichever program has the keyboard.
        RegisterHotKey(hwnd, ESCAPE, 0, VK_ESCAPE.into());
        follow(at);
    }
    Some(())
}

/// Has the window show this picture, with its corner there.
fn show(canvas: &Canvas, hwnd: HWND, corner: POINT) {
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let (width, height) = canvas.size();
    let size = SIZE {
        cx: width as i32,
        cy: height as i32,
    };
    let from = POINT::default();
    // SAFETY: a request about a window by its number. The system keeps a copy of the picture, and the structures live
    // through the call.
    unsafe {
        UpdateLayeredWindow(
            hwnd,
            null_mut(),
            &corner,
            &size,
            canvas.dc(),
            &from,
            0,
            &blend,
            ULW_ALPHA,
        );
    }
}

/// Shows this picture under the pointer from now on, if something is carried: `size` physical pixels, premultiplied
/// `0xAARRGGBB`.
pub fn paint_carried(size: (u32, u32), pixels: &[u32]) {
    let stands = going(|drag| (drag.hwnd, drag.corner(), drag.canvas.take()));
    let Some((hwnd, corner, kept)) = stands else {
        return;
    };
    let kept = kept.filter(|canvas| canvas.size() == size);
    if let Some(mut canvas) = kept.or_else(|| Canvas::new(size)) {
        for (to, from) in canvas.pixels().iter_mut().zip(pixels) {
            *to = *from;
        }
        show(&canvas, hwnd as HWND, corner);
        going(|drag| drag.canvas = Some(canvas));
    }
}

/// Shows the picture of what is carried, or keeps it from sight: a window may stand in its place.
pub fn show_carried(shown: bool) {
    if let Some(hwnd) = going(|drag| drag.hwnd) {
        veil(hwnd as HWND, !shown);
    }
}

impl Drag {
    /// Where the corner of the picture is on the desktop.
    fn corner(&self) -> POINT {
        let pixels = |units: i32| (units as f32 * self.dots as f32 / 96.).round() as i32;
        POINT {
            x: self.at.x - pixels(self.grip.0),
            y: self.at.y - pixels(self.grip.1),
        }
    }
}

/// What is under a place on the desktop, and the number of the program that is there, if it is no window of the loop.
fn under(at: POINT) -> (Spot, Option<u32>) {
    // SAFETY: questions about the desktop and about a window by its number, which fill the places given.
    let (hwnd, area, program) = unsafe {
        let hwnd = WindowFromPoint(at);
        let (mut area, mut program) = (RECT::default(), 0);
        GetClientRect(hwnd, &mut area);
        GetWindowThreadProcessId(hwnd, &mut program);
        (hwnd, area, program)
    };
    let key = known(hwnd);
    let corner = corner(hwnd);
    let (x, y) = (at.x - corner.x, at.y - corner.y);
    // Over a frame of the system's it is in the window, and over nothing of it.
    let inside = (0..area.right).contains(&x) && (0..area.bottom).contains(&y);
    let spot = Spot {
        at: (at.x, at.y),
        over: key.filter(|_| inside).map(|key| (key, (x, y))),
    };
    (spot, key.is_none().then_some(program))
}

/// The pointer is there now, or something else is there. The picture has the scale of the screen the pointer is on: what
/// screen most of the picture is on follows from that, and would change it to and fro.
fn follow(at: POINT) {
    let dots = dots_at(at);
    if going(|drag| std::mem::replace(&mut drag.dots, dots) != dots) == Some(true) {
        push_carried(Carried::Dots(dots));
    }
    let (spot, program) = under(at);
    let news = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let drag = state.drag.as_mut().filter(|drag| !drag.over)?;
        drag.at = at;
        let news = drag.said.replace(spot) != Some(spot);
        let stands = (drag.hwnd, drag.corner());
        state.tell(at, program);
        Some((stands, news))
    });
    let Some(((hwnd, corner), news)) = news else {
        return;
    };
    // SAFETY: a request about a window by its number. Others may have come to the front since.
    unsafe {
        SetWindowPos(
            hwnd as HWND,
            HWND_TOPMOST,
            corner.x,
            corner.y,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        )
    };
    if news {
        push_carried(Carried::Over(spot));
    }
}

/// What is down came up there.
fn let_go(at: POINT) {
    let (spot, program) = under(at);
    let drag = STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.drag.as_ref().is_some_and(|drag| !drag.over) {
            state.tell(at, program);
        }
        state.drag.take()
    });
    let Some(mut drag) = drag else { return };
    let (over, messenger) = (drag.over, drag.messenger.take());
    drag.close();
    match messenger {
        _ if over => {}
        Some((messenger, _)) => {
            messenger.let_go(at);
            STATE.with(|state| state.borrow_mut().offered = Some((messenger, at)));
            // SAFETY: sets a timer on a window of this thread.
            unsafe { SetTimer(own_window(), LATE, ANSWERS, None) };
        }
        None => push_carried(Carried::Dropped(spot)),
    }
}

/// Another program said whether it takes what was let go over it. What it says of what is no longer waited for means
/// nothing.
pub(crate) fn answered(number: u32) {
    let waits = |(messenger, _): &(Messenger, POINT)| messenger.number == number;
    if STATE.with(|state| state.borrow().offered.as_ref().is_some_and(waits)) {
        settle();
    }
}

/// Ends the wait for another program's answer, if there is one: it has taken it by now, or it does not.
pub(crate) fn settle() {
    let Some((messenger, at)) = STATE.with(|state| state.borrow_mut().offered.take()) else {
        return;
    };
    // SAFETY: clears a timer on a window of this thread.
    unsafe { KillTimer(own_window(), LATE) };
    push_carried(if messenger.withdraw() {
        // Whoever took the one before has had its time.
        STATE.with(|state| state.borrow_mut().given = Some(messenger));
        Carried::Given
    } else {
        Carried::Dropped(Spot {
            at: (at.x, at.y),
            over: None,
        })
    });
}

/// Nobody lets go. What is down stays with it until it comes up.
fn cancel() {
    let ended = going(|drag| {
        drag.over = true;
        drag.messenger = None;
        drag.hwnd as HWND
    });
    if let Some(hwnd) = ended {
        veil(hwnd, true);
        // SAFETY: gives back a key by the number it was registered with.
        unsafe { UnregisterHotKey(hwnd, ESCAPE) };
        push_carried(Carried::Cancelled);
    }
}

/// The system has taken what was down, or it came up unheard.
fn lose() {
    cancel();
    put_away();
}

impl Drag {
    /// Gives the pointer back, and takes away what there was for it. The state no longer has it here.
    fn close(&self) {
        // SAFETY: requests about windows of this thread by their numbers. The first gives up the mouse as it goes.
        unsafe {
            UnregisterHotKey(self.hwnd as HWND, ESCAPE);
            DestroyWindow(self.hwnd as HWND);
            if self.kept {
                DestroyWindow(self.pressed as HWND);
            }
        }
    }
}

fn put_away() {
    if let Some(drag) = STATE.with(|state| state.borrow_mut().drag.take()) {
        drag.close();
    }
}

/// The loop ends: nothing is carried any more, and nobody is given anything.
pub(crate) fn clear() {
    put_away();
    let (offered, given) = STATE.with(|state| {
        let mut state = state.borrow_mut();
        (state.offered.take(), state.given.take())
    });
    drop((offered, given));
}

/// Whether a window that its owner let go of has to stay for as long as something is carried: the one the pointer went
/// down in. Once that is destroyed the system says no more of the mouse over other programs, not even that a button came
/// up. It is taken from sight, and from the window it belongs to.
pub(crate) fn keep(hwnd: HWND) -> bool {
    let kept = STATE.try_with(|state| {
        let mut state = state.borrow_mut();
        let drag = state.drag.as_mut();
        let drag = drag.filter(|drag| drag.pressed == hwnd as isize);
        drag.map(|drag| drag.kept = true).is_some()
    });
    let kept = kept.unwrap_or(false);
    if kept {
        // SAFETY: requests about a window of this thread by its number.
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
            SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, 0);
        }
    }
    kept
}

/// Hears a contact or a pen, which the system goes on reporting to the window it went down in. Returns whether it is the
/// one that carries.
pub(crate) fn contact(id: u32, message: u32, at: POINT) -> bool {
    let carries = STATE.with(|state| {
        let state = state.borrow();
        let holds = state.drag.as_ref().map(|drag| drag.holds);
        holds == Some(Holds::Contact(id))
    });
    if carries {
        match message {
            WM_POINTERUPDATE => follow(at),
            WM_POINTERUP => let_go(at),
            _ => lose(),
        }
    }
    carries
}

/// Whether a message of the mouse says that this button is down.
fn is_down(button: u32, wparam: WPARAM) -> bool {
    let flag = match button {
        1 => MK_LBUTTON,
        2 => MK_RBUTTON,
        4 => MK_MBUTTON,
        16 => MK_XBUTTON1,
        _ => MK_XBUTTON2,
    };
    wparam as u32 & flag != 0
}

/// Whether any button of the mouse is down now.
pub(crate) fn any_held() -> bool {
    [1, 2, 4, 16, 32].into_iter().any(is_held)
}

/// Whether this button of the mouse is down now, whichever program has the mouse.
fn is_held(button: u32) -> bool {
    // SAFETY: questions about the mouse.
    unsafe {
        // The system is asked about the buttons as they lie on the mouse, and tells of them as the person has them.
        let (left, right) = match GetSystemMetrics(SM_SWAPBUTTON) {
            0 => (VK_LBUTTON, VK_RBUTTON),
            _ => (VK_RBUTTON, VK_LBUTTON),
        };
        let key = match button {
            1 => left,
            2 => right,
            4 => VK_MBUTTON,
            16 => VK_XBUTTON1,
            _ => VK_XBUTTON2,
        };
        GetAsyncKeyState(key.into()) < 0
    }
}

/// The procedure of the window under the pointer.
///
/// # Safety
/// Called by the system, on the thread that made the window, with what the message says its arguments are.
pub(crate) unsafe extern "system" fn picture(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let holds = || {
        STATE.with(|state| {
            let state = state.borrow();
            let drag = state.drag.as_ref();
            drag.filter(|drag| drag.hwnd == hwnd as isize)
                .map(|drag| drag.holds)
        })
    };
    match message {
        WM_MOUSEMOVE => {
            if let Some(Holds::Button(button)) = holds() {
                if is_down(button, wparam) {
                    follow(point(hwnd, lparam));
                } else {
                    lose();
                }
            }
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP => {
            let (_, button) = mouse_button(message, wparam);
            if holds() == Some(Holds::Button(button)) {
                let_go(point(hwnd, lparam));
            }
        }
        // The system takes the mouse away when another program comes to the front, as with Alt+Tab, and gives it back to
        // whoever asks once more. That is not to be done from here.
        // SAFETY: posts to a window of this thread.
        WM_CAPTURECHANGED if lparam == 0 => unsafe {
            PostMessageW(hwnd, AGAIN, 0, 0);
        },
        WM_CAPTURECHANGED => {
            if holds().is_some() && lparam != hwnd as isize {
                lose();
            }
        }
        AGAIN => {
            if let Some(Holds::Button(button)) = holds() {
                if is_held(button) {
                    // SAFETY: a request about a window of this thread.
                    unsafe { SetCapture(hwnd) };
                } else {
                    // It came up while another program had the mouse. Nobody would say so any more.
                    lose();
                }
            }
        }
        WM_HOTKEY => cancel(),
        // It has the scale of the screen the pointer is on.
        WM_DPICHANGED => {}
        // Other screens, or others scales of them.
        WM_DISPLAYCHANGE => {
            if let Some((x, y)) = carried_at() {
                follow(POINT { x, y });
            }
        }
        // SAFETY: leaves the answer to the system, with the arguments it gave.
        _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
    drain();
    0
}
