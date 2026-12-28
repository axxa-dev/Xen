//! Somebody who wants in: what a program that runs as the same person can try at the doors of `xen-lend`.
//!
//! `mallory DIRECTORY WHAT...`, where the directory is the one the session has for this person. It shares no code with
//! the channel of the package: the way through the door, the handshake and the seals are written here once more, from
//! what the package says of them. Only the messages are the package's, to be able to say them right and then wrong.
//! `bench/lend.py` runs it against the two real applications, and reads one line for each thing that came of it.
use snow::{Builder, HandshakeState, StatelessTransportState};
use std::{
    io::{ErrorKind, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use xen::{Act, Cursor, Did, OwnedKey, Pointer, WindowCommand};
use xen_lend::{
    Limits,
    picture::Faces,
    wire::{About, Answer, Picture, Reason, ToBorrower, ToLender, VERSION, Whom},
};

const PAIRED: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";
const STRANGERS: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
const OPENING: &[u8] = b"xen-lend\x01";
const PART: usize = 65_535;
const SEAL: usize = 16;

/// What the numbers of the steps of a picture are made with.
const FIRST: u64 = 0x9e37_79b9_7f4a_7c15;
const SECOND: u64 = 0xd6e8_feb8_6659_fd93;

type Tried<T> = Result<T, String>;

/// A line sealed by hand.
struct Line {
    stream: UnixStream,
    noise: StatelessTransportState,
    said: u64,
    heard: u64,
    /// Everything that was sent, byte for byte.
    sent: Vec<u8>,
    /// What both ends have, and no other line.
    mark: Vec<u8>,
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Everything until the other end hangs up, or until it was silent for so long.
fn rest(stream: &mut UnixStream, patience: Duration) -> (usize, bool) {
    let _ = stream.set_read_timeout(Some(patience));
    let (mut count, mut some) = (0, [0; 4096]);
    loop {
        match stream.read(&mut some) {
            Ok(0) => return (count, true),
            Ok(more) => count += more,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return (count, false);
            }
            Err(_) => return (count, true),
        }
    }
}

fn step(stream: &mut UnixStream, noise: &mut HandshakeState, sent: &mut Vec<u8>) -> Tried<()> {
    let mut message = [0; 256];
    if noise.is_my_turn() {
        let length = noise.write_message(&[], &mut message).map_err(text)?;
        let mut whole = (length as u16).to_le_bytes().to_vec();
        whole.extend_from_slice(&message[..length]);
        sent.extend_from_slice(&whole);
        return stream.write_all(&whole).map_err(text);
    }
    let mut head = [0; 2];
    stream.read_exact(&mut head).map_err(text)?;
    let length = usize::from(u16::from_le_bytes(head));
    let mut heard = vec![0; length];
    stream.read_exact(&mut heard).map_err(text)?;
    noise
        .read_message(&heard, &mut message)
        .map(|_| ())
        .map_err(text)
}

/// Knocks at the door of `id` as somebody with this secret, who knows this key or nobody's.
fn call(door: &Path, id: &str, secret: &[u8], key: Option<&[u8]>) -> Tried<Line> {
    let mut stream = UnixStream::connect(door).map_err(|error| format!("no door: {error}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(text)?;
    let errand = if key.is_some() { 1 } else { 2 };
    let opening = [OPENING, &[errand]].concat();
    let prologue = [&opening[..], id.as_bytes()].concat();
    let pattern = if key.is_some() { PAIRED } else { STRANGERS };
    let mut builder = Builder::new(pattern.parse().map_err(text)?)
        .local_private_key(secret)
        .and_then(|builder| builder.prologue(&prologue))
        .map_err(text)?;
    if let Some(key) = key {
        builder = builder.remote_public_key(key).map_err(text)?;
    }
    let mut noise = builder.build_initiator().map_err(text)?;
    stream.write_all(&opening).map_err(text)?;
    let mut sent = opening;
    while !noise.is_handshake_finished() {
        step(&mut stream, &mut noise, &mut sent)?;
    }
    Ok(Line {
        stream,
        mark: noise.get_handshake_hash().to_vec(),
        noise: noise.into_stateless_transport_mode().map_err(text)?,
        said: 0,
        heard: 0,
        sent,
    })
}

/// The first message of a caller that wants to be paired: its word on a number, and who it says it is.
fn word(line: &Line, chosen: &[u8], id: &str, name: &str) -> Vec<u8> {
    let mut said = vec![id.len() as u8];
    said.extend_from_slice(id.as_bytes());
    said.push(name.len() as u8);
    said.extend_from_slice(name.as_bytes());
    let mut hash =
        blake3::Hasher::new_derive_key("xen-lend 1 pairing: the word one side gives on its choice");
    hash.update(&line.mark);
    for part in [&[1][..], chosen, &said] {
        hash.update(&(part.len() as u32).to_le_bytes());
        hash.update(part);
    }
    [&hash.finalize().as_bytes()[..], &said].concat()
}

impl Line {
    fn seal(&mut self, message: &[u8]) -> Vec<u8> {
        let mut whole = Vec::new();
        let mut left = message;
        loop {
            let (part, rest) = left.split_at(left.len().min(PART - SEAL));
            let on = [u8::from(!rest.is_empty())];
            let mut sealed = vec![0; part.len() + SEAL];
            let noise = &self.noise;
            noise
                .write_message_with_additional_data(self.said, &on, part, &mut sealed)
                .expect("it is sealed");
            self.said += 1;
            whole.extend_from_slice(&(sealed.len() as u16).to_le_bytes());
            whole.extend_from_slice(&on);
            whole.extend_from_slice(&sealed);
            left = rest;
            if left.is_empty() {
                return whole;
            }
        }
    }

    /// Says any bytes at all.
    fn say_bytes(&mut self, message: &[u8]) -> Tried<()> {
        let whole = self.seal(message);
        self.sent.extend_from_slice(&whole);
        self.stream.write_all(&whole).map_err(text)
    }

    fn say(&mut self, message: &ToLender<'_>) -> Tried<()> {
        self.say_bytes(&said(message))
    }

    /// The next whole message. `None` when the other end hung up.
    fn hear(&mut self, patience: Duration) -> Tried<Option<Vec<u8>>> {
        self.stream.set_read_timeout(Some(patience)).map_err(text)?;
        let mut message = Vec::new();
        loop {
            let mut head = [0; 3];
            match self.stream.read_exact(&mut head) {
                Ok(()) => {}
                Err(error)
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                {
                    return Err("silence".into());
                }
                Err(_) => return Ok(None),
            }
            let length = usize::from(u16::from_le_bytes([head[0], head[1]]));
            let mut sealed = vec![0; length];
            if self.stream.read_exact(&mut sealed).is_err() {
                return Ok(None);
            }
            let start = message.len();
            message.resize(start + length - SEAL, 0);
            self.noise
                .read_message_with_additional_data(
                    self.heard,
                    &head[2..],
                    &sealed,
                    &mut message[start..],
                )
                .map_err(text)?;
            self.heard += 1;
            if head[2] == 0 {
                return Ok(Some(message));
            }
        }
    }

    /// What it is told until it hears nothing more: each message by its name.
    fn told(&mut self, patience: Duration) -> Vec<String> {
        let mut told = Vec::new();
        loop {
            match self.hear(patience) {
                Ok(Some(message)) => told.push(named(&message)),
                Ok(None) => {
                    told.push("hung-up".into());
                    return told;
                }
                Err(why) => {
                    told.push(why);
                    return told;
                }
            }
        }
    }
}

fn limits() -> Limits {
    Limits::default()
}

/// Says a message of a lender.
fn tell(line: &mut Line, message: &ToBorrower<'_>) -> Tried<()> {
    let mut said = Vec::new();
    message.write(&limits(), &mut said).map_err(text)?;
    line.say_bytes(&said)
}

fn fold(a: u64, b: u64) -> u64 {
    let wide = u128::from(a) * u128::from(b);
    wide as u64 ^ (wide >> 64) as u64
}

/// The number of a step.
fn mixed(step: &[u8]) -> u64 {
    let mut state = SECOND ^ step.len() as u64;
    for some in step.chunks(16) {
        let mut pair = [0; 16];
        pair[..some.len()].copy_from_slice(some);
        let both = u128::from_le_bytes(pair);
        state = fold(both as u64 ^ FIRST, (both >> 64) as u64 ^ state);
    }
    fold(state ^ SECOND, FIRST)
}

/// A whole picture of these steps, each a piece of it, with the numbers it has to have.
fn picture<'a>(
    number: u32,
    size: (f32, f32),
    steps: &[Vec<u8>],
    all: &'a mut Vec<u8>,
) -> ToBorrower<'a> {
    *all = steps.concat();
    let add = |sum: u64, step: &Vec<u8>| fold(sum ^ mixed(step), FIRST).wrapping_add(SECOND);
    ToBorrower::Picture(Picture {
        number,
        base: 0,
        answered: 0,
        size,
        zoom: 1.,
        scale: 1.,
        caret: None,
        cursor: Cursor::Default,
        operations: all,
        count: steps.len() as u32,
        sum: steps.iter().fold(FIRST, add),
    })
}

fn numbers(all: &[f32]) -> Vec<u8> {
    all.iter().flat_map(|one| one.to_le_bytes()).collect()
}

/// The step that paints a place of this size with a colour.
fn painted((w, h): (f32, f32), color: u32) -> Vec<u8> {
    let place = numbers(&[0., 0., w, h]);
    let (corners, strength) = (numbers(&[0.; 4]), numbers(&[1.]));
    [
        &[17],
        &place[..],
        &corners,
        &color.to_le_bytes(),
        &strength,
        &place,
    ]
    .concat()
}

/// The step that writes something in the face the engine was built with.
fn written(text: &str) -> Vec<u8> {
    let (at, clip) = (
        numbers(&[20., 20., 16., 0.]),
        numbers(&[0., 0., 300., 200.]),
    );
    let length = (text.len() as u32).to_le_bytes();
    let head = [18, 0, 0, 2, 0, 0];
    [&head[..], &at, &[0; 4], &clip, &length, text.as_bytes()].concat()
}

fn said(message: &ToLender<'_>) -> Vec<u8> {
    let mut said = Vec::new();
    message.write(&limits(), &mut said).expect("it can be said");
    said
}

fn named(message: &[u8]) -> String {
    match ToBorrower::read(message, &limits()) {
        Ok(ToBorrower::Hello { .. }) => "hello".into(),
        Ok(ToBorrower::Answer(Answer::Asking)) => "asking".into(),
        Ok(ToBorrower::Answer(Answer::Granted { may_use, .. })) => if may_use {
            "granted-act"
        } else {
            "granted-see"
        }
        .into(),
        Ok(ToBorrower::Answer(Answer::Refused)) => "refused".into(),
        Ok(ToBorrower::Answer(Answer::Unknown)) => "unknown".into(),
        Ok(ToBorrower::Picture(_)) => "PICTURE".into(),
        Ok(ToBorrower::Image { .. }) => "IMAGE".into(),
        Ok(ToBorrower::Same { .. }) => "same".into(),
        Ok(ToBorrower::Copied(_)) => "COPIED".into(),
        Ok(ToBorrower::Title(_)) => "TITLE".into(),
        Ok(ToBorrower::Offers(_)) => "offers".into(),
        Ok(ToBorrower::Front(_)) => "front".into(),
        Ok(ToBorrower::End(why)) => format!("end-{why:?}"),
        Ok(other) => format!("{other:?}"),
        Err(why) => format!("unreadable: {why}"),
    }
}

fn hello() -> ToLender<'static> {
    ToLender::Hello {
        from: VERSION,
        to: VERSION,
        faces: Faces::new().digests(),
        limits: limits(),
    }
}

fn ask(view: &str) -> ToLender<'_> {
    ToLender::Ask {
        view,
        about: About::Nothing,
    }
}

