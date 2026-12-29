//! The side that borrows.
//!
//! One thread for each view talks to the lender: it calls, makes the pictures of what comes, and wakes the host. The
//! application never waits, for that thread or for the other application. What is there is painted, and what a person
//! does leaves at once.
use crate::{
    Friend, Friends, Id, Introduction, Key, Limits, Patience, Rights, Shut, Stranger, Topic, View,
    channel::{
        self, Ear, Heard, Line, Lost, Peer, Place, Stream,
        pair::{self, Side},
    },
    friends::Dealings,
    picture::{Borrowed, Faces, Scales, Shown, Taken},
    start::{Spawn, start},
    terms::Budget,
    wire::{self, Answer, PASTES, Reason, ToBorrower, ToLender, Whom},
};
use std::{
    collections::VecDeque,
    fmt, io,
    path::PathBuf,
    process::{Child, Command},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak},
    thread,
    time::{Duration, Instant},
};
use xen::{
    Around, Handover, KeyValue, Keystroke, NamedKey, OutletView, Redraw, Typeface, WindowCommand,
};

#[cfg(all(test, target_os = "linux"))]
mod tests;

/// How often an application that wants to be paired knocks, while the other does not open.
const KNOCKS: Duration = Duration::from_millis(250);
/// How often one knocks that was started just now.
const STARTS: Duration = Duration::from_millis(20);
/// How long the window that is to have the view may take to be there. One that opens after a question was asked would lie
/// over it, so the desktop is asked for leave for the other program only then.
const OPENS: Duration = Duration::from_millis(250);
/// What a person asked for may bring the other application to the front for so long: a desktop remembers no longer.
const ASKED: Duration = Duration::from_secs(10);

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
    starts: Option<Spawn>,
    pub leads_out: fn(&Keystroke<'_>) -> bool,
    /// The faces both sides may have. All of their files are read for it, once, by whichever thread needs it first.
    faces: OnceLock<Faces>,
    redraw: Mutex<Option<Redraw>>,
    /// Whose views were asked for, as long as anybody has them.
    loans: Mutex<Vec<(Key, Weak<Borrowing>)>>,
    /// Who was started, and when.
    started: Mutex<Vec<(Key, Instant)>>,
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

    fn redraw(&self) -> Option<Redraw> {
        let redraw = self.redraw.lock().unwrap_or_else(PoisonError::into_inner);
        redraw.clone()
    }

    pub fn wake(&self) {
        if let Some(redraw) = self.redraw() {
            redraw.request();
        }
    }

    fn place(&self) -> Result<Place, Shut> {
        match &self.place {
            Some(directory) => Place::within(directory),
            None => Place::find(),
        }
    }

    /// Knocks at the door of `id`. Whoever is there runs as this person, or there is nobody.
    fn knock(&self, id: &Id) -> Result<(Stream, Peer), Ended> {
        let stream = self.place().map_err(Ended::Shut)?.knock(id);
        let stream = stream.ok_or(Ended::NotThere)?;
        let peer = channel::peer(&stream).ok_or(Ended::NotThere)?;
        Ok((stream, peer))
    }

    /// The same at the door of a friend. One that does not run is started, if that is wanted, and knocked at until it
    /// opens. `left` says whether nobody waits for it any more.
    fn visit(&self, friend: &Friend, left: impl Fn() -> bool) -> Result<(Stream, Peer), Ended> {
        let late = Instant::now() + self.patience.starts;
        let mut started = false;
        loop {
            match self.knock(&friend.id) {
                Err(Ended::NotThere)
                    if self.starts.is_some() && Instant::now() < late && !left() => {}
                there => return there,
            }
            if !std::mem::replace(&mut started, true) && !self.start(friend) {
                return Err(Ended::NotThere);
            }
            thread::sleep(STARTS);
        }
    }

    /// Starts the program of a friend, if it is known and nobody did a moment ago. Returns whether it may come.
    fn start(&self, friend: &Friend) -> bool {
        let mut all = self.started.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|(_, at)| at.elapsed() < self.patience.starts);
        if all.iter().any(|(key, _)| *key == friend.key) {
            return true;
        }
        let program = friend.program.as_deref().zip(self.starts);
        let starts = program.is_some_and(|(program, spawn)| start(program, spawn).is_ok());
        if starts {
            all.push((friend.key, Instant::now()));
        }
        starts
    }

    /// Asks the desktop for leave for another program to come to the front, and tells the lender of the view what came.
    fn lead(&self, loan: &Arc<Borrowing>, whom: Whom, lender: &Peer) {
        let to = match whom {
            Whom::Lender => lender.process.and_then(|process| process.number()),
            Whom::Started => None,
            Whom::Process(number) => Some(number),
        };
        let loan = Arc::downgrade(loan);
        let tell = move |leave: Option<Handover>| {
            if let Some(loan) = loan.upgrade() {
                loan.lead(leave.as_ref());
            }
        };
        match self.redraw() {
            Some(redraw) => redraw.hand_over(to, tell),
            None => tell(None),
        }
    }
}

