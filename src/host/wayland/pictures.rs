//! What a surface shows that no graphics driver draws on Wayland: a window of the software renderer, the bar of the frame
//! this host paints, a satellite, and the picture under the pointer while something is carried.
//!
//! The compositor reads the pixels by itself, out of memory it has as well as this program.
use super::State;
use crate::{
    damage::{Damage, Regions},
    host::{
        port::{self, Draw},
        unix::{does_for, memory_for},
    },
    raster::cut_corners,
};
use std::{
    io,
    os::fd::AsFd,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering::Relaxed},
    },
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop,
    protocol::{
        wl_buffer::{self, WlBuffer},
        wl_shm::{Format, WlShm},
        wl_shm_pool::WlShmPool,
        wl_surface::WlSurface,
    },
};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use xen_wayland_handle::{Pixels, Surface};

/// The first version of a surface that is told in the pixels of its picture where that changed.
const DAMAGE: u32 = 4;
/// The first version of a surface that is told apart how its next picture is shifted.
const OFFSET: u32 = 5;
/// The oldest picture that is kept, in frames: whoever draws remembers no more of what changed since.
const OLDEST: u8 = 3;

/// What the software renderer draws a window into, and the bar of its frame.
pub(super) struct Canvas {
    surface: Arc<Surface>,
    shm: WlShm,
    queue: QueueHandle<State>,
    format: Format,
    buffers: Buffers,
    /// The surface shows something that was not painted into these: what a graphics driver drew, if that did before.
    pub(super) follows: bool,
}

impl Canvas {
    /// `clear` is whether the alpha of a pixel says how much is seen of what lies behind `surface`.
    pub(super) fn new(
        surface: &Arc<Surface>,
        shm: Option<&WlShm>,
        queue: &QueueHandle<State>,
        clear: bool,
    ) -> Result<Self, String> {
        Ok(Self {
            surface: surface.clone(),
            shm: shm.ok_or("Wayland: the compositor has no wl_shm")?.clone(),
            queue: queue.clone(),
            format: if clear {
                Format::Argb8888
            } else {
                Format::Xrgb8888
            },
            buffers: Buffers::default(),
            follows: false,
        })
    }
}

impl port::Canvas for Canvas {
    fn frame(&mut self, size: (u32, u32), draw: &mut Draw<'_>) -> Result<(), String> {
        let first = self.buffers.0.is_empty();
        let (buffer, age) = (self.buffers)
            .next(&self.shm, &self.queue, self.format, size)
            .map_err(|error| format!("Wayland: memory for a frame: {error}"))?;
        let changed = draw(buffer.picture(), age);
        let surface = self.surface.wl();
        // A compositor may keep the texture of the picture before for one that is as large, and what a driver drew has
        // one of another kind.
        if self.follows {
            // KWin (6.7) and COSMIC (1.12) keep it in any format. If alpha counts there it does for these pixels as well,
            // though it is nobody's word in a window that is not seen through.
            if self.format == Format::Xrgb8888 {
                for region in changed.0 {
                    cut_corners(buffer.picture(), size.0, size.1, region, [0.; 4]);
                }
            }
            // Mutter (51.2) keeps it in the same format, also if it is the driver's own, and there a picture that is new
            // in all of it is never seen. In the other format it gets another. That one nobody sees: the picture as it is
            // meant to be follows at once.
            if first {
                buffer.show_once(surface, other(self.format));
                surface.commit();
            }
        }
        self.buffers.show(surface, (0, 0), changed);
        surface.commit();
        Ok(())
    }
}

/// The other one of the two formats that every compositor reads.
fn other(format: Format) -> Format {
    match format {
        Format::Argb8888 => Format::Xrgb8888,
        _ => Format::Argb8888,
    }
}

/// The pictures of one surface that are painted elsewhere: the one that is to be shown, or that is.
#[derive(Debug, Default)]
pub(super) struct Pictures {
    buffers: Buffers,
    /// What the first of them was painted at, in 120ths, if there is anything in it.
    scale: Option<u32>,
    /// The surface has yet to be given it.
    waiting: bool,
}

