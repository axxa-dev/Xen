//! The host on macOS (D-0041).
//!
//! Every window of the run and the application's event loop, which the platform crate runs itself: it takes each event
//! from the queue and sends it on, so the host decides how long the loop sleeps. The crate hands over what it decoded,
//! one report at a time, each with the window it is of, and never while the host is running; this module turns each
//! report into [`port::Event`]s. At rest the loop sleeps until the next event. While the system holds the loop (a
//! resize by the frame, a button of a title bar held down, a menu), the host still takes its turn, so a window is drawn
//! as it is resized and so are the others.
//!
//! The system asks for a window that is on the screen to be drawn, and shows what is drawn as it asks together with the
//! change it asks for. The frames an application asks for are drawn by the host itself, which is how it can tell them
//! apart (D-0039).
//!
//! The system counts in points from the top left of the main screen; the port counts places on the desktop in
//! physical pixels, so those are scaled on the way in and out.

mod carry;

use super::{
    Host, Win,
    appkit_keys::{Held, key, modifier, modifiers},
    port,
};
use crate::{
    Cursor, GesturePhase, Handover, Modifiers, Monitor, PointerButton, Rect, Render, ResizeEdge,
    WindowKind, WindowLevel, WindowOptions,
    editor::Composition,
    handover::Wish,
    input::{Point, PointerKind, Wheel},
};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use xen_appkit::{self as sys, Files, Message, Mouse, MouseButton, Phase};

/// How a window is to be when it is first seen.
#[derive(Clone, Copy, Debug, Default)]
struct First {
    /// Whether that is as soon as a frame of it is finished.
    wanted: bool,
    fullscreen: bool,
    /// Whether it takes the keyboard then.
    keyboard: bool,
    /// Whether another program gave leave for it to come to the front.
    leave: bool,
}

/// When the last two frames were given to the screen.
///
/// A renderer that waits for the screen has room for two frames beside the one that is seen, and stands still when it
/// is given a third before the screen took one, and with it every window of the run. So the third waits here, where
/// nothing else has to.
#[derive(Clone, Copy, Debug, Default)]
struct Pace([Option<Instant>; 2]);

impl Pace {
    fn given(&mut self, at: Instant) {
        self.0 = [self.0[1], Some(at)];
    }

    /// From when on there is room again, on a screen that takes a frame every `period`.
    fn room(self, period: Duration) -> Option<Instant> {
        Some(self.0[0]? + 2 * period)
    }
}

/// What a window behind the host's port keeps for the loop.
#[derive(Debug, Default)]
struct Shared {
    /// Until the window was on the screen once.
    first: Option<First>,
    pace: Pace,
    /// The host was told to wait with a frame, and asked for it all the same: it is due once there is room.
    late: bool,
    told: bool,
}

/// A window behind the host's port.
#[derive(Debug)]
struct Native {
    /// What the host calls it.
    key: u32,
    window: sys::Window,
    /// The window it stands against, by the host's key.
    to: Option<u32>,
    /// Whether the window is shown without taking the keyboard: a notice, or a part of another window.
    quiet: bool,
    /// Whether another window waits for the same loop.
    others: Arc<AtomicBool>,
    /// Whether it is to be drawn although the system asks for nothing: it was never on the screen.
    due: AtomicBool,
    /// Whether a frame of it was finished since the loop last looked.
    presented: AtomicBool,
    shared: Mutex<Shared>,
}

impl Native {
    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the request to draw.
    fn take_due(&self) -> bool {
        self.due.swap(false, Relaxed)
    }

    /// A frame of it is finished: a window that is to be seen appears with it.
    fn appear(&self) {
        let first = self.shared().first.take_if(|first| first.wanted);
        if let Some(first) = first {
            self.window.show(true, first.keyboard);
            if first.leave {
                self.window.focus(true);
            }
            if first.fullscreen {
                self.window.set_fullscreen(true);
            }
        }
    }

    /// Whether it was never on the screen.
    fn unseen(&self) -> bool {
        self.shared().first.is_some()
    }

