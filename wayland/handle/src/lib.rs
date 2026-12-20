#![cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
#![warn(missing_docs)]
//! The window handle of a Wayland surface (D-0041).
//!
//! A renderer presents to a window it is given as a `raw-window-handle`, and a handle is borrowed from a pointer
//! by `unsafe` code. `wayland-backend` vouches for the display. Nothing upstream vouches for a `wl_surface`, so
//! that one borrow lives here and the engine keeps `#![forbid(unsafe_code)]`. This crate holds no engine logic and
//! no policy.
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    WaylandWindowHandle, WindowHandle,
};
use std::ptr::NonNull;
use wayland_client::{Proxy, backend::Backend, protocol::wl_surface::WlSurface};

/// A `wl_surface` with the connection it lives on: one owner a renderer can present to.
///
/// The surface is destroyed when this owner is dropped, and by nothing else. `wl_surface.destroy` frees the
/// library's object behind every handle already borrowed, so the host never sends that request itself: it gives
/// the surface to this type and lets the renderers that hold the owner decide how long it lives.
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
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.surface.destroy();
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
