//! Shows the board of another application: `cargo run -p xen-lend --example borrower [metal|vulkan|gl|software]`.
//!
//! Start `lender` first and see there what the two do. This one paints a strip that says whose view it shows and how
//! that stands, and gives the view the rest of its window and every hook that has to do with it.
//!
//! `--keep FILE`, `--at DIRECTORY` and the commands on standard input are those of `lender`.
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
        time::{Duration, Instant},
    };
    use xen::{
        Backend, Changed, Cursor, Editor, Event, Keystroke, Modifiers, Pointer, Rect, Redraw,
        Render, Renderer, RendererStatus, Scene, WindowOptions, clipboard, run_with_options,
    };
    use xen_lend::{
        Borrower, Friends, Id, InFile, Introduction, Meeting, Name, Pairing, Standing, Topic, View,
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Action {
        View,
        Pair,
        Agree(bool),
        Ask,
        GiveBack,
    }

    const STRIP: f32 = 36.;

    struct Room {
        lines: Receiver<String>,
        borrower: Borrower,
        lender: Id,
        pairing: Option<Pairing>,
        view: Option<View>,
        /// It is asked for and not shown yet.
        hidden: bool,
        /// How large the place for it is.
        area: Rect,
        scale: f32,
        /// When the view was asked for or allowed, until it is seen.
        since: Option<Instant>,
        said: Option<Standing>,
        painted: bool,
    }

    impl Room {
        fn ask(&mut self, view: &str, about: Topic) {
            // The one that is there ends first: a new one is a new question.
            self.view = None;
            self.said = None;
            self.hidden = false;
            self.since = Some(Instant::now());
            self.view = Some(self.borrower.ask(&self.lender, view, about));
            self.say();
        }

        fn pair(&mut self) {
            let pairing = self.borrower.pair(&self.lender, Duration::from_secs(60));
            self.pairing = Some(pairing);
        }

        fn agree(&mut self, yes: bool) {
            if let Some(pairing) = &mut self.pairing {
                pairing.agree(yes);
            }
        }

        /// Says how the view stands, when that is new.
        fn say(&mut self) {
            let standing = self.view.as_ref().map(View::standing);
            if self.said.as_ref() == standing {
                return;
            }
            match standing {
                None => {}
                Some(Standing::Calls) => println!("calls"),
                Some(Standing::Asks) => println!("asks"),
                Some(Standing::Shows) => {
                    if self.said == Some(Standing::Asks) {
                        self.since = Some(Instant::now());
                    }
                    println!("shows");
                }
                Some(Standing::Covered) => println!("covered"),
                Some(Standing::Late) => println!("late"),
                Some(Standing::Ended(why)) => println!("ended {why:?}"),
                Some(other) => println!("{other:?}"),
            }
            self.said = standing.cloned();
        }

        fn told(&mut self, line: &str) -> Option<()> {
            let words: Vec<&str> = line.split_whitespace().collect();
            match *words.first()? {
                "pair" => self.pair(),
                "agree" => self.agree(words.get(1) == Some(&"yes")),
                "ask" => {
                    let about = words.get(2).map_or(Topic::Nothing, |folder| {
                        Topic::Folder(PathBuf::from(folder))
                    });
                    self.ask(words.get(1)?, about);
                }
                "give" => self.view = None,
                // Asked for ahead, as somebody might who sees the pointer come near, and shown by the next command.
                "prepare" => {
                    self.ask(words.get(1)?, Topic::Nothing);
                    self.hidden = true;
                    let (area, scale) = (self.area, self.scale);
                    self.view.as_mut()?.prepare((area.w, area.h), scale);
                }
                "show" => {
                    self.hidden = false;
                    self.since = Some(Instant::now());
                }
                "clipboard" => println!("clipboard {:?}", clipboard::read()),
                "copy" => println!("copied {}", clipboard::write(words.get(1)?)),
                _ => return None,
            }
            Some(())
        }
    }

    fn button(s: &mut Scene<Action>, area: Rect, text: &str, action: Action) {
        let over = s.feedback.hovered == Some(action);
        s.quad(area, 6., if over { 0x1f5a44 } else { 0x2f6a54 });
        s.label(area.x + 10., area.y + 5., 14., false, 0xffffff, text);
        s.control(area, action);
        s.cursor(area, Cursor::Pointer);
    }

    impl Render for Room {
        type Action = Action;
        fn renderer_changed(&mut self, status: RendererStatus) {
            println!("renderer {:?}", status.active);
        }
        fn mounted(&mut self, redraw: Redraw) {
            self.borrower.mounted(redraw.clone());
            let (send, lines) = channel();
            self.lines = lines;
            println!("open");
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
            let mut changed = false;
            while let Ok(line) = self.lines.try_recv() {
                changed = true;
                if self.told(&line).is_none() {
                    println!("refused {line:?}");
                }
            }
            if let Some(pairing) = &mut self.pairing
                && pairing.woken()
            {
                changed = true;
                match pairing.meeting() {
                    Meeting::Meets(other) => {
                        let program = other.program.unwrap_or_default();
                        let digits = other.digits.to_string().replace(' ', "");
                        println!("meets {} {digits} {}", other.says.name, program.display());
                        if let Some(friend) = other.replaces {
                            println!("replaces {friend}");
                        }
                    }
                    Meeting::Paired(friend) => println!("paired {friend}"),
                    Meeting::Unpaired(why) => println!("unpaired {why:?}"),
                    Meeting::Calls => {}
                }
            }
            changed |= self.view.as_mut().is_some_and(View::woken);
            self.say();
            if changed {
                Changed::All
            } else {
                Changed::Nothing
            }
        }
        fn event(&mut self, on: Action, event: Event) -> bool {
            match (on, event) {
                (Action::View, event) => {
                    return self.view.as_mut().is_some_and(|view| view.event(&event));
                }
                (Action::Pair, Event::Press) => self.pair(),
                (Action::Agree(yes), Event::Press) => self.agree(yes),
                (Action::Ask, Event::Press) => self.ask("board", Topic::Nothing),
                (Action::GiveBack, Event::Press) => self.view = None,
                _ => return false,
            }
            true
        }
        fn editor(&mut self) -> Option<(Action, &mut Editor)> {
            Some((Action::View, self.view.as_mut()?.editor()?))
        }
        fn key(&mut self, stroke: &Keystroke) -> bool {
            self.view.as_mut().is_some_and(|view| view.key(stroke))
        }
        fn key_up(&mut self, stroke: &Keystroke) -> bool {
            self.view.as_mut().is_some_and(|view| view.key_up(stroke))
        }
        fn modifiers_changed(&mut self, modifiers: Modifiers) -> bool {
            if let Some(view) = &mut self.view {
                view.modifiers_changed(modifiers);
            }
            false
        }
        fn focus_changed(&mut self, focused: bool) -> bool {
            if let Some(view) = &mut self.view {
                view.focus_changed(focused);
            }
            false
        }
        fn observe_press(&mut self, _: Pointer, point: (f32, f32), _: Duration) -> bool {
            if let Some(view) = &mut self.view {
                view.observe_press(point);
            }
            false
        }
        fn render(&mut self, s: &mut Scene<Action>, r: Rect) -> Option<Duration> {
            s.quad(r, 0., 0x2b3a4a);
            let strip = Rect::new(r.x, r.y, r.w, STRIP);
            s.quad(strip, 0., 0x2a7a5a);
            s.window_drag(strip);
            let right = |width: f32| Rect::new(r.w - width - 8., 4., width, 28.);
            let known = self.borrower.friends().by_id(&self.lender);
            let says = |s: &mut Scene<Action>, text: &str| {
                s.label(12., 9., 14., false, 0xffffff, text);
            };
            let meeting = self.pairing.as_ref().map(Pairing::meeting);
            if let Some(Meeting::Meets(other)) = meeting {
                let instead = other
                    .replaces
                    .map_or_else(String::new, |friend| format!(", in the place of {friend},"));
                says(
                    s,
                    &format!("{}{instead} shows {}?", other.says.name, other.digits),
                );
                button(s, right(50.), "Yes", Action::Agree(true));
                let beside = right(108.);
                button(
                    s,
                    Rect::new(beside.x, beside.y, 50., 28.),
                    "No",
                    Action::Agree(false),
                );
            } else if let Some(view) = self.view.as_ref().filter(|_| !self.hidden) {
                let whose = view
                    .friend()
                    .map_or("Nobody", |friend| friend.name.as_str());
                let how = match view.standing() {
                    Standing::Calls => "is called".to_owned(),
                    Standing::Asks => "asks its person".to_owned(),
                    Standing::Shows => format!("shows: {}", view.title()),
                    Standing::Covered => "is covered: go on there".to_owned(),
                    Standing::Late => "does not answer".to_owned(),
                    other => format!("{other:?}"),
                };
                says(s, &format!("{whose} {how}"));
                button(s, right(90.), "Give back", Action::GiveBack);
            } else if let Some(friend) = known {
                says(s, &format!("Paired with {friend}"));
                button(s, right(120.), "Ask for board", Action::Ask);
            } else {
                says(s, "Knows nobody");
                button(s, right(60.), "Pair", Action::Pair);
            }
            self.area = Rect::new(r.x, r.y + STRIP, r.w, r.h - STRIP);
            self.scale = s.system_scale;
            self.painted = false;
            if let Some(view) = self.view.as_mut().filter(|_| !self.hidden) {
                view.paint(s, self.area, Action::View);
                self.painted = view.has_picture();
            }
            self.say();
            None
        }
        fn frame_finished(&mut self) {
            if self.painted
                && let Some(since) = self.since.take()
            {
                println!("seen {:.2}", since.elapsed().as_secs_f64() * 1000.);
            }
        }
    }

    pub fn main() -> Result<(), String> {
        let mut options = WindowOptions::new("Room")
            .app_id("dev.xen.Room")
            .size(420., 300.)
            .decorations(false);
        let state = std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from);
        let mut keep = state.join(".local/state/xen-lend/borrower");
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
            id: Id::new("dev.xen.room").ok_or("the identity")?,
            name: Name::new("Room").ok_or("the name")?,
        };
        let friends = Friends::open(own, InFile::new(keep)).map_err(|why| why.to_string())?;
        let mut borrower = Borrower::new(friends);
        if let Some(directory) = at {
            borrower = borrower.at(directory);
        }
        run_with_options(
            options,
            Room {
                lines: channel().1,
                borrower,
                lender: Id::new("dev.xen.board").ok_or("the identity")?,
                pairing: None,
                view: None,
                hidden: false,
                area: Rect::default(),
                scale: 1.,
                since: None,
                said: None,
                painted: false,
            },
        )
    }
}
