//! A board that is lent to other applications: `cargo run -p xen-lend --example lender [metal|vulkan|gl|software]`.
//!
//! Start `borrower` beside it. The first time, press *Pair* here and then there, compare the digits and say yes in both.
//! Then ask for the board over there: the question comes up here, and nothing crosses before it is answered.
//!
//! The board is one window. It stands in the one of this application, every application it is lent to shows it at the
//! same time, and what somebody does in one place is seen in all of them. While this application has no window of its
//! own, the board stands where it was lent to first. So it is after `--unseen`, and when a borrower started this program
//! because it was asked for the board: it shows itself only while it has something to ask.
//!
//! `--keep FILE` is where it keeps its key and its friends, and `--at DIRECTORY` is another place to meet them than the
//! session's. `bench/lend.py` drives it on real compositors with one command to a line on standard input, and reads what
//! it says of itself.
#[cfg(target_os = "android")]
fn main() {}
#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    desktop::main()
}

#[cfg(not(target_os = "android"))]
mod desktop {
    use std::{
        path::PathBuf,
        sync::mpsc::{Receiver, channel},
        time::Duration,
    };
    use xen::{
        Backend, Changed, Cursor, Editor, Event, FileHover, Input, InputKind, Keystroke, Rect,
        Redraw, Render, Renderer, RendererStatus, Scene, WindowCommand, WindowOptions, Windows,
        clipboard, run_windows,
    };
    use xen_lend::{
        Friends, Id, InFile, Introduction, Lasts, Lender, LoanId, Name, News, Offer, Question,
        Rights, Stranger, Topic, was_called,
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Action {
        /// The window of this application, the one with the board, and one that another application shows.
        Home,
        Board,
        Lent(LoanId),
        /// What is on the board.
        Field,
        Count,
        Paste,
        Choose,
        /// What only the person at home can press.
        Pair,
        Agree(bool),
        Lend(LoanId, Lasts),
        Refuse(LoanId),
        TakeBack(LoanId),
    }

    const STRIP: f32 = 36.;
    const PANEL: f32 = 96.;
    /// The cell takes the next of these with every key: a picture of the screen tells when it was answered.
    const CELLS: [u32; 4] = [0xd04040, 0x40a040, 0x4060d0, 0xd0a020];

    fn button(s: &mut Scene<Action>, area: Rect, text: &str, action: Action) {
        let over = s.feedback.hovered == Some(action);
        s.quad(area, 6., if over { 0x3a5a8a } else { 0x4a6a9a });
        s.label(area.x + 10., area.y + 8., 14., false, 0xffffff, text);
        s.control(area, action);
        s.cursor(area, Cursor::Pointer);
    }

    /// What is lent: all there is in one window, which knows nothing of where that is seen.
    struct Board {
        field: Editor,
        writes: bool,
        count: u32,
        keys: usize,
        /// What it is about, or what was given to it last.
        says: String,
        asks: Option<WindowCommand>,
    }

    impl Render for Board {
        type Action = Action;
        fn render(&mut self, s: &mut Scene<Action>, area: Rect) -> Option<Duration> {
            s.quad(area, 0., 0xf4f1ea);
            let (x, y) = (area.x + 12., area.y + 12.);
            let cell = Rect::new(x, y, 40., 40.);
            s.quad(cell, 0., CELLS[self.keys % CELLS.len()]);
            let field = Rect::new(x + 52., y, (area.w - 76.).max(40.), 40.);
            s.control(field, Action::Field);
            s.cursor(field, Cursor::Text);
            if self.writes {
                self.field
                    .paint(s, field, 16., 0x202020, 0xffffff, 0xb8d0f0);
            } else {
                s.quad(field, 0., 0xffffff);
                let text = match self.field.text() {
                    "" => "Press here and type",
                    text => text,
                };
                s.label(field.x + 8., field.y + 10., 16., false, 0x606060, text);
            }
            let row = |at: f32, width: f32| Rect::new(x + at, y + 56., width, 34.);
            let count = format!("Pressed {} times", self.count);
            button(s, row(0., 150.), &count, Action::Count);
            button(s, row(160., 70.), "Paste", Action::Paste);
            button(s, row(240., 80.), "Choose", Action::Choose);
            s.label(x, y + 104., 14., false, 0x606060, &self.says);
            None
        }
        fn event(&mut self, on: Action, event: Event) -> bool {
            match (on, event) {
                (Action::Field, Event::Press) => self.writes = true,
                (Action::Field, Event::Input(Input::Type)) => {
                    println!("typed {}", self.field.text());
                }
                (Action::Count, Event::Press) => {
                    self.count += 1;
                    println!("pressed {}", self.count);
                }
                (Action::Paste, Event::Press) => self.asks = Some(WindowCommand::Paste),
                _ => return false,
            }
            true
        }
        fn editor(&mut self) -> Option<(Action, &mut Editor)> {
            self.writes.then_some((Action::Field, &mut self.field))
        }
        fn key(&mut self, stroke: &Keystroke) -> bool {
            self.keys += usize::from(!stroke.repeat && self.writes);
            false
        }
        fn pasted(&mut self, text: &str) -> bool {
            println!("pasted {text}");
            self.says = format!("Pasted: {text}");
            true
        }
        fn files_hovered(&mut self, hover: Option<FileHover>) -> bool {
            hover.is_some()
        }
        fn files_dropped(&mut self, paths: &[PathBuf], _: (f32, f32)) -> bool {
            println!("dropped {} {}", paths.len(), paths[0].display());
            self.says = format!("{} files", paths.len());
            true
        }
        fn take_window_command(&mut self) -> Option<WindowCommand> {
            self.asks.take()
        }
    }

    struct Desk {
        lines: Receiver<String>,
        lender: Lender,
        redraw: Option<Redraw>,
        board: Board,
        /// The window at hand.
        at: Option<Action>,
        /// Whether its own window is open, and whether it goes on without one.
        open: bool,
        unseen: bool,
        stranger: Option<Stranger>,
        question: Option<Question>,
        /// The windows that were not told yet what they are called, and those that want to be looked at over there.
        untitled: Vec<LoanId>,
        calls: Vec<LoanId>,
    }

    impl Desk {
        fn is_open(&self) -> bool {
            self.open || self.stranger.is_some() || self.question.is_some()
        }

        /// Something is another in a window that is not at hand.
        fn changed(&self) {
            if let Some(redraw) = &self.redraw {
                redraw.request();
            }
        }

        /// The board is about this from now on, wherever it is lent to.
        fn turn(&mut self, topic: &Topic) {
            self.board.says = topic.to_string();
            for loan in self.lender.loans() {
                self.lender.about(loan.id, topic.clone());
                self.untitled.push(loan.id);
            }
        }

        fn hear(&mut self) {
            while let Some(news) = self.lender.news() {
                match news {
                    News::Meets(stranger) => {
                        let program = stranger.program.clone().unwrap_or_default();
                        let digits = stranger.digits.to_string().replace(' ', "");
                        println!(
                            "meets {} {digits} {}",
                            stranger.says.name,
                            program.display()
                        );
                        if let Some(friend) = &stranger.replaces {
                            println!("replaces {friend}");
                        }
                        self.stranger = Some(stranger);
                    }
                    News::Paired(friend) => {
                        println!("paired {friend}");
                        self.stranger = None;
                    }
                    News::Unpaired => {
                        println!("unpaired");
                        self.stranger = None;
                    }
                    News::Asks(question) => {
                        println!(
                            "asks {} {} moved={} may={}",
                            question.view,
                            question.friend,
                            question.moved.is_some(),
                            named(question.may)
                        );
                        self.question = Some(question);
                    }
                    News::Withdrawn(loan) => {
                        println!("withdrawn");
                        self.question.take_if(|question| question.loan == loan);
                    }
                    News::Lends(loan) => {
                        println!("lends {} {}", loan.view, named(loan.rights));
                        self.question.take_if(|question| question.loan == loan.id);
                        self.untitled.push(loan.id);
                        if loan.about != Topic::Nothing {
                            self.turn(&loan.about);
                        }
                    }
                    // The person over there went on, and may: whatever they are, these are only words here.
                    News::Turned(_, topic) => {
                        println!("turned {topic}");
                        self.turn(&topic);
                    }
                    News::Ended(loan, why) => {
                        println!("ended {why:?}");
                        self.question.take_if(|question| question.loan == loan);
                    }
                }
            }
        }

        fn lend(&mut self, loan: LoanId, rights: Rights, lasts: Lasts) {
            self.question.take_if(|question| question.loan == loan);
            if let Err(why) = self.lender.lend(loan, rights, lasts) {
                println!("refused {why}");
            }
        }

        /// What the person said about the stranger that is shown.
        fn agree(&mut self, yes: bool) {
            if let Some(stranger) = &self.stranger {
                self.lender.agree(stranger.digits, yes);
            }
        }

        fn refuse(&mut self) -> Option<()> {
            let question = self.question.take()?;
            self.lender.refuse(question.loan);
            Some(())
        }

        fn take_back(&mut self) -> Option<()> {
            let loan = self.lender.loans().pop()?;
            self.lender.take_back(&loan.friend.key, &loan.view).ok()
        }

        fn told(&mut self, line: &str) -> Option<()> {
            let words: Vec<&str> = line.split_whitespace().collect();
            let rights = words.get(1).and_then(|word| match *word {
                "see" => Some(Rights::SEE),
                "act" => Some(Rights::ACT),
                "paste" => Some(Rights::PASTE),
                _ => None,
            });
            match *words.first()? {
                "pair" => {
                    self.lender.pair(Duration::from_secs(60));
                    println!("pairing");
                }
                "agree" => self.agree(words.get(1) == Some(&"yes")),
                "lend" => {
                    let lasts = match *words.get(2)? {
                        "both" => Lasts::WhileBothRun,
                        "always" => Lasts::UntilTakenBack,
                        _ => Lasts::Once,
                    };
                    self.lend(self.question.as_ref()?.loan, rights?, lasts);
                }
                "refuse" => self.refuse()?,
                "change" => self.lend(self.lender.loans().first()?.id, rights?, Lasts::Once),
                "back" => self.take_back()?,
                "part" => {
                    for friend in self.lender.friends().all() {
                        self.lender.friends().part(&friend.key).ok()?;
                    }
                }
                // Every window it is lent in shows the same board.
                "cover" => {
                    for loan in self.lender.loans() {
                        self.lender.cover(loan.id, words.get(1) == Some(&"on"));
                    }
                }
                "close" => self.lender.close(),
                "open" => self.lender.open(self.redraw.clone()?).ok()?,
                "about" => self.turn(&Topic::Folder(words.get(1)?.into())),
                "attention" => {
                    self.calls = self.lender.loans().iter().map(|loan| loan.id).collect();
                }
                // An application that does nothing for a while.
                "hang" => std::thread::sleep(Duration::from_millis(words.get(1)?.parse().ok()?)),
                // One that copies though nobody asked it to.
                "copy" => println!("copied {}", clipboard::write(words.get(1)?)),
                _ => return None,
            }
            Some(())
        }

        /// What only the person at home sees: who asks for what, and what to answer.
        fn asks(&mut self, s: &mut Scene<Action>, panel: Rect) {
            s.quad(panel, 0., 0xfff0c0);
            let row = |at: f32, width: f32| Rect::new(at, panel.y + 52., width, 34.);
            if let Some(stranger) = &self.stranger {
                let asks = format!("{} shows the same digits?", stranger.says.name);
                s.label(12., panel.y + 14., 15., false, 0x202020, &asks);
                let digits = stranger.digits.to_string();
                s.label(panel.w - 130., panel.y + 8., 24., true, 0x202020, &digits);
                if let Some(friend) = &stranger.replaces {
                    let instead = format!("It takes the place of {friend}, that is paired now");
                    s.label(12., panel.y + 34., 13., true, 0xa02020, &instead);
                }
                button(s, row(12., 60.), "Yes", Action::Agree(true));
                button(s, row(80., 60.), "No", Action::Agree(false));
            } else if let Some(question) = &self.question {
                let asks = format!("{} asks to use the {}", question.friend, question.view);
                s.label(12., panel.y + 14., 15., false, 0x202020, &asks);
                let loan = question.loan;
                let lend = |lasts| Action::Lend(loan, lasts);
                button(s, row(12., 60.), "Once", lend(Lasts::Once));
                button(
                    s,
                    row(80., 150.),
                    "While both run",
                    lend(Lasts::WhileBothRun),
                );
                button(s, row(238., 70.), "Always", lend(Lasts::UntilTakenBack));
                button(s, row(316., 50.), "No", Action::Refuse(loan));
            }
        }
    }

    fn named(rights: Rights) -> &'static str {
        match (rights.see, rights.act, rights.paste) {
            (_, _, true) => "paste",
            (_, true, _) => "act",
            (true, ..) => "see",
            _ => "nothing",
        }
    }

