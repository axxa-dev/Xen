//! The side that lends.
//!
//! One thread stands at the door, and one attends to each caller. Neither calls the application: what they find out
//! waits as [`News`], and the host is woken for it. What the person decided, and nothing else, moves a call on: until
//! then a caller can say how large its place is and how long it waits, and no more.
use crate::{
    Friend, Friends, Introduction, Key, Limits, Name, Offer, Patience, Rights, Shut, Topic,
    channel::{
        self, Bell, Door, Ear, End, Errand, Heard, Line, Lost, Met, Notice, Peer, Place, Sign,
        Stream,
        pair::{self, Side},
    },
    friends::Dealings,
    names::Digits,
    outlet::LoanOutlet,
    picture::Faces,
    terms::{Budget, Pauses},
    wire::{self, Answer, PASTES, Reason, ToBorrower, ToLender, Whom},
};
use std::{
    collections::VecDeque,
    fmt,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak},
    thread,
    time::{Duration, Instant},
};
use xen::{
    Act, Around, Did, Handover, OutletView, OutletWaker, Paste, Pointer, Redraw, Typeface,
    WindowCommand, Windows,
};

#[cfg(all(test, target_os = "linux"))]
mod tests;

/// Moves of a pointer that wait for the host one by one. From there on the last one stands for those before it.
const MOVES: usize = 256;
/// Everything that may wait for the host.
const ACTS: usize = 4096;
/// Fingers that may be down at a time, as the messages count them.
const CONTACTS: usize = 16;
/// What was done and changed nothing that is seen is answered after so long.
const SETTLED: Duration = Duration::from_millis(100);
/// Who may wait at a time for the word of the other side whether they may come to the front there.
const FRONTS: usize = 4;

/// One view, lent or asked for: its number for as long as the application runs. None is given twice.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LoanId(u64);

impl fmt::Debug for LoanId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "loan {}", self.0)
    }
}

/// For how long the person said yes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lasts {
    /// For this one view, until it ends.
    Once,
    /// Every time that application asks for a view of this name, until one of the two ends.
    WhileBothRun,
    /// Until the person takes it back, also after both were started anew. Of a view that
    /// [runs commands](Offer::runs_commands) only seeing it is kept so long, and using it for as long as both run. So
    /// is everything where the system does not tell which program the other one is.
    ///
    /// It is kept for the program at the other end, and that is as good as the person's own login: whoever can start
    /// programs as this person can start that one too, and have it do what it is let.
    UntilTakenBack,
}

/// An application that is not known and asks to be, while pairing is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stranger {
    /// Who it says it is. Nothing proves it. The digits say that the application that shows the same ones is the one
    /// at the other end, and the person knows which application that is.
    pub says: Introduction,
    /// The program it runs, if the system tells.
    pub program: Option<PathBuf>,
    /// What it shows too, if nobody stands between the two.
    pub digits: Digits,
    /// The friend that has the identity it says it has. That one is no friend any more once this one is, and all it was
    /// allowed is gone: as it should be for an application that lost its key, and as somebody would like it who wants
    /// to be taken for that friend. Show it.
    pub replaces: Option<Friend>,
}

/// An application asks for a view, and the person has to say whether it may have it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// What to answer with.
    pub loan: LoanId,
    /// Who asks.
    pub friend: Friend,
    /// The program that asks with the friend's key, if it is not the one that was paired: an update that moved it, or
    /// somebody who took the key. What was allowed before is not allowed to it. `None` inside is a program the system
    /// does not tell.
    pub moved: Option<Option<PathBuf>>,
    /// The name of the view.
    pub view: String,
    /// What it should be about. It is a value to look at, and never something to run. Show it as it
    /// [displays](Topic#impl-Display-for-Topic): it was written by the one who asks.
    pub about: Topic,
    /// Whether what is typed in it runs.
    pub runs_commands: bool,
    /// What it may do already: it sees the view, and the question is whether it may use it.
    pub may: Rights,
}

/// A view that is lent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loan {
    /// Its number.
    pub id: LoanId,
    /// To whom.
    pub friend: Friend,
    /// The name it was asked for by.
    pub view: String,
    /// What it was asked to be about, or what [`Lender::about`] said since.
    pub about: Topic,
    /// What may be done with it now.
    pub rights: Rights,
    /// It is [covered](Lender::cover). One that is lent while another loan of a view of that name is covered begins
    /// so, whoever it is lent to, and also one that follows a loan that was covered when it ended: they may show the
    /// same. If this one does not, show it with [`Lender::cover`].
    pub covered: bool,
}

/// What happened since the application last asked, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// Somebody wants to be paired. Show the digits and answer with [`Lender::agree`].
    Meets(Stranger),
    /// The two are paired: the person said yes in both.
    Paired(Friend),
    /// They are not: the person said no in one of the two, or somebody left, or it took too long.
    Unpaired,
    /// Somebody asks. Answer with [`Lender::lend`] or [`Lender::refuse`].
    Asks(Question),
    /// The question needs no answer any more: whoever asked is gone, or it stood for too long.
    Withdrawn(LoanId),
    /// A view is lent from now on, because the person just agreed or has before. [`Lender::windows`] names a window
    /// for it, which shows what the application makes of the name and what it is about.
    Lends(Loan),
    /// It should be about something else from now on: the person there went on to another folder, picked another file.
    /// Nobody agreed to that but to what the question was about, so whether the view follows, or the person here is asked
    /// first, is the application's to say. If it does, say so with [`Lender::about`]. Of several that came one after the
    /// other only the last is told.
    Turned(LoanId, Topic),
    /// It is lent no more, its window is not named any longer, and a question about it needs no answer.
    Ended(LoanId, Reason),
}

/// Lends views to the applications the person paired with this one.
///
/// It is quiet until it is told to [open](Self::open): nobody can call an application whose person did not turn
/// lending on.
pub struct Lender {
    hall: Arc<Hall>,
    door: Option<Stands>,
}

/// The door while it is open.
struct Stands {
    place: Place,
    /// Where others look for it.
    sign: Sign,
    bell: Bell,
    thread: thread::JoinHandle<()>,
}

/// What the application's side and the threads share.
pub(crate) struct Hall {
    friends: Friends,
    typefaces: Vec<Typeface>,
    pub limits: Limits,
    pub patience: Patience,
    place: Option<PathBuf>,
    /// The faces both sides may have. All of their files are read for it, by the thread at the door before it opens.
    pub faces: OnceLock<Faces>,
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    redraw: Option<Redraw>,
    open: bool,
    offers: Vec<Offer>,
    strangers: Vec<Knocking>,
    last: u64,
    news: VecDeque<News>,
    pairing: Option<Pairing>,
    /// The number of the pairing that was opened last, whatever came of it.
    opened: u64,
    calls: Vec<Arc<Call>>,
    /// Who asked for the person's attention, and when.
    asked: Vec<(Key, Instant)>,
    refusals: Vec<Refusal>,
    while_running: Vec<Allowed>,
    /// The views that were covered when a loan of them ended, and not shown again since.
    covered: Vec<String>,
    /// What the host's thread owes the application after the pictures it made for each friend, in all of its views.
    pauses: Pauses,
}

/// What was allowed while both run: to this friend, in this process as long as it runs this program.
struct Allowed {
    key: Key,
    peer: Peer,
    view: String,
    rights: Rights,
}

/// Somebody at the door who did not say yet who it is.
struct Knocking {
    number: u64,
    peer: Peer,
    end: End,
}

impl Knocking {
    /// Whether another is the same program, however often that was started.
    fn is_like(&self, other: &Self) -> bool {
        let (one, two) = (&self.peer, &other.peer);
        one.process == two.process || (one.program.is_some() && one.program == two.program)
    }
}

