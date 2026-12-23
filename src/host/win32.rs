//! The host on Windows (D-0041).
//!
//! One window and the loop of the thread that made it. The platform crate hears the window's procedure and hands
//! over what it decoded, one report at a time and never while the host is running; this module turns each report
//! into [`port::Event`]s. Between reports the loop sleeps on the thread's queue and on a precise timer set to the
//! nearest deadline; at rest it sleeps without one. While the system holds the loop (a move, a resize, a menu),
//! the host still takes its turn, so the window is drawn as it is resized.

use super::{
    Host, Win, port,
    stroke::{Stroke, Value},
    win32_keys::{Held, Printed, key, modifiers, printable},
};
use crate::{
    Cursor, Modifiers, Monitor, PointerButton, Redraw, Render, ResizeEdge, WindowKind, WindowLevel,
    WindowOptions,
    editor::Composition,
    input::{Point, PointerKind, Tool, Wheel},
};
use std::sync::{Arc, OnceLock};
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

/// The window behind the host's port.
#[derive(Debug)]
struct Native {
    window: Arc<sys::Window>,
    /// Whether the window is shown without taking the keyboard: a notice.
    quiet: bool,
}

impl Native {
    fn scale(&self) -> f32 {
        self.window.dpi() as f32 / UNIT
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
    fn surface_size(&self) -> (u32, u32) {
        self.window.client_size()
    }

    fn scale_factor(&self) -> f64 {
        f64::from(self.window.dpi()) / f64::from(UNIT)
    }

    fn request_redraw(&self) {
        self.window.redraw();
    }

    fn pre_present_notify(&self) {}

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
        self.window.is_maximized()
    }

    fn set_maximized(&self, maximized: bool) {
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
        self.window.show(Show::Minimized);
    }

    fn set_fullscreen(&self, fullscreen: bool) {
        self.window.set_fullscreen(fullscreen);
    }

    fn set_visible(&self, visible: bool) {
        self.window.show(match (visible, self.quiet) {
            (false, _) => Show::Hidden,
            (true, true) => Show::Inactive,
            (true, false) => Show::Normal,
        });
    }

    fn focus(&self) {
        self.window.focus();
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
}

/// What the loop keeps between reports.
struct Runner<T: Render> {
    host: Host<T>,
    window: Arc<sys::Window>,
    /// Kept for as long as the loop runs: the application holds only a weak reference to it.
    _wake: Arc<dyn Fn() + Send + Sync>,
    /// Whether the layout's right Alt selects a third level.
    graph: bool,
    /// The modifiers the host was last told of.
    mods: Modifiers,
    /// Where the mouse last was.
    mouse: Point,
    /// The contacts down, the first of them being the one the host follows.
    contacts: Vec<u32>,
    minimized: bool,
    /// The error that ended the run.
    error: Option<String>,
}

impl<T: Render> Runner<T> {
    fn say(&mut self, event: port::Event) -> Result<(), String> {
        let result = self.host.window_event(event);
        self.host.after_event();
        result
    }

    /// Tells the host which modifiers are held, when they changed.
    fn held(&mut self, mods: Modifiers) -> Result<(), String> {
        if mods == self.mods {
            return Ok(());
        }
        self.mods = mods;
        self.say(port::Event::Modifiers(mods))
    }