    /// Until when a renderer that waits for the screen would stand still. A window alone has nobody to keep waiting.
    fn full_until(&self) -> Option<Instant> {
        if !self.others.load(Relaxed) {
            return None;
        }
        let pace = self.shared().pace;
        let period = Duration::from_secs_f64(1. / self.window.refresh().unwrap_or(60.));
        pace.room(period).filter(|room| *room > Instant::now())
    }

    /// When the frame that was put off is due.
    fn late(&self) -> Option<Instant> {
        let late = self.shared().late;
        late.then(|| self.full_until().unwrap_or_else(Instant::now))
    }

    /// Takes the frame that was put off, once there is room for it.
    fn take_late(&self) -> bool {
        let taken = self.late().is_some_and(|at| at <= Instant::now());
        if taken {
            self.shared().late = false;
        }
        taken
    }
}

impl HasWindowHandle for Native {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.window.window_handle()
    }
}

impl HasDisplayHandle for Native {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.window.display_handle()
    }
}

/// What the software renderer draws a window into. The system is given a picture of each frame.
struct Canvas {
    window: Arc<Native>,
    size: (u32, u32),
    /// The frame before, or none of that size yet.
    pixels: Vec<u32>,
}

impl port::Canvas for Canvas {
    fn frame(&mut self, size: (u32, u32), draw: &mut port::Draw<'_>) -> Result<(), String> {
        let known = std::mem::replace(&mut self.size, size) == size;
        self.pixels.resize(size.0 as usize * size.1 as usize, 0);
        draw(&mut self.pixels, known.into());
        self.window.window.show_pixels(size, &self.pixels);
        Ok(())
    }
}

impl port::Window for Native {
    fn display(&self) -> Arc<dyn port::Display> {
        Arc::new(super::OnlyDisplay)
    }

    fn surface_size(&self) -> (u32, u32) {
        let (width, height) = self.window.size();
        let scale = self.window.scale();
        let pixels = |points: f64| (points * scale).round().max(0.) as u32;
        (pixels(width), pixels(height))
    }

    fn scale_factor(&self) -> f64 {
        self.window.scale()
    }

    fn request_redraw(&self) {
        let mut shared = self.shared();
        if std::mem::take(&mut shared.told) {
            shared.late = true;
        } else if shared.first.is_some() {
            self.due.store(true, Relaxed);
        } else {
            drop(shared);
            self.window.redraw();
        }
    }

    fn pre_present_notify(&self) {
        self.presented.store(true, Relaxed);
        self.shared().pace.given(Instant::now());
    }

    /// Asked as a frame is about to be drawn by a renderer that waits for the screen. A yes is followed by a request.
    fn awaits(&self) -> bool {
        let full = self.full_until().is_some();
        self.shared().told = full;
        full
    }

    fn canvas(self: Arc<Self>, _clear: bool) -> Result<Box<dyn port::Canvas>, String> {
        self.window.take_pixels();
        Ok(Box::new(Canvas {
            window: self,
            size: (0, 0),
            pixels: Vec::new(),
        }))
    }

    fn covered(&self) {
        self.window.covered();
    }

    fn ime(&self, request: port::Ime) {
        let area = match request {
            port::Ime::Enable(field) => {
                self.window.compose(if field.secret {
                    sys::Typed::Password
                } else {
                    sys::Typed::Text
                });
                field.caret
            }
            port::Ime::Update(area) => area,
            port::Ime::Disable => return self.window.compose(sys::Typed::Keys),
        };
        self.window
            .caret(area.x.into(), area.y.into(), area.w.into(), area.h.into());
    }

    fn set_cursor(&self, cursor: Cursor) {
        use sys::Shape as To;
        self.window.set_cursor(match cursor {
            Cursor::Pointer => To::Hand,
            Cursor::Text => To::Beam,
            // The system has no four arrows: the open hand says the thing can be moved.
            Cursor::Grab | Cursor::Move => To::Open,
            Cursor::Grabbing => To::Closed,
            Cursor::NotAllowed => To::No,
            Cursor::Crosshair => To::Cross,
            Cursor::ResizeHorizontal => To::Horizontal,
            Cursor::ResizeVertical => To::Vertical,
            Cursor::ResizeFalling => To::Falling,
            Cursor::ResizeRising => To::Rising,
            // `Default`; the busy and help cursors, which the system keeps for itself; and a shape a later
            // scene names that this host does not know yet.
            _ => To::Arrow,
        });
    }

