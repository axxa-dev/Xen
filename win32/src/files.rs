//! Files held over a window and dropped on it, heard as the drop target OLE calls.
//!
//! The target is a COM object written out by hand: a table of the seven functions of `IDropTarget` and a count
//! of who holds it. OLE holds it from registration to revocation, and nothing else does.

use crate::{Files, Message, Shared, drain, push};
use std::{
    cell::Cell,
    ffi::c_void,
    mem::zeroed,
    os::windows::ffi::OsStringExt as _,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
};
use windows_sys::{
    Win32::{
        Foundation::{E_NOINTERFACE, HWND, POINT, POINTL, S_OK},
        Graphics::Gdi::ScreenToClient,
        System::{
            Com::{DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL},
            Ole::{
                CF_HDROP, DROPEFFECT_COPY, DROPEFFECT_NONE, OleInitialize, RegisterDragDrop,
                ReleaseStgMedium, RevokeDragDrop,
            },
        },
        UI::Shell::{DragQueryFileW, HDROP},
    },
    core::{GUID, HRESULT},
};

const UNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_C000_000000000046);
const DROP_TARGET: GUID = GUID::from_u128(0x00000122_0000_0000_C000_000000000046);

/// The functions of `IDropTarget`, in the order COM fixes.
#[repr(C)]
struct Table {
    query: unsafe extern "system" fn(*mut Target, *const GUID, *mut *mut c_void) -> HRESULT,
    hold: unsafe extern "system" fn(*mut Target) -> u32,
    release: unsafe extern "system" fn(*mut Target) -> u32,
    enter: unsafe extern "system" fn(*mut Target, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
    over: unsafe extern "system" fn(*mut Target, u32, POINTL, *mut u32) -> HRESULT,
    leave: unsafe extern "system" fn(*mut Target) -> HRESULT,
    dropped: unsafe extern "system" fn(*mut Target, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
}

static TABLE: Table = Table {
    query,
    hold,
    release,
    enter,
    over,
    leave,
    dropped,
};

/// The object: COM reads the table through its first field.
#[repr(C)]
struct Target {
    table: *const Table,
    holders: AtomicU32,
    hwnd: HWND,
    /// What the window's procedure reads and its owner writes: also whether it would take what is held where it last
    /// was.
    shared: Arc<Shared>,
    /// Whether what is held is files.
    files: Cell<bool>,
}

/// Has OLE tell of what is held over the window. Without OLE on this thread the window hears of no files.
///
/// # Safety
/// `hwnd` is a window of this thread.
pub(crate) unsafe fn register(hwnd: HWND, shared: Arc<Shared>) {
    // SAFETY: the object is allocated here and freed by its last holder; OLE takes a hold of its own when it
    // registers it, so the one from the allocation is given up either way.
    unsafe {
        if OleInitialize(std::ptr::null()) < 0 {
            return;
        }
        let target = Box::into_raw(Box::new(Target {
            table: &TABLE,
            holders: AtomicU32::new(1),
            hwnd,
            shared,
            files: Cell::new(false),
        }));
        RegisterDragDrop(hwnd, target.cast());
        release(target);
    }
}

/// Has OLE let go of the window's target.
///
/// # Safety
/// `hwnd` is a window of this thread.
pub(crate) unsafe fn revoke(hwnd: HWND) {
    // SAFETY: a request about a window; one with no target registered is refused.
    unsafe { RevokeDragDrop(hwnd) };
}

unsafe extern "system" fn query(
    this: *mut Target,
    interface: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: COM passes the object, an interface name and a place for the answer.
    unsafe {
        let wanted = &*interface;
        let same = |name: &GUID| {
            (name.data1, name.data2, name.data3, name.data4)
                == (wanted.data1, wanted.data2, wanted.data3, wanted.data4)
        };
        if same(&UNKNOWN) || same(&DROP_TARGET) {
            hold(this);
            *out = this.cast();
            S_OK
        } else {
            *out = std::ptr::null_mut();
            E_NOINTERFACE
        }
    }
}

unsafe extern "system" fn hold(this: *mut Target) -> u32 {
    // SAFETY: COM passes the object, which a holder keeps alive.
    unsafe { (*this).holders.fetch_add(1, Relaxed) + 1 }
}

unsafe extern "system" fn release(this: *mut Target) -> u32 {
    // SAFETY: COM passes the object; its last holder frees what `register` allocated.
    unsafe {
        let left = (*this).holders.fetch_sub(1, Relaxed) - 1;
        if left == 0 {
            drop(Box::from_raw(this));
        }
        left
    }
}

/// Hands over a report of the target's window, unless the handler is running.
///
/// # Safety
/// `this` is the object, which its caller holds: the handler may close the window meanwhile, and OLE then lets go of
/// the object.
unsafe fn say(this: *mut Target, files: Files) {
    // SAFETY: as the caller says.
    unsafe { push((*this).hwnd, &(*this).shared, Message::Files(files)) };
    drain();
}

/// Whether the target's window would take what is held where it last was.
///
/// # Safety
/// `this` is the object.
unsafe fn accepted(this: *mut Target) -> bool {
    // SAFETY: as the caller says.
    let shared = unsafe { &(*this).shared };
    shared.accepts.load(Relaxed)
}

/// The files a data object names; none when it holds something else.
///
/// # Safety
/// `data` is an `IDataObject`.
unsafe fn listed(data: *mut c_void) -> Vec<PathBuf> {
    /// `IDataObject::GetData`, the fourth function of its table.
    type GetData =
        unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT;
    let mut paths = Vec::new();
    if data.is_null() {
        return paths;
    }
    // SAFETY: the object's first field points to its table of functions, laid out as COM fixes; the medium it
    // fills is released below.
    unsafe {
        let table = *(data as *const *const GetData);
        let get = *table.add(3);
        let format = FORMATETC {
            cfFormat: CF_HDROP,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL as u32,
        };
        let mut medium: STGMEDIUM = zeroed();
        if get(data, &format, &mut medium) < 0 {
            return paths;
        }
        let list = medium.u.hGlobal as HDROP;
        let count = DragQueryFileW(list, u32::MAX, std::ptr::null_mut(), 0);
        for index in 0..count {
            let length = DragQueryFileW(list, index, std::ptr::null_mut(), 0) as usize;
            let mut units = vec![0u16; length + 1];
            let written = DragQueryFileW(list, index, units.as_mut_ptr(), units.len() as u32);
            units.truncate((written as usize).min(length));
            paths.push(PathBuf::from(std::ffi::OsString::from_wide(&units)));
        }
        ReleaseStgMedium(&mut medium);
    }
    paths
}

/// Where on the client area a place on the desktop is.
///
/// # Safety
/// `this` is the object.
unsafe fn place(this: *mut Target, at: POINTL) -> (i32, i32) {
    let mut at = POINT { x: at.x, y: at.y };
    // SAFETY: a question about the target's window, and a point that lives through the call.
    unsafe { ScreenToClient((*this).hwnd, &mut at) };
    (at.x, at.y)
}

/// Reports where the files are held and answers with what the window says of that place. The report is handed
/// over before the answer is read, unless the handler is running: then the answer is the one for the place
/// before, and the next report corrects it.
///
/// # Safety
/// `this` is the object and `effect` the place COM gave for the answer.
unsafe fn held(this: *mut Target, at: POINTL, effect: *mut u32) {
    // SAFETY: as the caller says; the object is held for as long as the report is.
    unsafe {
        let mut answer = DROPEFFECT_NONE;
        if (*this).files.get() {
            hold(this);
            let (x, y) = place(this, at);
            say(this, Files::Over { x, y });
            if accepted(this) {
                answer = DROPEFFECT_COPY;
            }
            release(this);
        }
        *effect = answer;
    }
}

unsafe extern "system" fn enter(
    this: *mut Target,
    data: *mut c_void,
    _keys: u32,
    at: POINTL,
    effect: *mut u32,
) -> HRESULT {
    // SAFETY: COM passes the object, the data held and a place for the answer.
    unsafe {
        (*this).files.set(!listed(data).is_empty());
        held(this, at, effect);
    }
    S_OK
}

unsafe extern "system" fn over(
    this: *mut Target,
    _keys: u32,
    at: POINTL,
    effect: *mut u32,
) -> HRESULT {
    // SAFETY: COM passes the object and a place for the answer.
    unsafe { held(this, at, effect) };
    S_OK
}

unsafe extern "system" fn leave(this: *mut Target) -> HRESULT {
    // SAFETY: COM passes the object, held for as long as the report is.
    unsafe {
        if (*this).files.replace(false) {
            hold(this);
            say(this, Files::Left);
            release(this);
        }
    }
    S_OK
}

unsafe extern "system" fn dropped(
    this: *mut Target,
    data: *mut c_void,
    _keys: u32,
    at: POINTL,
    effect: *mut u32,
) -> HRESULT {
    // SAFETY: COM passes the object, the data dropped and a place for the answer; the object is held for as long as
    // the report is.
    unsafe {
        let paths = listed(data);
        let mut answer = DROPEFFECT_NONE;
        if (*this).files.replace(false) {
            hold(this);
            // Files let go where the window would not take them have only left.
            if accepted(this) && !paths.is_empty() {
                answer = DROPEFFECT_COPY;
                let (x, y) = place(this, at);
                say(this, Files::Dropped { paths, x, y });
            } else {
                say(this, Files::Left);
            }
            release(this);
        }
        *effect = answer;
    }
    S_OK
}