impl Now {
    /// One of those who did not say who they are makes room for the next: of the program that has the most of them
    /// here, the one that came first. A program that only knocks, however often, keeps nobody else out.
    fn make_room(&mut self) {
        let like = |one: &Knocking| {
            let same = self.strangers.iter().filter(|other| other.is_like(one));
            same.count()
        };
        let counted = self.strangers.iter().enumerate();
        let goes = counted.max_by_key(|(at, one)| (like(one), std::cmp::Reverse(*at)));
        if let Some(at) = goes.map(|(at, _)| at) {
            self.strangers.remove(at).end.hang_up();
        }
    }

    /// Closes the pairing that is open. Returns the line of whoever came to it, who has to be woken for that.
    fn stop_pairing(&mut self) -> Option<Arc<Line>> {
        self.news.retain(|news| !matches!(news, News::Meets(_)));
        self.pairing.take()?.line
    }

    /// The pairing of this number, while it is open.
    fn pairing(&mut self, number: u64) -> Option<&mut Pairing> {
        self.pairing.as_mut().filter(|one| one.number == number)
    }

    /// Whether a view of this name that is lent from now on begins covered: another loan of it is, or the last one was
    /// when it ended. Whoever has a covered view cannot see it by giving it back and asking again.
    fn covers(&self, view: &str, than: LoanId) -> bool {
        self.covered.iter().any(|name| name == view)
            || self.others(view, than).any(|one| one.state().covered)
    }

    /// The other loans of a view of this name, asked for or lent.
    fn others<'a>(&'a self, view: &'a str, than: LoanId) -> impl Iterator<Item = &'a Arc<Call>> {
        self.calls.iter().filter(move |one| {
            let named = |loan: &Loan| loan.view == view;
            one.id != than && one.state().loan.as_ref().is_some_and(named)
        })
    }
}

struct Pairing {
    /// None was opened with it before. What the person says of whoever came to one is not said of anybody who came to
    /// another.
    number: u64,
    until: Instant,
    /// Somebody is shown to the person. Nobody else is heard meanwhile.
    busy: bool,
    line: Option<Arc<Line>>,
    digits: Option<Digits>,
    /// What the person said here.
    agreed: Option<bool>,
    /// What tells others of it, while there is a door.
    notice: Option<Notice>,
}

/// The person said no, and is not asked the same again at once.
struct Refusal {
    key: Key,
    view: String,
    times: u32,
    until: Instant,
}

/// One caller that is paired.
pub(crate) struct Call {
    pub id: LoanId,
    pub key: Key,
    pub line: Line,
    /// What both sides allow, once the other one said what it does. What is said to it keeps to this.
    limits: OnceLock<Limits>,
    /// Held while something of the view crosses. Nobody asks for it who holds the hall or a call.
    crosses: Mutex<()>,
    state: Mutex<State>,
}

/// How far a call is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Stage {
    /// It did not say what it wants.
    #[default]
    Greeted,
    /// The person is asked.
    Asked,
    /// It has the view.
    Lent,
    /// It is over.
    Over(Reason),
}

#[derive(Default)]
pub(crate) struct State {
    pub stage: Stage,
    pub rights: Rights,
    pub covered: bool,
    /// It was, and the host did not look since.
    missed: bool,
    /// What the application was told of it: that somebody asks, and that it is lent and has something to show.
    asks: bool,
    lends: bool,
    /// When the question is no longer worth an answer.
    until: Option<Instant>,
    loan: Option<Loan>,
    /// What is remembered of the answer goes to this process and this program.
    peer: Peer,
    /// How the view is seen there, and that the host did not hear of it yet.
    look: Option<OutletView>,
    unheard: bool,
    /// The host has to hear how it is seen before it composes: a picture was asked for after that was said, and has to
    /// be for the scale it has since.
    pub behind: bool,
    /// The picture it has while it waits for another.
    pub want: Option<u32>,
    /// A frame was not composed because it did not wait for one, or for another reason that passes.
    pub owed: bool,
    /// None is before this, because the last ones took their time.
    pub rests: Option<Instant>,
    /// The number of the last thing done there: as it was heard, as the host was given it, and as the other side was
    /// told that a picture took account of it.
    heard: u32,
    pub answered: u32,
    told: u32,
    /// When it is told of what was done there, if no picture did before.
    due: Option<Instant>,
    /// The number of the picture that was sent last, and what it sums up to.
    pub last: Option<(u32, u64)>,
    acts: VecDeque<(u32, Act)>,
    /// The pointers that are down there, and whether files are held over the view.
    down: Vec<Pointer>,
    holds_files: bool,
    /// What the text is for that was asked for and did not come yet, in the order it was asked for.
    pastes: VecDeque<Paste>,
    /// The version both speak, and the faces both have.
    pub version: u16,
    pub both: Vec<crate::Digest>,
    waker: Option<OutletWaker>,
    /// The other side was told what is lent here, and is told when that is something else.
    greeted: bool,
    /// The colours of what is around the view there.
    around: Option<Around>,
    /// What the view should be about, said before it was lent.
    turned: Option<Topic>,
    /// Whether what is typed in it runs.
    commands: bool,
    /// It is about something else than the other side knows.
    news: bool,
    /// Who waits to hear whether they may come to the front there, in the order they asked in.
    fronts: VecDeque<Front>,
}

/// Somebody waits to hear whether they may come to the front of the desktop.
struct Front {
    until: Instant,
    /// None once it was too late. The word that comes after all is not for the next one.
    then: Option<Then>,
}
type Then = Box<dyn FnOnce(Option<Handover>) + Send>;

impl Call {
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What both sides allow. Whoever did not say so yet allows what everybody did at first.
    pub fn limits(&self) -> &Limits {
        self.limits.get_or_init(|| Limits::FIRST)
    }

    /// Says something, and returns whether it did: what the other side does not allow is not said.
    pub fn say(&self, message: &ToBorrower<'_>) -> bool {
        let mut said = Vec::new();
        let allowed = message.write(self.limits(), &mut said).is_ok();
        if allowed {
            // A line that is lost is found out by the thread that listens on it.
            let _ = self.line.say(&said);
        }
        allowed
    }