    fn set_title(&self, title: &str) {
        self.window.set_title(title);
    }

    fn drag(&self) {
        self.window.drag();
    }

    /// The edges of a window resize it here whether the system draws its title bar or not, so a press on one
    /// never reaches the scene and there is nothing to hand over.
    fn drag_resize(&self, _edge: ResizeEdge) {}

    fn is_maximized(&self) -> bool {
        self.window.is_zoomed()
    }

    fn set_maximized(&self, maximized: bool) {
        self.window.zoom(maximized);
    }

    fn position(&self) -> Option<(i32, i32)> {
        let (x, y) = self.window.position();
        let scale = self.window.scale();
        Some(((x * scale).round() as i32, (y * scale).round() as i32))
    }

    fn reach(&self) -> Option<Rect> {
        // What the Dock and the menu bar keep for themselves is past the edge.
        let (areas, scale) = (self.window.work_areas().into_iter(), self.window.scale());
        let areas = areas.map(|area| pixels(area, scale));
        let content = pixels(self.window.content(), scale);
        port::reach(content, self.is_fullscreen(), areas, scale as f32)
    }

    fn is_minimized(&self) -> bool {
        self.window.is_minimized()
    }

    fn is_fullscreen(&self) -> bool {
        match self.shared().first {
            Some(first) => first.fullscreen,
            None => self.window.is_fullscreen(),
        }
    }

    fn is_visible(&self) -> bool {
        match self.shared().first {
            Some(first) => first.wanted,
            None => self.window.is_visible(),
        }
    }

    /// To the system a window that goes to the Dock is one that was seen.
    fn minimize(&self) {
        if !self.unseen() {
            self.window.minimize();
        }
    }

    fn set_fullscreen(&self, fullscreen: bool) {
        let mut shared = self.shared();
        match &mut shared.first {
            Some(first) => first.fullscreen = fullscreen,
            None => {
                drop(shared);
                self.window.set_fullscreen(fullscreen);
            }
        }
    }

    fn set_visible(&self, visible: bool) {
        let mut shared = self.shared();
        match &mut shared.first {
            Some(first) => first.wanted = visible,
            None => {
                drop(shared);
                self.window.show(visible, !self.quiet);
            }
        }
    }

    /// One that was never seen takes the keyboard as it appears, and the leave is kept for it until then.
    fn focus(&self, by: Option<Handover>) {
        let mut shared = self.shared();
        match &mut shared.first {
            Some(first) => {
                first.keyboard = true;
                first.leave |= by.is_some();
            }
            None => {
                drop(shared);
                self.window.focus(by.is_some());
            }
        }
    }

    fn request_attention(&self) {
        self.window.attention();
    }

    fn request_size(&self, width: u32, height: u32) {
        self.window.resize(width.into(), height.into());
    }

    fn set_position(&self, x: i32, y: i32) {
        let scale = self.window.scale();
        self.window
            .move_to(f64::from(x) / scale, f64::from(y) / scale);
    }

    fn set_level(&self, level: WindowLevel) {
        self.window.set_floating(level == WindowLevel::AlwaysOnTop);
    }

    fn takes_windows(&self) -> bool {
        true
    }

    fn takes_attached(&self) -> bool {
        true
    }

    fn takes_carry(&self) -> bool {
        true
    }

    fn carry(&self, held: port::Held) {
        carry::begin(&self.window, &held);
    }

    fn paint_carried(&self, size: (u32, u32), pixels: &[u32]) {
        sys::paint_carried(size, pixels);
    }

    fn carries_windows(&self) -> bool {
        true
    }
}

/// The keys that change what the others mean, as this host's own translation takes them.
fn held(held: sys::Held) -> Held {
    Held {
        shift: held.shift,
        control: held.control,
        option: held.option,
        command: held.command,
        caps: held.caps,
    }
}

