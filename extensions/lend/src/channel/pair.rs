//! How a person finds out that two applications that met are the two it means (D-0049).
//!
//! Strangers have a line nobody else listens on, and neither knows whose line it is. Both choose a number nobody could
//! guess, and each first gives its word on its own: a digest of it. Only once both have the other's word do they show
//! what they chose, and both make the same six digits of all of it. Somebody in the middle has two lines, and can only
//! hope that the digits of the two are the same. It has one try in a million, and the person sees each.
//!
//! Whoever sees the other's choice before it shows its own knows the digits first, and could leave and come again until
//! they are the ones it wants. So the one that called shows its choice first, and the one that was called shows the
//! digits to its person before it shows its own: from then on a caller is seen, whatever it does. The one that was
//! called could leave instead, and the caller's person sees that: it calls once for each time it is told to.
use super::{Ear, Heard, Line, Lost};
use crate::{Digits, Id, Introduction, Name};
use std::time::Instant;

/// The longest message here: a word and an introduction.
pub(crate) const LONGEST: usize = 32 + 2 + Id::LONGEST + 4 * Name::LONGEST;

/// What a digest here is made for: none of one kind is one of the other, nor of anything else that uses the same.
const WORD: &str = "xen-lend 1 pairing: the word one side gives on its choice";
const DIGITS: &str = "xen-lend 1 pairing: the digits both sides show";

fn digest(what: &str, mark: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new_derive_key(what);
    hash.update(mark);
    for part in parts {
        // With its length, so that nothing can be moved from one to the next.
        hash.update(&(part.len() as u32).to_le_bytes());
        hash.update(part);
    }
    hash.finalize().into()
}

fn write(introduction: &Introduction) -> Vec<u8> {
    let (id, name) = (introduction.id.as_str(), introduction.name.as_str());
    let mut said = vec![id.len() as u8];
    said.extend_from_slice(id.as_bytes());
    said.push(name.len() as u8);
    said.extend_from_slice(name.as_bytes());
    said
}

fn read(said: &[u8]) -> Option<Introduction> {
    fn text<'a>(said: &mut &'a [u8]) -> Option<&'a str> {
        let (length, rest) = said.split_first()?;
        let (text, rest) = rest.split_at_checked(usize::from(*length))?;
        *said = rest;
        std::str::from_utf8(text).ok()
    }
    let mut said = said;
    let introduction = Introduction {
        id: Id::new(text(&mut said)?)?,
        name: Name::new(text(&mut said)?)?,
    };
    said.is_empty().then_some(introduction)
}

/// Which end of a line somebody is.
pub(crate) enum Side<'a> {
    /// The one that called.
    Caller,
    /// The one that was called. This is asked whether the caller can be shown to the person, once it has said all it
    /// has to say: only one can at a time. From there on it is, whatever becomes of the line.
    Called(&'a mut dyn FnMut() -> bool),
}

/// Exchanges what is needed for the digits. `mark` is the line's own. Returns who the other end says it is.
pub(crate) fn meet(
    line: &Line,
    ear: &mut Ear,
    late: Instant,
    mark: &[u8; 32],
    side: Side<'_>,
    own: &Introduction,
) -> Result<(Introduction, Digits), Lost> {
    let mut chosen = [0; 32];
    getrandom::fill(&mut chosen).map_err(|_| Lost::Broken)?;
    meet_with(line, ear, late, mark, side, own, chosen)
}

