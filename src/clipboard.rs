//! Text on the system clipboard: the one path the editors and applications share.
//!
//! Desktop hosts reach the platform clipboard. A [`Headless`](crate::Headless) host switches its thread to a
//! clipboard held in memory, so a test never reads or replaces what the person copied.
//!
//! Where the engine cannot reach the clipboard itself (Android, whose clipboard belongs to the activity), the
//! program that owns the platform bridge hands one over with [`provide`]; until it does, [`read()`] and [`write()`]
//! report that nothing happened. A provided clipboard is used on every platform in place of the system's, and a
//! thread switched to memory keeps its memory.
use std::{
    cell::RefCell,
    sync::{Arc, RwLock},
};

/// A clipboard a program supplies: see [`provide`].
pub trait Provider: Send + Sync {
    /// The text on the clipboard, or `None` when there is none to give.
    fn read(&self) -> Option<String>;
    /// Replace the clipboard with `text`. Returns whether it was taken.
    fn write(&self, text: &str) -> bool;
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

fn provided() -> Option<Arc<dyn Provider>> {
    PROVIDED
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

#[cfg(not(target_os = "android"))]
fn in_memory_here() -> bool {
    STORE.with_borrow(|store| matches!(store, Store::Memory(_)))
}
#[cfg(target_os = "android")]
fn in_memory_here() -> bool {
    false
}

enum Store {
    Unopened,
    #[cfg(not(target_os = "android"))]
    System(arboard::Clipboard),
    #[cfg(not(target_os = "android"))]
    Memory(Option<String>),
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
    if !in_memory_here()
        && let Some(provider) = provided()
    {
        return provider.read();
    }
    with(|store| match store {
        #[cfg(not(target_os = "android"))]
        Store::System(board) => board.get_text().ok(),
        #[cfg(not(target_os = "android"))]
        Store::Memory(text) => text.clone(),
        Store::Unopened | Store::Absent => None,
    })
}

/// Replace the clipboard with `text`. Returns whether the platform took it.
pub fn write(text: &str) -> bool {
    if !in_memory_here()
        && let Some(provider) = provided()
    {
        return provider.write(text);
    }
    with(|store| match store {
        #[cfg(not(target_os = "android"))]
        Store::System(board) => board.set_text(text).is_ok(),
        #[cfg(not(target_os = "android"))]
        Store::Memory(held) => {
            *held = Some(text.to_owned());
            true
        }
        Store::Unopened | Store::Absent => false,
    })
}

/// From now on this thread's clipboard is held in memory and starts empty, unless it already is.
#[cfg(not(target_os = "android"))]
pub(crate) fn in_memory() {
    STORE.with_borrow_mut(|store| {
        if !matches!(store, Store::Memory(_)) {
            *store = Store::Memory(None);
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
