//! The host on Windows (D-0041).
//!
//! Every window of the run and the loop of the thread that made them. The platform crate hears the windows'
//! procedure and hands over what it decoded, one report at a time, each with the window it is of, and never while the
//! host is running; this module turns each report into [`port::Event`]s. Between reports the loop sleeps on the
//! thread's queue and on a precise timer set to the nearest deadline; at rest it sleeps without one. While the system
//! holds the loop (a move, a resize, a menu), the host still takes its turn, so a window is drawn as it is resized and
//! so are the others.
//!
//! The system asks for a window to be drawn when it has nothing else to say. Those requests are noted and answered
//! together, at the end of the turn they arrived in (D-0050); the frames an application asks for are drawn by the host
//! itself, which is how it can tell them apart (D-0039).
//!
//! The software renderer draws in the window itself and a graphics driver in a pane over it, one for each: what a driver
//! drew last can stay for good where it did. A picture is seen until there is another over it or, in software, under it.
//!
//! A window that is attached to another (D-0056) belongs to it, and the platform crate moves it with that one. This module
//! counts where it stands, in pixels, whenever the place, the parent's size or the scale changes. All that is attached to
//! one another has the scale of the window that stands alone.

mod carry;

use super::{
    Host, Win, port,
    stroke::{Stroke, Value},
    win32_keys::{Held, Printed, key, modifiers, printable},
};
use crate::{
    Cursor, Handover, Modifiers, Monitor, PointerButton, Rect, Render, ResizeEdge, Sides,
    WindowKind, WindowLevel, WindowOptions,
    damage::Damage,
    editor::Composition,
    handover::Wish,
    input::{Point, PointerKind, Tool, Wheel},
};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use std::sync::{
    Arc, Mutex, MutexGuard, Weak,
    atomic::{AtomicBool, Ordering::Relaxed},
};
use xen_win32::{
    self as sys, Carried, Composing, Files, Message, Mouse, MouseButton, Nib, Phase, Show,
};

/// Dots to the inch at which one physical pixel is one logical unit.
const UNIT: f32 = 96.;

/// The keys that change what the others mean, as this host's own translation takes them.
fn held(held: sys::Held) -> Held {
    Held {
        shift: held.shift,
        left_control: held.left_control,
        right_control: held.right_control,
        left_alt: held.left_alt,
        right_alt: held.right_alt,
        meta: held.meta,
        caps: held.caps,
    }
}

/// The system's shape of the pointer for what the scene asks for.
fn shape(cursor: Cursor) -> sys::Shape {
    use sys::Shape as To;
    match cursor {
        Cursor::Pointer => To::Hand,
        Cursor::Text => To::Beam,
        // The system has no hand that holds: the four arrows say the thing moves.
        Cursor::Grab | Cursor::Grabbing | Cursor::Move => To::Move,
        Cursor::NotAllowed => To::No,
        Cursor::Crosshair => To::Cross,
        Cursor::Wait => To::Wait,
        Cursor::Progress => To::Working,
        Cursor::Help => To::Help,
        Cursor::ResizeHorizontal => To::Horizontal,
        Cursor::ResizeVertical => To::Vertical,
        Cursor::ResizeFalling => To::Falling,
        Cursor::ResizeRising => To::Rising,
        // `Default`, and a shape a later scene names that this host does not know yet.
        _ => To::Arrow,
    }
}

/// The panes of a window that are seen or are to be.
#[derive(Debug, Default)]
struct Panes {
    /// The one that is seen, also when its driver is gone.
    seen: Option<Arc<sys::Pane>>,
    /// The one of the driver that draws from now on, until it is seen.
    next: Weak<sys::Pane>,
    /// Whether that one had a frame already.
    begun: bool,
}

impl Panes {
    /// A frame is about to be presented in the next one, which is seen from now on. Over the picture of another driver it
    /// is only with its second frame: the system may still wait for the first.
    fn cover(&mut self) {
        if let Some(next) = self.next.upgrade()
            && (self.seen.is_none() || std::mem::replace(&mut self.begun, true))
        {
            next.show();
            self.next = Weak::new();
            self.seen = Some(next);
        }
    }
}

/// What a graphics driver draws a window in.
#[derive(Debug)]
struct Pane {
    itself: Arc<sys::Pane>,
    /// It goes after the driver and what that draws in.
    _window: Arc<Native>,
}

impl HasWindowHandle for Pane {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.itself.window_handle()
    }
}

impl HasDisplayHandle for Pane {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.itself.display_handle()
    }
}