/// Where a window stands against another, in points.
fn stands(place: port::Place) -> sys::Place {
    sys::Place {
        x: place.x.into(),
        y: place.y.into(),
        width: place.width.into(),
        height: place.height.into(),
    }
}

fn gesture(phase: Phase) -> GesturePhase {
    match phase {
        Phase::Began => GesturePhase::Start,
        Phase::Changed => GesturePhase::Update,
        Phase::Ended => GesturePhase::End,
        Phase::Cancelled => GesturePhase::Cancel,
    }
}

/// A window, and what the loop keeps for it between two reports.
struct Own {
    window: Arc<Native>,
    /// The modifiers the host was last told are held over it.
    mods: Modifiers,
    /// The modifier keys that are down, by the system's numbers.
    down: Vec<u16>,
    /// Where the mouse last was, in physical pixels.
    mouse: Point,
    /// Whether the loop had it drawn since the host last had its turn.
    drawn: bool,
}

impl Own {
    /// A place of the view, in physical pixels.
    fn place(&self, x: f64, y: f64) -> Point {
        let scale = self.window.window.scale();
        ((x * scale) as f32, (y * scale) as f32)
    }
}

/// A part of the desktop in physical pixels, of one in points.
fn pixels((corner, size): sys::Area, scale: f64) -> port::Area {
    let whole = |points: f64| (points * scale).round();
    (
        (whole(corner.0) as i32, whole(corner.1) as i32),
        (whole(size.0) as u32, whole(size.1) as u32),
    )
}

/// The windows. A report names its window by the host's key; its place among them holds for as long as one report is
/// answered.
#[derive(Default)]
struct State {
    windows: Vec<Own>,
    /// Whether the run has more than one window, wherever it is shown.
    several: Arc<AtomicBool>,
    along: carry::Along,
}

impl State {
    /// The place of the window the host calls `key`.
    fn at(&self, key: u32) -> Option<usize> {
        self.windows.iter().position(|own| own.window.key == key)
    }

    /// Gives a window that stands alone the size and the place `options` ask for.
    fn arrange(&self, key: u32, window: &sys::Window, options: &WindowOptions) {
        let points = |(width, height): (f32, f32)| (f64::from(width), f64::from(height));
        window.limit(options.min_size.map(points), options.max_size.map(points));
        window.resize(options.size.0.into(), options.size.1.into());
        // A window goes where it was asked to, or where a rule of the application's puts it on its screen. Any other
        // opens beside the last one that is seen or is to be, or in the middle of the screen.
        let asked = options.position.or_else(|| {
            let place = options.place.as_ref()?;
            let screen = window.screen()?;
            let (position, size) = pixels((screen.position, screen.size), screen.scale);
            place(Monitor {
                position: Some(position),
                size,
                work_area: Some(pixels(screen.free, screen.scale)),
                scale: screen.scale as f32,
            })
        });
        let scale = window.scale();
        let asked = asked.map(|(x, y)| (f64::from(x) / scale, f64::from(y) / scale));
        // One that was carried and is to be where it stood before goes there whatever was asked of it.
        let returns = self.along.returns.iter().find(|(one, _)| *one == key);
        let position = returns.map(|(_, at)| *at).or(asked);
        let alone = self
            .windows
            .iter()
            .rev()
            .filter(|own| own.window.to.is_none());
        let mut before = alone.map(|own| &*own.window);
        match (
            position,
            before.find(|other| port::Window::is_visible(*other)),
        ) {
            (Some((x, y)), _) => window.move_to(x, y),
            (None, Some(other)) => window.cascade(&other.window),
            (None, None) => window.center(),
        }
        if options.fit_screen
            && let Some(screen) = window.lands_on()
        {
            let sized = |size| pixels(((0., 0.), size), screen.scale).1;
            let least = sized(options.min_size.map_or((0., 0.), points));
            let (outer, content) = (pixels(window.outer(), screen.scale), sized(window.size()));
            let (width, height) = outer.1;
            let frame = (
                width.saturating_sub(content.0),
                height.saturating_sub(content.1),
            );
            let free = pixels(screen.free, screen.scale);
            let (corner, size) = port::fit(outer, frame, least, free);
            if size != outer.1 {
                let length = |pixels: u32| f64::from(pixels) / screen.scale;
                window.resize(length(size.0 - frame.0), length(size.1 - frame.1));
            }
            if corner != outer.0 && returns.is_none() {
                let along = |pixels: i32| f64::from(pixels) / screen.scale;
                window.move_to(along(corner.0), along(corner.1));
            }
        }
        if options.level == WindowLevel::AlwaysOnTop {
            window.set_floating(true);
        }
    }

