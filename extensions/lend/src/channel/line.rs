//! A sealed line between two applications: whole messages, in order, that nobody else can read, change, repeat or add.
//!
//! One thread listens on it and sleeps meanwhile. Any thread may speak: what the system takes at once is gone when
//! [`Line::say`] returns, and the rest leaves with the thread that listens, so that nobody ever waits for the other
//! side.
use super::Lost;
use nix::{
    errno::Errno,
    poll::{PollFd, PollFlags, PollTimeout, poll},
    sys::{
        eventfd::{EfdFlags, EventFd},
        socket::{MsgFlags, send},
    },
};
use snow::StatelessTransportState;
use std::{
    io::{ErrorKind, Read},
    os::{
        fd::{AsFd, AsRawFd},
        unix::net::UnixStream,
    },
    sync::{Mutex, MutexGuard, PoisonError},
    time::Instant,
};

/// The most a sealed part can have, and what its seal adds.
const PART: usize = 65_535;
const SEAL: usize = 16;
/// What stands before a part, for everybody to read: its length, and whether the message goes on after it. The seal
/// covers both.
const HEAD: usize = 3;
/// What may wait to be sent, besides what may be said at once. Whoever does not read this much is gone.
const WAITING: usize = 96 << 20;

pub(crate) struct Line {
    stream: UnixStream,
    noise: StatelessTransportState,
    out: Mutex<Out>,
    /// Ends the sleep of the thread that listens.
    poke: EventFd,
}

/// What was said and has not left.
#[derive(Default)]
struct Out {
    /// How much of it there may be.
    most: usize,
    /// The number of the next part. No two parts of a line have the same.
    next: u64,
    sealed: Vec<u8>,
    sent: usize,
    /// A part of a message that comes in pieces, for its memory.
    gathered: Vec<u8>,
    lost: bool,
}

/// What the thread that listens has of the message under way.
pub(crate) struct Ear {
    next: u64,
    raw: Vec<u8>,
    /// Where what was not opened yet begins in it, and where it ends.
    from: usize,
    to: usize,
    /// The message, once it is whole.
    pub message: Vec<u8>,
    whole: bool,
    /// The longest one that is listened to.
    longest: usize,
}

/// Why [`Line::listen`] returned.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// [`Ear::message`] is whole.
    Message,
    /// Another thread has something to tell this one.
    Poke,
    /// Something had to wait until the other side read what came before it, and nothing waits any more.
    Left,
    /// It is as late as it was asked to be.
    Late,
}

impl Ear {
    pub fn new(longest: usize) -> Self {
        Self {
            next: 0,
            raw: Vec::new(),
            from: 0,
            to: 0,
            message: Vec::new(),
            whole: false,
            longest,
        }
    }

    /// Opens the next part if all of it is here. Returns whether it was.
    fn open(&mut self, noise: &StatelessTransportState) -> Result<bool, Lost> {
        let here = &self.raw[self.from..self.to];
        let Some((&[low, high, on], here)) = here.split_first_chunk::<HEAD>() else {
            return Ok(false);
        };
        let length = usize::from(u16::from_le_bytes([low, high]));
        // A part of a message that goes on has something in it: nobody is kept busy with nothing.
        if length < SEAL + usize::from(on != 0) || on > 1 {
            return Err(Lost::Broken);
        }
        let Some(sealed) = here.get(..length) else {
            return Ok(false);
        };
        let start = self.message.len();
        if start + length - SEAL > self.longest {
            return Err(Lost::Broken);
        }
        self.message.resize(start + length - SEAL, 0);
        noise
            .read_message_with_additional_data(self.next, &[on], sealed, &mut self.message[start..])
            .map_err(|_| Lost::Broken)?;
        self.next += 1;
        self.from += HEAD + length;
        if self.from == self.to {
            (self.from, self.to) = (0, 0);
        }
        self.whole = on == 0;
        Ok(true)
    }

