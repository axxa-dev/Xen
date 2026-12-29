//! A client of the desktop's message bus, D-Bus, with only what the host's own conversations need of it: one connection
//! to a socket, calls with plain arguments, and the reading of answers and signals.
//!
//! The input method is spoken to so, over a bus of its own (`x11/ibus.rs`), and the desktop's settings, over the one of
//! the session (`portal.rs`).

use std::{
    collections::VecDeque,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::{Duration, Instant},
};

/// How long a call that is waited for may take to be answered, and a bus to take a connection.
const PATIENCE: Duration = Duration::from_millis(250);
/// More than any message of these conversations; one that claims more is not read.
const MOST: usize = 1 << 20;

const CALL: u8 = 1;
pub(super) const RETURN: u8 = 2;
pub(super) const SIGNAL: u8 = 4;
/// The caller waits for no answer.
const UNANSWERED: u8 = 1;
/// The call is only for whoever is there: the bus starts nobody for it.
pub(super) const RUNNING: u8 = 2;

/// A message under construction: every value sits at a multiple of its own size.
#[derive(Default)]
pub(super) struct Writer(pub Vec<u8>);

impl Writer {
    pub fn align(&mut self, to: usize) {
        while !self.0.len().is_multiple_of(to) {
            self.0.push(0);
        }
    }

    pub fn u32(&mut self, value: u32) {
        self.align(4);
        self.0.extend(value.to_le_bytes());
    }

    pub fn i32(&mut self, value: i32) {
        self.u32(value as u32);
    }

    pub fn string(&mut self, text: &str) {
        self.u32(text.len() as u32);
        self.0.extend(text.as_bytes());
        self.0.push(0);
    }

    /// The names of types, which are short and counted in one byte.
    pub fn signature(&mut self, text: &str) {
        self.0.push(text.len() as u8);
        self.0.extend(text.as_bytes());
        self.0.push(0);
    }

    /// One field of a header: which it is, the type of its value, the value.
    fn field(&mut self, code: u8, kind: &str, value: &str) {
        self.align(8);
        self.0.push(code);
        self.signature(kind);
        if kind == "g" {
            self.signature(value);
        } else {
            self.string(value);
        }
    }
}

/// A call of `member` on the object at `path`, with arguments of the types `signature` names already written
/// in `body`.
fn call(
    serial: u32,
    flags: u8,
    (destination, path, interface, member): (&str, &str, &str, &str),
    signature: &str,
    body: &[u8],
) -> Vec<u8> {
    let mut message = Writer(vec![b'l', CALL, flags, 1]);
    message.u32(body.len() as u32);
    message.u32(serial);
    // The fields begin at a multiple of eight, so they are laid out on their own.
    let mut fields = Writer::default();
    fields.field(1, "o", path);
    fields.field(2, "s", interface);
    fields.field(3, "s", member);
    fields.field(6, "s", destination);
    if !signature.is_empty() {
        fields.field(8, "g", signature);
    }
    message.u32(fields.0.len() as u32);
    message.0.extend(fields.0);
    message.align(8);
    message.0.extend(body);
    message.0
}

