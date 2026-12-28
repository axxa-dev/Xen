//! What is carried is told to other programs, and given to the one it is let go over (D-0055): the source of a drag of
//! OLE's.
//!
//! OLE keeps the thread that drags until the drag is over, and waits for the program under the pointer with every
//! question. A program that hangs would hold up every window of the loop, and what is carried could not end. So the drag
//! has a thread of its own, which takes neither the mouse nor the keyboard: the loop follows the pointer and passes on
//! where it is, as a message of the mouse, which is all OLE goes by. The loop leaves a thread that is held up behind.

use crate::{
    carry::ANSWER,
    com::{Interface, Object, Table, release},
};
use std::{
    cell::Cell,
    ffi::c_void,
    mem::zeroed,
    os::windows::{ffi::OsStrExt as _, io::AsRawHandle as _},
    path::PathBuf,
    ptr::{copy_nonoverlapping, null, null_mut},
    sync::{
        Arc,
        atomic::{
            AtomicBool, AtomicIsize, AtomicU32,
            Ordering::{AcqRel, Acquire, Release},
        },
    },
};
use windows_sys::{
    Win32::{
        Foundation::{
            DATA_S_SAMEFORMATETC, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DV_E_FORMATETC, E_NOTIMPL,
            E_OUTOFMEMORY, GlobalFree, HGLOBAL, HWND, OLE_E_ADVISENOTSUPPORTED, POINT, S_OK,
        },
        System::{
            Com::{
                CoDisconnectObject, DATADIR_GET, DVASPECT_CONTENT, FORMATETC, STGMEDIUM,
                TYMED_HGLOBAL,
            },
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::{
                CF_HDROP, CF_UNICODETEXT, DROPEFFECT_COPY, DROPEFFECT_NONE, DROPEFFECT_SCROLL,
                DoDragDrop, OleInitialize, OleUninitialize,
            },
            SystemServices::MK_LBUTTON,
            Threading::{GetCurrentThreadId, GetThreadId},
        },
        UI::{
            Shell::SHCreateStdEnumFmtEtc,
            WindowsAndMessaging::{
                DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostMessageW,
                PostThreadMessageW, WM_MOUSEFIRST, WM_MOUSELAST, WM_MOUSEMOVE,
            },
        },
    },
    core::{BOOL, GUID, HRESULT},
};

/// What is asked for is not to be had yet.
const E_PENDING: HRESULT = 0x8000_000A_u32 as i32;
/// How many threads there may be. One that is held up by a program that hangs stays until that goes on, and the pointer
/// may pass such a program more than once.
const MOST: u32 = 8;
/// How many there are.
static THREADS: AtomicU32 = AtomicU32::new(0);

/// What other programs are given of what is carried.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gives {
    /// Its forms, the best first. Of two of one kind the first is had.
    pub forms: Vec<Form>,
    /// Whether a program may read it as soon as the pointer is over it, and not only once it is let go there.
    pub early: bool,
}

/// One form of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Form {
    /// Files and folders, by absolute paths.
    Files(Vec<PathBuf>),
    /// A text.
    Text(String),
}

impl Form {
    fn format(&self) -> u16 {
        match self {
            Self::Files(_) => CF_HDROP,
            Self::Text(_) => CF_UNICODETEXT,
        }
    }

    /// What is given, as its format has it.
    fn units(&self) -> Vec<u16> {
        match self {
            Self::Files(files) => units(files),
            // A line ends in two characters there.
            Self::Text(text) => {
                let lines = text.replace("\r\n", "\n").replace('\n', "\r\n");
                lines.encode_utf16().chain([0]).collect()
            }
        }
    }
}

/// A list of files as the system has it.
pub(crate) fn units(files: &[PathBuf]) -> Vec<u16> {
    // Its beginning is a structure: how long that is, a place that says nothing, and that names are wide.
    let mut units = vec![20, 0, 0, 0, 0, 0, 0, 0, 1, 0];
    for file in files {
        units.extend(file.as_os_str().encode_wide().chain([0]));
    }
    units.push(0);
    units
}

