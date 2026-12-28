//! A borrowed view, as what is in a window of the application.
use crate::{
    Friend, Limits, Rights, Topic,
    borrower::{Borrowing, Desk, Ended, Stage, look, said},
    outlet::is_from_elsewhere,
    picture::Shown,
    wire::{Reason, ToLender},
};
use std::{
    collections::VecDeque,
    fmt,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use xen::{
    Act, Around, ButtonPhase, Changed, Description, Did, DragPhase, Editor, Event, FileHover,
    GesturePhase, HoverPhase, Input, InputKind, Keystroke, Modifiers, OutletView, OwnedKey,
    Pointer, PointerButton, Rect, Render, Role, Scene, WindowCommand, WindowState, clipboard,
};

/// How a borrowed view stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Standing {
    /// The other application is called, or [started](crate::Borrower::starts) first. One that runs answers within a few
    /// thousandths of a second.
    #[default]
    Calls,
    /// Its person is asked, over there.
    Asks,
    /// It is lent. Its first picture comes with the next frame that shows it.
    Shows,
    /// It is lent, and covered over there: a password is typed, or nobody is to see it. It cannot be seen or used
    /// until the person uncovers it.
    Covered,
    /// It is lent, and the other application did not answer for a while what was done here. The last picture stays for
    /// as long as it may be drawn at the scale the view has, see [`View::has_picture`].
    Late,
    /// It is not shown, and will not be unless it is asked for again.
    Ended(Ended),
}

/// A view of another application. Dropping it gives the view back.
///
/// It is what is [in a window](Render::content) of the application, which stands wherever the application wants it and
/// goes from place to place as any other: on its own, attached to another window, inside a page or a panel, over it, and
/// [mirrored](Scene::mirror) in further places. The view neither knows nor cares. It paints what the lender composed, and
/// has the pointer, the keyboard, the input method, files and the clipboard for it.
///
/// ```ignore
/// self.view = Some(self.borrower.ask(&id, "terminal", Topic::Folder(here), Action::View));
///
/// fn windows(&self, windows: &mut Windows<Action>) {
///     windows.inside(Action::View);                    // or attached, or on its own
/// }
/// fn content(&mut self, window: Option<Action>) -> Option<&mut dyn Render<Action = Action>> {
///     (window == Some(Action::View)).then_some(self.view.as_mut()? as _)
/// }
/// ```
///
/// What is around it is the application's: the name of the [friend](Self::friend) whose view it is, which a person has to
/// know before they type a password into it, and what to show while it [stands](Self::standing) otherwise. Where it has
/// nothing to show it paints nothing, and what lies under the window is seen. [`news`](Self::news) says when any of that
/// changed. The title of its window is the name of the friend and [what the view calls itself](Self::title).
///
/// Three things are left to the application. The view tells nobody of what is carried over it
/// ([`Event::Carry`](xen::Event::Carry)): the application, which knows what it carries, is told, and gives the view what
/// it wants to with [`files_dropped`](Render::files_dropped) and [`pasted`](Render::pasted). Whatever the view asks of
/// its window ([`WindowCommand`]) goes the way of every window: to the desktop, or to
/// [`window_asked`](Render::window_asked). And a stroke the application wants for itself in every window it takes in its
/// own [`key`](Render::key).
///
/// What another application does in a window this one lends never reaches the view, and it paints nothing where somebody
/// else can see it: the person agreed that this application shows and uses it, and nobody else.
pub struct View<A> {
    id: A,
    desk: Arc<Desk>,
    loan: Arc<Borrowing>,
    friend: Option<Friend>,
    /// What the application was told.
    standing: Standing,
    rights: Rights,
    title: String,
    about: Topic,
    chosen: Option<Topic>,
    attention: bool,
    shown: Option<Shown>,
    /// It is something that no frame showed yet, and something besides the picture that the application did not ask for.
    fresh: bool,
    news: bool,
    /// How large it is in the scene, and how many system logical units one of the scene's is.
    area: Rect,
    zoom: f32,
    /// The picture that was painted last, zero if the last frame had none, and the one it was said for that another may
    /// come.
    painted: u32,
    wanted: Option<u32>,
    /// How the view was seen when somebody looked last whether the picture may be drawn there, and whether it may.
    fits: Option<(OutletView, bool)>,
    /// Whether its window has the keyboard, and whether the lender knows.
    keyboard: bool,
    focused: bool,
    /// The modifiers the lender was told of.
    modifiers: Option<Modifiers>,
    /// What an input method writes, on its way, and the field that is written in there. After another field began, for so
    /// many frames there is none here: that ends what the input method was at.
    editor: Editor,
    composes: bool,
    field: u32,
    between: u8,
    /// The mouse is over it, and how many of its buttons went down on it and are not up yet.
    over: bool,
    held: usize,
    /// Files are held over it, since the thing with this number.
    files: Option<u32>,
    /// Where a gesture of two contacts is.
    pinched: f32,
    turned: f32,
    /// The number of the last thing done here, and the last of them that is still worth an answer.
    done: u32,
    owed: Option<u32>,
    /// What was answered last, and since when nothing was although something should be.
    answered: u32,
    since: Option<Instant>,
    /// When something was done to it last, and whether that gives no text any more: one that was pasted, or files.
    acted: Option<Instant>,
    pasted: bool,
    /// What it asks of its window, and the title it has for it.
    commands: VecDeque<WindowCommand>,
    titled: Option<String>,
}

