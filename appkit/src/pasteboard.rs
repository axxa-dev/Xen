//! What is on the clipboard. The system has one object for it, which is not made for two threads at once; and whoever reads
//! what another program has may be held up for as long as that program likes. So everybody has it alone, and waits for it no
//! longer than they say.

use crate::view::{listed, names_files};
use objc2::{
    ClassType, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSPasteboard, NSPasteboardType, NSPasteboardTypePNG,
    NSPasteboardTypeString, NSPasteboardTypeTIFF,
};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSString, NSURL};
use std::{
    path::PathBuf,
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};

/// How long a question waits that is asked while a window is drawn, and how long everything else does.
const GLANCE: Duration = Duration::from_millis(10);
const WAIT: Duration = Duration::from_secs(1);

/// Whether somebody has it, and who waits for that to end.
static TAKEN: Mutex<bool> = Mutex::new(false);
static FREE: Condvar = Condvar::new();
/// Whether there were files, and whether there was a picture, when somebody looked last.
static FILES: AtomicBool = AtomicBool::new(false);
static IMAGE: AtomicBool = AtomicBool::new(false);

fn taken() -> MutexGuard<'static, bool> {
    TAKEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Has it until it is dropped.
struct Turn;

impl Turn {
    fn within(wait: Duration) -> Option<Self> {
        let waited = FREE.wait_timeout_while(taken(), wait, |taken| *taken);
        let (mut taken, _) = waited.unwrap_or_else(PoisonError::into_inner);
        if *taken {
            return None;
        }
        *taken = true;
        Some(Self)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *taken() = false;
        FREE.notify_one();
    }
}

/// Does something with the clipboard while no other thread of this process does. `None` if one has it for longer than this
/// waits. Whoever does so may not ask for it again meanwhile.
fn at_pasteboard<R>(act: impl FnOnce() -> R) -> Option<R> {
    within(WAIT, act)
}

fn within<R>(wait: Duration, act: impl FnOnce() -> R) -> Option<R> {
    let _turn = Turn::within(wait)?;
    Some(autoreleasepool(|_| act()))
}

/// The clipboard itself. A program outside of anybody's session has none, as one that serves the whole computer. The
/// bindings do not know of that, and panic.
fn board() -> Option<Retained<NSPasteboard>> {
    // SAFETY: a method of the class that takes nothing and gives one of its objects, or null.
    unsafe { msg_send![NSPasteboard::class(), generalPasteboard] }
}

/// The text on the clipboard. Whoever has it is asked, for as long as that takes.
pub fn read_text() -> Option<String> {
    let read = || {
        // SAFETY: a constant of the system's, alive for as long as the process.
        let kind = unsafe { NSPasteboardTypeString };
        // Of several things that were copied at once the first that has a text: asked for one of all of them, the system
        // strings them together.
        let items = board()?.pasteboardItems()?;
        let text = items.iter().find_map(|item| item.stringForType(kind))?;
        Some(text.to_string())
    };
    at_pasteboard(read)?
}

/// Puts text on the clipboard. Returns whether it is there.
pub fn write_text(text: &str) -> bool {
    let write = || {
        let text = ProtocolObject::from_retained(NSString::from_str(text));
        board().is_some_and(|board| {
            board.clearContents();
            board.writeObjects(&NSArray::from_retained_slice(&[text]))
        })
    };
    at_pasteboard(write).unwrap_or(false)
}

/// Looks at the kinds of what is on the clipboard, and at nothing else: reading what another program copied is what the
/// system may ask the person about. While somebody reads it, it is what it was the `last` time.
fn glance(last: &AtomicBool, look: impl FnOnce(&NSPasteboard) -> bool) -> bool {
    let found = within(GLANCE, || board().is_some_and(|board| look(&board)));
    if let Some(found) = found {
        last.store(found, Relaxed);
    }
    found.unwrap_or_else(|| last.load(Relaxed))
}

/// Whether there are files on the clipboard.
pub fn has_files() -> bool {
    glance(&FILES, names_files)
}