    impl Render for Desk {
        type Action = Action;
        fn renderer_changed(&mut self, status: RendererStatus) {
            println!("renderer {:?}", status.active);
        }
        fn mounted(&mut self, redraw: Redraw) {
            match self.lender.open(redraw.clone()) {
                Ok(()) => println!("open"),
                Err(why) => println!("shut {why}"),
            }
            let (send, lines) = channel();
            self.lines = lines;
            self.redraw = Some(redraw.clone());
            std::thread::spawn(move || {
                for line in std::io::stdin().lines().map_while(Result::ok) {
                    if send.send(line).is_err() {
                        break;
                    }
                    redraw.request();
                }
            });
        }
        fn woken(&mut self) -> Changed<Action> {
            while let Ok(line) = self.lines.try_recv() {
                if self.told(&line).is_none() {
                    println!("refused {line:?}");
                }
            }
            self.hear();
            Changed::All
        }
        fn windows(&self, windows: &mut Windows<Action>) {
            if self.unseen {
                windows.keep_running();
            }
            if self.is_open() {
                windows.show(Action::Home, || {
                    WindowOptions::new("Board")
                        .app_id("dev.xen.Board")
                        .size(420., 300.)
                        .decorations(false)
                });
            }
            windows.inside(Action::Board);
            self.lender.windows(windows, Action::Lent);
        }
        fn in_window(&mut self, window: Option<Action>) {
            self.at = window;
        }
        fn content(&mut self, window: Option<Action>) -> Option<&mut dyn Render<Action = Action>> {
            (window == Some(Action::Board)).then_some(&mut self.board as _)
        }
        fn close_asked(&mut self) -> bool {
            // Whoever closes the window with a question in it does not say yes.
            self.refuse();
            self.agree(false);
            self.stranger = None;
            self.open = false;
            self.changed();
            true
        }
        fn take_window_command(&mut self) -> Option<WindowCommand> {
            let at = self.at;
            let mut calls = self.calls.iter();
            let calls = calls.position(|loan| at == Some(Action::Lent(*loan)))?;
            self.calls.swap_remove(calls);
            Some(WindowCommand::Attention)
        }
        fn take_window_title(&mut self) -> Option<String> {
            let Some(Action::Lent(loan)) = self.at else {
                return None;
            };
            let at = self.untitled.iter().position(|one| *one == loan)?;
            self.untitled.swap_remove(at);
            Some(format!("Board {}", self.board.says).trim_end().to_owned())
        }
        fn event(&mut self, on: Action, event: Event) -> bool {
            if event != Event::Press {
                return false;
            }
            match on {
                Action::Pair => self.lender.pair(Duration::from_secs(60)),
                Action::Agree(yes) => self.agree(yes),
                Action::Lend(loan, lasts) => self.lend(loan, Rights::PASTE, lasts),
                Action::Refuse(_) => drop(self.refuse()),
                Action::TakeBack(_) => drop(self.take_back()),
                Action::Choose => {
                    // Whoever pressed it hears of it. The others do not take what comes by itself.
                    let choice = Topic::Text(format!("choice {}", self.board.count));
                    for loan in self.lender.loans() {
                        self.lender.chose(loan.id, &choice);
                    }
                }
                _ => return false,
            }
            self.changed();
            true
        }
        fn render(&mut self, s: &mut Scene<Action>, r: Rect) -> Option<Duration> {
            let loans = self.lender.loans();
            if let Some(Action::Lent(loan)) = self.at {
                // One window stands in one place, and is seen in the others.
                let first = loans.first().is_some_and(|first| first.id == loan);
                if first && !self.is_open() {
                    s.window(Action::Board, r);
                } else {
                    s.mirror(Action::Board, r);
                }
                return None;
            }
            let strip = Rect::new(r.x, r.y, r.w, STRIP);
            s.quad(strip, 0., 0x7a3e9d);
            s.window_drag(strip);
            s.label(12., 8., 15., true, 0xffffff, "Board");
            let right = |width: f32| Rect::new(r.w - width - 8., 4., width, 28.);
            let says = |s: &mut Scene<Action>, text: &str| {
                s.label(80., 9., 13., false, 0xffffff, text);
            };
            if let Some(last) = loans.last() {
                let whom: Vec<_> = loans.iter().map(|loan| loan.friend.to_string()).collect();
                says(s, &format!("Seen in {}", whom.join(", ")));
                button(s, right(100.), "Take back", Action::TakeBack(last.id));
            } else if self.lender.is_pairing() {
                says(s, "Another application may call");
            } else {
                button(s, right(60.), "Pair", Action::Pair);
            }
            let mut area = Rect::new(r.x, r.y + STRIP, r.w, r.h - STRIP);
            if self.stranger.is_some() || self.question.is_some() {
                area.h -= PANEL;
                self.asks(s, Rect::new(r.x, r.h - PANEL, r.w, PANEL));
            }
            s.window(Action::Board, area);
            None
        }
    }