/// Shift and Escape.
fn leads_out(stroke: &Keystroke<'_>) -> bool {
    stroke.key == KeyValue::Named(NamedKey::Escape) && stroke.modifiers.shift()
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
    /// What the view is about, once the lender said that it is something else than was asked for.
    pub about: Option<Topic>,
    /// What the person did in the view that this side has to do something with, each time the last of it.
    pub copied: Option<String>,
    pub selected: Option<String>,
    pub chose: Option<Topic>,
    /// What its window asks of whoever shows it, the last of each kind, and every text to paste.
    pub asks: Vec<WindowCommand>,
    /// Which field is written in there, the last one that takes a password, and whether files would be taken where they
    /// are held.
    pub field: u32,
    pub secret: u32,
    pub takes: bool,
    pub shown: Option<Shown>,
    /// The number of the last thing done here that was taken account of there.
    pub answered: u32,
    /// Something is new since the view looked: a picture, or anything else.
    pub picture: bool,
    pub word: bool,
    /// The view waits to hear that something was taken account of, and says so.
    pub late: bool,
    /// How the view is seen, the colours around it and what it should be about, as it was said or is to be said.
    pub look: Option<OutletView>,
    pub around: Option<Around>,
    pub turns: Option<Topic>,
    /// Until when a program may come to the front because of what was done here. Once for each thing that is done.
    pub leads: Option<Instant>,
    /// Somebody waits for the window that shows the view.
    pub opens: bool,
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

    /// Answers the lender that asked for leave to come to the front.
    fn lead(&self, leave: Option<&Handover>) {
        let leave = leave.map_or("", Handover::as_str);
        if let Some((line, limits)) = self.line.get().zip(self.limits.get())
            && let Some(said) = said(limits, &ToLender::Front(leave))
        {
            let _ = line.say(&said);
        }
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
    let OutletView { size, scale, .. } = view.unwrap_or(OutletView::new((0., 0.), 1.));
    ToLender::Look { size, scale, seen }
}

/// Shakes hands with whoever is at the door of a friend. Returns the line to it, and until when it may take to answer.
fn greet(
    desk: &Desk,
    friend: &Friend,
    (stream, peer): (Stream, &Peer),
) -> Result<(Line, Instant), Ended> {
    if peer.program != friend.program {
        return Err(Ended::Moved(peer.program.clone()));
    }
    let late = Instant::now() + desk.patience.greeting;
    let own = desk.friends.secret();
    let met = channel::call(stream, late, &own, &friend.id, Some(&friend.key));
    Ok((met.map_err(unheard)?.line, late))
}

/// The first thing to say.
fn hello(desk: &Desk) -> Option<Vec<u8>> {
    let mut faces = desk.faces().digests();
    faces.truncate(desk.limits.faces);
    let hello = ToLender::Hello {
        from: wire::OLDEST,
        to: wire::VERSION,
        faces,
        limits: desk.limits.clone(),
    };
    said(&desk.limits, &hello)
}

/// Everything from the knock to the last word. Returns why it is over.
fn borrow(desk: &Desk, loan: &Arc<Borrowing>, friend: &Friend, view: &str, about: &Topic) -> Ended {
    let (stream, peer) = match desk.visit(friend, || loan.now().left) {
        Ok(there) => there,
        Err(why) => return why,
    };
    let (line, late) = match greet(desk, friend, (stream, &peer)) {
        Ok(met) => met,
        Err(why) => return why,
    };
    // All of it is said at once: nothing waits for an answer to what comes before it.
    let ask = ToLender::Ask {
        view,
        about: about.about(),
    };
    let (Some(hello), Some(ask)) = (hello(desk), said(&desk.limits, &ask)) else {
        // What cannot be said cannot be lent either.
        return Ended::Unknown;
    };
    let line = {
        let mut now = loan.now();
        if now.left {
            return Ended::Over(Reason::Done);
        }
        let mut messages = vec![hello, ask];
        if now.around.is_some() {
            messages.extend(said(&desk.limits, &ToLender::Around(now.around)));
        }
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
    let why = converse(desk, loan, line, &peer, friend, late);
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

/// Asks a friend that runs what it lends, and for nothing else. Returns whether that is news.
fn look_in(desk: &Desk, friend: &Friend) -> Result<bool, Ended> {
    let (stream, peer) = desk.knock(&friend.id)?;
    let (line, late) = greet(desk, friend, (stream, &peer))?;
    let hello = hello(desk).ok_or(Ended::Unknown)?;
    line.say(&hello)?;
    let mut ear = Ear::new(desk.limits.message);
    let offers = loop {
        match line.listen(&mut ear, Some(late))? {
            Heard::Message => {}
            Heard::Poke | Heard::Left => continue,
            Heard::Late => return Err(Lost::Late.into()),
        }
        match ToBorrower::read(&ear.message, &desk.limits) {
            Ok(ToBorrower::Hello { version, .. }) if version == wire::VERSION => {}
            Ok(ToBorrower::Offers(offers)) => break offers,
            Ok(ToBorrower::End(why)) => return Err(Ended::Over(why)),
            _ => return Err(Lost::Broken.into()),
        }
    };
    if let Some(end) = said(&desk.limits, &ToLender::End(Reason::Done)) {
        let _ = line.say(&end);
    }
    line.hang_up();
    Ok(desk.friends.lends(&friend.key, offers))
}

/// Listens until it is over.
fn converse(
    desk: &Desk,
    loan: &Arc<Borrowing>,
    line: &Line,
    peer: &Peer,
    friend: &Friend,
    greeting: Instant,
) -> Ended {
    let mut ear = Ear::new(desk.limits.message);
    let mut budget = Budget::new(desk.patience.pace);
    let mut pictures: Option<Borrowed> = None;
    let mut answered = false;
    // The whole picture was asked for again, because a difference was one from another.
    let mut again = false;
    // Who is to come to the front there, and until when that waits for the window that has the view here.
    let mut leads: VecDeque<(Whom, Instant)> = VecDeque::new();
    loop {
        let opens = {
            let mut now = loan.now();
            let is_open = now.look.is_some();
            let waits = leads
                .front()
                .filter(|(_, until)| !is_open && Instant::now() < *until);
            now.opens = waits.is_some();
            waits.map(|(_, until)| *until)
        };
        if opens.is_none()
            && let Some((whom, _)) = leads.pop_front()
        {
            desk.lead(loan, whom, peer);
            continue;
        }
        let late = (!answered).then_some(greeting);
        match line.listen(&mut ear, late.into_iter().chain(opens).min()) {
            Ok(Heard::Message) => budget.spend(),
            Ok(Heard::Poke | Heard::Left) => continue,
            Ok(Heard::Late) if late.is_none_or(|late| Instant::now() < late) => continue,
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
            let mut now = loan.now();
            if let Some(topic) = now.turns.take()
                && let Some(said) = said(both, &ToLender::Turn(topic.about()))
            {
                let _ = line.say(&said);
            }
            drop(now);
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
            ToBorrower::Selected(text) if lent => {
                now.selected = Some(text.to_owned());
                now.word = true;
            }
            ToBorrower::About(about) if lent => {
                now.about = Some(about.into());
                now.word = true;
            }
            ToBorrower::Chose(about) if lent => {
                now.chose = Some(about.into());
                now.word = true;
            }
            ToBorrower::Asks(command) if lent => {
                let kind = std::mem::discriminant(&command);
                if pastes(&command) {
                    // Each has an answer of its own.
                    if now.asks.iter().filter(|one| pastes(one)).count() >= PASTES {
                        return Lost::Broken.into();
                    }
                } else {
                    now.asks.retain(|one| std::mem::discriminant(one) != kind);
                }
                now.asks.push(command);
                now.word = true;
            }
            ToBorrower::Field(field) if lent => {
                now.field = field;
                now.word = true;
            }
            ToBorrower::Secret(field) if lent => {
                now.secret = field;
                // It counts once that field is written in.
                continue;
            }
            ToBorrower::Takes(takes) if lent => {
                now.takes = takes;
                // It is asked again with the next move.
                continue;
            }
            ToBorrower::Offers(offers) => {
                drop(now);
                if desk.friends.lends(&friend.key, offers) {
                    desk.wake();
                }
                continue;
            }
            ToBorrower::Front(whom) => {
                let leads_out = now.leads.take().is_some_and(|until| Instant::now() < until);
                drop(now);
                if leads_out {
                    leads.push_back((whom, Instant::now() + OPENS));
                } else {
                    // Nobody did anything here that it could follow from.
                    loan.lead(None);
                }
                continue;
            }
            _ => return Lost::Broken.into(),
        }
        drop(now);
        desk.wake();
    }
}

fn pastes(command: &WindowCommand) -> bool {
    matches!(command, WindowCommand::Paste | WindowCommand::PastePrimary)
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
                starts: None,
                leads_out,
                faces: OnceLock::new(),
                redraw: Mutex::default(),
                loans: Mutex::default(),
                started: Mutex::default(),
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
    /// is the lender's, so there has to be one: nobody may be locked in. What the application takes in
    /// [`Render::key`](xen::Render::key) it has before the view.
    pub fn leads_out(self, strokes: fn(&Keystroke<'_>) -> bool) -> Self {
        self.set(|desk| desk.leads_out = strokes)
    }

    /// Starts the program of a friend that is asked for a view and does not run, and waits for it to lend
    /// ([`Patience::starts`]). It is the program the system named when the two were paired, and it is told one word that
    /// is always the same: what is asked for it hears as any other time, once it knows by whom.
    /// [`was_called`](crate::was_called) says there why it runs.
    pub fn starts(self) -> Self {
        self.starts_by(Command::spawn)
    }

    /// The same, in another way than [`Command::spawn`]. A program that is started has the limits, the priority and the
    /// signals of this one, which may have changed its own and has to put them back for the other. `spawn` is given the
    /// command as it is to run, and is called on a thread of this crate.
    pub fn starts_by(self, spawn: fn(&mut Command) -> io::Result<Child>) -> Self {
        self.set(|desk| desk.starts = Some(spawn))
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
    ///
    /// Ask because of something the person did just now: that is what lets the question come to the front of the desktop
    /// over there. `id` is what the application is told of in the window that has the view, see [`View`].
    pub fn ask<A: Copy + Eq>(&self, lender: &Id, view: &str, about: Topic, id: A) -> View<A> {
        let friend = self.desk.friends.by_id(lender);
        let loan = Arc::new(Borrowing::default());
        loan.now().leads = Some(Instant::now() + ASKED);
        match &friend {
            None => loan.now().stage = Stage::Ended(Ended::NotPaired),
            Some(friend) => {
                self.desk.deals(friend, &loan);
                let (desk, shared) = (self.desk.clone(), loan.clone());
                let (friend, view, about) = (friend.clone(), view.to_owned(), about.clone());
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
        View::new(self.desk.clone(), loan, friend, about, id)
    }

    /// Asks every friend that runs what it lends now, without a word to its person: the answer is in
    /// [`Friend::offers`], and the host is woken when it is another than before. For the moment before a menu is shown.
    /// Whoever lends a view already says it with that.
    pub fn refresh(&self) {
        let desk = self.desk.clone();
        let friends = desk.friends.all();
        // Without a thread everything stays as it is known.
        let _ = thread::Builder::new()
            .name("xen-lend offers".into())
            .spawn(move || {
                for friend in friends {
                    if look_in(&desk, &friend) == Ok(true) {
                        desk.wake();
                    }
                }
            });
    }

    /// Who waits to be paired now, because the person said so [there](crate::Lender::pair): what each says of itself,
    /// to choose from. Nothing proves it. Whether it is the one that was meant is found out with the digits.
    ///
    /// It looks at a few files, and is quick. Nothing wakes the host when somebody comes: look again while the choice is
    /// shown.
    pub fn waiting(&self) -> Vec<Introduction> {
        let own = self.desk.friends.own();
        let mut waiting = self
            .desk
            .place()
            .map_or(Vec::new(), |place| place.waiting());
        waiting.retain(|one| one.id != own.id);
        waiting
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
        offers: Vec::new(),
    };
    desk.friends.meet(friend.clone()).map_err(Ended::Shut)?;
    // The first question comes soon.
    desk.faces();
    // What it lends is what a person looks for next. It may find out a moment later that the two are paired.
    let late = Instant::now() + desk.patience.greeting;
    while look_in(desk, &friend) == Err(Ended::TurnedAway) && Instant::now() < late {
        thread::sleep(STARTS);
    }
    Ok(desk.friends.by_key(&friend.key).unwrap_or(friend))
}
