//! What other programs are given of what the application carries (D-0055): who asks for it, when that is answered, and
//! the files it is written to.
//!
//! A program asks through the compositor, which does not say which one it is, and may ask as soon as the pointer is
//! over it. Nor is the source told that the pointer went from one window to the next: some compositors say something
//! then, some do not, and a window can say the same. So a question that came before it was let go cannot be told from
//! one of a window that was only passed, and is answered with nothing.
//!
//! Whoever asks sends the file along that is written to. One of a kind that could hold up the loop is left to a thread.
use crate::host::{
    port,
    unix::{Bytes, Forms},
};
use rustix::{
    event::{PollFd, PollFlags, poll},
    fs::{FileType, Mode, OFlags},
    io::Errno,
    net::sockopt::set_socket_linger,
};
use std::{
    fs::File,
    io::{ErrorKind, PipeReader, PipeWriter, Write},
    ops::Deref,
    os::fd::{AsRawFd, OwnedFd},
    sync::{
        Arc, Once,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

/// How many are written to at a time that do not read as fast as it is written.
const AT_ONCE: usize = 8;
/// So much a pipe takes whole or not at all.
const WHOLE: usize = 4096;
/// So much the loop writes for one question, which is what a pipe has room for. A thread writes the rest: whoever reads
/// as fast as it is written could have the loop write all of it.
const HERE: usize = 1 << 16;
/// How many files the program has room for from the first time on that something is dragged or copied. Whoever asks for what is carried sends a file along,
/// and some hundred of these are read at a time.
const FILES: i32 = 512;

/// Has the kernel find that room now. It makes the table of open files twice as long when that is full, and in a
/// program of several threads whoever opened the file too many is held up for it, some milliseconds each time. That
/// would be the loop, while somebody asks without end and the compositor has nowhere left to put it.
pub(super) fn make_room() {
    static MADE: Once = Once::new();
    MADE.call_once(|| {
        let makes = || {
            let (end, _) = std::io::pipe().ok()?;
            rustix::io::fcntl_dupfd_cloexec(&end, FILES - 1).ok()
        };
        let _ = thread::Builder::new().name("xen room".into()).spawn(makes);
    });
}

/// What other programs are given.
pub(super) struct Gives {
    forms: Forms,
    writers: Writers,
    /// Whether something would be done with it where it is, and whether the window there takes it.
    acts: bool,
    takes: bool,
    /// Whoever asks is given it.
    open: bool,
    /// It was let go over a program that takes it, and whether somebody was given it since.
    let_go: bool,
    gave: bool,
}

impl Gives {
    pub(super) fn new(gives: Arc<port::Gives>) -> Self {
        Self {
            open: gives.early,
            forms: Forms::new(gives),
            writers: Writers::default(),
            acts: false,
            takes: false,
            let_go: false,
            gave: false,
        }
    }

    /// The types it can be asked for by, the best first.
    pub(super) fn names(&self) -> impl Iterator<Item = &'static str> {
        self.forms.names()
    }

    /// The window under the pointer answers that it would take it as this type, or as none. Which type says little: some
    /// name the last there is, whatever they ask for then.
    pub(super) fn taken(&mut self, name: Option<&str>) {
        // Not every compositor leaves the name out for nothing.
        self.takes = name.is_some_and(|name| !name.is_empty());
    }

    /// The compositor says whether anything would be done with it where it is.
    pub(super) fn acted(&mut self, acts: bool) {
        self.acts = acts;
    }

    /// Somebody asks for it by the name of a type. The file closes with what it was given, or with nothing.
    pub(super) fn asked(&mut self, name: &str, file: OwnedFd) {
        let bytes = self.open.then(|| self.forms.bytes(name)).flatten();
        self.gave |= self.let_go && bytes.is_some();
        match bytes {
            Some(bytes) => self.writers.write(bytes, file),
            None => refuse(file),
        }
    }

    /// It is let go. Returns whether that was over a program that takes it, which has it from here on.
    pub(super) fn let_go(&mut self) -> bool {
        self.let_go = self.acts && self.takes;
        self.open |= self.let_go;
        self.let_go
    }

    /// Whether somebody was given it since it was let go.
    pub(super) fn gave(&self) -> bool {
        self.gave
    }
}

/// Answers a question with nothing.
pub(super) fn refuse(file: OwnedFd) {
    // Closing a pipe holds nobody up.
    if !is_pipe(&file) {
        apart(None::<Bytes>, file);
    }
}

fn is_pipe(file: &OwnedFd) -> bool {
    let kind = rustix::fs::fstat(file).map(|stat| FileType::from_raw_mode(stat.st_mode));
    kind == Ok(FileType::Fifo)
}

/// Bytes that are there for as long as somebody writes them.
pub(super) trait Lasting: Deref<Target = [u8]> + Clone + Send + 'static {}
impl<T: Deref<Target = [u8]> + Clone + Send + 'static> Lasting for T {}

/// Writes to those who asked, and has none of them waited for: what does not fit into a pipe at once is written by a
/// thread. They end with this, whether anybody reads or not.
#[derive(Default)]
pub(super) struct Writers {
    /// What they wait for beside their own pipe: it closes when its other end does.
    gate: Option<(PipeWriter, Arc<PipeReader>)>,
}

impl Writers {
    /// Writes to the file of whoever asked, and closes it.
    pub(super) fn write(&mut self, bytes: impl Lasting, file: OwnedFd) {
        let writes = |(_, gate): &(PipeWriter, Arc<PipeReader>)| Arc::strong_count(gate) - 1;
        let busy = self.gate.as_ref().map_or(0, writes) >= AT_ONCE;
        // Nobody is given a part: it would end in the name of another file.
        if busy && bytes.len() > WHOLE {
            return refuse(file);
        }
        if !is_pipe(&file) {
            return apart(Some(bytes), file);
        }
        // Whether a write waits is said of an open file, and whoever sent this one still has it too, and could take the
        // word back at any moment. So it is opened once more.
        let own = OFlags::WRONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let name = format!("/proc/self/fd/{}", file.as_raw_fd());
        match rustix::fs::open(name, own, Mode::empty()) {
            Ok(own) => self.feed(&bytes, own.into()),
            // Nobody reads any more.
            Err(Errno::NXIO) => {}
            Err(_) => apart(Some(bytes), file),
        }
    }

    fn feed(&mut self, bytes: &impl Lasting, mut pipe: PipeWriter) {
        // What a pipe takes whole or not at all needs no thread.
        let Some(mut at) = push(&mut pipe, bytes, HERE).filter(|_| bytes.len() > WHOLE) else {
            return;
        };
        if self.gate.is_none() {
            let gate = std::io::pipe().ok();
            self.gate = gate.map(|(waits, open)| (open, Arc::new(waits)));
        }
        let Some((_, gate)) = &self.gate else { return };
        let (gate, bytes) = (gate.clone(), bytes.clone());
        let writes = thread::Builder::new().name("xen gives".into());
        // Without a thread it has the part that fitted: the same as from an application that ended.
        let _ = writes.spawn(move || {
            loop {
                let mut waits = [
                    PollFd::new(&pipe, PollFlags::OUT),
                    PollFd::new(&*gate, PollFlags::IN),
                ];
                match poll(&mut waits, None) {
                    Err(Errno::INTR) => continue,
                    Ok(_) if waits[1].revents().is_empty() => {}
                    _ => return,
                }
                match push(&mut pipe, &bytes[at..], HERE) {
                    Some(more) => at += more,
                    None => return,
                }
            }
        });
    }
}

/// Writes what the pipe takes without waiting, and no more than some `most` bytes. Returns how much that was; `None`
/// when there is nothing more to write, or nobody who reads. Lines are not cut where they need not be: whatever ends
/// early ends in a whole name.
fn push(pipe: &mut PipeWriter, bytes: &[u8], most: usize) -> Option<usize> {
    let mut at = 0;
    while at < bytes.len() {
        if at >= most {
            return Some(at);
        }
        let rest = &bytes[at..];
        let mut part = &rest[..rest.len().min(WHOLE)];
        if part.len() < rest.len()
            && let Some(end) = part.iter().rposition(|byte| *byte == b'\n')
        {
            part = &part[..=end];
        }
        match pipe.write(part) {
            Ok(0) => return None,
            Ok(more) => at += more,
            Err(error) if error.kind() == ErrorKind::WouldBlock => return Some(at),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    None
}

/// Writes to a file that is no pipe, and closes it. Either may take as long as whoever made it likes: a socket can be
/// told to linger, and a program can have a file system of its own. So a thread does both, one of a few in the whole
/// program, since nothing ends it.
fn apart(bytes: Option<impl Lasting>, file: OwnedFd) {
    static WRITING: AtomicUsize = AtomicUsize::new(0);
    struct Place;
    impl Drop for Place {
        fn drop(&mut self) {
            WRITING.fetch_sub(1, Ordering::Relaxed);
        }
    }
    let place = (WRITING.fetch_add(1, Ordering::Relaxed) < AT_ONCE, Place);
    if !place.0 {
        // With no place left it closes here. A socket does not linger then.
        let _ = set_socket_linger(&file, None);
        return;
    }
    let writes = thread::Builder::new().name("xen gives apart".into());
    let _ = writes.spawn(move || {
        let _place = place;
        let mut file = File::from(file);
        if let Some(bytes) = bytes
            && rustix::io::ioctl_fionbio(&file, false).is_ok()
        {
            let _ = file.write_all(&bytes);
        }
        drop(file);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Content;
    use std::{
        io::Read,
        net::{TcpListener, TcpStream},
        time::{Duration, Instant},
    };

    const LIST: &str = "text/uri-list";

    fn gives(files: &[&str], early: bool) -> Gives {
        let files = files.iter().map(Into::into).collect();
        let contents = vec![Content::Files(files), Content::Text("words".into())];
        Gives::new(Arc::new(port::Gives { contents, early }))
    }

    /// Asks as another program does, and returns the end it reads.
    fn ask(gives: &mut Gives, name: &str) -> PipeReader {
        let (reads, pipe) = std::io::pipe().unwrap();
        gives.asked(name, pipe.into());
        reads
    }

    fn all(mut pipe: PipeReader) -> String {
        let mut said = String::new();
        pipe.read_to_string(&mut said).unwrap();
        said
    }

    /// Whether its other end closed with nothing in it, without waiting for that.
    fn is_empty(mut pipe: &PipeReader) -> bool {
        rustix::io::ioctl_fionbio(pipe, true).unwrap();
        pipe.read(&mut [0; 1]).is_ok_and(|count| count == 0)
    }

    /// What the source hears, as it was written down from the compositors: `!` for what would be done, `=` for what
    /// is taken, `?` where a program asks.
    fn hear(gives: &mut Gives, said: &str) -> Vec<PipeReader> {
        let mut asked = Vec::new();
        for word in said.split_whitespace() {
            match word {
                "!none" => gives.acted(false),
                "!Copy" => gives.acted(true),
                "=nothing" => gives.taken(None),
                "=''" => gives.taken(Some("")),
                "=LIST" => gives.taken(Some(LIST)),
                "=T" => gives.taken(Some("text/plain")),
                "?" => asked.push(ask(gives, LIST)),
                _ => panic!("{word}"),
            }
        }
        asked
    }

    #[test]
    fn whoever_asks_is_answered_once_it_is_let_go_or_at_once_if_everybody_may() {
        let mut held = gives(&["/tmp/a b"], false);
        let asked = hear(&mut held, "? =LIST !Copy ? =LIST ?");
        assert!(asked.iter().all(is_empty), "none of them waits");
        assert!(held.let_go());
        assert!(!held.gave());
        assert_eq!(all(ask(&mut held, "text/html")), "");
        assert!(!held.gave());
        assert_eq!(all(ask(&mut held, LIST)), "file:///tmp/a%20b\r\n");
        assert!(held.gave());
        for name in ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"] {
            assert_eq!(all(ask(&mut held, name)), "words");
        }

        let mut early = gives(&["/tmp/a b"], true);
        assert_eq!(all(ask(&mut early, LIST)), "file:///tmp/a%20b\r\n");
        assert!(!early.let_go(), "nobody takes it");
        assert!(!early.gave(), "that was before");
    }

    #[test]
    fn a_window_that_would_not_have_it_gets_nothing() {
        for said in [
            "?",
            "? =LIST",
            "? !Copy",
            "? !Copy =nothing",
            "? !Copy =''",
            "? !Copy =LIST !none",
        ] {
            let mut gives = gives(&["/tmp/a"], false);
            let asked = hear(&mut gives, said);
            assert!(!gives.let_go(), "{said}");
            assert!(asked.iter().all(is_empty), "{said}");
            assert_eq!(all(ask(&mut gives, LIST)), "", "{said}");
        }
    }

    /// Heard from Mutter 51, KWin 6.7 and Weston 15 as the pointer goes from one window straight to another, or over
    /// none in between. The last two are of Weston, where a window that is left without having taken it is not heard to
    /// be left: the words are those of one that changes its mind.
    #[test]
    fn whoever_the_pointer_has_left_is_given_nothing() {
        for (first, moves) in [
            ("=LIST !Copy ?", "=nothing !none =LIST !Copy"),
            ("=LIST !Copy ?", "=nothing !none =nothing !none =LIST !Copy"),
            ("=LIST !Copy ?", "!none =nothing !none =LIST !Copy"),
            ("=LIST !Copy ?", "!none =LIST !Copy"),
            ("=LIST !Copy ?", "!none !Copy !none =LIST !Copy"),
            // Another file manager follows, or one that has not said yet that it takes it is left.
            ("=LIST !Copy ?", "!none =nothing =nothing !Copy =LIST"),
            ("? !Copy =LIST", "=nothing !none =nothing !Copy =LIST"),
            ("=nothing ?", "=nothing !Copy =LIST"),
            ("=nothing ?", "=LIST !Copy"),
            ("=nothing ?", "!Copy =LIST"),
            ("? !Copy =LIST", "!none =nothing !Copy =LIST"),
        ] {
            let mut gives = gives(&["/tmp/a"], false);
            let asked = hear(&mut gives, first);
            hear(&mut gives, moves);
            assert!(gives.let_go(), "the other takes it");
            assert!(asked.iter().all(is_empty), "{first} then {moves}");
            assert_eq!(all(ask(&mut gives, LIST)), "file:///tmp/a\r\n");
        }
    }

    /// Runs what the loop does, and says whether that came back within a second.
    fn comes_back(does: impl FnOnce() + Send + 'static) -> bool {
        let (says, done) = std::sync::mpsc::channel();
        thread::spawn(move || {
            does();
            says.send(())
        });
        done.recv_timeout(Duration::from_secs(1)).is_ok()
    }

    #[test]
    fn a_pipe_that_is_made_to_wait_again_holds_nobody_up() {
        let (_reads, mut pipe) = std::io::pipe().unwrap();
        rustix::io::ioctl_fionbio(&pipe, true).unwrap();
        while pipe.write(&[0; 4096]).is_ok() {}
        let theirs = pipe.try_clone().unwrap();
        thread::spawn(move || {
            loop {
                let _ = rustix::io::ioctl_fionbio(&theirs, false);
            }
        });
        let mut gives = gives(&["/tmp/a"], true);
        assert!(comes_back(move || {
            for _ in 0..200 {
                gives.asked(LIST, pipe.try_clone().unwrap().into());
            }
        }));
    }

    /// A socket with more on its way than its other end takes, that is told to wait for that when it closes.
    fn lingers() -> (TcpStream, TcpStream) {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut socket = TcpStream::connect(door.local_addr().unwrap()).unwrap();
        let (other, _) = door.accept().unwrap();
        socket.set_nonblocking(true).unwrap();
        while socket.write(&[0; 1 << 16]).is_ok() {}
        set_socket_linger(&socket, Some(Duration::from_secs(5))).unwrap();
        (socket, other)
    }

    /// One test for both: how many are written to at a time is counted for the whole program, and the second half has
    /// all of those places taken for as long as the sockets linger.
    #[test]
    fn what_is_no_pipe_is_written_to_as_well_and_closed_where_nobody_waits_for_it() {
        let (mut reads, socket) = std::os::unix::net::UnixStream::pair().unwrap();
        gives(&["/tmp/a b"], true).asked(LIST, socket.into());
        let mut said = String::new();
        reads.read_to_string(&mut said).unwrap();
        assert_eq!(said, "file:///tmp/a%20b\r\n");

        let sockets: Vec<_> = (0..2 * AT_ONCE).map(|_| lingers()).collect();
        let mut held = gives(&["/tmp/a"], false);
        assert!(comes_back(move || {
            for (socket, other) in sockets {
                held.asked(LIST, socket.into());
                std::mem::forget(other);
            }
        }));
    }

    #[test]
    fn no_more_is_written_at_once_than_a_pipe_holds_however_fast_it_is_read() {
        let (mut reads, mut pipe) = std::io::pipe().unwrap();
        rustix::io::ioctl_fionbio(&pipe, true).unwrap();
        thread::spawn(move || while reads.read(&mut [0; 1 << 16]).is_ok_and(|count| count > 0) {});
        let bytes = vec![b'a'; 1 << 24];
        let mut at = 0;
        while let Some(more) = push(&mut pipe, &bytes[at..], HERE) {
            assert!(more <= HERE, "{more}");
            at += more;
        }
        assert!(at > bytes.len() - 2 * HERE);
    }

    /// Many files, whose list is far longer than a pipe takes.
    fn many() -> Gives {
        let names: Vec<_> = (0..60_000)
            .map(|at| format!("/tmp/some directory/{at}"))
            .collect();
        gives(&names.iter().map(String::as_str).collect::<Vec<_>>(), true)
    }

    #[test]
    fn whoever_does_not_read_holds_nobody_up_and_few_are_written_to() {
        let mut gives = many();
        let began = Instant::now();
        let idle: Vec<_> = (0..40).map(|_| ask(&mut gives, LIST)).collect();
        assert!(began.elapsed() < Duration::from_secs(2));
        // Eight have the beginning of it, and the others nothing: no part ever stands for the whole.
        let none = idle.iter().filter(|one| is_empty(one)).count();
        assert_eq!(none, 40 - AT_ONCE);
        // What fits is given all the same, and all of it to one who reads once there is room for that.
        assert_eq!(all(ask(&mut gives, "text/plain")), "words");
        drop(idle);
        let whole = (0..200).find_map(|_| {
            thread::sleep(Duration::from_millis(10));
            Some(all(ask(&mut gives, LIST))).filter(|said| !said.is_empty())
        });
        let whole = whole.unwrap();
        assert_eq!(whole.lines().count(), 60_000);
        assert!(whole.ends_with("/some%20directory/59999\r\n"));
    }

    #[test]
    fn the_threads_end_with_it_and_what_was_read_by_then_ends_in_a_whole_name() {
        let mut gives = many();
        let slow = ask(&mut gives, LIST);
        let (_, gate) = gives.writers.gate.as_ref().unwrap();
        let gate = Arc::downgrade(gate);
        drop(gives);
        let late = Instant::now() + Duration::from_secs(5);
        while gate.strong_count() > 0 {
            assert!(Instant::now() < late, "a thread waits for nobody");
            thread::sleep(Duration::from_millis(1));
        }
        let read = all(slow);
        assert!(!read.is_empty() && read.lines().count() < 60_000);
        assert!(read.ends_with("\r\n"));
    }
}