    fn mouse(&mut self, mouse: Mouse) -> Result<(), String> {
        let kind = PointerKind::Mouse;
        let place = |x: i32, y: i32| (x as f32, y as f32);
        match mouse {
            Mouse::Enter { x, y } => {
                self.mouse = place(x, y);
                self.say(port::Event::PointerEntered {
                    kind,
                    position: self.mouse,
                })
            }
            Mouse::Move { x, y } => {
                self.mouse = place(x, y);
                self.say(port::Event::PointerMoved {
                    kind,
                    position: self.mouse,
                    primary: true,
                })
            }
            Mouse::Leave => self.say(port::Event::PointerLeft {
                kind,
                position: Some(self.mouse),
            }),
            Mouse::Taken => self.say(port::Event::PointerLeft {
                kind,
                position: None,
            }),
            Mouse::Button {
                button,
                pressed,
                x,
                y,
            } => {
                self.mouse = place(x, y);
                self.say(port::Event::Button {
                    button: match button {
                        MouseButton::Left => port::Button::Contact(kind),
                        MouseButton::Right => port::Button::Secondary(kind),
                        MouseButton::Middle => port::Button::Other(kind, PointerButton::Middle),
                        MouseButton::Extra(1) => port::Button::Other(kind, PointerButton::Back),
                        MouseButton::Extra(2) => port::Button::Other(kind, PointerButton::Forward),
                        MouseButton::Extra(n) => port::Button::Other(kind, PointerButton::Other(n)),
                    },
                    pressed,
                    position: self.mouse,
                    primary: true,
                })
            }
            // The host counts a turn to the left as positive; the system counts one to the right.
            Mouse::Wheel { x, y } => self.say(port::Event::Wheel(Wheel::Lines(-x, y))),
        }
    }

    /// A contact comes over the window as it goes down and leaves as it lifts; a pen is over the window from the
    /// moment it is in range.
    fn contact(
        &mut self,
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
        let known = self.contacts.contains(&id);
        if !known && phase != Phase::Leave {
            self.contacts.push(id);
            self.say(port::Event::PointerEntered { kind, position })?;
        }
        let primary = self.contacts.first() == Some(&id);
        let button = |pressed| port::Event::Button {
            button: port::Button::Contact(kind),
            pressed,
            position,
            primary,
        };
        let gone = match phase {
            Phase::Down => {
                self.say(button(true))?;
                false
            }
            Phase::Move => {
                self.say(port::Event::PointerMoved {
                    kind,
                    position,
                    primary,
                })?;
                false
            }
            Phase::Up => {
                self.say(button(false))?;
                // A pen that lifted is still in range.
                pen.is_none()
            }
            Phase::Leave => known,
        };
        if gone {
            self.contacts.retain(|contact| *contact != id);
            self.say(port::Event::PointerLeft {
                kind,
                position: Some(position),
            })?;
        }
        Ok(())
    }

    fn files(&mut self, files: Files) -> Result<(), String> {
        let unit = self.host.pointer_scale();
        let place = |x: i32, y: i32| unit.map(|unit| (x as f32 / unit, y as f32 / unit));
        match files {
            Files::Over { x, y } => {
                let wanted = place(x, y).is_some_and(|point| self.host.files_hover(Some(point)));
                self.window.accept_files(wanted);
            }
            Files::Left => {
                self.host.files_hover(None);
                self.window.accept_files(false);
            }
            Files::Dropped { paths, x, y } => {
                if let Some(point) = place(x, y) {
                    self.host.files_drop(&paths, point);
                }
                self.window.accept_files(false);
            }
        }
        self.host.after_event();
        Ok(())
    }