    /// Holds the view open for something of it to cross. `None` if nothing may. Whoever covers the view or ends it, on
    /// whichever thread, goes on once this is let go: nothing of the view crosses after that.
    pub fn open(&self) -> Option<MutexGuard<'_, ()>> {
        let crosses = self.crosses.lock().unwrap_or_else(PoisonError::into_inner);
        self.state().is_open().then_some(crosses)
    }

    /// Waits for what still crosses of a view that is not open any more: for as long as it takes to write a picture that
    /// was composed before.
    fn shut(&self) {
        drop(self.crosses.lock().unwrap_or_else(PoisonError::into_inner));
    }

    /// Ends it, and tells the other side why. Nothing of the view crosses once this returns, whoever ended it first.
    pub fn end(&self, reason: Reason) {
        let mut state = self.state();
        let is_over = matches!(state.stage, Stage::Over(_));
        let mut waker = None;
        if !is_over {
            state.stage = Stage::Over(reason);
            waker = state.waker.take();
        }
        drop(state);
        self.shut();
        if is_over {
            return;
        }
        self.say(&ToBorrower::End(reason));
        self.line.hang_up();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    pub fn wake(state: &State) {
        if let Some(waker) = &state.waker {
            waker.wake();
        }
    }

    /// Asks there for leave for a program to come to the front, because of what the person did there. `then` is called
    /// once in any case, on whichever thread finds out.
    pub fn front(&self, whom: Whom, within: Duration, then: Then) {
        let mut state = self.state();
        let is_over = matches!(state.stage, Stage::Over(_));
        if is_over || state.fronts.len() >= FRONTS {
            drop(state);
            then(None);
            return;
        }
        state.fronts.push_back(Front {
            until: Instant::now() + within,
            then: Some(then),
        });
        // The answers come in the order of the questions, whichever threads ask them.
        self.say(&ToBorrower::Front(whom));
        drop(state);
        // The thread that listens gives up on it when it is late.
        self.line.poke();
    }

    /// Asks there for text to paste, if it is to be had. It comes as something done there.
    pub fn paste(&self, asked: Paste) {
        let Some(_crosses) = self.open() else {
            return;
        };
        let mut state = self.state();
        if !state.rights.paste || state.pastes.len() >= PASTES {
            return;
        }
        let command = match asked.primary {
            true => WindowCommand::PastePrimary,
            false => WindowCommand::Paste,
        };
        // The answers come in the order of the questions.
        if self.say(&ToBorrower::Asks(command)) {
            state.pastes.push_back(asked);
        }
    }

    /// Says what is lent here: as much of it as the other side allows.
    fn offers(&self, offers: &[Offer]) {
        let most = offers.len().min(self.limits().offers);
        self.say(&ToBorrower::Offers(offers[..most].to_vec()));
    }

    /// Says what the view is about, if the other side does not know and it may cross.
    fn say_about(&self) {
        let Some(_crosses) = self.open() else {
            return;
        };
        let mut state = self.state();
        if !std::mem::take(&mut state.news) {
            return;
        }
        let about = state.loan.as_ref().map(|loan| loan.about.clone());
        drop(state);
        if let Some(about) = about {
            self.say(&ToBorrower::About(about.about()));
        }
    }

    /// Says yes, and that there is nothing to see yet if the view is covered.
    fn grant(&self, rights: Rights, covered: bool) {
        let granted = ToBorrower::Answer(Answer::Granted {
            may_use: rights.act,
            may_paste: rights.paste,
        });
        self.say(&granted);
        if covered {
            self.say(&ToBorrower::Covered(true));
        }
    }
}

impl State {
    /// Whether anything of the view may cross now.
    pub fn is_open(&self) -> bool {
        self.stage == Stage::Lent && self.rights.see && !self.covered
    }

    /// How the view is seen, if it may be seen and is.
    pub fn view(&self) -> Option<OutletView> {
        let mut view = self.look.filter(|_| self.is_open())?;
        view.around = self.around;
        Some(view)
    }

    /// The host was told so.
    pub fn heard_view(&mut self) {
        (self.unheard, self.behind) = (false, false);
    }

    /// Whether it was covered since this was asked last. What was composed meanwhile did not cross, and is owed.
    pub fn was_covered(&mut self) -> bool {
        std::mem::take(&mut self.missed)
    }

    /// The next thing done there, for the host.
    pub fn next(&mut self) -> Option<Act> {
        let (number, act) = self.acts.pop_front()?;
        self.answered = number;
        Some(act)
    }

    /// Whether the other side waits to hear that this was taken account of.
    pub fn unanswered(&self, answered: u32) -> bool {
        self.told != answered
    }

    pub fn told(&mut self, answered: u32) {
        self.told = answered;
        self.due = (answered != self.heard).then(|| Instant::now() + SETTLED);
    }

    /// What to tell the other side of what was done there and changed nothing: that the host has done it. Whoever hears
    /// nothing takes the application for one that hangs.
    fn settle(&mut self) -> Option<ToBorrower<'static>> {
        if self.due.is_none_or(|due| Instant::now() < due) {
            return None;
        }
        // What does not wait for the host was given to it, or dropped on purpose.
        if self.acts.is_empty() {
            self.answered = self.heard;
        }
        let answered = self.answered;
        let Some((number, sum)) = self.last.filter(|_| self.is_open()) else {
            // There is no picture to speak of. The next one says it.
            self.due = None;
            return None;
        };
        let news = self.told != answered;
        self.told(answered);
        news.then_some(ToBorrower::Same {
            number,
            answered,
            sum,
        })
    }

    /// Wakes the host for a frame that was not composed, once nothing is in its way any more. `waits` says whether the
    /// other side has yet to read what came before it.
    fn make_up(&mut self, waits: bool) {
        self.rests = self.rests.filter(|rests| Instant::now() < *rests);
        let stands = waits || self.rests.is_some() || self.want.is_none();
        if !stands && std::mem::take(&mut self.owed) {
            Call::wake(self);
        }
    }

    pub fn show_in(&mut self, waker: OutletWaker) {
        self.waker = Some(waker);
    }

    /// Who waited for the other side's word for longer than they wanted to.
    fn late(&mut self) -> Vec<Then> {
        let now = Instant::now();
        let late = self.fronts.iter_mut().filter(|front| front.until <= now);
        late.filter_map(|front| front.then.take()).collect()
    }

    /// Nothing may be given to it any more: what was given and not taken yet is not, and files that are held there are
    /// none for the application.
    fn give_nothing(&mut self) {
        self.acts.retain(|(_, act)| !gives(&act.did));
        if std::mem::take(&mut self.holds_files) {
            let did = Did::FilesHeld(None);
            self.acts.push_back((self.heard, Act { frame: 0, did }));
        }
    }

    /// Lets go of everything that is held there: it may do nothing any more.
    fn let_go(&mut self) {
        self.acts.clear();
        self.give_nothing();
        let number = self.heard;
        let gone = std::mem::take(&mut self.down)
            .into_iter()
            .map(|pointer| Did::Left { pointer });
        for did in gone.chain([
            Did::Modifiers(xen::Modifiers::default()),
            Did::Focused(false),
        ]) {
            self.acts.push_back((number, Act { frame: 0, did }));
        }
    }
}

/// Holds one of the places for callers that did not say who they are.
struct Unknown(Arc<Hall>, u64);

impl Drop for Unknown {
    fn drop(&mut self) {
        self.0.now().strangers.retain(|one| one.number != self.1);
    }
}

/// The one who is shown to the person, in the pairing of this number.
struct Candidate<'a>(&'a Hall, u64);

impl Drop for Candidate<'_> {
    fn drop(&mut self) {
        if let Some(pairing) = self.0.now().pairing(self.1) {
            pairing.busy = false;
            pairing.line = None;
            pairing.digits = None;
            pairing.agreed = None;
        }
    }
}

impl Dealings for Hall {
    /// Nothing is left to it of what it had: not what was allowed while both run, and no view.
    fn end_with(&self, friend: &Key) {
        let mut now = self.now();
        now.while_running.retain(|one| one.key != *friend);
        now.refusals.retain(|no| no.key != *friend);
        let calls = now.calls.clone();
        drop(now);
        for call in calls.iter().filter(|call| call.key == *friend) {
            call.end(Reason::Withdrawn);
        }
    }
}

impl Hall {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has the application hear it, as soon as it asks.
    fn tell(&self, now: MutexGuard<'_, Now>, news: News) {
        let mut now = now;
        now.news.push_back(news);
        let redraw = now.redraw.clone();
        drop(now);
        if let Some(redraw) = redraw {
            redraw.request();
        }
    }

    /// The same, of a call that is not over. Whatever is said of one that is comes before it, and nothing after.
    fn tell_of(&self, call: &Call, news: News) {
        let now = self.now();
        if now.calls.iter().any(|one| one.id == call.id) {
            self.tell(now, news);
        }
    }

    /// When the next picture for this friend can be made, if that is not now.
    pub fn rests(&self, friend: &Key) -> Option<Instant> {
        self.now().pauses.next(friend, Instant::now())
    }

    /// Notes that the host's thread made one for this friend, and began then.
    pub fn made(&self, friend: &Key, began: Instant) {
        self.now().pauses.made(friend, began, Instant::now());
    }