impl<A> View<A> {
    pub(crate) fn new(
        desk: Arc<Desk>,
        loan: Arc<Borrowing>,
        friend: Option<Friend>,
        about: Topic,
        id: A,
    ) -> Self {
        let titled = friend.as_ref().map(|friend| friend.name.to_string());
        let mut view = Self {
            id,
            desk,
            loan,
            friend,
            standing: Standing::Calls,
            rights: Rights::default(),
            title: String::new(),
            about,
            chosen: None,
            attention: false,
            shown: None,
            fresh: false,
            news: false,
            area: Rect::default(),
            zoom: 1.,
            painted: 0,
            wanted: None,
            fits: None,
            keyboard: false,
            focused: false,
            modifiers: None,
            editor: Editor::new(InputKind::Direct, ""),
            composes: false,
            field: 0,
            between: 0,
            over: false,
            held: 0,
            files: None,
            pinched: 1.,
            turned: 0.,
            done: 0,
            owed: None,
            answered: 0,
            since: None,
            acted: None,
            pasted: false,
            commands: VecDeque::new(),
            titled,
        };
        // Nobody was asked if there is nobody.
        view.loan.now().word = true;
        view.hear();
        view
    }

    /// Whose view it is, as it was when it was asked for. `None` if nobody of that identity is a friend.
    pub fn friend(&self) -> Option<&Friend> {
        self.friend.as_ref()
    }

    /// How it stands, as of the last [`news`](Self::news) or frame.
    pub fn standing(&self) -> &Standing {
        &self.standing
    }

    /// Whether there is something of it to see, as of the last [`news`](Self::news) or frame. There is nothing before
    /// the first picture comes, while it is [covered](Standing::Covered), and where the last picture may not be drawn at
    /// the scale the view has by now.
    pub fn has_picture(&self) -> bool {
        let fits = self.fits.is_none_or(|(_, fits)| fits);
        self.shown.is_some() && self.standing != Standing::Covered && fits
    }

    /// What may be done with it now.
    pub fn rights(&self) -> Rights {
        self.rights
    }

    /// What the view calls itself, in the lender's words. Empty until it does.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// What it is about: what it was asked for, or what the lender [says](crate::Lender::about) by now. To ask for the
    /// same view again, after this application was started anew, ask for what this was then.
    pub fn about(&self) -> &Topic {
        &self.about
    }

    /// What the person [chose](crate::Lender::chose) in it, once: for a view that is there to choose something.
    pub fn chosen(&mut self) -> Option<Topic> {
        self.chosen.take()
    }

    /// Whether it wants the person's attention, for a mark on its tab. It does until its window has the keyboard.
    pub fn wants_attention(&self) -> bool {
        self.attention
    }

    /// Takes in what the lender said since, and returns whether anything is new that what is around the view may show:
    /// how it stands, its title, what it is about, what was chosen, whether it wants attention. Ask in the application's
    /// [`Render::woken`]. A new picture is none of that, and is composed for the window that has the view alone.
    pub fn news(&mut self) -> bool {
        self.hear();
        std::mem::take(&mut self.news)
    }