    /// Makes a window as `options` describe it, all but showing it.
    fn make(
        &mut self,
        key: u32,
        options: &WindowOptions,
        decorated: bool,
        against: Option<port::Against>,
    ) -> Result<Arc<Native>, String> {
        let to = against.map(|against| against.to);
        let against = match against {
            Some(port::Against { to, place }) => {
                let other = self.at(to);
                let other = other.ok_or("AppKit: a window is to stand against one that is gone")?;
                Some((&self.windows[other].window.window, stands(place)))
            }
            None => None,
        };
        let window = sys::Window::open(&sys::Open {
            key,
            title: &options.title,
            framed: decorated,
            resizable: options.resizable,
            transparent: options.transparent,
            against,
        })
        .ok_or(ELSEWHERE)?;
        if to.is_none() {
            self.arrange(key, &window, options);
        }
        let quiet = to.is_some() || options.kind == WindowKind::Popup;
        let window = Arc::new(Native {
            key,
            window,
            to,
            quiet,
            others: self.several.clone(),
            due: AtomicBool::new(false),
            presented: AtomicBool::new(false),
            shared: Mutex::new(Shared {
                first: Some(First {
                    keyboard: !quiet,
                    ..First::default()
                }),
                ..Shared::default()
            }),
        });
        self.windows.push(Own {
            window: window.clone(),
            mods: Modifiers::default(),
            down: Vec::new(),
            mouse: (0., 0.),
            drawn: false,
        });
        Ok(window)
    }
}

impl port::System for State {
    /// A window that is not seen is made and not shown: it is drawn all the same, so showing it is all that is left to
    /// do.
    fn open(
        &mut self,
        key: u32,
        options: &WindowOptions,
        decorated: bool,
        seen: bool,
        against: Option<port::Against>,
    ) -> Result<Win, String> {
        use port::Window as _;
        let window = self.make(key, options, decorated, against)?;
        if options.maximized && window.to.is_none() {
            window.set_maximized(true);
        }
        // One that is carried opens under the mouse, and what is opened against that one belongs to it.
        self.settle_along();
        window.set_visible(seen);
        Ok(window)
    }

    fn stand(&mut self, key: u32, against: port::Against) {
        if let Some(at) = self.at(key) {
            self.windows[at].window.window.stand(stands(against.place));
        }
    }

    fn carry_window(&mut self, held: Option<(u32, (i32, i32))>) {
        self.take_along(held);
    }

    fn hand_over(&mut self, wish: Wish) {
        if wish.to.is_none_or(sys::let_forward) {
            wish.settle(Some(Handover::granted()));
        }
    }

    fn close(&mut self, key: u32) {
        self.windows.retain(|own| own.window.key != key);
    }
}

const ELSEWHERE: &str = "AppKit: a window opens on the main thread only";

/// What the loop keeps between reports. The host lets go of a window before the system does.
struct Runner<T: Render> {
    host: Host<T>,
    state: State,
    /// Whether the last window closed.
    over: bool,
    /// The error that ended the run.
    error: Option<String>,
}

impl<T: Render> Runner<T> {
    /// Whether the run has ended and only the loop is left to.
    fn ended(&self) -> bool {
        self.over || self.error.is_some()
    }

    /// Hands the host one thing that happened to the window at `at`. Nothing is said of a window that is gone, or going.
    fn say(&mut self, at: usize, event: port::Event) -> Result<(), String> {
        if !self.host.turn_to(self.state.windows[at].window.key) {
            return Ok(());
        }
        let result = self.host.window_event(event);
        self.host.after_event();
        result
    }

