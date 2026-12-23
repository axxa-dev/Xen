//! The host on macOS (D-0041).
//!
//! One window and the application's event loop, which the platform crate runs itself: it takes each event from
//! the queue and sends it on, so the host decides how long the loop sleeps. The crate hands over what it decoded,
//! one report at a time and never while the host is running; this module turns each report into
//! [`port::Event`]s. At rest the loop sleeps until the next event. While the system holds the loop (a resize by
//! the frame), the host still takes its turn, so the window is drawn as it is resized.
//!
//! The system counts in points from the top left of the main screen; the port counts places on the desktop in
//! physical pixels, so those are scaled on the way in and out.

use super::{
    Host, Win,
    appkit_keys::{Held, key, modifier, modifiers},
    port,
};
use crate::{
    Cursor, GesturePhase, Modifiers, Monitor, PointerButton, Redraw, Render, ResizeEdge,
    WindowKind, WindowLevel, WindowOptions,
    editor::Composition,
    input::{Point, PointerKind, Wheel},
};
use std::sync::{Arc, OnceLock};
use wgpu::rwh::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle};
use xen_appkit::{self as sys, Files, Message, Mouse, MouseButton, Phase};

/// The window behind the host's port.
#[derive(Debug)]
struct Native {
    window: Arc<sys::Window>,
    /// Whether the window is shown without taking the keyboard: a notice.
    quiet: bool,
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
        let (width, height) = self.window.size();
        let scale = self.window.scale();
        let pixels = |points: f64| (points * scale).round().max(0.) as u32;
        (pixels(width), pixels(height))
    }

    fn scale_factor(&self) -> f64 {
        self.window.scale()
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
        self.window.minimize();
    }

    fn set_fullscreen(&self, fullscreen: bool) {
        self.window.set_fullscreen(fullscreen);
    }

    fn set_visible(&self, visible: bool) {
        self.window.show(visible, !self.quiet);
    }

    fn focus(&self) {
        self.window.focus();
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

fn gesture(phase: Phase) -> GesturePhase {
    match phase {
        Phase::Began => GesturePhase::Start,
        Phase::Changed => GesturePhase::Update,
        Phase::Ended => GesturePhase::End,
        Phase::Cancelled => GesturePhase::Cancel,
    }
}

/// What the loop keeps between reports.
struct Runner<T: Render> {
    host: Host<T>,
    window: Arc<sys::Window>,
    /// Kept for as long as the loop runs: the application holds only a weak reference to it.
    _wake: Arc<dyn Fn() + Send + Sync>,
    /// The modifiers the host was last told of.
    mods: Modifiers,
    /// The modifier keys that are down, by the system's numbers.
    down: Vec<u16>,
    /// Where the mouse last was, in physical pixels.
    mouse: Point,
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

    /// A place of the view, in physical pixels.
    fn place(&self, x: f64, y: f64) -> Point {
        let scale = self.window.scale();
        ((x * scale) as f32, (y * scale) as f32)
    }

    fn mouse(&mut self, mouse: Mouse) -> Result<(), String> {
        let kind = PointerKind::Mouse;
        match mouse {
            Mouse::Enter { x, y } => {
                self.mouse = self.place(x, y);
                self.say(port::Event::PointerEntered {
                    kind,
                    position: self.mouse,
                })
            }
            Mouse::Move { x, y } => {
                self.mouse = self.place(x, y);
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
            Mouse::Button {
                button,
                pressed,
                x,
                y,
            } => {
                self.mouse = self.place(x, y);
                self.say(port::Event::Button {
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
                    position: self.mouse,
                    primary: true,
                })
            }
            Mouse::Scroll { x, y, precise } => {
                let travel = if precise {
                    let (x, y) = self.place(x, y);
                    Wheel::Pixels(x, y)
                } else {
                    Wheel::Lines(x as f32, y as f32)
                };
                self.say(port::Event::Wheel(travel))
            }
        }
    }

    fn files(&mut self, files: Files) -> Result<(), String> {
        let unit = self.host.pointer_scale();
        let scale = self.window.scale();
        let place = |x: f64, y: f64| {
            unit.map(|unit| ((x * scale) as f32 / unit, (y * scale) as f32 / unit))
        };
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
            Message::Size => self.say(port::Event::Reshaped),
            Message::Moved => self.say(port::Event::Moved),
            Message::Occluded(occluded) => self.say(port::Event::Occluded(occluded)),
            Message::Focus(focused) => {
                if !focused {
                    // Keys that come up while another window has the keyboard are not heard.
                    self.down.clear();
                    self.held(Modifiers::default())?;
                }
                self.say(port::Event::Focused(focused))
            }
            Message::Mouse(mouse) => self.mouse(mouse),
            Message::Pinch { delta, phase } => self.say(port::Event::Pinch {
                delta: delta as f32,
                phase: gesture(phase),
            }),
            // The system counts degrees anticlockwise; a scene turns clockwise, in radians.
            Message::Rotate { delta, phase } => self.say(port::Event::Rotation {
                delta: -(delta as f32).to_radians(),
                phase: gesture(phase),
            }),
            Message::Key {
                code,
                pressed,
                repeat,
                text,
                plain,
                held: keys,
            } => {
                let keys = held(keys);
                self.held(modifiers(keys))?;
                let stroke = key(code, text, plain, keys);
                self.say(port::Event::Key {
                    stroke: stroke.keystroke(repeat),
                    pressed,
                })
            }
            Message::Modifier { code, held: keys } => {
                let keys = held(keys);
                let pressed = modifier(code, keys, &mut self.down);
                self.held(modifiers(keys))?;
                let Some(pressed) = pressed else {
                    return Ok(());
                };
                let stroke = key(code, String::new(), String::new(), keys);
                self.say(port::Event::Key {
                    stroke: stroke.keystroke(false),
                    pressed,
                })
            }
            Message::Composing(text) => {
                self.say(port::Event::Composition(Some(Composition::Preedit(text))))
            }
            Message::Settled(text) => {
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
            Ok(port::Wait::Event) => sys::Wait::Event,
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
    .ok_or("AppKit: a window opens on the main thread only")?;
    let _ = waker.set(window.waker());

    let points = |(width, height): (f32, f32)| (f64::from(width), f64::from(height));
    window.limit(options.min_size.map(points), options.max_size.map(points));
    window.resize(options.size.0.into(), options.size.1.into());
    // A window goes where it was asked to, or where a rule of the application's puts it on its screen, or in
    // the middle of that screen.
    let position = options.position.or_else(|| {
        let screen = window.screen()?;
        let pixels = |points: f64| points * screen.scale;
        (options.place.as_ref()?)(Monitor {
            position: Some((
                pixels(screen.position.0).round() as i32,
                pixels(screen.position.1).round() as i32,
            )),
            size: (
                pixels(screen.size.0).round() as u32,
                pixels(screen.size.1).round() as u32,
            ),
            scale: screen.scale as f32,
        })
    });
    match position {
        Some((x, y)) => {
            let scale = window.scale();
            window.move_to(f64::from(x) / scale, f64::from(y) / scale);
        }
        None => window.center(),
    }
    if options.level == WindowLevel::AlwaysOnTop {
        window.set_floating(true);
    }
    let quiet = options.kind == WindowKind::Popup;
    let maximized = options.maximized;

    let win: Win = Arc::new(Native {
        window: window.clone(),
        quiet,
    });
    host.attach(win)?;
    window.show(true, !quiet);
    if maximized {
        window.zoom(true);
    }
    host.sync_window();

    let runner = sys::run(Runner {
        host,
        window,
        _wake: wake,
        mods: Modifiers::default(),
        down: Vec::new(),
        mouse: (0., 0.),
        error: None,
    });
    runner.error.map_or(Ok(()), Err)
}
