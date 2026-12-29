//! The keyboard layout and the input method, as the system tells of them.

use crate::Composing;
use std::mem::zeroed;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    UI::{
        Input::{
            Ime::{
                CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, CPS_CANCEL, GCS_COMPSTR,
                GCS_RESULTSTR, HIMC, IACE_DEFAULT, ImmAssociateContextEx, ImmGetCompositionStringW,
                ImmGetContext, ImmNotifyIME, ImmReleaseContext, ImmSetCandidateWindow,
                ImmSetCompositionWindow, NI_COMPOSITIONSTR,
            },
            KeyboardAndMouse::{
                GetKeyState, GetKeyboardLayout, ToUnicodeEx, VK_CAPITAL, VK_CONTROL, VK_LCONTROL,
                VK_LMENU, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RMENU, VK_RWIN, VK_SHIFT,
            },
        },
        WindowsAndMessaging::{
            DefWindowProcW, MSG, PM_NOREMOVE, PM_REMOVE, PeekMessageW, WM_CHAR, WM_DEADCHAR,
            WM_KEYFIRST, WM_KEYLAST, WM_SYSCHAR, WM_SYSDEADCHAR,
        },
    },
};

/// The virtual key of a key the input method took for itself.
pub(crate) const PROCESSED: u16 = 0xE5;
/// The virtual key of text another program sends as if it were typed.
pub(crate) const PACKET: u16 = 0xE7;
/// The flag by which the system is let to show its own window for a composition.
pub(crate) const SHOW_COMPOSITION: LPARAM = 0x8000_0000;
/// Asks for what a key prints without the question changing what the next key types.
const ONLY_ASK: u32 = 4;

/// What a key prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Printed {
    /// Nothing: the key has no character on this layout.
    Nothing,
    /// These characters.
    Text(String),
    /// Nothing yet: the key begins a sequence that composes one character, with this accent when the layout
    /// names it.
    Dead(Option<char>),
}

/// The keys that change what the others mean.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(missing_docs)]
pub struct Held {
    pub shift: bool,
    pub left_control: bool,
    pub right_control: bool,
    pub left_alt: bool,
    pub right_alt: bool,
    /// Either of the keys with the system's sign.
    pub meta: bool,
    /// Whether Caps Lock is on.
    pub caps: bool,
}

/// Which of those keys are held, as of the message this thread is handling.
pub fn held() -> Held {
    // SAFETY: questions about this thread's keyboard.
    let key = |vkey: u16| unsafe { GetKeyState(vkey.into()) };
    Held {
        shift: key(VK_SHIFT) < 0,
        left_control: key(VK_LCONTROL) < 0,
        right_control: key(VK_RCONTROL) < 0,
        left_alt: key(VK_LMENU) < 0,
        right_alt: key(VK_RMENU) < 0,
        meta: key(VK_LWIN) < 0 || key(VK_RWIN) < 0,
        caps: key(VK_CAPITAL) & 1 != 0,
    }
}

/// What the key prints on this thread's layout with these modifiers held and no others. Asking does not disturb
/// a sequence in progress.
pub fn printed(vkey: u16, scan: u16, shift: bool, caps: bool, altgr: bool) -> Printed {
    let mut keys = [0u8; 256];
    if shift {
        keys[usize::from(VK_SHIFT)] = 0x80;
    }
    if caps {
        keys[usize::from(VK_CAPITAL)] = 1;
    }
    if altgr {
        keys[usize::from(VK_CONTROL)] = 0x80;
        keys[usize::from(VK_MENU)] = 0x80;
    }
    let mut units = [0u16; 8];
    // SAFETY: both buffers live through the call and their lengths are the ones given.
    let count = unsafe {
        ToUnicodeEx(
            vkey.into(),
            (scan & 0xFF).into(),
            keys.as_ptr(),
            units.as_mut_ptr(),
            units.len() as i32,
            ONLY_ASK,
            GetKeyboardLayout(0),
        )
    };
    match count {
        0 => Printed::Nothing,
        count if count < 0 => {
            Printed::Dead(char::from_u32(units[0].into()).filter(|accent| !accent.is_control()))
        }
        count => Printed::Text(String::from_utf16_lossy(
            &units[..(count as usize).min(units.len())],
        )),
    }
}

/// Whether this thread's layout prints characters with Control and Alt held together, which is what its right
/// Alt key then stands for.
pub fn has_altgr() -> bool {
    (0x20..=0xFFu16).any(|vkey| matches!(printed(vkey, 0, false, false, true), Printed::Text(_)))
}

