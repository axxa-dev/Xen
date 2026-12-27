//! Text and files on the clipboard, and what a program that moves files which were cut tells the one they were cut in
//! (D-0063).
//!
//! The Shell's own clipboard formats go through OLE: a list of files, and beside it what the source would have done with
//! them. The object they are read from leads back to the source, which hears there what became of them.

use crate::{files, gives};
use std::{
    ffi::c_void,
    mem::zeroed,
    path::PathBuf,
    ptr::{null, null_mut},
    slice::from_raw_parts,
};
use windows_sys::{
    Win32::{
        Foundation::{CLIPBRD_E_CANT_OPEN, GlobalFree, HGLOBAL, S_OK},
        Security::{ImpersonateAnonymousToken, RevertToSelf},
        System::{
            Com::{FORMATETC, STGMEDIUM},
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable,
                OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
            },
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{
                CF_UNICODETEXT, DROPEFFECT_COPY, DROPEFFECT_MOVE, DROPEFFECT_NONE,
                OleFlushClipboard, OleGetClipboard, OleInitialize, OleSetClipboard,
                OleUninitialize, ReleaseStgMedium,
            },
            Threading::GetCurrentThread,
        },
        UI::{
            Shell::{
                CFSTR_PASTESUCCEEDED, CFSTR_PERFORMEDDROPEFFECT, CFSTR_PREFERREDDROPEFFECT,
                SHCreateDataObject,
            },
            WindowsAndMessaging::{
                MsgWaitForMultipleObjectsEx, PM_NOREMOVE, PeekMessageW, QS_SENDMESSAGE,
            },
        },
    },
    core::{BOOL, GUID, HRESULT, PCWSTR},
};

/// Does something with the clipboard, again if another program has it open just then. Those that keep a history of it
/// open it whenever something was copied.
fn patiently<T>(mut act: impl FnMut() -> Result<T, HRESULT>) -> Option<T> {
    for _ in 0..20 {
        match act() {
            Err(CLIPBRD_E_CANT_OPEN) => pause(),
            done => return done.ok(),
        }
    }
    None
}

/// Waits for ten milliseconds or until this thread is sent a message, which is answered. Whoever copies something has
/// the clipboard open, tells it to a window of whoever copied last, and waits: that may be one of OLE's on this thread.
fn pause() {
    // SAFETY: a place for a message, and none is taken out of the queue. What is sent reaches the windows of the thread
    // here as it does in any other call to the system.
    unsafe {
        MsgWaitForMultipleObjectsEx(0, null(), 10, QS_SENDMESSAGE, 0);
        let mut message = zeroed();
        let sent = PM_NOREMOVE | QS_SENDMESSAGE << 16;
        PeekMessageW(&mut message, null_mut(), 0, 0, sent);
    }
}

/// Whether the system did it, for [`patiently`].
fn done(result: HRESULT) -> Result<(), HRESULT> {
    if result == S_OK { Ok(()) } else { Err(result) }
}

/// OLE on this thread, for as long as something of it is held.
struct Ole;

impl Ole {
    fn begin() -> Option<Self> {
        // SAFETY: it is ended once for each time it began, on this thread. A thread that has it already counts it.
        if unsafe { OleInitialize(null()) } < 0 {
            return None;
        }
        // Only now: whoever lets go of this ends it.
        Some(Self)
    }
}

impl Drop for Ole {
    fn drop(&mut self) {
        // SAFETY: it began on this thread, which nothing that holds it leaves.
        unsafe { OleUninitialize() };
    }
}

/// An `IDataObject`, held on the thread it was had on: a raw pointer goes to no other.
struct Data {
    is: *mut c_void,
    _ole: Ole,
}

impl Drop for Data {
    fn drop(&mut self) {
        /// `IUnknown::Release`, the third function of its table.
        type Release = unsafe extern "system" fn(*mut c_void) -> u32;
        // SAFETY: the object's first field points to its table of functions, laid out as COM fixes. The hold that is let
        // go is the one it came with, and OLE goes on until after.
        unsafe {
            let table = *(self.is as *const *const Release);
            (*table.add(2))(self.is);
        }
    }
}

