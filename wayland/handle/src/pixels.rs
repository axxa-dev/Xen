//! Memory two programs have at once.
use std::{
    io,
    os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd},
    ptr::{NonNull, null_mut},
};

/// Pixels this program draws and the server of the desktop shows: a file that is nowhere but in memory, which the server
/// is given by `wl_shm` or by the shared memory of X11.
#[derive(Debug)]
pub struct Pixels {
    file: OwnedFd,
    memory: NonNull<u32>,
    count: usize,
}

// SAFETY: in this program the memory is this value's alone, whichever thread has that.
unsafe impl Send for Pixels {}

impl Pixels {
    /// Memory for so many pixels, all of them zero.
    pub fn new(count: usize) -> io::Result<Self> {
        let bytes = count.checked_mul(size_of::<u32>());
        let bytes = bytes.filter(|bytes| (1..=i32::MAX as usize).contains(bytes));
        let bytes = bytes.ok_or_else(|| io::Error::other("no such number of pixels"))?;
        let file = file()?;
        // SAFETY: gives a file that is this function's a length.
        if unsafe { libc::ftruncate(file.as_raw_fd(), bytes as libc::off_t) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // The server need not fear that it is made shorter while it reads. Where that cannot be said it looks out itself.
        #[cfg(target_os = "linux")]
        // SAFETY: a question about a file that is this function's.
        unsafe {
            libc::fcntl(
                file.as_raw_fd(),
                libc::F_ADD_SEALS,
                libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL,
            )
        };
        // SAFETY: a new mapping of the whole file, where the system has room for it.
        let memory = unsafe {
            libc::mmap(
                null_mut(),
                bytes,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if memory == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let memory = NonNull::new(memory.cast()).ok_or_else(|| io::Error::other("no memory"))?;
        Ok(Self {
            file,
            memory,
            count,
        })
    }

    /// The file they are in, for the server.
    pub fn file(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }

    /// How many there are.
    pub fn count(&self) -> usize {
        self.count
    }

    /// To draw into. The server says when it has read what was drawn before; until then it would show this half done.
    pub fn draw(&mut self) -> &mut [u32] {
        // SAFETY: the mapping is that long, begins at a page and lasts as long as this value, which is borrowed: there is
        // no other reference to it in this program. A number another program wrote there is a number.
        unsafe { std::slice::from_raw_parts_mut(self.memory.as_ptr(), self.count) }
    }
}

impl Drop for Pixels {
    fn drop(&mut self) {
        // SAFETY: the mapping `new` made, which nobody has a reference to any more.
        unsafe { libc::munmap(self.memory.as_ptr().cast(), self.count * size_of::<u32>()) };
    }
}

/// A file with no name.
#[cfg(target_os = "linux")]
fn file() -> io::Result<OwnedFd> {
    use std::os::fd::FromRawFd;
    let made = |more| {
        let flags = libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING | more;
        // SAFETY: the name is a string with an end.
        let file = unsafe { libc::memfd_create(c"xen".as_ptr(), flags) };
        if file < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the system just made it for this function.
        Ok(unsafe { OwnedFd::from_raw_fd(file) })
    };
    // A system can be told to make none that could be run as a program. One older than that does not know what is said.
    made(libc::MFD_NOEXEC_SEAL).or_else(|_| made(0))
}

/// A file with no name in the directory a session keeps in memory.
#[cfg(not(target_os = "linux"))]
fn file() -> io::Result<OwnedFd> {
    use std::{
        os::unix::fs::OpenOptionsExt as _,
        sync::atomic::{AtomicU32, Ordering},
    };
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let directory = std::env::var_os("XDG_RUNTIME_DIR")
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from);
    loop {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!(".xen-{}-{number}", std::process::id()));
        let made = std::fs::File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path);
        match made {
            Ok(file) => {
                std::fs::remove_file(&path)?;
                return Ok(file.into());
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs::File, os::unix::fs::FileExt};

    #[test]
    fn what_is_drawn_is_in_the_file_the_server_has() {
        let mut pixels = Pixels::new(300 * 7).unwrap();
        assert_eq!(pixels.count(), 2100);
        assert!(pixels.draw().iter().all(|pixel| *pixel == 0));
        let theirs = File::from(pixels.file().try_clone_to_owned().unwrap());
        assert_eq!(theirs.metadata().unwrap().len(), 8400);
        pixels.draw()[1500] = 0x0102_0304;
        let mut bytes = [0; 4];
        theirs.read_exact_at(&mut bytes, 6000).unwrap();
        assert_eq!(u32::from_ne_bytes(bytes), 0x0102_0304);
        // Whoever has the file still can: it is gone with the last of the two.
        drop(pixels);
        theirs.read_exact_at(&mut bytes, 6000).unwrap();
        assert_eq!(u32::from_ne_bytes(bytes), 0x0102_0304);
        #[cfg(target_os = "linux")]
        assert!(
            theirs.set_len(4).is_err(),
            "nobody takes the end of it away"
        );
    }

    #[test]
    fn there_is_no_memory_of_no_size_or_of_more_than_a_server_takes() {
        for count in [0, usize::MAX, i32::MAX as usize / 4 + 1] {
            assert!(Pixels::new(count).is_err(), "{count}");
        }
    }
}
