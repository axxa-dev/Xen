//! What both sides count on: how long each waits, and what a view is about.
use crate::{Key, names::shows, wire::About};
use std::{
    fmt::{self, Write},
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

/// How long each side waits for the other and for the person, and how much of it at a time.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Patience {
    /// For everything two applications say before one of them asks for something.
    pub greeting: Duration,
    /// For the person: to compare the digits, and to answer a question.
    pub question: Duration,
    /// After the first no: so long the same is refused without asking again. Each further no makes it four times as
    /// long, up to the second.
    pub after_no: Duration,
    /// The longest of these.
    pub after_no_at_most: Duration,
    /// The other side did not answer what was done for so long: it is late, and the borrower says so.
    pub late: Duration,
    /// What a view does to its surroundings has to follow a press or a key there within this time: to copy, to be given
    /// what is on the clipboard, to say what was chosen, to move its window or to ask for the keyboard. It reaches none
    /// of that by itself.
    pub acts: Duration,
    /// How long a question to the person waits for the word of the other application whether this one may come to the
    /// front of the desktop with it. It is asked without after that.
    pub front: Duration,
    /// How long a friend that was [started](crate::Borrower::starts) has until it lends.
    pub starts: Duration,
    /// Callers that are attended to at a time. One friend has at most half of the places.
    pub callers: usize,
    /// Those that did not say yet who they are, besides. One of them makes room when there is another.
    pub strangers: usize,
    /// Questions of one friend that stand at a time, or were asked within [`after_no`](Self::after_no). One more is
    /// refused, and nobody is asked.
    pub questions: usize,
    /// What one side may say in a second. Whoever says more is heard more slowly. A mouse says a thousand things.
    pub pace: u32,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            greeting: Duration::from_secs(2),
            question: Duration::from_secs(120),
            after_no: Duration::from_secs(5),
            after_no_at_most: Duration::from_secs(3600),
            late: Duration::from_millis(500),
            acts: Duration::from_secs(2),
            front: Duration::from_millis(500),
            starts: Duration::from_secs(10),
            callers: 32,
            strangers: 8,
            questions: 4,
            pace: 4000,
        }
    }
}

/// How much the other side may say. Whoever says more is heard more slowly, and waits in its own line.
pub(crate) struct Budget {
    pace: f64,
    left: f64,
    at: Instant,
}

impl Budget {
    /// So many messages in a second, and as many at once after a rest.
    pub fn new(pace: u32) -> Self {
        let pace = f64::from(pace.max(1));
        Self {
            pace,
            left: pace,
            at: Instant::now(),
        }
    }

    pub fn spend(&mut self) {
        let now = Instant::now();
        self.left += now.duration_since(self.at).as_secs_f64() * self.pace;
        self.left = self.left.min(self.pace) - 1.;
        self.at = now;
        if self.left < 0. {
            thread::sleep(Duration::from_secs_f64(-self.left / self.pace));
        }
    }
}

/// What the thread of the host owes the application after it made pictures for others: as much time as they took. It is
/// given back between them, for each friend alike. So all of them together take half of it at most, whatever is asked
/// for, and one that asks for much holds up nobody else.
///
/// Some of it may be owed, so that whoever shows a view like any other never waits: as much as the last one took, or a
/// frame of a display. A key is answered with a picture, and what the application makes of it is often in a second one
/// a moment later: the letter that a shell says again. And one that asks for a frame whenever it read something composes
/// several in a row.
#[derive(Default)]
pub(crate) struct Pauses {
    owed: Vec<Owed>,
    /// When the last picture was done. What is owed is as of then.
    at: Option<Instant>,
}

struct Owed {
    friend: Key,
    /// For all of its pictures, and how much of that it does not wait for.
    time: Duration,
    most: Duration,
}

/// A frame of a display that shows sixty in a second.
const FRAME: Duration = Duration::from_millis(16);

impl Pauses {
    /// When the next picture for this friend can be made, if that is not now.
    pub fn next(&self, friend: &Key, now: Instant) -> Option<Instant> {
        let one = self.owed.iter().find(|one| one.friend == *friend)?;
        // Some of what is given back until then is for the others. More is owed after the next one for that.
        let next = self.at? + one.time.saturating_sub(one.most);
        (now < next).then_some(next)
    }

