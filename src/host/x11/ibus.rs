//! The desktop's input method, reached the way toolkits reach it: IBus, over its own message bus.
//!
//! X11 has an older way, a protocol of its own that hands text over in an encoding from before Unicode. The
//! services that compose text (IBus, and Fcitx through the IBus front it carries) speak D-Bus in UTF-8, so the
//! host speaks that: a field that takes focus gets an input context, a key is offered to it before it is typed,
//! and what the service composes or settles on comes back as signals.
//!
//! Only what that conversation needs of D-Bus is here: one connection to a socket, calls with plain arguments,
//! and the reading of answers and signals.

use std::{
    collections::VecDeque,
    io::{Read, Write},
    os::{
        fd::{AsFd, BorrowedFd},
        unix::net::UnixStream,
    },
    path::PathBuf,
    time::{Duration, Instant},
};

/// How long the loop waits for the service to answer. A key waits for that answer, and one that takes longer
/// is held while the loop goes on.
const PATIENCE: Duration = Duration::from_millis(250);
/// How long the service may hold a key before it is taken for gone and typing goes on without it.
const LIMIT: Duration = Duration::from_secs(3);
/// More than any message of this conversation; one that claims more is not read.
const MOST: usize = 1 << 20;

const CALL: u8 = 1;
const RETURN: u8 = 2;
const SIGNAL: u8 = 4;
/// The caller waits for no answer.
const UNANSWERED: u8 = 1;

/// The service's name for itself, the object that makes contexts, and what a context answers to.
const SERVICE: &str = "org.freedesktop.IBus";
const MAKER: &str = "/org/freedesktop/IBus";
const CONTEXT: &str = "org.freedesktop.IBus.InputContext";
const OBJECT: &str = "org.freedesktop.IBus.Service";
/// The context shows a composition in the field itself, and is told when the field has the keyboard.
const ABLE: u32 = 1 | 8;
/// The bit of a key's state that says it came up.
const RELEASED: u32 = 1 << 30;

