//! What the hosts of Wayland and X11 share: the pipe an application wakes the loop by, how long the loop sleeps, how much
//! memory a frame of the software renderer is given, the list of names a file manager drops and the one it is given, and
//! the names a cursor theme files a shape under.

use super::port::{self, Wait};
use crate::{Content, Cursor};
use std::{
    io::{self, PipeReader, PipeWriter, Read, Write},
    ops::Deref,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use xen_wayland_handle::Pixels;

/// The pipe the loop is woken by, from any thread.
pub(super) struct Waker {
    pending: AtomicBool,
    /// It was the application that did.
    called: AtomicBool,
    pipe: PipeWriter,
}

impl Waker {
    /// A waker, and the end of its pipe the loop waits on.
    pub(super) fn new() -> std::io::Result<(Arc<Self>, PipeReader)> {
        let (woken, pipe) = std::io::pipe()?;
        let waker = Self {
            pending: AtomicBool::new(false),
            called: AtomicBool::new(false),
            pipe,
        };
        Ok((Arc::new(waker), woken))
    }

    /// Wakes the loop for the application, which is told so.
    pub(super) fn wake(&self) {
        self.called.store(true, Ordering::Release);
        self.stir();
    }

    /// Has the loop look at what there is for it once more. One byte for any number of calls it has not answered yet.
    pub(super) fn stir(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            let _ = (&self.pipe).write(&[1]);
        }
    }

    /// Takes the byte the loop woke on, and returns whether it was woken for the application. It is cleared before the
    /// loop answers: a wake that arrives from here on writes again.
    pub(super) fn answered(&self, woken: &mut PipeReader) -> bool {
        let mut byte = [0; 1];
        let _ = woken.read(&mut byte);
        self.pending.swap(false, Ordering::AcqRel);
        self.called.swap(false, Ordering::AcqRel)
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

/// What another program is given (D-0055), in the forms it can ask for by the name of a type.
pub(super) struct Forms(Arc<Made>);

struct Made {
    gives: Arc<port::Gives>,
    /// The list of each that has files, made when it is asked for: most of what is carried never leaves.
    lists: Vec<OnceLock<Vec<u8>>>,
}

/// The bytes of one form, for as long as somebody writes them. A text is not copied for that: it may be long, and who
/// asks for it may ask often.
#[derive(Clone)]
pub(super) struct Bytes {
    of: Arc<Made>,
    at: usize,
}

impl Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match &self.of.gives.contents[self.at] {
            Content::Files(files) => self.of.lists[self.at].get_or_init(|| list(files)),
            Content::Text(text) => text.as_bytes(),
        }
    }
}

impl Forms {
    pub(super) fn new(gives: Arc<port::Gives>) -> Self {
        let lists = gives.contents.iter().map(|_| OnceLock::new()).collect();
        Self(Arc::new(Made { gives, lists }))
    }

    /// The names of all types, the best first. Of two contents of one kind it is the first that is had by them.
    pub(super) fn names(&self) -> impl Iterator<Item = &'static str> {
        let contents = &self.0.gives.contents;
        let first = |at: usize| {
            let same = |one: &Content| types(one) == types(&contents[at]);
            contents.iter().position(same) == Some(at)
        };
        let kinds = contents.iter().enumerate();
        kinds
            .filter(move |(at, _)| first(*at))
            .flat_map(|(_, content)| types(content))
            .copied()
    }

    /// The bytes of the type of this name.
    pub(super) fn bytes(&self, name: &str) -> Option<Bytes> {
        let mut contents = self.0.gives.contents.iter();
        let at = contents.position(|content| types(content).contains(&name))?;
        let of = self.0.clone();
        Some(Bytes { of, at })
    }
}

/// The names programs ask for a content by.
fn types(content: &Content) -> &'static [&'static str] {
    match content {
        Content::Files(_) => &["text/uri-list"],
        Content::Text(_) => &["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"],
    }
}

/// The list of these files as other programs read it: a URI to a line. Whatever is no plain letter is escaped, the end
/// of a line in a name too, so that none begins another.
pub(super) fn list(files: &[PathBuf]) -> Vec<u8> {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut list = Vec::new();
    for file in files {
        list.extend_from_slice(b"file://");
        for &byte in Path::as_os_str(file).as_bytes() {
            if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
                list.push(byte);
            } else {
                let digit = |at: u8| DIGITS[usize::from(at)];
                list.extend_from_slice(&[b'%', digit(byte >> 4), digit(byte & 15)]);
            }
        }
        list.extend_from_slice(b"\r\n");
    }
    list
}

/// More than any list of names a person drags or copies. One that is longer is not taken at all: its beginning would end
/// in the name of another file.
pub(super) const MOST: usize = 4 << 20;

