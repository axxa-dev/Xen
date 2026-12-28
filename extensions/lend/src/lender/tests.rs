//! A lender against callers that say what they like, when they like: what the package's own borrower never does.
use super::*;
use crate::{
    Id, InMemory, Introduction,
    channel::tests::{Private, lines},
    digest::Digest,
    secret::Secret,
    wire::Answer,
};
use xen::{
    Changed, Editor, Element, Event, FileHover, FontProvider, Headless, InputKind, Keystroke,
    NamedKey, OwnedKey, Picture, Rect, Render, Scene, Typeface, WindowCommand,
};

const SOON: Duration = Duration::from_secs(5);

fn introduction(id: &str) -> Introduction {
    Introduction {
        id: Id::new(id).unwrap(),
        name: Name::new("Somebody").unwrap(),
    }
}

fn home() -> Id {
    Id::new("org.example.home").unwrap()
}

fn patience() -> Patience {
    Patience {
        greeting: SOON,
        after_no: Duration::from_millis(1),
        ..Patience::default()
    }
}

/// The application that lends: a window full of bars, each of another colour with every frame.
struct Desk {
    lender: Lender,
    news: Vec<News>,
    at: Option<LoanId>,
    composed: u32,
    bars: u32,
    /// It covers what it paints, because of what it paints.
    covers: bool,
    title: Option<String>,
    /// What happens while it paints its own window: the host was told how every view is seen, and composed none yet.
    meanwhile: Option<Box<dyn FnOnce()>>,
    /// How long it takes to paint a lent window, and the scale of the last one it did.
    takes: Duration,
    scale: f32,
    /// It covers its view with the first key it is given there, and how many it was given.
    hides: bool,
    keys: usize,
    /// Is asked for a face for a letter nobody has, by whoever lays the lent window out.
    asked: Option<FontProvider>,
    /// Pictures over each other, each as large as it is.
    pictures: Vec<Picture>,
    /// What its lent window was given, whether files are held over it, and what it asks for next.
    given: Vec<String>,
    held: bool,
    command: Option<WindowCommand>,
    /// The field that is written in.
    field: Option<Editor>,
}

impl Render for Desk {
    type Action = LoanId;
    fn mounted(&mut self, redraw: Redraw) {
        self.lender.open(redraw).unwrap();
    }
    fn woken(&mut self) -> Changed<LoanId> {
        while let Some(news) = self.lender.news() {
            self.news.push(news);
        }
        Changed::All
    }
    fn windows(&self, windows: &mut Windows<LoanId>) {
        self.lender.windows(windows, |loan| loan);
    }
    fn in_window(&mut self, window: Option<LoanId>) {
        self.at = window;
    }
    fn take_window_title(&mut self) -> Option<String> {
        self.at.and_then(|_| self.title.take())
    }
    fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.at.and_then(|_| self.command.take())
    }
    fn pasted(&mut self, text: &str) -> bool {
        self.given.push(text.to_owned());
        false
    }
    fn files_hovered(&mut self, hover: Option<FileHover>) -> bool {
        self.held = hover.is_some();
        self.held
    }
    fn files_dropped(&mut self, paths: &[PathBuf], _: (f32, f32)) -> bool {
        self.given
            .extend(paths.iter().map(|path| path.display().to_string()));
        false
    }
    fn event(&mut self, _: LoanId, _: Event) -> bool {
        true
    }
    fn editor(&mut self) -> Option<(LoanId, &mut Editor)> {
        Some((self.at?, self.field.as_mut()?))
    }
    fn key(&mut self, _: &Keystroke<'_>) -> bool {
        self.keys += 1;
        if let Some(loan) = self.at.filter(|_| self.hides) {
            self.lender.cover(loan, true);
        }
        false
    }
    fn render(&mut self, scene: &mut Scene<LoanId>, _: Rect) -> Option<Duration> {
        let Some(loan) = self.at else {
            if let Some(does) = self.meanwhile.take() {
                does();
            }
            return None;
        };
        self.composed += 1;
        self.scale = scene.system_scale;
        thread::sleep(self.takes);
        if let Some(asked) = &self.asked {
            asked.install(scene);
            scene.label(0., 0., 12., false, 0, "\u{10fffd}");
        }
        if let Some(field) = &mut self.field {
            field.set_caret(Rect::new(10., 10., 1., 12.));
        }
        for picture in &self.pictures {
            let (width, height) = picture.size();
            picture.paint(scene, Rect::new(0., 0., width as f32, height as f32));
        }
        for at in 0..self.bars {
            let bar = Rect::new((at % 200) as f32, (at / 200) as f32, 1., 1.);
            scene.quad(bar, 0., 0x0010_0000 * (self.composed % 8) + at);
        }
        if self.covers {
            self.lender.cover(loan, true);
            self.title = Some("The password is".into());
        }
        None
    }
}

struct Lending {
    host: Headless<Desk>,
    place: Private,
    friends: Friends,
    /// The key of the one who is paired, and the secret half of it.
    secret: Secret,
    key: Key,
    /// What both allow.
    limits: Limits,
}

/// Lends the views `board` and `shell`, to one friend.
fn lending() -> Lending {
    lending_within(Limits::default())
}

fn lending_within(limits: Limits) -> Lending {
    let place = Private::new();
    let friends = Friends::open(introduction("org.example.home"), InMemory::default()).unwrap();
    let (secret, key) = Secret::new().unwrap();
    let Introduction { id, name } = introduction("org.example.guest");
    let friend = Friend {
        key,
        id,
        name,
        program: std::env::current_exe().ok(),
        rights: Vec::new(),
        offers: Vec::new(),
    };
    friends.meet(friend).unwrap();
    let lender = Lender::new(friends.clone())
        .offer(Offer::new("board"))
        .offer(Offer::new("shell").runs_commands())
        .patience(patience())
        .limits(limits.clone())
        .at(place.path());
    let desk = Desk {
        lender,
        news: Vec::new(),
        at: None,
        composed: 0,
        bars: 4,
        covers: false,
        title: None,
        meanwhile: None,
        takes: Duration::ZERO,
        scale: 0.,
        hides: false,
        keys: 0,
        asked: None,
        pictures: Vec::new(),
        given: Vec::new(),
        held: false,
        command: None,
        field: None,
    };
    let mut lending = Lending {
        host: Headless::new(desk, 200, 100),
        place,
        friends,
        secret,
        key,
        limits,
    };
    lending.host.frame();
    lending
}

