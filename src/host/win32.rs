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

use super::{
    Host, Win, port,
    stroke::{Stroke, Value},
    win32_keys::{Held, Printed, key, modifiers, printable},
};
use crate::{
    Cursor, Modifiers, Monitor, PointerButton, Render, ResizeEdge, WindowKind, WindowLevel,
    WindowOptions,
    editor::Composition,
    input::{Point, PointerKind, Tool, Wheel},
};
use std::sync::{
    Arc, Mutex, MutexGuard,
    atomic::{AtomicBool, Ordering::Relaxed},
};
use wgpu::rwh::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle};
use xen_win32::{self as sys, Composing, Files, Message, Mouse, MouseButton, Phase, Show};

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

/// A window behind the host's port.
#[derive(Debug)]
struct Native {
    /// What the host calls it.
    key: u32,
    window: sys::Window,
    /// Whether the window is shown without taking the keyboard: a notice.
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
}

impl Native {
    fn scale(&self) -> f32 {
        self.window.dpi() as f32 / UNIT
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

    /// The window has been drawn: it can be seen.
    fn unveil(&self) {
        if self.veiled.swap(false, Relaxed) {
            self.window.veil(false);
        }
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

impl port::Window for Native {
    fn display(&self) -> Arc<dyn port::Display> {
        Arc::new(super::OnlyDisplay)
    }

    fn surface_size(&self) -> (u32, u32) {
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

    fn ime(&self, request: port::Ime) {
        let area = match request {
            port::Ime::Enable(area) => {
                self.window.compose(true);
                area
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
        use sys::Shape as To;
        self.window.set_cursor(match cursor {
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
        });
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

    fn focus(&self) {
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

    fn set_level(&self, level: WindowLevel) {
        self.window.set_topmost(level == WindowLevel::AlwaysOnTop);
    }

    fn takes_windows(&self) -> bool {
        true
    }
}

/// A window, and what the loop keeps for it between two reports.
struct Own {
    window: Arc<Native>,
    /// The modifiers the host was last told are held over it.
    mods: Modifiers,
    /// Where the mouse last was.
    mouse: Point,
    /// The contacts down, the first of them being the one the host follows.
    contacts: Vec<u32>,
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
    ) -> Result<Arc<Native>, String> {
        let window = sys::Window::open(&sys::Open {
            key,
            title: &options.title,
            framed: decorated,
            resizable: options.resizable,
            transparent: options.transparent,
        })
        .map_err(failed)?;

        // The window is sized for the screen the system put it on; a rule of the application's may then move it.
        let scale = window.dpi() as f32 / UNIT;
        let pixels = |units: f32| (units * scale).round().max(1.) as u32;
        window.limit(options.min_size, options.max_size);
        window.resize(pixels(options.size.0), pixels(options.size.1));
        let screen = window.screen();
        let position = options.position.or_else(|| {
            (options.place.as_ref()?)(Monitor {
                position: Some(screen.position),
                size: screen.size,
                scale,
            })
        });
        if let Some((x, y)) = position {
            window.move_to(x, y);
        }
        if options.level == WindowLevel::AlwaysOnTop {
            window.set_topmost(true);
        }
        let quiet = options.kind == WindowKind::Popup;
        let first = match (options.maximized, quiet) {
            (true, _) => Show::Maximized,
            (false, true) => Show::Inactive,
            (false, false) => Show::Normal,
        };
        let window = Arc::new(Native {
            key,
            window,
            quiet,
            unshown: Mutex::new(Some(first)),
            due: AtomicBool::new(false),
            veiled: AtomicBool::new(false),
            presented: AtomicBool::new(false),
        });
        self.windows.push(Own {
            window: window.clone(),
            mods: Modifiers::default(),
            mouse: (0., 0.),
            contacts: Vec::new(),
            minimized: false,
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
    ) -> Result<Win, String> {
        use port::Window as _;
        let window = self.make(key, options, decorated)?;
        if seen {
            window.set_visible(true);
        }
        Ok(window)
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
        pen: Option<bool>,
        phase: Phase,
        position: Point,
    ) -> Result<(), String> {
        let kind = match pen {
            Some(true) => PointerKind::Pen(Tool::Eraser),
            Some(false) => PointerKind::Pen(Tool::Pen),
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
        let button = |pressed| port::Event::Button {
            button: port::Button::Contact(kind),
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
                if std::mem::replace(&mut own.minimized, minimized) != minimized {
                    self.say(at, port::Event::Occluded(minimized))?;
                }
                if minimized {
                    // A window in the task bar has no surface to speak of; its state is still news.
                    self.say(at, port::Event::Moved)
                } else {
                    self.say(at, port::Event::Reshaped)
                }
            }
            Message::Moved => self.say(at, port::Event::Moved),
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

    /// Each window that is due is drawn once before anything else is, so that none waits for another that never rests:
    /// one among several that is due again waits until the host had its turn for all of them.
    fn turn(&mut self) -> bool {
        if !self.ended()
            && let Err(error) = self.host.catch_up()
        {
            self.error = Some(error);
        }
        self.sync();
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
            let window = own.window.clone();
            if let Err(error) = self.say(at, port::Event::Redraw) {
                self.error = Some(error);
            }
            window.unveil();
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
                own.window.unveil();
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

/// Opens the window `options` describe and runs `app` in it, and in every window it names after that, until the last one
/// closes or the host fails.
pub(super) fn run<T: Render + 'static>(options: WindowOptions, app: T) -> Result<(), String> {
    let mut host = Host::new(options, app);
    let waker = sys::waker().map_err(failed)?;
    host.mount(move || waker.wake());

    let mut state = State {
        windows: Vec::new(),
        graph: sys::has_altgr(),
    };
    let first = state.make(host.own.key, &host.own.options, host.decorated())?;
    host.attach(first.clone())?;
    // The first window is seen while its first frame is drawn: opening a driver takes longer than that, and a program
    // that was just started is to be there at once.
    let shown = first.unshown().take();
    first.window.show(shown.unwrap_or(Show::Normal));
    first.take_due();
    // The window goes when the host closes it, not when the run ends.
    drop(first);
    host.sync_window();

    let runner = sys::run(Runner {
        host,
        state,
        over: false,
        error: None,
    });
    runner.error.map_or(Ok(()), Err)
}