impl Data {
    /// What is on the clipboard.
    fn there() -> Option<Self> {
        let ole = Ole::begin()?;
        let is = patiently(|| {
            let mut is = null_mut();
            // SAFETY: a place for the object, which is held for the caller where the system says it is one.
            done(unsafe { OleGetClipboard(&mut is) }).map(|()| is)
        })?;
        if is.is_null() {
            return None;
        }
        Some(Self { is, _ole: ole })
    }

    /// The Shell's own object, which keeps whatever is put into it.
    fn new() -> Option<Self> {
        const DATA: GUID = GUID::from_u128(0x0000010E_0000_0000_C000_000000000046);
        let ole = Ole::begin()?;
        let mut is = null_mut();
        // SAFETY: of no folder and no item, which the system allows, and with a place for the object, which is held for
        // the caller where the system says it is one.
        let made = unsafe { SHCreateDataObject(null(), 0, null(), null_mut(), &DATA, &mut is) };
        if made != S_OK || is.is_null() {
            return None;
        }
        Some(Self { is, _ole: ole })
    }

    /// Puts something into it.
    fn set(&self, format: &FORMATETC, units: &[u16]) -> bool {
        /// `IDataObject::SetData`, the eighth function of its table.
        type SetData = unsafe extern "system" fn(
            *mut c_void,
            *const FORMATETC,
            *const STGMEDIUM,
            BOOL,
        ) -> HRESULT;
        let Some(mut medium) = gives::medium(units) else {
            return false;
        };
        // SAFETY: the object's first field points to its table of functions, laid out as COM fixes. The memory is the
        // object's once it says so, and is freed here else.
        unsafe {
            let table = *(self.is as *const *const SetData);
            let taken = (*table.add(7))(self.is, format, &medium, 1) == S_OK;
            if !taken {
                ReleaseStgMedium(&mut medium);
            }
            taken
        }
    }

    fn set_effect(&self, name: PCWSTR, effect: u32) -> bool {
        let units = [effect as u16, (effect >> 16) as u16];
        self.set(&format(name), &units)
    }

    /// What the source would have done with its files, where it says so.
    fn preferred(&self) -> Option<u32> {
        let format = format(CFSTR_PREFERREDDROPEFFECT);
        // SAFETY: an `IDataObject`, held. The memory is freed once.
        unsafe {
            let mut medium = patiently(|| files::get(self.is, &format))?;
            let effect = effect(medium.u.hGlobal);
            ReleaseStgMedium(&mut medium);
            effect
        }
    }
}

/// What is done with files, from the memory that says so. It stays whose it is.
///
/// # Safety
/// `memory` is global memory, or null.
unsafe fn effect(memory: HGLOBAL) -> Option<u32> {
    // SAFETY: it is read where it is long enough, and while it is locked.
    unsafe {
        let from = GlobalLock(memory).cast::<u32>();
        let whole = !from.is_null() && GlobalSize(memory) >= size_of::<u32>();
        let effect = whole.then(|| from.read_unaligned());
        GlobalUnlock(memory);
        effect
    }
}

/// A clipboard format that goes by a name, in global memory.
fn format(name: PCWSTR) -> FORMATETC {
    FORMATETC {
        // SAFETY: a constant of the system's, which ends in a zero. It has the same number in every program.
        cfFormat: unsafe { RegisterClipboardFormatW(name) } as u16,
        ..files::FILES
    }
}

/// Where files were cut, for whoever moves them. Let go, it says nothing.
pub struct Cut(Data);

impl Cut {
    /// Tells the source that its files are in another place now, and it has nothing left to do about them.
    ///
    /// `Performed DropEffect` would say "move" for files that are still there, for the source to delete. That is never said.
    pub fn moved(&self) {
        self.0
            .set_effect(CFSTR_PERFORMEDDROPEFFECT, DROPEFFECT_NONE);
        self.0.set_effect(CFSTR_PASTESUCCEEDED, DROPEFFECT_MOVE);
    }
}

/// Whether there are files on the clipboard. The program that has them is not asked.
pub fn has_files() -> bool {
    // SAFETY: a question about the clipboard, which need not be open for it.
    unsafe { IsClipboardFormatAvailable(files::FILES.cfFormat.into()) != 0 }
}