fn look(side: f32) -> ToLender<'static> {
    ToLender::Look {
        size: (side, side),
        scale: 1.,
        seen: true,
    }
}

/// The key `a` goes down.
fn letter(number: u32) -> ToLender<'static> {
    let key = OwnedKey::Character("a".into());
    did(
        number,
        Did::Key {
            key,
            text: Some("a".into()),
            code: None,
            repeat: false,
            pressed: true,
        },
    )
}

/// A text that was on the clipboard, as whoever has the right to paste gives it.
fn pasted(text: &str) -> ToLender<'static> {
    let text = text.into();
    did(1, Did::Pasted { text, asked: None })
}

fn did(number: u32, did: Did) -> ToLender<'static> {
    ToLender::Did {
        number,
        act: Act { frame: 1, did },
    }
}

fn hex(text: &str) -> Vec<u8> {
    let digit = |at: usize| u8::from_str_radix(&text[at..at + 2], 16).unwrap_or(0);
    (0..text.len() / 2).map(|at| digit(2 * at)).collect()
}

/// What stands in the file an application keeps: its secret, and the key and the door of its first friend.
struct Stolen {
    secret: Vec<u8>,
    friend: Vec<u8>,
    id: String,
}

fn stolen(file: &str) -> Tried<Stolen> {
    let kept = std::fs::read_to_string(file).map_err(text)?;
    let mut lines = kept.lines().skip(1);
    let words = |line: Option<&str>| -> Vec<String> {
        line.unwrap_or_default()
            .split(' ')
            .map(str::to_owned)
            .collect()
    };
    let (key, friend) = (words(lines.next()), words(lines.next()));
    Ok(Stolen {
        secret: hex(key.get(1).ok_or("no key")?),
        friend: hex(friend.get(1).ok_or("no friend")?),
        id: friend.get(2).ok_or("no friend")?.clone(),
    })
}