    /// Reads what is there. Returns whether there was anything.
    fn read(&mut self, stream: &UnixStream) -> Result<bool, Lost> {
        if self.raw.is_empty() {
            self.raw.resize(2 * (HEAD + PART), 0);
        }
        // There is always room for a whole part behind what is left of one.
        if self.raw.len() - self.from < HEAD + PART {
            self.raw.copy_within(self.from..self.to, 0);
            (self.from, self.to) = (0, self.to - self.from);
        }
        let mut stream = stream;
        match stream.read(&mut self.raw[self.to..]) {
            Ok(0) => Err(Lost::Gone),
            Ok(count) => {
                self.to += count;
                Ok(true)
            }
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
            {
                Ok(false)
            }
            Err(_) => Err(Lost::Gone),
        }
    }
}

impl Line {
    /// `stream` does not block, and has carried all of the handshake and nothing after it.
    pub fn new(stream: UnixStream, noise: StatelessTransportState) -> Result<Self, Lost> {
        let poke = EventFd::from_value_and_flags(0, EfdFlags::EFD_CLOEXEC | EfdFlags::EFD_NONBLOCK);
        Ok(Self {
            stream,
            noise,
            out: Mutex::new(Out {
                most: WAITING,
                ..Out::default()
            }),
            poke: poke.map_err(|_| Lost::Gone)?,
        })
    }

    fn out(&self) -> MutexGuard<'_, Out> {
        self.out.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// So many bytes may be said at once, whether the other side reads them or not.
    pub fn allow(&self, bytes: usize) {
        self.out().most = WAITING.saturating_add(bytes);
    }

    /// Whether something that was said waits for the other side to read what came before it.
    pub fn waits(&self) -> bool {
        self.out().waits()
    }

    /// Has the thread that listens look up.
    pub fn poke(&self) {
        // It fails only if it was done so often that the thread looks up anyway.
        let _ = self.poke.write(1);
    }

    /// Sends a message, or as much of it as the system takes now.
    pub fn say(&self, message: &[u8]) -> Result<(), Lost> {
        self.say_all(&[message])
    }

    /// Sends what these are one after the other, as one message.
    pub fn say_all(&self, message: &[&[u8]]) -> Result<(), Lost> {
        let mut out = self.out();
        let waited = out.waits();
        let mut left: usize = message.iter().map(|piece| piece.len()).sum();
        let mut pieces = message.iter().copied();
        let mut piece = pieces.next().unwrap_or_default();
        let mut gathered = std::mem::take(&mut out.gathered);
        loop {
            let length = left.min(PART - SEAL);
            left -= length;
            while piece.is_empty() && length > 0 {
                piece = pieces.next().unwrap_or_default();
            }
            // What lies in one piece is sealed from there.
            let part = if let Some((part, rest)) = piece.split_at_checked(length) {
                piece = rest;
                part
            } else {
                gathered.clear();
                while gathered.len() < length {
                    let (some, rest) = piece.split_at(piece.len().min(length - gathered.len()));
                    gathered.extend_from_slice(some);
                    piece = rest;
                    if piece.is_empty() && gathered.len() < length {
                        piece = pieces.next().unwrap_or_default();
                    }
                }
                &gathered
            };
            out.seal(&self.noise, part, left > 0)?;
            // The other side opens the first part of a long message while the next is sealed.
            out.leave(&self.stream)?;
            if left == 0 {
                break;
            }
        }
        out.gathered = gathered;
        // The thread that listens sends what waits. It may not have found out yet that something did, and this took it
        // along: whoever waits for that hears of it as well.
        let news = waited || out.waits();
        drop(out);
        if news {
            self.poke();
        }
        Ok(())
    }

    /// Ends the line. Whoever listens on it, on either side, is told; the other side after what the system took.
    pub fn hang_up(&self) {
        self.out().lost = true;
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
        self.poke();
    }