/// A window behind the host's port.
#[derive(Debug)]
struct Native {
    /// They go before the window they are in.
    panes: Mutex<Panes>,
    /// What the host calls it.
    key: u32,
    window: sys::Window,
    /// Whether the window is shown without taking the keyboard: a notice, or one that is attached to another.
    quiet: bool,
    /// How it is to appear, until it was on the screen once.
    unshown: Mutex<Option<Show>>,
    /// Whether it is to be drawn: the system asked, or the host did while the window was not on the screen, where the
    /// system asks for nothing.
    due: AtomicBool,
    /// Whether it is shown and not seen yet: it appears with its first frame.
    veiled: AtomicBool,
    /// Whether a frame of it was finished since the loop last looked.
    presented: AtomicBool,
    /// Whether the window it is attached to took it from the screen.
    away: AtomicBool,
}

impl Native {
    fn scale(&self) -> f32 {
        self.window.dpi() as f32 / UNIT
    }

    fn panes(&self) -> MutexGuard<'_, Panes> {
        self.panes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn unshown(&self) -> MutexGuard<'_, Option<Show>> {
        self.unshown
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// How a window of this kind is shown.
    fn ordinary(&self) -> Show {
        if self.quiet {
            Show::Inactive
        } else {
            Show::Normal
        }
    }

