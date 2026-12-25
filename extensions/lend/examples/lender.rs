//! A board that is lent to other applications: `cargo run -p xen-lend --example lender [metal|vulkan|gl|software]`.
//!
//! Start `borrower` beside it. The first time, press *Pair* in both, compare the digits and say yes in both. Then ask
//! for the board over there: the question comes up here, and nothing crosses before it is answered. The board is one
//! value of this application, so what is typed in one place is seen in both.
//!
//! `--keep FILE` is where it keeps its key and its friends. `--at DIRECTORY` is another place to meet than the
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
        Backend, Changed, Cursor, Editor, Event, Input, InputKind, Keystroke, Rect, Redraw, Render,
        Renderer, RendererStatus, Scene, WindowOptions, Windows, clipboard, run_with_options,
    };
    use xen_lend::{
        Friends, Id, InFile, Introduction, Lasts, Lender, LoanId, Name, News, Offer, Question,
        Rights, Stranger,
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Action {
        /// A window that another application shows.
        Lent(LoanId),
        /// What is on the board, wherever it is.
        Field,
        Count,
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

    /// What can be lent.
    struct Board {
        field: Editor,
        writes: bool,
        count: u32,
        keys: usize,
    }

    impl Board {
        fn paint(&mut self, s: &mut Scene<Action>, area: Rect) {
            s.quad(area, 0., 0xf4f1ea);
            let (x, y) = (area.x + 12., area.y + 12.);
            s.quad(
                Rect::new(x, y, 40., 40.),
                0.,
                CELLS[self.keys % CELLS.len()],
            );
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
            let count = Rect::new(x, y + 56., 180., 34.);
            button(
                s,
                count,
                &format!("Pressed {} times", self.count),
                Action::Count,
            );
        }
    }

    fn button(s: &mut Scene<Action>, area: Rect, text: &str, action: Action) {
        let over = s.feedback.hovered == Some(action);
        s.quad(area, 6., if over { 0x3a5a8a } else { 0x4a6a9a });
        s.label(area.x + 10., area.y + 8., 14., false, 0xffffff, text);
        s.control(area, action);
        s.cursor(area, Cursor::Pointer);
    }

    struct Desk {
        lines: Receiver<String>,
        lender: Lender,
        redraw: Option<Redraw>,
        board: Board,
        /// The window at hand, if another application shows it.
        at: Option<LoanId>,
        stranger: Option<Stranger>,
        question: Option<Question>,
        loan: Option<LoanId>,
    }

    impl Desk {
        /// The board is in two windows, and what an event answers is only about the one it came to.
        fn changed(&self) {
            if let Some(redraw) = &self.redraw {
                redraw.request();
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
                        self.loan = Some(loan.id);
                    }
                    News::Ended(loan, why) => {
                        println!("ended {why:?}");
                        self.question.take_if(|question| question.loan == loan);
                        self.loan.take_if(|one| *one == loan);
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
                "pair" => self.lender.pair(Duration::from_secs(60)),
                "agree" => self.agree(words.get(1) == Some(&"yes")),
                "lend" => {
                    let lasts = match *words.get(2)? {
                        "both" => Lasts::WhileBothRun,
                        "always" => Lasts::UntilTakenBack,
                        _ => Lasts::Once,
                    };
                    self.lend(self.question.as_ref()?.loan, rights?, lasts);
                }
                "refuse" => self.lender.refuse(self.question.take()?.loan),
                "change" => self.lend(self.loan?, rights?, Lasts::Once),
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
                // An application that does nothing for a while.
                "hang" => std::thread::sleep(Duration::from_millis(words.get(1)?.parse().ok()?)),
                // One that copies though nobody asked it to.
                "copy" => println!("copied {}", clipboard::write(words.get(1)?)),
                _ => return None,
            }
            Some(())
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
            let opened = self.lender.open(redraw.clone());
            match opened {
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
            self.lender.windows(windows, Action::Lent);
        }
        fn in_window(&mut self, window: Option<Action>) {
            self.at = match window {
                Some(Action::Lent(loan)) => Some(loan),
                _ => None,
            };
        }
        fn editor(&mut self) -> Option<(Action, &mut Editor)> {
            (self.board.writes).then_some((Action::Field, &mut self.board.field))
        }
        fn key(&mut self, stroke: &Keystroke) -> bool {
            if !stroke.repeat && self.board.writes {
                self.board.keys += 1;
                self.changed();
            }
            false
        }
        fn event(&mut self, on: Action, event: Event) -> bool {
            if matches!(on, Action::Field | Action::Count) {
                self.changed();
            }
            match (on, event) {
                (Action::Field, Event::Press) => self.board.writes = true,
                (Action::Field, Event::Input(Input::Type)) => {
                    println!("typed {}", self.board.field.text());
                }
                (Action::Count, Event::Press) => {
                    self.board.count += 1;
                    println!("pressed {}", self.board.count);
                }
                (Action::Pair, Event::Press) => {
                    self.lender.pair(Duration::from_secs(60));
                }
                (Action::Agree(yes), Event::Press) => self.agree(yes),
                (Action::Lend(loan, lasts), Event::Press) => self.lend(loan, Rights::PASTE, lasts),
                (Action::Refuse(loan), Event::Press) => {
                    self.question = None;
                    self.lender.refuse(loan);
                }
                (Action::TakeBack(_), Event::Press) => {
                    self.take_back();
                }
                _ => return false,
            }
            true
        }
        fn render(&mut self, s: &mut Scene<Action>, r: Rect) -> Option<Duration> {
            // Another application shows the board and nothing around it.
            if self.at.is_some() {
                self.board.paint(s, r);
                return None;
            }
            let strip = Rect::new(r.x, r.y, r.w, STRIP);
            s.quad(strip, 0., 0x7a3e9d);
            s.window_drag(strip);
            s.label(12., 8., 15., true, 0xffffff, "Board");
            let right = |width: f32| Rect::new(r.w - width - 8., 4., width, 28.);
            if let Some(loan) = self.lender.loans().first() {
                let whom = format!("Seen in {}", loan.friend);
                s.label(80., 9., 13., false, 0xffffff, &whom);
                button(s, right(100.), "Take back", Action::TakeBack(loan.id));
            } else if self.lender.is_pairing() {
                s.label(
                    80.,
                    9.,
                    13.,
                    false,
                    0xffffff,
                    "Another application may call",
                );
            } else {
                button(s, right(60.), "Pair", Action::Pair);
            }
            let mut area = Rect::new(r.x, r.y + STRIP, r.w, r.h - STRIP);
            let panel = Rect::new(r.x, r.h - PANEL, r.w, PANEL);
            let row = |at: f32, width: f32| Rect::new(at, panel.y + 52., width, 34.);
            if let Some(stranger) = &self.stranger {
                area.h -= PANEL;
                s.quad(panel, 0., 0xfff0c0);
                let asks = format!("{} shows the same digits?", stranger.says.name);
                s.label(12., panel.y + 14., 15., false, 0x202020, &asks);
                let digits = stranger.digits.to_string();
                s.label(r.w - 130., panel.y + 8., 24., true, 0x202020, &digits);
                if let Some(friend) = &stranger.replaces {
                    let instead = format!("It takes the place of {friend}, that is paired now");
                    s.label(12., panel.y + 34., 13., true, 0xa02020, &instead);
                }
                button(s, row(12., 60.), "Yes", Action::Agree(true));
                button(s, row(80., 60.), "No", Action::Agree(false));
            } else if let Some(question) = &self.question {
                area.h -= PANEL;
                s.quad(panel, 0., 0xfff0c0);
                let asks = format!("{} asks to use the {}", question.friend, question.view);
                s.label(12., panel.y + 14., 15., false, 0x202020, &asks);
                let loan = question.loan;
                button(s, row(12., 60.), "Once", Action::Lend(loan, Lasts::Once));
                let both = Action::Lend(loan, Lasts::WhileBothRun);
                button(s, row(80., 150.), "While both run", both);
                let always = Action::Lend(loan, Lasts::UntilTakenBack);
                button(s, row(238., 70.), "Always", always);
                button(s, row(316., 50.), "No", Action::Refuse(loan));
            }
            self.board.paint(s, area);
            None
        }
    }

    pub fn main() -> Result<(), String> {
        let mut options = WindowOptions::new("Board")
            .app_id("dev.xen.Board")
            .size(420., 300.)
            .decorations(false);
        let state = std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from);
        let mut keep = state.join(".local/state/xen-lend/lender");
        let mut at = None;
        let mut arguments = std::env::args().skip(1);
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "--keep" => keep = arguments.next().ok_or("--keep FILE")?.into(),
                "--at" => at = Some(arguments.next().ok_or("--at DIRECTORY")?),
                backend => {
                    options = options.renderer(Renderer::Exact(Backend::from_name(backend)?));
                }
            }
        }
        let own = Introduction {
            id: Id::new("dev.xen.board").ok_or("the identity")?,
            name: Name::new("Board").ok_or("the name")?,
        };
        let friends = Friends::open(own, InFile::new(keep)).map_err(|why| why.to_string())?;
        let mut lender = Lender::new(friends)
            .offer(Offer::new("board"))
            .offer(Offer::new("shell").about_a_folder().runs_commands());
        if let Some(directory) = at {
            lender = lender.at(directory);
        }
        run_with_options(
            options,
            Desk {
                lines: channel().1,
                lender,
                redraw: None,
                board: Board {
                    field: Editor::new(InputKind::Text, ""),
                    writes: false,
                    count: 0,
                    keys: 0,
                },
                at: None,
                stranger: None,
                question: None,
                loan: None,
            },
        )
    }
}