impl Pictures {
    /// Whether one waits to be shown.
    pub(super) fn waiting(&self) -> bool {
        self.waiting
    }

    /// Keeps a picture. It is the one to be shown from now on.
    pub(super) fn keep(
        &mut self,
        shm: &WlShm,
        queue: &QueueHandle<State>,
        size: (u32, u32),
        pixels: &[u32],
        scale: u32,
    ) -> io::Result<()> {
        (self.scale, self.waiting) = (None, false);
        let (buffer, _) = self.buffers.next(shm, queue, Format::Argb8888, size)?;
        buffer.picture().copy_from_slice(pixels);
        (self.scale, self.waiting) = (Some(scale), true);
        Ok(())
    }

    /// Gives the one that waits to `surface`, to be shown with its next commit, as large as `size` logical units and
    /// `shift`ed from where the one before it is. Returns whether there was one.
    pub(super) fn give(
        &mut self,
        surface: &WlSurface,
        viewport: Option<&WpViewport>,
        size: (u32, u32),
        shift: (i32, i32),
    ) -> bool {
        let Some(scale) = self.scale.filter(|_| self.waiting) else {
            return false;
        };
        self.waiting = false;
        match viewport {
            Some(viewport) => viewport.set_destination(size.0 as i32, size.1 as i32),
            None => surface.set_buffer_scale((scale / 120).max(1) as i32),
        }
        // A later surface is told the shift apart, and every time: KWin repeats the last it was told.
        let shift = if surface.version() >= OFFSET {
            surface.offset(shift.0, shift.1);
            (0, 0)
        } else {
            shift
        };
        self.buffers.show(surface, shift, Regions::FULL);
        true
    }

    /// Takes the picture from `surface` with its next commit. It waits to be shown there again, where it was.
    pub(super) fn withdraw(&mut self, surface: &WlSurface) {
        if surface.version() >= OFFSET {
            surface.offset(0, 0);
        }
        surface.attach(None, 0, 0);
        self.start_over();
    }

    /// The surface is gone. The one made in its place starts with what this one showed.
    pub(super) fn start_over(&mut self) {
        self.waiting = self.scale.is_some();
    }
}

/// The memory of one surface: what it shows is in the first, or will be.
#[derive(Debug, Default)]
struct Buffers(Vec<Buffer>);

impl Buffers {
    /// Where the next picture goes, and how many frames ago the surface showed what is in there; 0 is that it never did.
    /// The compositor does not read it. If that is true of more than one it is what was shown last.
    fn next(
        &mut self,
        shm: &WlShm,
        queue: &QueueHandle<State>,
        format: Format,
        size: (u32, u32),
    ) -> io::Result<(&mut Buffer, u8)> {
        let count = size.0 as usize * size.1 as usize;
        self.0.retain(|one| {
            one.is_read() || one.age <= OLDEST && does_for(one.pixels.count(), count)
        });
        let unread = self.0.iter().enumerate().filter(|(_, one)| !one.is_read());
        let last = unread.min_by_key(|(_, one)| match one.age {
            age @ 1.. if one.size == size => age,
            _ => u8::MAX,
        });
        let at = match last.map(|(at, _)| at) {
            Some(at) => at,
            None => {
                self.0.push(Buffer::new(shm, queue, format, size)?);
                self.0.len() - 1
            }
        };
        self.0.swap(0, at);
        let buffer = &mut self.0[0];
        // Its memory does for this size as well.
        if buffer.size != size {
            buffer.renew(size);
            buffer.age = 0;
        }
        // Until it is shown nobody ever saw what is drawn there now.
        let age = std::mem::take(&mut buffer.age);
        Ok((buffer, age))
    }