/// Somebody who knows how to talk, and nothing of what is proper.
struct Raw {
    line: Line,
    ear: Ear,
}

impl Raw {
    fn say(&self, message: &ToLender<'_>) {
        let mut said = Vec::new();
        let limits = Limits {
            area: f64::MAX,
            ..Limits::default()
        };
        message.write(&limits, &mut said).unwrap();
        let _ = self.line.say(&said);
    }

    fn look(&self, width: f32, height: f32) {
        self.look_at((width, height), 1.);
    }

    fn look_at(&self, size: (f32, f32), scale: f32) {
        self.say(&ToLender::Look {
            size,
            scale,
            seen: true,
        });
    }

    fn did(&self, number: u32, did: Did) {
        let act = Act { frame: 0, did };
        self.say(&ToLender::Did { number, act });
    }

    /// What it hears next, in a word. `None` is nothing for a while, and `gone` the end.
    fn hears_within(&mut self, within: Duration) -> Option<String> {
        let late = Instant::now() + within;
        loop {
            match self.line.listen(&mut self.ear, Some(late)) {
                Ok(Heard::Message) => break,
                Ok(Heard::Late) => return None,
                Ok(_) => {}
                Err(_) => return Some("gone".into()),
            }
        }
        let message = ToBorrower::read(&self.ear.message, &Limits::default()).unwrap();
        Some(match message {
            ToBorrower::Picture(_) => "picture".into(),
            ToBorrower::Hello { .. } => "hello".into(),
            ToBorrower::Answer(Answer::Granted { may_use, .. }) => format!("granted {may_use}"),
            ToBorrower::Same { .. } => "same".into(),
            ToBorrower::Image { .. } => "image".into(),
            ToBorrower::Offers(offers) => {
                let names = offers.iter().map(Offer::name);
                format!("offers {}", names.collect::<Vec<_>>().join(" "))
            }
            other => format!("{other:?}"),
        })
    }

    fn hears(&mut self) -> String {
        self.hears_within(SOON).expect("it hears something")
    }
}

impl Lending {
    /// Knocks with the friend's key.
    fn knock(&self) -> Raw {
        let stream = Place::within(self.place.path()).unwrap().knock(&home());
        let late = Instant::now() + SOON;
        let friend = self.friends.own();
        let own = channel::call(
            stream.unwrap(),
            late,
            &self.secret,
            &friend.id,
            Some(&self.home_key()),
        );
        Raw {
            line: own.unwrap().line,
            ear: Ear::new(1 << 26),
        }
    }

    fn home_key(&self) -> Key {
        self.friends.key()
    }

    fn ask(&self, view: &str) -> Raw {
        self.ask_in(view, wire::VERSION)
    }

    /// A caller that was built when `newest` was the newest version.
    fn ask_in(&self, view: &str, newest: u16) -> Raw {
        let raw = self.knock();
        raw.say(&ToLender::Hello {
            from: wire::OLDEST,
            to: newest,
            faces: Vec::<Digest>::new(),
            limits: self.limits.clone(),
        });
        let about = wire::About::Nothing;
        raw.say(&ToLender::Ask { view, about });
        raw
    }

    fn turn(&mut self) {
        if self.host.needs_frame() {
            self.host.frame();
        }
    }

    #[track_caller]
    fn until(&mut self, mut it_is: impl FnMut(&Desk) -> bool) {
        let late = Instant::now() + SOON;
        while !it_is(self.host.app()) {
            self.turn();
            assert!(
                Instant::now() < late,
                "it never came: {:?}",
                self.host.app().news
            );
            thread::sleep(Duration::from_micros(200));
        }
    }

    /// What it hears while the application has its turns.
    fn hears(&mut self, raw: &mut Raw) -> String {
        let late = Instant::now() + SOON;
        while Instant::now() < late {
            self.turn();
            if let Some(heard) = raw.hears_within(Duration::from_millis(1)) {
                return heard;
            }
        }
        panic!("it hears nothing: {:?}", self.host.app().news)
    }

    /// A caller about whom the person is about to be asked: it was told what everybody is told before that.
    fn asks(&self, view: &str) -> Raw {
        Self::is_asked_about(self.ask(view))
    }

    fn is_asked_about(mut raw: Raw) -> Raw {
        assert_eq!(raw.hears(), "hello");
        assert_eq!(raw.hears(), "offers board shell");
        assert_eq!(raw.hears(), "Answer(Asking)");
        assert_eq!(raw.hears(), "Front(Lender)");
        raw
    }

    /// A caller that was asked about and has the board.
    fn lent(&mut self, rights: Rights, lasts: Lasts) -> Raw {
        let raw = self.asks("board");
        self.lends_to(raw, rights, lasts)
    }

    fn lends_to(&mut self, mut raw: Raw, rights: Rights, lasts: Lasts) -> Raw {
        raw.say(&ToLender::Front(""));
        self.until(|desk| matches!(desk.news.last(), Some(News::Asks(_))));
        let Some(News::Asks(question)) = self.host.app().news.last() else {
            unreachable!()
        };
        let loan = question.loan;
        let lender = &mut self.host.app_mut().lender;
        lender.lend(loan, rights, lasts).unwrap();
        self.until(|desk| matches!(desk.news.last(), Some(News::Lends(_))));
        assert_eq!(raw.hears(), format!("granted {}", rights.act));
        raw
    }
}

