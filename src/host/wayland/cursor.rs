//! The pointer's shape on Wayland: named to the compositor where it draws shapes itself, and otherwise an image
//! from the person's cursor theme.

use super::State;
use crate::{Cursor, host::unix::names};
use wayland_client::{
    Connection, Proxy, QueueHandle, delegate_noop,
    globals::GlobalList,
    protocol::{wl_compositor::WlCompositor, wl_shm::WlShm, wl_surface::WlSurface},
};
use wayland_cursor::CursorTheme;
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
};

/// The compositor's name for a shape.
pub(super) fn shape(cursor: Cursor) -> Shape {
    match cursor {
        Cursor::Pointer => Shape::Pointer,
        Cursor::Text => Shape::Text,
        Cursor::Grab => Shape::Grab,
        Cursor::Grabbing => Shape::Grabbing,
        Cursor::Move => Shape::Move,
        Cursor::NotAllowed => Shape::NotAllowed,
        Cursor::Crosshair => Shape::Crosshair,
        Cursor::Wait => Shape::Wait,
        Cursor::Progress => Shape::Progress,
        Cursor::Help => Shape::Help,
        Cursor::ResizeHorizontal => Shape::EwResize,
        Cursor::ResizeVertical => Shape::NsResize,
        Cursor::ResizeFalling => Shape::NwseResize,
        Cursor::ResizeRising => Shape::NeswResize,
        // `Default`, and a shape a later scene names that this host does not know yet.
        _ => Shape::Default,
    }
}

/// Which device an image is shown for. A surface is the cursor of one kind of device only.
#[derive(Clone, Copy)]
pub(super) enum Device {
    Pointer,
    Tool,
}

/// Images from the cursor theme, for a compositor that does not draw shapes by name.
pub(super) struct Cursors {
    connection: Connection,
    shm: Option<WlShm>,
    /// The theme, with the size in pixels it was loaded at.
    theme: Option<(CursorTheme, u32)>,
    surfaces: [Option<WlSurface>; 2],
}

impl Cursors {
    pub(super) fn new(
        connection: &Connection,
        globals: &GlobalList,
        queue: &QueueHandle<State>,
    ) -> Self {
        Self {
            connection: connection.clone(),
            shm: globals.bind(queue, 1..=1, ()).ok(),
            theme: None,
            surfaces: [None, None],
        }
    }

    /// A surface showing `cursor` for a screen of `scale` 120ths, with the image's hot spot in the surface's
    /// units. `None` where the theme has no such image: the pointer then keeps the shape it has.
    pub(super) fn image(
        &mut self,
        compositor: &WlCompositor,
        queue: &QueueHandle<State>,
        device: Device,
        cursor: Cursor,
        scale: u32,
    ) -> Option<(WlSurface, i32, i32)> {
        let shm = self.shm.clone()?;
        let factor = scale.div_ceil(120).max(1);
        // The size a person set for every toolkit, and the one themes are drawn for where none is set.
        let base = std::env::var("XCURSOR_SIZE")
            .ok()
            .and_then(|size| size.parse::<u32>().ok())
            .filter(|size| (1..=512).contains(size))
            .unwrap_or(24);
        let size = base * factor;
        if self
            .theme
            .as_ref()
            .is_none_or(|(_, loaded)| *loaded != size)
        {
            self.theme = CursorTheme::load(&self.connection, shm, size)
                .ok()
                .map(|theme| (theme, size));
        }
        let (theme, _) = self.theme.as_mut()?;
        let name = names(cursor)
            .iter()
            .find(|name| theme.get_cursor(name).is_some())?;
        let image = &theme.get_cursor(name)?[0];
        let (width, height) = image.dimensions();
        let (x, y) = image.hotspot();
        let surface = self.surfaces[device as usize]
            .get_or_insert_with(|| compositor.create_surface(queue, ()));
        surface.set_buffer_scale(factor as i32);
        surface.attach(Some(image), 0, 0);
        if surface.version() >= 4 {
            surface.damage_buffer(0, 0, width as i32, height as i32);
        } else {
            surface.damage(0, 0, (width / factor) as i32, (height / factor) as i32);
        }
        surface.commit();
        Some((surface.clone(), (x / factor) as i32, (y / factor) as i32))
    }
}

delegate_noop!(State: ignore WlShm);
delegate_noop!(State: WpCursorShapeManagerV1);
delegate_noop!(State: WpCursorShapeDeviceV1);