/// What is given, in global memory. It is freed by whoever it is handed over to, and else by who asked for it.
pub(crate) fn medium(units: &[u16]) -> Option<STGMEDIUM> {
    let memory = memory(units)?;
    // SAFETY: a medium of zeros has nobody else who would free it.
    let mut medium: STGMEDIUM = unsafe { zeroed() };
    medium.tymed = TYMED_HGLOBAL as u32;
    medium.u.hGlobal = memory;
    Some(medium)
}

/// The same in global memory, for whoever frees that.
pub(crate) fn memory<T: Copy>(units: &[T]) -> Option<HGLOBAL> {
    // SAFETY: the memory is made here with the size of what is written into it while it is locked.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(units));
        if memory.is_null() {
            return None;
        }
        let to = GlobalLock(memory);
        if to.is_null() {
            GlobalFree(memory);
            return None;
        }
        copy_nonoverlapping(units.as_ptr(), to.cast(), units.len());
        GlobalUnlock(memory);
        Some(memory)
    }
}

/// Nobody has it yet.
const GOES: u32 = 0;
/// It was let go over a program that takes it.
const TAKEN: u32 = 1;
/// Nobody is given it any more.
const OVER: u32 = 2;

/// What the loop and the thread share.
struct Told {
    gives: Arc<Gives>,
    state: AtomicU32,
    /// Where the pointer is on the desktop, as a message says it, and what was passed on of that last.
    at: AtomicIsize,
    passed: AtomicIsize,
    /// Whether that is on its way. OLE hears of no place that is not the last while it waits for a program.
    passing: AtomicBool,
    /// Whether it was let go.
    let_go: AtomicBool,
}

impl Told {
    /// Passes on where the pointer is, unless a message is on its way: whoever takes that passes on what is new.
    fn pass(&self, thread: u32) {
        if !self.passing.swap(true, AcqRel) {
            self.post(thread);
        }
    }

    fn post(&self, thread: u32) {
        let at = self.at.load(Acquire);
        self.passed.store(at, Release);
        // SAFETY: posts to a thread by its number; one that is gone, or has no queue yet, hears nothing.
        unsafe { PostThreadMessageW(thread, WM_MOUSEMOVE, MK_LBUTTON as usize, at) };
    }

    fn form(&self, format: &FORMATETC) -> Option<&Form> {
        let fits = format.tymed & TYMED_HGLOBAL as u32 != 0 && format.dwAspect == DVASPECT_CONTENT;
        let mut forms = self.gives.forms.iter().filter(|_| fits);
        forms.find(|form| form.format() == format.cfFormat)
    }
}

/// Tells another program of what is carried, for as long as the pointer is over it. Dropped, it gives nobody anything any
/// more.
pub(crate) struct Messenger {
    told: Arc<Told>,
    thread: u32,
    /// The number its answer comes with.
    pub(crate) number: u32,
}

impl Messenger {
    /// Begins to tell it, with the pointer at this place of the desktop. What comes of it is said to the window `ear`.
    pub(crate) fn start(gives: Arc<Gives>, at: POINT, ear: isize, number: u32) -> Option<Self> {
        let counted = Counted::new()?;
        let told = Arc::new(Told {
            gives,
            state: AtomicU32::new(GOES),
            at: AtomicIsize::new(place(at)),
            passed: AtomicIsize::new(0),
            passing: AtomicBool::new(false),
            let_go: AtomicBool::new(false),
        });
        let its = told.clone();
        let begun = std::thread::Builder::new()
            .name("xen-gives".to_owned())
            .spawn(move || {
                let _counted = counted;
                drag(its, ear, number);
            })
            .ok()?;
        Some(Self {
            told,
            // SAFETY: a question about a thread by a handle that lives through the call.
            thread: unsafe { GetThreadId(begun.as_raw_handle()) },
            number,
        })
    }