#[test]
fn the_person_is_asked_once_it_is_known_whether_that_may_come_to_the_front() {
    let mut lending = lending();
    let asked = |desk: &Desk| matches!(desk.news.last(), Some(News::Asks(_)));
    let raw = lending.asks("board");
    for _ in 0..20 {
        lending.turn();
        thread::sleep(Duration::from_millis(1));
        assert!(!asked(lending.host.app()));
    }
    raw.say(&ToLender::Front("leave of a desktop"));
    lending.until(asked);
    let leave = lending.host.handed().expect("it was given");
    assert_eq!(leave.as_str(), "leave of a desktop");
}

#[test]
fn whoever_does_not_say_whether_it_may_come_to_the_front_holds_up_nobody() {
    let mut lending = lending();
    let raw = lending.asks("board");
    let since = Instant::now();
    lending.until(|desk| matches!(desk.news.last(), Some(News::Asks(_))));
    let front = lending.host.app().lender.hall.patience.front;
    assert!(since.elapsed() + Duration::from_millis(20) > front);
    // It says so after all. That is no answer to what is asked next.
    let call = lending.host.app().lender.hall.now().calls[0].clone();
    let (tells, told) = std::sync::mpsc::channel();
    let then = move |leave: Option<Handover>| tells.send(leave).unwrap();
    call.front(Whom::Started, SOON, Box::new(then));
    raw.say(&ToLender::Front("too late"));
    raw.say(&ToLender::Front("in time"));
    let leave = told.recv_timeout(SOON).unwrap();
    assert_eq!(leave.as_ref().map(Handover::as_str), Some("in time"));
}

#[test]
fn whoever_waits_for_a_word_of_somebody_who_left_is_told_that_there_is_none() {
    let mut lending = lending();
    let raw = lending.lent(Rights::ACT, Lasts::Once);
    let call = lending.host.app().lender.hall.now().calls[0].clone();
    let (tells, told) = std::sync::mpsc::channel();
    // More at a time than anybody has use for are not even asked there.
    for at in 0..2 * FRONTS {
        let tells = tells.clone();
        let then = move |leave: Option<Handover>| tells.send((at, leave)).unwrap();
        call.front(Whom::Lender, SOON, Box::new(then));
    }
    let at_once: Vec<_> = told.try_iter().collect();
    let more = (FRONTS..2 * FRONTS).map(|at| (at, None));
    assert_eq!(at_once, more.collect::<Vec<_>>());
    raw.line.hang_up();
    let rest: Vec<_> = (0..FRONTS)
        .map(|_| told.recv_timeout(SOON).unwrap())
        .collect();
    assert_eq!(rest, (0..FRONTS).map(|at| (at, None)).collect::<Vec<_>>());
}

#[test]
fn whoever_knows_the_word_is_told_that_a_field_takes_a_password() {
    for newest in wire::OLDEST..=wire::VERSION {
        let mut lending = lending();
        let raw = Lending::is_asked_about(lending.ask_in("board", newest));
        let mut raw = lending.lends_to(raw, Rights::ACT, Lasts::Once);
        let mut height = 100.;
        let mut writes = |kind| {
            lending.host.app_mut().field = Some(Editor::new(kind, ""));
            // It is composed again, for another size.
            height += 1.;
            raw.look(200., height);
            raw.say(&ToLender::Want { have: 0 });
            let mut told = Vec::new();
            loop {
                match lending.hears(&mut raw).as_str() {
                    "picture" => return told,
                    other => told.push(other.to_owned()),
                }
            }
        };
        assert_eq!(writes(InputKind::Text), ["Field(1)"]);
        // In the same place and by the same name, and yet another field: nothing goes on in it.
        let secret: &[&str] = if newest < wire::SECRETS {
            &["Field(2)"]
        } else {
            &["Secret(2)", "Field(2)"]
        };
        assert_eq!(writes(InputKind::Password), secret);
        assert_eq!(writes(InputKind::Email), ["Field(3)"]);
    }
}

#[test]
fn an_answer_to_no_question_ends_the_loan() {
    let mut lending = lending();
    let mut raw = lending.lent(Rights::ACT, Lasts::Once);
    raw.say(&ToLender::Front("leave of a desktop"));
    assert_eq!(raw.hears(), "End(Broken)");
    assert_eq!(raw.hears(), "gone");
}

#[test]
fn text_and_files_need_the_right_to_paste_whatever_a_caller_says() {
    let gifts = || {
        let paths = vec![PathBuf::from("/etc/hosts")];
        [
            Did::Pasted {
                text: "a text".into(),
                asked: None,
            },
            Did::FilesHeld(Some((10., 10.))),
            Did::FilesDropped {
                paths,
                point: (10., 10.),
            },
        ]
    };
    for (rights, expected) in [
        (Rights::ACT, &[][..]),
        (Rights::PASTE, &["a text", "/etc/hosts"]),
    ] {
        let mut lending = lending();
        let mut raw = lending.lent(rights, Lasts::Once);
        raw.look(200., 100.);
        raw.say(&ToLender::Want { have: 0 });
        assert_eq!(lending.hears(&mut raw), "picture");
        raw.did(1, Did::Focused(true));
        for (number, gift) in (2..).zip(gifts()) {
            raw.did(number, gift);
        }
        raw.did(
            5,
            Did::Key {
                key: OwnedKey::Named(NamedKey::Enter),
                text: None,
                code: None,
                repeat: false,
                pressed: true,
            },
        );
        // What comes last is there, so all before it was.
        lending.until(|desk| desk.keys == 1);
        assert_eq!(lending.host.app().given, expected);
    }
}

