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
    connection::Connection as _, protocol::xproto::ConnectionExt as _, wrapper::ConnectionExt as _,
    xcb_ffi::XCBConnection,
};

/// A connection for renderers alone, on one of its screens: what a renderer keeps for as long as it has a device,
/// whichever windows come and go. A renderer that kept a window for it would keep that window on the screen.
///
/// A driver may read its connection from a thread of its own. Events of the program that came with what it reads would
/// then wait in the library, where no descriptor shows them, so a program does not read events from this one.
#[derive(Clone, Debug)]
pub struct Display {
    connection: Arc<XCBConnection>,
    screen: i32,
}

impl Display {
    /// The screen numbered `screen` of the server behind `connection`. `None` for a number no server gives.
    pub fn new(connection: Arc<XCBConnection>, screen: usize) -> Option<Self> {
        let screen = i32::try_from(screen).ok()?;
        Some(Self { connection, screen })
    }

    /// The connection, for a renderer that speaks to the server itself.
    pub fn connection(&self) -> &Arc<XCBConnection> {
        &self.connection
    }

    /// Sends what was said on the connection and still waits in the library. Not every renderer does so itself.
    pub fn flush(&self) {
        // A connection that failed says so to the program on its own one.
        let _ = self.connection.flush();
    }
}

impl HasDisplayHandle for Display {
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

/// A window with the connection it was made on and the one renderers reach it by: one owner a renderer can present to.
///
/// The window is destroyed when this owner is dropped, and by nothing else: a handle already borrowed names a
/// window that exists for as long as the borrow does. The connections are shared, and close with their last owner.
#[derive(Debug)]
pub struct Window {
    connection: Arc<XCBConnection>,
    display: Display,
    id: NonZeroU32,
    visual: u32,
}

impl Window {
    /// Takes over the window `id`, created on `connection` with `visual` on the screen of `display`, of the same
    /// server. The server must have it already: what two connections say reaches it in any order. `None` when `id`
    /// names no window.
    pub fn new(
        connection: Arc<XCBConnection>,
        display: Display,
        id: u32,
        visual: u32,
    ) -> Option<Self> {
        Some(Self {
            connection,
            display,
            id: NonZeroU32::new(id)?,
            visual,
        })
    }

    /// The renderers' connection and the screen, for a renderer that outlives the window.
    pub fn display(&self) -> &Display {
        &self.display
    }

    /// The connection the window was made on, for the requests that concern it. Destroying it is this owner's part
    /// alone.
    pub fn connection(&self) -> &Arc<XCBConnection> {
        &self.connection
    }

    /// The server's name for the window.
    pub fn id(&self) -> u32 {
        self.id.get()
    }

    /// The server's name for how the window has its colours.
    pub fn visual(&self) -> u32 {
        self.visual
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // Nothing can be done about a connection that failed, and the server frees its windows then anyway. What a
        // renderer last said of the window is heard while there is one, and what the server answered it nobody reads.
        let _ = self.display.connection.sync();
        while let Ok(Some(_)) = self.display.connection.poll_for_event() {}
        let _ = self.connection.destroy_window(self.id.get());
        let _ = self.connection.flush();
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let mut handle = XcbWindowHandle::new(self.id);
        handle.visual_id = NonZeroU32::new(self.visual);
        // SAFETY: `id` names a window of the server both connections of this value reach. The handle borrows `self`,
        // and the window is destroyed only when `self` is dropped (see the type).
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Xcb(handle)) })
    }
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.display.display_handle()
    }
}
