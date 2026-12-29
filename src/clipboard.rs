//! Text, files and pictures on the system clipboard: the one path the editors and applications share.
//!
//! Desktop hosts reach the platform clipboard. A [`Headless`](crate::Headless) host switches its thread to a
//! clipboard held in memory, so a test never reads or replaces what the person copied.
//!
//! Where the engine cannot reach the clipboard itself (Android, whose clipboard belongs to the activity), the
//! program that owns the platform bridge hands one over with [`provide`]; until it does, [`read()`] and [`write()`]
//! report that nothing happened. A provided clipboard is used on every platform in place of the system's, and a
//! thread switched to memory keeps its memory.
//!
//! In a window that an [`Outlet`](crate::Outlet) shows, all of this is about the clipboard of whoever is there: the
//! outlet is asked, and neither the desktop's clipboard nor its primary selection is reached. It is so on the thread
//! of the host, for as long as that window is the one at hand. What they have on it is not there to be read at once:
//! [`read()`] gives `None` and asks for it, and the text comes later, as one that is pasted
//! ([`Render::pasted`](crate::Render::pasted)). An application that pastes by itself, by a key or in a menu, need not
//! know which of the two it is if it asks with [`WindowCommand::Paste`](crate::WindowCommand::Paste) everywhere.
//! Files are neither given nor asked for there: they are those of another computer or of another program. Nor are
//! pictures.
//!
//! What another program copied is asked of that program, and whoever reads it waits: for a second at most, then there
//! is nothing. A picture may have to be made first, and is waited for longer ([`read_image`]).
//!
//! On Wayland the clipboard goes with the keyboard. While a window of the application has that, everything goes the
//! compositor's way. While none has, text goes through the X server the desktop runs beside it, as far as the
//! compositor lets it, and files and pictures do not go at all. Without such a server nothing does, and [`write()`]
//! says so.
//!
//! When the application ends, what it copied stays on Windows and macOS. On Linux the desktop has to keep it, and not
//! every one does. On X11 a program that does so is given it as the application ends, which waits for that for a fifth
//! of a second at most.
#[cfg(windows)]
use std::sync::mpsc::{Sender, channel};
#[cfg(not(target_os = "android"))]
use std::time::Duration;
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, RwLock},
};

/// Pictures for programs that know nothing but the bitmaps of Windows, and from them.
#[cfg(any(windows, test))]
mod bitmap;

/// A clipboard a program supplies: see [`provide`].
pub trait Provider: Send + Sync {
    /// The text on the clipboard, or `None` when there is none to give.
    fn read(&self) -> Option<String>;
    /// Replace the clipboard with `text`. Returns whether it was taken.
    fn write(&self, text: &str) -> bool;
    /// The files on the clipboard, or `None` when there are none to give: see [`read_files`].
    fn read_files(&self) -> Option<Files> {
        None
    }
    /// Replace the clipboard with these files. Returns whether they were taken: see [`write_files`].
    fn write_files(&self, _paths: &[PathBuf], _cut: bool) -> bool {
        false
    }
    /// Whether there are files to give: see [`has_files`].
    fn has_files(&self) -> bool {
        self.read_files().is_some()
    }
    /// Whether files can be given as cut: see [`can_cut_files`].
    fn can_cut_files(&self) -> bool {
        false
    }
    /// The picture on the clipboard, a PNG file, or `None` when there is none to give: see [`read_image`].
    fn read_image(&self) -> Option<Vec<u8>> {
        None
    }
    /// Replace the clipboard with a picture, a PNG file. Returns whether it was taken: see [`write_image`].
    fn write_image(&self, _png: &[u8]) -> bool {
        false
    }
    /// Whether there is a picture to give: see [`has_image`].
    fn has_image(&self) -> bool {
        self.read_image().is_some()
    }
    /// Whether there is a primary selection beside the clipboard: see [`has_primary`].
    fn has_primary(&self) -> bool {
        false
    }
    /// The text last selected in any program, or `None` when there is none to give.
    fn read_primary(&self) -> Option<String> {
        None
    }
    /// Make `text` the text last selected. Returns whether it was taken.
    fn write_primary(&self, _text: &str) -> bool {
        false
    }
}