/// Takes from the queue the characters the system made of the key being handled, as the units it sent them in,
/// or the accent of a key that began a sequence instead.
///
/// # Safety
/// `hwnd` is a window of this thread.
pub(crate) unsafe fn typed(hwnd: HWND) -> (Vec<u16>, Option<char>) {
    let mut units = Vec::new();
    let mut dead = None;
    // SAFETY: the message structure is plain data the system fills.
    unsafe {
        let mut next: MSG = zeroed();
        while PeekMessageW(&mut next, hwnd, WM_KEYFIRST, WM_KEYLAST, PM_NOREMOVE) != 0 {
            match next.message {
                WM_CHAR | WM_SYSCHAR => units.push(next.wParam as u16),
                WM_DEADCHAR | WM_SYSDEADCHAR => {
                    dead = Some(
                        char::from_u32(next.wParam as u32).unwrap_or(char::REPLACEMENT_CHARACTER),
                    );
                }
                _ => break,
            }
            let kind = next.message;
            if PeekMessageW(&mut next, hwnd, kind, kind, PM_REMOVE) == 0 {
                break;
            }
            // Alt+Space opens the window's menu, and the system does that from this message.
            if kind == WM_SYSCHAR && next.wParam == usize::from(b' ') {
                DefWindowProcW(hwnd, kind, next.wParam, next.lParam);
            }
        }
    }
    (units, dead)
}

/// Lets the input method compose for the window, or keeps it away.
///
/// # Safety
/// `hwnd` is a window.
pub(crate) unsafe fn enable(hwnd: HWND, enabled: bool) {
    // SAFETY: a request about a window; on another thread than the window's it is refused.
    unsafe {
        ImmAssociateContextEx(
            hwnd,
            std::ptr::null_mut(),
            if enabled { IACE_DEFAULT } else { 0 },
        )
    };
}

/// Ends what the input method composes for the window, with nothing of it settled.
///
/// # Safety
/// `hwnd` is a window.
pub(crate) unsafe fn cancel(hwnd: HWND) {
    // SAFETY: the context is the window's own, given back here.
    unsafe {
        let context = ImmGetContext(hwnd);
        if !context.is_null() {
            ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
            ImmReleaseContext(hwnd, context);
        }
    }
}

/// Tells the input method where the caret is.
///
/// # Safety
/// `hwnd` is a window.
pub(crate) unsafe fn place(hwnd: HWND, x: i32, y: i32, width: i32, height: i32) {
    // SAFETY: the context is the window's own, given back below; the structures live through the calls.
    unsafe {
        let context = ImmGetContext(hwnd);
        if context.is_null() {
            return;
        }
        let area = RECT {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        };
        let composition = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT { x, y },
            rcArea: area,
        };
        ImmSetCompositionWindow(context, &composition);
        // The list of candidates stands clear of the line being typed.
        let candidates = CANDIDATEFORM {
            dwIndex: 0,
            dwStyle: CFS_EXCLUDE,
            ptCurrentPos: POINT { x, y },
            rcArea: area,
        };
        ImmSetCandidateWindow(context, &candidates);
        ImmReleaseContext(hwnd, context);
    }
}

/// One string of the composition in progress.
///
/// # Safety
/// `context` is an input context that is not released yet.
unsafe fn string(context: HIMC, which: u32) -> String {
    // SAFETY: the first call asks for the length in bytes, the second fills a buffer of that length.
    unsafe {
        let bytes = ImmGetCompositionStringW(context, which, std::ptr::null_mut(), 0);
        if bytes <= 0 {
            return String::new();
        }
        let mut units = vec![0u16; bytes as usize / 2];
        let written = ImmGetCompositionStringW(
            context,
            which,
            units.as_mut_ptr().cast(),
            (units.len() * 2) as u32,
        );
        units.truncate((written.max(0) as usize / 2).min(units.len()));
        String::from_utf16_lossy(&units)
    }
}

/// What a composition message says: text settled on first, then what is composed after it.
///
/// # Safety
/// `hwnd` is a window of this thread and `lparam` is that of the message.
pub(crate) unsafe fn composed(hwnd: HWND, lparam: LPARAM) -> Vec<Composing> {
    let mut said = Vec::new();
    // SAFETY: the context is the window's own, given back below.
    unsafe {
        let context = ImmGetContext(hwnd);
        if context.is_null() {
            return said;
        }
        let has = |flag: u32| lparam as u32 & flag != 0;
        if has(GCS_RESULTSTR) {
            said.push(Composing::Settled(string(context, GCS_RESULTSTR)));
        }
        // A message that names nothing says the composition was emptied.
        if has(GCS_COMPSTR) || lparam == 0 {
            said.push(Composing::Text(string(context, GCS_COMPSTR)));
        }
        ImmReleaseContext(hwnd, context);
    }
    said
}
