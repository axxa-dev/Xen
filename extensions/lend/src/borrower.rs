//! The side that borrows.
//!
//! One thread for each view talks to the lender: it calls, makes the pictures of what comes, and wakes the host. The
//! application never waits, for that thread or for the other application. What is there is painted, and what a person
//! does leaves at once.
use crate::{
    Friend, Friends, Id, Key, Limits, Patience, Rights, Shut, Stranger, Topic, View,
    channel::{
        self, Ear, Heard, Line, Lost, Peer, Place, Stream,
        pair::{self, Side},
    },
    friends::Dealings,
    picture::{Borrowed, Faces, Scales, Shown, Taken},
    terms::Budget,
    wire::{self, Answer, Reason, ToBorrower, ToLender},
};
use std::{
    fmt,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak},
    thread,
    time::{Duration, Instant},
};
use xen::{KeyCode, KeyValue, Keystroke, NamedKey, OutletView, Redraw, Typeface};

#[cfg(all(test, target_os = "linux"))]
mod tests;

/// How often an application that wants to be paired knocks, while the other does not open.
const KNOCKS: Duration = Duration::from_millis(250);

/// Why a view is not shown, and will not be unless it is asked for again.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Ended {
    /// No application of that identity is paired with this one, or it is not any more.
    NotPaired,
    /// It is not running, or its person did not turn lending on.
    NotThere,
    /// It hung up without a word: it does not know this application any more, it is not open to be paired, or too many
    /// call it.
    TurnedAway,
    /// Whoever is there is not the application that was paired, or not the one that was called.
    Stranger,
    /// The application that was paired runs another program now, this one if the system tells: an update moved it, or
    /// somebody has its key. Nothing was said to it. If the person knows it, [`Friends::accept`] takes it as it is.
    Moved(Option<PathBuf>),
    /// Its person said no, or did so a while ago.
    Refused,
    /// It lends no view of that name, or none about that.
    Unknown,
    /// It was over for this reason.
    Over(Reason),
    /// Two applications cannot talk here.
    Shut(Shut),
}

impl From<Lost> for Ended {
    /// Of a line that carried something before.
    fn from(lost: Lost) -> Self {
        Self::Over(match lost {
            Lost::Gone => Reason::Quit,
            Lost::Late => Reason::Silent,
            Lost::Version => Reason::Version,
            Lost::Broken | Lost::Unknown => Reason::Broken,
        })
    }
}

/// Of a line that never carried anything.
fn unheard(lost: Lost) -> Ended {
    match lost {
        Lost::Gone => Ended::TurnedAway,
        Lost::Broken | Lost::Unknown => Ended::Stranger,
        Lost::Late | Lost::Version => lost.into(),
    }
}