    /// The pointer is at this place of the desktop.
    pub(crate) fn follow(&self, at: POINT) {
        self.told.at.store(place(at), Release);
        self.told.pass(self.thread);
    }

    /// It is let go at this place. An [`ANSWER`] says whether the program there takes it.
    pub(crate) fn let_go(&self, at: POINT) {
        self.told.at.store(place(at), Release);
        self.told.let_go.store(true, Release);
        self.told.post(self.thread);
    }

    /// Nobody is given it any more, unless somebody has taken it: returns whether that is so.
    pub(crate) fn withdraw(&self) -> bool {
        let state = &self.told.state;
        let withdrawn = state.compare_exchange(GOES, OVER, AcqRel, Acquire).is_ok();
        self.told.post(self.thread);
        !withdrawn
    }
}

impl Drop for Messenger {
    fn drop(&mut self) {
        self.told.state.store(OVER, Release);
        self.told.post(self.thread);
    }
}

/// One of the threads there are.
struct Counted;

impl Counted {
    fn new() -> Option<Self> {
        let one = Self;
        (THREADS.fetch_add(1, AcqRel) < MOST).then_some(one)
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        THREADS.fetch_sub(1, AcqRel);
    }
}

/// A place on the desktop as a message says it.
fn place(at: POINT) -> isize {
    (at.y as u16 as isize) << 16 | at.x as u16 as isize
}

/// What the thread does: drags, and then serves whoever took it.
fn drag(told: Arc<Told>, ear: isize, number: u32) {
    // SAFETY: OLE is used on this thread between these two calls and nowhere else. The objects are held here until they
    // are let go of, and the message structure is plain data the system fills.
    unsafe {
        let mut message: MSG = zeroed();
        // From here on the thread has a queue, and what was said to it before is not in there.
        PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE);
        if OleInitialize(null()) < 0 {
            return;
        }
        told.passing.store(false, Release);
        told.pass(GetCurrentThreadId());
        let data = Object::new(Data { told: told.clone() });
        let source = Object::new(Source {
            told: told.clone(),
            effect: Cell::new(DROPEFFECT_NONE),
            asked: Cell::new(false),
            ear,
            number,
        });
        let mut effect = DROPEFFECT_NONE;
        DoDragDrop(data.cast(), source.cast(), DROPEFFECT_COPY, &mut effect);
        release(source);
        // Some read it only after they have said that they are done, and some never let go of it.
        while told.state.load(Acquire) == TAKEN
            && (*data).holders() > 1
            && GetMessageW(&mut message, null_mut(), 0, 0) > 0
        {
            DispatchMessageW(&message);
        }
        CoDisconnectObject(data.cast(), 0);
        release(data);
        OleUninitialize();
    }
}

/// What programs read: an `IDataObject`.
struct Data {
    told: Arc<Told>,
}

#[repr(C)]
struct DataFunctions {
    get: unsafe extern "system" fn(*mut Object<Data>, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
    get_here:
        unsafe extern "system" fn(*mut Object<Data>, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
    has: unsafe extern "system" fn(*mut Object<Data>, *const FORMATETC) -> HRESULT,
    canonical:
        unsafe extern "system" fn(*mut Object<Data>, *const FORMATETC, *mut FORMATETC) -> HRESULT,
    set: unsafe extern "system" fn(
        *mut Object<Data>,
        *const FORMATETC,
        *const STGMEDIUM,
        BOOL,
    ) -> HRESULT,
    formats: unsafe extern "system" fn(*mut Object<Data>, u32, *mut *mut c_void) -> HRESULT,
    advise: unsafe extern "system" fn(
        *mut Object<Data>,
        *const FORMATETC,
        u32,
        *mut c_void,
        *mut u32,
    ) -> HRESULT,
    unadvise: unsafe extern "system" fn(*mut Object<Data>, u32) -> HRESULT,
    advises: unsafe extern "system" fn(*mut Object<Data>, *mut *mut c_void) -> HRESULT,
}

impl Interface for Data {
    const NAME: GUID = GUID::from_u128(0x0000010E_0000_0000_C000_000000000046);
    type Functions = DataFunctions;
    const TABLE: &'static Table<Self> = &Table::new(DataFunctions {
        get,
        get_here,
        has,
        canonical,
        set,
        formats,
        advise,
        unadvise,
        advises,
    });
}