static PROVIDED: RwLock<Option<Arc<dyn Provider>>> = RwLock::new(None);

/// Use `provider` as the clipboard of this process from now on, or the platform's own again with `None`.
///
/// It is called from whichever thread reads or writes, and must not block: an editor pastes while it handles a key.
pub fn provide(provider: Option<Arc<dyn Provider>>) {
    *PROVIDED
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = provider;
}

/// The provider to ask, unless this thread keeps its clipboard in memory.
fn provided() -> Option<Arc<dyn Provider>> {
    if in_memory_here() {
        return None;
    }
    PROVIDED
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// What answers in the clipboard's place while the window at hand is not on the desktop (D-0052).
pub(crate) trait Aside {
    /// Asks for the text there, or for what is only selected. It comes later. Returns whether it was asked for.
    fn ask(&self, primary: bool) -> bool;
    fn write(&self, text: &str) -> bool;
    fn has_primary(&self) -> bool;
    fn write_primary(&self, text: &str) -> bool;
}

thread_local! {
    // Clippy from 1.99 reports these `const` initializers again on targets without native thread-local storage.
    #[allow(clippy::missing_const_for_thread_local)]
    static ASIDE: RefCell<Option<Rc<dyn Aside>>> = const { RefCell::new(None) };
}

/// Has `aside` answer on this thread from now on, or the clipboard itself again.
#[cfg(not(target_os = "android"))]
pub(crate) fn turn(aside: Option<Rc<dyn Aside>>) {
    ASIDE.set(aside);
}

/// Has the clipboard itself answer again if `aside` does now.
#[cfg(not(target_os = "android"))]
pub(crate) fn turn_from(aside: &Rc<dyn Aside>) {
    let same = |now: &mut Rc<dyn Aside>| std::ptr::addr_eq(Rc::as_ptr(now), Rc::as_ptr(aside));
    let gone = ASIDE.with_borrow_mut(|now| now.take_if(same));
    drop(gone);
}

/// What answers instead of the clipboard, if something does.
fn aside() -> Option<Rc<dyn Aside>> {
    ASIDE.with_borrow(Clone::clone)
}

/// Has the clipboard itself answer for the time of `act`, whoever does otherwise.
#[cfg(not(target_os = "android"))]
pub(crate) fn of_this_desktop<R>(act: impl FnOnce() -> R) -> R {
    let aside = ASIDE.take();
    let result = act();
    ASIDE.set(aside);
    result
}

/// Whether what is read comes later.
#[cfg(not(target_os = "android"))]
pub(crate) fn is_aside() -> bool {
    ASIDE.with_borrow(Option::is_some)
}

/// What a thread keeps in memory in place of the system's clipboard.
#[derive(Default)]
#[cfg_attr(
    target_os = "android",
    allow(dead_code, reason = "nobody asks for it where there is no `Headless`")
)]
struct Memory {
    copied: Copied,
    selected: Option<String>,
}

/// What was copied last, in the forms it is had by. All of them go once something else is copied.
#[derive(Default)]
struct Copied {
    text: Option<String>,
    files: Option<(Vec<PathBuf>, bool)>,
    image: Option<Vec<u8>>,
}

thread_local! {
    // Clippy from 1.99 reports these `const` initializers again on targets without native thread-local storage.
    #[allow(clippy::missing_const_for_thread_local)]
    static MEMORY: RefCell<Option<Memory>> = const { RefCell::new(None) };
}

/// Does something with what this thread keeps in memory, if that is where its clipboard is.
fn in_mind<R>(act: impl FnOnce(&mut Memory) -> R) -> Option<R> {
    MEMORY.with_borrow_mut(|memory| memory.as_mut().map(act))
}

/// Whether this thread keeps its clipboard in memory.
fn in_memory_here() -> bool {
    MEMORY.with_borrow(Option::is_some)
}

/// How long whoever reads the clipboard waits for the program that has what is on it. The thread that asks stands
/// still meanwhile, and that is most often the one that draws every window.
#[cfg(not(target_os = "android"))]
pub(crate) const WAIT: Duration = Duration::from_secs(1);

