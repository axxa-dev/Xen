//! What the software renderer draws a window into on X11, and how the server is given it.
//!
//! A server on the same computer reads the memory the pixels are in by itself (MIT-SHM). Another one, and one that has not
//! that, is sent them.
use crate::{
    damage::{Damage, Regions},
    host::{
        port::{self, Draw},
        unix::{does_for, memory_for},
    },
};
use std::{fmt::Display, mem, sync::Arc};
use x11rb::{
    connection::{Connection as _, RequestConnection, SequenceNumber},
    cookie::{Cookie, VoidCookie},
    errors::{ConnectionError, ReplyError},
    protocol::{
        shm::{self, ConnectionExt as _},
        xproto::{
            ConnectionExt as _, CreateGCAux, GetInputFocusReply, ImageFormat, ImageOrder,
            VisualClass,
        },
    },
    xcb_ffi::XCBConnection,
};
use xen_wayland_handle::Pixels;
use xen_x11_handle::Window;

/// Which bits of a pixel are red, green and blue for the software renderer.
const COLOURS: (u32, u32, u32) = (0x00ff_0000, 0x0000_ff00, 0x0000_00ff);

pub(super) struct Canvas {
    /// The connection of the renderers.
    conn: Arc<XCBConnection>,
    window: u32,
    depth: u8,
    context: u32,
    size: (u32, u32),
    room: Room,
    /// What is in there is what the window shows.
    shown: bool,
}

/// Where the pixels are.
enum Room {
    Shared(Shared),
    Sent(Vec<u32>),
}

/// Memory the server has as well.
struct Shared {
    pixels: Pixels,
    segment: shm::Seg,
    /// A question that the server answers once it has read the frame before.
    read: Option<SequenceNumber>,
}

impl Canvas {
    pub(super) fn new(window: &Window) -> Result<Self, String> {
        let conn = window.display().connection().clone();
        let setup = conn.setup();
        let mut depths = setup.roots.iter().flat_map(|root| &root.allowed_depths);
        let (depth, visual) = depths
            .find_map(|depth| {
                let mut visuals = depth.visuals.iter();
                let visual = visuals.find(|one| one.visual_id == window.visual())?;
                Some((depth.depth, visual))
            })
            .ok_or("X11: the server does not say what the colours of the window are")?;
        let order = if cfg!(target_endian = "little") {
            ImageOrder::LSB_FIRST
        } else {
            ImageOrder::MSB_FIRST
        };
        let mut formats = setup.pixmap_formats.iter();
        if ![VisualClass::TRUE_COLOR, VisualClass::DIRECT_COLOR].contains(&visual.class)
            || (visual.red_mask, visual.green_mask, visual.blue_mask) != COLOURS
            || !formats.any(|format| format.depth == depth && format.bits_per_pixel == 32)
            || setup.image_byte_order != order
        {
            return Err("X11: the screen has not 8 bits each for red, green and blue".into());
        }
        let context = conn.generate_id().map_err(failed)?;
        let quiet = CreateGCAux::new().graphics_exposures(0);
        said(conn.create_gc(context, window.id(), &quiet)).map_err(failed)?;
        Ok(Self {
            conn,
            window: window.id(),
            depth,
            context,
            size: (0, 0),
            room: Room::Sent(Vec::new()),
            shown: false,
        })
    }

    /// Has room for `count` pixels.
    fn make_room(&mut self, count: usize) {
        let there = match &self.room {
            Room::Shared(shared) => shared.pixels.count(),
            Room::Sent(pixels) => pixels.len(),
        };
        if !does_for(there, count) {
            self.leave();
            self.room = match Shared::new(&self.conn, count) {
                Some(shared) => Room::Shared(shared),
                None => Room::Sent(vec![0; count.next_power_of_two()]),
            };
        }
    }

    /// Is done with the memory. The server has it until it has read what it was told to.
    fn leave(&mut self) {
        if let Room::Shared(shared) = &mut self.room {
            if let Some(answer) = shared.answer(&self.conn) {
                answer.discard_reply_and_errors();
            }
            let _ = said(self.conn.shm_detach(shared.segment));
        }
    }