    /// Wants it to be about something else from now on, because the person did something here: went to another folder,
    /// picked another file. Nobody is asked anew, and nothing is lost of it. The lender decides whether it follows, and
    /// [`about`](Self::about) is another once it does. Returns whether the lender could be told: a view that is over, or
    /// something the other application allows no room for, is not.
    pub fn turn(&mut self, topic: &Topic) -> bool {
        let message = ToLender::Turn(topic.about());
        let mut now = self.loan.now();
        if matches!(now.stage, Stage::Ended(_)) {
            return false;
        }
        now.leads = Some(Instant::now() + self.desk.patience.acts);
        now.turns = None;
        if self.loan.limits.get().is_some() {
            return self.say(&message);
        }
        // What the lender allows is known with its first word. It is said then.
        let can = said(&self.desk.limits, &message).is_some();
        now.turns = can.then(|| topic.clone());
        can
    }

    /// Tells the lender the colours of what is around the view, for one that wants to look like a part of it. It may
    /// ignore them. Say so again when they change.
    pub fn set_around(&mut self, around: Option<Around>) {
        let mut now = self.loan.now();
        if now.around != around {
            now.around = around;
            // Before there is a line, it is said as soon as there is.
            self.say(&ToLender::Around(around));
        }
    }

    /// Has its first picture made for this place before a frame shows it: for a view that is about to be seen, as that
    /// of a tab the pointer is over. `size` is in system logical units and `scale` is how many pixels one has, as in
    /// [`Scene::system_scale`]. The frame that shows it first has it then, and a view that was not prepared is there one
    /// frame later. Nothing more is composed for it until it is seen.
    pub fn prepare(&mut self, size: (f32, f32), scale: f32) {
        self.look(Some(OutletView::new(size, scale)));
    }

    /// Takes in what the lender said since.
    fn hear(&mut self) {
        let mut now = self.loan.now();
        if self.answered != now.answered {
            self.answered = now.answered;
            // Whatever waits still, waits from now on.
            self.since = None;
        }
        let word = std::mem::take(&mut now.word);
        if !std::mem::take(&mut now.picture) && !word {
            return;
        }
        self.fresh = true;
        self.shown.clone_from(&now.shown);
        // What was found out is about the one before it.
        self.fits = None;
        if !word {
            return;
        }
        let standing = match &now.stage {
            Stage::Calls => Standing::Calls,
            Stage::Asks => Standing::Asks,
            Stage::Lent if now.covered => Standing::Covered,
            Stage::Lent => Standing::Shows,
            Stage::Ended(why) => Standing::Ended(why.clone()),
        };
        let about = now.about.as_ref().unwrap_or(&self.about);
        self.news |= (&standing, now.rights, &now.title, about)
            != (&self.standing, self.rights, &self.title, &self.about);
        if self.title != now.title {
            let name = self.friend.as_ref().map(|friend| &friend.name);
            // Whose it is comes first: a long title does not push it out of sight.
            self.titled = name.map(|name| format!("{name}: {}", now.title));
            self.title.clone_from(&now.title);
        }
        self.about = about.clone();
        (self.standing, self.rights) = (standing, now.rights);
        let (field, secret) = (now.field, now.field != 0 && now.field == now.secret);
        let (copied, selected) = (now.copied.take(), now.selected.take());
        let (chose, asks) = (now.chose.take(), std::mem::take(&mut now.asks));
        drop(now);
        if self.may_use() {
            self.tell_focus();
        } else {
            self.let_go();
        }
        if std::mem::replace(&mut self.field, field) != field && std::mem::take(&mut self.composes)
        {
            // What was not settled stays in the field that was left, and does not go on in the next.
            self.editor.drain();
            self.between = 2;
        }
        // The system of the person here is not to remember what they type into a password of the other application.
        self.editor.secret = secret;
        let acts = self.desk.patience.acts;
        let lately = self.acted.is_some_and(|acted| acted.elapsed() < acts);
        if lately {
            if let Some(text) = copied {
                clipboard::write(&text);
            }
            if let Some(text) = selected.filter(|_| clipboard::has_primary()) {
                clipboard::write_primary(&text);
            }
            if chose.is_some() {
                self.chosen = chose;
                self.news = true;
            }
        }
        for command in asks {
            self.asked(command, lately);
        }
    }