/// A message under construction: every value sits at a multiple of its own size.
#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn align(&mut self, to: usize) {
        while !self.0.len().is_multiple_of(to) {
            self.0.push(0);
        }
    }

    fn u32(&mut self, value: u32) {
        self.align(4);
        self.0.extend(value.to_le_bytes());
    }

    fn i32(&mut self, value: i32) {
        self.u32(value as u32);
    }

    fn string(&mut self, text: &str) {
        self.u32(text.len() as u32);
        self.0.extend(text.as_bytes());
        self.0.push(0);
    }

    /// The names of types, which are short and counted in one byte.
    fn signature(&mut self, text: &str) {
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
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn align(&mut self, to: usize) {
        self.at = self.at.next_multiple_of(to);
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let part = self.bytes.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(part)
    }

    fn u32(&mut self) -> Option<u32> {
        self.align(4);
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn string(&mut self) -> Option<&'a str> {
        let length = self.u32()? as usize;
        let text = std::str::from_utf8(self.take(length)?).ok()?;
        self.take(1)?;
        Some(text)
    }

    fn signature(&mut self) -> Option<&'a str> {
        let length = usize::from(*self.take(1)?.first()?);
        let text = std::str::from_utf8(self.take(length)?).ok()?;
        self.take(1)?;
        Some(text)
    }

    /// Passes over one value of the first type `types` names, and that name with it. `depth` bounds how far
    /// values may nest, so that nothing read from a socket decides how deep the host recurses.
    fn pass(&mut self, types: &mut &str, depth: u8) -> Option<()> {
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
            // An array says how long it is, so its elements are passed over unread; the gap before the first
            // is not counted in that length.
            b'a' => {
                let length = self.u32()? as usize;
                let element = single(types)?;
                self.align(alignment(*types.as_bytes().first()?));
                *types = &types[element..];
                self.take(length)?;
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

/// The text of the service's own kind of string, held in a variant; the reader is left behind the variant.
fn text(reader: &mut Reader) -> Option<String> {
    let mut types = reader.signature()?;
    // A name, properties, the text, and how to draw it.
    if !types.starts_with("(sa{sv}s") {
        return None;
    }
    let mut inside = reader.clone();
    inside.align(8);
    inside.string()?;
    let mut properties = "a{sv}";
    inside.pass(&mut properties, 8)?;
    let text = inside.string()?.to_owned();
    reader.pass(&mut types, 8)?;
    Some(text)
}

/// What the host needs of a message it received.
#[derive(Debug, PartialEq)]
struct Message {
    kind: u8,
    /// The call this answers.
    reply: Option<u32>,
    path: String,
    member: String,
    body: Vec<u8>,
}

/// Takes one whole message from the front of `incoming`. `Ok(None)` while its end has not arrived; `Err` for
/// bytes that are no message, after which nothing more can be read from their source.
fn message(incoming: &mut Vec<u8>) -> Result<Option<Message>, ()> {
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
enum Socket {
    Path(PathBuf),
    /// A name that is no file: it exists while its listener does.
    Abstract(Vec<u8>),
}

/// The socket an address of the form `unix:path=…,guid=…` names.
fn socket(address: &str) -> Option<Socket> {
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

/// The name of the file in which the service of `display` on this `machine` says where it listens.
fn listing(machine: &str, display: &str) -> Option<String> {
    // A display is named `host:number.screen`, and one on this machine has no host.
    let (host, rest) = display.rsplit_once(':')?;
    let number = rest.split('.').next().filter(|number| !number.is_empty())?;
    let host = if host.is_empty() { "unix" } else { host };
    Some(format!("{machine}-{host}-{number}"))
}

/// Where the service of this session listens: where the environment says, or where the service wrote it down.
fn address() -> Option<String> {
    let set = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    if let Some(address) = set("IBUS_ADDRESS") {
        return Some(address);
    }
    let machine = ["/var/lib/dbus/machine-id", "/etc/machine-id"]
        .iter()
        .find_map(|path| std::fs::read_to_string(path).ok())?;
    let settings = set("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(set("HOME")?).join(".config")))?;
    let file = settings
        .join("ibus/bus")
        .join(listing(machine.trim(), &set("DISPLAY")?)?);
    std::fs::read_to_string(file)
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("IBUS_ADDRESS="))
        .map(str::to_owned)
}

/// One connection to a bus.
struct Bus {
    stream: UnixStream,
    serial: u32,
    /// What arrived and is not a whole message yet.
    incoming: Vec<u8>,
    /// Messages that arrived while an answer was waited for.
    waiting: VecDeque<Message>,
}

impl Bus {
    fn connect(socket: &Socket) -> Option<Self> {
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

    fn send(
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
    fn tell(&mut self, to: (&str, &str, &str, &str), signature: &str, body: &[u8]) -> Option<()> {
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

    /// Waits for the answer to the call numbered `serial`, keeping what else arrives meanwhile.
    fn answer(&mut self, serial: u32) -> Answer {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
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
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return Answer::Late;
            };
            let left = Timespec {
                tv_sec: left.as_secs() as i64,
                tv_nsec: left.subsec_nanos().into(),
            };
            let mut fds = [PollFd::new(&self.stream, PollFlags::IN)];
            match poll(&mut fds, Some(&left)) {
                Ok(0) => return Answer::Late,
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(_) => return Answer::Gone,
            }
            if self.fill().is_none() {
                return Answer::Gone;
            }
        }
    }

    /// Calls and waits for the answer. `None` when the service refused, took too long or is gone.
    fn ask(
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
enum Answer {
    Given(Message),
    /// Not yet: the answer may still come.
    Late,
    /// The other end is gone, or sent what no message is.
    Gone,
}

/// Whether a message says the service took the key it was offered.
fn took(answer: &Message) -> bool {
    answer.kind == RETURN
        && Reader::new(&answer.body)
            .u32()
            .is_some_and(|taken| taken != 0)
}

/// What the input method said.
#[derive(Debug, PartialEq)]
pub(super) enum Said {
    /// Text it settled on.
    Commit(String),
    /// The text being composed, in place of the one before it; empty when there is none.
    Preedit(String),
    /// A key it was offered and hands back for the application, by the kernel's number for it.
    Key { code: u32, pressed: bool },
}

/// What became of a key the input method was offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Taken {
    /// It took the key: the key types nothing.
    Yes,
    /// It has no use for the key.
    No,
    /// It has not said yet. The key is held, and comes back from [`Method::heard`] if it is not taken.
    Later,
}

/// A key whose answer has not come.
struct Held {
    /// The window it was typed in.
    window: u32,
    serial: u32,
    code: u32,
    pressed: bool,
    since: Instant,
}

/// What the service keeps for the one field of a window.
struct Context {
    window: u32,
    /// Its place on the bus.
    path: String,
    /// The composition the service last sent, and what the field shows of it.
    composed: String,
    shown: String,
    /// The call that told the service that the field was left, until it is answered.
    left: Option<u32>,
}

/// The conversation with the service: one connection, and an input context for each window that had a field to type
/// into, so that what is composed in one window never reaches another.
pub(super) struct Method {
    bus: Bus,
    contexts: Vec<Context>,
    /// Keys the service was offered and has not answered for, oldest first.
    held: VecDeque<Held>,
}

impl Method {
    /// Reaches the service of this session. `None` when none is running.
    pub(super) fn open() -> Option<Self> {
        Some(Self {
            bus: Bus::connect(&socket(&address()?)?)?,
            contexts: Vec::new(),
            held: VecDeque::new(),
        })
    }

    /// The place on the bus of a window's context, which is made when the window has none. `None` when the service
    /// refuses it or is gone.
    fn context(&mut self, window: u32) -> Option<String> {
        if let Some(known) = self.contexts.iter().find(|known| known.window == window) {
            return Some(known.path.clone());
        }
        let mut name = Writer::default();
        name.string("xen");
        let made = self.bus.ask(
            (SERVICE, MAKER, SERVICE, "CreateInputContext"),
            "s",
            &name.0,
        )?;
        let path = Reader::new(&made.body).string()?.to_owned();
        let mut able = Writer::default();
        able.u32(ABLE);
        self.bus
            .tell((SERVICE, &path, CONTEXT, "SetCapabilities"), "u", &able.0)?;
        self.contexts.push(Context {
            window,
            path: path.clone(),
            composed: String::new(),
            shown: String::new(),
            left: None,
        });
        Some(path)
    }

    fn tell(&mut self, window: u32, member: &str, signature: &str, body: &[u8]) -> Option<()> {
        let context = self.context(window)?;
        self.bus
            .tell((SERVICE, &context, CONTEXT, member), signature, body)
    }

    /// The window is gone, and what the service kept for it goes too. `None` once the service is gone.
    pub(super) fn close(&mut self, window: u32) -> Option<()> {
        self.held.retain(|held| held.window != window);
        let Some(at) = self.contexts.iter().position(|one| one.window == window) else {
            return Some(());
        };
        let context = self.contexts.swap_remove(at).path;
        self.bus
            .tell((SERVICE, &context, OBJECT, "Destroy"), "", &[])
    }

    /// What the loop waits on to hear from the service.
    pub(super) fn fd(&self) -> BorrowedFd<'_> {
        self.bus.stream.as_fd()
    }

    /// The field of a window took the keyboard, or lost it. `None` once the service is gone.
    ///
    /// The service settles on what was being composed as it hears that the field is left, and says so when another one may
    /// be written in already. The field that is left has kept that text, so until this call is answered nothing the
    /// service says of the context counts.
    pub(super) fn focus(&mut self, window: u32, focused: bool) -> Option<()> {
        if focused {
            return self.tell(window, "FocusIn", "", &[]);
        }
        let path = self.context(window)?;
        let serial = (self.bus).send(0, (SERVICE, &path, CONTEXT, "FocusOut"), "", &[])?;
        let mut contexts = self.contexts.iter_mut();
        if let Some(context) = contexts.find(|context| context.window == window) {
            context.left = Some(serial);
            context.composed.clear();
            context.shown.clear();
        }
        Some(())
    }

    /// Where the caret is on the screen, in physical pixels: the service shows its candidates beside it.
    pub(super) fn caret(
        &mut self,
        window: u32,
        (x, y, width, height): (i32, i32, i32, i32),
    ) -> Option<()> {
        let mut area = Writer::default();
        for value in [x, y, width, height] {
            area.i32(value);
        }
        self.tell(window, "SetCursorLocation", "iiii", &area.0)
    }

    /// Offers the service a key before it is typed in a window: its symbol, the kernel's number for it and the modifiers
    /// the server reports. A service that takes long to answer keeps the key, and every key after it, until
    /// it does: keys are never typed out of their order. `None` once the service is gone.
    pub(super) fn key(
        &mut self,
        window: u32,
        symbol: u32,
        code: u32,
        state: u32,
        pressed: bool,
    ) -> Option<Taken> {
        let mut key = Writer::default();
        key.u32(symbol);
        key.u32(code);
        key.u32(if pressed { state } else { state | RELEASED });
        let context = self.context(window)?;
        let serial = self.bus.send(
            0,
            (SERVICE, &context, CONTEXT, "ProcessKeyEvent"),
            "uuu",
            &key.0,
        )?;
        if self.held.is_empty() {
            match self.bus.answer(serial) {
                Answer::Given(answer) => {
                    return Some(if took(&answer) { Taken::Yes } else { Taken::No });
                }
                Answer::Gone => return None,
                Answer::Late => {}
            }
        }
        self.held.push_back(Held {
            window,
            serial,
            code,
            pressed,
            since: Instant::now(),
        });
        Some(Taken::Later)
    }

    /// When the service has held a key for too long to be taken for alive.
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.held.front().map(|held| held.since + LIMIT)
    }

    /// Reads what the service said since it was last heard, in the order it said it, each with the window it is about.
    /// The second value is `false` once the service is gone or has held a key for too long: the keys it held are then
    /// handed back, and it is not to be asked again.
    pub(super) fn heard(&mut self) -> (Vec<(u32, Said)>, bool) {
        let mut alive = self.bus.fill().is_some();
        loop {
            match message(&mut self.bus.incoming) {
                Ok(Some(message)) => self.bus.waiting.push_back(message),
                Ok(None) => break,
                Err(()) => {
                    alive = false;
                    break;
                }
            }
        }
        let mut said = Vec::new();
        while let Some(message) = self.bus.waiting.pop_front() {
            // The answer for a held key: one the service has no use for is typed after all.
            if let Some(index) = self
                .held
                .iter()
                .position(|held| message.reply == Some(held.serial))
            {
                if let Some(held) = self.held.remove(index)
                    && !took(&message)
                {
                    said.push(held.back());
                }
                continue;
            }
            let mut contexts = self.contexts.iter_mut();
            if let Some(reply) = message.reply {
                if let Some(context) = contexts.find(|context| context.left == Some(reply)) {
                    context.left = None;
                }
                continue;
            }
            let context = contexts
                .find(|context| message.kind == SIGNAL && message.path == context.path)
                .filter(|context| context.left.is_none());
            if let Some(context) = context {
                let mut body = Reader::new(&message.body);
                // A signal this host cannot read is one it does without.
                let _ = context.signal(&message.member, &mut body, &mut said);
            }
        }
        if self
            .deadline()
            .is_some_and(|deadline| deadline <= Instant::now())
        {
            alive = false;
        }
        if !alive {
            said.extend(self.held.drain(..).map(|held| held.back()));
        }
        (said, alive)
    }
}

impl Held {
    /// The key, for the application after all.
    fn back(&self) -> (u32, Said) {
        let (code, pressed) = (self.code, self.pressed);
        (self.window, Said::Key { code, pressed })
    }
}

impl Context {
    /// Shows the composition or hides it, and says so when that changes what the field shows.
    fn show(&mut self, visible: bool, said: &mut Vec<(u32, Said)>) {
        let now = if visible { self.composed.as_str() } else { "" };
        if self.shown != now {
            self.shown = now.to_owned();
            said.push((self.window, Said::Preedit(self.shown.clone())));
        }
    }

    fn signal(
        &mut self,
        member: &str,
        body: &mut Reader,
        said: &mut Vec<(u32, Said)>,
    ) -> Option<()> {
        match member {
            "CommitText" => {
                let settled = text(body)?;
                // What was being composed became this text: the field shows no composition beside it.
                self.shown.clear();
                said.push((self.window, Said::Commit(settled)));
            }
            "UpdatePreeditText" | "UpdatePreeditTextWithMode" => {
                self.composed = text(body)?;
                // Where the caret stands in the composition, which a field does not show.
                body.u32()?;
                let visible = body.u32()? != 0;
                self.show(visible, said);
            }
            "ShowPreeditText" => self.show(true, said),
            "HidePreeditText" => self.show(false, said),
            "ForwardKeyEvent" => {
                body.u32()?;
                let code = body.u32()?;
                let state = body.u32()?;
                let pressed = state & RELEASED == 0;
                said.push((self.window, Said::Key { code, pressed }));
            }
            _ => {}
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A signal as the service sends it.
    fn signal(member: &str, signature: &str, body: &[u8]) -> Vec<u8> {
        let mut message = call(
            7,
            UNANSWERED,
            ("", "/org/freedesktop/IBus/InputContext_3", CONTEXT, member),
            signature,
            body,
        );
        message[1] = SIGNAL;
        message
    }

    /// The service's kind of string, in a variant.
    fn composed(body: &mut Writer, text: &str) {
        body.signature("(sa{sv}sv)");
        body.align(8);
        body.string("IBusText");
        // No properties: an empty array still leaves the gap its elements would begin after.
        body.u32(0);
        body.align(8);
        body.string(text);
        body.signature("(sa{sv}av)");
        body.align(8);
        body.string("IBusAttrList");
        body.u32(0);
        body.align(8);
        body.u32(0);
    }

    /// The windows of these tests: the first has a context.
    const WINDOW: u32 = 7;
    const OTHER: u32 = 9;

    fn context(window: u32, number: u32) -> Context {
        Context {
            window,
            path: format!("/org/freedesktop/IBus/InputContext_{number}"),
            composed: String::new(),
            shown: String::new(),
            left: None,
        }
    }

    /// A conversation with one context, and the service's end of its connection.
    fn method() -> (Method, UnixStream) {
        let (stream, service) = UnixStream::pair().unwrap();
        stream.set_nonblocking(true).unwrap();
        let method = Method {
            bus: Bus {
                stream,
                serial: 0,
                incoming: Vec::new(),
                waiting: VecDeque::new(),
            },
            contexts: vec![context(WINDOW, 3)],
            held: VecDeque::new(),
        };
        (method, service)
    }

    /// The answer to the call numbered `serial`: whether the key was taken.
    fn answered(serial: u32, taken: bool) -> Message {
        Message {
            kind: RETURN,
            reply: Some(serial),
            path: String::new(),
            member: String::new(),
            body: u32::from(taken).to_le_bytes().to_vec(),
        }
    }

    #[test]
    fn a_key_the_service_is_slow_to_answer_for_is_held_and_typed_in_its_order() {
        let (mut method, _service) = method();
        let hold = |method: &mut Method, serial, code, since| {
            method.held.push_back(Held {
                window: WINDOW,
                serial,
                code,
                pressed: true,
                since,
            })
        };
        let now = Instant::now();
        hold(&mut method, 4, 30, now);
        hold(&mut method, 5, 31, now);
        hold(&mut method, 6, 32, now);
        assert_eq!(method.deadline(), Some(now + LIMIT));
        // The first is not wanted, the second is taken; the third has no answer yet.
        method.bus.waiting.push_back(answered(4, false));
        method.bus.waiting.push_back(answered(5, true));
        let (said, alive) = method.heard();
        assert_eq!(
            said,
            [(
                WINDOW,
                Said::Key {
                    code: 30,
                    pressed: true
                }
            )]
        );
        assert!(alive);
        assert_eq!(method.held.len(), 1);
        // A service that keeps a key too long is gone, and the key is typed without it.
        method.held[0].since = now.checked_sub(LIMIT * 2).unwrap();
        let (said, alive) = method.heard();
        assert_eq!(
            said,
            [(
                WINDOW,
                Said::Key {
                    code: 32,
                    pressed: true
                }
            )]
        );
        assert!(!alive);
        assert!(method.held.is_empty());
    }

    #[test]
    fn what_the_service_settles_on_as_a_field_is_left_is_not_typed_into_the_next() {
        let (mut method, _service) = method();
        let mut settled = Writer::default();
        composed(&mut settled, "한");
        let commit = || Message {
            kind: SIGNAL,
            reply: None,
            path: context(WINDOW, 3).path,
            member: "CommitText".to_owned(),
            body: settled.0.clone(),
        };
        assert_eq!(method.focus(WINDOW, false), Some(()));
        assert_eq!(method.focus(WINDOW, true), Some(()));
        method.bus.waiting.push_back(commit());
        assert_eq!(method.heard(), (vec![], true));
        // The first call is answered: from here on it speaks of the field that is written in now.
        method.bus.waiting.push_back(answered(1, false));
        method.bus.waiting.push_back(commit());
        let text = Said::Commit("한".to_owned());
        assert_eq!(method.heard(), (vec![(WINDOW, text)], true));
    }

    #[test]
    fn what_is_composed_in_one_window_is_said_of_it_and_goes_with_it() {
        use std::io::Read as _;
        let (mut method, mut service) = method();
        method.contexts.push(context(OTHER, 4));
        let mut settled = Writer::default();
        composed(&mut settled, "한");
        let commit = |number: u32, serial| {
            let place = format!("/org/freedesktop/IBus/InputContext_{number}");
            let to = ("", place.as_str(), CONTEXT, "CommitText");
            let mut message = call(serial, UNANSWERED, to, "v", &settled.0);
            message[1] = SIGNAL;
            message
        };
        // The second is a window that has no context here.
        for (number, serial) in [(4, 1), (5, 2), (3, 3)] {
            service.write_all(&commit(number, serial)).unwrap();
        }
        let text = || Said::Commit("한".to_owned());
        assert_eq!(
            method.heard(),
            (vec![(OTHER, text()), (WINDOW, text())], true)
        );
        // A window that closes takes its keys and its context, and the other's stay.
        for window in [WINDOW, OTHER] {
            method.held.push_back(Held {
                window,
                serial: window,
                code: 30,
                pressed: true,
                since: Instant::now(),
            });
        }
        assert_eq!(method.close(WINDOW), Some(()));
        assert_eq!(
            method.close(WINDOW),
            Some(()),
            "and there is nothing left of it"
        );
        service.set_nonblocking(true).unwrap();
        let mut told = Vec::new();
        let _ = service.read_to_end(&mut told);
        let asked = message(&mut told).unwrap().unwrap();
        assert_eq!(asked.path, "/org/freedesktop/IBus/InputContext_3");
        assert_eq!(asked.member, "Destroy");
        assert!(told.is_empty());
        service.write_all(&commit(3, 4)).unwrap();
        assert_eq!(method.heard(), (vec![], true));
        assert_eq!((method.held.len(), method.contexts.len()), (1, 1));
    }

    #[test]
    fn a_service_that_hangs_up_is_gone() {
        let (mut method, service) = method();
        assert_eq!(
            method.heard(),
            (vec![], true),
            "nothing said, and still there"
        );
        drop(service);
        assert_eq!(method.heard(), (vec![], false));
    }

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
        let whole = signal("Enabled", "u", &body.0);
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
        composed(&mut body, "한");
        body.u32(1);
        body.u32(1);
        let mut reader = Reader::new(&body.0);
        assert_eq!(text(&mut reader).as_deref(), Some("한"));
        assert_eq!((reader.u32(), reader.u32()), (Some(1), Some(1)));
        assert_eq!(reader.at, body.0.len());
        assert_eq!(single("a{sv}s"), Some(5));
        assert_eq!(single("(s(ii)av)u"), Some(9));
        assert_eq!(single("aai"), Some(3));
        assert_eq!(single("(s"), None);
        // A value that nests deeper than any of this conversation is refused rather than followed.
        let mut deep = Writer::default();
        for _ in 0..40 {
            deep.signature("v");
        }
        let mut types = "v";
        assert_eq!(Reader::new(&deep.0).pass(&mut types, 8), None);
    }

    #[test]
    fn a_composition_is_said_when_what_the_field_shows_changes() {
        let mut method = context(WINDOW, 3);
        let mut said = Vec::new();
        let update = |text: &str, visible: u32| {
            let mut body = Writer::default();
            composed(&mut body, text);
            body.u32(text.chars().count() as u32);
            body.u32(visible);
            body.0
        };
        let hear =
            |method: &mut Context, member: &str, body: &[u8], said: &mut Vec<(u32, Said)>| {
                method.signal(member, &mut Reader::new(body), said)
            };
        hear(
            &mut method,
            "UpdatePreeditText",
            &update("ㅎ", 1),
            &mut said,
        );
        hear(
            &mut method,
            "UpdatePreeditText",
            &update("하", 1),
            &mut said,
        );
        hear(
            &mut method,
            "UpdatePreeditText",
            &update("하", 1),
            &mut said,
        );
        hear(&mut method, "HidePreeditText", &[], &mut said);
        hear(&mut method, "HidePreeditText", &[], &mut said);
        hear(&mut method, "ShowPreeditText", &[], &mut said);
        let mut settled = Writer::default();
        composed(&mut settled, "한");
        hear(&mut method, "CommitText", &settled.0, &mut said);
        // The service clears its composition after settling; the field already shows none.
        hear(&mut method, "UpdatePreeditText", &update("", 0), &mut said);
        let mut key = Writer::default();
        for value in [0xff0d, 28, RELEASED | 4] {
            key.u32(value);
        }
        hear(&mut method, "ForwardKeyEvent", &key.0, &mut said);
        assert_eq!(hear(&mut method, "CommitText", &[1, 2], &mut said), None);
        assert!(said.iter().all(|(window, _)| *window == WINDOW));
        let said: Vec<_> = said.into_iter().map(|(_, said)| said).collect();
        let preedit = |text: &str| Said::Preedit(text.to_owned());
        assert_eq!(
            said,
            [
                preedit("ㅎ"),
                preedit("하"),
                preedit(""),
                preedit("하"),
                Said::Commit("한".to_owned()),
                Said::Key {
                    code: 28,
                    pressed: false
                },
            ]
        );
    }

    #[test]
    fn an_address_names_a_socket_and_a_display_names_the_file_it_is_written_in() {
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
        assert_eq!(listing("abc", ":0").as_deref(), Some("abc-unix-0"));
        assert_eq!(listing("abc", ":12.0").as_deref(), Some("abc-unix-12"));
        assert_eq!(listing("abc", "far:3").as_deref(), Some("abc-far-3"));
        assert_eq!(listing("abc", "nothing"), None);
        assert_eq!(listing("abc", ":"), None);
    }
}
