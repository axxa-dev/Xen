//! The two handshakes: with an application that is paired, and with one that is about to be.
//!
//! Both are Noise as it is published and made, not ours (<https://noiseprotocol.org/noise.html>). `IK` is for two that
//! know each other: the caller says who it is in a way only the one it calls can read, and is answered only if that one
//! knows it. `XX` is for two that do not, while the person has opened pairing: it gives them a line that nobody listens
//! on, and [`pair`](super::pair) finds out who is at the other end of it.
//!
//! Nothing but the handshake is in its messages. What the caller sends first can be sent again by whoever saw it, so
//! nothing may be done for a caller before its first message on the line itself.
//!
//! A caller that opens with another version is told the one that is spoken here, and nothing else: it can say to its
//! person why the two cannot talk, or call again in that one. Everybody else who does not open as is written here is
//! hung up on without a word.
use super::{Line, Lost, line::patience};
use crate::{
    Id, Key,
    secret::{PAIRED, Secret},
};
use nix::{
    errno::Errno,
    poll::{PollFd, PollFlags, poll},
};
use snow::{Builder, HandshakeState, params::NoiseParams};
use std::{
    io::{ErrorKind, Read, Write},
    os::{fd::AsFd, unix::net::UnixStream},
    time::Instant,
};

const STRANGERS: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
/// What a caller says before anything else. The last byte but one is the version of all that is in this module.
const OPENING: [u8; 9] = *b"xen-lend\x01";
/// The longest message of either handshake is 96 bytes.
const LONGEST: usize = 128;
// An answer begins with its length. What a door of another version says begins with its name, which is none.
const _: () = assert!(u16::from_le_bytes([OPENING[0], OPENING[1]]) as usize > LONGEST);

/// What a caller comes for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Errand {
    /// To ask for a view. The two are paired.
    Ask = 1,
    /// To be paired.
    Pair = 2,
}

/// Two applications that have shaken hands.
pub(crate) struct Met {
    pub line: Line,
    pub errand: Errand,
    /// Whoever is at the other end of the line has the secret half of this.
    pub key: Key,
    /// Both ends have the same, and no other line has it.
    pub mark: [u8; 32],
}

fn params(pattern: &str) -> Result<NoiseParams, Lost> {
    pattern.parse().map_err(|_| Lost::Broken)
}

/// Whether this is the opening of another version. All of them begin with the name and have one byte for the version.
fn is_of_another(opening: &[u8]) -> bool {
    let versions = (opening.split_last(), OPENING.split_last());
    matches!(versions, (Some((theirs, name)), Some((own, ours))) if name == ours && theirs != own)
}

/// What both have to agree on before a word is exchanged: a call for one application is not one for another.
fn prologue(errand: Errand, called: &Id) -> Vec<u8> {
    let mut said = OPENING.to_vec();
    said.push(errand as u8);
    said.extend_from_slice(called.as_str().as_bytes());
    said
}

/// Calls the application `called`: the one that has `key` if it is paired, and whoever is there if it is not.
pub(crate) fn call(
    mut stream: UnixStream,
    late: Instant,
    own: &Secret,
    called: &Id,
    key: Option<&Key>,
) -> Result<Met, Lost> {
    let errand = if key.is_some() {
        Errand::Ask
    } else {
        Errand::Pair
    };
    let prologue = prologue(errand, called);
    let pattern = if key.is_some() { PAIRED } else { STRANGERS };
    let builder = Builder::new(params(pattern)?)
        .local_private_key(&own.0)
        .and_then(|builder| builder.prologue(&prologue));
    let builder = match key {
        Some(key) => builder.and_then(|builder| builder.remote_public_key(&key.0)),
        None => builder,
    };
    let mut noise = builder
        .and_then(Builder::build_initiator)
        .map_err(|_| Lost::Broken)?;
    stream.set_nonblocking(true).map_err(|_| Lost::Gone)?;
    let mut opening = OPENING.to_vec();
    opening.push(errand as u8);
    // The first message goes with it. A door of another version hangs up once it has read the opening, and who writes
    // to it after that is told so before it hears why.
    put(&mut noise, &mut opening)?;
    write(&mut stream, late, &opening)?;
    while !noise.is_handshake_finished() {
        step(&mut stream, late, &mut noise)?;
    }
    met(stream, noise, errand)
}