/// How long whoever reads a picture does. Many programs make the file only once somebody wants it, which takes seconds for
/// a large picture.
#[cfg(not(target_os = "android"))]
pub(crate) const WAIT_IMAGE: Duration = Duration::from_secs(4);

/// Reading from a system that waits for the program that has what is on the clipboard for as long as that takes, and
/// perhaps for ever, or that stands still itself.
#[cfg(not(target_os = "android"))]
pub(crate) mod waiting {
    use std::{
        sync::{
            atomic::{AtomicUsize, Ordering::Relaxed},
            mpsc::{Sender, channel},
        },
        time::Duration,
    };

    /// One of the few threads there may be that wait for another program.
    pub struct Place;

    static PLACES: AtomicUsize = AtomicUsize::new(0);

    impl Drop for Place {
        fn drop(&mut self) {
            PLACES.fetch_sub(1, Relaxed);
        }
    }

    /// Has `read` ask for what is on the clipboard on a thread of its own, and waits for it no longer than `within`. A
    /// thread that is held up stays until it is let go, so there are eight at most.
    pub fn apart<T: Send + 'static>(
        within: Duration,
        read: impl FnOnce(&Sender<T>, Place) + Send + 'static,
    ) -> Option<T> {
        let (free, place) = (PLACES.fetch_add(1, Relaxed) < 8, Place);
        if !free {
            return None;
        }
        let (send, given) = channel();
        let reads = std::thread::Builder::new().name("xen paste".into());
        reads.spawn(move || read(&send, place)).ok()?;
        given.recv_timeout(within).ok()
    }
}

/// The clipboard of the system: its text, its files (D-0063), its picture (D-0072) and the text that is only selected
/// (D-0047).
#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
use crate::host::selection as system;

/// What a system says that has no primary selection.
#[cfg(not(all(unix, not(target_vendor = "apple"), not(target_os = "android"))))]
mod unselected {
    pub fn has_primary() -> bool {
        false
    }

    pub fn read_primary() -> Option<String> {
        None
    }

    pub fn write_primary(_: &str) -> bool {
        false
    }
}

#[cfg(windows)]
mod system {
    use super::{Files, PathBuf, WAIT, WAIT_IMAGE, bitmap, waiting::apart};
    use std::sync::mpsc::channel;

    pub use super::unselected::*;
    pub use xen_win32::{has_files, has_image, write_files, write_text as write};

    pub const CUTS: bool = true;

    pub fn read() -> Option<String> {
        apart(WAIT, |send, _place| {
            let _ = xen_win32::read_text().map(|text| send.send(text));
        })
    }

    pub fn read_image() -> Option<Vec<u8>> {
        let image = apart(WAIT_IMAGE, |send, _place| {
            let _ = xen_win32::read_image().map(|image| send.send(image));
        })?;
        match image {
            xen_win32::Image::Png(png) => Some(png),
            xen_win32::Image::Pixels {
                width,
                height,
                pixels,
            } => bitmap::to_png(width, height, &pixels),
        }
    }

    pub fn write_image(png: &[u8]) -> bool {
        bitmap::from_png(png).is_some_and(|bitmap| xen_win32::write_image(png, &bitmap))
    }

    pub fn read_files() -> Option<Files> {
        apart(WAIT, |send, place| {
            let Some((paths, source)) = xen_win32::read_files() else {
                return;
            };
            let (tell, told) = channel();
            let files = Files {
                paths,
                cut: source.is_some(),
                source: source.is_some().then_some(tell),
            };
            let given = send.send(files);
            drop(place);
            // Where the files came from is spoken to by the thread that read them alone. It sleeps until they were
            // moved, or nobody has the list any more.
            if given.is_ok()
                && let Some(source) = source
                && let Ok(done) = told.recv()
            {
                source.moved();
                let _ = done.send(());
            }
        })
    }