    /// Takes the request to draw.
    fn take_due(&self) -> bool {
        self.due.swap(false, Relaxed)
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

/// What the software renderer draws a window into.
struct Canvas {
    window: Arc<Native>,
    /// The frame the window shows.
    last: Option<xen_win32::Canvas>,
}

impl port::Canvas for Canvas {
    fn frame(&mut self, size: (u32, u32), draw: &mut port::Draw<'_>) -> Result<(), String> {
        let last = self.last.take().filter(|last| last.size() == size);
        let age = last.is_some().into();
        let canvas = last.or_else(|| xen_win32::Canvas::new(size));
        let mut canvas = canvas.ok_or("Windows: no memory for a frame")?;
        let changed = draw(canvas.pixels(), age);
        let parts = changed.parts().map(|Damage(edges)| edges);
        self.window.window.show_pixels(&canvas, parts);
        // It was painted under what a driver left, which goes only now.
        self.window.panes().seen = None;
        self.last = Some(canvas);
        Ok(())
    }
}

impl port::Window for Native {
    fn display(&self) -> Arc<dyn port::Display> {
        Arc::new(super::OnlyDisplay)
    }

    /// None while nobody can see it.
    fn surface_size(&self) -> (u32, u32) {
        if self.away.load(Relaxed) {
            return (0, 0);
        }
        self.window.client_size()
    }

    fn scale_factor(&self) -> f64 {
        f64::from(self.window.dpi()) / f64::from(UNIT)
    }

    fn request_redraw(&self) {
        if self.unshown().is_some() {
            self.due.store(true, Relaxed);
        } else {
            self.window.redraw();
        }
    }

    /// The system paces nothing.
    fn pre_present_notify(&self) {
        self.presented.store(true, Relaxed);
    }

    /// The system was told to read the alpha of a window that can be seen through.
    fn canvas(self: Arc<Self>, _clear: bool) -> Result<Box<dyn port::Canvas>, String> {
        Ok(Box::new(Canvas {
            window: self,
            last: None,
        }))
    }

    fn pane(self: Arc<Self>) -> Result<Option<Arc<dyn port::Pane>>, String> {
        let itself = Arc::new(self.window.pane().map_err(failed)?);
        let mut panes = self.panes();
        panes.next = Arc::downgrade(&itself);
        panes.begun = false;
        drop(panes);
        Ok(Some(Arc::new(Pane {
            itself,
            _window: self,
        })))
    }

    fn covers(&self) {
        self.panes().cover();
    }

    fn ime(&self, request: port::Ime) {
        let area = match request {
            port::Ime::Enable(field) => {
                // A password is typed without an input method, as in the system's own fields for one.
                self.window.compose(!field.secret);
                field.caret
            }
            port::Ime::Update(area) => area,
            port::Ime::Disable => return self.window.compose(false),
        };
        let scale = self.scale();
        let pixels = |unit: f32| (unit * scale).round() as i32;
        self.window.caret(
            pixels(area.x),
            pixels(area.y),
            pixels(area.w),
            pixels(area.h),
        );
    }

    fn set_cursor(&self, cursor: Cursor) {
        self.window.set_cursor(shape(cursor));
    }

    fn set_title(&self, title: &str) {
        self.window.set_title(title);
    }

    fn drag(&self) {
        self.window.drag();
    }

    fn drag_resize(&self, edge: ResizeEdge) {
        use sys::Edge as To;
        self.window.drag_edge(match edge {
            ResizeEdge::North => To::Top,
            ResizeEdge::South => To::Bottom,
            ResizeEdge::East => To::Right,
            ResizeEdge::West => To::Left,
            ResizeEdge::NorthEast => To::TopRight,
            ResizeEdge::NorthWest => To::TopLeft,
            ResizeEdge::SouthEast => To::BottomRight,
            ResizeEdge::SouthWest => To::BottomLeft,
        });
    }

    fn is_maximized(&self) -> bool {
        match *self.unshown() {
            Some(first) => first == Show::Maximized,
            None => self.window.is_maximized(),
        }
    }

    fn tiled(&self) -> Sides {
        let [left, top, right, bottom] = self.window.snapped();
        Sides {
            left,
            top,
            right,
            bottom,
        }
    }

    fn set_maximized(&self, maximized: bool) {
        // To the system this is a way of showing a window. One that is not on the screen yet appears so.
        if let Some(first) = &mut *self.unshown() {
            *first = if maximized {
                Show::Maximized
            } else {
                self.ordinary()
            };
            return;
        }
        if maximized != self.window.is_maximized() {
            self.window.show(if maximized {
                Show::Maximized
            } else {
                Show::Restored
            });
        }
    }

    fn position(&self) -> Option<(i32, i32)> {
        Some(self.window.position())
    }

    fn is_minimized(&self) -> bool {
        self.window.is_minimized()
    }

    fn is_fullscreen(&self) -> bool {
        self.window.is_fullscreen()
    }

    fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    fn minimize(&self) {
        if self.unshown().is_none() {
            self.window.show(Show::Minimized);
        }
    }

    fn set_fullscreen(&self, fullscreen: bool) {
        self.window.set_fullscreen(fullscreen);
    }

    fn set_visible(&self, visible: bool) {
        let first = self.unshown().take_if(|_| visible);
        if let Some(first) = first {
            self.veiled.store(true, Relaxed);
            self.window.veil(true);
            self.window.show(first);
        } else {
            self.window.show(if visible {
                self.ordinary()
            } else {
                Show::Hidden
            });
        }
    }

    /// The leave of another program is with this one: that one gave it to the system.
    fn focus(&self, _: Option<Handover>) {
        if self.unshown().is_none() {
            self.window.focus();
        }
    }

    fn request_attention(&self) {
        self.window.flash();
    }

    fn request_size(&self, width: u32, height: u32) {
        let scale = self.scale();
        let pixels = |units: u32| (units as f32 * scale).round().max(1.) as u32;
        self.window.resize(pixels(width), pixels(height));
    }

    fn set_position(&self, x: i32, y: i32) {
        self.window.move_to(x, y);
    }

    fn set_see_through(&self, through: bool) {
        self.window.see_through(through);
    }

    fn set_level(&self, level: WindowLevel) {
        self.window.set_topmost(level == WindowLevel::AlwaysOnTop);
    }

    fn takes_windows(&self) -> bool {
        true
    }

    fn reach(&self) -> Option<Rect> {
        // What the task bar keeps for itself is past the edge.
        let screens = sys::work_areas().into_iter();
        port::reach(
            (self.window.corner(), self.window.client_size()),
            self.is_fullscreen(),
            screens.map(|screen| (screen.position, screen.size)),
            self.scale(),
        )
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

/// Where a window stands from the corner of the content of the one it is attached to, and how large it is, in pixels. That
/// content is so many pixels large, and `scale` of them are a unit.
///
/// A length is as many pixels wherever it begins, so that a window that moves along a side keeps its size. Two ends that
/// meet in units meet in pixels: a side that is no whole number of units long would show a gap otherwise.
fn pixels(place: port::Place, content: (u32, u32), scale: f32) -> ((i32, i32), (u32, u32)) {
    let along = |from: i32, length: u32, content: u32| {
        let pixels = |units: i64| (units as f64 * f64::from(scale)).round() as i32;
        let (from, to) = (i64::from(from), i64::from(from) + i64::from(length));
        let last = (f64::from(content) / f64::from(scale)).round() as i64;
        let end = |at: i64| match at {
            0 => Some(0),
            _ => (at == last).then_some(content as i32),
        };
        let long = pixels(length.into()).max(1);
        let (from, to) = match (end(from), end(to)) {
            (Some(from), Some(to)) => (from, to),
            (None, Some(to)) => (to - long, to),
            (first, None) => {
                let from = first.unwrap_or(pixels(from));
                (from, from.saturating_add(long))
            }
        };
        (from, from.abs_diff(to))
    };
    let (x, width) = along(place.x, place.width, content.0);
    let (y, height) = along(place.y, place.height, content.1);
    ((x, y), (width, height))
}

/// A window, and what the loop keeps for it between two reports.
struct Own {
    window: Arc<Native>,
    /// Where it stands, if it is attached to another. That one goes after it.
    against: Option<port::Against>,
    /// The modifiers the host was last told are held over it.
    mods: Modifiers,
    /// Where the mouse last was.
    mouse: Point,
    /// The contacts down, the first of them being the one the host follows.
    contacts: Vec<u32>,
    /// The pen that went down last with the button on its barrel held.
    barrel: Option<u32>,
    minimized: bool,
    /// Whether it was drawn because the system asked, since the host last had its turn.
    drawn: bool,
}

/// The windows and what is common to them. A report names its window by the host's key; its place among the windows
/// holds for as long as one report is answered.
struct State {
    windows: Vec<Own>,
    /// Whether the layout's right Alt selects a third level.
    graph: bool,
    along: carry::Along,
}

impl State {
    /// The place of the window the host calls `key`.
    fn at(&self, key: u32) -> Option<usize> {
        self.windows.iter().position(|own| own.window.key == key)
    }

    /// Makes a window as `options` describe it, all but showing it.
    fn make(
        &mut self,
        key: u32,
        options: &WindowOptions,
        decorated: bool,
        against: Option<port::Against>,
    ) -> Result<Arc<Native>, String> {
        let parent = match against {
            Some(against) => {
                let parent = self.windows.iter().find(|own| own.window.key == against.to);
                Some(parent.ok_or("Win32: a window is to stand against one that is gone")?)
            }
            None => None,
        };
        let window = sys::Window::open(&sys::Open {
            key,
            title: &options.title,
            framed: decorated,
            resizable: options.resizable,
            owner: parent.map(|parent| &parent.window.window),
        })
        .map_err(failed)?;
        window.darken(taste().dark == Some(true));
        let quiet = options.kind == WindowKind::Popup || against.is_some();
        let first = match (options.maximized && against.is_none(), quiet) {
            (true, _) => Show::Maximized,
            (false, true) => Show::Inactive,
            (false, false) => Show::Normal,
        };
        if against.is_none() {
            let mut returns = self.along.returns.iter();
            let back = returns.find(|(one, _)| *one == key).map(|(_, at)| *at);
            Self::stand_alone(&window, options, back);
        }
        let window = Arc::new(Native {
            panes: Mutex::default(),
            key,
            window,
            quiet,
            unshown: Mutex::new(Some(first)),
            due: AtomicBool::new(false),
            veiled: AtomicBool::new(false),
            presented: AtomicBool::new(false),
            away: AtomicBool::new(false),
        });
        self.windows.push(Own {
            window: window.clone(),
            against,
            mods: Modifiers::default(),
            mouse: (0., 0.),
            contacts: Vec::new(),
            barrel: None,
            minimized: false,
            drawn: false,
        });
        self.place(self.windows.len() - 1);
        self.settle_along();
        Ok(window)
    }

    /// What the task bar and others like it leave of a screen: of all these areas the one that lies on it.
    fn work_area(screen: sys::Screen) -> Option<port::Area> {
        let ((x, y), (width, height)) = (screen.position, screen.size);
        let areas = sys::work_areas().into_iter();
        areas
            .map(|area| (area.position, area.size))
            .find(|&((left, top), (w, h))| {
                w > 0
                    && h > 0
                    && (x..x.saturating_add_unsigned(width)).contains(&left)
                    && (y..y.saturating_add_unsigned(height)).contains(&top)
            })
    }

    /// Gives a window that is not attached to another the size and the place it is described with. One that was carried
    /// and is to be where it was goes `back` there.
    fn stand_alone(window: &sys::Window, options: &WindowOptions, back: Option<(i32, i32)>) {
        // The window is sized for the screen the system put it on; a rule of the application's may then move it.
        let scale = window.dpi() as f32 / UNIT;
        let pixels = |units: f32| (units * scale).round().max(1.) as u32;
        window.limit(options.min_size, options.max_size);
        window.resize(pixels(options.size.0), pixels(options.size.1));
        let position = back.or(options.position).or_else(|| {
            let place = options.place.as_ref()?;
            let screen = window.screen();
            place(Monitor {
                position: Some(screen.position),
                size: screen.size,
                work_area: Self::work_area(screen),
                scale,
            })
        });
        if let Some((x, y)) = position {
            window.move_to(x, y);
        }
        if options.fit_screen
            && let Some(free) = Self::work_area(window.screen())
        {
            // The screen it was moved to may have another scale.
            let scale = window.dpi() as f32 / UNIT;
            let least = options.min_size.unwrap_or_default();
            let least = (
                (least.0 * scale).round() as u32,
                (least.1 * scale).round() as u32,
            );
            let (outer, content) = (window.outer(), window.client_size());
            let (width, height) = outer.1;
            let frame = (
                width.saturating_sub(content.0),
                height.saturating_sub(content.1),
            );
            let (corner, size) = port::fit(outer, frame, least, free);
            if (corner, size) != outer {
                window.stand(corner, size);
            }
        }
        if options.level == WindowLevel::AlwaysOnTop {
            window.set_topmost(true);
        }
    }

    /// Has the window at `at` stand where it is attached to another, if it is.
    fn place(&self, at: usize) {
        let own = &self.windows[at];
        let Some(port::Against { to, place }) = own.against else {
            return;
        };
        let parent = self.windows.iter().find(|own| own.window.key == to);
        // In the task bar that one has no place to count from. It says so when it is back.
        let Some(parent) = parent.filter(|parent| !parent.window.window.is_minimized()) else {
            return;
        };
        let parent = &parent.window;
        let (left, top) = parent.window.corner();
        let ((x, y), size) = pixels(place, parent.window.client_size(), parent.scale());
        own.window.window.stand((left + x, top + y), size);
    }

    /// Whether anything is attached to the window called `key`.
    fn holds(&self, key: u32) -> bool {
        let mut stand = self.windows.iter().filter_map(|own| own.against);
        stand.any(|against| against.to == key)
    }

    /// Has what is attached to the window called `key` stand where it should.
    fn gather(&self, key: u32) {
        for (at, own) in self.windows.iter().enumerate() {
            if own.against.is_some_and(|against| against.to == key) {
                self.place(at);
            }
        }
    }

    /// The window at `at` has been drawn: it can be seen, unless its parent took it from the screen. The system lets what is
    /// attached to it be seen as well, so what was not drawn yet is veiled again.
    fn unveil(&self, at: usize) {
        let window = &self.windows[at].window;
        if window.away.load(Relaxed) || !window.veiled.swap(false, Relaxed) {
            return;
        }
        window.window.veil(false);
        let attached = self.windows.iter().filter(|own| own.against.is_some());
        for own in attached.filter(|own| own.window.veiled.load(Relaxed)) {
            own.window.window.veil(true);
        }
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
        if seen {
            window.set_visible(true);
        }
        Ok(window)
    }

    fn stand(&mut self, key: u32, against: port::Against) {
        if let Some(at) = self.at(key) {
            self.windows[at].against = Some(against);
            self.place(at);
        }
    }

    fn carry_window(&mut self, held: Option<(u32, (i32, i32))>) {
        self.take_along(held);
    }

    fn hand_over(&mut self, wish: Wish) {
        if sys::let_forward(wish.to) {
            wish.settle(Some(Handover::granted()));
        }
    }

    fn close(&mut self, key: u32) {
        self.windows.retain(|own| own.window.key != key);
    }
}

fn failed(error: impl std::fmt::Display) -> String {
    format!("Win32: {error}")
}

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
        let last = &mut self.state.windows[at].mouse;
        if let Mouse::Enter { x, y } | Mouse::Move { x, y } | Mouse::Button { x, y, .. } = mouse {
            *last = (x as f32, y as f32);
        }
        let position = *last;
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
                    MouseButton::Middle => port::Button::Other(kind, PointerButton::Middle),
                    MouseButton::Extra(1) => port::Button::Other(kind, PointerButton::Back),
                    MouseButton::Extra(2) => port::Button::Other(kind, PointerButton::Forward),
                    MouseButton::Extra(n) => port::Button::Other(kind, PointerButton::Other(n)),
                },
                pressed,
                position,
                primary: true,
            },
            // The host counts a turn to the left as positive; the system counts one to the right.
            Mouse::Wheel { x, y } => port::Event::Wheel(Wheel::Lines(-x, y)),
        };
        self.say(at, event)
    }

    /// A contact comes over the window as it goes down and leaves as it lifts; a pen is over the window from the
    /// moment it is in range.
    fn contact(
        &mut self,
        at: usize,
        id: u32,
        pen: Option<Nib>,
        phase: Phase,
        position: Point,
    ) -> Result<(), String> {
        let kind = match pen {
            Some(Nib::Eraser) => PointerKind::Pen(Tool::Eraser),
            Some(Nib::Tip | Nib::Barrel) => PointerKind::Pen(Tool::Pen),
            None => PointerKind::Touch(id as usize),
        };
        let contacts = &mut self.state.windows[at].contacts;
        let known = contacts.contains(&id);
        let entered = !known && phase != Phase::Leave;
        if entered {
            contacts.push(id);
        }
        let primary = contacts.first() == Some(&id);
        if entered {
            self.say(at, port::Event::PointerEntered { kind, position })?;
        }
        // It goes up as what it went down as, whatever became of the button on the barrel meanwhile.
        if phase == Phase::Down {
            self.state.windows[at].barrel = (pen == Some(Nib::Barrel)).then_some(id);
        }
        let barrel = self.state.windows[at].barrel == Some(id);
        let button = |pressed| port::Event::Button {
            button: if barrel {
                port::Button::Secondary(kind)
            } else {
                port::Button::Contact(kind)
            },
            pressed,
            position,
            primary,
        };
        let gone = match phase {
            Phase::Down => {
                self.say(at, button(true))?;
                false
            }
            Phase::Move => {
                self.say(
                    at,
                    port::Event::PointerMoved {
                        kind,
                        position,
                        primary,
                    },
                )?;
                false
            }
            Phase::Up => {
                self.say(at, button(false))?;
                // A pen that lifted is still in range.
                pen.is_none()
            }
            Phase::Leave => known,
        };
        if gone {
            self.state.windows[at]
                .contacts
                .retain(|contact| *contact != id);
            self.say(
                at,
                port::Event::PointerLeft {
                    kind,
                    position: Some(position),
                },
            )?;
        }
        Ok(())
    }

    fn files(&mut self, at: usize, files: Files) -> Result<(), String> {
        let Native { key, window, .. } = &*self.state.windows[at].window;
        if !self.host.turn_to(*key) {
            window.accept_files(false);
            return Ok(());
        }
        let unit = self.host.pointer_scale();
        let place = |x: i32, y: i32| unit.map(|unit| (x as f32 / unit, y as f32 / unit));
        match files {
            Files::Over { x, y } => {
                let wanted = place(x, y).is_some_and(|point| self.host.files_hover(Some(point)));
                window.accept_files(wanted);
            }
            Files::Left => {
                self.host.files_hover(None);
                window.accept_files(false);
            }
            Files::Dropped { paths, x, y } => {
                if let Some(point) = place(x, y) {
                    self.host.files_drop(&paths, point);
                }
                window.accept_files(false);
            }
        }
        self.host.after_event();
        Ok(())
    }

    fn heard(&mut self, at: usize, message: Message) -> Result<(), String> {
        let graph = self.state.graph;
        match message {
            Message::Close => self.say(at, port::Event::Close),
            Message::Paint => {
                self.state.windows[at].window.due.store(true, Relaxed);
                Ok(())
            }
            Message::Size { minimized } => {
                let own = &mut self.state.windows[at];
                let key = own.window.key;
                if std::mem::replace(&mut own.minimized, minimized) != minimized {
                    self.say(at, port::Event::Occluded(minimized))?;
                }
                if minimized {
                    // A window in the task bar has no surface to speak of; its state is still news.
                    return self.say(at, port::Event::Moved);
                }
                self.say(at, port::Event::Reshaped)?;
                if self.state.holds(key) {
                    // What is attached to it goes to where the application has it by now, before anything is drawn.
                    self.sync();
                    self.state.gather(key);
                }
                Ok(())
            }
            Message::Moved => {
                self.say(at, port::Event::Moved)?;
                self.state.gather(self.state.windows[at].window.key);
                Ok(())
            }
            Message::Settings => {
                let taste = taste();
                for own in &self.state.windows {
                    own.window.window.darken(taste.dark == Some(true));
                }
                self.host.suit(taste)
            }
            Message::Shown(shown) => {
                self.state.windows[at].window.away.store(!shown, Relaxed);
                self.say(at, port::Event::Occluded(!shown))
            }
            Message::Focus(focused) => {
                // Keys that changed while another window had the keyboard were not heard.
                let mods = if focused {
                    modifiers(held(sys::held()), graph)
                } else {
                    Modifiers::default()
                };
                self.held(at, mods)?;
                self.say(at, port::Event::Focused(focused))
            }
            Message::Mouse(mouse) => self.mouse(at, mouse),
            Message::Contact {
                id,
                pen,
                phase,
                x,
                y,
                ..
            } => self.contact(at, id, pen, phase, (x as f32, y as f32)),
            Message::Key {
                vkey,
                scan,
                pressed,
                repeat,
                text,
                dead,
                held: keys,
            } => {
                let keys = held(keys);
                self.held(at, modifiers(keys, graph))?;
                let stroke =
                    key(
                        vkey,
                        scan,
                        text,
                        dead,
                        keys,
                        graph,
                        |shift, caps, third| match sys::printed(vkey, scan, shift, caps, third) {
                            sys::Printed::Nothing => Printed::Nothing,
                            sys::Printed::Text(text) => Printed::Text(text),
                            sys::Printed::Dead(accent) => Printed::Dead(accent),
                        },
                    );
                self.say(
                    at,
                    port::Event::Key {
                        stroke: stroke.keystroke(repeat),
                        pressed,
                    },
                )
            }
            Message::Text(text) => {
                let stroke = Stroke {
                    key: if printable(&text) {
                        Value::Character(text.clone())
                    } else {
                        Value::Unidentified
                    },
                    text: Some(text),
                    code: None,
                };
                self.say(
                    at,
                    port::Event::Key {
                        stroke: stroke.keystroke(false),
                        pressed: true,
                    },
                )
            }
            Message::Composing(Composing::Text(text)) => {
                let text = Composition::Preedit(text);
                self.say(at, port::Event::Composition(Some(text)))
            }
            Message::Composing(Composing::Settled(text)) => {
                let text = Composition::Commit(text);
                self.say(at, port::Event::Composition(Some(text)))
            }
            Message::Files(files) => self.files(at, files),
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

    fn woken(&mut self) {
        if !self.ended() {
            self.host.woken();
        }
    }

    fn layout(&mut self) {
        self.state.graph = sys::has_altgr();
    }

    fn carried(&mut self, carried: Carried) {
        if !self.ended() {
            self.carried_on(carried);
        }
    }

    /// Each window that is due is drawn once before anything else is, so that none waits for another that never rests:
    /// one among several that is due again waits until the host had its turn for all of them.
    fn turn(&mut self) -> bool {
        if !self.ended()
            && let Err(error) = self.host.catch_up()
        {
            self.error = Some(error);
        }
        self.sync();
        self.state.along.returns.clear();
        let alone = self.state.windows.len() == 1;
        let mut drew = false;
        for at in 0..self.state.windows.len() {
            if self.ended() {
                break;
            }
            let own = &mut self.state.windows[at];
            if own.drawn && !alone || !own.window.take_due() {
                continue;
            }
            own.drawn = true;
            if let Err(error) = self.say(at, port::Event::Redraw) {
                self.error = Some(error);
            }
            self.state.unveil(at);
            drew = true;
        }
        drew
    }

    fn idle(&mut self) -> sys::Wait {
        if self.ended() {
            return sys::Wait::Quit;
        }
        let wait = self.host.idle();
        for at in 0..self.state.windows.len() {
            let own = &mut self.state.windows[at];
            own.drawn = false;
            if own.window.presented.swap(false, Relaxed) {
                self.state.unveil(at);
            }
        }
        // A window that closes does so before the loop sleeps.
        let closing = self.host.closing();
        if closing {
            self.sync();
        }
        let due = |own: &Own| own.window.due.load(Relaxed);
        match wait {
            Err(error) => {
                self.error = Some(error);
                sys::Wait::Quit
            }
            Ok(_) if self.ended() => sys::Wait::Quit,
            Ok(_) if closing || self.state.windows.iter().any(due) => sys::Wait::Poll,
            Ok(port::Wait::Poll) => sys::Wait::Poll,
            Ok(port::Wait::Until(at)) => sys::Wait::Until(at),
            Ok(port::Wait::Event) => sys::Wait::Message,
        }
    }
}

/// What the person chose in the system for every program. The buttons of a window stand where they always do.
fn taste() -> port::Taste {
    port::Taste {
        dark: sys::dark(),
        ..port::Taste::default()
    }
}

/// Opens the window `options` describe and runs `app` in it, and in every window it names after that, until the last one
/// closes or the host fails.
pub(super) fn run<T: Render + 'static>(mut host: Host<T>) -> Result<(), String> {
    let waker = sys::waker().map_err(failed)?;
    host.mount(move || waker.wake());
    host.suit(taste())?;

    let mut state = State {
        windows: Vec::new(),
        graph: sys::has_altgr(),
        along: carry::Along::default(),
    };
    if host.own.is_window() {
        let decorated = host.decorated();
        let first = state.make(host.own.key, &host.own.options, decorated, None)?;
        host.attach(first.clone())?;
        // The first window is seen while its first frame is drawn: opening a driver takes longer than that, and a
        // program that was just started is to be there at once.
        let shown = first.unshown().take();
        first.window.show(shown.unwrap_or(Show::Normal));
        first.take_due();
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
    // The driver goes with the host.
    runner.host.threads.note();
    runner.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::damage::Regions;
    use port::Window as _;
    use raw_window_handle::RawWindowHandle;

    /// A window of a run, which is not shown.
    fn window() -> Arc<Native> {
        let mut state = State {
            windows: Vec::new(),
            graph: false,
            along: carry::Along::default(),
        };
        let options = WindowOptions::default();
        state.make(1, &options, false, None).unwrap()
    }

    fn prepare(window: &Arc<Native>) -> Arc<dyn port::Pane> {
        window.clone().pane().unwrap().expect("a pane of its own")
    }

    fn itself(pane: &impl HasWindowHandle) -> RawWindowHandle {
        pane.window_handle().unwrap().as_raw()
    }

    fn seen(window: &Native) -> Option<RawWindowHandle> {
        window.panes().seen.as_deref().map(itself)
    }

    #[test]
    fn the_picture_of_a_driver_stays_until_the_next_one_has_presented() {
        let window = window();
        let first = prepare(&window);
        assert_eq!(seen(&window), None);
        window.covers();
        let before = Some(itself(&first));
        assert_eq!(seen(&window), before);
        drop(first);
        let second = prepare(&window);
        assert_eq!(seen(&window), before);
        window.covers();
        assert_eq!(seen(&window), before, "its first frame is on its way");
        window.covers();
        assert_eq!(seen(&window), Some(itself(&second)));
        window.covers();
        assert_eq!(seen(&window), Some(itself(&second)));
    }

    #[test]
    fn a_frame_in_software_ends_what_a_driver_left_and_not_what_one_has_prepared() {
        let window = window();
        let first = prepare(&window);
        window.covers();
        drop(first);
        let mut canvas = window.clone().canvas(false).unwrap();
        let next = prepare(&window);
        canvas
            .frame((8, 8), &mut |pixels, _| {
                pixels.fill(0xFF20_3040);
                window.pre_present_notify();
                Regions::FULL.clipped(8, 8)
            })
            .unwrap();
        assert_eq!(seen(&window), None);
        window.covers();
        assert_eq!(seen(&window), Some(itself(&next)));
    }

    #[test]
    fn a_pane_nobody_drew_in_goes_with_its_driver() {
        let window = window();
        drop(prepare(&window));
        window.covers();
        assert_eq!(seen(&window), None);
    }

    /// One axis: where a window of so many units stands along a side of so many pixels, and how long it is.
    fn along(from: i32, length: u32, side: u32, scale: f32) -> (i32, u32) {
        let place = port::Place {
            key: 0,
            x: from,
            y: 0,
            width: length,
            height: 1,
            reached: true,
        };
        let ((x, _), (width, _)) = pixels(place, (side, 100), scale);
        (x, width)
    }

    #[test]
    fn a_place_in_units_is_exact_in_pixels() {
        // Beside, for a part of the side, by one unit, and over it.
        for (from, at) in [(360, 450), (-160, -200), (330, 413), (-159, -199), (40, 50)] {
            assert_eq!(along(from, 160, 450, 1.25), (at, 200), "{from}");
        }
    }

    #[test]
    fn ends_that_meet_leave_no_gap_where_the_side_is_no_whole_number_of_units() {
        // 361.6 units, which the host counts as 362.
        assert_eq!(along(362, 160, 452, 1.25), (452, 200), "beside its far end");
        assert_eq!(along(202, 160, 452, 1.25), (252, 200), "up to its far end");
        assert_eq!(along(0, 362, 452, 1.25), (0, 452), "from end to end");
        // 201.25 pixels.
        assert_eq!(
            along(-161, 161, 452, 1.25),
            (-201, 201),
            "beside its near end"
        );
    }

    #[test]
    fn a_window_keeps_its_size_along_a_side() {
        for from in 1..200 {
            assert_eq!(along(from, 161, 452, 1.25).1, 201, "{from}");
        }
        assert_eq!(along(5, 1, 452, 0.4).1, 1, "and is never none");
    }
}