    fn show(&mut self, changed: Regions) -> Result<(), ConnectionError> {
        let (conn, (width, height)) = (&self.conn, self.size);
        for Damage([x, y, right, bottom]) in changed.clipped(width, height).parts() {
            match &self.room {
                Room::Shared(shared) => {
                    said(conn.shm_put_image(
                        self.window,
                        self.context,
                        width as u16,
                        height as u16,
                        x as u16,
                        y as u16,
                        (right - x) as u16,
                        (bottom - y) as u16,
                        x as i16,
                        y as i16,
                        self.depth,
                        ImageFormat::Z_PIXMAP.into(),
                        false,
                        shared.segment,
                        0,
                    ))?;
                }
                // Whole rows, which are there as they are sent.
                Room::Sent(pixels) => {
                    let row = width as usize;
                    let rows = &pixels[y as usize * row..bottom as usize * row];
                    let to = (self.window, self.context, self.depth);
                    send(conn, to, width, y, rows)?;
                }
            }
        }
        if let Room::Shared(shared) = &mut self.room {
            let question = conn.get_input_focus()?;
            shared.read = Some(question.sequence_number());
            // Dropped, it would say that nobody wants to hear the answer.
            mem::forget(question);
        }
        conn.flush()
    }
}

impl port::Canvas for Canvas {
    fn frame(&mut self, size: (u32, u32), draw: &mut Draw<'_>) -> Result<(), String> {
        let count = size.0 as usize * size.1 as usize;
        if self.size != size {
            self.make_room(count);
            (self.size, self.shown) = (size, false);
        }
        let pixels = match &mut self.room {
            Room::Shared(shared) => {
                if let Some(answer) = shared.answer(&self.conn) {
                    answer.reply().map_err(failed)?;
                }
                shared.pixels.draw()
            }
            Room::Sent(pixels) => pixels,
        };
        let age = u8::from(mem::take(&mut self.shown));
        let changed = draw(&mut pixels[..count], age);
        self.show(changed).map_err(failed)?;
        self.shown = true;
        Ok(())
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        self.leave();
        let _ = said(self.conn.free_gc(self.context));
        let _ = self.conn.flush();
    }
}

impl Shared {
    /// `None` where the server cannot have it: it is on another computer, or older than the request.
    fn new(conn: &XCBConnection, count: usize) -> Option<Self> {
        conn.extension_information(shm::X11_EXTENSION_NAME).ok()??;
        let pixels = memory_for(count).ok()?;
        let file = pixels.file().try_clone_to_owned().ok()?;
        let segment = conn.generate_id().ok()?;
        let asked = conn.shm_attach_fd(segment, file, true).ok()?;
        let answer: Result<(), ReplyError> = asked.check();
        answer.ok()?;
        Some(Self {
            pixels,
            segment,
            read: None,
        })
    }

    /// The answer that is still to come, if one is.
    fn answer<'a>(
        &mut self,
        conn: &'a XCBConnection,
    ) -> Option<Cookie<'a, XCBConnection, GetInputFocusReply>> {
        self.read.take().map(|read| Cookie::new(conn, read))
    }
}

/// Puts whole rows of `width` pixels into a drawable from the row `top` on, as many at a time as one request may carry.
pub(super) fn send(
    conn: &XCBConnection,
    (drawable, context, depth): (u32, u32, u8),
    width: u32,
    top: u32,
    pixels: &[u32],
) -> Result<(), ConnectionError> {
    let row = width as usize;
    let rows = (conn.maximum_request_bytes().saturating_sub(64) / (row * 4)).max(1);
    for (at, part) in pixels.chunks(row * rows).enumerate() {
        said(conn.put_image(
            ImageFormat::Z_PIXMAP,
            drawable,
            context,
            width as u16,
            (part.len() / row) as u16,
            0,
            (top as usize + at * rows) as i16,
            0,
            depth,
            bytemuck::cast_slice(part),
        ))?;
    }
    Ok(())
}

/// A request nobody wants to hear of again. The library keeps the number of any other until somebody reads the events of
/// its connection, and nobody reads those of the renderers'.
fn said(
    asked: Result<VoidCookie<'_, impl RequestConnection>, ConnectionError>,
) -> Result<(), ConnectionError> {
    asked.map(VoidCookie::ignore_error)
}

fn failed(error: impl Display) -> String {
    format!("X11: a frame of the software renderer: {error}")
}