/// Answers a caller at the door of `called`. One that comes for a view is answered if `knows` its key; one that comes to
/// be paired, if that is `open`. One that speaks another version is told this one. Nobody else is told anything.
pub(crate) fn answer(
    mut stream: UnixStream,
    late: Instant,
    own: &Secret,
    called: &Id,
    knows: impl Fn(&Key) -> bool,
    open: impl FnOnce() -> bool,
) -> Result<Met, Lost> {
    stream.set_nonblocking(true).map_err(|_| Lost::Gone)?;
    let mut opening = [0; OPENING.len() + 1];
    read(&mut stream, late, &mut opening)?;
    let errand = match opening.split_last() {
        Some((1, opening)) if *opening == OPENING => Errand::Ask,
        Some((2, opening)) if *opening == OPENING && open() => Errand::Pair,
        Some((_, opening)) if is_of_another(opening) => {
            // It is less than was said, and no opening: a door that hears it says nothing back. Nobody waits for one
            // that has no room for it.
            let _ = stream.write(&OPENING);
            return Err(Lost::Version);
        }
        _ => return Err(Lost::Broken),
    };
    let prologue = prologue(errand, called);
    let pattern = match errand {
        Errand::Ask => PAIRED,
        Errand::Pair => STRANGERS,
    };
    let mut noise = Builder::new(params(pattern)?)
        .local_private_key(&own.0)
        .and_then(|builder| builder.prologue(&prologue))
        .and_then(Builder::build_responder)
        .map_err(|_| Lost::Broken)?;
    step(&mut stream, late, &mut noise)?;
    // Who calls is known now, and is told nothing if it is nobody.
    if errand == Errand::Ask && !remote(&noise).is_some_and(|key| knows(&key)) {
        return Err(Lost::Unknown);
    }
    while !noise.is_handshake_finished() {
        step(&mut stream, late, &mut noise)?;
    }
    met(stream, noise, errand)
}

fn remote(noise: &HandshakeState) -> Option<Key> {
    noise.get_remote_static()?.try_into().ok().map(Key)
}

fn met(stream: UnixStream, noise: HandshakeState, errand: Errand) -> Result<Met, Lost> {
    let key = remote(&noise).ok_or(Lost::Broken)?;
    let mark = noise.get_handshake_hash().try_into();
    let mark = mark.map_err(|_| Lost::Broken)?;
    let noise = noise.into_stateless_transport_mode();
    let noise = noise.map_err(|_| Lost::Broken)?;
    Ok(Met {
        line: Line::new(stream, noise)?,
        errand,
        key,
        mark,
    })
}

/// Puts the next message at the end of `out`, with its length before it.
fn put(noise: &mut HandshakeState, out: &mut Vec<u8>) -> Result<(), Lost> {
    let mut message = [0; LONGEST];
    let length = noise.write_message(&[], &mut message);
    let length = length.map_err(|_| Lost::Broken)?;
    out.extend_from_slice(&(length as u16).to_le_bytes());
    out.extend_from_slice(&message[..length]);
    Ok(())
}

/// Sends or hears the next message, whichever it is. A handshake in which one was wrong is over: it is not tried again
/// from there.
fn step(stream: &mut UnixStream, late: Instant, noise: &mut HandshakeState) -> Result<(), Lost> {
    if noise.is_my_turn() {
        let mut message = Vec::new();
        put(noise, &mut message)?;
        return write(stream, late, &message);
    }
    let mut head = [0; 2];
    read(stream, late, &mut head)?;
    if noise.is_initiator() && head == OPENING[..2] {
        let mut said = OPENING;
        read(stream, late, &mut said[2..])?;
        let of_another = is_of_another(&said);
        return Err(if of_another {
            Lost::Version
        } else {
            Lost::Broken
        });
    }
    let mut message = [0; LONGEST];
    let length = usize::from(u16::from_le_bytes(head));
    let message = message.get_mut(..length).ok_or(Lost::Broken)?;
    read(stream, late, message)?;
    // Whatever stands in it besides the handshake is not wanted.
    match noise.read_message(message, &mut [0; LONGEST]) {
        Ok(0) => Ok(()),
        _ => Err(Lost::Broken),
    }
}

