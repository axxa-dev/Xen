//! What the hosts of Wayland and X11 share: the pipe an application wakes the loop by, how long the loop sleeps,
//! the list of names a file manager drops, and the names a cursor theme files a shape under.

use super::port::Wait;
use crate::Cursor;
use std::{
    io::{PipeReader, PipeWriter, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// The pipe an application wakes the loop by, from any thread.
pub(super) struct Waker {
    pending: AtomicBool,
    pipe: PipeWriter,
}

impl Waker {
    /// A waker, and the end of its pipe the loop waits on.
    pub(super) fn new() -> std::io::Result<(Arc<Self>, PipeReader)> {
        let (woken, pipe) = std::io::pipe()?;
        let waker = Self {
            pending: AtomicBool::new(false),
            pipe,
        };
        Ok((Arc::new(waker), woken))
    }

    /// One byte for any number of calls the loop has not answered yet.
    pub(super) fn wake(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            let _ = (&self.pipe).write(&[1]);
        }
    }

    /// Takes the byte the loop woke on. It is cleared before the loop answers: a wake that arrives from here on
    /// writes again.
    pub(super) fn answered(&self, woken: &mut PipeReader) {
        let mut byte = [0; 1];
        let _ = woken.read(&mut byte);
        self.pending.store(false, Ordering::Release);
    }
}

/// How long to sleep, in the unit `poll` takes: to the earlier of the host's deadline and one of the system's own,
/// such as a held key's next repeat.
pub(super) fn timeout(wait: Wait, other: Option<Instant>, now: Instant) -> Option<Duration> {
    let host = match wait {
        Wait::Poll => return Some(Duration::ZERO),
        Wait::Until(at) => Some(at),
        Wait::Event => None,
    };
    [host, other]
        .into_iter()
        .flatten()
        .min()
        .map(|at| at.saturating_duration_since(now))
}

/// The local files a dropped list names. A file manager sends one name to a line, as a URI; a line that begins
/// with `#` is a remark.
pub(super) fn listed(list: &[u8]) -> Vec<std::path::PathBuf> {
    String::from_utf8_lossy(list)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(crate::file_uri_path)
        .collect()
}

/// The names a cursor theme may file a shape under: the one style sheets use, then the older ones.
pub(super) fn names(cursor: Cursor) -> &'static [&'static str] {
    match cursor {
        Cursor::Pointer => &["pointer", "hand2", "hand1"],
        Cursor::Text => &["text", "xterm"],
        Cursor::Grab => &["grab", "openhand"],
        Cursor::Grabbing => &["grabbing", "closedhand"],
        Cursor::Move => &["move", "fleur", "all-scroll"],
        Cursor::NotAllowed => &["not-allowed", "crossed_circle"],
        Cursor::Crosshair => &["crosshair", "cross"],
        Cursor::Wait => &["wait", "watch"],
        Cursor::Progress => &["progress", "left_ptr_watch"],
        Cursor::Help => &["help", "question_arrow"],
        Cursor::ResizeHorizontal => &["ew-resize", "sb_h_double_arrow"],
        Cursor::ResizeVertical => &["ns-resize", "sb_v_double_arrow"],
        Cursor::ResizeFalling => &["nwse-resize", "size_fdiag"],
        Cursor::ResizeRising => &["nesw-resize", "size_bdiag"],
        _ => &["default", "left_ptr"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loop_sleeps_to_the_nearest_deadline_and_for_ever_at_rest() {
        let now = Instant::now();
        let soon = now + Duration::from_millis(40);
        let later = now + Duration::from_millis(900);
        assert_eq!(timeout(Wait::Event, None, now), None);
        assert_eq!(timeout(Wait::Poll, Some(later), now), Some(Duration::ZERO));
        assert_eq!(
            timeout(Wait::Until(later), Some(soon), now),
            Some(Duration::from_millis(40))
        );
        assert_eq!(
            timeout(Wait::Event, Some(soon), now),
            Some(Duration::from_millis(40))
        );
        // A deadline already behind is no sleep at all, not a negative one.
        assert_eq!(timeout(Wait::Until(now), None, later), Some(Duration::ZERO));
    }

    #[test]
    fn a_dropped_list_names_local_files_one_to_a_line() {
        let list = b"# from a file manager\r\nfile:///tmp/a%20b.txt\r\n\r\nhttps://example.org/c\r\nfile:///tmp/d\n";
        assert_eq!(
            listed(list),
            [
                std::path::PathBuf::from("/tmp/a b.txt"),
                std::path::PathBuf::from("/tmp/d")
            ]
        );
        assert!(listed(b"").is_empty());
    }

    #[test]
    fn any_number_of_wakes_is_one_byte_until_the_loop_answers() {
        let (waker, mut woken) = Waker::new().unwrap();
        waker.wake();
        waker.wake();
        waker.answered(&mut woken);
        waker.wake();
        drop(waker);
        let mut rest = Vec::new();
        woken.read_to_end(&mut rest).unwrap();
        assert_eq!(
            rest,
            [1],
            "two wakes were one byte, and the wake after the answer wrote again"
        );
    }
}