/// What the borrower and its threads share.
pub(crate) struct Desk {
    friends: Friends,
    typefaces: Vec<Typeface>,
    pub limits: Limits,
    pub patience: Patience,
    place: Option<PathBuf>,
    pub leads_out: fn(&Keystroke<'_>) -> bool,
    pub pastes: fn(&Keystroke<'_>) -> bool,
    /// The faces both sides may have. All of their files are read for it, once, by whichever thread needs it first.
    faces: OnceLock<Faces>,
    redraw: Mutex<Option<Redraw>>,
    /// Whose views were asked for, as long as anybody has them.
    loans: Mutex<Vec<(Key, Weak<Borrowing>)>>,
}

impl Dealings for Desk {
    /// Nothing more is said to it, and nothing it has to say is heard.
    fn end_with(&self, friend: &Key) {
        for (_, loan) in self.loans().iter().filter(|(key, _)| key == friend) {
            let loan = loan.upgrade();
            if let Some(line) = loan.as_ref().and_then(|loan| loan.line.get()) {
                line.hang_up();
            }
        }
    }
}

impl Desk {
    fn loans(&self) -> MutexGuard<'_, Vec<(Key, Weak<Borrowing>)>> {
        self.loans.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A view of `friend` is asked for: it ends once that is no friend any more.
    fn deals(self: &Arc<Self>, friend: &Friend, loan: &Arc<Borrowing>) {
        let mut loans = self.loans();
        loans.retain(|(_, one)| one.strong_count() > 0);
        loans.push((friend.key, Arc::downgrade(loan)));
        drop(loans);
        let side: Weak<Self> = Arc::downgrade(self);
        self.friends.tell(side);
    }

    fn is_friend(&self, friend: &Friend) -> bool {
        self.friends.by_key(&friend.key).is_some()
    }

    fn faces(&self) -> &Faces {
        self.faces.get_or_init(|| {
            let mut faces = Faces::new();
            for face in &self.typefaces {
                faces.add(face);
            }
            faces
        })
    }

    fn wake(&self) {
        let redraw = self.redraw.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(redraw) = &*redraw {
            redraw.request();
        }
    }

    /// Knocks at the door of `id`. Whoever is there runs as this person, or there is nobody.
    fn knock(&self, id: &Id) -> Result<(Stream, Peer), Ended> {
        let place = match &self.place {
            Some(directory) => Place::within(directory),
            None => Place::find(),
        };
        let stream = place.map_err(Ended::Shut)?.knock(id);
        let stream = stream.ok_or(Ended::NotThere)?;
        let peer = channel::peer(&stream).ok_or(Ended::NotThere)?;
        Ok((stream, peer))
    }
}

/// Shift and Escape.
fn leads_out(stroke: &Keystroke<'_>) -> bool {
    stroke.key == KeyValue::Named(NamedKey::Escape) && stroke.modifiers.shift()
}

/// What an [`Editor`](xen::Editor) pastes by, what a terminal does, and what both did before.
fn pastes(stroke: &Keystroke<'_>) -> bool {
    let held = stroke.modifiers;
    let letter = match stroke.key {
        KeyValue::Character(letter) if letter.is_ascii() => letter.eq_ignore_ascii_case("v"),
        // The layout writes no Latin letters: the place of the key says which is meant.
        _ => stroke.code == Some(KeyCode::KeyV),
    };
    let insert = stroke.key == KeyValue::Named(NamedKey::Insert);
    (letter && (held.control() || held.meta())) || (insert && held.shift())
}

/// What a view and the thread that talks for it share.
#[derive(Default)]
pub(crate) struct Borrowing {
    /// There once the other side was greeted and asked. Whoever says something before that would come first.
    pub line: OnceLock<Line>,
    /// What both sides allow, once the other one said what it does. What is said to it keeps to this.
    pub limits: OnceLock<Limits>,
    now: Mutex<Now>,
}

/// What is known by now.
#[derive(Default)]
pub(crate) struct Now {
    pub stage: Stage,
    pub rights: Rights,
    pub covered: bool,
    pub title: String,
    pub copied: Option<String>,
    pub shown: Option<Shown>,
    /// The number of the last thing done here that was taken account of there.
    pub answered: u32,
    /// Something is new since the view looked: a picture, or anything else.
    pub picture: bool,
    pub word: bool,
    /// The view waits to hear that something was taken account of, and says so.
    pub late: bool,
    /// How the view is seen, as it was said or is to be said.
    pub look: Option<OutletView>,
    /// The scales the other side was told that a picture can still be made for, and the places of the view there.
    pub scales: Scales,
    /// A picture was asked for and did not come yet.
    pub asked: bool,
    /// The view is no more.
    pub left: bool,
}

/// How far a loan is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Stage {
    #[default]
    Calls,
    Asks,
    Lent,
    Ended(Ended),
}

impl Borrowing {
    pub fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The message as it crosses, if it can.
pub(crate) fn said(limits: &Limits, message: &ToLender<'_>) -> Option<Vec<u8>> {
    let mut said = Vec::new();
    message.write(limits, &mut said).ok().map(|()| said)
}

/// How the view is seen, as it crosses. One that is not seen has no size.
pub(crate) fn look(view: Option<OutletView>) -> ToLender<'static> {
    let seen = view.is_some();
    let OutletView { size, scale } = view.unwrap_or(OutletView {
        size: (0., 0.),
        scale: 1.,
    });
    ToLender::Look { size, scale, seen }
}

/// Everything from the knock to the last word. Returns why it is over.
fn borrow(desk: &Desk, loan: &Borrowing, friend: &Friend, view: &str, about: &Topic) -> Ended {
    let late = Instant::now() + desk.patience.greeting;
    let (stream, peer) = match desk.knock(&friend.id) {
        Ok(there) => there,
        Err(why) => return why,
    };
    if peer.program != friend.program {
        return Ended::Moved(peer.program);
    }
    let met = channel::call(
        stream,
        late,
        &desk.friends.secret(),
        &friend.id,
        Some(&friend.key),
    );
    let line = match met {
        Ok(met) => met.line,
        Err(lost) => return unheard(lost),
    };
    // All of it is said at once: nothing waits for an answer to what comes before it.
    let mut faces = desk.faces().digests();
    faces.truncate(desk.limits.faces);
    let hello = ToLender::Hello {
        from: wire::OLDEST,
        to: wire::VERSION,
        faces,
        limits: desk.limits.clone(),
    };
    let ask = ToLender::Ask {
        view,
        about: about.about(),
    };
    let (Some(hello), Some(ask)) = (said(&desk.limits, &hello), said(&desk.limits, &ask)) else {
        // What cannot be said cannot be lent either.
        return Ended::Unknown;
    };
    let line = {
        let mut now = loan.now();
        if now.left {
            return Ended::Over(Reason::Done);
        }
        let mut messages = vec![hello, ask];
        if let Some(view) = now.look {
            now.scales.tell(view);
            messages.extend(said(&desk.limits, &look(now.look)));
        }
        messages.extend(said(&desk.limits, &ToLender::Want { have: 0 }));
        now.asked = true;
        for message in &messages {
            // Whoever hung up meanwhile said why before.
            let _ = line.say(message);
        }
        loan.line.get_or_init(|| line)
    };
    // From here on the line is hung up when the two are parted. It was not there to be, if they were before.
    if !desk.is_friend(friend) {
        line.hang_up();
        return Ended::NotPaired;
    }
    let why = converse(desk, loan, line, late);
    if let Some(end) = said(&desk.limits, &ToLender::End(told(&why))) {
        let _ = line.say(&end);
    }
    line.hang_up();
    why
}

/// What the other side is told about the end.
fn told(why: &Ended) -> Reason {
    match why {
        Ended::Over(reason) => *reason,
        _ => Reason::Done,
    }
}

/// Listens until it is over.
fn converse(desk: &Desk, loan: &Borrowing, line: &Line, greeting: Instant) -> Ended {
    let mut ear = Ear::new(desk.limits.message);
    let mut budget = Budget::new(desk.patience.pace);
    let mut pictures: Option<Borrowed> = None;
    let mut answered = false;
    // The whole picture was asked for again, because a difference was one from another.
    let mut again = false;
    loop {
        let late = (!answered).then_some(greeting);
        match line.listen(&mut ear, late) {
            Ok(Heard::Message) => budget.spend(),
            Ok(Heard::Poke | Heard::Left) => continue,
            Ok(Heard::Late) => return Lost::Late.into(),
            // It hangs up on whoever it does not know before it says anything.
            Err(Lost::Gone) if pictures.is_none() => return Ended::TurnedAway,
            Err(lost) => return lost.into(),
        }
        let message = match ToBorrower::read(&ear.message, &desk.limits) {
            Ok(message) => message,
            Err(error) => return Ended::Over(error.into()),
        };
        let Some(borrowed) = &mut pictures else {
            // Nothing comes before this, but that there is no version both speak.
            let (version, faces, limits) = match message {
                ToBorrower::Hello {
                    version,
                    faces,
                    limits,
                } => (version, faces, limits),
                ToBorrower::End(reason) => return Ended::Over(reason),
                _ => return Lost::Broken.into(),
            };
            if !(wire::OLDEST..=wire::VERSION).contains(&version) {
                return Ended::Over(Reason::Version);
            }
            let both = loan.limits.get_or_init(|| desk.limits.smaller(&limits));
            line.allow(both.at_once());
            match Borrowed::new(desk.limits.clone(), desk.faces(), &faces) {
                Ok(borrowed) => pictures = Some(borrowed),
                Err(error) => return Ended::Over(error.into()),
            }
            continue;
        };
        if let ToBorrower::Picture(_) = message {
            borrowed.expects(&loan.now().scales);
        }
        let taken = match borrowed.take(&message) {
            Ok(taken) => taken,
            Err(wire::Error::Base) if !again => {
                again = true;
                loan.now().asked = true;
                if let Some(want) = said(&desk.limits, &ToLender::Want { have: 0 }) {
                    let _ = line.say(&want);
                }
                continue;
            }
            Err(error) => return Ended::Over(error.into()),
        };
        let mut now = loan.now();
        let lent = now.stage == Stage::Lent;
        match message {
            // Pictures are of what is lent, and come one by one, each when it was asked for.
            _ if taken != Taken::Other && !lent => return Lost::Broken.into(),
            ToBorrower::Picture(_) => {
                if !std::mem::take(&mut now.asked) {
                    return Lost::Broken.into();
                }
                again = false;
                now.scales.made();
                let shown = borrowed.shown().clone();
                now.answered = shown.answered;
                now.shown = Some(shown);
                now.picture = true;
            }
            _ if taken == Taken::Held => {
                now.answered = borrowed.shown().answered;
                // Only whoever waits for it needs to know.
                if !now.late {
                    continue;
                }
                now.picture = true;
            }
            ToBorrower::Answer(answer) if !lent => {
                answered = true;
                now.stage = match answer {
                    Answer::Asking if now.stage == Stage::Calls => Stage::Asks,
                    Answer::Granted { may_use, may_paste } => {
                        now.rights = rights(may_use, may_paste);
                        Stage::Lent
                    }
                    Answer::Refused => return Ended::Refused,
                    Answer::Unknown => return Ended::Unknown,
                    Answer::Asking => return Lost::Broken.into(),
                };
                now.word = true;
            }
            ToBorrower::End(reason) => return Ended::Over(reason),
            ToBorrower::Covered(covered) if lent => {
                now.covered = covered;
                now.word = true;
            }
            ToBorrower::Rights { may_use, may_paste } if lent => {
                now.rights = rights(may_use, may_paste);
                now.word = true;
            }
            ToBorrower::Title(title) if lent => {
                title.clone_into(&mut now.title);
                now.word = true;
            }
            ToBorrower::Copied(text) if lent => {
                now.copied = Some(text.to_owned());
                now.word = true;
            }
            _ => return Lost::Broken.into(),
        }
        drop(now);
        desk.wake();
    }
}

fn rights(act: bool, paste: bool) -> Rights {
    Rights {
        see: true,
        act,
        paste,
    }
}

/// Shows views that other applications lend.
///
/// It needs what wakes the host: give it in [`Render::mounted`](xen::Render::mounted).
pub struct Borrower {
    desk: Arc<Desk>,
}

impl Borrower {
    /// Can ask `friends`.
    pub fn new(friends: Friends) -> Self {
        Self {
            desk: Arc::new(Desk {
                friends,
                typefaces: Vec::new(),
                limits: Limits::default(),
                patience: Patience::default(),
                place: None,
                leads_out,
                pastes,
                faces: OnceLock::new(),
                redraw: Mutex::default(),
                loans: Mutex::default(),
            }),
        }
    }

