//! What two applications of one person talk through: a door, a handshake, a sealed line, and a way for the person to know
//! who is there. Nothing here knows what is said.
mod line;
pub(crate) mod pair;
mod place;
mod shake;

pub(crate) use line::{Ear, Heard, Line};
#[cfg(test)]
pub(crate) use place::Process;
pub(crate) use place::{Bell, Door, Notice, Peer, Place, Sign, peer};
pub(crate) use shake::{Errand, Met, answer, call};
/// What is there before a handshake.
pub(crate) type Stream = std::os::unix::net::UnixStream;

/// Hangs up on somebody from elsewhere than where it is listened to.
pub(crate) struct End(Stream);

impl End {
    pub fn of(stream: &Stream) -> Option<Self> {
        stream.try_clone().ok().map(Self)
    }
    pub fn hang_up(&self) {
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

/// Why a line is over, or never was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lost {
    /// The other end is gone.
    Gone,
    /// It said what cannot be read, or what may not be said.
    Broken,
    /// It was silent for too long.
    Late,
    /// It is nobody that is known.
    Unknown,
    /// It speaks another version of the handshake.
    Version,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{Id, Key, secret::Secret};
    use std::{
        os::unix::net::UnixStream,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU32, Ordering},
        time::{Duration, Instant},
    };

    /// A directory of one test's own, that nobody else may enter.
    pub struct Private(PathBuf);

    impl Private {
        pub fn new() -> Self {
            use std::os::unix::fs::DirBuilderExt;
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let own = format!(
                "xl-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let path = std::env::temp_dir().join(own);
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(&path)
                .unwrap();
            Self(path)
        }
        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Private {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// What the system says of this very process.
    pub fn this_process() -> Peer {
        let (here, _there) = UnixStream::pair().unwrap();
        peer(&here).unwrap()
    }

    /// Some process, and another for another number.
    pub fn process(number: u64) -> Process {
        Process::made_up(number)
    }

    /// Both ends of a line, and its mark.
    pub fn lines() -> (Line, Line, [u8; 32]) {
        let (here, there) = UnixStream::pair().unwrap();
        let late = Instant::now() + Duration::from_secs(5);
        let id = Id::new("org.example.home").unwrap();
        let ((caller, own), (called, key)) = (Secret::new().unwrap(), Secret::new().unwrap());
        std::thread::scope(|scope| {
            let id = &id;
            let answered = scope
                .spawn(move || answer(there, late, &called, id, |key: &Key| *key == own, || false));
            let here = call(here, late, &caller, id, Some(&key)).unwrap();
            let there = answered.join().unwrap().unwrap();
            assert_eq!(here.mark, there.mark);
            (here.line, there.line, here.mark)
        })
    }
}