    /// Its window there asks this of whoever shows it. What takes something from the person here, or the pointer or the
    /// keyboard, has to follow from what they did in the view `lately`.
    fn asked(&mut self, command: WindowCommand, lately: bool) {
        match command {
            WindowCommand::Paste | WindowCommand::PastePrimary => {
                // Once for each thing that is done. It is told that there is nothing otherwise, and does not wait.
                let first = !std::mem::replace(&mut self.pasted, true);
                let gives = lately && first && self.rights.paste;
                let text = gives.then(|| match command {
                    WindowCommand::PastePrimary => clipboard::read_primary(),
                    _ => clipboard::read(),
                });
                // One that is too long is not cut: half of it is something else.
                if !self.say(&ToLender::Pasted(&text.flatten().unwrap_or_default())) {
                    self.say(&ToLender::Pasted(""));
                }
            }
            WindowCommand::Attention => self.call(),
            WindowCommand::Focus if !lately => self.call(),
            WindowCommand::Size(..) => self.want(command),
            _ if lately => self.want(command),
            _ => {}
        }
    }

    /// It wants to be looked at. Whoever types in it does.
    fn call(&mut self) {
        if !self.attention && !self.keyboard {
            self.attention = true;
            self.news = true;
            self.want(WindowCommand::Attention);
        }
    }

    /// Asks this of its window, in the place of what it asked of that kind before.
    fn want(&mut self, command: WindowCommand) {
        let kind = std::mem::discriminant(&command);
        self.commands
            .retain(|one| std::mem::discriminant(one) != kind);
        self.commands.push_back(command);
    }

    fn may_use(&self) -> bool {
        self.rights.act && matches!(self.standing, Standing::Shows | Standing::Late)
    }

    /// The lender holds nothing of what was done here any more: not the keyboard, no modifier, no button, no files.
    fn let_go(&mut self) {
        self.focused = false;
        self.modifiers = None;
        self.owed = None;
        self.since = None;
        self.over = false;
        self.held = 0;
        self.files = None;
        if std::mem::take(&mut self.composes) {
            self.editor.drain();
        }
    }

    /// What both sides allow, as far as it is known.
    fn limits(&self) -> &Limits {
        self.loan.limits.get().unwrap_or(&self.desk.limits)
    }

    /// Says something, once there is a line. What the lender does not allow is not said.
    fn say(&self, message: &ToLender<'_>) -> bool {
        let Some(line) = self.loan.line.get() else {
            return false;
        };
        // One that is over is found out by the thread that listens.
        said(self.limits(), message).is_some_and(|said| line.say(&said).is_ok())
    }

    /// Has the lender know how it is seen. A place larger than any that may be asked for shows nothing. One that is
    /// larger than the lender allows is asked for: the lender makes as much of it as it does.
    fn look(&mut self, view: Option<OutletView>) {
        let view = view.filter(|_| said(&self.desk.limits, &look(view)).is_some());
        if view.is_none() {
            // Whoever does not look holds nothing there.
            self.let_go();
        }
        let limits = &self.desk.limits;
        let mut now = self.loan.now();
        if now.look != view {
            now.look = view;
            // Before there is a line, it is said as soon as there is.
            if let (Some(line), Some(said)) = (self.loan.line.get(), said(limits, &look(view))) {
                if let Some(view) = view {
                    now.scales.tell(view);
                }
                let _ = line.say(&said);
                if std::mem::take(&mut now.opens) {
                    line.poke();
                }
            }
        }
    }

    /// Finds out whether the lender is late with an answer.
    fn wait<S: Copy>(&mut self, scene: &mut Scene<S>) {
        let waits = self.owed.is_some_and(|owed| owed != self.answered);
        let mut late = false;
        if waits {
            let since = *self.since.get_or_insert(scene.now());
            let waited = scene.now().saturating_duration_since(since);
            match self.desk.patience.late.checked_sub(waited) {
                Some(left) if !left.is_zero() => scene.request_frame_in(left),
                _ => late = true,
            }
        } else {
            self.owed = None;
            self.since = None;
        }
        self.loan.now().late = late;
        let standing = match self.standing {
            Standing::Shows if late => Standing::Late,
            Standing::Late if !late => Standing::Shows,
            _ => return,
        };
        self.standing = standing;
        self.tell();
    }