unsafe extern "system" fn get(
    this: *mut Object<Data>,
    format: *const FORMATETC,
    medium: *mut STGMEDIUM,
) -> HRESULT {
    // SAFETY: COM passes the object, a format and a place for the answer, which is the caller's to free from then on.
    unsafe {
        let told = &(*this).is.told;
        let Some(form) = told.form(&*format) else {
            return DV_E_FORMATETC;
        };
        let state = told.state.load(Acquire);
        if state == OVER || state == GOES && !told.gives.early {
            return E_PENDING;
        }
        let Some(given) = self::medium(&form.units()) else {
            return E_OUTOFMEMORY;
        };
        *medium = given;
        S_OK
    }
}

unsafe extern "system" fn get_here(
    _: *mut Object<Data>,
    _: *const FORMATETC,
    _: *mut STGMEDIUM,
) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn has(this: *mut Object<Data>, format: *const FORMATETC) -> HRESULT {
    // SAFETY: COM passes the object and a format.
    let form = unsafe { (*this).is.told.form(&*format) };
    if form.is_some() { S_OK } else { DV_E_FORMATETC }
}

unsafe extern "system" fn canonical(
    _: *mut Object<Data>,
    _: *const FORMATETC,
    out: *mut FORMATETC,
) -> HRESULT {
    // SAFETY: COM passes a place for the answer.
    unsafe { (*out).ptd = null_mut() };
    DATA_S_SAMEFORMATETC
}

unsafe extern "system" fn set(
    _: *mut Object<Data>,
    _: *const FORMATETC,
    _: *const STGMEDIUM,
    _: BOOL,
) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn formats(
    this: *mut Object<Data>,
    direction: u32,
    out: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: COM passes the object and a place for the answer; the list lives through the call, which copies it.
    unsafe {
        *out = null_mut();
        if direction != DATADIR_GET as u32 {
            return E_NOTIMPL;
        }
        let mut list: Vec<FORMATETC> = Vec::new();
        let told = &(*this).is.told;
        for form in &told.gives.forms {
            let format = form.format();
            if list.iter().all(|one| one.cfFormat != format) {
                list.push(FORMATETC {
                    cfFormat: format,
                    ptd: null_mut(),
                    dwAspect: DVASPECT_CONTENT,
                    lindex: -1,
                    tymed: TYMED_HGLOBAL as u32,
                });
            }
        }
        SHCreateStdEnumFmtEtc(list.len() as u32, list.as_ptr(), out)
    }
}

unsafe extern "system" fn advise(
    _: *mut Object<Data>,
    _: *const FORMATETC,
    _: u32,
    _: *mut c_void,
    _: *mut u32,
) -> HRESULT {
    OLE_E_ADVISENOTSUPPORTED
}

unsafe extern "system" fn unadvise(_: *mut Object<Data>, _: u32) -> HRESULT {
    OLE_E_ADVISENOTSUPPORTED
}

unsafe extern "system" fn advises(_: *mut Object<Data>, _: *mut *mut c_void) -> HRESULT {
    OLE_E_ADVISENOTSUPPORTED
}

/// Who says whether the drag goes on: an `IDropSource`.
struct Source {
    told: Arc<Told>,
    /// What the program under the pointer would do with it, as OLE said since its last question. Of a program that may
    /// not be asked it says nothing.
    effect: Cell<u32>,
    /// Whether the program was asked about the place it was let go at.
    asked: Cell<bool>,
    ear: isize,
    number: u32,
}