    fn call(&self, loan: LoanId) -> Option<Arc<Call>> {
        let now = self.now();
        now.calls.iter().find(|call| call.id == loan).cloned()
    }

    /// Somebody knocked. Nothing is read from anybody who is not this person, and nobody is kept waiting in line: if
    /// too many are attended to, the door stays shut.
    fn admit(self: &Arc<Self>, stream: Stream) {
        let (Some(peer), Some(end)) = (channel::peer(&stream), End::of(&stream)) else {
            return;
        };
        let mut now = self.now();
        if !now.open || now.calls.len() >= self.patience.callers {
            return;
        }
        while now.strangers.len() >= self.patience.strangers.max(1) {
            now.make_room();
        }
        now.last += 1;
        let number = now.last;
        now.strangers.push(Knocking {
            number,
            peer: peer.clone(),
            end,
        });
        drop(now);
        let unknown = Unknown(self.clone(), number);
        let hall = self.clone();
        // Without a thread there is no caller; the place is given back with what was to run.
        let _ = thread::Builder::new()
            .name("xen-lend caller".into())
            .spawn(move || hall.attend(stream, peer, unknown));
    }

    fn attend(self: &Arc<Self>, stream: Stream, peer: Peer, unknown: Unknown) {
        let late = Instant::now() + self.patience.greeting;
        let own = self.friends.own();
        let met = channel::answer(
            stream,
            late,
            &self.friends.secret(),
            &own.id,
            |key| {
                self.friends.refresh();
                self.friends.by_key(key).is_some()
            },
            || self.opens().is_some(),
        );
        match met {
            Ok(met) if met.errand == Errand::Pair => self.pair(met, peer, late, unknown),
            Ok(met) => {
                let mut ear = Ear::new(ToLender::longest(&self.limits));
                let call = Arc::new(Call {
                    id: self.number(),
                    key: met.key,
                    line: met.line,
                    limits: OnceLock::new(),
                    crosses: Mutex::default(),
                    state: Mutex::new(State {
                        peer,
                        ..State::default()
                    }),
                });
                let why = self.converse(&call, &mut ear, late, unknown);
                self.over(&call, why);
            }
            Err(_) => {}
        }
    }

    fn number(&self) -> LoanId {
        let mut now = self.now();
        now.last += 1;
        LoanId(now.last)
    }

    /// The number of the pairing that is open for somebody who wants to be paired, if the person is shown nobody yet.
    fn opens(&self) -> Option<u64> {
        let now = self.now();
        let pairing = now.pairing.as_ref()?;
        (!pairing.busy && Instant::now() < pairing.until).then_some(pairing.number)
    }