    fn set(mut self, change: impl FnOnce(&mut Desk)) -> Self {
        // No thread has it before the first question.
        if let Some(desk) = Arc::get_mut(&mut self.desk) {
            change(desk);
        }
        self
    }

    /// A face this application has. A text in a face the lender has too crosses as text, and is as sharp and as quick
    /// here as at home; any other crosses as the pixels of its letters. Say so before the first question.
    pub fn face(self, face: Typeface) -> Self {
        self.set(|desk| desk.typefaces.push(face))
    }

    /// Other bounds than the usual ones. Say so before the first question. A lender hears of them too.
    pub fn limits(self, limits: Limits) -> Self {
        self.set(|desk| desk.limits = limits.countable())
    }

    /// Other times than the usual ones. Say so before the first question.
    pub fn patience(self, patience: Patience) -> Self {
        self.set(|desk| desk.patience = patience)
    }

    /// Meets the others in this directory: see [`Lender::at`](crate::Lender::at).
    pub fn at(self, directory: impl Into<PathBuf>) -> Self {
        let directory = directory.into();
        self.set(|desk| desk.place = Some(directory))
    }

    /// Other strokes that take the keyboard out of a view than Shift with Escape. Everything else a person types there
    /// is the lender's, so there has to be one: nobody may be locked in. The application sees every stroke first, and
    /// what it does not give to the view it keeps.
    pub fn leads_out(self, strokes: fn(&Keystroke<'_>) -> bool) -> Self {
        self.set(|desk| desk.leads_out = strokes)
    }

    /// Other strokes that paste than V with Control or Meta, whatever else is held, and Insert with Shift. With such a
    /// stroke the text on the clipboard goes to the lender, if it gave the right to paste, and with no other.
    pub fn pastes(self, strokes: fn(&Keystroke<'_>) -> bool) -> Self {
        self.set(|desk| desk.pastes = strokes)
    }

    /// What wakes the host, as [`Render::mounted`](xen::Render::mounted) is given it. It is woken when a view has
    /// something new.
    pub fn mounted(&mut self, redraw: Redraw) {
        let waker = self.desk.redraw.lock();
        *waker.unwrap_or_else(PoisonError::into_inner) = Some(redraw);
        // Whoever has somebody to ask will ask. The files are read by then.
        if !self.desk.friends.all().is_empty() {
            let desk = self.desk.clone();
            let _ = thread::Builder::new()
                .name("xen-lend faces".into())
                .spawn(move || {
                    desk.faces();
                });
        }
    }

    /// Asks a friend for the view it calls `view`, about something the person chose. The answer is in
    /// [`View::standing`]: nothing waits for it. Drop the view to give it back.
    pub fn ask(&self, lender: &Id, view: &str, about: Topic) -> View {
        let friend = self.desk.friends.by_id(lender);
        let loan = Arc::new(Borrowing::default());
        match &friend {
            None => loan.now().stage = Stage::Ended(Ended::NotPaired),
            Some(friend) => {
                self.desk.deals(friend, &loan);
                let (desk, shared) = (self.desk.clone(), loan.clone());
                let (friend, view) = (friend.clone(), view.to_owned());
                let talks = thread::Builder::new()
                    .name("xen-lend view".into())
                    .spawn(move || {
                        let why = borrow(&desk, &shared, &friend, &view, &about);
                        // Whatever was heard last: the person ended it here.
                        let parted = !desk.is_friend(&friend);
                        over(&shared, if parted { Ended::NotPaired } else { why });
                        desk.wake();
                    });
                if let Err(error) = talks {
                    let why = Shut::System(error.to_string());
                    over(&loan, Ended::Shut(why));
                }
            }
        }
        View::new(self.desk.clone(), loan, friend)
    }

    /// Introduces this application to another, while the person has [opened](crate::Lender::pair) that one for it: it
    /// is called until it opens, for as long as `within`. Both show the same digits, and the person says yes in both.
    pub fn pair(&self, lender: &Id, within: Duration) -> Pairing {
        let pairing = Pairing(Arc::default());
        let (desk, meeting) = (self.desk.clone(), pairing.0.clone());
        let (id, until) = (lender.clone(), Instant::now() + within);
        let talks = thread::Builder::new()
            .name("xen-lend pairing".into())
            .spawn(move || {
                let news = match introduce(&desk, &meeting, &id, until) {
                    Ok(friend) => Meeting::Paired(friend),
                    Err(why) => Meeting::Unpaired(why),
                };
                meeting.tell(news);
                desk.wake();
            });
        if let Err(error) = talks {
            let why = Ended::Shut(Shut::System(error.to_string()));
            pairing.0.tell(Meeting::Unpaired(why));
        }
        pairing
    }

    /// Who can be asked.
    pub fn friends(&self) -> &Friends {
        &self.desk.friends
    }
}

/// The loan is over. Nothing of the view is kept.
fn over(loan: &Borrowing, why: Ended) {
    let mut now = loan.now();
    now.stage = Stage::Ended(why);
    now.shown = None;
    now.rights = Rights::default();
    now.covered = false;
    now.word = true;
}

impl fmt::Debug for Borrower {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Borrower")
            .field("friends", &self.desk.friends)
            .finish()
    }
}

/// Two applications are being paired, as the one that called sees it. Drop it to leave.
pub struct Pairing(Arc<Introducing>);

/// How far a [`Pairing`] is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Meeting {
    /// The other is called. It opens once the person says so in it.
    #[default]
    Calls,
    /// It is there. Show the digits, and answer with [`Pairing::agree`].
    Meets(Stranger),
    /// The person said yes in both.
    Paired(Friend),
    /// They are not paired: the other never opened, the person said no in one of the two, somebody left, or it took
    /// too long.
    Unpaired(Ended),
}

#[derive(Default)]
struct Introducing {
    line: OnceLock<Line>,
    now: Mutex<Introduced>,
}

#[derive(Default)]
struct Introduced {
    meeting: Meeting,
    agreed: Option<bool>,
    changed: bool,
    left: bool,
}

impl Introducing {
    fn now(&self) -> MutexGuard<'_, Introduced> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self, meeting: Meeting) {
        let mut now = self.now();
        now.meeting = meeting;
        now.changed = true;
    }
}