#[test]
fn a_right_that_is_taken_back_ends_what_it_gave_and_nobody_took_yet() {
    let pointer = Pointer::Mouse;
    let point = (10., 10.);
    for covered in [false, true] {
        let mut lending = lending();
        let mut raw = lending.lent(Rights::PASTE, Lasts::Once);
        raw.look(200., 100.);
        raw.say(&ToLender::Want { have: 0 });
        assert_eq!(lending.hears(&mut raw), "picture");
        let call = lending.host.app().lender.hall.now().calls[0].clone();
        let loan = call.id;
        lending.host.app_mut().command = Some(WindowCommand::Paste);
        call.state().waker.as_ref().unwrap().wake();
        lending.until(|desk| desk.command.is_none());
        raw.did(1, Did::Focused(true));
        raw.did(2, Did::FilesHeld(Some(point)));
        lending.until(|desk| desk.held);
        // All of this waits for the next turn of the application.
        raw.say(&ToLender::Pasted("asked for"));
        raw.did(
            3,
            Did::Pasted {
                text: "a text".into(),
                asked: None,
            },
        );
        let paths = vec![PathBuf::from("/etc/hosts")];
        raw.did(4, Did::FilesDropped { paths, point });
        raw.did(5, Did::FilesHeld(Some(point)));
        raw.did(6, Did::Moved { pointer, point });
        let late = Instant::now() + SOON;
        while call.state().heard < 6 {
            assert!(Instant::now() < late);
            thread::sleep(Duration::from_millis(1));
        }
        let lender = &mut lending.host.app_mut().lender;
        if covered {
            lender.cover(loan, true);
        } else {
            lender.lend(loan, Rights::ACT, Lasts::Once).unwrap();
        }
        lending.until(|desk| !desk.held);
        assert!(lending.host.app().given.is_empty(), "covered: {covered}");
        if !covered {
            // What it may do still, it does.
            let key = Did::Key {
                key: OwnedKey::Named(NamedKey::Enter),
                text: None,
                code: None,
                repeat: false,
                pressed: true,
            };
            raw.did(7, key);
            lending.until(|desk| desk.keys == 1);
            assert!(lending.host.app().given.is_empty());
        }
    }
}

#[test]
fn a_lender_is_written_down_without_waiting_for_itself() {
    let friends = Friends::open(introduction("org.example.home"), InMemory::default()).unwrap();
    let lender = Lender::new(friends).offer(Offer::new("board"));
    let (tells, told) = std::sync::mpsc::channel();
    thread::spawn(move || tells.send(format!("{lender:?}")));
    let written = told.recv_timeout(SOON).unwrap();
    assert!(written.contains("board"), "{written}");
}

#[test]
fn a_view_that_may_not_be_pasted_into_asks_nobody_for_a_text() {
    let mut lending = lending();
    let mut raw = lending.lent(Rights::ACT, Lasts::Once);
    raw.look(200., 100.);
    raw.say(&ToLender::Want { have: 0 });
    assert_eq!(lending.hears(&mut raw), "picture");
    raw.did(1, Did::Focused(true));
    for (command, hears) in [
        (WindowCommand::Paste, None),
        (WindowCommand::Attention, Some("Asks(Attention)")),
        // What a guest has no say in does not reach the other side either.
        (WindowCommand::Position(0, 0), None),
        (WindowCommand::Size(300, 200), Some("Asks(Size(300, 200))")),
    ] {
        lending.host.app_mut().command = Some(command);
        let redraw = lending.host.app().lender.hall.now().redraw.clone();
        redraw.unwrap().request();
        lending.until(|desk| desk.command.is_none());
        let mut heard = Vec::new();
        while let Some(word) = raw.hears_within(Duration::from_millis(150)) {
            heard.push(word);
        }
        // An answer to what was done is no word about this.
        heard.retain(|word| word != "same" && word != "picture");
        assert_eq!(heard, hears.into_iter().collect::<Vec<_>>(), "{command:?}");
    }
    assert!(lending.host.app().given.is_empty());
}

#[test]
fn nothing_crosses_from_the_moment_it_is_covered() {
    let mut lending = lending();
    let mut raw = lending.lent(Rights::ACT, Lasts::Once);
    raw.look(200., 100.);
    raw.say(&ToLender::Want { have: 0 });
    assert_eq!(lending.hears(&mut raw), "picture");
    // It covers the view in the middle of the frame that shows what nobody there is to see.
    lending.host.app_mut().covers = true;
    raw.say(&ToLender::Want { have: 1 });
    raw.look(200., 90.);
    let composed = lending.host.app().composed;
    lending.until(|desk| desk.composed > composed);
    assert_eq!(lending.hears(&mut raw), "Covered(true)");
    let loan = lending.host.app().lender.loans()[0].id;
    for _ in 0..20 {
        lending.turn();
        assert_eq!(raw.hears_within(Duration::from_millis(1)), None);
    }
    assert!(lending.host.app().lender.loans()[0].covered);
    // Shown again, it is composed again: what was left out is made up for.
    let desk = lending.host.app_mut();
    desk.covers = false;
    desk.lender.cover(loan, false);
    assert_eq!(lending.hears(&mut raw), "Covered(false)");
    assert_eq!(lending.hears(&mut raw), "Title(\"The password is\")");
    assert_eq!(lending.hears(&mut raw), "picture");
    // One that is covered and shown again before anybody looked is composed again as well.
    raw.say(&ToLender::Want { have: 2 });
    lending.host.app_mut().covers = true;
    raw.look(200., 80.);
    let composed = lending.host.app().composed;
    lending.until(|desk| desk.composed > composed);
    let desk = lending.host.app_mut();
    desk.covers = false;
    desk.lender.cover(loan, false);
    assert_eq!(lending.hears(&mut raw), "Covered(true)");
    assert_eq!(lending.hears(&mut raw), "Covered(false)");
    assert_eq!(lending.hears(&mut raw), "Title(\"The password is\")");
    assert_eq!(lending.hears(&mut raw), "picture");
}