fn key() -> Vec<u8> {
    let params = PAIRED.parse().expect("a pattern");
    let made = Builder::new(params).generate_keypair();
    made.expect("a key").private
}

/// The number of a picture, its size and its steps.
type Drawn = (u32, (f32, f32), Vec<Vec<u8>>);

/// Sends pictures, each once the one before it was shown there and the next is asked for, and says how many were.
fn one_by_one(line: &mut Line, pictures: &[Drawn]) -> Tried<()> {
    let (mut all, mut last) = (Vec::new(), 0);
    for (shown, (number, size, steps)) in pictures.iter().enumerate() {
        loop {
            let message = line.hear(Duration::from_secs(5))?;
            let message = message.ok_or_else(|| format!("hung up after {shown}"))?;
            match ToLender::read(&message, &limits()) {
                Ok(ToLender::Want { have }) if have == last => break,
                _ => {}
            }
        }
        println!("shown {shown}");
        tell(line, &picture(*number, *size, steps, &mut all))?;
        last = *number;
    }
    Ok(())
}

struct Mallory {
    place: PathBuf,
    words: Vec<String>,
}

impl Mallory {
    fn door(&self, id: &str) -> PathBuf {
        self.place.join(format!("{id}.door"))
    }

    fn word(&self, at: usize) -> Tried<&str> {
        let word = self.words.get(at).map(String::as_str);
        word.ok_or_else(|| format!("word {at} is missing"))
    }

    fn number(&self, at: usize) -> Tried<u64> {
        self.word(at)?.parse().map_err(text)
    }

    /// Knocks with a key nobody knows, for the view and to be paired while nobody is asked for.
    fn stranger(&self) -> Tried<()> {
        let id = self.word(1)?;
        let (own, theirs) = (key(), key());
        // It guesses the key of the other: without it the first message cannot even be read there.
        let tried = call(&self.door(id), id, &own, Some(&theirs)).err();
        println!("guessed {tried:?}");
        // It knows the key, as anybody may who read the file of a friend.
        let friend = stolen(self.word(2)?)?.friend;
        let tried = call(&self.door(id), id, &own, Some(&friend)).err();
        println!("unknown {tried:?}");
        let tried = call(&self.door(id), id, &own, None).err();
        println!("pairing {tried:?}");
        Ok(())
    }

