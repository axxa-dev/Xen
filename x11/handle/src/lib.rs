#![cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
#![warn(missing_docs)]
//! The window handle of an X11 window (D-0041).
//!
//! A renderer presents to a window it is given as a `raw-window-handle`, and a handle is borrowed from a pointer
//! and a number by `unsafe` code. Nothing upstream vouches for the connection of `x11rb` or for a window on it,
//! so those two borrows live here and the engine keeps `#![forbid(unsafe_code)]`. This crate holds no engine
//! logic and no policy.
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, WindowHandle, XcbDisplayHandle, XcbWindowHandle,
};
use std::{num::NonZeroU32, ptr::NonNull, sync::Arc};
use x11rb::{
    connection::Connection as _, protocol::xproto::ConnectionExt as _, xcb_ffi::XCBConnection,
};

/// A window with the connection it lives on: one owner a renderer can present to.
///
/// The window is destroyed when this owner is dropped, and by nothing else: a handle already borrowed names a
/// window that exists for as long as the borrow does. The connection is shared, and closes with its last owner.
#[derive(Debug)]
pub struct Window {
    connection: Arc<XCBConnection>,
    id: NonZeroU32,
    visual: u32,
    screen: i32,
}

impl Window {
    /// Takes over the window `id`, created on `connection` with `visual` on the screen numbered `screen`.
    /// `None` when `id` names no window.
    pub fn new(
        connection: Arc<XCBConnection>,
        id: u32,
        visual: u32,
        screen: usize,
    ) -> Option<Self> {
        Some(Self {
            connection,
            id: NonZeroU32::new(id)?,
            visual,
            screen: i32::try_from(screen).ok()?,
        })
    }

    /// The connection, for the requests that concern the window. Destroying it is this owner's part alone.
    pub fn connection(&self) -> &Arc<XCBConnection> {
        &self.connection
    }

    /// The server's name for the window.
    pub fn id(&self) -> u32 {
        self.id.get()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // Nothing can be done about a connection that failed, and the server frees its windows then anyway.
        let _ = self.connection.destroy_window(self.id.get());
        let _ = self.connection.flush();
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let mut handle = XcbWindowHandle::new(self.id);
        handle.visual_id = NonZeroU32::new(self.visual);
        // SAFETY: `id` names a window on the connection this value shares. The handle borrows `self`, and the
        // window is destroyed only when `self` is dropped (see the type).
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Xcb(handle)) })
    }
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // Null only for a connection the library never opened, which `XCBConnection` does not hold.
        let connection = NonNull::new(self.connection.get_raw_xcb_connection())
            .ok_or(HandleError::Unavailable)?;
        let handle = XcbDisplayHandle::new(Some(connection), self.screen);
        // SAFETY: `connection` is the library's `xcb_connection_t` behind an `XCBConnection` this value keeps
        // alive. The handle borrows `self`, and the library closes the connection only when the last owner of
        // the `Arc` is dropped.
        Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::Xcb(handle)) })
    }
}