    pub fn clear_cut(paths: Vec<PathBuf>) {
        apart(WAIT, move |send, _place| {
            xen_win32::clear_cut(&paths);
            let _ = send.send(());
        });
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::{Files, PathBuf, WAIT, WAIT_IMAGE, waiting::apart};

    pub use super::unselected::*;
    pub use xen_appkit::{has_files, has_image, write_image, write_text as write};

    /// Whether files are moved is said there by whoever pastes them.
    pub const CUTS: bool = false;

    pub fn read() -> Option<String> {
        apart(WAIT, |send, _place| {
            let _ = xen_appkit::read_text().map(|text| send.send(text));
        })
    }

    pub fn read_image() -> Option<Vec<u8>> {
        apart(WAIT_IMAGE, |send, _place| {
            let _ = xen_appkit::read_image().map(|png| send.send(png));
        })
    }

    pub fn read_files() -> Option<Files> {
        apart(WAIT, |send, _place| {
            let _ = send.send(Files::new(xen_appkit::read_files(), false));
        })
    }

    pub fn write_files(paths: &[PathBuf], cut: bool) -> bool {
        !cut && xen_appkit::write_files(paths)
    }

    pub fn clear_cut(_: Vec<PathBuf>) {}
}

/// Android has none that the engine can reach.
#[cfg(not(any(
    windows,
    target_os = "macos",
    all(unix, not(target_vendor = "apple"), not(target_os = "android"))
)))]
mod system {
    use super::{Files, PathBuf};

    pub use super::unselected::*;

    pub const CUTS: bool = false;

    pub fn read() -> Option<String> {
        None
    }

    pub fn write(_: &str) -> bool {
        false
    }

    pub fn has_files() -> bool {
        false
    }

    pub fn read_files() -> Option<Files> {
        None
    }

    pub fn write_files(_: &[PathBuf], _: bool) -> bool {
        false
    }

    pub fn clear_cut(_: Vec<PathBuf>) {}

    pub fn has_image() -> bool {
        false
    }

    pub fn read_image() -> Option<Vec<u8>> {
        None
    }

    pub fn write_image(_: &[u8]) -> bool {
        false
    }
}

/// Files a person copied or cut, by their names. Nothing has happened to them yet: whoever pastes them makes copies,
/// or moves them if they were cut.
#[derive(Debug)]
#[non_exhaustive]
pub struct Files {
    /// Where they are, as absolute paths, in the order they were given. What was there may be gone by now.
    pub paths: Vec<PathBuf>,
    /// Whether they were cut. Whoever moves them says so with [`moved`](Self::moved).
    pub cut: bool,
    /// Has the thread that read them tell where they came from that they were moved, and say when that is done.
    #[cfg(windows)]
    source: Option<Sender<Sender<()>>>,
}

impl Files {
    /// Files for a [`Provider`] to give.
    pub fn new(paths: Vec<PathBuf>, cut: bool) -> Self {
        Self {
            paths,
            cut,
            #[cfg(windows)]
            source: None,
        }
    }

    /// Say that **all** of these files were cut and are now in another place, and nothing is left to do about them.
    ///
    /// It ends the cut. The program they were cut in is told where the system has a way to, and shows them as they are;
    /// it does not remove anything. If the list is still on the clipboard it is taken off, so that nobody moves the
    /// files a second time. Files that were copied, or of which only some were moved, are let go without this. It does
    /// nothing for a list a [`Provider`] gave.
    pub fn moved(self) {
        if !self.cut || provided().is_some() {
            return;
        }
        #[cfg(windows)]
        if let Some(source) = &self.source {
            let (done, answer) = channel();
            if source.send(done).is_ok() {
                let _ = answer.recv_timeout(WAIT);
            }
        }
        let here = in_mind(|memory| {
            if let Some((paths, true)) = &memory.copied.files
                && *paths == self.paths
            {
                memory.copied = Copied::default();
            }
        });
        if here.is_none() {
            system::clear_cut(self.paths);
        }
    }
}

/// Whether files can be given as cut. On macOS they cannot: whether files are moved is said there by whoever pastes
/// them. Nor can they in a window an outlet shows, which has no files.
pub fn can_cut_files() -> bool {
    if aside().is_some() {
        return false;
    }
    match provided() {
        Some(provider) => provider.can_cut_files(),
        None => system::CUTS || in_memory_here(),
    }
}

/// Whether these name something, and leave nothing open about where it is.
fn sound(paths: &[PathBuf]) -> bool {
    let whole = |path: &PathBuf| !path.as_os_str().as_encoded_bytes().contains(&0);
    !paths.is_empty() && paths.iter().all(|path| path.is_absolute() && whole(path))
}