#[repr(C)]
struct SourceFunctions {
    goes_on: unsafe extern "system" fn(*mut Object<Source>, BOOL, u32) -> HRESULT,
    would: unsafe extern "system" fn(*mut Object<Source>, u32) -> HRESULT,
}

impl Interface for Source {
    const NAME: GUID = GUID::from_u128(0x00000121_0000_0000_C000_000000000046);
    type Functions = SourceFunctions;
    const TABLE: &'static Table<Self> = &Table::new(SourceFunctions { goes_on, would });
}

impl Source {
    /// What OLE is told when it asks whether the drag goes on. It asks after each message it took, then asks the program
    /// under the pointer about the place that message named, and says what that would do.
    fn answer(&self) -> HRESULT {
        // SAFETY: a question about this thread.
        let thread = unsafe { GetCurrentThreadId() };
        let told = &*self.told;
        let effect = self.effect.replace(DROPEFFECT_NONE);
        if told.state.load(Acquire) == OVER {
            return DRAGDROP_S_CANCEL;
        }
        let taken = told.passing.swap(false, AcqRel);
        if taken && told.at.load(Acquire) != told.passed.load(Acquire) {
            told.pass(thread);
        }
        // SAFETY: a structure of plain data, which the system fills.
        let waits = unsafe {
            let mut next: MSG = zeroed();
            PeekMessageW(
                &mut next,
                null_mut(),
                WM_MOUSEFIRST,
                WM_MOUSELAST,
                PM_NOREMOVE,
            ) != 0
        };
        if waits || !told.let_go.load(Acquire) {
            return S_OK;
        }
        if !self.asked.replace(true) {
            told.post(thread);
            return S_OK;
        }
        let state = &told.state;
        let takes = effect & !DROPEFFECT_SCROLL != DROPEFFECT_NONE
            && state.compare_exchange(GOES, TAKEN, AcqRel, Acquire).is_ok();
        // SAFETY: posts to a window by its number.
        unsafe { PostMessageW(self.ear as HWND, ANSWER, self.number as usize, takes.into()) };
        if takes {
            DRAGDROP_S_DROP
        } else {
            DRAGDROP_S_CANCEL
        }
    }
}

unsafe extern "system" fn goes_on(this: *mut Object<Source>, _: BOOL, _: u32) -> HRESULT {
    // SAFETY: COM passes the object. What keys and buttons there are is the loop's to know.
    unsafe { (*this).is.answer() }
}

unsafe extern "system" fn would(this: *mut Object<Source>, effect: u32) -> HRESULT {
    // SAFETY: COM passes the object. The pointer's shape is the loop's too, so nothing is asked of OLE.
    unsafe { (*this).is.effect.set(effect) };
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Shell::DROPFILES;

    #[test]
    fn files_are_named_one_after_another_behind_their_structure() {
        let files = Form::Files(vec!["C:\\a b".into(), "D:\\ă".into()]);
        let units = files.units();
        // SAFETY: the structure is plain data, and there are as many units as it is long.
        let begins: DROPFILES = unsafe { units.as_ptr().cast::<DROPFILES>().read_unaligned() };
        let (length, wide) = (begins.pFiles, begins.fWide);
        assert_eq!((length as usize, wide), (size_of::<DROPFILES>(), 1));
        let names = String::from_utf16(&units[length as usize / 2..]).unwrap();
        assert_eq!(names, "C:\\a b\0D:\\ă\0\0");
    }

    #[test]
    fn a_line_of_text_ends_as_it_does_on_this_system() {
        let units = Form::Text("one\ntwo\r\nthree".to_owned()).units();
        let text = String::from_utf16(&units).unwrap();
        assert_eq!(text, "one\r\ntwo\r\nthree\0");
    }
}
