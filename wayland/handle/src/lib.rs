#![cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
#![warn(missing_docs)]
//! The connection to a Wayland compositor, and the window handle of a surface on it (D-0041).
//!
//! A renderer presents to a window it is given as a `raw-window-handle`, and a handle is borrowed from a pointer
//! by `unsafe` code. `wayland-backend` vouches for the display. Nothing upstream vouches for a `wl_surface`, so
//! that one borrow lives here and the engine keeps `#![forbid(unsafe_code)]`. So does the one call of the system
//! library that nothing upstream makes for every version of it, and the memory a server is given to show, which the
//! host of X11 uses as well. This crate holds no engine logic and no policy.
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    WaylandWindowHandle, WindowHandle,
};
use std::{ffi::c_void, ptr::NonNull};
use wayland_client::{
    ConnectError, Connection, Proxy, backend::Backend, protocol::wl_surface::WlSurface,
};

/// The most the library reads of what the compositor sent before the program hears of it, in bytes.
const AT_ONCE: usize = 4096;

mod pixels;
pub use pixels::Pixels;

/// Connects to the compositor the environment names.
///
/// Since version 1.23 the library reads everything there is before anybody hears of any of it. A compositor passes on
/// what other programs ask this one for, each time with an open file, and nothing says how often they may ask: enough
/// of them at once are more files than a program may have open, and the connection ends with that. Here it reads no
/// more than 4,096 bytes at a time, as every version did before.
pub fn connect() -> Result<Connection, ConnectError> {
    Connection::connect_to_env().map(reads_little)
}

/// A connection nobody else has yet, with the bound set. An older library has it by itself, and nothing to set it.
fn reads_little(connection: Connection) -> Connection {
    // SAFETY: the library is loaded, or there were no connection. With `RTLD_NOLOAD` this only finds it, and runs
    // nothing of it.
    let library = unsafe {
        libc::dlopen(
            c"libwayland-client.so.0".as_ptr(),
            libc::RTLD_NOW | libc::RTLD_NOLOAD,
        )
    };
    if library.is_null() {
        return connection;
    }
    // SAFETY: `library` came from `dlopen` and is closed below.
    let bound = unsafe { libc::dlsym(library, c"wl_display_set_max_buffer_size".as_ptr()) };
    // SAFETY: a null pointer is no function, and any other is the one the library declares since 1.23 as
    // `void wl_display_set_max_buffer_size(struct wl_display *display, size_t max_buffer_size)`.
    let bound = unsafe {
        std::mem::transmute::<*mut c_void, Option<unsafe extern "C" fn(*mut c_void, usize)>>(bound)
    };
    if let Some(bound) = bound {
        // SAFETY: the display lives as long as the connection. The library does not guard this against another thread
        // that reads or writes, and there is none: the connection was made by this one and given to nobody.
        unsafe { bound(connection.backend().display_ptr().cast(), AT_ONCE) };
    }
    // SAFETY: it gives back what `dlopen` counted; the library stays for those who loaded it.
    unsafe { libc::dlclose(library) };
    connection
}

/// A `wl_surface` with the connection it lives on: one owner a renderer can present to.
///
/// The surface is destroyed when this owner is dropped, and by nothing else, and the compositor hears of it at once.
/// `wl_surface.destroy` frees the library's object behind every handle already borrowed, so the host never sends that
/// request itself: it gives the surface to this type and lets the renderers that hold the owner decide how long it lives.
#[derive(Debug)]
pub struct Surface {
    surface: WlSurface,
    backend: Backend,
}

impl Surface {
    /// Takes over `surface`. `None` when its connection is already closed.
    pub fn new(surface: WlSurface) -> Option<Self> {
        let backend = surface.backend().upgrade()?;
        Some(Self { surface, backend })
    }

    /// The surface, for the requests of its role and its contents. Destroying it is this owner's part alone.
    pub fn wl(&self) -> &WlSurface {
        &self.surface
    }

    /// The connection alone: what a renderer keeps for as long as it has a device, whichever windows come and go. A
    /// renderer that kept a window for it would keep that window on the screen.
    pub fn display(&self) -> Backend {
        self.backend.clone()
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.surface.destroy();
        // The connection outlives the loop that flushes it while a renderer still opens a driver on it, and the window is
        // not to stay in view for that. One that failed has no windows any more.
        let _ = self.backend.flush();
    }
}

impl HasWindowHandle for Surface {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // Null once the object is gone: a connection that failed, or a destroy this type did not send.
        let proxy = NonNull::new(self.surface.id().as_ptr()).ok_or(HandleError::Unavailable)?;
        let raw = RawWindowHandle::Wayland(WaylandWindowHandle::new(proxy.cast()));
        // SAFETY: `proxy` is the library's live object for the `wl_surface` this value owns. The handle borrows
        // `self`, the object is freed only by the destroy request, and that request is sent only when `self`
        // is dropped (see the type).
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for Surface {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.backend.display_handle()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, os::unix::net::UnixStream};
    use wayland_client::{
        Dispatch, QueueHandle,
        protocol::wl_registry::{self, WlRegistry},
    };

    struct Nobody;

    impl Dispatch<WlRegistry, ()> for Nobody {
        fn event(
            _: &mut Self,
            _: &WlRegistry,
            _: wl_registry::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    #[test]
    fn it_reads_a_little_at_a_time() {
        let (ours, mut compositor) = UnixStream::pair().unwrap();
        let connection = reads_little(Connection::from_socket(ours).unwrap());
        let queue = connection.new_event_queue::<Nobody>();
        // The first object of a program is number 2.
        connection.display().get_registry(&queue.handle(), ());
        // `global(name, interface, version)`, with an interface called "x".
        let words = [2, 24 << 16, 1, 2, u32::from(b'x'), 1];
        let global: Vec<u8> = words
            .iter()
            .flat_map(|word: &u32| word.to_ne_bytes())
            .collect();
        compositor.write_all(&global.repeat(1000)).unwrap();
        let mut left = 1000;
        while left > 0 {
            let read = connection.prepare_read().unwrap().read().unwrap();
            assert!(
                (1..=AT_ONCE / global.len()).contains(&read),
                "{read} at once"
            );
            left -= read;
        }
    }
}