    /// Has the host open and close windows until there are the ones the application names.
    fn sync(&mut self) {
        if !self.ended() {
            match self.host.sync_windows(Some(&mut self.state)) {
                Ok(over) => self.over = over,
                Err(error) => self.error = Some(error),
            }
            let several = !self.host.others.is_empty();
            self.state.several.store(several, Relaxed);
        }
    }

    /// Follows a report: an error ends the run, and a window that closes does so at once.
    fn follow(&mut self, said: Result<(), String>) {
        if let Err(error) = said {
            self.error = Some(error);
        } else if self.host.own.closing {
            self.sync();
        }
    }

    /// Tells the host which modifiers are held over a window, when they changed.
    fn held(&mut self, at: usize, mods: Modifiers) -> Result<(), String> {
        if std::mem::replace(&mut self.state.windows[at].mods, mods) == mods {
            return Ok(());
        }
        self.say(at, port::Event::Modifiers(mods))
    }

    fn mouse(&mut self, at: usize, mouse: Mouse) -> Result<(), String> {
        let kind = PointerKind::Mouse;
        let own = &mut self.state.windows[at];
        if let Mouse::Enter { x, y } | Mouse::Move { x, y } | Mouse::Button { x, y, .. } = mouse {
            own.mouse = own.place(x, y);
        }
        let position = own.mouse;
        let event = match mouse {
            Mouse::Enter { .. } => port::Event::PointerEntered { kind, position },
            Mouse::Move { .. } => port::Event::PointerMoved {
                kind,
                position,
                primary: true,
            },
            Mouse::Leave => port::Event::PointerLeft {
                kind,
                position: Some(position),
            },
            // What was held ends where it was last.
            Mouse::Taken => port::Event::PointerLeft {
                kind,
                position: None,
            },
            Mouse::Button {
                button, pressed, ..
            } => port::Event::Button {
                button: match button {
                    MouseButton::Left => port::Button::Contact(kind),
                    MouseButton::Right => port::Button::Secondary(kind),
                    MouseButton::Other(n) => port::Button::Other(
                        kind,
                        match n {
                            2 => PointerButton::Middle,
                            3 => PointerButton::Back,
                            4 => PointerButton::Forward,
                            n => PointerButton::Other(n),
                        },
                    ),
                },
                pressed,
                position,
                primary: true,
            },
            Mouse::Scroll { x, y, precise } => port::Event::Wheel(if precise {
                let (x, y) = own.place(x, y);
                Wheel::Pixels(x, y)
            } else {
                Wheel::Lines(x as f32, y as f32)
            }),
        };
        self.say(at, event)
    }

    /// A place of the view of the window at `at`, in the units of its scene. That window is at hand.
    fn point(&self, at: usize, x: f64, y: f64) -> Option<Point> {
        let (x, y) = self.state.windows[at].place(x, y);
        let unit = self.host.pointer_scale()?;
        Some((x / unit, y / unit))
    }

    fn files(&mut self, at: usize, files: Files) {
        let own = self.state.windows[at].window.clone();
        let accepted = match files {
            _ if !self.host.turn_to(own.key) => false,
            Files::Over { x, y } => {
                let point = self.point(at, x, y);
                point.is_some_and(|point| self.host.files_hover(Some(point)))
            }
            Files::Left => {
                self.host.files_hover(None);
                false
            }
            Files::Dropped { paths, x, y } => {
                if let Some(point) = self.point(at, x, y) {
                    self.host.files_drop(&paths, point);
                }
                false
            }
        };
        own.window.accept(accepted);
        self.host.after_event();
    }

