//! A borrowed view, as a part of the application's own frame.
use crate::{
    Friend, Limits, Rights,
    borrower::{Borrowing, Desk, Ended, Stage, look, said},
    outlet::is_from_elsewhere,
    picture::Shown,
    wire::{Reason, ToLender},
};
use std::{
    fmt,
    sync::Arc,
    time::{Duration, Instant},
};
use xen::{
    Act, ButtonPhase, Description, Did, DragPhase, Editor, Event, GesturePhase, HoverPhase, Input,
    InputKind, Keystroke, Modifiers, OutletView, OwnedKey, Pointer, PointerButton, Rect, Role,
    Scene, Transform, clipboard,
};

/// How a borrowed view stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Standing {
    /// The other application is called. That takes a few thousandths of a second.
    #[default]
    Calls,
    /// Its person is asked, over there.
    Asks,
    /// It is lent. Its first picture comes with the next frame that paints it.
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

/// A view of another application. The application keeps it for as long as it wants the view, and paints it where it
/// has a place for it, in any of its windows and in one at a time. Dropping it gives the view back.
///
/// It paints what the lender composed, and takes the pointer and the keyboard for it. What stands around it is the
/// application's: the name of the [friend](Self::friend) whose view it is, and what to show while it
/// [stands](Self::standing) otherwise. The hooks of [`Render`](xen::Render) are given to it as they come:
///
/// | Hook | |
/// |---|---|
/// | `woken` | [`woken`](Self::woken) says whether the window that has the view is to be composed |
/// | `render` | [`paint`](Self::paint) |
/// | `event`, for the identity it was painted with | [`event`](Self::event) |
/// | `key`, `key_up`, `modifiers_changed` | [`key`](Self::key), [`key_up`](Self::key_up), [`modifiers_changed`](Self::modifiers_changed) |
/// | `editor`, with that identity | [`editor`](Self::editor), if it has one |
/// | `observe_press`, `focus_changed` | [`observe_press`](Self::observe_press), [`focus_changed`](Self::focus_changed), of the window that has the view |
///
/// All but the first are for the window that has the view, and an application with several looks at which one is
/// [at hand](xen::Render::in_window). What another application does in a window this one lends never reaches the view:
/// the person agreed that this application uses it, and nobody else.
pub struct View {
    desk: Arc<Desk>,
    loan: Arc<Borrowing>,
    friend: Option<Friend>,
    /// What the application was told.
    standing: Standing,
    rights: Rights,
    title: String,
    shown: Option<Shown>,
    /// It is something that no frame showed yet.
    news: bool,
    /// Where it was painted last: from its own units to the scene, and what of it was seen.
    place: Transform,
    area: Rect,
    /// System logical units to one of the scene's, there.
    zoom: f32,
    /// The picture that was painted last, zero if the last frame had none, and the one it was said for that another may
    /// come.
    painted: u32,
    wanted: Option<u32>,
    /// How the view was seen when somebody looked last whether the picture may be drawn there, and whether it may.
    fits: Option<(OutletView, bool)>,
    /// Whether it has the keyboard, in a window that has it, and whether the lender knows.
    keyboard: bool,
    window: bool,
    focused: bool,
    /// The modifiers the lender was told of.
    modifiers: Option<Modifiers>,
    /// What an input method writes, on its way.
    editor: Editor,
    composes: bool,
    /// The mouse is over it, and how many of its buttons went down on it and are not up yet.
    over: bool,
    held: usize,
    /// Where a gesture of two contacts is.
    pinched: f32,
    turned: f32,
    /// The number of the last thing done here, and the last of them that is still worth an answer.
    done: u32,
    owed: Option<u32>,
    /// What was answered last, and since when nothing was although something should be.
    answered: u32,
    since: Option<Instant>,
    /// When a press or a key was given to it last.
    acted: Option<Instant>,
}

impl View {
    pub(crate) fn new(desk: Arc<Desk>, loan: Arc<Borrowing>, friend: Option<Friend>) -> Self {
        let mut view = Self {
            desk,
            loan,
            friend,
            standing: Standing::Calls,
            rights: Rights::default(),
            title: String::new(),
            shown: None,
            news: false,
            place: Transform::default(),
            area: Rect::default(),
            zoom: 1.,
            painted: 0,
            wanted: None,
            fits: None,
            keyboard: false,
            window: true,
            focused: false,
            modifiers: None,
            editor: Editor::new(InputKind::Direct, ""),
            composes: false,
            over: false,
            held: 0,
            pinched: 1.,
            turned: 0.,
            done: 0,
            owed: None,
            answered: 0,
            since: None,
            acted: None,
        };
        // Nobody was asked if there is nobody.
        view.loan.now().word = true;
        view.hear();
        view
    }