/// The files on the clipboard, and if they were cut the way back to where. It asks the program that has them, for as long
/// as that takes.
pub fn read_files() -> Option<(Vec<PathBuf>, Option<Cut>)> {
    let data = Data::there()?;
    // SAFETY: an `IDataObject`, held.
    let paths = files::names(patiently(|| unsafe { files::get(data.is, &files::FILES) })?);
    let cut = data.preferred() == Some(DROPEFFECT_MOVE);
    Some((paths, cut.then_some(Cut(data))))
}

/// Puts files on the clipboard, as copied or as cut, where they stay when the program ends. Returns whether they are there.
pub fn write_files(paths: &[PathBuf], cut: bool) -> bool {
    let effect = if cut {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_COPY
    };
    let Some(data) = Data::new() else {
        return false;
    };
    data.set(&files::FILES, &gives::units(paths))
        && data.set_effect(CFSTR_PREFERREDDROPEFFECT, effect)
        // SAFETY: an `IDataObject`, held. The system has copies of all that is in it once it has been flushed.
        && patiently(|| done(unsafe { OleSetClipboard(data.is) })).is_some()
        && patiently(|| done(unsafe { OleFlushClipboard() })).is_some()
}

/// Does something with the clipboard while nobody else comes to it.
fn alone<T>(mut act: impl FnMut() -> T) -> Option<T> {
    patiently(|| {
        // SAFETY: it is opened for this thread, and closed whatever is found there.
        if unsafe { OpenClipboard(null_mut()) } == 0 {
            return Err(CLIPBRD_E_CANT_OPEN);
        }
        let done = act();
        // SAFETY: this thread has it open, and is itself again after it. The clipboard remembers with which rights it was
        // closed, and gives them to a program that asks: it is to be nobody.
        unsafe {
            let nobody = ImpersonateAnonymousToken(GetCurrentThread()) != 0;
            CloseClipboard();
            if nobody {
                RevertToSelf();
            }
        }
        Ok(done)
    })
}

/// The text on the clipboard. It asks the program that has it, for as long as that takes.
pub fn read_text() -> Option<String> {
    // SAFETY: what is read stays the clipboard's, and is not looked at any more once that is closed.
    alone(|| unsafe { text(GetClipboardData(CF_UNICODETEXT.into())) })?
}

/// The text in memory that says it, up to the zero it ends in. It stays whose it is. A half of a letter, where somebody
/// took the text apart, is one that cannot be read, and the rest of it is there.
///
/// # Safety
/// `memory` is global memory, or null.
unsafe fn text(memory: HGLOBAL) -> Option<String> {
    // SAFETY: it is read as far as it goes, and while it is locked.
    unsafe {
        let from = GlobalLock(memory).cast::<u16>();
        if from.is_null() {
            return None;
        }
        let units = from_raw_parts(from, GlobalSize(memory) / size_of::<u16>());
        let words = units.split(|unit| *unit == 0).next().unwrap_or_default();
        let text = String::from_utf16_lossy(words);
        GlobalUnlock(memory);
        Some(text)
    }
}

/// Puts text on the clipboard, where it stays when the program ends. Returns whether it is there.
pub fn write_text(text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let written = alone(|| {
        let Some(memory) = gives::memory(&units) else {
            return false;
        };
        // SAFETY: the memory is the clipboard's once it says so, and is freed here else.
        unsafe {
            EmptyClipboard();
            let taken = !SetClipboardData(CF_UNICODETEXT.into(), memory).is_null();
            if !taken {
                GlobalFree(memory);
            }
            taken
        }
    });
    written.unwrap_or(false)
}

/// Takes these files off the clipboard, if they are what is there and were cut. It asks the program that has them, for as
/// long as that takes. Nobody else comes to the clipboard meanwhile, so what was put there since is left alone.
pub fn clear_cut(paths: &[PathBuf]) {
    // SAFETY: what is read stays the clipboard's, and is not looked at any more once that is emptied.
    alone(|| unsafe {
        let there = |format: u16| GetClipboardData(format.into());
        let cut = effect(there(format(CFSTR_PREFERREDDROPEFFECT).cfFormat));
        let same = |list| files::named(list) == paths;
        if cut == Some(DROPEFFECT_MOVE) && same(there(files::FILES.cfFormat)) {
            EmptyClipboard();
        }
    });
}