    fn heard(&mut self, at: usize, message: Message) -> Result<(), String> {
        match message {
            Message::Close => self.say(at, port::Event::Close),
            // What was never on the screen lost nothing there. It is drawn when the host has something new for it.
            Message::Paint if self.state.windows[at].window.unseen() => Ok(()),
            Message::Paint => self.say(at, port::Event::Redraw),
            Message::Size => self.say(at, port::Event::Reshaped),
            Message::Moved => self.say(at, port::Event::Moved),
            Message::Settings => self.host.suit(taste()),
            Message::Occluded(occluded) => self.say(at, port::Event::Occluded(occluded)),
            Message::Focus(focused) => {
                // Keys that change while another window has the keyboard are not heard.
                if !focused {
                    self.state.windows[at].down.clear();
                    self.held(at, Modifiers::default())?;
                } else if self.state.windows.len() > 1 {
                    // It may take the keyboard from another of these with one of them held.
                    self.held(at, modifiers(held(sys::held())))?;
                }
                self.say(at, port::Event::Focused(focused))
            }
            Message::Mouse(mouse) => self.mouse(at, mouse),
            Message::Pinch { delta, phase } => self.say(
                at,
                port::Event::Pinch {
                    delta: delta as f32,
                    phase: gesture(phase),
                },
            ),
            // The system counts degrees anticlockwise; a scene turns clockwise, in radians.
            Message::Rotate { delta, phase } => self.say(
                at,
                port::Event::Rotation {
                    delta: -(delta as f32).to_radians(),
                    phase: gesture(phase),
                },
            ),
            Message::Key {
                code,
                pressed,
                repeat,
                text,
                plain,
                held: keys,
            } => {
                let keys = held(keys);
                self.held(at, modifiers(keys))?;
                let stroke = key(code, text, plain, keys);
                self.say(
                    at,
                    port::Event::Key {
                        stroke: stroke.keystroke(repeat),
                        pressed,
                    },
                )
            }
            Message::Modifier { code, held: keys } => {
                let keys = held(keys);
                let pressed = modifier(code, keys, &mut self.state.windows[at].down);
                self.held(at, modifiers(keys))?;
                let Some(pressed) = pressed else {
                    return Ok(());
                };
                let stroke = key(code, String::new(), String::new(), keys);
                self.say(
                    at,
                    port::Event::Key {
                        stroke: stroke.keystroke(false),
                        pressed,
                    },
                )
            }
            Message::Composing(text) => {
                let text = Composition::Preedit(text);
                self.say(at, port::Event::Composition(Some(text)))
            }
            Message::Settled(text) => {
                let text = Composition::Commit(text);
                self.say(at, port::Event::Composition(Some(text)))
            }
            Message::Files(files) => {
                self.files(at, files);
                Ok(())
            }
            Message::Carried(carried) => {
                self.carried_over(at, carried);
                Ok(())
            }
        }
    }
}

impl<T: Render> sys::Handler for Runner<T> {
    fn message(&mut self, key: u32, message: Message, more: bool) {
        if !self.ended()
            && let Some(at) = self.state.at(key)
        {
            self.host.more = more;
            let said = self.heard(at, message);
            self.follow(said);
        }
    }

    fn carried(&mut self, session: sys::Session) {
        if !self.ended() {
            let said = self.carried_on(session);
            self.follow(said);
        }
    }

    fn woken(&mut self) {
        if !self.ended() {
            self.host.woken();
        }
    }

    fn opened(&mut self, files: Vec<PathBuf>) {
        if !self.ended() {
            self.host.files_opened(&files);
        }
    }

    /// Every window a person has on the screen or in the Dock is asked, whatever another one answers, and then those
    /// that nobody sees, unless one of the first stays. What is attached to a window goes with it. If none stays the run
    /// is over, also one that would go on without a window: nobody is left who could say no.
    fn quit(&mut self) {
        use port::Window as _;
        for seen in [true, false] {
            let asked = |own: &&Own| {
                let window = &own.window;
                window.to.is_none() && (window.is_visible() || window.is_minimized()) == seen
            };
            let asks = self.state.windows.iter().filter(asked);
            let keys: Vec<u32> = asks.map(|own| own.window.key).collect();
            for key in keys {
                self.message(key, Message::Close, false);
            }
            self.sync();
            if self.state.windows.iter().any(|own| asked(&own)) {
                return;
            }
        }
        self.over = true;
    }