    /// Something is new that the application did not hear of from the lender.
    fn tell(&mut self) {
        self.news = true;
        self.desk.wake();
    }

    /// Something was done to it. Returns whether the lender could be told.
    fn act(&mut self, did: Did) -> bool {
        let number = self.done.wrapping_add(1);
        let act = Act {
            frame: self.painted.into(),
            did: near(did, self.limits()),
        };
        let told = self.say(&ToLender::Did { number, act });
        if told {
            self.done = number;
            self.owed = Some(number);
        }
        told
    }

    /// Somebody pressed or typed in it: what it asks for next follows from that.
    fn used(&mut self) {
        let now = Instant::now();
        self.acted = Some(now);
        self.pasted = false;
        self.loan.now().leads = Some(now + self.desk.patience.acts);
    }

    /// What comes next is done with these held.
    fn hold(&mut self, modifiers: Modifiers) {
        if self.modifiers != Some(modifiers) {
            self.modifiers = Some(modifiers);
            self.act(Did::Modifiers(modifiers));
        }
    }

    /// Has the lender know whether it has the keyboard, once it is seen.
    fn tell_focus(&mut self) {
        let focused = self.keyboard;
        let is_seen = || self.loan.now().look.is_some();
        if focused != self.focused && self.may_use() && !is_from_elsewhere() && is_seen() {
            self.focused = focused;
            // Whoever loses the keyboard forgets what was held.
            self.modifiers = None;
            self.act(Did::Focused(focused));
        }
    }

    /// Where a point of the scene is in it, in system logical units.
    fn point(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (x * self.zoom, y * self.zoom)
    }

    /// Two contacts of a screen are where no mouse is, and what they mean is looked for where a mouse would be.
    fn lead(&mut self, phase: GesturePhase, center: (f32, f32)) {
        if !self.over && matches!(phase, GesturePhase::Start | GesturePhase::Update) {
            let point = self.point(center);
            let pointer = Pointer::Mouse;
            self.act(Did::Moved { pointer, point });
        }
    }

    /// One finger. Whether it presses, scrolls or holds is found out by the lender.
    fn touch_one(&mut self, drag: &xen::Drag, may_use: bool) -> bool {
        // Drags are told in the units of the system, and everything else in those of the scene.
        let point = drag.point;
        let pointer = drag.pointer;
        let button = PointerButton::Primary;
        let did = match drag.phase {
            DragPhase::Start if !may_use => return false,
            DragPhase::Start => {
                self.used();
                Did::Button {
                    pointer,
                    button,
                    pressed: true,
                    point,
                }
            }
            DragPhase::Move => Did::Moved { pointer, point },
            DragPhase::End => Did::Button {
                pointer,
                button,
                pressed: false,
                point,
            },
            DragPhase::Cancel => Did::Left { pointer },
        };
        if may_use {
            self.act(did);
        }
        true
    }

    /// The input method wrote.
    fn write(&mut self) {
        let composing = self.editor.composing();
        let composing = composing.map(|range| self.editor.text()[range].to_owned());
        let did = match composing {
            Some(text) => {
                self.composes = true;
                Did::Composing(text)
            }
            None => {
                let text = self.editor.drain();
                let ended = std::mem::take(&mut self.composes);
                if text.is_empty() && !ended {
                    return;
                }
                if text.is_empty() {
                    Did::Composing(text)
                } else {
                    Did::Composed(text)
                }
            }
        };
        if self.may_use() {
            self.tell_focus();
            self.used();
            self.act(did);
        }
    }

    fn stroke(&mut self, stroke: &Keystroke<'_>, pressed: bool) {
        self.act(Did::Key {
            key: OwnedKey::from(stroke.key),
            text: stroke.text.map(str::to_owned),
            code: stroke.code,
            repeat: stroke.repeat,
            pressed,
        });
    }
}