    /// Takes the one place there is for somebody the person is shown.
    fn candidate(&self) -> Option<Candidate<'_>> {
        let number = self.opens()?;
        let mut now = self.now();
        let pairing = now.pairing(number).filter(|pairing| !pairing.busy)?;
        pairing.busy = true;
        Some(Candidate(self, number))
    }

    /// Finds out who is there, and whether the person meant it.
    fn pair(&self, met: Met, peer: Peer, late: Instant, unknown: Unknown) {
        let mut ear = Ear::new(pair::LONGEST);
        let own = self.friends.own();
        let mut candidate = None;
        let mut shows = || {
            candidate = self.candidate();
            candidate.is_some()
        };
        let side = Side::Called(&mut shows);
        let found = pair::meet(&met.line, &mut ear, late, &met.mark, side, &own);
        let (Ok((says, digits)), Some(candidate)) = (found, candidate) else {
            return;
        };
        // It is none of those who only knock any more: nobody sends it away for another who does.
        drop(unknown);
        let number = candidate.1;
        let line = Arc::new(met.line);
        let until = {
            let mut now = self.now();
            let Some(pairing) = now.pairing(number) else {
                return;
            };
            pairing.line = Some(line.clone());
            pairing.digits = Some(digits);
            // Whoever came in time is given the time it takes to compare.
            pairing.until = pairing.until.max(Instant::now() + self.patience.question);
            let until = pairing.until;
            let stranger = Stranger {
                replaces: self.friends.replaced(&says.id, &met.key),
                says: says.clone(),
                program: peer.program.clone(),
                digits,
            };
            self.tell(now, News::Meets(stranger));
            until
        };
        let agreed = || {
            // Pairing was closed meanwhile, or closed and opened for somebody else.
            let mut now = self.now();
            now.pairing(number)
                .map_or(Some(false), |pairing| pairing.agreed)
        };
        let both = pair::both_agree(&line, &mut ear, until, agreed);
        let friend = both.then(|| {
            let friend = Friend {
                key: met.key,
                id: says.id,
                name: says.name,
                program: peer.program,
                rights: Vec::new(),
                offers: Vec::new(),
            };
            self.friends.meet(friend.clone()).ok()?;
            Some(friend)
        });
        line.hang_up();
        drop(candidate);
        // One pairing is for one application, whatever came of it.
        let mut now = self.now();
        now.pairing.take_if(|pairing| pairing.number == number);
        match friend.flatten() {
            Some(friend) => self.tell(now, News::Paired(friend)),
            None if now.opened == number => self.tell(now, News::Unpaired),
            // The person went on to another pairing, and hears of that one.
            None => {}
        }
    }

    /// Everything from the first word of a caller to the last. Returns why it is over.
    fn converse(
        self: &Arc<Self>,
        call: &Arc<Call>,
        ear: &mut Ear,
        late: Instant,
        unknown: Unknown,
    ) -> Reason {
        // What was said at the door could have been said by anybody who heard it said. This could not.
        let hello = hear(&call.line, ear, late).and_then(|()| self.read(ear));
        let ToLender::Hello {
            from,
            to,
            faces,
            limits,
        } = (match hello {
            Ok(hello) => hello,
            Err(why) => return why,
        })
        else {
            return Reason::Broken;
        };
        let both = call.limits.get_or_init(|| self.limits.smaller(&limits));
        call.line.allow(both.at_once());
        let mut now = self.now();
        if !now.open {
            return Reason::Quit;
        }
        // One friend cannot take the places of all others.
        let own = now.calls.iter().filter(|one| one.key == call.key);
        if own.count() >= self.patience.callers.div_ceil(2) {
            return Reason::TooMuch;
        }
        now.calls.push(call.clone());
        drop(now);
        drop(unknown);
        let Some(version) = wire::agree(from, to) else {
            return Reason::Version;
        };
        // The thread at the door found them before it let anybody in.
        let mut both = self.faces.get().map_or(Vec::new(), |own| own.both(&faces));
        both.truncate(call.limits().faces);
        let mut state = call.state();
        state.version = version;
        state.both.clone_from(&both);
        drop(state);
        let hello = ToBorrower::Hello {
            version,
            faces: both,
            limits: self.limits.clone(),
        };
        if !call.say(&hello) {
            return Reason::TooMuch;
        }
        self.greet(call);
        let asked = hear(&call.line, ear, late).and_then(|()| self.read(ear));
        let (view, about) = match asked {
            Ok(ToLender::Ask { view, about }) => (view.to_owned(), Topic::from(about)),
            Ok(ToLender::End(why)) => return why,
            Ok(_) => return Reason::Broken,
            Err(why) => return why,
        };
        if let Err(answer) = self.ask(call, view, about) {
            call.say(&ToBorrower::Answer(answer));
            return Reason::Done;
        }
        let mut budget = Budget::new(self.patience.pace);
        loop {
            let too_late = call.state().late();
            too_late.into_iter().for_each(|then| then(None));
            // The person has a while to answer, and what is lent lasts.
            let late = {
                let mut state = call.state();
                if let Some(same) = state.settle() {
                    call.say(&same);
                }
                state.make_up(call.line.waits());
                let own = match state.stage {
                    Stage::Over(why) => return why,
                    Stage::Asked => state.until,
                    _ => state.due.into_iter().chain(state.rests).min(),
                };
                let waits = state.fronts.iter().filter(|front| front.then.is_some());
                waits.map(|front| front.until).chain(own).min()
            };
            match call.line.listen(ear, late) {
                Ok(Heard::Message) => {
                    budget.spend();
                    let message = match self.read(ear) {
                        Ok(message) => message,
                        Err(why) => return why,
                    };
                    if let Err(why) = self.take(call, message) {
                        return why;
                    }
                }
                Ok(Heard::Poke | Heard::Left) => {}
                Ok(Heard::Late) => {
                    let state = call.state();
                    let too_late = state.until.is_some_and(|until| until <= Instant::now());
                    if state.stage == Stage::Asked && too_late {
                        drop(state);
                        call.say(&ToBorrower::Answer(Answer::Refused));
                        return Reason::Silent;
                    }
                }
                Err(Lost::Broken) => return Reason::Broken,
                Err(_) => return Reason::Quit,
            }
        }
    }

    /// Tells a caller what is lent here. From then on it is told again when that is something else.
    fn greet(&self, call: &Call) {
        // Held for both, so that nothing changes in between.
        let now = self.now();
        call.state().greeted = true;
        call.offers(&now.offers);
    }

    fn read<'a>(&self, ear: &'a Ear) -> Result<ToLender<'a>, Reason> {
        ToLender::read(&ear.message, &self.limits).map_err(Reason::from)
    }

    /// What a caller that asks for a view gets: the view, if the person agreed to it before, else the person's
    /// attention. An error is the answer there is without either.
    fn ask(self: &Arc<Self>, call: &Arc<Call>, view: String, about: Topic) -> Result<(), Answer> {
        // What the person took back where the application runs a second time is not allowed here either.
        self.friends.refresh();
        let peer = call.state().peer.clone();
        // The hall is never asked for while a call is held: others hold the hall and ask for a call. It is held until
        // the call has what it gets: what the person takes back meanwhile is taken from this one too.
        let mut now = self.now();
        let friend = self.friends.by_key(&call.key).ok_or(Answer::Refused)?;
        let commands = now
            .offers
            .iter()
            .find(|offer| offer.name() == view && offer.takes(&about))
            .ok_or(Answer::Unknown)?
            .has_commands();
        // A program the system does not tell could be any.
        let moved = peer.program.is_none() || friend.program != peer.program;
        let before = if moved {
            Rights::default()
        } else {
            self.friends.may(&call.key, &view)
        };
        let running = now
            .while_running
            .iter()
            .find(|one| one.key == call.key && one.peer == peer && one.view == view);
        let running = running.map_or(Rights::default(), |one| one.rights);
        let refused = now
            .refusals
            .iter()
            .any(|no| no.key == call.key && no.view == view && Instant::now() < no.until);
        // So is whoever has that many questions open, or asked them just now and took them back.
        let stands = |one: &&Arc<Call>| {
            one.id != call.id && one.key == call.key && one.state().stage == Stage::Asked
        };
        let open = now.calls.iter().filter(stands).count();
        now.asked
            .retain(|(_, at)| at.elapsed() < self.patience.after_no);
        let lately = now.asked.iter().filter(|(key, _)| *key == call.key).count();
        let refused = refused || open.max(lately) >= self.patience.questions;
        // Kept for good is only that it may be seen, whatever the file says.
        let before = if commands {
            Rights {
                act: false,
                paste: false,
                ..before
            }
        } else {
            before
        };
        let may = Rights {
            see: before.see || running.see,
            act: before.act || running.act,
            paste: before.paste || running.paste,
        };
        let asks = !may.see || (commands && !may.act);
        if !may.see && refused {
            return Err(Answer::Refused);
        }
        if asks && !refused {
            now.asked.push((call.key, Instant::now()));
        }
        let covered = now.covers(&view, call.id);
        let loan = Loan {
            id: call.id,
            friend: friend.clone(),
            view: view.clone(),
            about: about.clone(),
            rights: may,
            covered,
        };
        let mut state = call.state();
        state.loan = Some(loan.clone());
        state.commands = commands;
        state.rights = may;
        state.covered = covered;
        state.stage = if may.see { Stage::Lent } else { Stage::Asked };
        state.until = Some(Instant::now() + self.patience.question);
        drop(state);
        drop(now);
        if may.see {
            call.grant(may, covered);
            self.tell_of(call, News::Lends(loan));
        } else {
            call.say(&ToBorrower::Answer(Answer::Asking));
        }
        if asks && !refused {
            let question = Question {
                loan: call.id,
                friend,
                moved: moved.then_some(peer.program),
                view,
                about,
                runs_commands: commands,
                may,
            };
            // The person is over there. The window that asks them is to be seen from there.
            let (hall, asked) = (self.clone(), call.clone());
            let then = move |leave: Option<Handover>| {
                let redraw = hall.now().redraw.clone();
                if let Some((redraw, leave)) = redraw.zip(leave) {
                    redraw.handed(leave);
                }
                hall.tell_of(&asked, News::Asks(question));
            };
            call.front(Whom::Lender, self.patience.front, Box::new(then));
        }
        Ok(())
    }

    /// The person there wants a view that is lent to be about something else.
    fn turned(&self, call: &Call, topic: Topic) {
        let mut now = self.now();
        // Nobody follows what is over before it was heard.
        now.news
            .retain(|news| !matches!(news, News::Turned(loan, _) if *loan == call.id));
        drop(now);
        self.tell_of(call, News::Turned(call.id, topic));
    }

    /// Whether a view that is offered here by the name this one has can be about that.
    fn takes(&self, call: &Call, topic: &Topic) -> bool {
        let now = self.now();
        let state = call.state();
        let view = state.loan.as_ref().map(|loan| loan.view.as_str());
        let mut offers = now.offers.iter();
        offers.any(|offer| Some(offer.name()) == view && offer.takes(topic))
    }

    /// One message of a caller that asked for a view.
    fn take(&self, call: &Call, message: ToLender<'_>) -> Result<(), Reason> {
        // What the hall has to hear of is told without holding the call.
        match message {
            ToLender::Front(leave) => {
                let front = call.state().fronts.pop_front().ok_or(Reason::Broken)?;
                if let Some(then) = front.then {
                    then(Handover::from_text(leave));
                }
                return Ok(());
            }
            ToLender::Turn(about) => {
                let topic = Topic::from(about);
                // What this view cannot be about it goes on not being about: the other side hears when it is.
                if self.takes(call, &topic) {
                    let mut state = call.state();
                    if state.stage == Stage::Lent {
                        drop(state);
                        self.turned(call, topic);
                    } else {
                        // The person is asked about what was said first.
                        state.turned = Some(topic);
                    }
                }
                return Ok(());
            }
            _ => {}
        }
        let mut state = call.state();
        let lent = state.stage == Stage::Lent;
        match message {
            ToLender::End(why) => return Err(why),
            ToLender::Around(around) => {
                if state.around != around {
                    state.around = around;
                    state.unheard = true;
                    Call::wake(&state);
                }
            }
            // Before the answer it can say how it would look, so that the first picture follows the answer at once.
            ToLender::Look { size, scale, seen } => {
                // It was cut to what is allowed here. No larger picture than it takes itself is sent to it either.
                let size = wire::cut(size, scale, call.limits());
                let look = seen.then_some(OutletView::new(size, scale));
                if state.look != look {
                    state.look = look;
                    state.unheard = true;
                    Call::wake(&state);
                }
            }
            ToLender::Want { have } => {
                state.want = Some(have);
                // What is said after this may wait: a view that changes all the time is composed all the same.
                state.behind = state.unheard;
            }
            // To do something with a view that is not lent is no mistake, it is an attempt.
            ToLender::Did { .. } if !lent => return Err(Reason::Broken),
            ToLender::Did { number, act } => {
                if number != state.heard.wrapping_add(1) {
                    return Err(Reason::Broken);
                }
                state.heard = number;
                // A right that was taken back while this was under way is not used any more.
                let may = state.rights.act && (state.rights.paste || !gives(&act.did));
                if may && !state.covered {
                    state.due.get_or_insert(Instant::now() + SETTLED);
                    state.push(number, act)?;
                    Call::wake(&state);
                }
            }
            ToLender::Pasted(text) => {
                let asked = state.pastes.pop_front().ok_or(Reason::Broken)?;
                if state.rights.paste && !state.covered && !text.is_empty() {
                    let did = Did::Pasted {
                        text: text.to_owned(),
                        asked: Some(asked),
                    };
                    let number = state.heard;
                    state.push(number, Act { frame: 0, did })?;
                    Call::wake(&state);
                }
            }
            ToLender::Hello { .. }
            | ToLender::Ask { .. }
            | ToLender::Turn(_)
            | ToLender::Front(_) => return Err(Reason::Broken),
        }
        Ok(())
    }

    /// The call is over: nothing of it is left but what the application is told.
    fn over(&self, call: &Call, why: Reason) {
        call.end(why);
        let Stage::Over(why) = call.state().stage else {
            return;
        };
        let mut now = self.now();
        now.calls.retain(|one| one.id != call.id);
        // What the application was not told yet, it need not be.
        now.news.retain(|news| match news {
            News::Asks(question) => question.loan != call.id,
            News::Lends(loan) => loan.id != call.id,
            News::Turned(loan, _) => *loan != call.id,
            _ => true,
        });
        let mut state = call.state();
        let fronts = std::mem::take(&mut state.fronts);
        let (asks, lends) = (state.asks, state.lends);
        let covered = state.loan.as_ref().filter(|_| state.covered);
        if let Some(loan) = covered.filter(|loan| !now.covered.contains(&loan.view)) {
            now.covered.push(loan.view.clone());
        }
        drop(state);
        if lends {
            self.tell(now, News::Ended(call.id, why));
        } else if asks {
            self.tell(now, News::Withdrawn(call.id));
        } else {
            drop(now);
        }
        // Whoever waits for its word is told that there is none. A question of it is not told any more.
        let waits = fronts.into_iter().filter_map(|front| front.then);
        waits.for_each(|then| then(None));
    }
}