#[test]
fn nothing_crosses_once_whoever_covers_or_ends_it_goes_on_whatever_thread_that_is() {
    type Does = fn(&mut Lender, LoanId, &Key);
    let does: [(&str, Does); 3] = [
        ("cover", |lender, loan, _| lender.cover(loan, true)),
        ("end", |lender, loan, _| lender.end(loan)),
        ("take back", |lender, _, key| {
            lender.take_back(key, "board").unwrap();
        }),
    ];
    for (name, does) in does {
        let mut lending = lending();
        let mut raw = lending.lent(Rights::SEE, Lasts::Once);
        let hall = lending.host.app().lender.hall.clone();
        let call = hall.now().calls[0].clone();
        let (key, loan) = (lending.key, call.id);
        let mut person = Lender { hall, door: None };
        // The picture was composed and is being written when somebody on another thread has enough of it.
        let (begins, begun) = std::sync::mpsc::channel();
        let written = call.clone();
        lending.host.app_mut().asked = Some(FontProvider::with_capacity(0, move |_| {
            if begins.send(()).is_ok() {
                let late = Instant::now() + SOON;
                while written.state().is_open() && Instant::now() < late {
                    thread::yield_now();
                }
                // Time to say so, and to go on.
                thread::sleep(Duration::from_millis(50));
            }
            None::<Typeface>
        }));
        let other = thread::spawn(move || {
            begun.recv().unwrap();
            drop(begun);
            does(&mut person, loan, &key);
            // It goes on, and says so where the caller hears it.
            call.say(&ToBorrower::Title("nothing more"));
            person
        });
        raw.look(200., 100.);
        raw.say(&ToLender::Want { have: 0 });
        let mut heard = Vec::new();
        while !other.is_finished() || lending.host.needs_frame() {
            lending.turn();
        }
        let person = other.join().unwrap();
        while let Some(word) = raw.hears_within(Duration::from_millis(20)) {
            let over = word == "gone";
            heard.push(word);
            if over {
                break;
            }
        }
        // The picture may have been there before, and never after.
        let ends = heard.iter().position(|word| word != "picture").unwrap();
        assert!(ends <= 1, "{name}: {heard:?}");
        assert!(
            heard[ends..].iter().all(|word| word != "picture"),
            "{name}: {heard:?}"
        );
        drop(person);
    }
}

#[test]
fn what_is_done_to_a_view_that_was_covered_keeps_nobody_awake() {
    let mut lending = lending();
    let mut raw = lending.lent(Rights::ACT, Lasts::Once);
    let hall = lending.host.app().lender.hall.clone();
    let call = hall.now().calls[0].clone();
    let rests = || {
        thread::sleep(SETTLED * 3);
        call.state().due.is_none()
    };
    let key = || Did::Key {
        key: OwnedKey::Named(NamedKey::Enter),
        text: None,
        code: None,
        repeat: false,
        pressed: true,
    };
    // It has the keyboard before there is any picture. The first one will say that this was heard.
    raw.did(1, Did::Focused(true));
    lending.until(|_| call.state().answered == 1);
    assert!(rests(), "there is no picture to speak of");
    raw.look(200., 100.);
    raw.say(&ToLender::Want { have: 0 });
    assert_eq!(lending.hears(&mut raw), "picture");
    // It asks for another. Three keys come quickly: the application is given the first, and covers the view for it.
    raw.say(&ToLender::Want { have: 1 });
    lending.host.app_mut().hides = true;
    (2..5).for_each(|number| raw.did(number, key()));
    let late = Instant::now() + SOON;
    while call.state().heard < 4 {
        assert!(Instant::now() < late);
        thread::sleep(Duration::from_micros(200));
    }
    lending.until(|desk| desk.keys > 0);
    assert_eq!(lending.host.app().keys, 1);
    // And one is typed while it is covered.
    raw.did(5, key());
    assert!(rests());
    assert_eq!(lending.hears(&mut raw), "Covered(true)");
    assert_eq!(raw.hears_within(Duration::from_millis(1)), None);
    // It is shown again. The picture that comes says what was done of all that was typed, and nothing more is awaited.
    let desk = lending.host.app_mut();
    desk.hides = false;
    desk.lender.cover(call.id, false);
    assert_eq!(lending.hears(&mut raw), "Covered(false)");
    assert_eq!(lending.hears(&mut raw), "picture");
    assert!(rests());
    // What is done from then on is answered, also if it changes nothing.
    raw.did(6, key());
    lending.until(|desk| desk.keys == 2);
    assert_eq!(raw.hears(), "same");
    assert!(rests());
}

#[test]
fn whoever_asks_without_a_pause_leaves_the_lender_half_of_its_time() {
    const TAKES: Duration = Duration::from_millis(4);
    let mut lending = lending();
    let mut views = [
        lending.lent(Rights::SEE, Lasts::WhileBothRun),
        lending.ask("board"),
        lending.ask("board"),
    ];
    // It has it several times, without another question.
    lending.until(|desk| desk.lender.loans().len() == 3);
    lending.host.app_mut().takes = TAKES;
    let before = lending.host.app().composed;
    let start = Instant::now();
    let mut scale = 16.;
    while start.elapsed() < TAKES * 100 {
        scale -= 0.001;
        for raw in &mut views {
            raw.look_at((200., 100.), scale);
            raw.say(&ToLender::Want { have: 0 });
            while raw.hears_within(Duration::ZERO).is_some() {}
        }
        lending.turn();
        thread::sleep(Duration::from_micros(200));
    }
    let made = lending.host.app().composed - before;
    let took = start.elapsed();
    // Some may be owed, and one is being made at the end.
    assert!(TAKES * (made - 7) * 2 <= took, "{made} in {took:?}");
    assert!(made > 10, "only {made} in {took:?}");
    // What was put off comes without another word, and then nobody is awake for it.
    lending.until(|desk| (desk.scale - scale).abs() < 1e-6);
    let calls = lending.host.app().lender.hall.now().calls.clone();
    lending.until(|_| calls.iter().all(|call| call.state().want.is_none()));
    assert!(calls.iter().all(|call| call.state().rests.is_none()));
}

