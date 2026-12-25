//! Text on the system clipboard: the one path the editors and applications share.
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
//! of the host, for as long as that window is the one at hand.
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, RwLock},
};

/// A clipboard a program supplies: see [`provide`].
pub trait Provider: Send + Sync {
    /// The text on the clipboard, or `None` when there is none to give.
    fn read(&self) -> Option<String>;
    /// Replace the clipboard with `text`. Returns whether it was taken.
    fn write(&self, text: &str) -> bool;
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
    #[cfg(not(target_os = "android"))]
    if STORE.with_borrow(|store| matches!(store, Store::Memory { .. })) {
        return None;
    }
    PROVIDED
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// What answers in the clipboard's place while the window at hand is not on the desktop (D-0052).
pub(crate) trait Aside {
    fn read(&self) -> Option<String>;
    fn write(&self, text: &str) -> bool;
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

enum Store {
    Unopened,
    #[cfg(not(target_os = "android"))]
    System(arboard::Clipboard),
    #[cfg(not(target_os = "android"))]
    Memory {
        copied: Option<String>,
        selected: Option<String>,
    },
    Absent,
}

thread_local! {
    // Clippy from 1.99 reports these `const` initializers again on targets without native thread-local storage.
    #[allow(clippy::missing_const_for_thread_local)]
    static STORE: RefCell<Store> = const { RefCell::new(Store::Unopened) };
}

fn with<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    STORE.with_borrow_mut(|store| {
        if matches!(store, Store::Unopened) {
            #[cfg(not(target_os = "android"))]
            {
                *store = arboard::Clipboard::new().map_or(Store::Absent, Store::System);
            }
            #[cfg(target_os = "android")]
            {
                *store = Store::Absent;
            }
        }
        f(store)
    })
}

/// The text on the clipboard, or `None` when it holds none, holds something that is not text, or the platform
/// gives no access.
pub fn read() -> Option<String> {
    if let Some(aside) = aside() {
        return aside.read();
    }
    if let Some(provider) = provided() {
        return provider.read();
    }
    with(|store| match store {
        #[cfg(not(target_os = "android"))]
        Store::System(board) => board.get_text().ok(),
        #[cfg(not(target_os = "android"))]
        Store::Memory { copied, .. } => copied.clone(),
        Store::Unopened | Store::Absent => None,
    })
}

/// Replace the clipboard with `text`. Returns whether the platform took it.
pub fn write(text: &str) -> bool {
    if let Some(aside) = aside() {
        return aside.write(text);
    }
    if let Some(provider) = provided() {
        return provider.write(text);
    }
    with(|store| match store {
        #[cfg(not(target_os = "android"))]
        Store::System(board) => board.set_text(text).is_ok(),
        #[cfg(not(target_os = "android"))]
        Store::Memory { copied, .. } => {
            *copied = Some(text.to_owned());
            true
        }
        Store::Unopened | Store::Absent => false,
    })
}

/// Whether text that is merely selected can be given to other programs, and taken from them, without touching what
/// was copied: the primary selection of X11 and of Wayland desktops, pasted with the middle button. Other systems
/// have none; [`read_primary`] and [`write_primary`] do nothing there.
pub fn has_primary() -> bool {
    if aside().is_some() {
        return false;
    }
    if let Some(provider) = provided() {
        return provider.has_primary();
    }
    with(|store| match store {
        #[cfg(not(target_os = "android"))]
        Store::System(_) => cfg!(all(unix, not(target_vendor = "apple"))),
        #[cfg(not(target_os = "android"))]
        Store::Memory { .. } => true,
        Store::Unopened | Store::Absent => false,
    })
}

/// The text last selected in any program, or `None` when there is none, it is not text, or there is no primary
/// selection here.
pub fn read_primary() -> Option<String> {
    if aside().is_some() {
        return None;
    }
    if let Some(provider) = provided() {
        return provider.read_primary();
    }
    with(|store| match store {
        #[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
        Store::System(board) => {
            use arboard::{GetExtLinux, LinuxClipboardKind::Primary};
            board.get().clipboard(Primary).text().ok()
        }
        #[cfg(any(windows, target_vendor = "apple"))]
        Store::System(_) => None,
        #[cfg(not(target_os = "android"))]
        Store::Memory { selected, .. } => selected.clone(),
        Store::Unopened | Store::Absent => None,
    })
}

/// Make `text` the text last selected, for other programs to paste. What was copied stays. Returns whether it was
/// taken. Give it a selection once it is made, not at every step of making it, and never a secret.
pub fn write_primary(text: &str) -> bool {
    if aside().is_some() {
        return false;
    }
    if let Some(provider) = provided() {
        return provider.write_primary(text);
    }
    with(|store| match store {
        #[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
        Store::System(board) => {
            use arboard::{LinuxClipboardKind::Primary, SetExtLinux};
            board.set().clipboard(Primary).text(text).is_ok()
        }
        #[cfg(any(windows, target_vendor = "apple"))]
        Store::System(_) => false,
        #[cfg(not(target_os = "android"))]
        Store::Memory { selected, .. } => {
            *selected = Some(text.to_owned());
            true
        }
        Store::Unopened | Store::Absent => false,
    })
}

/// From now on this thread's clipboard is held in memory and starts empty, unless it already is.
#[cfg(not(target_os = "android"))]
pub(crate) fn in_memory() {
    STORE.with_borrow_mut(|store| {
        if !matches!(store, Store::Memory { .. }) {
            *store = Store::Memory {
                copied: None,
                selected: None,
            };
        }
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
        // Any other thread reads and writes what was provided.
        let seen = std::thread::spawn(|| {
            let before = super::read();
            (before, super::write("new"))
        })
        .join()
        .unwrap();
        super::provide(None);
        assert_eq!(seen, (Some("theirs".into()), true));
        assert_eq!(held.0.lock().unwrap().as_deref(), Some("new"));
        assert_eq!(super::read().as_deref(), Some("mine"));
    }
}