    /// Notes that one for this friend was begun and is done.
    pub fn made(&mut self, friend: &Key, began: Instant, done: Instant) {
        let took = done.saturating_duration_since(began);
        let last = self.at.replace(done).unwrap_or(began);
        let mut free = began.saturating_duration_since(last);
        // Whoever owes less than its part of it leaves the rest to the others.
        self.owed.sort_unstable_by_key(|one| one.time);
        let mut left = self.owed.len() as u32;
        for one in &mut self.owed {
            let back = one.time.min(free / left);
            one.time -= back;
            free -= back;
            left -= 1;
        }
        let before = self.owed.iter().position(|one| one.friend == *friend);
        let before = before.map_or(Duration::ZERO, |at| self.owed.swap_remove(at).time);
        self.owed.retain(|one| !one.time.is_zero());
        self.owed.push(Owed {
            friend: *friend,
            time: before + took,
            most: took.max(FRAME),
        });
    }
}

/// What a view is about, or should be. It is a value to look at, and never something to run: the one who lends decides
/// what it makes of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Topic {
    /// Nothing in particular.
    #[default]
    Nothing,
    /// This folder.
    Folder(PathBuf),
    /// These files.
    Files(Vec<PathBuf>),
    /// This short text.
    Text(String),
}

impl Topic {
    /// As it crosses.
    pub(crate) fn about(&self) -> About<'_> {
        match self {
            Self::Nothing => About::Nothing,
            Self::Folder(folder) => About::Folder(folder),
            Self::Files(files) => About::Files(files.iter().map(PathBuf::as_path).collect()),
            Self::Text(text) => About::Text(text),
        }
    }
}

/// As a question to the person may have it: what cannot be seen in it is written out, so that nothing hides and nothing
/// changes how the text around it reads. It is for showing; what the view is about is the value itself.
impl fmt::Display for Topic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = |text: &str| {
            text.chars().try_for_each(|letter| {
                if shows(letter) {
                    f.write_char(letter)
                } else {
                    write!(f, "{}", letter.escape_unicode())
                }
            })
        };
        match self {
            Self::Nothing => Ok(()),
            Self::Folder(folder) => shown(&folder.to_string_lossy()),
            Self::Files(files) => files.iter().enumerate().try_for_each(|(at, file)| {
                shown(if at > 0 { ", " } else { "" })?;
                shown(&file.to_string_lossy())
            }),
            Self::Text(text) => shown(text),
        }
    }
}