#[test]
fn a_frame_that_waited_for_the_line_is_made_whoever_empties_that() {
    let mut lending = lending();
    let mut raw = lending.lent(Rights::SEE, Lasts::Once);
    let hall = lending.host.app().lender.hall.clone();
    let call = hall.now().calls[0].clone();
    // A picture that is larger than what the system takes at once, and nobody reads it.
    lending.host.app_mut().bars = 20_000;
    raw.look(200., 100.);
    raw.say(&ToLender::Want { have: 0 });
    lending.until(|_| call.line.waits());
    raw.look(200., 90.);
    raw.say(&ToLender::Want { have: 0 });
    lending.until(|_| call.state().want.is_some() && call.state().owed);
    // The thread that listens is kept from it, and meanwhile the caller reads what there is. What is said next takes
    // the rest along.
    let held = call.state();
    call.line.poke();
    thread::sleep(Duration::from_millis(50));
    while call.line.waits() {
        raw.hears_within(Duration::from_millis(1));
        call.line.say(&said(&ToBorrower::Title("a word"))).unwrap();
    }
    let made = lending.host.app().composed;
    drop(held);
    lending.until(|desk| desk.composed > made);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "it seals and opens 134 MB")]
fn a_picture_with_as_many_pixels_as_both_allow_waits_for_whoever_does_not_read() {
    let mut lending = lending_within(Limits {
        pictures: 1 << 26,
        ..Limits::default()
    });
    let mut raw = lending.lent(Rights::SEE, Lasts::Once);
    let hall = lending.host.app().lender.hall.clone();
    let call = hall.now().calls[0].clone();
    // Half of them may come at once.
    let picture = |shade| Picture::rgba(2048, 2048, vec![shade; 2048 * 2048 * 4]).unwrap();
    lending.host.app_mut().pictures = (0..8).map(picture).collect();
    raw.look(2048., 2048.);
    raw.say(&ToLender::Want { have: 0 });
    lending.until(|_| call.state().last.is_some());
    assert!(call.line.waits());
    let mut heard = Vec::new();
    while heard.last().is_none_or(|word| word != "picture") {
        let word = raw.hears();
        assert_ne!(word, "gone", "after {} messages", heard.len());
        // The pixels need not be written out.
        heard.push(word.chars().take(9).collect::<String>());
    }
    assert_eq!(heard.len(), 9, "{heard:?}");
}

fn said(message: &ToBorrower<'_>) -> Vec<u8> {
    let mut said = Vec::new();
    message.write(&Limits::default(), &mut said).unwrap();
    said
}

#[test]
fn a_view_larger_than_any_is_composed_as_large_as_there_may_be() {
    let mut lending = lending();
    let mut raw = lending.lent(Rights::SEE, Lasts::Once);
    raw.say(&ToLender::Want { have: 0 });
    // Nobody who asks for the first time knows what is allowed here.
    raw.look(32_000., 32_000.);
    assert_eq!(lending.hears(&mut raw), "picture");
    let Ok(ToBorrower::Picture(picture)) = ToBorrower::read(&raw.ear.message, &Limits::default())
    else {
        panic!("it was one");
    };
    let (width, height) = picture.size;
    let area = f64::from(width) * f64::from(height);
    let most = Limits::default().area;
    assert!((0.99 * most..=most).contains(&area), "{width} x {height}");
    // The largest there may be is: it is what two of the largest screens are together.
    let largest = ToLender::Look {
        size: (3840., 4320.),
        scale: 2.,
        seen: true,
    };
    assert!(largest.write(&Limits::default(), &mut Vec::new()).is_ok());
}

#[test]
fn a_picture_is_for_the_screen_that_was_told_of_before_it_was_asked_for() {
    let mut lending = lending();
    let mut raw = lending.lent(Rights::SEE, Lasts::Once);
    let mut next = |lending: &mut Lending| {
        assert_eq!(lending.hears(&mut raw), "picture");
        match ToBorrower::read(&raw.ear.message, &Limits::default()) {
            Ok(ToBorrower::Picture(picture)) => picture.scale,
            other => panic!("{other:?}"),
        }
    };
    let hall = lending.host.app().lender.hall.clone();
    let call = hall.now().calls[0].clone();
    // As the thread of the call does it once it heard so.
    let is_seen = move |scale, want: Option<u32>| {
        let look = ToLender::Look {
            size: (200., 100.),
            scale,
            seen: true,
        };
        hall.take(&call, look).unwrap();
        if let Some(have) = want {
            hall.take(&call, ToLender::Want { have }).unwrap();
        }
    };
    is_seen(1., Some(0));
    assert_eq!(next(&mut lending), 1.);
    // The host knows of one screen and is about to compose for it. The caller, on another by now, would not take that.
    is_seen(1.25, None);
    let moves = is_seen.clone();
    lending.host.app_mut().meanwhile = Some(Box::new(move || moves(2., Some(1))));
    assert_eq!(next(&mut lending), 2.);
    // What it says after it asked may wait: a view that is seen in another way all the time is composed all the same.
    is_seen(1.25, Some(2));
    lending.host.app_mut().meanwhile = Some(Box::new(move || is_seen(1.5, None)));
    assert_eq!(next(&mut lending), 1.25);
}