impl Pairing {
    /// How far it is.
    pub fn meeting(&self) -> Meeting {
        self.0.now().meeting.clone()
    }

    /// Whether [`meeting`](Self::meeting) is another than when this was asked last. For
    /// [`Render::woken`](xen::Render::woken).
    pub fn woken(&mut self) -> bool {
        std::mem::take(&mut self.0.now().changed)
    }

    /// What the person said about the [other](Meeting::Meets): whether the digits are the same, and it is the
    /// application that was meant.
    pub fn agree(&mut self, yes: bool) {
        self.0.now().agreed.get_or_insert(yes);
        if let Some(line) = self.0.line.get() {
            line.poke();
        }
    }
}

impl Drop for Pairing {
    fn drop(&mut self) {
        self.0.now().left = true;
        if let Some(line) = self.0.line.get() {
            line.hang_up();
        }
    }
}

impl fmt::Debug for Pairing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.meeting().fmt(f)
    }
}

/// Finds out who is there, and whether the person meant it.
fn introduce(desk: &Desk, meeting: &Introducing, id: &Id, until: Instant) -> Result<Friend, Ended> {
    let (met, peer) = loop {
        let late = Instant::now() + desk.patience.greeting;
        let there = desk.knock(id).and_then(|(stream, peer)| {
            let met = channel::call(stream, late, &desk.friends.secret(), id, None);
            Ok((met.map_err(unheard)?, peer))
        });
        match there {
            Ok(there) => break there,
            // It is not running yet, or the person did not say there that it may be paired.
            Err(Ended::NotThere | Ended::TurnedAway)
                if Instant::now() + KNOCKS < until && !meeting.now().left =>
            {
                thread::sleep(KNOCKS);
            }
            Err(why) => return Err(why),
        }
    };
    let line = meeting.line.get_or_init(|| met.line);
    if meeting.now().left {
        line.hang_up();
        return Err(Ended::Over(Reason::Done));
    }
    let mut ear = Ear::new(pair::LONGEST);
    let late = Instant::now() + desk.patience.greeting;
    let own = desk.friends.own();
    let (says, digits) = pair::meet(line, &mut ear, late, &met.mark, Side::Caller, &own)?;
    if says.id != *id {
        line.hang_up();
        return Err(Ended::Stranger);
    }
    meeting.tell(Meeting::Meets(Stranger {
        replaces: desk.friends.replaced(&says.id, &met.key),
        says: says.clone(),
        program: peer.program.clone(),
        digits,
    }));
    desk.wake();
    let late = Instant::now() + desk.patience.question;
    let both = pair::both_agree(line, &mut ear, late, || meeting.now().agreed);
    line.hang_up();
    if !both {
        return Err(Ended::Refused);
    }
    let friend = Friend {
        key: met.key,
        id: says.id,
        name: says.name,
        program: peer.program,
        rights: Vec::new(),
    };
    desk.friends.meet(friend.clone()).map_err(Ended::Shut)?;
    // The first question comes soon.
    desk.faces();
    Ok(friend)
}