impl State {
    fn push(&mut self, number: u32, act: Act) -> Result<(), Reason> {
        match &act.did {
            Did::Button {
                pointer,
                pressed: true,
                ..
            } => {
                if !self.down.contains(pointer) {
                    if self.down.len() >= CONTACTS {
                        return Err(Reason::TooMuch);
                    }
                    self.down.push(*pointer);
                }
            }
            Did::Button {
                pointer: pointer @ Pointer::Touch(_),
                pressed: false,
                ..
            }
            | Did::Left { pointer } => self.down.retain(|one| one != pointer),
            Did::Moved { pointer, .. } if self.acts.len() >= MOVES => {
                if let Some((last, before)) = self.acts.back_mut()
                    && matches!(&before.did, Did::Moved { pointer: one, .. } if one == pointer)
                {
                    (*last, *before) = (number, act);
                    return Ok(());
                }
            }
            Did::FilesHeld(at) => self.holds_files = at.is_some(),
            Did::FilesDropped { .. } => self.holds_files = false,
            _ => {}
        }
        if self.acts.len() >= ACTS {
            return Err(Reason::TooMuch);
        }
        self.acts.push_back((number, act));
        Ok(())
    }
}

/// Whether it gives the application something, which takes the right to paste.
fn gives(did: &Did) -> bool {
    matches!(
        did,
        Did::Pasted { .. } | Did::FilesHeld(_) | Did::FilesDropped { .. }
    )
}

/// Waits for a message.
fn hear(line: &Line, ear: &mut Ear, late: Instant) -> Result<(), Reason> {
    loop {
        match line.listen(ear, Some(late)) {
            Ok(Heard::Message) => return Ok(()),
            Ok(Heard::Poke | Heard::Left) => {}
            Ok(Heard::Late) => return Err(Reason::Silent),
            Err(Lost::Broken) => return Err(Reason::Broken),
            Err(_) => return Err(Reason::Quit),
        }
    }
}

/// Stands at the door until it is shut.
fn stand(door: &Door, hall: &Arc<Hall>) {
    hall.faces.get_or_init(|| {
        let mut faces = Faces::new();
        for face in &hall.typefaces {
            faces.add(face);
        }
        faces
    });
    while let Some(stream) = door.wait() {
        hall.admit(stream);
    }
}

impl Lender {
    /// Lends nothing yet, to nobody but `friends`.
    pub fn new(friends: Friends) -> Self {
        Self {
            hall: Arc::new(Hall {
                friends,
                typefaces: Vec::new(),
                limits: Limits::default(),
                patience: Patience::default(),
                place: None,
                faces: OnceLock::new(),
                now: Mutex::default(),
            }),
            door: None,
        }
    }

    fn set(mut self, change: impl FnOnce(&mut Hall)) -> Self {
        // Nobody else has it before the door is opened.
        if let Some(hall) = Arc::get_mut(&mut self.hall) {
            change(hall);
        }
        self
    }

    /// Lends this too.
    pub fn offer(mut self, offer: Offer) -> Self {
        let mut offers = self.hall.now().offers.clone();
        offers.push(offer);
        self.offers(offers);
        self
    }

    /// Lends these from now on, and nothing else. Friends that have a view hear of it at once, and the others when they
    /// ask. What is lent already goes on, whether it is offered any more or not: [end](Self::end) what should not.
    ///
    /// Of two with one name the last counts.
    pub fn offers(&mut self, offers: Vec<Offer>) {
        let mut own: Vec<Offer> = Vec::with_capacity(offers.len());
        for offer in offers {
            own.retain(|one| one.name() != offer.name());
            own.push(offer);
        }
        let mut now = self.hall.now();
        if now.offers == own {
            return;
        }
        now.offers = own;
        for call in now.calls.iter().filter(|call| call.state().greeted) {
            call.offers(&now.offers);
        }
    }

    /// A face its views are written in. A text in a face the borrower has too crosses as text, and is as sharp and as
    /// quick there as at home; letters in colours of their own always cross as pixels. Say so before
    /// [`open`](Self::open).
    pub fn face(self, face: Typeface) -> Self {
        self.set(|hall| hall.typefaces.push(face))
    }

    /// Other bounds than the usual ones. Say so before [`open`](Self::open). A borrower hears of them too.
    pub fn limits(self, limits: Limits) -> Self {
        self.set(|hall| hall.limits = limits.countable())
    }

    /// Other times than the usual ones. Say so before [`open`](Self::open).
    pub fn patience(self, patience: Patience) -> Self {
        self.set(|hall| hall.patience = patience)
    }

    /// Meets the others in this directory, and not in the one the session has for this person. It must be that
    /// person's, and closed to everybody else. For a test, or for applications that share another place.
    pub fn at(self, directory: impl Into<PathBuf>) -> Self {
        let directory = directory.into();
        self.set(|hall| hall.place = Some(directory))
    }