#[test]
fn no_more_than_one_picture_is_kept_for_whoever_does_not_read() {
    let mut lending = lending();
    let mut raw = lending.lent(Rights::SEE, Lasts::Once);
    lending.host.app_mut().bars = 20_000;
    for at in 0..200 {
        raw.look(200., 100. + (at % 40) as f32);
        raw.say(&ToLender::Want { have: 0 });
        lending.turn();
        thread::sleep(Duration::from_micros(300));
    }
    let made = lending.host.app().composed;
    assert!(made <= 3, "{made} pictures were made for nobody");
    // What it reads makes room for the next, which is there without another word.
    let mut pictures = 0;
    while pictures < made + 1 {
        match lending.hears(&mut raw).as_str() {
            "picture" => pictures += 1,
            other => panic!("{other}"),
        }
    }
    assert!(lending.host.app().composed > made);
}

/// Knocks as somebody who wants to be paired, and goes as far as its word: what it chose is not shown yet.
fn meets(lending: &Lending, chosen: [u8; 32]) -> (Raw, Vec<u8>) {
    let (secret, _) = Secret::new().unwrap();
    let stream = Place::within(lending.place.path()).unwrap().knock(&home());
    let late = Instant::now() + SOON;
    let met = channel::call(stream.unwrap(), late, &secret, &home(), None).unwrap();
    let word = pair::word_of(&met.mark, &introduction("org.example.mallory"), &chosen);
    let mut raw = Raw {
        line: met.line,
        ear: Ear::new(1024),
    };
    raw.line.say(&word).unwrap();
    assert_eq!(
        raw.line.listen(&mut raw.ear, Some(late)),
        Ok(Heard::Message),
        "its word"
    );
    let word = raw.ear.message.clone();
    (raw, word)
}

#[test]
fn a_stranger_is_shown_before_it_knows_the_digits_and_once() {
    let mut lending = lending();
    lending.host.app_mut().lender.pair(Duration::from_secs(60));
    // However often it comes that far, it learns nothing and takes nobody's place.
    let mut waiting = Vec::new();
    for at in 0..6 {
        let (mut raw, _) = meets(&lending, [at; 32]);
        assert_eq!(raw.hears_raw(Duration::from_millis(5)), None);
        waiting.push(raw);
    }
    lending.turn();
    assert!(lending.host.app().news.is_empty());
    assert!(lending.host.app().lender.is_pairing());
    // One of them shows what it chose. It is shown to the person, and leaving does not undo that.
    waiting[3].line.say(&[3; 32]).unwrap();
    let choice = waiting[3].hears_raw(SOON).unwrap();
    assert_eq!(choice.len(), 32);
    // Nobody else is shown meanwhile, and nobody is told what the others are to choose.
    waiting[4].line.say(&[4; 32]).unwrap();
    assert_eq!(waiting[4].hears_raw(SOON), Some(Vec::new()), "hung up");
    waiting[3].line.hang_up();
    lending.until(|desk| desk.news.last() == Some(&News::Unpaired));
    assert!(matches!(
        lending.host.app().news[..],
        [News::Meets(_), News::Unpaired]
    ));
    assert!(!lending.host.app().lender.is_pairing());
    waiting[5].line.say(&[5; 32]).unwrap();
    assert_eq!(waiting[5].hears_raw(SOON), Some(Vec::new()), "hung up");
    lending.turn();
    assert_eq!(lending.host.app().news.len(), 2);
}

impl Raw {
    /// What it hears next, as it is. Nothing at all is the end.
    fn hears_raw(&mut self, within: Duration) -> Option<Vec<u8>> {
        let late = Instant::now() + within;
        loop {
            match self.line.listen(&mut self.ear, Some(late)) {
                Ok(Heard::Message) => return Some(self.ear.message.clone()),
                Ok(Heard::Late) => return None,
                Ok(_) => {}
                Err(_) => return Some(Vec::new()),
            }
        }
    }
}

/// Does something on another thread, and says where the system tells of that.
fn apart<'scope>(
    scope: &'scope thread::Scope<'scope, '_>,
    does: impl FnOnce() + Send + 'scope,
) -> PathBuf {
    let (tells, told) = std::sync::mpsc::channel();
    scope.spawn(move || {
        tells
            .send(std::fs::read_link("/proc/thread-self").unwrap())
            .unwrap();
        does();
    });
    PathBuf::from("/proc").join(told.recv().unwrap())
}

/// Waits until a thread fell asleep once more than so often: it waits for a lock that is held here. Returns how often
/// it did by then.
#[track_caller]
fn stands(thread: &std::path::Path, before: u64) -> u64 {
    let late = Instant::now() + SOON;
    loop {
        let status = std::fs::read_to_string(thread.join("status")).unwrap();
        let of = |name| status.lines().find_map(|line| line.strip_prefix(name));
        let times = of("voluntary_ctxt_switches:").unwrap().trim();
        let times = times.parse().unwrap();
        if of("State:").unwrap().trim().starts_with('S') && times > before {
            return times;
        }
        assert!(Instant::now() < late, "it waits for nothing: {status}");
        thread::yield_now();
    }
}