/// Whether there are files on the clipboard, for a command that can be used while there are some. The kinds of what is
/// there are looked at and nothing is read, so it costs less than [`read_files`], and on macOS the person is not asked
/// whether the application may look, as the system does when one reads what was copied in another. On X11 whoever has it
/// says what kinds those are, and is waited for as by a paste. Reading can still give none: the files are on another
/// computer, or were taken away since.
pub fn has_files() -> bool {
    if aside().is_some() {
        return false;
    }
    if let Some(provider) = provided() {
        provider.has_files()
    } else if in_memory_here() {
        read_files().is_some()
    } else {
        system::has_files()
    }
}

/// The files on the clipboard, copied or cut, or `None` when it holds none that are on this computer, the platform gives
/// no access, or the window at hand is one an outlet shows. Reading is not pasting, and nobody is told; whether there is
/// something to paste [`has_files`] says.
pub fn read_files() -> Option<Files> {
    if aside().is_some() {
        return None;
    }
    let files = if let Some(provider) = provided() {
        provider.read_files()
    } else if let Some(files) = in_mind(|memory| memory.copied.files.clone()) {
        files.map(|(paths, cut)| Files::new(paths, cut))
    } else {
        system::read_files()
    };
    files.filter(|files| sound(&files.paths))
}

/// Replace the clipboard with these files, as copied or as `cut`. Returns whether the platform took them.
///
/// Only their names are given, and nothing is done to the files. The names have to be absolute paths, and one at least:
/// of a list that is not so nothing is given and the clipboard stays as it is, and so it does if the files are `cut` where
/// they cannot be ([`can_cut_files`]). On the Unix desktops, and in memory, the names are there as a text as well, for
/// an editor.
pub fn write_files(paths: &[PathBuf], cut: bool) -> bool {
    if aside().is_some() || !sound(paths) || cut && !can_cut_files() {
        return false;
    }
    if let Some(provider) = provided() {
        return provider.write_files(paths, cut);
    }
    let here = in_mind(|memory| {
        memory.copied = Copied {
            text: Some(names(paths)),
            files: Some((paths.to_vec(), cut)),
            image: None,
        };
    });
    here.is_some() || system::write_files(paths, cut)
}

/// The names of files as a text, one to a line.
pub(crate) fn names(paths: &[PathBuf]) -> String {
    let names: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
    names.join("\n")
}

/// The PNG file that `bytes` begin with, if all of it is there. A program that ended in the middle of giving it looks like
/// one that is done, and some systems give a few bytes more than they were given.
fn whole_png(bytes: &[u8]) -> Option<&[u8]> {
    let mut end = 8;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    // It is made of parts: each says how long it is, what it is, and at its end a sum over that.
    loop {
        let (length, part) = bytes.get(end..)?.split_first_chunk::<4>()?;
        let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
        end = end.checked_add(12)?.checked_add(length)?;
        if end > bytes.len() {
            return None;
        }
        if part.starts_with(b"IEND") {
            return Some(&bytes[..end]);
        }
    }
}

/// Whether there is a picture on the clipboard, for a command that can be used while there is one. As with [`has_files`]
/// the kinds of what is there are looked at and nothing is read, so reading can still give none.
pub fn has_image() -> bool {
    if aside().is_some() {
        return false;
    }
    if let Some(provider) = provided() {
        return provider.has_image();
    }
    in_mind(|memory| memory.copied.image.is_some()).unwrap_or_else(system::has_image)
}

/// The picture on the clipboard, a PNG file, or `None` when there is none, the platform gives no access, or the window at
/// hand is one an outlet shows. A bitmap on Windows and a TIFF on macOS are made into one, for a program that gives
/// nothing better.
///
/// The program that has the picture may have to make the file first, and is waited for: four seconds at most. An
/// application that draws meanwhile reads it on a thread of its own.
pub fn read_image() -> Option<Vec<u8>> {
    if aside().is_some() {
        return None;
    }
    let read = if let Some(provider) = provided() {
        provider.read_image()
    } else {
        in_mind(|memory| memory.copied.image.clone()).unwrap_or_else(system::read_image)
    };
    let mut png = read?;
    let whole = whole_png(&png)?.len();
    png.truncate(whole);
    Some(png)
}