    /// Whose view it is, as it was when the two were paired. `None` if nobody of that identity is a friend.
    pub fn friend(&self) -> Option<&Friend> {
        self.friend.as_ref()
    }

    /// How it stands, as of the last [`woken`](Self::woken) or [`paint`](Self::paint).
    pub fn standing(&self) -> &Standing {
        &self.standing
    }

    /// Whether there is something of it to see, as of the last [`woken`](Self::woken) or [`paint`](Self::paint). An
    /// application can show something else in its place while there is nothing: before the first picture comes, while it
    /// is [covered](Standing::Covered), and where the last picture may not be drawn at the scale the view has by now.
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

    /// Takes in what the lender said since. Returns whether a frame should show it: call it in
    /// [`Render::woken`](xen::Render::woken), and answer with the window that has the view.
    pub fn woken(&mut self) -> bool {
        self.hear();
        self.news
    }

    /// The same. Returns whether anything but the picture is new.
    fn hear(&mut self) -> bool {
        let mut now = self.loan.now();
        if self.answered != now.answered {
            self.answered = now.answered;
            // Whatever waits still, waits from now on.
            self.since = None;
        }
        let word = std::mem::take(&mut now.word);
        if !std::mem::take(&mut now.picture) && !word {
            return false;
        }
        self.news = true;
        self.shown.clone_from(&now.shown);
        // What was found out is about the one before it.
        self.fits = None;
        if !word {
            return false;
        }
        self.rights = now.rights;
        self.title.clone_from(&now.title);
        let copied = now.copied.take();
        let covered = now.covered;
        self.standing = match &now.stage {
            Stage::Calls => Standing::Calls,
            Stage::Asks => Standing::Asks,
            Stage::Lent if covered => Standing::Covered,
            Stage::Lent => Standing::Shows,
            Stage::Ended(why) => Standing::Ended(why.clone()),
        };
        drop(now);
        if self.may_use() {
            self.tell_focus();
        } else {
            self.let_go();
        }
        if let Some(text) = copied
            && let Some(acted) = self.acted
            && acted.elapsed() < self.desk.patience.copies
        {
            clipboard::write(&text);
        }
        true
    }

    fn may_use(&self) -> bool {
        self.rights.act && matches!(self.standing, Standing::Shows | Standing::Late)
    }