    pub fn main() -> Result<(), String> {
        let called = was_called();
        let (mut renderer, mut unseen) = (Renderer::Auto, called);
        let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
        let state = state.or_else(|| Some(std::env::home_dir()?.join(".local/state")));
        let mut keep = state.unwrap_or_default().join("xen-lend/lender");
        let mut at = None;
        let mut arguments = std::env::args().skip(1 + usize::from(called));
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "--unseen" => unseen = true,
                "--keep" => keep = arguments.next().ok_or("--keep FILE")?.into(),
                "--at" => at = Some(arguments.next().ok_or("--at DIRECTORY")?),
                backend => renderer = Renderer::Exact(Backend::from_name(backend)?),
            }
        }
        let own = Introduction {
            id: Id::new("dev.xen.board").ok_or("the identity")?,
            name: Name::new("Board").ok_or("the name")?,
        };
        let friends = Friends::open(own, InFile::new(keep)).map_err(|why| why.to_string())?;
        let mut lender = Lender::new(friends);
        lender.offers(vec![
            Offer::new("board")
                .titled(Name::new("The board").ok_or("the title")?)
                .about_a_folder(),
            Offer::new("shell").about_a_folder().runs_commands(),
        ]);
        if let Some(directory) = at {
            lender = lender.at(directory);
        }
        run_windows(
            renderer,
            Desk {
                lines: channel().1,
                lender,
                redraw: None,
                board: Board {
                    field: Editor::new(InputKind::Text, ""),
                    writes: false,
                    count: 0,
                    keys: 0,
                    says: String::new(),
                    asks: None,
                },
                at: None,
                open: !unseen,
                unseen,
                stranger: None,
                question: None,
                untitled: Vec::new(),
                calls: Vec::new(),
            },
        )
    }
}