/// Replace the clipboard with a picture, a PNG file. Returns whether the platform took it. Of what is not a whole file of
/// that kind nothing is given, and the clipboard stays as it is.
///
/// On Windows the picture is there as a bitmap as well, for programs that know nothing else.
pub fn write_image(png: &[u8]) -> bool {
    let Some(png) = whole_png(png).filter(|_| aside().is_none()) else {
        return false;
    };
    if let Some(provider) = provided() {
        return provider.write_image(png);
    }
    let here = in_mind(|memory| {
        memory.copied = Copied {
            image: Some(png.to_vec()),
            ..Copied::default()
        };
    });
    here.is_some() || system::write_image(png)
}

/// The text on the clipboard, or `None` when it holds none, holds something that is not text, the platform gives no
/// access, or the text comes later (see above).
pub fn read() -> Option<String> {
    if let Some(aside) = aside() {
        aside.ask(false);
        return None;
    }
    if let Some(provider) = provided() {
        return provider.read();
    }
    in_mind(|memory| memory.copied.text.clone()).unwrap_or_else(system::read)
}

/// Replace the clipboard with `text`. Returns whether the platform took it.
pub fn write(text: &str) -> bool {
    if let Some(aside) = aside() {
        return aside.write(text);
    }
    if let Some(provider) = provided() {
        return provider.write(text);
    }
    let here = in_mind(|memory| {
        memory.copied = Copied {
            text: Some(text.to_owned()),
            ..Copied::default()
        };
    });
    here.is_some() || system::write(text)
}

/// Whether text that is merely selected can be given to other programs, and taken from them, without touching what
/// was copied: the primary selection of X11 and of Wayland desktops, pasted with the middle button. Other systems
/// have none; [`read_primary`] and [`write_primary`] do nothing there.
pub fn has_primary() -> bool {
    if let Some(aside) = aside() {
        return aside.has_primary();
    }
    if let Some(provider) = provided() {
        return provider.has_primary();
    }
    in_memory_here() || system::has_primary()
}

/// The text last selected in any program, or `None` when there is none, it is not text, there is no primary selection
/// here, or the text comes later as with [`read()`].
pub fn read_primary() -> Option<String> {
    if let Some(aside) = aside() {
        if aside.has_primary() {
            aside.ask(true);
        }
        return None;
    }
    if let Some(provider) = provided() {
        return provider.read_primary();
    }
    in_mind(|memory| memory.selected.clone()).unwrap_or_else(system::read_primary)
}

/// Make `text` the text last selected, for other programs to paste. What was copied stays. Returns whether it was
/// taken. Give it a selection once it is made, not at every step of making it, and never a secret.
pub fn write_primary(text: &str) -> bool {
    if let Some(aside) = aside() {
        return aside.write_primary(text);
    }
    if let Some(provider) = provided() {
        return provider.write_primary(text);
    }
    let here = in_mind(|memory| memory.selected = Some(text.to_owned()));
    here.is_some() || system::write_primary(text)
}