#[test]
fn what_is_taken_back_is_taken_from_whoever_is_just_let_in() {
    let lending = lending();
    let key = lending.key;
    let program = std::env::current_exe().ok();
    let hall = lending.host.app().lender.hall.clone();
    // As the application does it, on another thread than the one that lets the caller in.
    let mut person = Lender {
        hall: hall.clone(),
        door: None,
    };
    let allow = |rights| {
        let kept = lending
            .friends
            .allow(&key, "board", rights, program.clone());
        kept.unwrap();
    };
    let ask = |call: &Arc<Call>| hall.ask(call, "board".into(), Topic::Nothing).unwrap();
    let calls = || call(&lending, channel::tests::this_process());

    // It is taken back when somebody asks already, and those who have something of it were gone through.
    allow(Rights::ACT);
    let (early, _line) = calls();
    thread::scope(|scope| {
        let held = hall.now();
        let asking = apart(scope, || ask(&early));
        stands(&asking, 0);
        allow(Rights::default());
        drop(held);
    });
    assert_eq!(early.state().stage, Stage::Asked);

    // It is taken back when somebody is let in already, and has not got it yet.
    allow(Rights::ACT);
    let (just, _line) = calls();
    thread::scope(|scope| {
        let held = early.state();
        let asking = apart(scope, || ask(&just));
        let times = stands(&asking, 0);
        let gets = just.state();
        drop(held);
        stands(&asking, times);
        // Whoever goes through those who have something of it would not find this one.
        assert!(hall.now.try_lock().is_err());
        let taking = apart(scope, || person.take_back(&key, "board").unwrap());
        stands(&taking, 0);
        drop(gets);
    });
    assert_eq!(just.state().stage, Stage::Over(Reason::Withdrawn));

    // Somebody asks when it is taken back already, and was gone past.
    allow(Rights::ACT);
    let (late, _line) = calls();
    let (last, _line) = calls();
    thread::scope(|scope| {
        let held = last.state();
        let taking = apart(scope, || person.take_back(&key, "board").unwrap());
        stands(&taking, 0);
        let asking = apart(scope, || ask(&late));
        stands(&asking, 0);
        drop(held);
    });
    assert_eq!(late.state().stage, Stage::Asked);
}

/// A call of the friend from another process than any there is.
fn call(lending: &Lending, peer: Peer) -> (Arc<Call>, Line) {
    let (here, there, _) = lines();
    let hall = &lending.host.app().lender.hall;
    let call = Arc::new(Call {
        id: hall.number(),
        key: lending.key,
        line: here,
        limits: OnceLock::new(),
        crosses: Mutex::default(),
        state: Mutex::new(State {
            peer,
            ..State::default()
        }),
    });
    hall.now().calls.push(call.clone());
    (call, there)
}

fn peer(program: Option<&str>) -> Peer {
    Peer {
        program: program.map(PathBuf::from),
        ..channel::tests::this_process()
    }
}

#[test]
fn a_right_is_one_programs_also_while_it_runs() {
    let mut lending = lending();
    let hall = lending.host.app().lender.hall.clone();
    let paired = std::env::current_exe().unwrap();
    let ask = |call: &Arc<Call>| {
        hall.ask(call, "board".into(), Topic::Nothing).unwrap();
        call.state().stage
    };
    let (one, _line) = call(&lending, peer(paired.to_str()));
    assert_eq!(ask(&one), Stage::Asked);
    let lender = &mut lending.host.app_mut().lender;
    lender
        .lend(one.id, Rights::ACT, Lasts::WhileBothRun)
        .unwrap();
    let (again, _line) = call(&lending, peer(paired.to_str()));
    assert_eq!(ask(&again), Stage::Lent);
    // The same process, and another program in it since.
    let (moved, _line) = call(&lending, peer(Some("/tmp/another")));
    assert_eq!(ask(&moved), Stage::Asked);
    // Paired anew, a friend begins with nothing, and what it had ends.
    let before = lending.friends.by_key(&lending.key).unwrap();
    lending.friends.meet(before).unwrap();
    hall.end_with(&lending.key);
    assert_eq!(again.state().stage, Stage::Over(Reason::Withdrawn));
    let (anew, _line) = call(&lending, peer(paired.to_str()));
    assert_eq!(ask(&anew), Stage::Asked);
}

#[test]
fn a_program_the_system_does_not_tell_is_none_that_was_paired() {
    let mut lending = lending();
    let hall = lending.host.app().lender.hall.clone();
    let key = lending.key;
    // It was paired like that, and is kept with a right from before.
    let known = Some(PathBuf::from("/usr/bin/guest"));
    lending
        .friends
        .allow(&key, "board", Rights::ACT, known)
        .unwrap();
    lending.friends.accept(&key, None).unwrap();
    let (call, _line) = call(&lending, peer(None));
    hall.ask(&call, "board".into(), Topic::Nothing).unwrap();
    assert_eq!(call.state().stage, Stage::Asked);
    hall.take(&call, ToLender::Front("")).unwrap();
    let question = |news: Option<News>| match news {
        Some(News::Asks(question)) => question,
        other => panic!("{other:?}"),
    };
    let lender = &mut lending.host.app_mut().lender;
    let question = question(lender.news());
    assert_eq!(
        (question.moved, question.may),
        (Some(None), Rights::default())
    );
    // A yes for good is one for now.
    lender
        .lend(call.id, Rights::ACT, Lasts::UntilTakenBack)
        .unwrap();
    assert_eq!(call.state().stage, Stage::Lent);
    assert_eq!(lending.friends.all()[0].rights, []);
}

#[test]
fn many_starts_of_one_program_are_one_crowd() {
    let (_, _, _) = lines();
    let mut now = Now::default();
    let mut ends = Vec::new();
    let mut knock = |now: &mut Now, number: u64, process: u64, program: Option<&str>| {
        let (here, there) = std::os::unix::net::UnixStream::pair().unwrap();
        now.strangers.push(Knocking {
            number,
            peer: Peer {
                process: Some(channel::tests::process(process)),
                program: program.map(PathBuf::from),
            },
            end: End::of(&here).unwrap(),
        });
        ends.push((here, there));
    };
    // The honest one was first, and then came many of another kind.
    knock(&mut now, 0, 100, Some("/usr/bin/guest"));
    for at in 1..6 {
        knock(&mut now, at, at, Some("/tmp/crowd"));
    }
    for _ in 0..4 {
        now.make_room();
        assert_eq!(now.strangers[0].number, 0);
    }
    assert_eq!(now.strangers.len(), 2);
    // Of those the system does not tell, each process is one.
    knock(&mut now, 7, 7, None);
    knock(&mut now, 8, 7, None);
    now.make_room();
    let left: Vec<_> = now.strangers.iter().map(|one| one.number).collect();
    assert_eq!(left, [0, 5, 8]);
}