/// The same with a choice that is known: what a test needs.
fn meet_with(
    line: &Line,
    ear: &mut Ear,
    late: Instant,
    mark: &[u8; 32],
    side: Side<'_>,
    own: &Introduction,
    chosen: [u8; 32],
) -> Result<(Introduction, Digits), Lost> {
    let caller = matches!(side, Side::Caller);
    // Which side says it is part of the word: one that is only sent back is none.
    let word = |caller: bool, chosen: &[u8], said: &[u8]| {
        digest(WORD, mark, &[&[u8::from(caller)], chosen, said])
    };
    let introduction = write(own);
    let mut said = word(caller, &chosen, &introduction).to_vec();
    said.extend_from_slice(&introduction);
    line.say(&said)?;
    hear(line, ear, late)?;
    let (theirs, their_introduction) = ear.message.split_at_checked(32).ok_or(Lost::Broken)?;
    let other = read(their_introduction).ok_or(Lost::Broken)?;
    let (theirs, their_introduction) = (theirs.to_vec(), their_introduction.to_vec());
    // Its word is here: now it may see.
    if caller {
        line.say(&chosen)?;
    }
    hear(line, ear, late)?;
    let their_choice = &ear.message[..];
    if their_choice.len() != 32 || word(!caller, their_choice, &their_introduction)[..] != theirs {
        return Err(Lost::Broken);
    }
    if let Side::Called(shows) = side {
        if !shows() {
            return Err(Lost::Gone);
        }
        // One that left by now may have seen it all the same. Whoever listens next finds out.
        let _ = line.say(&chosen);
    }
    let own = [&chosen[..], &introduction];
    let theirs = [their_choice, &their_introduction];
    let (first, second) = if caller { (own, theirs) } else { (theirs, own) };
    let all = digest(DIGITS, mark, &[first, second].concat());
    let mut number = [0; 8];
    number.copy_from_slice(&all[..8]);
    // No number is likelier than another by more than one in ten million millions.
    let digits = Digits((u64::from_le_bytes(number) % 1_000_000) as u32);
    Ok((other, digits))
}

/// The first message of a caller that chose this.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn word_of(mark: &[u8; 32], own: &Introduction, chosen: &[u8; 32]) -> Vec<u8> {
    let said = write(own);
    let word = digest(WORD, mark, &[&[1], chosen, &said]);
    [&word[..], &said].concat()
}

fn hear(line: &Line, ear: &mut Ear, late: Instant) -> Result<(), Lost> {
    loop {
        match line.listen(ear, Some(late))? {
            Heard::Message => return Ok(()),
            Heard::Late => return Err(Lost::Late),
            Heard::Poke | Heard::Left => {}
        }
    }
}

/// The last word of either side: what the person said there.
fn decided(yes: bool) -> [u8; 1] {
    [u8::from(yes)]
}

/// Reads it.
fn decision(said: &[u8]) -> Result<bool, Lost> {
    match said {
        [1] => Ok(true),
        [0] => Ok(false),
        _ => Err(Lost::Broken),
    }
}