    /// Sleeps until there is a whole message, another thread pokes, or it is `late`.
    pub fn listen(&self, ear: &mut Ear, late: Option<Instant>) -> Result<Heard, Lost> {
        if std::mem::take(&mut ear.whole) {
            ear.message.clear();
        }
        loop {
            while ear.open(&self.noise)? {
                if ear.whole {
                    return Ok(Heard::Message);
                }
            }
            if ear.read(&self.stream)? {
                continue;
            }
            let mut wants = PollFlags::POLLIN;
            wants.set(PollFlags::POLLOUT, self.out().waits());
            let mut fds = [
                PollFd::new(self.stream.as_fd(), wants),
                PollFd::new(self.poke.as_fd(), PollFlags::POLLIN),
            ];
            match poll(&mut fds, patience(late)) {
                Ok(0) => return Ok(Heard::Late),
                Ok(_) => {}
                Err(Errno::EINTR) => continue,
                Err(_) => return Err(Lost::Gone),
            }
            let [stream, poked] = fds.map(|fd| fd.revents().unwrap_or(PollFlags::empty()));
            if stream.contains(PollFlags::POLLOUT) {
                let mut out = self.out();
                if let Err(lost) = out.leave(&self.stream) {
                    drop(out);
                    // Nobody reads there any more. What was said before that is heard first: why it is over, mostly.
                    if ear.read(&self.stream)? {
                        continue;
                    }
                    return Err(lost);
                }
                if !out.waits() {
                    return Ok(Heard::Left);
                }
            }
            if !poked.is_empty() {
                let _ = self.poke.read();
                return Ok(Heard::Poke);
            }
        }
    }
}

impl Out {
    fn waits(&self) -> bool {
        self.sent < self.sealed.len()
    }

    /// Seals one part and puts it behind what waits.
    fn seal(&mut self, noise: &StatelessTransportState, part: &[u8], on: bool) -> Result<(), Lost> {
        let length = part.len() + SEAL;
        if self.lost || self.sealed.len() - self.sent + HEAD + length > self.most {
            self.lost = true;
            return Err(Lost::Gone);
        }
        let start = self.sealed.len();
        self.sealed.resize(start + HEAD + length, 0);
        let (head, sealed) = self.sealed[start..].split_at_mut(HEAD);
        let on = [u8::from(on)];
        head[..2].copy_from_slice(&(length as u16).to_le_bytes());
        head[2..].copy_from_slice(&on);
        // The number is used up whatever comes of it: two parts sealed with the same one would open both.
        let number = self.next;
        self.next += 1;
        let sealed = noise.write_message_with_additional_data(number, &on, part, sealed);
        if sealed != Ok(length) {
            self.lost = true;
            return Err(Lost::Broken);
        }
        Ok(())
    }

    /// Sends what the system takes without waiting.
    fn leave(&mut self, stream: &UnixStream) -> Result<(), Lost> {
        while self.waits() {
            let flags = MsgFlags::MSG_DONTWAIT | MsgFlags::MSG_NOSIGNAL;
            match send(stream.as_raw_fd(), &self.sealed[self.sent..], flags) {
                Ok(count) => self.sent += count,
                Err(Errno::EINTR) => {}
                Err(Errno::EAGAIN) => {
                    // What has left makes room, now and then rather than each time.
                    if self.sent > self.sealed.len() / 2 {
                        self.sealed.drain(..self.sent);
                        self.sent = 0;
                    }
                    return Ok(());
                }
                Err(_) => {
                    self.lost = true;
                    return Err(Lost::Gone);
                }
            }
        }
        self.sealed.clear();
        self.sent = 0;
        // One long message does not keep its memory for good.
        self.sealed.shrink_to(1 << 20);
        Ok(())
    }
}