    /// Turns lending on: from now on applications of this person can call. `redraw` is what the host was mounted with;
    /// it is woken for every [`News`].
    pub fn open(&mut self, redraw: Redraw) -> Result<(), Shut> {
        if self.is_open() {
            return Ok(());
        }
        // One that is not found any more makes room for one that is.
        self.leave_door();
        let side: Weak<Hall> = Arc::downgrade(&self.hall);
        self.hall.friends.tell(side);
        let place = match &self.hall.place {
            Some(directory) => Place::within(directory)?,
            None => Place::find()?,
        };
        let own = self.hall.friends.own();
        let door = place.open(&own.id)?;
        let (sign, bell) = (door.sign()?, door.bell());
        let mut now = self.hall.now();
        now.redraw = Some(redraw);
        now.open = true;
        if let Some(pairing) = &mut now.pairing {
            let left = pairing.until.saturating_duration_since(Instant::now());
            pairing.notice = None;
            pairing.notice = place.put_up(&own, left);
        }
        drop(now);
        let hall = self.hall.clone();
        let stands = thread::Builder::new()
            .name("xen-lend door".into())
            .spawn(move || stand(&door, &hall));
        match stands {
            Ok(thread) => {
                self.door = Some(Stands {
                    place,
                    sign,
                    bell,
                    thread,
                });
                Ok(())
            }
            Err(error) => {
                self.hall.now().open = false;
                Err(Shut::System(error.to_string()))
            }
        }
    }

    /// Whether lending is on, and others find this application where they look for it. Any program of the person can
    /// take a door away. It is not then, and [`open`](Self::open) makes another; what is lent goes on meanwhile.
    pub fn is_open(&self) -> bool {
        self.door.as_ref().is_some_and(|door| door.sign.is_there())
    }

    /// Goes from the door. It is gone when this returns, and another can be opened.
    fn leave_door(&mut self) -> bool {
        let Some(Stands { bell, thread, .. }) = self.door.take() else {
            return false;
        };
        bell.shut();
        let _ = thread.join();
        true
    }

    /// Turns lending off: every view that is lent ends, and nobody can call.
    pub fn close(&mut self) {
        let mut now = self.hall.now();
        now.open = false;
        now.while_running.clear();
        for one in now.strangers.drain(..) {
            one.end.hang_up();
        }
        let calls = now.calls.clone();
        drop(now);
        self.stop_pairing();
        for call in calls {
            call.end(Reason::Quit);
        }
        self.leave_door();
    }

    /// Lets an application that is not known introduce itself, for the next while or until one did. The person opens
    /// this, in both applications: nobody can ask for it. Others of this person find it with
    /// [`Borrower::waiting`](crate::Borrower::waiting) meanwhile. Whoever came to a pairing that was open before is sent
    /// away, and nothing the person says now is about it.
    pub fn pair(&mut self, within: Duration) {
        let own = self.hall.friends.own();
        // All of it at once: of the pairing before nothing is heard once this one is open.
        let mut now = self.hall.now();
        let before = now.stop_pairing();
        // The notice of the one before is gone by now, and has the same place.
        let door = self.door.as_ref();
        let notice = door.and_then(|door| door.place.put_up(&own, within));
        now.news.retain(|news| *news != News::Unpaired);
        now.last += 1;
        now.opened = now.last;
        now.pairing = Some(Pairing {
            number: now.last,
            until: Instant::now() + within,
            busy: false,
            line: None,
            digits: None,
            agreed: None,
            notice,
        });
        drop(now);
        if let Some(line) = before {
            line.poke();
        }
    }

    /// Whether somebody could introduce itself now.
    pub fn is_pairing(&self) -> bool {
        let now = self.hall.now();
        now.pairing
            .as_ref()
            .is_some_and(|pairing| pairing.busy || Instant::now() < pairing.until)
    }

    /// Lets nobody introduce itself any more. Somebody the person said yes to is not paired either, if the yes in the
    /// other application did not come before this.
    pub fn stop_pairing(&mut self) {
        let before = self.hall.now().stop_pairing();
        if let Some(line) = before {
            line.poke();
        }
    }

    /// What the person said about the [stranger](News::Meets) with these digits: whether the other application shows
    /// the same, and is the one that was meant. The two are paired once the person said so in the other as well. A
    /// word about digits that nobody has who is there now is about nobody.
    pub fn agree(&mut self, digits: Digits, yes: bool) {
        let mut now = self.hall.now();
        if let Some(pairing) = &mut now.pairing
            && pairing.digits == Some(digits)
            && let Some(line) = &pairing.line
        {
            pairing.agreed.get_or_insert(yes);
            line.poke();
        }
    }

    /// The next thing that happened. Ask until there is nothing more, best in [`Render::woken`](xen::Render::woken).
    pub fn news(&mut self) -> Option<News> {
        let mut now = self.hall.now();
        let news = now.news.pop_front()?;
        let (loan, lends) = match &news {
            News::Asks(question) => (question.loan, false),
            // The application can show it from here on.
            News::Lends(loan) => (loan.id, true),
            _ => return Some(news),
        };
        if let Some(call) = now.calls.iter().find(|call| call.id == loan) {
            let mut state = call.state();
            state.asks |= !lends;
            state.lends |= lends;
        }
        Some(news)
    }

    /// Lends what was asked for, as far as `rights` go and for as long as it `lasts`; or gives the one who has it
    /// other rights. [`News::Lends`] follows once it is lent.
    ///
    /// No right at all is a no to a question. What is lent already ends with it, and with it all that friend may do
    /// with the view if it `lasts` longer than this once, as [`take_back`](Self::take_back) does.
    ///
    /// An error says that it could not be kept [until it is taken back](Lasts::UntilTakenBack). The view is lent all
    /// the same, for as long as both run.
    pub fn lend(&mut self, loan: LoanId, rights: Rights, lasts: Lasts) -> Result<(), Shut> {
        let rights = rights.whole();
        // It may have gone while the person thought about it.
        let Some(call) = self.hall.call(loan) else {
            return Ok(());
        };
        let key = call.key;
        let state = call.state();
        let (stage, peer) = (state.stage, state.peer.clone());
        let Some(view) = state.loan.as_ref().map(|loan| loan.view.clone()) else {
            return Ok(());
        };
        drop(state);
        if !rights.see {
            if stage != Stage::Lent {
                self.refuse(loan);
            } else if lasts == Lasts::Once {
                call.end(Reason::Withdrawn);
            } else {
                return self.take_back(&key, &view);
            }
            return Ok(());
        }
        let mut now = self.hall.now();
        let covered = now.covers(&view, loan);
        let mut state = call.state();
        let before = (state.stage, state.rights);
        if !matches!(before.0, Stage::Asked | Stage::Lent) {
            return Ok(());
        }
        state.stage = Stage::Lent;
        state.rights = rights;
        let turned = state.turned.take();
        state.covered |= covered && before.0 == Stage::Asked;
        if before.1.act && !rights.act {
            state.let_go();
        } else if before.1.paste && !rights.paste {
            state.give_nothing();
        }
        let covered = state.covered;
        let lent = state.loan.as_mut().map(|loan| {
            (loan.rights, loan.covered) = (rights, covered);
            loan.clone()
        });
        Call::wake(&state);
        drop(state);
        now.refusals
            .retain(|no| !(no.key == key && no.view == view));
        if lasts != Lasts::Once && peer.process.is_some() {
            now.while_running
                .retain(|one| !(one.key == key && one.peer == peer && one.view == view));
            now.while_running.push(Allowed {
                key,
                peer: peer.clone(),
                view: view.clone(),
                rights,
            });
        }
        drop(now);
        if before.0 == Stage::Asked {
            call.grant(rights, covered);
            if let Some(lent) = lent {
                self.hall.tell_of(&call, News::Lends(lent));
            }
            if let Some(topic) = turned {
                self.hall.turned(&call, topic);
            }
            call.say_about();
        } else {
            let changed = ToBorrower::Rights {
                may_use: rights.act,
                may_paste: rights.paste,
            };
            call.say(&changed);
        }
        if lasts == Lasts::UntilTakenBack {
            let commands = call.state().commands;
            let kept = if commands { Rights::SEE } else { rights };
            self.hall.friends.allow(&key, &view, kept, peer.program)?;
        }
        Ok(())
    }