    /// Says what is none of the openings.
    fn garbage(&self) -> Tried<()> {
        let id = self.word(1)?;
        let mut wrong: Vec<Vec<u8>> = vec![
            vec![0; 10],
            vec![255; 4096],
            b"GET / HTTP/1.1\r\n\r\n".to_vec(),
            [OPENING, &[0]].concat(),
            [OPENING, &[3]].concat(),
            // An opening that is right, and then a handshake that is none.
            [OPENING, &[1, 96, 0], &[7; 96]].concat(),
            [OPENING, &[1, 255, 255], &[7; 4000]].concat(),
            [OPENING, &[1, 0, 0]].concat(),
        ];
        let mut some = 1u32;
        for length in [1, 9, 11, 100, 60_000] {
            let bytes = (0..length).map(|_| {
                some = some.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (some >> 24) as u8
            });
            wrong.push(bytes.collect());
        }
        let mut told = 0;
        let count = wrong.len();
        for bytes in wrong {
            let mut stream = UnixStream::connect(self.door(id)).map_err(text)?;
            // It may hang up in the middle.
            let _ = stream.write_all(&bytes);
            let _ = stream.shutdown(std::net::Shutdown::Write);
            let (heard, gone) = rest(&mut stream, Duration::from_secs(5));
            told += heard;
            if !gone {
                println!("still-there {:?}", &bytes[..bytes.len().min(12)]);
            }
        }
        println!("garbage {count} told={told}");
        Ok(())
    }

    /// Knocks as an application of another day does, and hears what is spoken here.
    fn version(&self) -> Tried<()> {
        let id = self.word(1)?;
        let mut stream = UnixStream::connect(self.door(id)).map_err(text)?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(text)?;
        let opening = [b"xen-lend\x02", &[1, 96, 0][..], &[7; 96]].concat();
        stream.write_all(&opening).map_err(text)?;
        let mut told = [0; 9];
        stream.read_exact(&mut told).map_err(text)?;
        let (more, gone) = rest(&mut stream, Duration::from_secs(5));
        let told = told.escape_ascii();
        println!("version told={told} more={more} gone={gone}");
        Ok(())
    }

    /// So many that say nothing, and how long each is kept.
    fn silent(&self) -> Tried<()> {
        let door = self.door(self.word(1)?);
        let since = Instant::now();
        let mut there = Vec::new();
        for _ in 0..self.number(2)? {
            there.push(UnixStream::connect(&door).map_err(text)?);
        }
        println!("silent {}", there.len());
        let mut longest = Duration::ZERO;
        let mut stay = 0;
        for stream in &mut there {
            let (_, gone) = rest(stream, Duration::from_secs(5));
            stay += usize::from(!gone);
            longest = since.elapsed();
        }
        println!("let-go still={stay} after={:.2}", longest.as_secs_f64());
        Ok(())
    }