/// Waits until the person said yes here and there, or no in one of the two. `agreed` is what was said here so far; a yes
/// can become a no as long as the other side did not say its own.
pub(crate) fn both_agree(
    line: &Line,
    ear: &mut Ear,
    late: Instant,
    agreed: impl Fn() -> Option<bool>,
) -> bool {
    let (mut here, mut there) = (None, None);
    loop {
        let now = agreed();
        if here.is_none()
            && let Some(yes) = now
            && line.say(&decided(yes)).is_err()
        {
            return false;
        }
        here = now;
        match (here, there) {
            (Some(true), Some(true)) => return true,
            (Some(false), _) | (_, Some(false)) => return false,
            _ => {}
        }
        match line.listen(ear, Some(late)) {
            Ok(Heard::Message) => match decision(&ear.message) {
                Ok(yes) if there.is_none() => there = Some(yes),
                _ => return false,
            },
            Ok(Heard::Poke | Heard::Left) => {}
            Ok(Heard::Late) | Err(_) => return false,
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::channel::tests::lines;
    use std::time::Duration;

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    fn introduction(id: &str, name: &str) -> Introduction {
        Introduction {
            id: Id::new(id).unwrap(),
            name: Name::new(name).unwrap(),
        }
    }

    type Pair = Result<(Introduction, Digits), Lost>;

    fn yes() -> bool {
        true
    }

    fn both(marks: [[u8; 32]; 2], chosen: [[u8; 32]; 2]) -> (Pair, Pair) {
        let (here, there, _) = lines();
        let (minerva, athena) = (
            introduction("dev.axxa.minerva", "Minerva"),
            introduction("dev.axxa.athena", "Athena"),
        );
        std::thread::scope(|scope| {
            let called = scope.spawn(|| {
                let mut ear = Ear::new(LONGEST);
                let met = meet_with(
                    &there,
                    &mut ear,
                    soon(),
                    &marks[1],
                    Side::Called(&mut yes),
                    &athena,
                    chosen[1],
                );
                drop(there);
                met
            });
            let mut ear = Ear::new(LONGEST);
            let met = meet_with(
                &here,
                &mut ear,
                soon(),
                &marks[0],
                Side::Caller,
                &minerva,
                chosen[0],
            );
            drop(here);
            (met, called.join().unwrap())
        })
    }

    #[test]
    fn both_show_the_same_digits_and_each_others_names() {
        let (here, there) = both([[1; 32]; 2], [[2; 32], [3; 32]]);
        let ((athena, here), (minerva, there)) = (here.unwrap(), there.unwrap());
        assert_eq!(
            (athena.id.as_str(), athena.name.as_str()),
            ("dev.axxa.athena", "Athena")
        );
        assert_eq!(minerva.name.as_str(), "Minerva");
        assert_eq!(here, there);
        let shown = here.to_string();
        assert_eq!((shown.len(), shown.as_bytes()[3]), (7, b' '));
        // Other choices, or another line, and they are others.
        let another = both([[1; 32]; 2], [[2; 32], [4; 32]]).0.unwrap().1;
        assert_ne!(here, another);
        let another = both([[5; 32]; 2], [[2; 32], [3; 32]]).0.unwrap().1;
        assert_ne!(here, another);
    }

    #[test]
    fn somebody_with_two_lines_has_two_numbers() {
        // Whoever stands between passes on what it hears, word for word. The marks of its two lines differ, and so
        // neither word is one on the other line.
        let (here, there) = both([[1; 32], [2; 32]], [[3; 32], [4; 32]]);
        assert_eq!(there.err(), Some(Lost::Broken));
        assert_eq!(here.err(), Some(Lost::Gone), "and it is told nothing more");
    }

    #[test]
    fn a_choice_that_does_not_fit_its_word_is_none() {
        for (first, second) in [
            // A choice made after the other was seen.
            (vec![7; 32], vec![9; 32]),
            (vec![7; 32], vec![7; 31]),
            (vec![7; 32], vec![]),
        ] {
            let (here, there, _) = lines();
            let own = introduction("dev.axxa.minerva", "Minerva");
            let mark = [1; 32];
            let other = write(&introduction("dev.axxa.athena", "Athena"));
            let word = digest(WORD, &mark, &[&[0], &first, &other]);
            there.say(&[&word[..], &other].concat()).unwrap();
            there.say(&second).unwrap();
            let mut ear = Ear::new(LONGEST);
            let met = meet(&here, &mut ear, soon(), &mark, Side::Caller, &own);
            assert_eq!(met.err(), Some(Lost::Broken));
        }
    }

    /// What a caller that does as it likes hears next. `None` is nothing for a while, or the end.
    fn next(line: &Line, ear: &mut Ear) -> Option<Vec<u8>> {
        let soon = Instant::now() + Duration::from_millis(60);
        match line.listen(ear, Some(soon)) {
            Ok(Heard::Message) => Some(ear.message.clone()),
            Ok(_) | Err(Lost::Gone) => None,
            Err(lost) => panic!("{lost:?}"),
        }
    }

    #[test]
    fn whoever_calls_does_not_know_the_digits_before_it_is_shown() {
        let athena = introduction("dev.axxa.athena", "Athena");
        let mark = [1; 32];
        let said = write(&introduction("dev.axxa.minerva", "Minerva"));
        let chosen = [7; 32];
        // It gives its word, and waits; it shows a choice that is not the one it gave its word on; it shows the right
        // one and leaves at once.
        for (choice, shown) in [(None, 0), (Some([8; 32]), 0), (Some(chosen), 1)] {
            let (here, there, _) = lines();
            std::thread::scope(|scope| {
                let called = scope.spawn(|| {
                    let mut shown = 0;
                    let mut shows = || {
                        shown += 1;
                        true
                    };
                    let late = Instant::now() + Duration::from_millis(150);
                    let side = Side::Called(&mut shows);
                    let mut ear = Ear::new(LONGEST);
                    let met = meet(&there, &mut ear, late, &mark, side, &athena);
                    there.hang_up();
                    (met, shown)
                });
                let word = digest(WORD, &mark, &[&[1], &chosen, &said]);
                here.say(&[&word[..], &said].concat()).unwrap();
                let mut ear = Ear::new(LONGEST);
                hear(&here, &mut ear, soon()).unwrap();
                assert_eq!(ear.message.len(), 32 + write(&athena).len(), "its word");
                assert_eq!(next(&here, &mut ear), None, "and nothing more yet");
                if let Some(choice) = choice {
                    here.say(&choice).unwrap();
                    here.hang_up();
                }
                let (met, times) = called.join().unwrap();
                assert_eq!((met.is_ok(), times), (shown == 1, shown), "{choice:?}");
            });
        }
        // One that cannot be shown now is shown nothing either.
        let (here, there, _) = lines();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut ear = Ear::new(LONGEST);
                let side = Side::Called(&mut || false);
                let met = meet(&there, &mut ear, soon(), &mark, side, &athena);
                assert_eq!(met.err(), Some(Lost::Gone));
                there.hang_up();
            });
            let word = digest(WORD, &mark, &[&[1], &chosen, &said]);
            here.say(&[&word[..], &said].concat()).unwrap();
            here.say(&chosen).unwrap();
            let mut ear = Ear::new(LONGEST);
            assert!(next(&here, &mut ear).is_some_and(|word| word.len() > 32));
            assert_eq!(next(&here, &mut ear), None);
        });
    }

    #[test]
    fn a_yes_that_was_taken_back_pairs_nobody() {
        use std::sync::atomic::{AtomicU8, Ordering};
        for (last, paired) in [(1, true), (0, false)] {
            let (here, there, _) = lines();
            let said = AtomicU8::new(1);
            let both = std::thread::scope(|scope| {
                let waits = scope.spawn(|| {
                    let mut ear = Ear::new(LONGEST);
                    let agreed = || Some(said.load(Ordering::Relaxed) == 1);
                    both_agree(&there, &mut ear, soon(), agreed)
                });
                // The other side was told of the yes, and takes its time.
                assert_eq!(next(&here, &mut Ear::new(LONGEST)), Some(vec![1]));
                said.store(last, Ordering::Relaxed);
                here.say(&[1]).unwrap();
                waits.join().unwrap()
            });
            assert_eq!(both, paired);
        }
    }

    #[test]
    fn an_introduction_that_lies_about_itself_is_not_shown() {
        let sound = write(&introduction("dev.axxa.athena", "Athena"));
        assert!(read(&sound).is_some());
        assert!(
            read(&[&sound[..], b"x"].concat()).is_none(),
            "nothing after it"
        );
        for at in 0..sound.len() {
            assert!(read(&sound[..at]).is_none());
        }
        let mut turned = vec![15];
        turned.extend_from_slice(b"dev.axxa.athena");
        let name = "Athena\u{202e}";
        turned.push(name.len() as u8);
        turned.extend_from_slice(name.as_bytes());
        assert!(read(&turned).is_none());
    }
}