/// From now on this thread's clipboard is held in memory and starts empty, unless it already is.
#[cfg(not(target_os = "android"))]
pub(crate) fn in_memory() {
    MEMORY.with_borrow_mut(|memory| {
        memory.get_or_insert_default();
    });
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    #[test]
    fn a_thread_switched_to_memory_keeps_its_own_text() {
        super::in_memory();
        assert_eq!(super::read(), None);
        assert!(super::write("kept"));
        assert_eq!(super::read().as_deref(), Some("kept"));
        // Switching again does not empty it, and another thread does not see it.
        super::in_memory();
        assert_eq!(super::read().as_deref(), Some("kept"));
        let other = std::thread::spawn(|| {
            super::in_memory();
            super::read()
        });
        assert_eq!(other.join().unwrap(), None);
    }

    /// The smallest file there can be, of these parts.
    fn png(parts: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
        for (name, bytes) in parts {
            file.extend(u32::try_from(bytes.len()).unwrap().to_be_bytes());
            file.extend([&name[..], bytes, &[0; 4]].concat());
        }
        file
    }

    #[test]
    fn a_picture_is_one_thing_that_is_copied_and_only_whole() {
        super::in_memory();
        let file = png(&[(b"IHDR", &[0; 13]), (b"IDAT", b"IEND"), (b"IEND", b"")]);
        assert!(super::write("words") && !super::has_image());
        assert!(super::write_image(&file) && super::has_image());
        assert_eq!(super::read_image().as_deref(), Some(&file[..]));
        // It took the place of the words, and words take its place.
        assert_eq!((super::read(), super::has_files()), (None, false));
        // What follows it is not given, and what is no whole picture leaves the clipboard as it is.
        assert!(super::write_image(&[&file[..], &[0; 7]].concat()));
        assert_eq!(super::read_image().as_deref(), Some(&file[..]));
        for broken in [
            &file[..file.len() - 1],
            &file[1..],
            &file[..8],
            b"GIF89a",
            b"",
        ] {
            assert!(!super::write_image(broken), "{}", broken.escape_ascii());
        }
        let endless = png(&[(b"IDAT", b"")]);
        assert!(!super::write_image(&endless));
        let mut long = endless;
        long[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(!super::write_image(&long));
        assert!(super::has_image() && super::write("more words"));
        assert_eq!((super::read_image(), super::has_image()), (None, false));
    }

    #[test]
    fn a_provided_clipboard_serves_every_thread_that_is_not_in_memory() {
        use std::sync::{Arc, Mutex};
        struct Held(Mutex<Option<String>>);
        impl super::Provider for Held {
            fn read(&self) -> Option<String> {
                self.0.lock().unwrap().clone()
            }
            fn write(&self, text: &str) -> bool {
                *self.0.lock().unwrap() = Some(text.to_owned());
                true
            }
        }
        let held = Arc::new(Held(Mutex::new(Some("theirs".into()))));
        super::provide(Some(held.clone()));
        // A thread in memory keeps its own text and never reaches the provider.
        super::in_memory();
        assert!(super::write("mine"));
        assert_eq!(held.0.lock().unwrap().as_deref(), Some("theirs"));
        // Any other thread reads and writes what was provided. One that says nothing of files has none, and the
        // system's are not given in their place.
        let seen = std::thread::spawn(|| {
            let before = super::read();
            assert!(!super::can_cut_files() && super::read_files().is_none());
            assert!(!super::write_files(&[std::env::temp_dir()], false));
            assert!(!super::has_image() && super::read_image().is_none());
            assert!(!super::write_image(&png(&[(b"IEND", b"")])));
            (before, super::write("new"))
        })
        .join()
        .unwrap();
        super::provide(None);
        assert_eq!(seen, (Some("theirs".into()), true));
        assert_eq!(held.0.lock().unwrap().as_deref(), Some("new"));
        assert_eq!(super::read().as_deref(), Some("mine"));
    }

    #[test]
    fn whoever_reads_waits_for_no_program_for_long_and_few_are_held_up() {
        use std::{
            sync::mpsc::channel,
            time::{Duration, Instant},
        };
        // As many programs that do not answer as there is room for, each asked at once.
        let (answer, silent) = channel::<()>();
        let silent = std::sync::Arc::new(std::sync::Mutex::new(silent));
        let asked: Vec<_> = (0..8)
            .map(|_| {
                let silent = silent.clone();
                std::thread::spawn(move || {
                    let from = Instant::now();
                    let read = super::waiting::apart::<()>(super::WAIT, move |_, _place| {
                        let _ = silent.lock().map(|silent| silent.recv());
                    });
                    (read, from.elapsed())
                })
            })
            .collect();
        for one in asked {
            let (read, took) = one.join().unwrap();
            assert!(read.is_none() && took < super::WAIT + Duration::from_secs(1));
        }
        // They are held up still, so nobody is asked, and nobody waits.
        let from = Instant::now();
        assert_eq!(
            super::waiting::apart(super::WAIT, |send, _place| send.send(1).unwrap()),
            None
        );
        assert!(from.elapsed() < super::WAIT / 2);
        // Let go, there is room again.
        drop(answer);
        let until = Instant::now() + Duration::from_secs(5);
        while super::waiting::apart(super::WAIT, |send, _place| send.send(1).unwrap()) != Some(1) {
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
    }
}
