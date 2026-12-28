//! Files held over a window and dropped on it, heard as the drop target OLE calls.
//!
//! OLE holds the target from registration to revocation, and nothing else does. What this loop carries itself comes over
//! it as well while another program is told of it, and is nothing to it: the loop's owner hears of that already.

use crate::{
    Files, Message, Shared, carry,
    com::{Interface, Object, Table, hold, release},
    drain, push,
};
use std::{
    cell::Cell,
    ffi::c_void,
    mem::zeroed,
    os::windows::ffi::OsStringExt as _,
    path::PathBuf,
    sync::{Arc, atomic::Ordering::Relaxed},
};
use windows_sys::{
    Win32::{
        Foundation::{DV_E_TYMED, HGLOBAL, HWND, POINT, POINTL, S_OK},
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

/// The functions of `IDropTarget`.
#[repr(C)]
pub(crate) struct Functions {
    enter: unsafe extern "system" fn(*mut Target, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
    over: unsafe extern "system" fn(*mut Target, u32, POINTL, *mut u32) -> HRESULT,
    leave: unsafe extern "system" fn(*mut Target) -> HRESULT,
    dropped: unsafe extern "system" fn(*mut Target, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
}

type Target = Object<Over>;

/// What the target of a window keeps.
pub(crate) struct Over {
    hwnd: HWND,
    /// What the window's procedure reads and its owner writes: also whether it would take what is held where it last
    /// was.
    shared: Arc<Shared>,
    /// Whether what is held is files.
    files: Cell<bool>,
}

impl Interface for Over {
    const NAME: GUID = GUID::from_u128(0x00000122_0000_0000_C000_000000000046);
    type Functions = Functions;
    const TABLE: &'static Table<Self> = &Table::new(Functions {
        enter,
        over,
        leave,
        dropped,
    });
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
        let target = Target::new(Over {
            hwnd,
            shared,
            files: Cell::new(false),
        });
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

/// Hands over a report of the target's window, unless the handler is running.
///
/// # Safety
/// `this` is the object, which its caller holds: the handler may close the window meanwhile, and OLE then lets go of
/// the object.
unsafe fn say(this: *mut Target, files: Files) {
    // SAFETY: as the caller says.
    unsafe { push((*this).is.hwnd, &(*this).is.shared, Message::Files(files)) };
    drain();
}

/// Whether the target's window would take what is held where it last was.
///
/// # Safety
/// `this` is the object.
unsafe fn accepted(this: *mut Target) -> bool {
    // SAFETY: as the caller says.
    let shared = unsafe { &(*this).is.shared };
    shared.accepts.load(Relaxed)
}

pub(crate) const FILES: FORMATETC = FORMATETC {
    cfFormat: CF_HDROP,
    ptd: std::ptr::null_mut(),
    dwAspect: DVASPECT_CONTENT,
    lindex: -1,
    tymed: TYMED_HGLOBAL as u32,
};

/// Whether a data object holds files. It may keep their names to itself until they are dropped.
///
/// # Safety
/// `data` is an `IDataObject`.
unsafe fn names_files(data: *mut c_void) -> bool {
    /// `IDataObject::QueryGetData`, the sixth function of its table.
    type Has = unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT;
    // SAFETY: the object's first field points to its table of functions, laid out as COM fixes.
    unsafe {
        !data.is_null() && {
            let table = *(data as *const *const Has);
            (*table.add(5))(data, &FILES) == S_OK
        }
    }
}

/// What a data object gives in global memory, which whoever asks has to free, or why it does not.
///
/// # Safety
/// `data` is an `IDataObject`.
pub(crate) unsafe fn get(data: *mut c_void, format: &FORMATETC) -> Result<STGMEDIUM, HRESULT> {
    /// `IDataObject::GetData`, the fourth function of its table.
    type GetData =
        unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT;
    // SAFETY: the object's first field points to its table of functions, laid out as COM fixes. It fills the medium
    // where it says so, and what is in it has to be memory to be read as such.
    unsafe {
        let table = *(data as *const *const GetData);
        let mut medium: STGMEDIUM = zeroed();
        let result = (*table.add(3))(data, format, &mut medium);
        if result != S_OK {
            return Err(result);
        }
        if medium.tymed != TYMED_HGLOBAL as u32 || medium.u.hGlobal.is_null() {
            ReleaseStgMedium(&mut medium);
            return Err(DV_E_TYMED);
        }
        Ok(medium)
    }
}

/// The files that are named in what [`get`] gave for [`FILES`], which is freed.
pub(crate) fn names(mut medium: STGMEDIUM) -> Vec<PathBuf> {
    // SAFETY: the memory holds a list of files, and is freed once.
    unsafe {
        let paths = named(medium.u.hGlobal);
        ReleaseStgMedium(&mut medium);
        paths
    }
}

/// The files that are named in a list of the system's, which stays whose it is.
///
/// # Safety
/// `memory` holds such a list, or is null.
pub(crate) unsafe fn named(memory: HGLOBAL) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if memory.is_null() {
        return paths;
    }
    // SAFETY: the list is only asked, with places that are as long as is said.
    unsafe {
        let list = memory as HDROP;
        let count = DragQueryFileW(list, u32::MAX, std::ptr::null_mut(), 0);
        for index in 0..count {
            let length = DragQueryFileW(list, index, std::ptr::null_mut(), 0) as usize;
            let mut units = vec![0u16; length + 1];
            let written = DragQueryFileW(list, index, units.as_mut_ptr(), units.len() as u32);
            units.truncate((written as usize).min(length));
            paths.push(PathBuf::from(std::ffi::OsString::from_wide(&units)));
        }
    }
    paths
}

/// The files a data object names; none when it holds something else.
///
/// # Safety
/// `data` is an `IDataObject`.
unsafe fn listed(data: *mut c_void) -> Vec<PathBuf> {
    if data.is_null() {
        return Vec::new();
    }
    // SAFETY: as the caller says.
    unsafe { get(data, &FILES) }.map_or_else(|_| Vec::new(), names)
}

/// Where on the client area a place on the desktop is.
///
/// # Safety
/// `this` is the object.
unsafe fn place(this: *mut Target, at: POINTL) -> (i32, i32) {
    let mut at = POINT { x: at.x, y: at.y };
    // SAFETY: a question about the target's window, and a point that lives through the call.
    unsafe { ScreenToClient((*this).is.hwnd, &mut at) };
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
        if (*this).is.files.get() {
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
        (*this).is.files.set(!carry::carries() && names_files(data));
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
        if (*this).is.files.replace(false) {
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
        if (*this).is.files.replace(false) {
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