impl From<About<'_>> for Topic {
    fn from(about: About<'_>) -> Self {
        match about {
            About::Nothing => Self::Nothing,
            About::Folder(folder) => Self::Folder(folder.to_owned()),
            About::Files(files) => Self::Files(files.into_iter().map(PathBuf::from).collect()),
            About::Text(text) => Self::Text(text.to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// Some friends who ask for pictures at these times, each of which takes so long: when each is there. The host goes
    /// through them in turn, as it does through its windows.
    fn made(friends: &[(Vec<Duration>, Duration)]) -> Vec<Vec<Duration>> {
        let start = Instant::now();
        let (mut pauses, mut at) = (Pauses::default(), start);
        let mut there = vec![Vec::new(); friends.len()];
        loop {
            let (mut soon, mut makes) = (None::<Instant>, false);
            for (one, (asked, takes)) in friends.iter().enumerate() {
                let Some(asked) = asked.get(there[one].len()) else {
                    continue;
                };
                let friend = Key([one as u8; 32]);
                let from = (start + *asked).max(pauses.next(&friend, at).unwrap_or(at));
                if from > at {
                    soon = soon.into_iter().chain([from]).min();
                    continue;
                }
                let began = std::mem::replace(&mut at, from + *takes);
                pauses.made(&friend, began, at);
                there[one].push(at - start);
                makes = true;
            }
            match soon {
                Some(soon) if !makes => at = soon,
                None if !makes => return there,
                _ => {}
            }
        }
    }

    /// Whether each picture is there as soon as the host can make it and one for each of the others, if none is asked for
    /// before the one before it is there.
    #[track_caller]
    fn at_once(friends: &[(Vec<Duration>, Duration)]) {
        let takes: Vec<_> = friends.iter().map(|(_, takes)| *takes).collect();
        let all: Duration = takes.iter().sum();
        for ((asked, _), there) in friends.iter().zip(made(friends)) {
            let late = asked.iter().zip(there);
            let late = late.filter(|(asked, there)| *there > **asked + all);
            assert_eq!(late.count(), 0, "with {takes:?}");
        }
    }

    /// The frames of a display that shows so many in a second.
    fn frames(rate: u32) -> Vec<Duration> {
        let frame = Duration::from_secs(1) / rate;
        (0..1000).map(|at| frame * at).collect()
    }

    #[test]
    fn whoever_shows_one_with_each_of_its_frames_never_waits() {
        for (rate, takes) in [(60, 8 * MS), (60, MS), (240, 2 * MS), (240, MS / 10)] {
            at_once(&[(frames(rate), takes)]);
        }
        // Nor do several, as long as there is half of the time for all of them.
        for takes in [[7 * MS, MS, MS / 5], [MS / 5, MS, 7 * MS], [2 * MS; 3]] {
            at_once(&takes.map(|takes| (frames(60), takes)));
        }
    }

    #[test]
    fn what_comes_of_a_key_a_moment_later_does_not_wait() {
        // The view of a terminal, say: it is composed with the key, and again when the letter is there.
        for takes in [MS / 5, 3 * MS, 12 * MS, 40 * MS] {
            let keys = (0..200).flat_map(|key| {
                let key = 200 * MS * key;
                [key, key + takes + MS / 2]
            });
            at_once(&[(keys.collect(), takes)]);
        }
    }

    #[test]
    fn a_view_that_is_composed_several_times_before_anything_is_new_does_not_wait() {
        // An application that asks for a frame whenever it reads something: what it reads comes in pieces.
        for (count, takes) in [(8, MS / 5), (20, MS / 3), (4, 2 * MS)] {
            let frames = (0..500).flat_map(|frame| {
                let frame = 16 * MS * frame;
                (0..count).map(move |at| frame + (takes + MS / 50) * at)
            });
            at_once(&[(frames.collect(), takes)]);
        }
    }

    #[test]
    fn whoever_ask_without_a_pause_get_half_of_the_time_together_and_each_as_much_as_the_others() {
        const ALL: Duration = Duration::from_secs(20);
        let takes = [5 * MS, MS / 10, 50 * MS, 20 * MS];
        for count in 1..=takes.len() {
            let asks = |takes| {
                (
                    vec![Duration::ZERO; (ALL.as_micros() / 100) as usize],
                    takes,
                )
            };
            let friends: Vec<_> = takes[..count].iter().copied().map(asks).collect();
            let there = made(&friends);
            let took: Vec<Duration> = (there.iter().zip(&takes))
                .map(|(there, takes)| *takes * there.iter().filter(|at| **at <= ALL).count() as u32)
                .collect();
            // Besides what may be owed, and one that is being made.
            let besides = 2 * 50 * MS * count as u32;
            let half = took.iter().sum::<Duration>() * 2;
            assert!(half <= ALL + besides, "{took:?} of {ALL:?}");
            for took in &took {
                let share = *took * 2 * count as u32;
                assert!(
                    share + 2 * besides >= ALL,
                    "{took:?} of {ALL:?} for one of {count}"
                );
            }
        }
    }

    #[test]
    fn one_that_asks_for_much_holds_up_nobody_else() {
        for takes in [5 * MS, 60 * MS] {
            let greedy = (vec![Duration::ZERO; 1000], takes);
            let there = made(&[greedy.clone(), (frames(60), MS), greedy]);
            // It comes after what is being made for the others, one for each of them, and never waits besides.
            let mut before = Duration::ZERO;
            let mut late = frames(60).into_iter().zip(&there[1]);
            let late = late.find(|(asked, there)| {
                let could = before.max(*asked);
                before = **there;
                before > could + 2 * takes + MS
            });
            assert_eq!(late, None, "with {takes:?}");
        }
    }
}