/// The kinds of pictures that are read here: one that is had as it is, and the one that every older program gives.
fn pictures() -> [&'static NSPasteboardType; 2] {
    // SAFETY: constants of the system's, alive for as long as the process.
    unsafe { [NSPasteboardTypePNG, NSPasteboardTypeTIFF] }
}

/// Whether there is a picture on the clipboard.
pub fn has_image() -> bool {
    glance(&IMAGE, |board| {
        let kinds = NSArray::from_slice(&pictures());
        board.availableTypeFromArray(&kinds).is_some()
    })
}

/// The picture on the clipboard, a PNG file. Whoever has it is asked, for as long as that takes, and one that gives a TIFF
/// alone has it made into that here.
pub fn read_image() -> Option<Vec<u8>> {
    let read = || {
        let (board, [png, tiff]) = (board()?, pictures());
        if let Some(png) = board.dataForType(png) {
            return Some(png.to_vec());
        }
        let image = NSBitmapImageRep::imageRepWithData(&*board.dataForType(tiff)?)?;
        // SAFETY: nothing is said of how it is to be made, so nothing of a wrong kind is.
        let png = unsafe {
            image.representationUsingType_properties(
                NSBitmapImageFileType::PNG,
                &NSDictionary::new(),
            )
        };
        Some(png?.to_vec())
    };
    at_pasteboard(read)?
}

/// Puts a picture on the clipboard, a PNG file. Returns whether it is there.
pub fn write_image(png: &[u8]) -> bool {
    let write = || {
        let [kind, _] = pictures();
        board().is_some_and(|board| {
            board.clearContents();
            board.setData_forType(Some(&NSData::with_bytes(png)), kind)
        })
    };
    at_pasteboard(write).unwrap_or(false)
}

/// The files on the clipboard, in their order. Whoever has them is asked, for as long as that takes.
pub fn read_files() -> Vec<PathBuf> {
    let read = || board().map(|board| listed(&board));
    at_pasteboard(read).flatten().unwrap_or_default()
}

/// Puts files on the clipboard, as they are named: a link stays one. Returns whether they are there. Nothing is put there
/// if one of the names is no text, which the system could not say.
pub fn write_files(paths: &[PathBuf]) -> bool {
    let write = || {
        let url = |path: &PathBuf| {
            let path = NSString::from_str(path.to_str()?);
            Some(ProtocolObject::from_retained(NSURL::fileURLWithPath(&path)))
        };
        let Some(urls) = paths.iter().map(url).collect::<Option<Vec<_>>>() else {
            return false;
        };
        board().is_some_and(|board| {
            board.clearContents();
            board.writeObjects(&NSArray::from_retained_slice(&urls))
        })
    };
    at_pasteboard(write).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::atomic::AtomicUsize, thread, time::Instant};

    #[test]
    fn nobody_is_at_it_with_somebody_else_and_nobody_waits_for_ever() {
        let at_it = AtomicUsize::new(0);
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..200 {
                        let alone = at_pasteboard(|| {
                            let before = at_it.fetch_add(1, Relaxed);
                            thread::yield_now();
                            at_it.fetch_sub(1, Relaxed);
                            before == 0
                        });
                        assert_ne!(alone, Some(false));
                    }
                });
            }
        });
        // One that is held up.
        let held = Turn::within(WAIT).expect("nobody has it");
        let began = Instant::now();
        assert_eq!(within(GLANCE, || ()), None);
        assert!(began.elapsed() < WAIT);
        drop(held);
        assert_eq!(within(GLANCE, || ()), Some(()));
    }

    #[test]
    fn files_are_read_written_and_looked_for_by_several_threads() {
        let until = Instant::now() + Duration::from_secs(5);
        let file = [PathBuf::from("/etc/hosts")];
        thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    while Instant::now() < until {
                        let found = read_files();
                        assert!(found.is_empty() || found == file, "{found:?}");
                    }
                });
            }
            while Instant::now() < until {
                let there = write_files(&file);
                assert!(!there || has_files());
            }
        });
    }
}