    /// The system asks for the windows that are on the screen. Each of the others that is due is drawn once here before
    /// anything else is, and so is one whose frame waited for the screen.
    fn turn(&mut self) -> bool {
        if !self.ended()
            && let Err(error) = self.host.catch_up()
        {
            self.error = Some(error);
        }
        self.sync();
        self.state.along.returns.clear();
        let mut drew = false;
        for at in 0..self.state.windows.len() {
            if self.ended() {
                break;
            }
            let own = &mut self.state.windows[at];
            if own.drawn {
                continue;
            }
            let event = if own.window.take_due() {
                port::Event::Redraw
            } else if own.window.take_late() {
                port::Event::Requested
            } else {
                continue;
            };
            own.drawn = true;
            let window = own.window.clone();
            if let Err(error) = self.say(at, event) {
                self.error = Some(error);
            }
            // One that is about to go does not appear any more.
            if self.host.own.key == window.key && !self.host.leaving() {
                window.appear();
            }
            drew = true;
        }
        drew
    }

    fn idle(&mut self) -> sys::Wait {
        if self.ended() {
            return sys::Wait::Quit;
        }
        let wait = self.host.idle();
        for own in &mut self.state.windows {
            own.drawn = false;
            if own.window.presented.swap(false, Relaxed) {
                own.window.appear();
            }
        }
        // A window that closes does so before the loop sleeps.
        let closing = self.host.closing();
        if closing {
            self.sync();
        }
        let windows = || self.state.windows.iter().map(|own| &own.window);
        let late = windows().filter_map(|window| window.late()).min();
        match wait {
            Err(error) => {
                self.error = Some(error);
                sys::Wait::Quit
            }
            Ok(_) if self.ended() => sys::Wait::Quit,
            Ok(_) if closing || windows().any(|window| window.due.load(Relaxed)) => sys::Wait::Poll,
            Ok(wait) => match wait.sooner(late.map_or(port::Wait::Event, port::Wait::Until)) {
                port::Wait::Poll => sys::Wait::Poll,
                port::Wait::Until(at) => sys::Wait::Until(at),
                port::Wait::Event => sys::Wait::Event,
            },
        }
    }
}

/// What the person chose in the system for every program. The buttons of a window stand where they always do, and the
/// system paints its own frame to go with that choice.
fn taste() -> port::Taste {
    port::Taste {
        dark: sys::dark(),
        ..port::Taste::default()
    }
}

/// Opens the window `options` describe and runs `app` in it, and in every window it names after that, until the last one
/// closes or the host fails.
pub(super) fn run<T: Render + 'static>(mut host: Host<T>) -> Result<(), String> {
    let waker = sys::waker().ok_or(ELSEWHERE)?;
    host.mount(move || waker.wake());
    host.suit(taste())?;

    let mut state = State::default();
    if host.own.is_window() {
        let decorated = host.decorated();
        let first = state.make(host.own.key, &host.own.options, decorated, None)?;
        // The first window is seen while its first frame is drawn: opening a driver takes longer than that, and a
        // program that was just started is to be there at once.
        first.shared().first = None;
        host.attach(first.clone())?;
        first.window.show(true, !first.quiet);
        if host.own.options.maximized {
            first.window.zoom(true);
        }
        // The window goes when the host closes it, not when the run ends.
        drop(first);
        host.sync_window();
    }

    let runner = sys::run(Runner {
        host,
        state,
        over: false,
        error: None,
    });
    runner.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_renderer_that_waits_has_two_frames_on_the_way_and_no_third() {
        let period = Duration::from_millis(16);
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let mut pace = Pace::default();
        assert_eq!(pace.room(period), None, "nothing is on the way");
        pace.given(start);
        assert_eq!(pace.room(period), None, "there is room for another");
        // Two at once: the next has to wait until the screen took the first of them.
        pace.given(after(1));
        assert_eq!(pace.room(period), Some(after(32)));
        // One that comes when it may moves the time on by one picture of the screen, not by two.
        pace.given(after(32));
        assert_eq!(pace.room(period), Some(after(33)));
        pace.given(after(33));
        assert_eq!(pace.room(period), Some(after(64)));
    }
}