/// A message being read. Places are counted from a multiple of eight, as the sender counted them.
#[derive(Clone)]
pub(super) struct Reader<'a> {
    bytes: &'a [u8],
    pub at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    /// Whether all of it was read.
    pub fn is_done(&self) -> bool {
        self.at >= self.bytes.len()
    }

    pub fn align(&mut self, to: usize) {
        self.at = self.at.next_multiple_of(to);
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let part = self.bytes.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(part)
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.align(4);
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    pub fn string(&mut self) -> Option<&'a str> {
        let length = self.u32()? as usize;
        let text = std::str::from_utf8(self.take(length)?).ok()?;
        self.take(1)?;
        Some(text)
    }

    pub fn signature(&mut self) -> Option<&'a str> {
        let length = usize::from(*self.take(1)?.first()?);
        let text = std::str::from_utf8(self.take(length)?).ok()?;
        self.take(1)?;
        Some(text)
    }

    /// The elements of an array, each of which sits at a multiple of `to`. The reader is left behind them.
    pub fn array(&mut self, to: usize) -> Option<Self> {
        let length = self.u32()? as usize;
        // The gap before the first is not counted in that length.
        self.align(to);
        let at = self.at;
        self.take(length)?;
        let bytes = &self.bytes[..self.at];
        Some(Self { bytes, at })
    }

    /// Passes over one value of the first type `types` names, and that name with it. `depth` bounds how far
    /// values may nest, so that nothing read from a socket decides how deep the host recurses.
    pub fn pass(&mut self, types: &mut &str, depth: u8) -> Option<()> {
        let depth = depth.checked_sub(1)?;
        let kind = *types.as_bytes().first()?;
        *types = &types[1..];
        match kind {
            b'y' => drop(self.take(1)?),
            b'n' | b'q' => {
                self.align(2);
                self.take(2)?;
            }
            b'b' | b'i' | b'u' | b'h' => drop(self.u32()?),
            b'x' | b't' | b'd' => {
                self.align(8);
                self.take(8)?;
            }
            b's' | b'o' => drop(self.string()?),
            b'g' => drop(self.signature()?),
            b'v' => {
                let mut inner = self.signature()?;
                self.pass(&mut inner, depth)?;
            }
            // An array says how long it is, so its elements are passed over unread.
            b'a' => {
                let element = single(types)?;
                self.array(alignment(*types.as_bytes().first()?))?;
                *types = &types[element..];
            }
            b'(' | b'{' => {
                let close = if kind == b'(' { b')' } else { b'}' };
                self.align(8);
                while *types.as_bytes().first()? != close {
                    self.pass(types, depth)?;
                }
                *types = &types[1..];
            }
            _ => return None,
        }
        Some(())
    }
}

/// The multiple a value of this type sits at.
fn alignment(kind: u8) -> usize {
    match kind {
        b'y' | b'g' | b'v' => 1,
        b'n' | b'q' => 2,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 4,
    }
}

/// How many characters of `types` name its first whole type.
fn single(types: &str) -> Option<usize> {
    let bytes = types.as_bytes();
    match *bytes.first()? {
        b'a' => Some(1 + single(&types[1..])?),
        open @ (b'(' | b'{') => {
            let close = if open == b'(' { b')' } else { b'}' };
            let mut depth = 0usize;
            for (index, byte) in bytes.iter().enumerate() {
                if *byte == open {
                    depth += 1;
                } else if *byte == close {
                    depth -= 1;
                    if depth == 0 {
                        return Some(index + 1);
                    }
                }
            }
            None
        }
        _ => Some(1),
    }
}

/// What the host needs of a message it received.
#[derive(Debug, PartialEq)]
pub(super) struct Message {
    pub kind: u8,
    /// The call this answers.
    pub reply: Option<u32>,
    pub path: String,
    pub member: String,
    pub body: Vec<u8>,
}

/// Takes one whole message from the front of `incoming`. `Ok(None)` while its end has not arrived; `Err` for
/// bytes that are no message, after which nothing more can be read from their source.
pub(super) fn message(incoming: &mut Vec<u8>) -> Result<Option<Message>, ()> {
    if incoming.len() < 16 {
        return Ok(None);
    }
    // Every message of this bus comes from this machine, in its byte order.
    if incoming[0] != b'l' {
        return Err(());
    }
    let word = |at: usize| {
        u32::from_le_bytes([
            incoming[at],
            incoming[at + 1],
            incoming[at + 2],
            incoming[at + 3],
        ]) as usize
    };
    let (body, fields) = (word(4), word(12));
    let begins = (16 + fields).next_multiple_of(8);
    let whole = begins
        .checked_add(body)
        .filter(|whole| *whole <= MOST)
        .ok_or(())?;
    if incoming.len() < whole {
        return Ok(None);
    }
    let mut found = Message {
        kind: incoming[1],
        reply: None,
        path: String::new(),
        member: String::new(),
        body: incoming[begins..whole].to_vec(),
    };
    let mut reader = Reader {
        bytes: &incoming[..16 + fields],
        at: 16,
    };
    while reader.at < reader.bytes.len() {
        reader.align(8);
        let Some(code) = reader.take(1).map(|code| code[0]) else {
            break;
        };
        let mut kind = reader.signature().ok_or(())?;
        match (code, kind) {
            (1, "o") => found.path = reader.string().ok_or(())?.to_owned(),
            (3, "s") => found.member = reader.string().ok_or(())?.to_owned(),
            (5, "u") => found.reply = Some(reader.u32().ok_or(())?),
            _ => reader.pass(&mut kind, 8).ok_or(())?,
        }
    }
    incoming.drain(..whole);
    Ok(Some(found))
}