impl<A: Copy + Eq> Render for View<A> {
    type Action = A;

    fn woken(&mut self) -> Changed<A> {
        self.hear();
        if self.fresh {
            Changed::All
        } else {
            Changed::Nothing
        }
    }

    /// Paints what the lender sent, and takes the pointer for it. The lender composes it for the size and the scale it
    /// has here, and hears of a change with this: nothing is composed for a view that no frame shows. The last picture
    /// stays until another one comes. One that was made for another scale is drawn as long as it asks for no more here
    /// than it [may](Limits), and is not from then on.
    fn render(&mut self, scene: &mut Scene<A>, bounds: Rect) -> Option<Duration> {
        let id = self.id;
        self.hear();
        self.fresh = false;
        self.area = Rect::default();
        if scene.off_desktop {
            return None;
        }
        // Its window may have had the keyboard, or lost it, before the view came there.
        let keyboard = scene.feedback.window_focused;
        if keyboard != self.keyboard {
            self.focus_changed(keyboard);
        }
        self.zoom = scene.ui_scale;
        let size = (bounds.w * self.zoom, bounds.h * self.zoom);
        let view = OutletView::new(size, scene.system_scale);
        let is_seen = size.0 > 0. && size.1 > 0.;
        self.look(is_seen.then_some(view));
        if !is_seen {
            return None;
        }
        self.tell_focus();
        self.area = bounds;
        // Whatever lies under it is not to be pressed through it.
        scene.hit(bounds, id);
        if self.may_use() {
            scene.on_buttons(bounds, id);
            scene.on_wheel(bounds, id);
            scene.on_hover(bounds, id);
            scene.on_gesture(bounds, id);
            if self.rights.paste {
                scene.on_carry(bounds, id);
            }
        }
        self.wait(scene);
        self.between = self.between.saturating_sub(1);
        if self.between > 0 {
            scene.request_frame_in(Duration::ZERO);
        }
        let shown = self.shown.clone()?;
        // The picture for the scale it was told of just now may never come. The one there is, is gone through once for
        // it, and not with every frame.
        let had = self.has_picture();
        let fits = match self.fits {
            Some((at, fits)) if at == view => fits,
            _ => shown.fits(&self.desk.limits, view),
        };
        self.fits = Some((view, fits));
        let has = self.has_picture();
        if has != had {
            // What was composed around it may stand for what there was to see.
            self.tell();
        }
        if has {
            let name = self
                .friend
                .as_ref()
                .map_or("", |friend| friend.name.as_str());
            let group = Description::new(Role::Group, bounds).name(name).target(id);
            scene.describe(group, |scene| {
                scene.clip(bounds, |scene| scene.paste(&shown.painting, bounds));
            });
            if self.may_use() {
                scene.cursor(bounds, shown.cursor);
                if self.keyboard
                    && let Some(caret) = shown.caret
                {
                    let unit = |length: f32| length / self.zoom;
                    let caret =
                        Rect::new(unit(caret.x), unit(caret.y), unit(caret.w), unit(caret.h));
                    self.editor.set_caret(within(caret, bounds));
                }
            }
        }
        let number = shown.number;
        self.painted = if has { number } else { 0 };
        if self.wanted != Some(number) {
            self.wanted = Some(number);
            self.loan.now().asked = true;
            self.say(&ToLender::Want { have: number });
        }
        None
    }