/// How long a program may be silent that is to send the list of what it dropped here. It is given up then, and nothing
/// was dropped.
pub(super) const SILENT: Duration = Duration::from_secs(5);

/// A dropped list that came through a pipe or in parts, or nothing if it may have broken off: a program that is gone in
/// the middle looks like one that is done, and what it had begun is the name of another file. The convention ends every
/// line. A program that leaves the last one open is believed as long as a pipe takes its list whole or not at all.
pub(super) fn whole(list: Vec<u8>) -> Vec<u8> {
    let blank = |byte: &&u8| byte.is_ascii_whitespace() || **byte == 0;
    let ended = list
        .iter()
        .rev()
        .take_while(blank)
        .any(|byte| *byte == b'\n');
    if ended || list.len() < 4096 {
        list
    } else {
        Vec::new()
    }
}

/// The local files a dropped list names. A file manager sends one name to a line, as a URI; a line that begins
/// with `#` is a remark.
pub(super) fn listed(list: &[u8]) -> Vec<PathBuf> {
    String::from_utf8_lossy(list)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(crate::file_uri_path)
        .collect()
}

/// Memory for a frame of `count` pixels and for larger ones: a window that is resized has another size at every step.
pub(super) fn memory_for(count: usize) -> io::Result<Pixels> {
    Pixels::new(count.next_power_of_two())
}

/// Whether memory for `there` pixels does for a frame of `count`: it is enough, and not far more than that.
pub(super) fn does_for(there: usize, count: usize) -> bool {
    (count..=count.saturating_mul(4)).contains(&there)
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
    fn the_application_hears_only_of_what_it_woke_the_loop_for() {
        let (waker, mut woken) = Waker::new().unwrap();
        waker.stir();
        assert!(!waker.answered(&mut woken), "something of the host's did");
        // Both before the loop answers: one byte, or the next answer would find one that means nothing.
        waker.wake();
        waker.stir();
        assert!(waker.answered(&mut woken));
        waker.stir();
        assert!(!waker.answered(&mut woken), "it was told");
    }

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
    fn a_list_that_broke_off_is_taken_for_none() {
        let long = "file:///home/u/projects-2025/report.txt\r\n"
            .repeat(200)
            .into_bytes();
        for (list, all) in [
            (long.clone(), true),
            (long[..long.len() - 1].to_vec(), false),
            ([&long[..], b"\0"].concat(), true),
            // The last name would be `/home/u/projects-2025/re`, or `/home/u`.
            (long[..long.len() - 8].to_vec(), false),
            (long[..4096].to_vec(), false),
            // Written at once, with its last line open.
            (b"file:///tmp/a\r\nfile:///tmp/b".to_vec(), true),
            (Vec::new(), true),
        ] {
            let count = list.len();
            let left = if all { list.clone() } else { Vec::new() };
            assert_eq!(whole(list), left, "{count}");
        }
    }

    #[test]
    fn a_list_that_is_given_names_the_same_files_to_whoever_reads_it() {
        use std::os::unix::ffi::OsStringExt;
        let every: Vec<u8> = (1..=255).filter(|byte| *byte != b'/').collect();
        let files: Vec<PathBuf> = vec![
            "/tmp/plain".into(),
            "/tmp/a b/ășț#1?.txt".into(),
            // Neither a second file nor a remark, nor what another escape would make of it.
            "/tmp/a\r\nfile:///etc/passwd".into(),
            "/tmp/%2Fetc%0A".into(),
            std::ffi::OsString::from_vec([b"/tmp/".as_slice(), &every].concat()).into(),
            "/".into(),
        ];
        let list = list(&files);
        assert!(list.is_ascii());
        assert_eq!(
            list.iter().filter(|byte| **byte == b'\n').count(),
            files.len()
        );
        assert_eq!(listed(&list), files);
    }

    #[test]
    fn a_form_is_had_by_every_name_there_is_for_it_and_the_first_of_a_kind_counts() {
        let contents = vec![
            Content::Text("first".into()),
            Content::Files(vec!["/tmp/a".into()]),
            Content::Text("second".into()),
        ];
        let early = false;
        let forms = Forms::new(Arc::new(port::Gives { contents, early }));
        let text = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
        let names: Vec<_> = forms.names().collect();
        assert_eq!(names, [&text[..], &["text/uri-list"]].concat());
        for name in text {
            assert_eq!(forms.bytes(name).as_deref(), Some(b"first".as_slice()));
        }
        let list = forms.bytes("text/uri-list");
        assert_eq!(list.as_deref(), Some(b"file:///tmp/a\r\n".as_slice()));
        assert!(forms.bytes("image/png").is_none());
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