    fn heard(&mut self, message: Message) -> Result<(), String> {
        match message {
            Message::Close => self.say(port::Event::Close),
            Message::Paint => self.say(port::Event::Redraw),
            Message::Size { minimized } => {
                if minimized != self.minimized {
                    self.minimized = minimized;
                    self.say(port::Event::Occluded(minimized))?;
                }
                if minimized {
                    // A window in the task bar has no surface to speak of; its state is still news.
                    self.say(port::Event::Moved)
                } else {
                    self.say(port::Event::Reshaped)
                }
            }
            Message::Moved => self.say(port::Event::Moved),
            Message::Focus(focused) => {
                // Keys that changed while another window had the keyboard were not heard.
                self.held(if focused {
                    modifiers(held(sys::held()), self.graph)
                } else {
                    Modifiers::default()
                })?;
                self.say(port::Event::Focused(focused))
            }
            Message::Mouse(mouse) => self.mouse(mouse),
            Message::Contact {
                id,
                pen,
                phase,
                x,
                y,
                ..
            } => self.contact(id, pen, phase, (x as f32, y as f32)),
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
                self.held(modifiers(keys, self.graph))?;
                let stroke = key(
                    vkey,
                    scan,
                    text,
                    dead,
                    keys,
                    self.graph,
                    |shift, caps, third| match sys::printed(vkey, scan, shift, caps, third) {
                        sys::Printed::Nothing => Printed::Nothing,
                        sys::Printed::Text(text) => Printed::Text(text),
                        sys::Printed::Dead(accent) => Printed::Dead(accent),
                    },
                );
                self.say(port::Event::Key {
                    stroke: stroke.keystroke(repeat),
                    pressed,
                })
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
                self.say(port::Event::Key {
                    stroke: stroke.keystroke(false),
                    pressed: true,
                })
            }
            Message::Layout => {
                self.graph = sys::has_altgr();
                Ok(())
            }
            Message::Composing(Composing::Text(text)) => {
                self.say(port::Event::Composition(Some(Composition::Preedit(text))))
            }
            Message::Composing(Composing::Settled(text)) => {
                self.say(port::Event::Composition(Some(Composition::Commit(text))))
            }
            Message::Files(files) => self.files(files),
            Message::Wake => {
                self.host.request_redraw();
                Ok(())
            }
        }
    }
}

impl<T: Render> sys::Handler for Runner<T> {
    fn message(&mut self, message: Message) {
        if self.error.is_some() || self.host.closing {
            return;
        }
        if let Err(error) = self.heard(message) {
            self.error = Some(error);
        }
    }

    fn idle(&mut self) -> sys::Wait {
        if self.error.is_some() || self.host.closing {
            return sys::Wait::Quit;
        }
        match self.host.idle() {
            Err(error) => {
                self.error = Some(error);
                sys::Wait::Quit
            }
            Ok(_) if self.host.closing => sys::Wait::Quit,
            Ok(port::Wait::Poll) => sys::Wait::Poll,
            Ok(port::Wait::Until(at)) => sys::Wait::Until(at),
            Ok(port::Wait::Event) => sys::Wait::Message,
        }
    }
}

/// Opens the window `options` describe and runs `app` in it until the window closes or the host fails.
pub(super) fn run<T: Render + 'static>(options: WindowOptions, app: T) -> Result<(), String> {
    let mut host = Host::new(options, app);
    // The application may ask for a frame before its window exists; the window's waker is known once it does.
    let waker = Arc::new(OnceLock::<sys::Waker>::new());
    let wake: Arc<dyn Fn() + Send + Sync> = {
        let waker = waker.clone();
        Arc::new(move || {
            if let Some(waker) = waker.get() {
                waker.wake();
            }
        })
    };
    host.app.mounted(Redraw(Arc::downgrade(&wake)));

    let options = &host.options;
    let window = sys::Window::open(&sys::Open {
        title: &options.title,
        framed: options
            .decorations
            .unwrap_or_else(|| host.app.caption_height().is_none()),
        resizable: options.resizable,
        transparent: options.transparent,
    })
    .map_err(|error| format!("Win32: {error}"))?;
    let _ = waker.set(window.waker());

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
    let shown = match (options.maximized, quiet) {
        (true, _) => Show::Maximized,
        (false, true) => Show::Inactive,
        (false, false) => Show::Normal,
    };

    let win: Win = Arc::new(Native {
        window: window.clone(),
        quiet,
    });
    host.attach(win)?;
    window.show(shown);
    host.sync_window();

    let runner = sys::run(Runner {
        host,
        window,
        _wake: wake,
        graph: sys::has_altgr(),
        mods: Modifiers::default(),
        mouse: (0., 0.),
        contacts: Vec::new(),
        minimized: false,
        error: None,
    });
    runner.error.map_or(Ok(()), Err)
}