    /// The lender holds nothing of what was done here any more: not the keyboard, no modifier, no button.
    fn let_go(&mut self) {
        self.focused = false;
        self.modifiers = None;
        self.owed = None;
        self.since = None;
        self.over = false;
        self.held = 0;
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

    /// Paints it at the top left corner of `area`, cut to it, and takes the pointer there for `id`. The lender composes
    /// it for the size and the scale it has here, and hears of a change with this. Nothing is composed for a view that
    /// is not painted.
    ///
    /// It paints nothing but what the lender sent, and the last picture stays until another one comes. One that was made
    /// for another scale is drawn as long as it asks for no more here than it [may](Limits), and is not from then on.
    /// What to show while there is [nothing to see](Self::has_picture) is for the application to say. It paints nothing
    /// at all in a window that is [not on the desktop](Scene::off_desktop): the person agreed that this application
    /// shows it, and nobody else.
    pub fn paint<A: Copy + Eq>(&mut self, scene: &mut Scene<A>, area: Rect, id: A) {
        if self.hear() {
            // What was composed before this may speak of it.
            scene.request_frame_in(Duration::ZERO);
        }
        self.news = false;
        self.area = Rect::default();
        if scene.off_desktop {
            return;
        }
        let map = scene.current_transform();
        let zoom = scene.ui_scale;
        self.zoom = zoom;
        // It begins on a whole pixel, wherever the area does: letters are as sharp as at home.
        let pixels = zoom * scene.system_scale;
        let snap = |at: f32| (at * pixels).round() / pixels;
        let corner = map.point((area.x, area.y));
        let corner = (snap(corner.0), snap(corner.1));
        self.place = Transform {
            scale: map.scale / zoom,
            translation: corner,
        };
        let seen = scene.visible_bounds(area);
        let is_seen = seen.w > 0. && seen.h > 0.;
        let view = OutletView {
            size: (area.w * zoom, area.h * zoom),
            scale: scene.system_scale * map.scale,
        };
        self.look(is_seen.then_some(view));
        if !is_seen {
            return;
        }
        self.area = seen;
        // Whatever lies under it is not to be pressed through it.
        scene.hit(area, id);
        if self.may_use() {
            scene.on_buttons(area, id);
            scene.on_wheel(area, id);
            scene.on_hover(area, id);
            scene.on_gesture(area, id);
        }
        self.wait(scene);
        let Some(shown) = self.shown.clone() else {
            return;
        };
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
            // What was composed before this may stand for what there was to see.
            scene.request_frame_in(Duration::ZERO);
        }
        if has {
            let name = self
                .friend
                .as_ref()
                .map_or("", |friend| friend.name.as_str());
            let group = Description::new(Role::Group, area).name(name).target(id);
            let local = Rect::new(
                (corner.0 - map.translation.0) / map.scale,
                (corner.1 - map.translation.1) / map.scale,
                area.w,
                area.h,
            );
            scene.describe(group, |scene| {
                scene.clip(area, |scene| scene.paste(&shown.painting, local));
            });
            if self.may_use() {
                scene.cursor(area, shown.cursor);
                if self.keyboard
                    && let Some(caret) = shown.caret
                {
                    self.editor.set_caret(within(self.place.rect(caret), seen));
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
    }

    /// Has its first picture made for this place before a frame paints it: for a view that is about to be shown, as that
    /// of a tab the pointer is over. `size` is in system logical units and `scale` is how many pixels one has, as in
    /// [`Scene::system_scale`]. The frame that paints it first shows it then, and a view that was not prepared is
    /// there one frame later. Nothing more is composed for it until it is painted.
    pub fn prepare(&mut self, size: (f32, f32), scale: f32) {
        self.look(Some(OutletView { size, scale }));
    }

    /// Has the lender know how it is seen. A place larger than any that may be asked for shows nothing. One that is
    /// larger than the lender allows is asked for: the lender makes as much of it as it does.
    fn look(&self, view: Option<OutletView>) {
        let limits = &self.desk.limits;
        let view = view.filter(|_| said(limits, &look(view)).is_some());
        let mut now = self.loan.now();
        if now.look != view {
            now.look = view;
            // Before there is a line, it is said as soon as there is.
            if let (Some(line), Some(said)) = (self.loan.line.get(), said(limits, &look(view))) {
                if let Some(view) = view {
                    now.scales.tell(view);
                }
                let _ = line.say(&said);
            }
        }
    }

    /// Finds out whether the lender is late with an answer.
    fn wait<A: Copy>(&mut self, scene: &mut Scene<A>) {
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
        scene.request_frame_in(Duration::ZERO);
    }

    /// Something was done to it.
    fn act(&mut self, did: Did) {
        let number = self.done.wrapping_add(1);
        let act = Act {
            frame: self.painted.into(),
            did: near(did, self.limits()),
        };
        if self.say(&ToLender::Did { number, act }) {
            self.done = number;
            self.owed = Some(number);
        }
    }

    /// What comes next is done with these held.
    fn hold(&mut self, modifiers: Modifiers) {
        if self.modifiers != Some(modifiers) {
            self.modifiers = Some(modifiers);
            self.act(Did::Modifiers(modifiers));
        }
    }

    /// Has the lender know whether it has the keyboard.
    fn tell_focus(&mut self) {
        let focused = self.keyboard && self.window;
        if focused != self.focused && self.may_use() {
            self.focused = focused;
            // Whoever loses the keyboard forgets what was held.
            self.modifiers = None;
            self.act(Did::Focused(focused));
        }
    }

    /// Gives it the keyboard, or takes it back. A press on it gives it the keyboard too.
    pub fn focus(&mut self, keyboard: bool) {
        self.keyboard = keyboard;
        if !keyboard && std::mem::take(&mut self.composes) {
            self.editor.drain();
            self.act(Did::Composing(String::new()));
        }
        self.tell_focus();
    }

    /// Whether it has the keyboard, as long as its window has it.
    pub fn has_keyboard(&self) -> bool {
        self.keyboard
    }

    /// Its window got the keyboard, or lost it.
    pub fn focus_changed(&mut self, focused: bool) {
        if !is_from_elsewhere() {
            self.window = focused;
            self.tell_focus();
        }
    }

    /// A press began somewhere in its window: anywhere but on it, that takes the keyboard from it.
    pub fn observe_press(&mut self, (x, y): (f32, f32)) {
        if self.keyboard && !self.area.contains(x, y) && !is_from_elsewhere() {
            self.focus(false);
        }
    }

    /// Where a point of the scene is in it.
    fn point(&self, point: (f32, f32)) -> (f32, f32) {
        let back = self.place.inverse().unwrap_or_default();
        back.point(point)
    }

    /// What a hook is told of the identity it was painted with. Returns whether it took it.
    pub fn event(&mut self, event: &Event) -> bool {
        if is_from_elsewhere() {
            return false;
        }
        if let Event::Input(input) = event {
            if *input == Input::Type {
                self.write();
            }
            return true;
        }
        let may_use = self.may_use();
        if may_use {
            self.tell_focus();
        }
        match *event {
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
                    self.acted = Some(Instant::now());
                    self.held += 1;
                    // Whoever is pressed is typed in.
                    self.focus(true);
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
                let long = if precise {
                    self.place.scale.recip()
                } else {
                    1.
                };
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
                self.touch(&drag, may_use)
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

    /// Two contacts of a screen are where no mouse is, and what they mean is looked for where a mouse would be.
    fn lead(&mut self, phase: GesturePhase, center: (f32, f32)) {
        if !self.over && matches!(phase, GesturePhase::Start | GesturePhase::Update) {
            let point = self.point(center);
            let pointer = Pointer::Mouse;
            self.act(Did::Moved { pointer, point });
        }
    }

    /// One finger. Whether it presses, scrolls or holds is found out by the lender.
    fn touch(&mut self, drag: &xen::Drag, may_use: bool) -> bool {
        // Drags are told in the units of the system, and everything else in those of the scene.
        let (x, y) = drag.point;
        let point = self.point((x / self.zoom, y / self.zoom));
        let pointer = drag.pointer;
        let button = PointerButton::Primary;
        let did = match drag.phase {
            DragPhase::Start if !may_use => return false,
            DragPhase::Start => {
                self.acted = Some(Instant::now());
                self.focus(true);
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
            self.acted = Some(Instant::now());
            self.act(did);
        }
    }

    /// A stroke, if it has the keyboard. Returns whether it took it: it takes every one, and gives the keyboard back
    /// with those [that lead out](crate::Borrower::leads_out).
    ///
    /// It takes them also while the view is covered or late, and when it is over: a person who types a password does
    /// not notice at once that the lender covered the view, and the rest of it is not meant for this application. The
    /// keyboard is the application's again with a stroke that leads out, with a press beside the view, and with
    /// [`focus`](Self::focus).
    pub fn key(&mut self, stroke: &Keystroke<'_>) -> bool {
        if !self.keyboard || is_from_elsewhere() {
            return false;
        }
        if (self.desk.leads_out)(stroke) {
            self.focus(false);
            return true;
        }
        if !self.may_use() {
            return true;
        }
        self.tell_focus();
        self.acted = Some(Instant::now());
        self.hold(stroke.modifiers);
        if self.rights.paste
            && (self.desk.pastes)(stroke)
            && let Some(text) = clipboard::read()
        {
            // It is for the next thing that is done, and for nothing after it.
            self.say(&ToLender::Paste(&text));
        }
        self.stroke(stroke, true);
        true
    }

    /// The end of a stroke, if it has the keyboard. Returns whether it took it.
    pub fn key_up(&mut self, stroke: &Keystroke<'_>) -> bool {
        let takes = self.keyboard && !is_from_elsewhere();
        if takes && self.may_use() {
            self.tell_focus();
            self.hold(stroke.modifiers);
            self.stroke(stroke, false);
        }
        takes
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

    /// Other modifiers are held. For a view that shows something else while one is.
    pub fn modifiers_changed(&mut self, modifiers: Modifiers) {
        if (self.keyboard || self.over) && self.may_use() && !is_from_elsewhere() {
            self.hold(modifiers);
        }
    }

    /// Where an input method writes, while it has the keyboard and somebody writes in it.
    pub fn editor(&mut self) -> Option<&mut Editor> {
        let writes = self.shown.as_ref().is_some_and(|one| one.caret.is_some());
        let has = self.keyboard && writes && self.may_use() && !is_from_elsewhere();
        has.then_some(&mut self.editor)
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
        Did::Moved { point: (x, y), .. } | Did::Button { point: (x, y), .. } => {
            near(&mut [x, y], limits.side);
        }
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

impl Drop for View {
    fn drop(&mut self) {
        self.loan.now().left = true;
        if let Some(line) = self.loan.line.get() {
            self.say(&ToLender::End(Reason::Done));
            line.hang_up();
        }
    }
}

impl fmt::Debug for View {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("View")
            .field("friend", &self.friend.as_ref().map(|friend| &friend.id))
            .field("standing", &self.standing)
            .field("rights", &self.rights)
            .finish()
    }
}