    fn event(&mut self, target: A, event: Event) -> bool {
        if target != self.id || is_from_elsewhere() {
            return false;
        }
        if let Event::Input(input) = event {
            if input == Input::Type {
                self.write();
            }
            return true;
        }
        let may_use = self.may_use();
        if may_use {
            self.tell_focus();
        }
        match event {
            Event::Button(button) => {
                if !may_use {
                    return false;
                }
                let point = self.point(button.point);
                let pointer = Pointer::Mouse;
                let pressed = button.phase == ButtonPhase::Down;
                let did = match button.phase {
                    ButtonPhase::Down | ButtonPhase::Up => Did::Button {
                        pointer,
                        button: button.button,
                        pressed,
                        point,
                    },
                    ButtonPhase::Move => Did::Moved { pointer, point },
                    ButtonPhase::Cancel => Did::Left { pointer },
                };
                if pressed {
                    self.used();
                    self.held += 1;
                }
                self.hold(button.modifiers);
                self.act(did);
                if matches!(button.phase, ButtonPhase::Up | ButtonPhase::Cancel) {
                    self.held = self.held.saturating_sub(1);
                    // It left while it was held, and is not over anything there any more.
                    let (x, y) = button.point;
                    if self.held == 0 && !self.area.contains(x, y) {
                        self.act(Did::Left { pointer });
                    }
                }
                pressed
            }
            Event::Hover { phase, point } => {
                self.over = may_use && phase != HoverPhase::Leave;
                // A pointer that holds a button is the view's wherever it is, and hovers over nothing meanwhile.
                if may_use && (self.over || self.held == 0) {
                    let point = self.point(point);
                    let pointer = Pointer::Mouse;
                    self.act(if self.over {
                        Did::Moved { pointer, point }
                    } else {
                        Did::Left { pointer }
                    });
                }
                // The lender says what looks different under it.
                false
            }
            Event::Wheel {
                point,
                delta: (x, y),
                precise,
                modifiers,
            } if may_use => {
                // Notches are notches. A way across the screen is as long there as it is here.
                let long = if precise { self.zoom } else { 1. };
                let point = self.point(point);
                self.hold(modifiers);
                self.act(Did::Wheel {
                    point,
                    delta: (x * long, y * long),
                    precise,
                });
                true
            }
            Event::Drag(drag) if matches!(drag.pointer, Pointer::Touch(_)) => {
                self.touch_one(&drag, may_use)
            }
            Event::Pinch {
                phase,
                scale,
                center,
            } if may_use => {
                self.lead(phase, center);
                let before = std::mem::replace(&mut self.pinched, scale);
                let change = match phase {
                    GesturePhase::Update if before > 0. => scale / before - 1.,
                    _ => 0.,
                };
                self.act(Did::Pinched(change, phase));
                false
            }
            // It is told with every pinch, after it.
            Event::Rotate { phase, radians, .. } if may_use => {
                let before = std::mem::replace(&mut self.turned, radians);
                let change = match phase {
                    GesturePhase::Update => radians - before,
                    _ => 0.,
                };
                self.act(Did::Turned(change, phase));
                if matches!(phase, GesturePhase::End | GesturePhase::Cancel) && !self.over {
                    let pointer = Pointer::Mouse;
                    self.act(Did::Left { pointer });
                }
                false
            }
            _ => false,
        }
    }

    /// It takes every stroke, and gives the keyboard to what is around its window with those
    /// [that lead out](crate::Borrower::leads_out).
    ///
    /// It takes them also while the view is covered or late, and when it is over: a person who types a password does
    /// not notice at once that the lender covered the view, and the rest of it is not meant for this application.
    fn key(&mut self, stroke: &Keystroke<'_>) -> bool {
        if is_from_elsewhere() {
            return false;
        }
        if (self.desk.leads_out)(stroke) {
            self.want(WindowCommand::Leave);
        } else if self.may_use() {
            self.tell_focus();
            self.used();
            self.hold(stroke.modifiers);
            self.stroke(stroke, true);
        }
        true
    }

    fn key_up(&mut self, stroke: &Keystroke<'_>) -> bool {
        // Of a stroke that went down before its window had the keyboard, or that led out of it, nobody there heard.
        if self.focused && self.keyboard && self.may_use() && !is_from_elsewhere() {
            self.hold(stroke.modifiers);
            self.stroke(stroke, false);
        }
        false
    }

    /// For a view that shows something else while one is held.
    fn modifiers_changed(&mut self, modifiers: Modifiers) -> bool {
        if (self.keyboard || self.over) && self.may_use() && !is_from_elsewhere() {
            self.hold(modifiers);
        }
        false
    }

    fn focus_changed(&mut self, focused: bool) -> bool {
        self.keyboard = focused;
        if !focused && std::mem::take(&mut self.composes) {
            self.editor.drain();
            self.act(Did::Composing(String::new()));
        }
        self.tell_focus();
        if focused && std::mem::take(&mut self.attention) {
            self.tell();
        }
        false
    }