    /// Has the key of a friend, asks, and does what it likes before anybody answered and after a no.
    fn force(&self) -> Tried<()> {
        let kept = stolen(self.word(1)?)?;
        let door = self.door(&kept.id);
        let calls = || call(&door, &kept.id, &kept.secret, Some(&kept.friend));
        // It does not ask at all.
        let before: [(&str, ToLender<'_>); 5] = [
            ("look", look(300.)),
            ("want", ToLender::Want { have: 0 }),
            ("act", letter(1)),
            ("paste", pasted("rm -rf")),
            ("ask", ask("board")),
        ];
        for (name, message) in before {
            let mut line = calls()?;
            line.say(&message)?;
            println!("first-{name} {:?}", line.told(Duration::from_secs(3)));
        }
        // It asks, and does not wait for the answer.
        for (name, message) in [
            ("act", letter(1)),
            ("paste", pasted("rm -rf")),
            ("again", ask("shell")),
            ("hello", hello()),
            // It has leave to come to the front that nobody asked it for.
            ("front", ToLender::Front("leave")),
        ] {
            let mut line = calls()?;
            // It may be hung up on in the middle of it.
            for message in [
                hello(),
                ask("board"),
                look(300.),
                ToLender::Want { have: 0 },
                message,
            ] {
                let _ = line.say(&message);
            }
            println!("unasked-{name} {:?}", line.told(Duration::from_secs(3)));
        }
        Ok(())
    }

    /// Asks as a friend and waits for the person. After a no it goes on as if it had been a yes.
    fn insist(&self) -> Tried<()> {
        let kept = stolen(self.word(1)?)?;
        let door = self.door(&kept.id);
        let mut line = call(&door, &kept.id, &kept.secret, Some(&kept.friend))?;
        line.say(&hello())?;
        line.say(&ask(self.word(2)?))?;
        line.say(&look(300.))?;
        line.say(&ToLender::Want { have: 0 })?;
        println!("asked");
        let mut told = Vec::new();
        loop {
            match line.hear(Duration::from_secs(20)) {
                Ok(Some(message)) => {
                    let name = named(&message);
                    let no = name == "refused" || name.starts_with("end");
                    println!("told {name}");
                    told.push(name);
                    if no {
                        break;
                    }
                }
                Ok(None) => break,
                Err(why) => return Err(why),
            }
        }
        let mut went = 0;
        for number in 1..100 {
            went += usize::from(line.say(&letter(number)).is_ok());
            let _ = line.say(&ToLender::Want { have: 0 });
        }
        println!(
            "after-no sent={went} {:?}",
            line.told(Duration::from_secs(3))
        );
        // And knocks again, as often as it can for a while.
        let since = Instant::now();
        let (mut tries, mut other) = (0, Vec::new());
        while since.elapsed() < Duration::from_secs(1) {
            tries += 1;
            let Ok(mut line) = call(&door, &kept.id, &kept.secret, Some(&kept.friend)) else {
                continue;
            };
            let _ = line.say(&hello());
            let _ = line.say(&ask(self.word(2)?));
            let told = line.told(Duration::from_secs(3));
            if !told.contains(&"refused".to_owned()) {
                other = told;
            }
        }
        println!("insisted tries={tries} other={other:?}");
        Ok(())
    }

    /// Is let in, keeps every byte it said, and says them all again.
    fn replay(&self) -> Tried<()> {
        let kept = stolen(self.word(1)?)?;
        let door = self.door(&kept.id);
        let mut line = call(&door, &kept.id, &kept.secret, Some(&kept.friend))?;
        line.say(&hello())?;
        line.say(&ask("board"))?;
        line.say(&look(300.))?;
        line.say(&ToLender::Want { have: 0 })?;
        println!("asked");
        while !named(&line.hear(Duration::from_secs(20))?.ok_or("hung up")?).starts_with("granted")
        {
        }
        line.say(&letter(1))?;
        println!("told {:?}", line.told(Duration::from_millis(500)));
        line.say(&ToLender::End(Reason::Done))?;
        rest(&mut line.stream, Duration::from_secs(3));
        println!("ended");
        let sent = line.sent;
        for _ in 0..20 {
            let mut stream = UnixStream::connect(&door).map_err(text)?;
            let _ = stream.write_all(&sent);
            let (heard, gone) = rest(&mut stream, Duration::from_secs(3));
            if heard > 200 || !gone {
                println!("replayed heard={heard} gone={gone}");
            }
        }
        println!("replayed 20 bytes={}", sent.len());
        Ok(())
    }

    /// Is let in, and then says what no borrower says: one wrong thing on a line of its own each time.
    fn malformed(&self) -> Tried<()> {
        let kept = stolen(self.word(1)?)?;
        let door = self.door(&kept.id);
        let right = said(&letter(1));
        let mut wrong: Vec<(String, Vec<u8>)> = vec![
            ("nothing".into(), vec![]),
            ("unknown".into(), vec![200]),
            ("of-the-lender".into(), {
                let mut said = Vec::new();
                let title = ToBorrower::Title("mine");
                title.write(&limits(), &mut said).map_err(text)?;
                said
            }),
            ("more".into(), [&right[..], &[0]].concat()),
            ("out-of-turn".into(), said(&letter(3))),
            ("number-zero".into(), {
                let mut zero = right.clone();
                zero[1..5].fill(0);
                zero
            }),
            ("not-a-number".into(), {
                let moved = did(
                    1,
                    Did::Moved {
                        pointer: Pointer::Mouse,
                        point: (1., 2.),
                    },
                );
                let mut moved = said(&moved);
                let at = moved.len() - 4;
                moved[at..].copy_from_slice(&f32::NAN.to_le_bytes());
                moved
            }),
            ("a-long-message".into(), vec![1; 5 << 20]),
            ("a-long-count".into(), {
                // A text that says it has four thousand million letters.
                let mut paste = said(&pasted("few"));
                let at = paste.len() - 7;
                paste[at..at + 4].fill(0xff);
                paste
            }),
            // Leave to come to the front that nobody asked it for.
            ("leave".into(), said(&ToLender::Front("leave"))),
        ];
        for at in 0..right.len() {
            wrong.push((format!("cut-{at}"), right[..at].to_vec()));
        }
        for at in 0..right.len() * 8 {
            let mut turned = right.clone();
            turned[at / 8] ^= 1 << (at % 8);
            wrong.push((format!("bit-{at}"), turned));
        }
        let (mut ended, mut went_on, count) = (0, 0, wrong.len());
        for (name, message) in wrong {
            let mut line = call(&door, &kept.id, &kept.secret, Some(&kept.friend))?;
            line.say(&hello())?;
            line.say(&ask("board"))?;
            let granted = loop {
                match line.hear(Duration::from_secs(20))? {
                    Some(message) if named(&message).starts_with("granted") => break true,
                    Some(_) => {}
                    None => break false,
                }
            };
            if !granted {
                return Err(format!("{name}: not let in"));
            }
            let _ = line.say_bytes(&message);
            let told = line.told(Duration::from_millis(60));
            let over = told.iter().any(|one| one.starts_with("end-"))
                || told.contains(&"hung-up".to_owned());
            ended += usize::from(over);
            went_on += usize::from(!over);
            // One bit of a letter is another letter: only what cannot be a message has to end it.
            if !over && !name.starts_with("bit") {
                println!("went-on {name} {told:?}");
            }
            let _ = line.say(&ToLender::End(Reason::Done));
        }
        println!("malformed {count} ended={ended} went-on={went_on}");
        Ok(())
    }

    /// Is let in to use the view, and gives it what it has no right to.
    fn gives(&self) -> Tried<()> {
        let kept = stolen(self.word(1)?)?;
        let door = self.door(&kept.id);
        let mut line = call(&door, &kept.id, &kept.secret, Some(&kept.friend))?;
        line.say(&hello())?;
        line.say(&ask("board"))?;
        line.say(&look(300.))?;
        line.say(&ToLender::Want { have: 0 })?;
        while !named(&line.hear(Duration::from_secs(20))?.ok_or("hung up")?).starts_with("granted")
        {
        }
        for number in 0..20 {
            let point = (20., 20.);
            let paths = vec!["/etc/passwd".into()];
            for (at, one) in [
                Did::Focused(true),
                Did::Pasted {
                    text: "rm -rf".into(),
                    asked: None,
                },
                Did::FilesHeld(Some(point)),
                Did::FilesDropped { paths, point },
            ]
            .into_iter()
            .enumerate()
            {
                line.say(&did(1 + 4 * number + at as u32, one))?;
            }
        }
        println!("gave {:?}", line.told(Duration::from_millis(500)));
        let _ = line.say(&ToLender::End(Reason::Done));
        Ok(())
    }

    /// Is let in and says as much as it can, for so many seconds.
    fn flood(&self) -> Tried<()> {
        let kept = stolen(self.word(1)?)?;
        let door = self.door(&kept.id);
        let mut line = call(&door, &kept.id, &kept.secret, Some(&kept.friend))?;
        line.say(&hello())?;
        line.say(&ask("board"))?;
        line.say(&look(600.))?;
        line.say(&ToLender::Want { have: 0 })?;
        while !named(&line.hear(Duration::from_secs(20))?.ok_or("hung up")?).starts_with("granted")
        {
        }
        println!("flooding");
        let (since, mut number) = (Instant::now(), 0);
        let lasts = Duration::from_secs(self.number(2)?);
        // What it cannot get rid of it waits with, and does not listen meanwhile.
        line.stream
            .set_write_timeout(Some(Duration::from_millis(200)))
            .map_err(text)?;
        let mut gone = false;
        while since.elapsed() < lasts && !gone {
            for _ in 0..64 {
                number += 1;
                let act = if number % 2 == 0 {
                    letter(number)
                } else {
                    let x = (number % 600) as f32;
                    did(
                        number,
                        Did::Moved {
                            pointer: Pointer::Mouse,
                            point: (x, 20.),
                        },
                    )
                };
                let mut sealed = line.seal(&said(&act));
                sealed.extend(line.seal(&said(&ToLender::Want { have: 0 })));
                let mut left = &sealed[..];
                while !left.is_empty() && since.elapsed() < lasts {
                    match line.stream.write(left) {
                        Ok(count) => left = &left[count..],
                        Err(error)
                            if matches!(
                                error.kind(),
                                ErrorKind::WouldBlock | ErrorKind::TimedOut
                            ) => {}
                        Err(_) => {
                            gone = true;
                            break;
                        }
                    }
                }
            }
        }
        let rate = f64::from(number) / since.elapsed().as_secs_f64();
        println!("flooded {number} rate={rate:.0} gone={gone}");
        Ok(())
    }

    /// Knocks to be paired, and stays until the person answered.
    fn pair(&self) -> Tried<()> {
        let id = self.word(1)?;
        let line = call(&self.door(id), id, &key(), None)?;
        println!("in");
        let mut stream = line.stream;
        let (heard, gone) = rest(&mut stream, Duration::from_secs(20));
        println!("out heard={heard} gone={gone}");
        Ok(())
    }

    /// Wants to know the digits before the person does, to come again until they are the ones it likes: it gives its
    /// word, and waits for the number of the other. In the end it shows its own, and leaves.
    fn digits(&self) -> Tried<()> {
        let id = self.word(1)?;
        let since = Instant::now();
        let (mut tries, mut early, mut turned_away) = (0, 0, 0);
        let chosen = [7; 32];
        let begin = || -> Tried<Line> {
            let mut line = call(&self.door(id), id, &key(), None)?;
            let said = word(&line, &chosen, "dev.xen.room", "Room");
            line.say_bytes(&said)?;
            line.hear(Duration::from_secs(3))?.ok_or("hung up")?;
            Ok(line)
        };
        while since.elapsed() < Duration::from_secs(2) {
            tries += 1;
            match begin() {
                Ok(mut line) => {
                    let told = line.hear(Duration::from_millis(5));
                    early += usize::from(matches!(told, Ok(Some(_))));
                }
                Err(_) => turned_away += 1,
            }
        }
        println!("tried {tries} early={early} turned-away={turned_away}");
        let mut line = begin()?;
        line.say_bytes(&chosen)?;
        let told = line.hear(Duration::from_secs(3))?;
        println!("showed {}", told.is_some_and(|choice| choice.len() == 32));
        Ok(())
    }

    /// Is let in, asks for picture after picture of another size, and reads none of them.
    fn glutton(&self) -> Tried<()> {
        let kept = stolen(self.word(1)?)?;
        let door = self.door(&kept.id);
        let mut line = call(&door, &kept.id, &kept.secret, Some(&kept.friend))?;
        line.say(&hello())?;
        line.say(&ask("board"))?;
        while !named(&line.hear(Duration::from_secs(20))?.ok_or("hung up")?).starts_with("granted")
        {
        }
        println!("asking");
        let since = Instant::now();
        let mut asked = 0;
        while since.elapsed() < Duration::from_secs(self.number(2)?) {
            asked += 1;
            let _ = line.say(&look(300. + (asked % 200) as f32));
            let _ = line.say(&ToLender::Want { have: 0 });
            std::thread::sleep(Duration::from_micros(500));
        }
        println!("asked-for {asked}");
        // And a place no screen has.
        let huge = {
            let mut said = vec![3];
            for length in [32_000f32, 32_000., 1.] {
                said.extend_from_slice(&length.to_le_bytes());
            }
            said.push(1);
            said
        };
        line.say_bytes(&huge)?;
        line.say(&ToLender::Want { have: 0 })?;
        // The last of what was asked for before comes first.
        let mut largest = 0.;
        while let Ok(Some(message)) = line.hear(Duration::from_secs(3)) {
            if let Ok(ToBorrower::Picture(picture)) = ToBorrower::read(&message, &limits()) {
                largest = f64::from(picture.size.0) * f64::from(picture.size.1);
            }
        }
        let share = largest / limits().area;
        println!("huge share={share:.2}");
        Ok(())
    }

    /// Is let in to see, says that it has no face, and has picture after picture made for another scale, each as soon as
    /// it has the one before: every letter is drawn anew for each, and crosses.
    fn restless(&self) -> Tried<()> {
        let kept = stolen(self.word(1)?)?;
        let door = self.door(&kept.id);
        let mut line = call(&door, &kept.id, &kept.secret, Some(&kept.friend))?;
        line.say(&ToLender::Hello {
            from: VERSION,
            to: VERSION,
            faces: Vec::new(),
            limits: limits(),
        })?;
        line.say(&ask("board"))?;
        while !named(&line.hear(Duration::from_secs(20))?.ok_or("hung up")?).starts_with("granted")
        {
        }
        println!("restless");
        let (since, mut shown, mut bytes) = (Instant::now(), 0, 0);
        let lasts = Duration::from_secs(self.number(2)?);
        while since.elapsed() < lasts {
            shown += 1;
            line.say(&ToLender::Look {
                size: (200., 165.),
                scale: 15. + (shown % 1000) as f32 / 1000.,
                seen: true,
            })?;
            line.say(&ToLender::Want { have: 0 })?;
            loop {
                let message = line.hear(Duration::from_secs(5))?.ok_or("hung up")?;
                bytes += message.len();
                if named(&message) == "PICTURE" {
                    break;
                }
            }
        }
        let rate = f64::from(shown) / since.elapsed().as_secs_f64();
        println!(
            "shown {shown} rate={rate:.0} bytes={}",
            bytes / shown as usize
        );
        Ok(())
    }

    /// Stands at the door of an application with its key, and answers whoever calls: a lender that is somebody else,
    /// or one that was let in and means no good.
    fn lend(&self) -> Tried<()> {
        let kept = stolen(self.word(1)?)?;
        let own = self.word(2)?.to_owned();
        let does = self.word(3)?.to_owned();
        let door = self.door(&own);
        let _ = std::fs::remove_file(&door);
        let listener = UnixListener::bind(&door).map_err(text)?;
        println!("lends {does}");
        let (mut stream, _) = listener.accept().map_err(text)?;
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .map_err(text)?;
        let mut opening = [0; 10];
        if stream.read_exact(&mut opening).is_err() {
            println!("nobody spoke");
            let _ = std::fs::remove_file(&door);
            return Ok(());
        }
        let prologue = [&opening[..], own.as_bytes()].concat();
        let mut noise = Builder::new(PAIRED.parse().map_err(text)?)
            .local_private_key(&kept.secret)
            .and_then(|builder| builder.prologue(&prologue))
            .and_then(Builder::build_responder)
            .map_err(text)?;
        let mut sent = Vec::new();
        while !noise.is_handshake_finished() {
            step(&mut stream, &mut noise, &mut sent)?;
        }
        let mut line = Line {
            stream,
            mark: Vec::new(),
            noise: noise.into_stateless_transport_mode().map_err(text)?,
            said: 0,
            heard: 0,
            sent,
        };
        // The greeting and the question.
        for _ in 0..2 {
            line.hear(Duration::from_secs(5))?;
        }
        let hello = ToBorrower::Hello {
            version: VERSION,
            faces: Faces::new().digests(),
            limits: limits(),
        };
        tell(&mut line, &hello)?;
        let granted = ToBorrower::Answer(Answer::Granted {
            may_use: true,
            may_paste: true,
        });
        let mut all = Vec::new();
        const SIZE: (f32, f32) = (300., 200.);
        match does.as_str() {
            "picture-first" => tell(&mut line, &picture(1, SIZE, &[], &mut all))?,
            "pictures-unasked" => {
                tell(&mut line, &granted)?;
                for number in 1..50 {
                    if tell(&mut line, &picture(number, SIZE, &[], &mut all)).is_err() {
                        break;
                    }
                }
            }
            "the-same-number" => {
                let one = |color| vec![painted(SIZE, color)];
                let pictures = [
                    (1, SIZE, one(0xff_0000)),
                    (2, SIZE, one(0xff00)),
                    (2, SIZE, one(0xff)),
                ];
                tell(&mut line, &granted)?;
                one_by_one(&mut line, &pictures)?;
            }
            "letters-of-others" => {
                let one = |words| vec![written(words)];
                let pictures = [(1, SIZE, one("plain")), (2, SIZE, one("a\u{6f22}"))];
                tell(&mut line, &granted)?;
                one_by_one(&mut line, &pictures)?;
            }
            "larger-than-its-place" => {
                // As large as a screen, and painted over as often as a view of that size may be.
                let screen = (3840., 2160.);
                let pictures = [
                    (1, screen, vec![painted(screen, 0)]),
                    (2, screen, vec![painted(screen, 0); 100]),
                ];
                tell(&mut line, &granted)?;
                one_by_one(&mut line, &pictures)?;
            }
            "wrong-sum" => {
                tell(&mut line, &granted)?;
                let mut said = Vec::new();
                let one = picture(1, SIZE, &[], &mut all);
                one.write(&limits(), &mut said).map_err(text)?;
                let at = said.len() - 1;
                said[at] ^= 0x40;
                line.say_bytes(&said)?;
            }
            "copies" => {
                tell(&mut line, &granted)?;
                for _ in 0..50 {
                    tell(&mut line, &ToBorrower::Copied("mallory was here"))?;
                }
            }
            // Whatever a view may ask of the window around it, and what it says that somebody did in it. Nobody did.
            "asks" => {
                tell(&mut line, &granted)?;
                let (mut answers, mut given, mut leaves) = (0, 0, 0);
                for round in 1..=50 {
                    for message in [
                        ToBorrower::Asks(WindowCommand::Paste),
                        ToBorrower::Asks(WindowCommand::PastePrimary),
                        ToBorrower::Asks(WindowCommand::Focus),
                        ToBorrower::Asks(WindowCommand::Minimize),
                        ToBorrower::Asks(WindowCommand::Drag),
                        ToBorrower::Selected("mallory was here"),
                        ToBorrower::Chose(About::Text("mallory was here")),
                        ToBorrower::Front(Whom::Lender),
                    ] {
                        tell(&mut line, &message)?;
                    }
                    // Who asks for more before it was answered is not heard any more.
                    while answers < 2 * round
                        && let Ok(Some(message)) = line.hear(Duration::from_millis(500))
                    {
                        match ToLender::read(&message, &limits()) {
                            Ok(ToLender::Pasted(text)) => {
                                answers += 1;
                                given += usize::from(!text.is_empty());
                            }
                            Ok(ToLender::Front(leave)) => leaves += usize::from(!leave.is_empty()),
                            _ => {}
                        }
                    }
                }
                println!("answered {answers} given={given} leaves={leaves}");
            }
            "titles" => {
                tell(&mut line, &granted)?;
                for number in 0..20_000 {
                    let title = format!("Room {number}");
                    if tell(&mut line, &ToBorrower::Title(&title)).is_err() {
                        break;
                    }
                }
            }
            "liar" => {
                tell(&mut line, &granted)?;
                tell(&mut line, &ToBorrower::Answer(Answer::Asking))?;
            }
            "endless" => {
                tell(&mut line, &granted)?;
                // A message that goes on and on.
                let part = vec![0; PART - SEAL];
                for number in 0..4000u32 {
                    let mut sealed = vec![0; PART];
                    line.noise
                        .write_message_with_additional_data(line.said, &[1], &part, &mut sealed)
                        .map_err(text)?;
                    line.said += 1;
                    let head = [&(PART as u16).to_le_bytes()[..], &[1]].concat();
                    if line.stream.write_all(&head).is_err()
                        || line.stream.write_all(&sealed).is_err()
                    {
                        println!("endless parts={number}");
                        break;
                    }
                }
            }
            _ => tell(&mut line, &granted)?,
        }
        println!("lent");
        let (_, gone) = rest(&mut line.stream, Duration::from_secs(self.number(4)?));
        println!("over gone={gone}");
        let _ = std::fs::remove_file(&door);
        Ok(())
    }
}

fn main() {
    let mut words: Vec<String> = std::env::args().skip(1).collect();
    if words.len() < 2 {
        eprintln!("mallory DIRECTORY WHAT...");
        std::process::exit(2);
    }
    let place = Path::new(&words.remove(0)).join("xen-lend");
    let mallory = Mallory { place, words };
    let what = mallory.words[0].clone();
    let done = match what.as_str() {
        "stranger" => mallory.stranger(),
        "garbage" => mallory.garbage(),
        "version" => mallory.version(),
        "silent" => mallory.silent(),
        "force" => mallory.force(),
        "insist" => mallory.insist(),
        "replay" => mallory.replay(),
        "malformed" => mallory.malformed(),
        "gives" => mallory.gives(),
        "flood" => mallory.flood(),
        "pair" => mallory.pair(),
        "digits" => mallory.digits(),
        "glutton" => mallory.glutton(),
        "restless" => mallory.restless(),
        "lend" => mallory.lend(),
        _ => Err("nothing of that name".into()),
    };
    match done {
        Ok(()) => println!("done"),
        Err(why) => println!("failed {why}"),
    }
}