    /// Says no. The same is not asked again for a while, which grows with every no: a friend that keeps asking is not
    /// heard. A no to one question is one to every other that friend asked about the same view.
    pub fn refuse(&mut self, loan: LoanId) {
        let Some(call) = self.hall.call(loan) else {
            return;
        };
        let state = call.state();
        let Some(asked) = &state.loan else { return };
        let view = asked.view.clone();
        let only_more = state.stage == Stage::Lent;
        drop(state);
        let mut now = self.hall.now();
        let mut same = vec![call.clone()];
        let others = now.others(&view, loan);
        same.extend(others.filter(|one| one.key == call.key).cloned());
        let patience = &self.hall.patience;
        let at = now
            .refusals
            .iter()
            .position(|no| no.key == call.key && no.view == view);
        let mut no = at.map_or_else(
            || Refusal {
                key: call.key,
                view,
                times: 0,
                until: Instant::now(),
            },
            |at| now.refusals.swap_remove(at),
        );
        let quiet = patience.after_no * 4u32.saturating_pow(no.times.min(15));
        no.times += 1;
        no.until = Instant::now() + quiet.min(patience.after_no_at_most);
        now.refusals.push(no);
        drop(now);
        // One that sees the view and may not use it goes on seeing it.
        if only_more {
            return;
        }
        for call in same {
            let mut state = call.state();
            if state.stage != Stage::Asked {
                continue;
            }
            state.rights = Rights::default();
            drop(state);
            call.say(&ToBorrower::Answer(Answer::Refused));
            call.end(Reason::Withdrawn);
        }
    }

    /// Covers a view, or shows it again: while it is covered neither its pictures nor what is typed there cross. For a
    /// password that is typed at home, and for anything else nobody there should see. Something painted over it, or a
    /// blur, hides it from the person there and not from the application.
    ///
    /// Nothing of the view crosses once this returns, whichever thread calls it. So it is with [`end`](Self::end) and
    /// with [`take_back`](Self::take_back). A picture that is being written then is waited for, and none that is still
    /// composed. So hold no lock then that the [font provider](xen::Scene::font_provider) of the application asks for.
    ///
    /// It is about this loan. Where several show the same, cover each of [them](Self::loans). One that begins while
    /// another of that name is covered, or after one that was, begins [covered](Loan::covered): an application that
    /// covers looks at that when it hears of a loan.
    pub fn cover(&mut self, loan: LoanId, covered: bool) {
        let Some(call) = self.hall.call(loan) else {
            return;
        };
        let mut now = self.hall.now();
        let mut state = call.state();
        if let Some(loan) = state.loan.as_ref().filter(|_| !covered) {
            now.covered.retain(|name| *name != loan.view);
        }
        drop(now);
        if std::mem::replace(&mut state.covered, covered) == covered {
            return;
        }
        if let Some(loan) = &mut state.loan {
            loan.covered = covered;
        }
        if covered {
            state.missed = true;
            state.acts.clear();
            state.down.clear();
            // The host ends what is held over a window that nobody sees.
            state.holds_files = false;
        }
        let lent = state.stage == Stage::Lent;
        Call::wake(&state);
        drop(state);
        if covered {
            call.shut();
        }
        // One that only asked hears of it with the answer.
        if lent {
            call.say(&ToBorrower::Covered(covered));
            call.say_about();
        }
    }

    /// Says what a view is about from now on: after it [turned](News::Turned) to what it was asked to be about, or
    /// because the person went elsewhere in it. The other application shows what fits around it, a title, a marked
    /// folder, and can ask for the same again later.
    pub fn about(&mut self, loan: LoanId, topic: Topic) {
        let Some(call) = self.hall.call(loan) else {
            return;
        };
        let mut state = call.state();
        let Some(loan) = &mut state.loan else { return };
        if loan.about == topic {
            return;
        }
        loan.about = topic;
        state.news = true;
        drop(state);
        call.say_about();
    }

    /// Says that the person chose this in a view, for one that is there to choose something: files, a folder, a colour
    /// as text. Say so while the press or the key is answered: the other application takes nothing that comes by itself.
    /// Returns whether it was told.
    pub fn chose(&mut self, loan: LoanId, topic: &Topic) -> bool {
        let call = self.hall.call(loan);
        call.is_some_and(|call| {
            let crosses = call.open();
            crosses.is_some() && call.say(&ToBorrower::Chose(topic.about()))
        })
    }

    /// Ends one loan: the view is gone, or the person closed it here.
    pub fn end(&mut self, loan: LoanId) {
        if let Some(call) = self.hall.call(loan) {
            call.end(Reason::Gone);
        }
    }

    /// Takes back all a friend may do with a view, and ends what it has of it.
    ///
    /// It holds from here on whatever this returns. An error says that it could not be kept: what is not kept by then
    /// is allowed again once this application was started anew. Where the application runs twice, what the other one
    /// lends right now goes on there, and nothing more is lent there on this right.
    pub fn take_back(&mut self, friend: &Key, view: &str) -> Result<(), Shut> {
        let program = self.hall.friends.by_key(friend).and_then(|one| one.program);
        let kept = self
            .hall
            .friends
            .allow(friend, view, Rights::default(), program);
        let mut now = self.hall.now();
        now.while_running
            .retain(|one| !(one.key == *friend && one.view == view));
        let calls = now.calls.clone();
        drop(now);
        for call in calls {
            let named = |loan: &Loan| loan.view == view;
            let same = call.key == *friend && call.state().loan.as_ref().is_some_and(named);
            if same {
                call.end(Reason::Withdrawn);
            }
        }
        kept
    }

    /// What is lent now, as far as the application was told.
    pub fn loans(&self) -> Vec<Loan> {
        let now = self.hall.now();
        let mut loans = Vec::new();
        for call in &now.calls {
            let state = call.state();
            if state.stage == Stage::Lent && state.lends {
                loans.extend(state.loan.clone());
            }
        }
        loans
    }

    /// Names a window for each view that is lent, as `name` calls it: call it in
    /// [`Render::windows`](xen::Render::windows). The window is the application's like any other, and what it shows
    /// crosses.
    ///
    /// A loan ends with its window, with [`Reason::Gone`]. So call it every time, also while the application is locked,
    /// and give a loan the same name each time: one that is left out once or is called something else is over, and the
    /// other application has to ask again. To show nothing for a while is what [`cover`](Self::cover) is for.
    pub fn windows<A: Copy + Eq + 'static>(
        &self,
        windows: &mut Windows<A>,
        name: impl Fn(LoanId) -> A,
    ) {
        let now = self.hall.now();
        for call in &now.calls {
            let state = call.state();
            if state.stage != Stage::Lent || !state.lends {
                continue;
            }
            drop(state);
            windows.through(name(call.id), |waker| {
                Box::new(LoanOutlet::new(self.hall.clone(), call.clone(), waker))
            });
        }
    }

    /// Who may call.
    pub fn friends(&self) -> &Friends {
        &self.hall.friends
    }
}

impl Drop for Lender {
    fn drop(&mut self) {
        self.close();
    }
}

impl fmt::Debug for Lender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (open, loans) = (self.is_open(), self.loans());
        f.debug_struct("Lender")
            .field("open", &open)
            .field("offers", &self.hall.now().offers)
            .field("loans", &loans)
            .finish()
    }
}

/// The name of a friend as a sentence may have it.
impl fmt::Display for Friend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name: &Name = &self.name;
        fmt::Display::fmt(name, f)
    }
}