    /// Nothing is composed for a view that nobody sees. The frame it is seen with again says that somebody does.
    fn window_changed(&mut self, state: &WindowState) -> bool {
        if !state.visible {
            self.look(None);
        }
        state.visible && self.loan.now().look.is_none()
    }

    /// Where an input method writes, while its window has the keyboard and somebody writes in it.
    fn editor(&mut self) -> Option<(A, &mut Editor)> {
        let writes = self.shown.as_ref().is_some_and(|one| one.caret.is_some());
        let has = self.keyboard && writes && self.between == 0;
        (has && self.may_use() && !is_from_elsewhere()).then_some((self.id, &mut self.editor))
    }

    /// The application pastes into its window: what it asks for itself it is given without.
    fn pasted(&mut self, text: &str) -> bool {
        if self.rights.paste && self.may_use() && !is_from_elsewhere() {
            self.act(Did::Pasted {
                text: text.to_owned(),
                asked: None,
            });
        }
        false
    }

    fn files_hovered(&mut self, hover: Option<FileHover>) -> bool {
        let Some(hover) = hover else {
            if self.files.take().is_some() {
                self.act(Did::FilesHeld(None));
            }
            return false;
        };
        if !self.rights.paste || !self.may_use() || is_from_elsewhere() {
            return false;
        }
        let point = self.point(hover.point);
        self.act(Did::FilesHeld(Some(point)));
        let since = *self.files.get_or_insert(self.done);
        let now = self.loan.now();
        // Until the lender looked at them it may want them.
        let looked = now.answered.wrapping_sub(since) <= u32::MAX / 2;
        !looked || now.takes
    }

    fn files_dropped(&mut self, paths: &[PathBuf], point: (f32, f32)) -> bool {
        self.files = None;
        if self.rights.paste && self.may_use() && !is_from_elsewhere() {
            self.used();
            // These were given, and not what is on the clipboard.
            self.pasted = true;
            let point = self.point(point);
            self.act(Did::FilesDropped {
                paths: paths.to_vec(),
                point,
            });
        }
        false
    }

    fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.commands.pop_front()
    }

    fn take_window_title(&mut self) -> Option<String> {
        self.titled.take()
    }
}

/// What was done, as far away and as much as the lender can be told. No view reaches as far as a point can lie, so one
/// that is further away is outside of it here and there.
fn near(mut did: Did, limits: &Limits) -> Did {
    let near = |all: &mut [&mut f32], most: f32| {
        for v in all {
            **v = v.max(-most).min(most);
        }
    };
    match &mut did {
        Did::Moved { point: (x, y), .. }
        | Did::Button { point: (x, y), .. }
        | Did::FilesHeld(Some((x, y)))
        | Did::FilesDropped { point: (x, y), .. } => near(&mut [x, y], limits.side),
        Did::Wheel {
            point: (x, y),
            delta: (across, down),
            ..
        } => near(&mut [x, y, across, down], limits.side),
        Did::Pinched(change, _) | Did::Turned(change, _) => near(&mut [change], limits.stretch),
        _ => {}
    }
    did
}

/// The part of `caret` that is in `area`, or the place there that is nearest to it. The system shows a window of its own
/// beside it, and to have that anywhere else on the screen is not for the other application to choose.
fn within(caret: Rect, area: Rect) -> Rect {
    let side = |from: f32, long: f32, low: f32, most: f32| {
        let end = low + most.max(0.);
        let start = from.max(low).min(end);
        (start, (from + long).max(start).min(end) - start)
    };
    let (x, w) = side(caret.x, caret.w, area.x, area.w);
    let (y, h) = side(caret.y, caret.h, area.y, area.h);
    Rect::new(x, y, w, h)
}

impl<A> Drop for View<A> {
    fn drop(&mut self) {
        self.loan.now().left = true;
        if let Some(line) = self.loan.line.get() {
            self.say(&ToLender::End(Reason::Done));
            line.hang_up();
        }
    }
}

impl<A> fmt::Debug for View<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("View")
            .field("friend", &self.friend.as_ref().map(|friend| &friend.id))
            .field("standing", &self.standing)
            .field("rights", &self.rights)
            .finish()
    }
}