/// Sleeps until the stream can be read or written, but not past `late`.
fn until(stream: &UnixStream, late: Instant, wants: PollFlags) -> Result<(), Lost> {
    loop {
        if Instant::now() >= late {
            return Err(Lost::Late);
        }
        match poll(
            &mut [PollFd::new(stream.as_fd(), wants)],
            patience(Some(late)),
        ) {
            Ok(0) => return Err(Lost::Late),
            Ok(_) => return Ok(()),
            Err(Errno::EINTR) => {}
            Err(_) => return Err(Lost::Gone),
        }
    }
}

fn read(stream: &mut UnixStream, late: Instant, mut into: &mut [u8]) -> Result<(), Lost> {
    while !into.is_empty() {
        match stream.read(into) {
            Ok(0) => return Err(Lost::Gone),
            Ok(count) => into = &mut into[count..],
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                until(stream, late, PollFlags::POLLIN)?;
            }
            Err(_) => return Err(Lost::Gone),
        }
    }
    Ok(())
}

fn write(stream: &mut UnixStream, late: Instant, mut from: &[u8]) -> Result<(), Lost> {
    while !from.is_empty() {
        match stream.write(from) {
            Ok(count) => from = &from[count..],
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                until(stream, late, PollFlags::POLLOUT)?;
            }
            Err(_) => return Err(Lost::Gone),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::{Ear, Heard};
    use std::time::Duration;

    struct Side {
        secret: Secret,
        key: Key,
    }

    fn side() -> Side {
        let (secret, key) = Secret::new().unwrap();
        Side { secret, key }
    }

    fn athena() -> Id {
        Id::new("dev.axxa.athena").unwrap()
    }

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    /// Both ends of one handshake. `knows` is whom the lender is paired with, and `open` whether it pairs.
    fn shake(
        caller: &Side,
        calls: (&Id, Option<&Key>),
        lender: &Side,
        knows: &[Key],
        open: bool,
    ) -> (Result<Met, Lost>, Result<Met, Lost>) {
        let (here, there) = UnixStream::pair().unwrap();
        std::thread::scope(|scope| {
            let answered = scope.spawn(|| {
                let knows = |key: &Key| knows.contains(key);
                answer(there, soon(), &lender.secret, &athena(), knows, || open)
            });
            let called = call(here, soon(), &caller.secret, calls.0, calls.1);
            (called, answered.join().unwrap())
        })
    }

    #[test]
    fn two_that_are_paired_know_each_other_at_once() {
        let (minerva, lender) = (side(), side());
        let to = (&athena(), Some(&lender.key));
        let (called, answered) = shake(&minerva, to, &lender, &[minerva.key], false);
        let (called, answered) = (called.unwrap(), answered.unwrap());
        assert_eq!(
            (called.key, called.errand, answered.key, answered.errand),
            (lender.key, Errand::Ask, minerva.key, Errand::Ask)
        );
        assert_eq!(called.mark, answered.mark);
        for (from, to) in [
            (&called.line, &answered.line),
            (&answered.line, &called.line),
        ] {
            from.say(b"well met").unwrap();
            let mut ear = Ear::new(100);
            assert_eq!(to.listen(&mut ear, Some(soon())), Ok(Heard::Message));
            assert_eq!(ear.message, b"well met");
        }
    }

    #[test]
    fn whoever_is_not_paired_is_not_answered() {
        let (minerva, lender, stranger) = (side(), side(), side());
        let to = (&athena(), Some(&lender.key));
        let (called, answered) = shake(&stranger, to, &lender, &[minerva.key], true);
        assert_eq!(called.err(), Some(Lost::Gone), "no word came back");
        assert_eq!(answered.err(), Some(Lost::Unknown));
        // Nor by one that has the name and not the key.
        let to = (&athena(), Some(&lender.key));
        let (called, answered) = shake(&minerva, to, &stranger, &[minerva.key], true);
        assert!(called.is_err() && answered.is_err());
    }

    #[test]
    fn a_call_for_one_application_is_none_for_another() {
        let (minerva, lender) = (side(), side());
        let other = Id::new("dev.axxa.other").unwrap();
        for key in [Some(&lender.key), None] {
            let (called, answered) = shake(&minerva, (&other, key), &lender, &[minerva.key], true);
            assert!(called.is_err() && answered.is_err());
        }
    }

    #[test]
    fn strangers_meet_only_while_pairing_is_open() {
        let (minerva, lender) = (side(), side());
        let (called, answered) = shake(&minerva, (&athena(), None), &lender, &[], false);
        assert!(called.is_err() && answered.is_err());
        let (called, answered) = shake(&minerva, (&athena(), None), &lender, &[], true);
        let (called, answered) = (called.unwrap(), answered.unwrap());
        assert_eq!((called.key, answered.key), (lender.key, minerva.key));
        assert_eq!(called.errand, Errand::Pair);
        assert_eq!(called.mark, answered.mark);
    }

    #[test]
    fn what_was_said_at_a_door_before_opens_nothing_when_it_is_said_again() {
        let (minerva, lender) = (side(), side());
        let knows = |key: &Key| *key == minerva.key;
        // What a caller sends is written down on its way.
        let (here, tap) = UnixStream::pair().unwrap();
        let prologue = std::thread::scope(|scope| {
            scope.spawn(|| {
                let _ = call(
                    here,
                    Instant::now() + Duration::from_millis(200),
                    &minerva.secret,
                    &athena(),
                    Some(&lender.key),
                );
            });
            let mut said = vec![0; 10 + 2 + 96];
            let mut tap = &tap;
            tap.read_exact(&mut said).unwrap();
            said
        });
        let (mut again, there) = UnixStream::pair().unwrap();
        again.write_all(&prologue).unwrap();
        // The door opens: nothing in what was said tells that it is old.
        let met = answer(there, soon(), &lender.secret, &athena(), knows, || false).unwrap();
        // But whoever says it again cannot say a word more.
        again.write_all(&[20, 0, 0]).unwrap();
        again.write_all(&[7; 20]).unwrap();
        let mut ear = Ear::new(100);
        assert_eq!(met.line.listen(&mut ear, Some(soon())), Err(Lost::Broken));
    }

    #[test]
    fn a_door_of_another_version_is_told_from_one_that_shakes_no_hands() {
        let (minerva, lender) = (side(), side());
        let says = |said: &'static [u8], key: Option<&Key>| {
            let (here, mut there) = UnixStream::pair().unwrap();
            // It reads the opening and hangs up on what comes after it.
            let stands = std::thread::spawn(move || {
                there.read_exact(&mut [0; 10]).unwrap();
                there.write_all(said).unwrap();
            });
            let late = Instant::now() + Duration::from_secs(2);
            let lost = call(here, late, &minerva.secret, &athena(), key).err();
            stands.join().unwrap();
            lost
        };
        for key in [Some(&lender.key), None] {
            for other in [
                &b"xen-lend\x02"[..],
                b"xen-lend\x00",
                b"xen-lend\xff, and more",
            ] {
                assert_eq!(says(other, key), Some(Lost::Version), "{other:?}");
            }
            // Its own version, another name, and less than all of it.
            assert_eq!(says(b"xen-lend\x01", key), Some(Lost::Broken));
            assert_eq!(says(b"xen-lent\x02", key), Some(Lost::Broken));
            assert_eq!(says(b"GET / HTTP/1.1", key), Some(Lost::Broken));
            assert_eq!(says(b"xen-lend", key), Some(Lost::Gone));
            assert_eq!(says(b"", key), Some(Lost::Gone));
        }
    }

    /// What a door says to somebody who says this and listens, and what became of the call there.
    fn told(said: &[u8]) -> (Vec<u8>, Option<Lost>) {
        let lender = side();
        let (mut here, there) = UnixStream::pair().unwrap();
        here.write_all(said).unwrap();
        here.shutdown(std::net::Shutdown::Write).unwrap();
        let lost = answer(there, soon(), &lender.secret, &athena(), |_| true, || true).err();
        let mut told = Vec::new();
        // Whoever hangs up before all was read ends the line with an error. What it said is there all the same.
        let _ = here.read_to_end(&mut told);
        (told, lost)
    }

    #[test]
    fn whoever_speaks_another_version_is_told_this_one_and_nobody_else_anything() {
        for version in [0, 2, 3, 255] {
            // What a later version means by the last byte nobody knows here.
            for errand in [0, 1, 2, 9] {
                let opening = [b"xen-lend", &[version, errand][..]].concat();
                let own = (b"xen-lend\x01".to_vec(), Some(Lost::Version));
                assert_eq!(told(&opening), own, "{opening:?}");
                let more = [&opening[..], &[7; 98]].concat();
                assert_eq!(told(&more), own, "{opening:?}, and more");
            }
        }
        let nothing: [&[u8]; 9] = [
            b"",
            b"xen-lend",
            // What a door says is no opening: two of them have nothing to say to each other.
            b"xen-lend\x02",
            b"xen-lent\x02\x01",
            b"Xen-lend\x02\x01",
            b"xen-lend\x01\x00",
            b"xen-lend\x01\x03",
            b"xen-lend\x01\x01",
            b"GET / HTTP/1.1\r\n\r\n",
        ];
        for said in nothing {
            let (told, lost) = told(said);
            assert_eq!(told, b"", "{said:?}");
            assert!(matches!(lost, Some(Lost::Gone | Lost::Broken)), "{lost:?}");
        }
    }

    #[test]
    fn nonsense_and_silence_at_the_door_end_there() {
        let lender = side();
        let at_door = |said: &[u8], stays: bool| {
            let (mut here, there) = UnixStream::pair().unwrap();
            here.write_all(said).unwrap();
            let kept = stays.then_some(here);
            let late = Instant::now() + Duration::from_millis(60);
            let begun = Instant::now();
            let lost = answer(there, late, &lender.secret, &athena(), |_| true, || true).err();
            drop(kept);
            assert!(begun.elapsed() < Duration::from_secs(1));
            lost
        };
        assert_eq!(at_door(b"", false), Some(Lost::Gone));
        assert_eq!(at_door(b"", true), Some(Lost::Late));
        assert_eq!(at_door(b"xen-len", true), Some(Lost::Late));
        assert_eq!(at_door(b"GET / HTTP/1.1\r\n\r\n", true), Some(Lost::Broken));
        assert_eq!(at_door(b"xen-lend\x02\x01", true), Some(Lost::Version));
        assert_eq!(at_door(b"xen-lend\x01\x03", true), Some(Lost::Broken));
        for errand in 1..=2 {
            let mut said = b"xen-lend\x01".to_vec();
            said.push(errand);
            assert_eq!(at_door(&said, true), Some(Lost::Late));
            // A length that is none of the handshake's, and one that is with nothing true in it.
            let long = [&said[..], &[0xff, 0xff]].concat();
            assert_eq!(at_door(&long, true), Some(Lost::Broken));
            let none = [&said[..], &[0, 0]].concat();
            assert_eq!(at_door(&none, true), Some(Lost::Broken));
            let false_one = [&said[..], &[96, 0], &[9; 96]].concat();
            assert_eq!(at_door(&false_one, true), Some(Lost::Broken));
        }
    }
}