/// Where a bus listens.
#[derive(Debug, PartialEq)]
pub(super) enum Socket {
    Path(PathBuf),
    /// A name that is no file: it exists while its listener does.
    Abstract(Vec<u8>),
}

/// The socket an address of the form `unix:path=…,guid=…` names.
pub(super) fn socket(address: &str) -> Option<Socket> {
    address.strip_prefix("unix:")?.split(',').find_map(|part| {
        let (key, value) = part.split_once('=')?;
        // A byte that is no letter of a path is written as a percent sign and two digits.
        let mut bytes = Vec::with_capacity(value.len());
        let mut rest = value.bytes();
        while let Some(byte) = rest.next() {
            if byte == b'%' {
                let digits = [rest.next()?, rest.next()?];
                bytes.push(u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?);
            } else {
                bytes.push(byte);
            }
        }
        match key {
            "path" => Some(Socket::Path(String::from_utf8(bytes).ok()?.into())),
            "abstract" => Some(Socket::Abstract(bytes)),
            _ => None,
        }
    })
}

/// One connection to a bus.
pub(super) struct Bus {
    pub stream: UnixStream,
    serial: u32,
    /// What arrived and is not a whole message yet.
    incoming: Vec<u8>,
    /// Messages that arrived and were not looked at, the oldest first.
    pub waiting: VecDeque<Message>,
}

impl Bus {
    /// The bus of the person's session. `None` when there is none.
    pub fn session() -> Option<Self> {
        let set = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        let Some(said) = set("DBUS_SESSION_BUS_ADDRESS") else {
            let place = PathBuf::from(set("XDG_RUNTIME_DIR")?).join("bus");
            return Self::connect(&Socket::Path(place));
        };
        // It may be reached in several ways.
        let mut ways = said.split(';').filter_map(socket);
        ways.find_map(|socket| Self::connect(&socket))
    }

    pub fn connect(socket: &Socket) -> Option<Self> {
        let mut stream = match socket {
            Socket::Path(path) => UnixStream::connect(path).ok()?,
            #[cfg(target_os = "linux")]
            Socket::Abstract(name) => {
                use std::os::{linux::net::SocketAddrExt, unix::net::SocketAddr};
                UnixStream::connect_addr(&SocketAddr::from_abstract_name(name).ok()?).ok()?
            }
            #[cfg(not(target_os = "linux"))]
            Socket::Abstract(_) => return None,
        };
        stream.set_read_timeout(Some(PATIENCE)).ok()?;
        stream.set_write_timeout(Some(PATIENCE)).ok()?;
        // The bus takes the word of the socket for who is calling: the caller only names itself, in digits
        // written as their character codes.
        let user: String = rustix::process::getuid()
            .as_raw()
            .to_string()
            .bytes()
            .map(|digit| format!("{digit:02x}"))
            .collect();
        stream
            .write_all(format!("\0AUTH EXTERNAL {user}\r\n").as_bytes())
            .ok()?;
        let mut answer = Vec::new();
        while !answer.ends_with(b"\r\n") {
            let mut byte = [0];
            if stream.read(&mut byte).ok()? == 0 || answer.len() > 256 {
                return None;
            }
            answer.push(byte[0]);
        }
        if !answer.starts_with(b"OK") {
            return None;
        }
        stream.write_all(b"BEGIN\r\n").ok()?;
        stream.set_nonblocking(true).ok()?;
        let mut bus = Self {
            stream,
            serial: 0,
            incoming: Vec::new(),
            waiting: VecDeque::new(),
        };
        // A bus hears a connection only once it has said hello.
        let bus_itself = (
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "Hello",
        );
        bus.ask(bus_itself, "", &[])?;
        Some(bus)
    }

