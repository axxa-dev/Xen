//! What a graphics driver draws a window in.
//!
//! A driver may present with a flip-model swap chain, as those of Vulkan do. The system then takes the window for one of
//! those: nothing is seen there any more of what GDI paints or OpenGL has copied to it, and once the swap chain is gone
//! its last picture stays ([Microsoft](https://learn.microsoft.com/en-us/windows/win32/api/dxgi/ne-dxgi-dxgi_swap_effect)).
//! Only the end of the window ends that. So a driver is not given the window itself but one inside it, which goes when
//! another has taken its place.

use crate::{GONE, STILL, Shared, Window, carry, handle, pointer_kind, process, redraw};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use std::{
    cell::RefCell,
    io,
    ptr::{null, null_mut},
    sync::{Arc, MutexGuard},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::ValidateRect,
    System::Threading::GetCurrentThreadId,
    UI::WindowsAndMessaging::*,
};

/// The class of the panes.
pub(crate) const PANE: *const u16 = windows_sys::w!("XenPane");
/// The timer of a pane that is to go, and its milliseconds.
const GOES: usize = 1;
const LOOKS: u32 = 50;

thread_local! {
    /// The contacts and the pens that are down in windows of this thread, by the system's numbers for them.
    static DOWN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// Hears what became of a contact or a pen in a window of this thread.
pub(crate) fn hears(id: u32, message: u32) {
    DOWN.with(|down| {
        let mut down = down.borrow_mut();
        match message {
            WM_POINTERDOWN => down.push(id),
            WM_POINTERUP | WM_POINTERCAPTURECHANGED => down.retain(|one| *one != id),
            _ => {}
        }
    });
}

/// Whether anything is down that may have gone down in a pane.
fn held() -> bool {
    // One whose end was not told, because its window went, has a number the system does not know any more.
    let contacts = DOWN.with(|down| {
        let mut down = down.borrow_mut();
        down.retain(|id| pointer_kind(*id).is_some());
        !down.is_empty()
    });
    contacts || carry::any_held()
}

/// All of a window's content, for one graphics driver to draw in. Once it is [shown](Self::show) it lies over what the
/// window [shows itself](Window::show_pixels), and that is seen again, as it is by then, when the pane is dropped. To a
/// person it is not there: whatever the pointer does over it is done to the window.
#[derive(Debug)]
pub struct Pane {
    hwnd: isize,
    /// The thread that made it, the only one that may destroy it.
    thread: u32,
    /// What the window it is in shares with its procedure.
    shared: Arc<Shared>,
}

impl Shared {
    /// The panes in the window, whichever of them is seen.
    fn panes(&self) -> MutexGuard<'_, Vec<isize>> {
        (self.panes.lock()).unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Window {
    /// Makes a pane that is not seen yet, on the thread of the window.
    pub fn pane(&self) -> io::Result<Pane> {
        // The system finds nothing under the pointer that is disabled, and goes on to the window it is in.
        const STYLE: u32 = WS_CHILD | WS_DISABLED | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
        let (width, height) = extent(self.hwnd());
        // SAFETY: the class is registered, the title may be none, and the window it is in exists.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOPARENTNOTIFY,
                PANE,
                null(),
                STYLE,
                0,
                0,
                width,
                height,
                self.hwnd(),
                null_mut(),
                process(),
                null(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        self.shared.panes().push(hwnd as isize);
        Ok(Pane {
            hwnd: hwnd as isize,
            // SAFETY: asks which thread this is.
            thread: unsafe { GetCurrentThreadId() },
            shared: self.shared.clone(),
        })
    }
}

impl Pane {
    /// Has it be seen, over the window and every other pane of it. Until something is drawn in it, what the window shows
    /// itself is seen there.
    pub fn show(&self) {
        const FLAGS: u32 = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOREDRAW | SWP_SHOWWINDOW;
        // SAFETY: a request about a window by its number.
        unsafe { SetWindowPos(self.hwnd as HWND, HWND_TOP, 0, 0, 0, 0, FLAGS) };
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        self.shared.panes().retain(|one| *one != self.hwnd);
        // SAFETY: a window is destroyed by the thread that made it; any other asks that thread to.
        unsafe {
            if GetCurrentThreadId() == self.thread {
                go(self.hwnd as HWND, held());
            } else {
                PostMessageW(self.hwnd as HWND, GONE, 0, 0);
            }
        }
    }
}

impl HasWindowHandle for Pane {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the window exists for as long as `self`, which the handle borrows.
        Ok(unsafe { WindowHandle::borrow_raw(handle(self.hwnd)?) })
    }
}

impl HasDisplayHandle for Pane {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

/// Destroys a pane, or only takes it from sight for as long as a button of the mouse, a finger or a pen is held down. The
/// window it is in hears of that, but for the system it went down in the pane: once that is destroyed, nobody is told any
/// more what it does over other programs, not even that it came up.
///
/// # Safety
/// `hwnd` is a pane made by this thread.
unsafe fn go(hwnd: HWND, held: bool) {
    // SAFETY: requests about a window of this thread, by its number.
    unsafe {
        if held {
            ShowWindow(hwnd, SW_HIDE);
            SetTimer(hwnd, GOES, LOOKS, None);
        } else {
            DestroyWindow(hwnd);
        }
    }
}

/// How large the client area of a window is, in physical pixels.
fn extent(hwnd: HWND) -> (i32, i32) {
    let mut area = RECT::default();
    // SAFETY: fills the rectangle given.
    unsafe { GetClientRect(hwnd, &mut area) };
    (area.right, area.bottom)
}

/// The content of a window has another size: so have its panes, before anybody draws in them.
pub(crate) fn fit(hwnd: HWND, shared: &Shared) {
    let (width, height) = extent(hwnd);
    for pane in &*shared.panes() {
        // The window is asked for a frame because of its size. Its panes need no other.
        let flags = STILL | SWP_NOMOVE | SWP_NOREDRAW;
        // SAFETY: a request about a window by its number.
        unsafe { SetWindowPos(*pane as HWND, null_mut(), 0, 0, width, height, flags) };
    }
}

/// The procedure of a pane. What the system finds lost of it, the window is asked for: a frame of the window is one of the
/// pane.
///
/// # Safety
/// Called by the system, on the thread that made the window, with what the message says its arguments are.
pub(crate) unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: requests about the window the message is for, and the answer left to the system with the arguments it gave.
    unsafe {
        match message {
            WM_PAINT => {
                ValidateRect(hwnd, null());
                redraw(GetParent(hwnd));
                0
            }
            WM_ERASEBKGND => 1,
            GONE | WM_TIMER => {
                go(hwnd, held());
                0
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Canvas, Open, Show};
    use windows_sys::Win32::Graphics::Gdi::{
        GetDC, GetPixel, InvalidateRect, ReleaseDC, UpdateWindow,
    };

    const RED: u32 = 0xFFFF_0000;

    fn window() -> Window {
        let window = Window::open(&Open {
            key: 1,
            title: "Pane",
            framed: false,
            resizable: true,
            owner: None,
        });
        let window = window.unwrap();
        window.resize(320, 200);
        window
    }

    /// What the window has at a place of its own, as the system keeps it: not what lies over it.
    fn painted(window: &Window) -> u32 {
        // SAFETY: a question about a window by its number, whose device is given back.
        unsafe {
            let dc = GetDC(window.hwnd());
            let found = GetPixel(dc, 160, 100);
            ReleaseDC(window.hwnd(), dc);
            found
        }
    }

    #[test]
    fn a_pane_is_as_large_as_the_content_whether_it_is_seen_or_not() {
        let window = window();
        let (seen, unseen) = (window.pane().unwrap(), window.pane().unwrap());
        seen.show();
        let mut before = (0, 0);
        for (width, height) in [(320, 200), (500, 340), (300, 60)] {
            window.resize(width, height);
            let size = extent(window.hwnd());
            assert_ne!(size, before);
            assert_eq!(
                [&seen, &unseen].map(|pane| extent(pane.hwnd as HWND)),
                [size; 2]
            );
            before = size;
        }
    }

    /// Whether the window is asked for a frame. It is not any more after this.
    fn asked(window: &Window) -> bool {
        // SAFETY: a structure that lives through the call, for a window by its number.
        unsafe {
            let mut message = std::mem::zeroed();
            let found = PeekMessageW(&mut message, window.hwnd(), WM_PAINT, WM_PAINT, PM_REMOVE);
            if found != 0 {
                ValidateRect(window.hwnd(), null());
            }
            found != 0 && message.hwnd == window.hwnd()
        }
    }

    /// Hears all that waits for the thread, which comes to an end: no answer to it asks for more.
    fn rest(window: &Window) {
        for _ in 0..200 {
            // SAFETY: a structure that lives through the calls, for whatever window of this thread.
            unsafe {
                let mut message = std::mem::zeroed();
                if PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) == 0 {
                    return;
                }
                DispatchMessageW(&message);
            }
        }
        panic!("{window:?} and its pane ask each other for frames");
    }

    #[test]
    fn a_window_is_painted_under_a_pane() {
        let window = window();
        window.show(Show::Inactive);
        let pane = window.pane().unwrap();
        pane.show();
        let mut canvas = Canvas::new((320, 200)).unwrap();
        canvas.pixels().fill(RED);
        window.show_pixels(&canvas, [[0, 0, 320, 200]]);
        assert_eq!(painted(&window), 0x0000FF, "the system names red last");
    }

    #[test]
    fn a_window_is_asked_for_a_frame_that_it_wants_or_its_pane_has_lost() {
        let window = window();
        window.show(Show::Inactive);
        let pane = window.pane().unwrap();
        pane.show();
        rest(&window);
        window.redraw();
        // The loop looks at what waits and leaves it there.
        // SAFETY: a structure that lives through the call.
        unsafe { PeekMessageW(&mut std::mem::zeroed(), null_mut(), 0, 0, PM_NOREMOVE) };
        assert!(asked(&window));
        rest(&window);
        // SAFETY: requests about a window by its number: what it shows is lost, and it is told so at once.
        unsafe {
            InvalidateRect(pane.hwnd as HWND, null(), 0);
            UpdateWindow(pane.hwnd as HWND);
        }
        assert!(asked(&window));
        rest(&window);
    }

    #[test]
    fn a_pane_is_gone_once_it_is_dropped() {
        let window = window();
        let pane = window.pane().unwrap();
        let hwnd = pane.hwnd as HWND;
        // SAFETY: a question about a window by its number.
        let there = || unsafe { IsWindow(hwnd) } != 0;
        assert!(there());
        drop(pane);
        assert!(!there());
        assert!(window.shared.panes().is_empty());
    }

    #[test]
    fn a_pane_the_mouse_is_held_in_goes_once_it_is_not() {
        let window = window();
        window.show(Show::Inactive);
        let pane = std::mem::ManuallyDrop::new(window.pane().unwrap());
        pane.show();
        let hwnd = pane.hwnd as HWND;
        // SAFETY: questions about a window by its number.
        let (there, seen) = (
            || unsafe { IsWindow(hwnd) } != 0,
            || unsafe { IsWindowVisible(hwnd) } != 0,
        );
        assert!(there() && seen());
        // SAFETY: a pane of this thread.
        unsafe { go(hwnd, true) };
        assert!(there() && !seen());
        // Nobody holds one here.
        std::thread::sleep(std::time::Duration::from_millis(u64::from(LOOKS) * 2));
        rest(&window);
        assert!(!there());
    }
}