/// How long to sleep, in the unit the system takes: never less than was asked for.
pub(crate) fn patience(late: Option<Instant>) -> PollTimeout {
    let Some(late) = late else {
        return PollTimeout::NONE;
    };
    let left = late.saturating_duration_since(Instant::now());
    let millis = left.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32;
    PollTimeout::try_from(millis).unwrap_or(PollTimeout::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::tests::lines;
    use std::{io::Write, time::Duration};

    fn hear(line: &Line, ear: &mut Ear) -> Vec<u8> {
        assert_eq!(line.listen(ear, None), Ok(Heard::Message));
        ear.message.clone()
    }

    /// Why it is over is the last thing that is said, and whoever listens may be about to say something itself.
    #[test]
    fn the_last_word_is_heard_by_who_was_about_to_speak() {
        let (here, there, _) = lines();
        std::thread::scope(|scope| {
            let mut out = there.out();
            let listens = scope.spawn(|| {
                let mut ear = Ear::new(100);
                let heard = there.listen(&mut ear, None);
                (heard, ear.message.clone(), there.listen(&mut ear, None))
            });
            // It has found nothing to read by now, and asks what waits to be sent.
            std::thread::sleep(Duration::from_millis(50));
            here.say(b"taken back").unwrap();
            here.hang_up();
            // As `say` does it, too late.
            out.seal(&there.noise, b"a key", false).unwrap();
            assert_eq!(out.leave(&there.stream), Err(Lost::Gone));
            drop(out);
            assert_eq!(
                listens.join().unwrap(),
                (Ok(Heard::Message), b"taken back".to_vec(), Err(Lost::Gone))
            );
        });
    }

    #[test]
    fn messages_arrive_whole_and_in_order_however_long() {
        let (here, there, _) = lines();
        let mut ear = Ear::new(8 << 20);
        let long: Vec<u8> = (0..5_000_000u32).map(|at| (at * 7) as u8).collect();
        let said = [
            &b"one"[..],
            b"",
            &long,
            &long[..PART - SEAL],
            &long[..PART - SEAL + 1],
            b"last",
        ];
        std::thread::scope(|scope| {
            scope.spawn(|| {
                // Whoever speaks does not wait: what does not fit leaves while this side listens.
                for message in said {
                    here.say(message).unwrap();
                }
                let mut ear = Ear::new(0);
                while here.listen(&mut ear, None).is_ok() {}
            });
            for message in said {
                assert!(hear(&there, &mut ear) == message);
            }
            there.hang_up();
        });
    }

    #[test]
    fn a_message_in_pieces_is_one_message() {
        let (here, there, _) = lines();
        let long: Vec<u8> = (0..150_000u32).map(|at| (at * 5) as u8).collect();
        let mut ear = Ear::new(1 << 20);
        let messages = [
            &[][..],
            &[&b""[..]],
            &[&b""[..], b"one", b"", b"two", b""],
            &[&long[..100], &long[100..PART - SEAL], &long[PART - SEAL..]],
            &[&long[..PART - SEAL], &long[PART - SEAL..]],
            &[&long[..7], &long[7..80_000], b"", &long[80_000..]],
            &[&long, &long],
        ];
        std::thread::scope(|scope| {
            // What the system does not take at once leaves with whoever listens.
            scope.spawn(|| while here.listen(&mut Ear::new(0), None).is_ok() {});
            for pieces in messages {
                here.say_all(pieces).unwrap();
                assert!(hear(&there, &mut ear) == pieces.concat());
            }
            there.hang_up();
        });
    }

    #[test]
    fn whoever_listens_is_woken_by_time_by_a_thread_and_by_the_end() {
        let (here, there, _) = lines();
        let mut ear = Ear::new(100);
        let late = Instant::now() + Duration::from_millis(5);
        assert_eq!(here.listen(&mut ear, Some(late)), Ok(Heard::Late));
        assert!(Instant::now() >= late);
        here.poke();
        here.poke();
        assert_eq!(here.listen(&mut ear, None), Ok(Heard::Poke));
        assert_eq!(
            here.listen(&mut ear, Some(Instant::now())),
            Ok(Heard::Late),
            "poked twice, it looks up once"
        );
        there.say(b"last words").unwrap();
        drop(there);
        assert_eq!(hear(&here, &mut ear), b"last words");
        assert_eq!(here.listen(&mut ear, None), Err(Lost::Gone));
        here.hang_up();
        assert_eq!(here.say(b"?"), Err(Lost::Gone));
    }

    #[test]
    fn whoever_takes_the_last_of_what_waits_along_says_so() {
        let (here, there, _) = lines();
        let mut ear = Ear::new(8 << 20);
        let soon = || Some(Instant::now() + Duration::from_millis(20));
        here.say(&vec![7; 4 << 20]).unwrap();
        assert!(here.waits());
        // The thread that listens has heard that something waits, and does something else just now.
        assert_eq!(here.listen(&mut Ear::new(10), soon()), Ok(Heard::Poke));
        while here.waits() {
            assert_eq!(there.listen(&mut ear, soon()), Ok(Heard::Late));
            let _ = here.poke.read();
            here.say(b"a word").unwrap();
        }
        assert_eq!(here.listen(&mut Ear::new(10), soon()), Ok(Heard::Poke));
        assert_eq!(here.listen(&mut Ear::new(10), soon()), Ok(Heard::Late));
    }

    #[test]
    fn as_much_waits_as_may_be_said_at_once() {
        let (here, _there, _) = lines();
        // Nobody reads. What the system took does not wait.
        here.out().most = 1 << 20;
        let word = vec![7; 100_000];
        let said = (0..20).take_while(|_| here.say(&word).is_ok()).count();
        assert!((10..20).contains(&said), "{said}");
        let (here, _there, _) = lines();
        here.allow(usize::MAX);
        assert_eq!(here.out().most, usize::MAX);
        here.allow(1 << 20);
        assert_eq!(here.out().most, WAITING + (1 << 20));
    }

    #[test]
    fn a_message_longer_than_agreed_is_not_kept() {
        let (here, there, _) = lines();
        let mut ear = Ear::new(100_000);
        here.say(&[1; 100_000]).unwrap();
        assert_eq!(hear(&there, &mut ear).len(), 100_000);
        here.say(&[1; 100_001]).unwrap();
        assert_eq!(there.listen(&mut ear, None), Err(Lost::Broken));
        assert!(ear.message.capacity() < 300_000);
    }

    #[test]
    fn a_part_that_was_changed_cut_repeated_or_moved_opens_nothing() {
        // What crosses is read off the wire once and played to a fresh pair of ears each time.
        let (here, there, _) = lines();
        for message in [&b"first"[..], b"second", b"third"] {
            here.say(message).unwrap();
        }
        let mut wire = vec![0; 1000];
        let mut stream = &there.stream;
        let count = stream.read(&mut wire).unwrap();
        wire.truncate(count);
        let first = HEAD + SEAL + 5;
        let second = HEAD + SEAL + 6;
        let play = |bytes: &[u8]| {
            let (from, mut to) = UnixStream::pair().unwrap();
            from.set_nonblocking(true).unwrap();
            to.write_all(bytes).unwrap();
            drop(to);
            let mut ear = Ear::new(100);
            let mut heard = Vec::new();
            loop {
                if ear.whole {
                    heard.push(std::mem::take(&mut ear.message));
                    ear.whole = false;
                }
                match ear.open(&there.noise) {
                    Ok(true) => {}
                    Ok(false) => match ear.read(&from) {
                        Ok(_) => {}
                        Err(lost) => return (heard, lost),
                    },
                    Err(lost) => return (heard, lost),
                }
            }
        };
        assert_eq!(
            play(&wire),
            (
                vec![b"first".to_vec(), b"second".to_vec(), b"third".to_vec()],
                Lost::Gone
            )
        );
        // Any bit of the first part, its length and what says that the message goes on included.
        for at in 0..first {
            for bit in 0..8 {
                let mut spoiled = wire.clone();
                spoiled[at] ^= 1 << bit;
                let (heard, _) = play(&spoiled);
                assert!(heard.is_empty(), "byte {at}, bit {bit}: {heard:?}");
            }
        }
        let twice = [&wire[..first], &wire[..first]].concat();
        assert_eq!(play(&twice), (vec![b"first".to_vec()], Lost::Broken));
        assert_eq!(play(&wire[first..]), (vec![], Lost::Broken));
        let moved = [&wire[first..first + second], &wire[..first]].concat();
        assert_eq!(play(&moved), (vec![], Lost::Broken));
        assert_eq!(play(&wire[..first - 1]), (vec![], Lost::Gone));
        // Its own words do not come back as the other's.
        let mut ear = Ear::new(100);
        ear.raw = wire.clone();
        ear.to = wire.len();
        assert_eq!(ear.open(&here.noise), Err(Lost::Broken));
    }

    #[test]
    fn a_message_that_goes_on_with_nothing_in_it_ends_the_line() {
        let (here, there, _) = lines();
        let mut out = here.out();
        out.seal(&here.noise, b"", true).unwrap();
        out.leave(&here.stream).unwrap();
        drop(out);
        assert_eq!(there.listen(&mut Ear::new(10), None), Err(Lost::Broken));
    }
}
