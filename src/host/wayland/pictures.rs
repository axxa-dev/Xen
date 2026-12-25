//! What a surface shows that no renderer draws on Wayland: a satellite, and the picture under the pointer while something
//! is carried.
//!
//! The pixels are painted by the host and written through the file behind a shared-memory pool.
use super::State;
use std::{
    fs::File,
    io,
    os::{fd::AsFd, unix::fs::FileExt},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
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

/// The first version of a surface that is told apart how its next picture is shifted.
const OFFSET: u32 = 5;

/// The pictures of one surface: the one that is to be shown, the one that is, and the memory they are in.
#[derive(Debug, Default)]
pub(super) struct Pictures {
    buffers: Vec<Arc<Buffer>>,
    fresh: Option<Picture>,
    last: Option<Picture>,
}

/// What a surface shows, painted at `scale` in 120ths.
#[derive(Clone, Debug)]
struct Picture {
    buffer: Arc<Buffer>,
    scale: u32,
}

#[derive(Debug)]
struct Buffer {
    buffer: WlBuffer,
    file: File,
    size: (u32, u32),
    /// The compositor may read it until it lets go of it.
    busy: Arc<AtomicBool>,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

impl Pictures {
    /// Whether one waits to be shown.
    pub(super) fn waiting(&self) -> bool {
        self.fresh.is_some()
    }

    /// Writes a picture where the compositor does not read. It is the one to be shown from now on.
    pub(super) fn keep(
        &mut self,
        shm: &WlShm,
        queue: &QueueHandle<State>,
        size: (u32, u32),
        pixels: &[u32],
        scale: u32,
    ) -> io::Result<()> {
        self.fresh = None;
        let free = |buffer: &Arc<Buffer>| !buffer.busy.load(Ordering::Acquire);
        self.buffers
            .retain(|buffer| buffer.size == size || !free(buffer));
        let buffer = match self
            .buffers
            .iter()
            .find(|buffer| buffer.size == size && free(buffer))
        {
            Some(buffer) => buffer.clone(),
            None => {
                let buffer = Arc::new(Buffer::new(shm, queue, size)?);
                self.buffers.push(buffer.clone());
                buffer
            }
        };
        buffer.file.write_all_at(bytemuck::cast_slice(pixels), 0)?;
        self.fresh = Some(Picture { buffer, scale });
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
        let Some(picture) = self.fresh.take() else {
            return false;
        };
        match viewport {
            Some(viewport) => viewport.set_destination(size.0 as i32, size.1 as i32),
            None => surface.set_buffer_scale((picture.scale / 120).max(1) as i32),
        }
        let buffer = &picture.buffer;
        // A later surface is told the shift apart, and every time: KWin repeats the last it was told.
        let (x, y) = if surface.version() >= OFFSET {
            surface.offset(shift.0, shift.1);
            (0, 0)
        } else {
            shift
        };
        surface.attach(Some(&buffer.buffer), x, y);
        surface.damage_buffer(0, 0, buffer.size.0 as i32, buffer.size.1 as i32);
        buffer.busy.store(true, Ordering::Release);
        self.last = Some(picture);
        true
    }

    /// The surface is gone. The one made in its place starts with what this one showed.
    pub(super) fn start_over(&mut self) {
        if self.fresh.is_none() {
            self.fresh = self.last.take();
        }
    }
}

impl Buffer {
    fn new(shm: &WlShm, queue: &QueueHandle<State>, size: (u32, u32)) -> io::Result<Self> {
        let bytes = u64::from(size.0) * u64::from(size.1) * 4;
        let length = i32::try_from(bytes).map_err(|_| io::Error::other("larger than a pool"))?;
        let file = unnamed()?;
        file.set_len(bytes)?;
        let busy = Arc::new(AtomicBool::new(false));
        let pool = shm.create_pool(file.as_fd(), length, queue, ());
        let buffer = pool.create_buffer(
            0,
            size.0 as i32,
            size.1 as i32,
            size.0 as i32 * 4,
            Format::Argb8888,
            queue,
            busy.clone(),
        );
        pool.destroy();
        Ok(Self {
            buffer,
            file,
            size,
            busy,
        })
    }
}

/// A file with no name in the directory a session keeps in memory, which is where its Wayland socket is.
fn unnamed() -> io::Result<File> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let directory = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| io::Error::other("no XDG_RUNTIME_DIR for shared memory"))?;
    loop {
        let name = format!(
            ".xen-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = Path::new(&directory).join(name);
        match File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => {
                std::fs::remove_file(&path)?;
                return Ok(file);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

impl Dispatch<WlBuffer, Arc<AtomicBool>> for State {
    fn event(
        _: &mut Self,
        _: &WlBuffer,
        event: wl_buffer::Event,
        busy: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            busy.store(false, Ordering::Release);
        }
    }
}

delegate_noop!(State: WlShmPool);