    /// Calls, and returns the number the answer will name.
    pub fn send(
        &mut self,
        flags: u8,
        to: (&str, &str, &str, &str),
        signature: &str,
        body: &[u8],
    ) -> Option<u32> {
        self.serial += 1;
        self.stream
            .write_all(&call(self.serial, flags, to, signature, body))
            .ok()?;
        Some(self.serial)
    }

    /// Calls without waiting for an answer.
    pub fn tell(
        &mut self,
        to: (&str, &str, &str, &str),
        signature: &str,
        body: &[u8],
    ) -> Option<()> {
        self.send(UNANSWERED, to, signature, body).map(drop)
    }

    /// Reads what has arrived. `None` once the other end is gone.
    fn fill(&mut self) -> Option<()> {
        let mut part = [0; 4096];
        loop {
            match self.stream.read(&mut part) {
                Ok(0) => return None,
                Ok(count) => self.incoming.extend(&part[..count]),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Some(()),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        }
    }

    /// Takes in what has arrived, into [`waiting`](Self::waiting). `false` once the other end is gone, or sent what no
    /// message is.
    pub fn hear(&mut self) -> bool {
        let there = self.fill().is_some();
        loop {
            match message(&mut self.incoming) {
                Ok(Some(message)) => self.waiting.push_back(message),
                Ok(None) => return there,
                Err(()) => return false,
            }
        }
    }

    /// Waits for the answer to the call numbered `serial`, keeping what else arrives meanwhile.
    pub fn answer(&mut self, serial: u32) -> Answer {
        let deadline = Instant::now() + PATIENCE;
        loop {
            loop {
                match message(&mut self.incoming) {
                    Ok(Some(message)) if message.reply == Some(serial) => {
                        return Answer::Given(message);
                    }
                    Ok(Some(message)) => self.waiting.push_back(message),
                    Ok(None) => break,
                    Err(()) => return Answer::Gone,
                }
            }
            if !self.wait(deadline) {
                return Answer::Late;
            }
            if self.fill().is_none() {
                return Answer::Gone;
            }
        }
    }

    /// Waits until something arrives. `false` once it is too late for that.
    pub fn wait(&self, until: Instant) -> bool {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
        let Some(left) = until.checked_duration_since(Instant::now()) else {
            return false;
        };
        let left = Timespec {
            tv_sec: left.as_secs() as i64,
            tv_nsec: left.subsec_nanos().into(),
        };
        let mut fds = [PollFd::new(&self.stream, PollFlags::IN)];
        // Whatever else ends the wait, reading says it.
        poll(&mut fds, Some(&left)) != Ok(0)
    }

    /// Calls and waits for the answer. `None` when the service refused, took too long or is gone.
    pub fn ask(
        &mut self,
        to: (&str, &str, &str, &str),
        signature: &str,
        body: &[u8],
    ) -> Option<Message> {
        let serial = self.send(0, to, signature, body)?;
        match self.answer(serial) {
            Answer::Given(message) if message.kind == RETURN => Some(message),
            _ => None,
        }
    }
}

/// What became of a call that was waited for.
pub(super) enum Answer {
    Given(Message),
    /// Not yet: the answer may still come.
    Late,
    /// The other end is gone, or sent what no message is.
    Gone,
}

/// The two ends of a connection: the host's, and what whoever is on the bus writes into and reads from.
#[cfg(test)]
pub(super) fn pair() -> (Bus, UnixStream) {
    let (stream, service) = UnixStream::pair().unwrap();
    stream.set_nonblocking(true).unwrap();
    service.set_nonblocking(true).unwrap();
    let bus = Bus {
        stream,
        serial: 0,
        incoming: Vec::new(),
        waiting: VecDeque::new(),
    };
    (bus, service)
}

/// A signal as whoever is on the bus sends it.
#[cfg(test)]
pub(super) fn signal(
    (path, interface, member): (&str, &str, &str),
    signature: &str,
    body: &[u8],
) -> Vec<u8> {
    let to = ("", path, interface, member);
    let mut message = call(7, UNANSWERED, to, signature, body);
    message[1] = SIGNAL;
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_laid_out_as_the_bus_reads_it() {
        let hello = call(
            1,
            0,
            (
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "Hello",
            ),
            "",
            &[],
        );
        // Little-endian, a call, no flags, version 1, an empty body, the first message.
        assert_eq!(hello[..12], [b'l', 1, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0]);
        // The first field: the path, as an object's place, counted and ended by a zero.
        assert_eq!(hello[16..24], [1, 1, b'o', 0, 21, 0, 0, 0]);
        assert_eq!(&hello[24..45], b"/org/freedesktop/DBus");
        assert_eq!(hello.len() % 8, 0, "the body begins at a multiple of eight");
        let mut read = hello.clone();
        let message = message(&mut read).unwrap().unwrap();
        assert_eq!(
            (message.kind, message.path.as_str(), message.member.as_str()),
            (CALL, "/org/freedesktop/DBus", "Hello")
        );
        assert!(read.is_empty());
    }

    #[test]
    fn a_message_is_taken_only_once_it_is_whole() {
        let mut body = Writer::default();
        body.u32(1);
        let whole = signal(("/there", "a.b", "Enabled"), "u", &body.0);
        let mut incoming = whole[..whole.len() - 1].to_vec();
        assert_eq!(message(&mut incoming), Ok(None));
        incoming.push(*whole.last().unwrap());
        incoming.extend(&whole[..10]);
        let first = message(&mut incoming).unwrap().unwrap();
        assert_eq!(
            (first.kind, first.member.as_str(), first.body.len()),
            (SIGNAL, "Enabled", 4)
        );
        assert_eq!(incoming.len(), 10, "the beginning of the next one stays");
        assert_eq!(message(&mut incoming), Ok(None));
        assert_eq!(message(&mut b"B\x04\0\x01............".to_vec()), Err(()));
        let mut absurd = whole.clone();
        absurd[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(message(&mut absurd), Err(()));
    }

    #[test]
    fn a_value_is_passed_over_by_the_names_of_its_types() {
        let mut body = Writer::default();
        body.signature("(sa{sv}as)");
        body.align(8);
        body.string("name");
        // An empty array still leaves the gap its elements would begin after.
        body.u32(0);
        body.align(8);
        let list = Writer::default();
        body.u32(list.0.len() as u32);
        body.u32(1);
        let mut reader = Reader::new(&body.0);
        assert_eq!(reader.pass(&mut "v", 8), Some(()));
        assert_eq!(reader.u32(), Some(1));
        assert!(reader.is_done());
        assert_eq!(single("a{sv}s"), Some(5));
        assert_eq!(single("(s(ii)av)u"), Some(9));
        assert_eq!(single("aai"), Some(3));
        assert_eq!(single("(s"), None);
        // A value that nests deeper than any of these conversations is refused rather than followed.
        let mut deep = Writer::default();
        for _ in 0..40 {
            deep.signature("v");
        }
        assert_eq!(Reader::new(&deep.0).pass(&mut "v", 8), None);
    }

    #[test]
    fn an_array_ends_where_it_says_and_the_reader_goes_on_behind_it() {
        // Two texts, and a number that is none of them.
        let mut texts = Writer::default();
        texts.string("close");
        texts.string("maximize");
        let mut body = Writer::default();
        body.u32(texts.0.len() as u32);
        body.0.extend(&texts.0);
        body.u32(9);
        let mut reader = Reader::new(&body.0);
        let mut array = reader.array(4).unwrap();
        assert_eq!(array.string(), Some("close"));
        assert!(!array.is_done());
        assert_eq!(array.string(), Some("maximize"));
        assert!(array.is_done());
        assert_eq!(array.u32(), None, "what follows is not in it");
        assert_eq!(reader.u32(), Some(9));
        // One that says it is longer than what came is none.
        assert!(Reader::new(&[200, 0, 0, 0, 1]).array(4).is_none());
    }

    #[test]
    fn an_address_names_a_socket() {
        assert_eq!(
            socket("unix:path=/run/user/1000/ibus/dbus-Ab%20c,guid=0123"),
            Some(Socket::Path("/run/user/1000/ibus/dbus-Ab c".into()))
        );
        assert_eq!(
            socket("unix:abstract=/tmp/dbus-xyz,guid=0123"),
            Some(Socket::Abstract(b"/tmp/dbus-xyz".to_vec()))
        );
        assert_eq!(socket("tcp:host=localhost,port=4"), None);
        assert_eq!(socket("unix:guid=0123"), None);
    }
}