    /// `surface` shows the first with its next commit, `shift`ed from what it shows now. It is not as that is where it
    /// `changed`.
    fn show(&mut self, surface: &WlSurface, shift: (i32, i32), changed: Regions) {
        for one in self.0.iter_mut().filter(|one| one.age > 0) {
            one.age = one.age.saturating_add(1);
        }
        let Some(buffer) = self.0.first_mut() else {
            return;
        };
        // Another surface still shows it. Of a picture that two were given nobody hears when either let go of it.
        if buffer.is_read() {
            buffer.renew(buffer.size);
        }
        buffer.age = 1;
        buffer.held.store(READ, Relaxed);
        surface.attach(Some(&buffer.buffer), shift.0, shift.1);
        if surface.version() < DAMAGE {
            surface.damage(0, 0, i32::MAX, i32::MAX);
            return;
        }
        for Damage([x, y, right, bottom]) in changed.clipped(buffer.size.0, buffer.size.1).parts() {
            let (width, height) = (right - x, bottom - y);
            surface.damage_buffer(x as i32, y as i32, width as i32, height as i32);
        }
    }
}

/// Memory the compositor has as well, and the picture that is in it.
#[derive(Debug)]
struct Buffer {
    pixels: Pixels,
    pool: WlShmPool,
    queue: QueueHandle<State>,
    format: Format,
    buffer: WlBuffer,
    size: (u32, u32),
    /// How many frames ago the surface began to show it; 0 is that it never did.
    age: u8,
    held: Arc<Held>,
}

/// What the compositor has of a picture. It is told apart from what the program has, which may end first.
type Held = AtomicU8;
/// The compositor does not read it.
const LET_GO: u8 = 0;
/// It may read it until it says that it does not any more.
const READ: u8 = 1;
/// The same, and the program is done with it: the surface goes on showing it until it is given another.
const LEFT: u8 = 2;

impl Buffer {
    fn new(
        shm: &WlShm,
        queue: &QueueHandle<State>,
        format: Format,
        size: (u32, u32),
    ) -> io::Result<Self> {
        let pixels = memory_for(size.0 as usize * size.1 as usize)?;
        // It is no longer than that: `Pixels` sees to it.
        let bytes = (pixels.count() * size_of::<u32>()) as i32;
        let pool = shm.create_pool(pixels.file().as_fd(), bytes, queue, ());
        let (buffer, held) = picture(&pool, queue, format, size);
        Ok(Self {
            pixels,
            pool,
            queue: queue.clone(),
            format,
            buffer,
            size,
            age: 0,
            held,
        })
    }

    /// Has its memory be another picture, of `size`, which the compositor lets go of by itself.
    fn renew(&mut self, size: (u32, u32)) {
        self.leave();
        (self.buffer, self.held) = picture(&self.pool, &self.queue, self.format, size);
        self.size = size;
    }

    /// Has `surface` show it with its next commit, until the one after that, as if it were in this `format`.
    fn show_once(&self, surface: &WlSurface, format: Format) {
        let (buffer, held) = picture(&self.pool, &self.queue, format, self.size);
        held.store(LEFT, Relaxed);
        surface.attach(Some(&buffer), 0, 0);
        surface.damage(0, 0, i32::MAX, i32::MAX);
    }

    /// Is done with the picture. To destroy what a surface shows is to say that it may show anything: the one who hears that
    /// it was let go of does it then.
    fn leave(&self) {
        if self.held.swap(LEFT, Relaxed) == LET_GO {
            self.buffer.destroy();
        }
    }

    fn picture(&mut self) -> &mut [u32] {
        let count = self.size.0 as usize * self.size.1 as usize;
        &mut self.pixels.draw()[..count]
    }

    fn is_read(&self) -> bool {
        self.held.load(Relaxed) != LET_GO
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.leave();
        self.pool.destroy();
    }
}

fn picture(
    pool: &WlShmPool,
    queue: &QueueHandle<State>,
    format: Format,
    (width, height): (u32, u32),
) -> (WlBuffer, Arc<Held>) {
    let (width, height, held) = (width as i32, height as i32, Arc::default());
    let told = Arc::clone(&held);
    let buffer = pool.create_buffer(0, width, height, width * 4, format, queue, told);
    (buffer, held)
}

impl Dispatch<WlBuffer, Arc<Held>> for State {
    fn event(
        _: &mut Self,
        buffer: &WlBuffer,
        event: wl_buffer::Event,
        held: &Arc<Held>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event
            && held.swap(LET_GO, Relaxed) == LEFT
        {
            buffer.destroy();
        }
    }
}

delegate_noop!(State: WlShmPool);
