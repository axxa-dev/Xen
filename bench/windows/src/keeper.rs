//! A program that keeps what is held over its window, and goes on asking for the files in it wherever the pointer went
//! since: what any program could do with what it was offered (D-0055).
//!
//! It says `keeps` once something is held over it. Told `say`, it says how often it asked since and how often it was
//! given the files.

use std::{
    ffi::c_void,
    io::BufRead as _,
    mem::zeroed,
    ptr::{null, null_mut},
    sync::atomic::{
        AtomicPtr, AtomicUsize,
        Ordering::{Relaxed, SeqCst},
    },
};
use windows_sys::{
    Win32::{
        Foundation::{E_NOINTERFACE, HWND, LPARAM, LRESULT, POINTL, S_OK, WPARAM},
        System::{
            Com::{DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL},
            Ole::{CF_HDROP, DROPEFFECT_COPY, OleInitialize, RegisterDragDrop, ReleaseStgMedium},
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PostMessageW,
            RegisterClassW, SetTimer, WM_APP, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOPMOST,
            WS_POPUP, WS_VISIBLE,
        },
    },
    core::{GUID, HRESULT},
    w,
};

/// The word that has a program be this.
pub const KEEPER: &str = "keeper";

/// What it was offered, how often it asked for the files, and how often it got them.
static KEPT: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static ASKED: AtomicUsize = AtomicUsize::new(0);
static GOT: AtomicUsize = AtomicUsize::new(0);

/// The functions of an `IDropTarget`, laid out as COM fixes.
#[repr(C)]
struct Functions {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    hold: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    enter: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
    over: unsafe extern "system" fn(*mut c_void, u32, POINTL, *mut u32) -> HRESULT,
    leave: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    dropped: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
}

static FUNCTIONS: Functions = Functions {
    query,
    hold,
    release: hold,
    enter,
    over,
    leave,
    dropped,
};
/// The object: it has nothing but its functions, and is never freed.
static TARGET: &Functions = &FUNCTIONS;

unsafe extern "system" fn query(
    this: *mut c_void,
    name: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    const UNKNOWN: u128 = 0x00000000_0000_0000_C000_000000000046;
    const DROP_TARGET: u128 = 0x00000122_0000_0000_C000_000000000046;
    // SAFETY: COM passes the object, the name of an interface and a place for the answer.
    unsafe {
        let name = &*name;
        let is = |one: u128| {
            let one = GUID::from_u128(one);
            (one.data1, one.data2, one.data3, one.data4)
                == (name.data1, name.data2, name.data3, name.data4)
        };
        let known = is(UNKNOWN) || is(DROP_TARGET);
        *out = if known { this } else { null_mut() };
        if known { S_OK } else { E_NOINTERFACE }
    }
}

unsafe extern "system" fn hold(_: *mut c_void) -> u32 {
    1
}

unsafe extern "system" fn enter(
    _: *mut c_void,
    data: *mut c_void,
    _: u32,
    _: POINTL,
    effect: *mut u32,
) -> HRESULT {
    /// `IUnknown::AddRef`, the second function of its table.
    type Hold = unsafe extern "system" fn(*mut c_void) -> u32;
    // SAFETY: COM passes an `IDataObject` and a place for the answer. The object is held once more, and never let go of:
    // that is what this program is for.
    unsafe {
        let table = *(data as *const *const Hold);
        (*table.add(1))(data);
        *effect = DROPEFFECT_COPY;
    }
    KEPT.store(data, SeqCst);
    println!("keeps");
    S_OK
}

unsafe extern "system" fn over(_: *mut c_void, _: u32, _: POINTL, effect: *mut u32) -> HRESULT {
    // SAFETY: COM passes a place for the answer.
    unsafe { *effect = DROPEFFECT_COPY };
    S_OK
}

unsafe extern "system" fn leave(_: *mut c_void) -> HRESULT {
    println!("left");
    S_OK
}

unsafe extern "system" fn dropped(
    _: *mut c_void,
    _: *mut c_void,
    _: u32,
    _: POINTL,
    _: *mut u32,
) -> HRESULT {
    println!("dropped");
    S_OK
}

/// Asks for the files in what it was offered.
fn ask() {
    /// `IDataObject::GetData`, the fourth function of its table.
    type GetData =
        unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT;
    let data = KEPT.load(SeqCst);
    if data.is_null() {
        return;
    }
    let files = FORMATETC {
        cfFormat: CF_HDROP,
        ptd: null_mut(),
        dwAspect: DVASPECT_CONTENT,
        lindex: -1,
        tymed: TYMED_HGLOBAL as u32,
    };
    // SAFETY: the object is held for good, on the thread it was given to. It fills the medium where it says so.
    let given = unsafe {
        let table = *(data as *const *const GetData);
        let mut medium: STGMEDIUM = zeroed();
        let given = (*table.add(3))(data, &files, &mut medium) == S_OK;
        if given {
            ReleaseStgMedium(&mut medium);
        }
        given
    };
    ASKED.fetch_add(1, Relaxed);
    GOT.fetch_add(usize::from(given), Relaxed);
}

unsafe extern "system" fn window(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_TIMER => ask(),
        WM_APP => println!("asked {} got {}", ASKED.load(Relaxed), GOT.load(Relaxed)),
        // SAFETY: leaves the answer to the system, with the arguments it gave.
        _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
    0
}

/// Shows its window there until its standard input ends.
pub fn run((x, y, width, height): (i32, i32, i32, i32)) -> i32 {
    // SAFETY: a class, a window, its timer and its drop target, all made on this thread, which answers for them until
    // the process ends. The target lives as long as that.
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(window),
            lpszClassName: w!("XenKeeper"),
            hbrBackground: 6 as _,
            ..zeroed()
        };
        if OleInitialize(null()) < 0 || RegisterClassW(&class) == 0 {
            return 1;
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            class.lpszClassName,
            w!("Keeper"),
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
        let target = (&raw const TARGET).cast_mut().cast();
        if hwnd.is_null() || RegisterDragDrop(hwnd, target) != S_OK {
            return 2;
        }
        SetTimer(hwnd, 1, 20, None);
        let told = hwnd as isize;
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                if line.is_ok_and(|line| line == "say") {
                    PostMessageW(told as HWND, WM_APP, 0, 0);
                }
            }
            std::process::exit(0);
        });
        println!("stands");
        let mut message: MSG = zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
    0
}
