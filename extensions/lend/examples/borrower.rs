//! Shows what other applications lend: `cargo run -p xen-lend --example borrower [metal|vulkan|gl|software]`.
//!
//! It knows none of them: whoever waits to be paired is found, and a friend says what it lends. Start `lender` first and
//! see there what the two do. With `--starts` a friend that does not run is started.
//!
//! The view is what is in a window of this application. That one stands in another, below a strip that says whose view it
//! is and how it stands, and that other one is taken by its strip and carried to where it is wanted: into the page,
//! against any side of the window with the page, or away from it, on its own. It is one loan wherever it stands, and
//! nobody is asked again. *Clone* opens one more window that shows the same view, and it is used in both.
//!
//! `--keep FILE`, `--at DIRECTORY` and the commands on standard input are those of `lender`. With `--name NAME` it is
//! another application, that has its own friends and a strip of another colour.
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
        Along, Around, Backend, Carry, CarryEnd, CarryPhase, Changed, Cursor, DragOffer, DragPhase,
        Event, Rect, Redraw, Render, Renderer, RendererStatus, Scene, Side, WindowCommand,
        WindowOptions, WindowState, Windows, clipboard, run_with_options,
    };
    use xen_lend::{
        Borrower, Friends, Id, InFile, Introduction, Meeting, Name, Pairing, Standing, Topic, View,
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Action {
        /// The window with the view, the one that has it below a strip, and one more that shows the view.
        View,
        Frame,
        Clone,
        /// The strip, and the page that takes what is carried by it.
        Strip,
        Page,
        /// Looks for somebody to be paired with, by the place in what was found, and says whether it is the right one.
        Look,
        Pair(usize),
        Agree(bool),
        /// Asks for a view: whose, and which, by their places in what is known.
        Ask(usize, usize),
        GiveBack,
    }

    /// Where the window with the strip stands.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Place {
        /// In the page, there.
        Inside(Rect),
        /// Against the window with the page.
        Beside(Rect),
        Apart,
    }

    const STRIP: f32 = 36.;
    /// How large the window with the strip opens.
    const SIZE: (f32, f32) = (420., 300.);
    /// The page as it is at first, below a strip of its own.
    const PAGE: Rect = Rect::new(0., STRIP, SIZE.0, SIZE.1);
    /// How near to a side of the window something is put against it, and how near two ends meet.
    const SIDE: f32 = 40.;
    const NEAR: f32 = 16.;
    const GROUND: u32 = 0x2b3a4a;

    impl Place {
        /// The strip in this place: a picture of the screen tells them apart.
        fn strip(self) -> u32 {
            match self {
                Self::Inside(_) => 0x6a7a2a,
                Self::Beside(_) => 0x2a5a8a,
                Self::Apart => 0x8a5a2a,
            }
        }
    }

    fn button(s: &mut Scene<Action>, area: Rect, text: &str, action: Action) {
        let over = s.feedback.hovered == Some(action);
        s.quad(area, 6., if over { 0x1f5a44 } else { 0x2f6a54 });
        s.label(area.x + 10., area.y + 5., 14., false, 0xffffff, text);
        s.control(area, action);
        s.cursor(area, Cursor::Pointer);
    }

    struct Room {
        /// What it is called, and the colour of its strip.
        name: Name,
        colour: u32,
        lines: Receiver<String>,
        borrower: Borrower,
        /// Who waits to be paired, while somebody looks.
        found: Option<Vec<Introduction>>,
        pairing: Option<Pairing>,
        view: Option<View<Action>>,
        /// It is asked for ahead, and not shown yet.
        hidden: bool,
        place: Place,
        /// Where it stood before somebody took it by its strip, while it is carried.
        from: Option<Place>,
        carry: Option<Carry>,
        clone: bool,
        /// The window at hand, and the size of the one with the page.
        at: Option<Action>,
        size: (f32, f32),
        scale: f32,
        /// When the view was asked for or allowed, until it is seen.
        since: Option<Instant>,
        /// What was said of it last, and what its window is to be called.
        said: Option<Standing>,
        about: Topic,
        title: String,
        untitled: bool,
    }

    impl Room {
        fn ask(&mut self, lender: &Id, view: &str, about: Topic) {
            // The one that is there ends first: a new one is a new question.
            self.view = None;
            self.said = None;
            self.hidden = false;
            self.since = Some(Instant::now());
            let mut view = self.borrower.ask(lender, view, about, Action::View);
            view.set_around(Some(Around {
                ground: GROUND,
                ink: 0xffffff,
                accent: self.place.strip(),
            }));
            self.about = view.about().clone();
            self.title.clear();
            self.untitled = true;
            self.view = Some(view);
            self.say();
        }

        /// The first friend that lends something by this name.
        fn lends(&self, name: &str) -> Option<Id> {
            let friends = self.borrower.friends().all().into_iter();
            let mut lend = friends.filter(|one| one.offers.iter().any(|two| two.name() == name));
            let lends = lend.next().map(|friend| friend.id);
            if lends.is_none() {
                println!("nobody lends {name}");
            }
            lends
        }

        fn pair(&mut self, with: &Id) {
            self.found = None;
            self.pairing = Some(self.borrower.pair(with, Duration::from_secs(60)));
        }

        fn agree(&mut self, yes: bool) {
            if let Some(pairing) = &mut self.pairing {
                pairing.agree(yes);
            }
        }

        fn put(&mut self, place: Place) {
            self.place = place;
            println!("place {place:?}");
        }

        /// Somebody takes the window with the view by its strip: it comes out from wherever it stands.
        fn take(&mut self) -> bool {
            let takes = self.from.is_none();
            if takes {
                self.from = Some(std::mem::replace(&mut self.place, Place::Apart));
                self.carry = Some(Carry::window());
            }
            takes
        }

        /// It is carried over the window with the page, at this point, or left it. It stands there as long as it is held.
        fn hold(&mut self, phase: CarryPhase, (x, y): (f32, f32)) -> bool {
            if self.from.is_none() {
                return false;
            }
            let window = Rect::new(0., 0., self.size.0, self.size.1);
            let bounds = Rect::new(x - SIZE.0 / 2., y - STRIP / 2., SIZE.0, SIZE.1);
            let sides = [
                (Side::Left, x),
                (Side::Top, y),
                (Side::Right, window.w - x),
                (Side::Bottom, window.h - y),
            ];
            let near = sides.into_iter().min_by(|a, b| a.1.total_cmp(&b.1));
            self.place = match near.filter(|(_, far)| *far < SIDE) {
                _ if phase == CarryPhase::Leave => Place::Apart,
                Some((side, _)) => Place::Beside(bounds.beside(window, side, Along::Snapped(NEAR))),
                None => Place::Inside(bounds),
            };
            true
        }

        /// Says what is new of the view.
        fn say(&mut self) {
            let Some(view) = &mut self.view else { return };
            if view.about() != &self.about {
                self.about = view.about().clone();
                println!("about {}", self.about);
            }
            if view.title() != self.title {
                view.title().clone_into(&mut self.title);
                self.untitled = true;
                println!("title {}", self.title);
            }
            if let Some(chosen) = view.chosen() {
                println!("chosen {chosen}");
            }
            if view.wants_attention() {
                println!("attention");
            }
            let standing = view.standing();
            if self.said.as_ref() == Some(standing) {
                return;
            }
            match standing {
                Standing::Calls => println!("calls"),
                Standing::Asks => println!("asks"),
                Standing::Shows => {
                    if self.said == Some(Standing::Asks) {
                        self.since = Some(Instant::now());
                    }
                    println!("shows");
                }
                Standing::Covered => println!("covered"),
                Standing::Late => println!("late"),
                Standing::Ended(why) => println!("ended {why:?}"),
                other => println!("{other:?}"),
            }
            self.said = Some(standing.clone());
        }

        fn told(&mut self, line: &str) -> Option<()> {
            let words: Vec<&str> = line.split_whitespace().collect();
            let folder = |at: usize| Some(Topic::Folder(PathBuf::from(words.get(at)?)));
            match *words.first()? {
                "pair" => {
                    let waits = self.borrower.waiting().into_iter().next()?;
                    self.pair(&waits.id);
                }
                "agree" => self.agree(words.get(1) == Some(&"yes")),
                "ask" => {
                    let view = words.get(1)?;
                    if let Some(lender) = self.lends(view) {
                        self.ask(&lender, view, folder(2).unwrap_or_default());
                    }
                }
                "turn" => println!("turns {}", self.view.as_mut()?.turn(&folder(1)?)),
                "give" => self.view = None,
                // Asked for ahead, as somebody might who sees the pointer come near, and shown by the next command.
                "prepare" => {
                    let view = words.get(1)?;
                    let lender = self.lends(view)?;
                    self.ask(&lender, view, Topic::Nothing);
                    self.hidden = true;
                    let size = (SIZE.0, SIZE.1 - STRIP);
                    self.view.as_mut()?.prepare(size, self.scale);
                }
                "show" => {
                    self.hidden = false;
                    self.since = Some(Instant::now());
                }
                "place" => self.put(match *words.get(1)? {
                    "inside" => Place::Inside(PAGE),
                    "beside" => {
                        let window = Rect::new(0., 0., self.size.0, self.size.1);
                        Place::Beside(PAGE.beside(window, Side::Bottom, Along::Snapped(NEAR)))
                    }
                    "apart" => Place::Apart,
                    _ => return None,
                }),
                "clone" => self.clone = words.get(1) == Some(&"on"),
                "refresh" => self.borrower.refresh(),
                "offers" => {
                    for friend in self.borrower.friends().all() {
                        let offers = friend.offers.iter().map(|one| one.name());
                        println!("offers {friend}: {}", offers.collect::<Vec<_>>().join(" "));
                    }
                }
                "clipboard" => println!("clipboard {:?}", clipboard::read()),
                "copy" => println!("copied {}", clipboard::write(words.get(1)?)),
                _ => return None,
            }
            Some(())
        }

        /// The strip above the view: whose it is and how it stands. Nobody types a password into what is nobody's.
        fn show(&self, s: &mut Scene<Action>, r: Rect) {
            let Some(view) = &self.view else { return };
            let strip = Rect::new(r.x, r.y, r.w, STRIP);
            s.quad(r, 0., GROUND);
            s.quad(strip, 0., self.place.strip());
            let friend = view
                .friend()
                .map_or("Nobody", |friend| friend.name.as_str());
            let how = match view.standing() {
                Standing::Calls => "is called".to_owned(),
                Standing::Asks => "asks its person".to_owned(),
                Standing::Shows if view.wants_attention() => "wants to be looked at".to_owned(),
                Standing::Shows => format!("shows: {}", view.title()),
                Standing::Covered => "is covered: go on there".to_owned(),
                Standing::Late => "does not answer".to_owned(),
                other => format!("{other:?}"),
            };
            let room = Rect::new(strip.x + 12., strip.y, strip.w - 190., strip.h);
            s.clip(room, |s| {
                let says = format!("{friend} {how}");
                s.label(room.x, room.y + 9., 14., false, 0xffffff, &says);
            });
            s.control_with_drag(strip, Action::Strip, DragOffer::Any);
            let right = strip.x + strip.w;
            let clone = Rect::new(right - 166., strip.y + 4., 60., 28.);
            button(s, clone, "Clone", Action::Clone);
            let back = Rect::new(right - 98., strip.y + 4., 90., 28.);
            button(s, back, "Give back", Action::GiveBack);
            let below = Rect::new(r.x, r.y + STRIP, r.w, r.h - STRIP);
            s.window(Action::View, below);
        }

        /// What can be done while there is no view: whom to be paired with, and what each friend lends.
        fn choose(&mut self, s: &mut Scene<Action>, page: Rect) -> Option<Duration> {
            let row = |at: usize| Rect::new(60., page.y + 12. + 38. * at as f32, 300., 30.);
            if let Some(found) = &mut self.found {
                *found = self.borrower.waiting();
                if found.is_empty() {
                    let area = row(0);
                    let says = "Say in the other application that it may be paired";
                    s.label(area.x, area.y + 5., 14., false, 0xffffff, says);
                }
                for (at, one) in found.iter().enumerate() {
                    let text = format!("Pair with {}", one.name);
                    button(s, row(at), &text, Action::Pair(at));
                }
                // Nothing tells when somebody comes.
                return Some(Duration::from_millis(300));
            }
            let mut rows = 0;
            for (whose, friend) in self.borrower.friends().all().iter().enumerate() {
                for (which, offer) in friend.offers.iter().enumerate() {
                    let text = format!("{} of {friend}", offer.title());
                    button(s, row(rows), &text, Action::Ask(whose, which));
                    rows += 1;
                }
            }
            None
        }
    }

    impl Render for Room {
        type Action = Action;
        fn renderer_changed(&mut self, status: RendererStatus) {
            println!("renderer {:?}", status.active);
        }
        fn mounted(&mut self, redraw: Redraw) {
            self.borrower.mounted(redraw.clone());
            self.borrower.refresh();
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
            while let Ok(line) = self.lines.try_recv() {
                if self.told(&line).is_none() {
                    println!("refused {line:?}");
                }
            }
            if let Some(pairing) = &mut self.pairing
                && pairing.woken()
            {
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
            if self.view.as_mut().is_some_and(View::news) {
                self.say();
            }
            Changed::All
        }
        fn windows(&self, windows: &mut Windows<Action>) {
            if self.view.is_none() || self.hidden {
                return;
            }
            windows.inside(Action::View);
            let framed = |title| {
                let options = WindowOptions::new(title).app_id("dev.xen.Room");
                options.size(SIZE.0, SIZE.1).decorations(false)
            };
            let frame = || framed("View");
            match self.place {
                Place::Inside(_) => windows.inside(Action::Frame),
                Place::Beside(bounds) => windows.attached(Action::Frame, None, bounds, frame),
                Place::Apart => windows.show(Action::Frame, frame),
            }
            if self.clone {
                windows.show(Action::Clone, || framed("Clone"));
            }
        }
        fn in_window(&mut self, window: Option<Action>) {
            self.at = window;
        }
        fn content(&mut self, window: Option<Action>) -> Option<&mut dyn Render<Action = Action>> {
            (window == Some(Action::View)).then_some(self.view.as_mut()? as _)
        }
        fn window_changed(&mut self, state: &WindowState) -> bool {
            if self.at.is_none() {
                self.size = state.size;
            }
            false
        }
        fn window_asked(&mut self, command: WindowCommand) -> bool {
            println!("asked {command:?}");
            command == WindowCommand::Drag && self.take()
        }
        fn close_asked(&mut self) -> bool {
            match self.at {
                Some(Action::Frame) => self.view = None,
                Some(Action::Clone) => self.clone = false,
                _ => {}
            }
            true
        }
        fn take_window_title(&mut self) -> Option<String> {
            let named = self.at == Some(Action::Frame) && std::mem::take(&mut self.untitled);
            let friend = self.view.as_ref()?.friend()?;
            named.then(|| format!("{friend}: {}", self.title))
        }
        fn take_carry(&mut self) -> Option<Carry> {
            self.carry.take()
        }
        fn carried_window(&self) -> Option<Action> {
            let held = self.from.is_some() && self.place == Place::Apart;
            held.then_some(Action::Frame)
        }
        fn render_carried(&mut self, s: &mut Scene<Action>, r: Rect) -> Option<Duration> {
            // Where no window can stand under the pointer, this does.
            s.quad(r, 0., Place::Apart.strip());
            None
        }
        fn carry_ended(&mut self, end: CarryEnd) -> bool {
            let from = self.from.take();
            let back = from.filter(|_| end == CarryEnd::Cancelled);
            self.put(back.unwrap_or(self.place));
            true
        }
        fn event(&mut self, on: Action, event: Event) -> bool {
            match (on, event) {
                (Action::Strip, Event::Drag(drag)) => {
                    return drag.phase == DragPhase::Start && self.take();
                }
                (Action::Page, Event::Carry { phase, point }) => return self.hold(phase, point),
                (Action::Look, Event::Press) => {
                    let looks = self.found.is_none();
                    self.found = looks.then(Vec::new);
                }
                (Action::Pair(at), Event::Press) => {
                    let found = self.found.take().unwrap_or_default();
                    if let Some(one) = found.get(at) {
                        self.pair(&one.id);
                    }
                }
                (Action::Agree(yes), Event::Press) => self.agree(yes),
                (Action::Ask(whose, which), Event::Press) => {
                    let friends = self.borrower.friends().all();
                    let friend = friends.get(whose);
                    if let Some((friend, offer)) =
                        friend.and_then(|one| Some((one, one.offers.get(which)?)))
                    {
                        self.ask(&friend.id, offer.name(), Topic::Nothing);
                    }
                }
                (Action::Clone, Event::Press) => self.clone = !self.clone,
                (Action::GiveBack, Event::Press) => self.view = None,
                _ => return false,
            }
            true
        }
        fn render(&mut self, s: &mut Scene<Action>, r: Rect) -> Option<Duration> {
            match self.at {
                Some(Action::Frame) => {
                    self.show(s, r);
                    return None;
                }
                Some(_) => {}
                None => self.scale = s.system_scale,
            }
            let strip = Rect::new(r.x, r.y, r.w, STRIP);
            let page = Rect::new(r.x, r.y + STRIP, r.w, r.h - STRIP);
            s.quad(r, 0., GROUND);
            s.window_drag(strip);
            if self.at.is_some() {
                s.quad(strip, 0., 0x7a2a6a);
                s.label(12., 9., 14., false, 0xffffff, "The same once more");
                s.mirror(Action::View, page);
                return None;
            }
            s.quad(strip, 0., self.colour);
            s.on_carry(r, Action::Page);
            let right = |at: f32, width: f32| Rect::new(r.w - at - width, 4., width, 28.);
            let says = |s: &mut Scene<Action>, text: &str| {
                s.label(12., 9., 14., false, 0xffffff, text);
            };
            let meeting = self.pairing.as_ref().map(Pairing::meeting);
            if let Some(Meeting::Meets(other)) = meeting {
                let instead = other.replaces;
                let instead = instead.map(|friend| format!(", in the place of {friend},"));
                let instead = instead.unwrap_or_default();
                let text = format!("{}{instead} shows {}?", other.says.name, other.digits);
                says(s, &text);
                button(s, right(8., 50.), "Yes", Action::Agree(true));
                button(s, right(66., 50.), "No", Action::Agree(false));
                return None;
            }
            if self.view.is_none() || self.hidden {
                says(s, self.name.as_str());
                button(s, right(8., 60.), "Pair", Action::Look);
                return self.choose(s, page);
            }
            says(s, "Take it by its strip");
            if let Place::Inside(bounds) = self.place {
                s.clip(page, |s| s.window(Action::Frame, bounds));
            }
            None
        }
        fn frame_finished(&mut self) {
            if self.view.as_ref().is_some_and(View::has_picture)
                && !self.hidden
                && let Some(since) = self.since.take()
            {
                println!("seen {:.2}", since.elapsed().as_secs_f64() * 1000.);
            }
        }
    }

    pub fn main() -> Result<(), String> {
        let mut renderer = Renderer::Auto;
        let mut name = "Room".to_owned();
        let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
        let state = state.or_else(|| Some(std::env::home_dir()?.join(".local/state")));
        let (mut keep, mut at, mut starts) = (None, None, false);
        let mut arguments = std::env::args().skip(1);
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "--starts" => starts = true,
                "--name" => name = arguments.next().ok_or("--name NAME")?,
                "--keep" => keep = Some(arguments.next().ok_or("--keep FILE")?.into()),
                "--at" => at = Some(arguments.next().ok_or("--at DIRECTORY")?),
                backend => renderer = Renderer::Exact(Backend::from_name(backend)?),
            }
        }
        let own = Introduction {
            id: Id::new(&format!("dev.xen.{}", name.to_lowercase())).ok_or("the identity")?,
            name: Name::new(&name).ok_or("the name")?,
        };
        let colour = if name == "Room" { 0x2a7a5a } else { 0x7a2a2a };
        let options = WindowOptions::new(&name)
            .app_id(own.id.as_str())
            .size(SIZE.0, STRIP + SIZE.1)
            .decorations(false)
            .renderer(renderer);
        let kept = || state.unwrap_or_default().join("xen-lend").join(&name);
        let keep: PathBuf = keep.unwrap_or_else(kept);
        let name = own.name.clone();
        let friends = Friends::open(own, InFile::new(keep)).map_err(|why| why.to_string())?;
        let mut borrower = Borrower::new(friends);
        if let Some(directory) = at {
            borrower = borrower.at(directory);
        }
        if starts {
            borrower = borrower.starts();
        }
        run_with_options(
            options,
            Room {
                name,
                colour,
                lines: channel().1,
                borrower,
                found: None,
                pairing: None,
                view: None,
                hidden: false,
                place: Place::Inside(PAGE),
                from: None,
                carry: None,
                clone: false,
                at: None,
                size: (SIZE.0, STRIP + SIZE.1),
                scale: 1.,
                since: None,
                said: None,
                about: Topic::Nothing,
                title: String::new(),
                untitled: false,
            },
        )
    }
}
