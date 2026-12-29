use crate::input::{Command, Input as InputState, Point, PointerKind, pointer};
#[cfg(not(target_os = "android"))]
use crate::input::{Wheel, logical_key, wheel};
use crate::{
    gpu::{self, Device, Gpu},
    *,
};
use std::{sync::Arc, time::Instant};

#[cfg(target_os = "android")]
mod android;
#[cfg(test)]
mod android_tests;
#[cfg(target_os = "macos")]
mod appkit;
#[cfg(any(target_os = "macos", all(test, not(target_os = "android"))))]
mod appkit_keys;
#[cfg(not(target_os = "android"))]
mod attached;
#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
mod bus;
mod buttons;
#[cfg(not(target_os = "android"))]
mod carry;
mod content;
#[cfg(not(target_os = "android"))]
mod driver;
#[cfg(not(target_os = "android"))]
mod front;
#[cfg(not(target_os = "android"))]
pub(super) mod headless;
#[cfg(not(target_os = "android"))]
mod inside;
#[cfg(not(target_os = "android"))]
mod keyboard;
#[cfg(not(target_os = "android"))]
mod outlets;
#[cfg(not(target_os = "android"))]
mod port;
#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
mod portal;
#[cfg(not(target_os = "android"))]
mod pull;
#[cfg(not(target_os = "android"))]
mod requests;
#[cfg(not(target_os = "android"))]
mod satellites;
#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
pub(crate) mod selection;
mod sense;
#[cfg(not(target_os = "android"))]
mod stroke;
#[cfg(test)]
mod tests;
#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
mod unix;
#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
mod wayland;
#[cfg(windows)]
mod win32;
#[cfg(any(windows, all(test, not(target_os = "android"))))]
mod win32_keys;
#[cfg(not(target_os = "android"))]
mod windows;
#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
mod x11;
#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
mod xkb;
#[cfg(target_os = "android")]
pub(crate) type Win = Arc<android::Window>;
#[cfg(not(target_os = "android"))]
pub(crate) type Win = Arc<dyn port::Window>;

/// The display of a system on which every process has the same one.
#[cfg(any(windows, target_os = "macos", target_os = "android"))]
#[derive(Debug)]
pub(crate) struct OnlyDisplay;

#[cfg(any(windows, target_os = "macos", target_os = "android"))]
impl raw_window_handle::HasDisplayHandle for OnlyDisplay {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        #[cfg(windows)]
        let handle = raw_window_handle::DisplayHandle::windows();
        #[cfg(target_os = "macos")]
        let handle = raw_window_handle::DisplayHandle::appkit();
        #[cfg(target_os = "android")]
        let handle = raw_window_handle::DisplayHandle::android();
        Ok(handle)
    }
}

#[cfg(any(test, target_os = "android"))]
fn android_ime<T, E: std::fmt::Display>(
    requested: bool,
    build: impl FnOnce() -> Result<T, E>,
) -> Result<Option<T>, String> {
    requested
        .then(build)
        .transpose()
        .map_err(|error| format!("Android text input bridge: {error}"))
}

#[cfg(any(test, target_os = "android"))]
enum AndroidEditor<'a> {
    Active(&'a Editor),
    Pending,
    Hide,
}

#[cfg(any(test, target_os = "android"))]
fn android_editor<'a, T: Render>(
    app: &'a mut content::Both<T>,
    scene: &Scene<T::Action>,
) -> AndroidEditor<'a> {
    match app.editor() {
        Some((_, editor)) => AndroidEditor::Active(editor),
        // Blur happens on Down, activation on Up. Hiding on an intervening
        // feedback frame lets the old IME hide dismiss the replacement field.
        None if scene.feedback.pressed.is_some() => AndroidEditor::Pending,
        None => AndroidEditor::Hide,
    }
}

enum Interaction<A> {
    Press(PointerKind, Point),
    Move(PointerKind, Point),
    Release(PointerKind, Point),
    Leave(PointerKind, Option<Point>),
    #[cfg(any(test, target_os = "android"))]
    AndroidWheel(Point, Point),
    Command(Command<A>),
}

#[cfg(not(target_os = "android"))]
impl<A> Interaction<A> {
    /// Where the pointer is, if it is of one that is anywhere.
    fn point(&self) -> Option<Point> {
        match self {
            Self::Press(_, point) | Self::Move(_, point) | Self::Release(_, point) => Some(*point),
            Self::Leave(_, point) => *point,
            _ => None,
        }
    }

    /// The same at another place.
    fn placed(mut self, to: Point) -> Self {
        match &mut self {
            Self::Press(_, point) | Self::Move(_, point) | Self::Release(_, point) => *point = to,
            Self::Leave(_, Some(point)) => *point = to,
            _ => {}
        }
        self
    }
}

// Only a consumed key has an effect. Android must acknowledge it before
// dispatching an input event, executing a command or presenting a frame.
enum KeyEffect<A> {
    Redraw,
    Input(A, Input),
    Command(Command<A>),
}

/// What a window owes after an event whose frame was put off.
#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum PutOff {
    Nothing,
    /// The frame.
    Frame,
    /// The frame, and the targets the next event looks for: the scene is older than what the application is.
    Targets,
}

#[derive(PartialEq, Eq)]
enum PendingScroll {
    None,
    Drag,
    #[cfg(not(target_os = "android"))]
    Wheel,
}

enum Surface {
    #[cfg(target_os = "android")]
    AndroidCpu(crate::android_cpu::AndroidCpu),
    /// The last field is whether the alpha of a pixel says how much is seen of what lies behind the window.
    #[cfg(not(target_os = "android"))]
    Cpu(Box<dyn port::Canvas>, crate::damage::History, bool),
    Gpu(Box<Gpu>),
    /// None: an outlet is given the scene, or the window around this one paints it.
    #[cfg(not(target_os = "android"))]
    Scene,
}
/// What a redraw notification tells of where it came from (D-0039). A frame that changed no pixel keeps the
/// previous presentation only where the host can tell its own request from the system's need.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Provenance {
    /// A notification may be the system's or the answer to the host's own request, and nothing says which: every
    /// frame is presented (a Linux window that is neither X11 nor Wayland).
    #[default]
    Mixed,
    /// The host is told which frames the system needs, apart from the ones it asked for itself: Wayland reports
    /// the first as [`port::Event::Redraw`] and the second as [`port::Event::Requested`], and Android's loop
    /// says [`Repaint::owed`] for each event of the activity that needs the surface painted.
    #[cfg_attr(
        any(target_os = "windows", target_os = "macos"),
        allow(
            dead_code,
            reason = "these hosts are not told where a redraw came from"
        )
    )]
    Told,
    /// The host draws the frames an application asks for itself, apart from the system's notifications, so every
    /// notification is the system's (X11, Windows, macOS).
    #[cfg_attr(
        target_os = "android",
        allow(dead_code, reason = "Android's loop draws every frame itself")
    )]
    Local,
}

/// A prepared frame is compared with the previous *preparation*. It is safe to reuse it
/// only while that preparation still represents this window's last successful presentation.
#[derive(Default)]
struct Repaint {
    source: Provenance,
    pending: std::cell::Cell<bool>,
    /// Whether the scene is the one the next frame shows: nothing asked for another since it was composed.
    fresh: std::cell::Cell<bool>,
    always: bool,
    presented: Option<(u32, u32, f32)>,
    /// The surface the scene was composed for, and its scale.
    composed: Option<(u32, u32, f32)>,
}

impl Repaint {
    #[cfg(not(target_os = "android"))]
    fn window_event(&mut self, event: &port::Event) {
        // Never infer provenance from an outstanding application request. A system may fold
        // Expose and the answer to request_redraw into the very same notification.
        match event {
            port::Event::Redraw if self.source != Provenance::Mixed => self.presented = None,
            port::Event::Reshaped | port::Event::Occluded(_) => self.presented = None,
            _ => {}
        }
    }

    /// The system needs the surface painted, whatever the next frame changes.
    #[cfg(any(target_os = "android", test))]
    fn owed(&mut self) {
        self.presented = None;
    }

    fn present(
        &mut self,
        viewport: (u32, u32, f32),
        damage: crate::damage::Regions,
        submit: impl FnOnce(bool) -> Result<bool, String>,
    ) -> Result<(), String> {
        let full = self.presented != Some(viewport);
        if self.source != Provenance::Mixed && !self.always && !full && damage.is_empty() {
            return Ok(());
        }
        // A timeout, occlusion, fallback or failed acquisition must not bless these pixels.
        self.presented = None;
        if submit(full)? {
            self.presented = Some(viewport);
        }
        Ok(())
    }
}

struct Capture<A> {
    owner: PointerKind,
    target: A,
    drag: Drag,
    /// Where the pointer went down, in the units of the drag.
    #[cfg(not(target_os = "android"))]
    origin: Point,
}

impl<A> Capture<A> {
    /// The target took a gesture as it was offered: `drag` is where the pointer went down.
    fn new(owner: PointerKind, target: A, drag: Drag) -> Self {
        Self {
            owner,
            target,
            #[cfg(not(target_os = "android"))]
            origin: drag.point,
            drag,
        }
    }
}

#[cfg(not(target_os = "android"))]
struct Manual {
    now: Instant,
    /// Whether the application woke the host since the last frame.
    woken: Arc<std::sync::atomic::AtomicBool>,
}

/// What a window has of its own. The host works for one window at a time, the window at hand.
struct Own<A> {
    /// The platform's name for it. A name is never given to another window.
    #[cfg(not(target_os = "android"))]
    key: u32,
    /// The application's name for it; `None` is the window of the run (D-0050).
    #[cfg(not(target_os = "android"))]
    id: Option<A>,
    /// Whether a person sees it. One that is only made ready is composed and not presented.
    #[cfg(not(target_os = "android"))]
    seen: bool,
    /// It was asked to the front before anybody saw it (D-0061).
    #[cfg(not(target_os = "android"))]
    comes: bool,
    /// Where it is to stand (D-0056), and against which window it does stand, if it is attached to one.
    #[cfg(not(target_os = "android"))]
    stand: window::Stand<A>,
    #[cfg(not(target_os = "android"))]
    against: Option<port::Against>,
    /// Whether and where the system took it from the desktop.
    #[cfg(not(target_os = "android"))]
    dismissal: attached::Dismissal,
    #[cfg(not(target_os = "android"))]
    options: WindowOptions,
    #[cfg(not(target_os = "android"))]
    caption_press: Option<(Instant, Point)>,
    /// The pointer shape last given to the window.
    #[cfg(not(target_os = "android"))]
    cursor: Cursor,
    /// Whether the platform reported the window fully covered.
    #[cfg(not(target_os = "android"))]
    occluded: bool,
    /// Whether the person or the application asked for the window to close. The platform loop ends on it.
    #[cfg(not(target_os = "android"))]
    closing: bool,
    /// Whether the application accepted the last point files were held over.
    #[cfg(not(target_os = "android"))]
    files_wanted: bool,
    /// The window inside this one that was told of it, and where it is.
    #[cfg(not(target_os = "android"))]
    files_in: Option<(u32, inside::At)>,
    /// What the application was last told about the window.
    window: Option<WindowState>,
    senses: sense::Senses<A>,
    /// How a GPU renderer's frames reach the screen, on every platform.
    presentation: crate::Presentation,
    repaint: Repaint,
    active: Option<(Win, Surface)>,
    /// Its surface of the driver that is being opened, if the adapter was chosen by this window (D-0062).
    #[cfg(not(target_os = "android"))]
    prepared: Option<Box<gpu::Target>>,
    focused: Option<bool>,
    scene: Scene<A>,
    raster: Raster,
    input: InputState<A>,
    captured: Option<Capture<A>>,
    buttons: buttons::Buttons<A>,
    pending_scroll: PendingScroll,
    /// The field the system's text input was told of, by its window and its name there.
    #[cfg(not(target_os = "android"))]
    written: Option<keyboard::Written<(u32, A)>>,
    /// System scale of the frame being composed, for [`Scene::system_scale`].
    dpi: f32,
    due: Option<Instant>,
    /// An event asked for a frame and more events were waiting behind it: the frame is drawn after the last of them.
    #[cfg(not(target_os = "android"))]
    put_off: PutOff,
    /// The satellites of the window's last frame (D-0044), and where the window was last told they stand.
    #[cfg(not(target_os = "android"))]
    satellites: Vec<satellites::Satellite<A>>,
    #[cfg(not(target_os = "android"))]
    places: Vec<port::Place>,
    /// The name the next new satellite is given for the platform's side.
    #[cfg(not(target_os = "android"))]
    next_satellite: u32,
    /// The satellite whose scene and input stand in for the window's, with its bounds.
    #[cfg(not(target_os = "android"))]
    beside: Option<(A, Rect)>,
    /// The satellite the mouse or the pen is over: the pointer has the shape asked for there.
    #[cfg(not(target_os = "android"))]
    over: Option<u32>,
    /// What shows the window, if it is not the desktop (D-0052), and what could be done in the scenes that were seen in
    /// any outlet.
    #[cfg(not(target_os = "android"))]
    outlet: Option<outlets::Through<A>>,
    #[cfg(not(target_os = "android"))]
    past: outlets::Past<A>,
    /// Where it is, if it stands inside another (D-0056).
    #[cfg(not(target_os = "android"))]
    room: Option<inside::Room>,
    /// The pointers that are in windows inside this one, and through which place those came that are in this one.
    #[cfg(not(target_os = "android"))]
    guests: Vec<inside::Guest>,
    #[cfg(not(target_os = "android"))]
    hand: inside::Hand,
    /// How often it was composed, and as of when its last frame showed it.
    #[cfg(not(target_os = "android"))]
    edition: u64,
    #[cfg(not(target_os = "android"))]
    shown: u64,
    /// The windows that frame showed inside, however deep, each with its edition then.
    #[cfg(not(target_os = "android"))]
    shows: Vec<(u32, u64)>,
    /// A person holds it by its frame, and it is not the system's to move.
    #[cfg(not(target_os = "android"))]
    pull: Option<pull::Pull>,
    /// Whether the system's keyboard is with this window, and which of those that share it has it.
    #[cfg(not(target_os = "android"))]
    keyboard: keyboard::Keyboard<A>,
    /// Who pressed or typed in it last.
    #[cfg(not(target_os = "android"))]
    by: Option<requests::Who>,
}

impl<A: Copy + Eq> Own<A> {
    /// What the next frame shows of the input, and of whether what is typed comes here.
    fn feedback(&self) -> Feedback<A> {
        Feedback {
            window_focused: self.focused == Some(true),
            ..self.input.feedback(&self.scene)
        }
    }

    fn new(options: WindowOptions) -> Self {
        let presentation = options.presentation;
        let repaint = Repaint {
            always: options.present_unchanged,
            ..Default::default()
        };
        // On Android the system sizes the one surface, and takes the Activity label from the manifest.
        #[cfg(target_os = "android")]
        drop(options);
        Self {
            #[cfg(not(target_os = "android"))]
            key: 0,
            #[cfg(not(target_os = "android"))]
            id: None,
            #[cfg(not(target_os = "android"))]
            seen: true,
            #[cfg(not(target_os = "android"))]
            comes: false,
            #[cfg(not(target_os = "android"))]
            stand: window::Stand::Free,
            #[cfg(not(target_os = "android"))]
            against: None,
            #[cfg(not(target_os = "android"))]
            dismissal: Default::default(),
            #[cfg(not(target_os = "android"))]
            options,
            #[cfg(not(target_os = "android"))]
            caption_press: None,
            #[cfg(not(target_os = "android"))]
            cursor: Cursor::Default,
            #[cfg(not(target_os = "android"))]
            occluded: false,
            #[cfg(not(target_os = "android"))]
            closing: false,
            #[cfg(not(target_os = "android"))]
            files_wanted: false,
            #[cfg(not(target_os = "android"))]
            files_in: None,
            window: None,
            senses: Default::default(),
            presentation,
            repaint,
            active: None,
            #[cfg(not(target_os = "android"))]
            prepared: None,
            focused: None,
            scene: Scene::default(),
            raster: Raster::new(),
            input: InputState::default(),
            captured: None,
            buttons: Default::default(),
            pending_scroll: PendingScroll::None,
            #[cfg(not(target_os = "android"))]
            written: None,
            dpi: 1.,
            due: None,
            #[cfg(not(target_os = "android"))]
            put_off: PutOff::Nothing,
            #[cfg(not(target_os = "android"))]
            satellites: Vec::new(),
            #[cfg(not(target_os = "android"))]
            places: Vec::new(),
            #[cfg(not(target_os = "android"))]
            next_satellite: 0,
            #[cfg(not(target_os = "android"))]
            beside: None,
            #[cfg(not(target_os = "android"))]
            over: None,
            #[cfg(not(target_os = "android"))]
            outlet: None,
            #[cfg(not(target_os = "android"))]
            past: Default::default(),
            #[cfg(not(target_os = "android"))]
            room: None,
            #[cfg(not(target_os = "android"))]
            guests: Vec::new(),
            #[cfg(not(target_os = "android"))]
            hand: Default::default(),
            #[cfg(not(target_os = "android"))]
            edition: 0,
            #[cfg(not(target_os = "android"))]
            shown: 0,
            #[cfg(not(target_os = "android"))]
            shows: Vec::new(),
            #[cfg(not(target_os = "android"))]
            pull: None,
            #[cfg(not(target_os = "android"))]
            keyboard: Default::default(),
            #[cfg(not(target_os = "android"))]
            by: None,
        }
    }
}

impl<A> Own<A> {
    /// Asks for a frame of this window. `manual` is a host whose frames are composed on demand.
    fn request_redraw(&self, manual: bool) {
        self.repaint.fresh.set(false);
        self.request_show(manual);
    }

    /// Asks for the window to be shown again with the scene it has: something inside it changed.
    fn request_show(&self, manual: bool) {
        if manual {
            self.repaint.pending.set(true);
        } else if let Some((win, _)) = &self.active {
            if self.repaint.source == Provenance::Local && !self.waits() {
                self.repaint.pending.set(true);
            } else {
                win.request_redraw();
            }
        }
    }

    /// None stands inside another here.
    #[cfg(target_os = "android")]
    fn units(&self) -> Option<(f32, f32)> {
        None
    }

    /// Whether the system has a window for it whose surface has no size: Windows takes that from one that is put away.
    #[cfg(not(target_os = "android"))]
    fn is_flat(&self) -> bool {
        self.active.as_ref().is_some_and(|(win, _)| {
            let (width, height) = win.surface_size();
            width == 0 || height == 0
        })
    }

    /// Whether presenting would wait for the system, which says when it is ready for a frame.
    fn waits(&self) -> bool {
        #[cfg(not(target_os = "android"))]
        if let Some((win, surface)) = &self.active {
            let blocks = matches!(surface, Surface::Gpu(gpu) if gpu.waits());
            return !win.takes_frames() || blocks && win.awaits();
        }
        false
    }
}

struct Host<T: Render> {
    /// The application, with what is in the window at hand.
    app: content::Both<T>,
    origin: Instant,
    #[cfg(not(target_os = "android"))]
    manual: Option<Manual>,
    plan: renderer::Plan,
    /// The graphics device every window draws on: the first one opens it.
    device: Option<Device>,
    /// Those before it, until every window has let go of them.
    #[cfg(windows)]
    left: Vec<Device>,
    /// While that is opened, and the windows are drawn in software (D-0062).
    #[cfg(not(target_os = "android"))]
    opening: Option<driver::Opening>,
    #[cfg(not(target_os = "android"))]
    threads: Arc<driver::Threads>,
    /// When a device that had worked was last replaced by another of the same renderer.
    renewed: Option<Instant>,
    #[cfg(target_os = "android")]
    ime: Option<xen_android_ime::Ime>,
    /// The window at hand.
    own: Box<Own<T::Action>>,
    /// The free windows that are not at hand (D-0050), or the first window while one of them is.
    #[cfg(not(target_os = "android"))]
    #[allow(
        clippy::vec_box,
        reason = "one of them and the window at hand exchange their boxes at every turn"
    )]
    others: Vec<Box<Own<T::Action>>>,
    /// What the application named last; kept for its memory.
    #[cfg(not(target_os = "android"))]
    named: std::cell::Cell<Vec<window::Named<T::Action>>>,
    /// The free windows that closed while the application still names them.
    #[cfg(not(target_os = "android"))]
    dismissed: Vec<T::Action>,
    /// What the windows are called that were given a title since they opened: it goes with them wherever they stand.
    #[cfg(not(target_os = "android"))]
    titles: Vec<(T::Action, String)>,
    #[cfg(not(target_os = "android"))]
    next_key: u32,
    /// Whether the platform opens free windows, and attached ones.
    #[cfg(not(target_os = "android"))]
    opens: bool,
    #[cfg(not(target_os = "android"))]
    attaches: bool,
    /// Whether the application was told which renderer draws.
    #[cfg(not(target_os = "android"))]
    settled: bool,
    /// Whether it has a window under the pointer while something is carried.
    #[cfg(not(target_os = "android"))]
    carries_windows: bool,
    /// What the person chose in the system for every program, as every window is told it.
    #[cfg(not(target_os = "android"))]
    taste: port::Taste,
    /// What the application carries over its windows (D-0051).
    #[cfg(not(target_os = "android"))]
    carrying: Option<carry::Carrying<T::Action>>,
    #[cfg(not(target_os = "android"))]
    front: front::Front,
    /// More that the platform heard waits behind the event the host is told of.
    #[cfg(not(target_os = "android"))]
    more: bool,
    /// Which way the Tab key goes, and how many windows it went through that have no stop.
    #[cfg(not(target_os = "android"))]
    backwards: bool,
    #[cfg(not(target_os = "android"))]
    passed: usize,
    /// The window of which the platform tells something now: whoever did it has that one's keyboard and clipboard.
    #[cfg(not(target_os = "android"))]
    hearing: Option<u32>,
    /// What the frame that is being drawn shows inside so far, and a list of windows that is kept for its memory.
    #[cfg(not(target_os = "android"))]
    showing: Vec<(u32, u64)>,
    #[cfg(not(target_os = "android"))]
    around: std::cell::Cell<Vec<u32>>,
    /// Whether the application asked for a frame from outside of its hooks since the host last looked.
    #[cfg(not(target_os = "android"))]
    asked: Arc<std::sync::atomic::AtomicBool>,
    /// What ends the platform's sleep, for whom the host gave it to; and what keeps it, and what the application asks
    /// by, for as long as the host lives.
    #[cfg(not(target_os = "android"))]
    wake: std::sync::Weak<dyn Fn() + Send + Sync>,
    #[cfg(not(target_os = "android"))]
    wakers: Option<[Arc<dyn Fn() + Send + Sync>; 2]>,
}
impl<T: Render> Host<T> {
    fn new(options: WindowOptions, app: T) -> Self {
        let preference = options.renderer;
        let own = Box::new(Own::new(options));
        Self {
            app: content::Both::new(app),
            origin: own.scene.now(),
            #[cfg(not(target_os = "android"))]
            manual: None,
            plan: renderer::Plan::new(preference),
            device: None,
            #[cfg(windows)]
            left: Vec::new(),
            #[cfg(not(target_os = "android"))]
            opening: None,
            #[cfg(not(target_os = "android"))]
            threads: Default::default(),
            renewed: None,
            #[cfg(target_os = "android")]
            ime: None,
            own,
            #[cfg(not(target_os = "android"))]
            others: Vec::new(),
            #[cfg(not(target_os = "android"))]
            named: Default::default(),
            #[cfg(not(target_os = "android"))]
            dismissed: Vec::new(),
            #[cfg(not(target_os = "android"))]
            titles: Vec::new(),
            #[cfg(not(target_os = "android"))]
            next_key: 1,
            #[cfg(not(target_os = "android"))]
            opens: false,
            #[cfg(not(target_os = "android"))]
            attaches: false,
            #[cfg(not(target_os = "android"))]
            settled: false,
            #[cfg(not(target_os = "android"))]
            carries_windows: false,
            #[cfg(not(target_os = "android"))]
            taste: port::Taste::default(),
            #[cfg(not(target_os = "android"))]
            carrying: None,
            #[cfg(not(target_os = "android"))]
            front: Default::default(),
            #[cfg(not(target_os = "android"))]
            more: false,
            #[cfg(not(target_os = "android"))]
            backwards: false,
            #[cfg(not(target_os = "android"))]
            passed: 0,
            #[cfg(not(target_os = "android"))]
            hearing: None,
            #[cfg(not(target_os = "android"))]
            showing: Vec::new(),
            #[cfg(not(target_os = "android"))]
            around: Default::default(),
            #[cfg(not(target_os = "android"))]
            asked: Default::default(),
            #[cfg(not(target_os = "android"))]
            wake: std::sync::Weak::<fn()>::new(),
            #[cfg(not(target_os = "android"))]
            wakers: None,
        }
    }

    /// One that has no window until the application names one (D-0058), on a platform that opens them.
    #[cfg(not(target_os = "android"))]
    fn without_window(renderer: Renderer, app: T) -> Self {
        let mut host = Self::new(WindowOptions::default().renderer(renderer), app);
        host.own.leave_empty();
        host.opens = true;
        host
    }

    /// Tells the application that it runs. `wake` ends the platform's sleep, from any thread; it is called no more once
    /// the host is gone.
    #[cfg(not(target_os = "android"))]
    fn mount(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let (asked, end_sleep) = (self.asked.clone(), wake.clone());
        let ask: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            asked.store(true, std::sync::atomic::Ordering::Release);
            end_sleep();
        });
        self.wake = Arc::downgrade(&wake);
        let desk = Arc::new(handover::Desk::new(self.wake.clone()));
        let redraw = Redraw {
            wake: Arc::downgrade(&ask),
            desk: Arc::downgrade(&desk),
        };
        self.wakers = Some([wake, ask]);
        self.front.desk = Some(desk);
        self.app.mounted(redraw);
    }

    /// Whether the scene at hand is the window's, and not a satellite's that stands in for it.
    fn in_window(&self) -> bool {
        #[cfg(not(target_os = "android"))]
        if self.own.beside.is_some() {
            return false;
        }
        true
    }

    /// The editor of the scene at hand: an editor belongs to the window, so a satellite has none.
    fn scene_editor(&mut self) -> Option<(T::Action, &mut Editor)> {
        if self.in_window() {
            self.app.editor()
        } else {
            None
        }
    }

    /// Has the application compose the scene at hand: the window's, or the one of the satellite that stands in.
    fn render_scene(&mut self, bounds: Rect) -> Option<Duration> {
        #[cfg(not(target_os = "android"))]
        if let Some((id, _)) = self.own.beside {
            return self.app.render_satellite(id, &mut self.own.scene, bounds);
        }
        self.app.render(&mut self.own.scene, bounds)
    }

    /// Gives the window at hand its place on the screen, and tells the application which renderer draws there.
    fn attach(&mut self, win: Win) -> Result<(), String> {
        self.surface(win)?;
        self.renderer_settled();
        #[cfg(not(target_os = "android"))]
        self.appeared();
        Ok(())
    }

    /// Gives every window a surface of the renderer the plan has now: they share it, so they change it together.
    fn reattach(&mut self) -> Result<(), String> {
        self.leave_device();
        self.renew()?;
        #[cfg(not(target_os = "android"))]
        self.renew_others()?;
        self.renderer_settled();
        Ok(())
    }

    /// Has no window drawn on the device any more. It ends here, but on Windows beside the loop, which would wait for two
    /// seconds for some of the drivers there (`Threads::end`).
    fn leave_device(&mut self) {
        #[cfg(windows)]
        self.left.extend(self.device.take());
        #[cfg(not(windows))]
        {
            self.device = None;
        }
    }

    /// The application asked for another renderer.
    fn change_renderer(&mut self, preference: Renderer) -> Result<(), String> {
        let plan = renderer::Plan::new(preference);
        #[cfg(not(target_os = "android"))]
        self.demand(preference);
        #[cfg(not(target_os = "android"))]
        if self.opening.is_some() {
            // The same is on its way.
            if preference == self.plan.preference {
                return Ok(());
            }
            self.plan = plan;
            return self.open_another();
        }
        let reuse = plan.status.active == self.plan.status.active
            && !(preference == Renderer::Auto && self.plan.status.software_adapter);
        if reuse {
            let cpu = self.plan.status.software_adapter;
            self.plan = plan;
            self.plan.status.software_adapter = cpu;
            self.app.renderer_changed(self.plan.status.clone());
            Ok(())
        } else {
            self.plan = plan;
            self.reattach()
        }
    }

    /// A new surface for the window at hand, if it has one. Returns whether the renderer had to change for it.
    fn renew(&mut self) -> Result<bool, String> {
        let win = match &self.own.active {
            #[cfg(not(target_os = "android"))]
            Some((_, Surface::Scene)) => return Ok(false),
            Some((win, _)) => win.clone(),
            None => return Ok(false),
        };
        self.detach();
        self.surface(win)
    }

    /// Tells the application which renderer draws, unless that is still to be seen: then it is told once it is.
    fn renderer_settled(&mut self) {
        #[cfg(not(target_os = "android"))]
        {
            self.surfaces_changed();
            self.settled = self.opening.is_none();
            if !self.settled {
                return;
            }
        }
        log::info!(
            "renderer {:?} (preference {:?}, CPU adapter {}, failed {:?})",
            self.plan.status.active,
            self.plan.preference,
            self.plan.status.software_adapter,
            self.plan.status.failures
        );
        self.app.renderer_changed(self.plan.status.clone());
    }

    /// Draws the window at hand on the device of the run, which is opened if there is none for `backend`.
    fn on_device(&mut self, win: &Win, backend: Backend) -> Result<Gpu, (RendererFailure, String)> {
        #[cfg(not(target_os = "android"))]
        let clear = self.own.is_clear(win);
        // Android's surface is opaque whatever the swapchain offers.
        #[cfg(target_os = "android")]
        let clear = false;
        let presentation = self.own.presentation;
        if (self.device.as_ref()).is_some_and(|device| device.backend() != backend) {
            self.leave_device();
        }
        let (device, target) = match &mut self.device {
            Some(device) => {
                let target = device.surface(win, clear, presentation)?;
                (device, target)
            }
            none => {
                let hardware_only = self.plan.preference == Renderer::Auto;
                let driver = gpu::Driver::open(win.display(), backend)?;
                let (choice, target) = driver.choose(win, clear, presentation)?;
                (none.insert(choice.open(hardware_only)?), target)
            }
        };
        let gpu = Gpu::new(device, win.clone(), target, None)?;
        self.plan.status.software_adapter = device.software_adapter;
        Ok(gpu)
    }

    /// Gives the window at hand a surface of the renderer in use, or of the first after it that can be had. Returns
    /// whether it had to be another.
    fn surface(&mut self, win: Win) -> Result<bool, String> {
        #[cfg(target_os = "linux")]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle as Raw};
            self.own.repaint.source = match win.window_handle().map(|handle| handle.as_raw()) {
                Ok(Raw::Xlib(_) | Raw::Xcb(_)) => Provenance::Local,
                Ok(Raw::Wayland(_)) => Provenance::Told,
                _ => Provenance::Mixed,
            };
        }
        // A paint Windows or macOS asks for is never the answer to the host's request: the host asks for none.
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            self.own.repaint.source = Provenance::Local;
        }
        #[cfg(target_os = "android")]
        {
            self.own.repaint.source = Provenance::Told;
        }
        self.own.repaint.presented = None;
        #[cfg(not(target_os = "android"))]
        self.open_aside();
        let mut moved = false;
        let surface = loop {
            match self.plan.status.active {
                #[cfg(target_os = "android")]
                Backend::Software => break Surface::AndroidCpu(Default::default()),
                #[cfg(not(target_os = "android"))]
                active if self.opening.is_some() || active == Backend::Software => {
                    self.leave_device();
                    let clear = self.own.is_clear(&win);
                    let canvas = win.clone().canvas(clear)?;
                    break Surface::Cpu(canvas, Default::default(), clear);
                }
                b => match self.on_device(&win, b) {
                    Ok(gpu) => break Surface::Gpu(Box::new(gpu)),
                    Err(failure) => {
                        self.plan.failed(failure)?;
                        moved = true;
                    }
                },
            }
        };
        #[cfg(not(target_os = "android"))]
        if moved {
            self.all_share_renderer()?;
        }
        win.request_redraw();
        self.own.active = Some((win, surface));
        #[cfg(not(target_os = "android"))]
        self.own.settle_corners();
        Ok(moved)
    }

    fn pointer_owner(&self) -> Option<PointerKind> {
        self.own
            .captured
            .as_ref()
            .map(|c| c.owner)
            .or_else(|| self.own.buttons.owner())
            .or_else(|| self.own.input.owner())
    }

    fn cancel_capture(&mut self) -> bool {
        let Some(mut capture) = self.own.captured.take() else {
            return false;
        };
        capture.drag.phase = DragPhase::Cancel;
        self.app.event(capture.target, Event::Drag(capture.drag))
    }

    // One source of frame time, gesture timestamps and scheduling deadlines.
    fn now(&self) -> Instant {
        #[cfg(not(target_os = "android"))]
        if let Some(manual) = &self.manual {
            return manual.now;
        }
        Instant::now()
    }

    fn request_redraw(&self) {
        #[cfg(not(target_os = "android"))]
        let manual = self.manual.is_some();
        #[cfg(target_os = "android")]
        let manual = false;
        self.own.request_redraw(manual);
    }

    fn blur(&mut self, target: T::Action) {
        #[cfg(not(target_os = "android"))]
        if let Some((_, editor)) = self.app.editor() {
            editor.settle();
        }
        self.app.event(target, Event::Input(Input::Blur));
        self.request_redraw();
    }

    /// Has the control that the application names have the focus, or none.
    fn settle_focus(&mut self) {
        let Some(focus) = self.app.take_focus() else {
            return;
        };
        match focus {
            Some(control) => self.own.input.focus(control),
            None => self.own.input.rest(),
        }
        self.refresh_feedback();
    }

    /// Text comes into the window at hand from elsewhere: into the field that is written in, or to whoever is in it.
    fn put_in(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        // What only takes what is typed is no field, and what is pasted is not typed.
        let field = self.app.editor();
        let changed = match field.filter(|(_, editor)| editor.kind != InputKind::Direct) {
            Some((target, editor)) => {
                editor.paste(text);
                self.app.event(target, Event::Input(Input::Type));
                true
            }
            None => self.app.pasted(text),
        };
        if changed {
            self.request_redraw();
        }
    }

    fn window_focus(&mut self, focused: bool) {
        // The first notification can be a loss. Surface and input resets
        // are not themselves focus transitions.
        if self.own.focused == Some(focused) {
            return;
        }
        self.own.focused = Some(focused);
        if !focused && let Some((target, _)) = self.app.editor() {
            self.blur(target);
        }
        if self.app.focus_changed(focused) {
            self.request_redraw();
        }
        self.refresh_feedback();
    }

    fn focus_lost(&mut self) {
        // Report blur and focus before cancelling any active drag.
        self.window_focus(false);
        #[cfg(target_os = "android")]
        self.android_modifiers(Modifiers::default());
        self.reset_input();
    }

    /// These modifiers are held by whoever does something in the window at hand.
    #[cfg(not(target_os = "android"))]
    fn holds(&mut self, held: Modifiers) {
        if self.own.input.modifiers != held {
            self.own.input.modifiers = held;
            if self.app.modifiers_changed(held) {
                self.request_redraw();
            }
        }
    }

    fn reset_input(&mut self) {
        #[cfg(not(target_os = "android"))]
        {
            self.release_satellites();
            self.release_rooms();
        }
        let redraw = self.cancel_capture() || self.own.pending_scroll != PendingScroll::None;
        let redraw = self.cancel_senses() || redraw;
        let redraw = self.cancel_buttons() || redraw;
        if let Some((_, editor)) = self.app.editor() {
            editor.release_pointer();
        }
        // A resize does not release held keys. Android has no separate
        // modifier event to restore them after the gesture reset.
        #[cfg(target_os = "android")]
        let modifiers = self.own.input.modifiers;
        self.own.input = InputState::default();
        #[cfg(target_os = "android")]
        {
            self.own.input.modifiers = modifiers;
        }
        self.own.pending_scroll = PendingScroll::None;
        #[cfg(not(target_os = "android"))]
        {
            self.own.caption_press = None;
            self.cancel_pull();
        }
        if redraw {
            self.request_redraw();
        }
    }

    /// Tells the application what its window became, once per change.
    fn report_window(&mut self, state: WindowState) {
        #[cfg(not(target_os = "android"))]
        {
            self.opens |= state.windows;
            self.attaches |= state.attached;
            self.carries_windows |= state.carries_windows;
        }
        if self.own.window != Some(state) {
            self.own.window = Some(state);
            if self.app.window_changed(&state) {
                self.request_redraw();
            }
        }
    }
    fn reconcile_targets(&mut self) -> bool {
        // Whoever is at an outlet sees the frame later, and may still end a press in the one before.
        #[cfg(not(target_os = "android"))]
        let seen = !self.own.scene.off_desktop;
        #[cfg(target_os = "android")]
        let seen = true;
        self.own.input.reconcile(&self.own.scene, seen);
        let redraw = self.reconcile_buttons();
        let gone = self
            .own
            .captured
            .as_ref()
            .is_some_and(|c| !self.own.scene.has_target(c.target));
        gone && self.cancel_capture() || redraw
    }

    fn detach(&mut self) {
        self.own.repaint.presented = None;
        self.own.repaint.composed = None;
        self.own.repaint.pending.set(false);
        self.own.active = None;
        // Its one window comes and goes with the activity, and takes the device along.
        #[cfg(target_os = "android")]
        {
            self.device = None;
        }
        #[cfg(not(target_os = "android"))]
        {
            self.own.written = None;
            self.own.prepared = None;
        }
        self.reset_input();
        self.own.due = None;
    }
    /// The surface the window at hand is composed for, in physical pixels, and its scale. Where there is no screen it is
    /// the one it was composed for last.
    fn extent(&self) -> Option<(u32, u32, f32)> {
        self.extent_of(&self.own)
    }

    fn extent_of(&self, one: &Own<T::Action>) -> Option<(u32, u32, f32)> {
        let Some((win, _)) = &one.active else {
            #[cfg(not(target_os = "android"))]
            return one.repaint.composed.filter(|_| self.manual.is_some());
            #[cfg(target_os = "android")]
            return None;
        };
        #[cfg(not(target_os = "android"))]
        if one.has_no_size() {
            return None;
        }
        // One that is put away may have no surface. Whoever else shows it has it as large as it was.
        #[cfg(not(target_os = "android"))]
        if one.is_flat() {
            return one.repaint.composed;
        }
        let (w, h) = win.surface_size();
        Some((w, h, win.scale_factor() as f32))
    }

    fn compose(&mut self) -> Option<(u32, u32, f32, timing::Frame)> {
        let (w, h, dpi) = self.extent()?;
        #[cfg(target_os = "android")]
        let win = {
            let (win, _) = self.own.active.as_ref()?;
            win.clear_redraw();
            win
        };
        self.own.due = None;
        if w == 0 || h == 0 {
            self.own.repaint.presented = None;
            return None;
        }
        let content = Rect::new(0., 0., w as f32, h as f32);
        #[cfg(target_os = "android")]
        let (content, dark) = (win.content(content), win.dark());
        // Android has no window events of its own: the surface the frame is composed for is the window.
        #[cfg(target_os = "android")]
        {
            let mut state = WindowState::new((content.w / dpi, content.h / dpi), dpi);
            state.maximized = true;
            state.fullscreen = true;
            state.focused = self.own.focused.unwrap_or(false);
            state.dark = dark;
            self.report_window(state);
        }
        let now = self.now();
        let mut clock = timing::Frame::start(now);
        let (scale, corrective) = self.compose_content(content, dpi, now);
        #[cfg(not(target_os = "android"))]
        if self.own.put_off == PutOff::Targets {
            self.own.put_off = PutOff::Frame;
        }
        if corrective {
            self.request_redraw();
        }
        clock.lap();
        Some((w, h, scale, clock))
    }

    fn compose_content(&mut self, content: Rect, dpi: f32, now: Instant) -> (f32, bool) {
        // Whoever asks for a frame while this one is composed asks for the next.
        self.own.repaint.fresh.set(true);
        let units = self.own.units();
        let (width, height) = units.unwrap_or((content.w / dpi, content.h / dpi));
        let zoom = self.zoom(width, height);
        let scale = dpi * zoom;
        self.own.dpi = dpi;
        self.own.repaint.composed = Some((content.w as u32, content.h as u32, dpi));
        let bounds = if units.is_some() {
            Rect::new(0., 0., width / zoom, height / zoom)
        } else {
            Rect::new(
                content.x / scale,
                content.y / scale,
                content.w / scale,
                content.h / scale,
            )
        };
        let corrective = self.compose_scene(bounds, zoom, now);
        #[cfg(not(target_os = "android"))]
        {
            self.own.edition += 1;
        }
        (scale, corrective)
    }

    /// How far the application zooms the window at hand where that is so large, in system logical units.
    fn zoom(&mut self, width: f32, height: f32) -> f32 {
        let zoom = self.app.ui_scale(width, height);
        if zoom.is_finite() {
            zoom.clamp(0.25, 4.)
        } else {
            1.
        }
    }

    /// Compose one frame without a window. Returns whether the completed map
    /// no longer matches the feedback this frame was painted with, so one
    /// corrective frame is due.
    fn compose_scene(&mut self, bounds: Rect, zoom: f32, now: Instant) -> bool {
        let feedback = self.own.feedback();
        #[cfg(not(target_os = "android"))]
        self.own.keep_interactions();
        self.own.scene.reset_at(bounds, now);
        self.own.scene.ui_scale = zoom;
        self.own.scene.system_scale = self.own.dpi;
        #[cfg(not(target_os = "android"))]
        {
            self.own.scene.off_desktop = self.is_off_desktop(self.own.key);
        }
        self.own.scene.feedback = feedback;
        self.own.input.kinetic.step(now, |target, dy| {
            self.app.event(target, Event::Scroll(Scroll::Pixels(dy)))
        });
        if let Some((_, editor)) = self.scene_editor() {
            editor.bounds = Rect::default();
            editor.unclipped = Rect::default();
        }
        if let Some(delay) = self.render_scene(bounds) {
            self.own.scene.request_frame_in(delay);
        }
        let cancelled = self.reconcile_targets();
        let cancelled = self.reconcile_senses() || cancelled;
        #[cfg(not(target_os = "android"))]
        {
            self.house();
        }
        #[cfg(not(target_os = "android"))]
        let cancelled = self.reconcile_carry() || cancelled;
        if self.own.input.kinetic.flying() {
            self.own.scene.request_frame_in(Duration::from_millis(8));
        }
        let due = Self::frame_deadline(&self.own.scene);
        // A satellite is composed after the window and wakes the same loop.
        #[cfg(not(target_os = "android"))]
        let due = match self.own.beside {
            Some(_) => self.own.due.into_iter().chain(due).min(),
            None => due,
        };
        self.own.due = due;
        // A layout change can move a control under a stationary mouse.
        cancelled || self.own.feedback() != feedback
    }

    fn frame_deadline(scene: &Scene<T::Action>) -> Option<Instant> {
        scene
            .next_frame()
            .and_then(|delay| scene.now().checked_add(delay.max(Duration::from_millis(8))))
    }

    /// The whole frame, from composing to presenting, sits between the application's frame hooks.
    fn in_frame<R>(&mut self, draw: impl FnOnce(&mut Self) -> R) -> R {
        self.app.frame_started();
        #[cfg(not(target_os = "android"))]
        {
            self.showing = std::mem::take(&mut self.own.shows);
            self.showing.clear();
        }
        let result = draw(self);
        #[cfg(not(target_os = "android"))]
        {
            self.own.shows = std::mem::take(&mut self.showing);
            self.own.shown = self.own.edition;
        }
        self.app.frame_finished();
        result
    }

    /// What the window shows may have changed: it is composed anew and shown.
    fn draw(&mut self) -> Result<(), String> {
        self.own.repaint.fresh.set(false);
        self.show()
    }

    /// Shows the window with the scene it has, or with a new one if that is not fresh.
    fn show(&mut self) -> Result<(), String> {
        #[cfg(not(target_os = "android"))]
        {
            self.hear_carry();
            if self.own.beside.is_none() {
                self.start_carry();
            }
        }
        #[cfg(not(target_os = "android"))]
        if self.manual.is_some() {
            // Input requests a frame; only Headless::frame actually composes it.
            self.request_redraw();
            return Ok(());
        }
        #[cfg(not(target_os = "android"))]
        if self.leaving() {
            return Ok(());
        }
        // The window's frame cannot be composed while a satellite stands in for it: it is asked for instead.
        #[cfg(not(target_os = "android"))]
        if self.own.beside.is_some() {
            self.sync_targets();
            self.request_redraw();
            return Ok(());
        }
        // One that stands inside another is shown by the window around it, which is asked before the host sleeps.
        #[cfg(not(target_os = "android"))]
        if self.own.room.is_some() {
            self.own.put_off = PutOff::Targets;
            self.request_redraw();
            return Ok(());
        }
        // One frame shows what all of them did. Drawn one by one, a mouse that reports a thousand times a second would
        // be shown ever further behind.
        #[cfg(not(target_os = "android"))]
        if self.more {
            self.own.put_off = PutOff::Targets;
            return Ok(());
        }
        self.own.repaint.pending.set(false);
        #[cfg(not(target_os = "android"))]
        if !self.outlet_takes() {
            return Ok(());
        }
        #[cfg(not(target_os = "android"))]
        if self.own.waits()
            && let Some((win, _)) = &self.own.active
        {
            // The frame is composed when the system is ready for it, of what the application is by then.
            win.request_redraw();
            if !self.own.repaint.fresh.get() {
                self.own.due = None;
                self.own.put_off = PutOff::Targets;
            }
            return Ok(());
        }
        #[cfg(not(target_os = "android"))]
        {
            self.own.put_off = PutOff::Nothing;
        }
        #[cfg(not(target_os = "android"))]
        if self.own.outlet.is_some() {
            self.in_frame(Self::draw_outlet);
            self.draw_carried();
            return Ok(());
        }
        let result = self.in_frame(Self::draw_frame);
        #[cfg(not(target_os = "android"))]
        self.draw_carried();
        result
    }

    fn draw_frame(&mut self) -> Result<(), String> {
        if let Some(preference) = self.app.take_renderer_change() {
            self.change_renderer(preference)?;
        }
        #[cfg(target_os = "android")]
        if let Some(ime) = &self.ime
            && let Some((target, editor)) = self.app.editor()
            && let Some((input, dismissed)) = editor.poll(ime)
        {
            self.app.event(target, Event::Input(input));
            if dismissed {
                self.app.event(target, Event::Input(Input::Dismiss));
            }
        }
        self.own.pending_scroll = PendingScroll::None;
        #[cfg(not(target_os = "android"))]
        if self.own.is_flat() {
            self.own.repaint.presented = None;
            self.own.due = None;
            return Ok(());
        }
        #[cfg(not(target_os = "android"))]
        let kept = self.kept();
        #[cfg(target_os = "android")]
        let kept = None;
        // One that others show may have been composed for them since its last frame.
        #[cfg(not(target_os = "android"))]
        let is_kept = kept.is_some() && self.own.shown == self.own.edition;
        let Some((w, h, scale, mut clock)) = kept.or_else(|| self.compose()) else {
            return Ok(());
        };
        #[cfg(not(target_os = "android"))]
        self.compose_rooms();
        // Made ready and not shown: all is done that needs no screen, and nothing moves in it meanwhile.
        #[cfg(not(target_os = "android"))]
        if !self.own.seen {
            self.prepare(scale, u32::MAX);
            self.hold_still();
            return Ok(());
        }
        // Named by the frame just composed, they take effect with it.
        #[cfg(not(target_os = "android"))]
        self.draw_satellites(
            (w as f32 / self.own.dpi, h as f32 / self.own.dpi),
            self.own.dpi,
            is_kept,
        );
        #[cfg(not(target_os = "android"))]
        self.sync_ime();
        #[cfg(target_os = "android")]
        if let Some(ime) = &mut self.ime {
            ime.route_back(self.own.scene.key_target(crate::Key::Back).is_some())
                .map_err(|e| e.to_string())?;
            match android_editor(&mut self.app, &self.own.scene) {
                AndroidEditor::Active(editor) => editor.sync(ime, scale)?,
                AndroidEditor::Pending => {}
                AndroidEditor::Hide => ime.hide().map_err(|e| e.to_string())?,
            }
        }
        let rows = match (&self.own.active, &self.device) {
            (Some((_, Surface::Gpu(_))), Some(device)) => device.rows,
            _ => u32::MAX,
        };
        self.prepare(scale, rows);
        #[cfg(not(target_os = "android"))]
        if self.stands_in_uncut()
            && let Some(corners) = &mut self.own.raster.outline
        {
            *corners = [0.; 4];
        }
        // A start-aligned label can first discover a pending face in preparation,
        // after composition has already chosen the next deadline.
        #[cfg(not(target_os = "android"))]
        self.await_faces();
        #[cfg(target_os = "android")]
        if self.own.scene.fonts_pending() {
            let due = Self::frame_deadline(&self.own.scene);
            self.own.due = self.own.due.into_iter().chain(due).min();
        }
        clock.lap();
        let Some((win, surface)) = &mut self.own.active else {
            return Ok(());
        };
        let result =
            self.own.repaint.present(
                (w, h, scale),
                self.own.raster.damage,
                |full| match surface {
                    #[cfg(target_os = "android")]
                    Surface::AndroidCpu(s) => {
                        // Android always posts; its native buffer owns the repair region.
                        let _ = full;
                        s.draw(&win.native, &self.own.raster, w, h, scale, clock)
                            .map(|()| true)
                    }
                    #[cfg(not(target_os = "android"))]
                    Surface::Cpu(canvas, history, clear) => {
                        let raster = &mut self.own.raster;
                        canvas.frame((w, h), &mut |pixels, age| {
                            clock.lap();
                            let regions = history.advance(raster.damage, age, w, h, scale);
                            let regions = raster.replay_regions(regions, w, h);
                            raster.software_regions(pixels, w, h, regions);
                            if *clear {
                                raster.cut(pixels, w, h, regions);
                            }
                            clock.lap();
                            win.pre_present_notify();
                            // X11 Expose can coincide with a tiny edit elsewhere. All of the
                            // frame is given to the server even when only that edit was drawn.
                            if full || regions.is_empty() {
                                crate::damage::Regions::FULL.clipped(w, h)
                            } else {
                                regions
                            }
                        })?;
                        clock.presented(false);
                        Ok(true)
                    }
                    Surface::Gpu(g) => {
                        let device = self.device.as_mut().expect("the device of the surface");
                        g.draw(device, &self.own.raster, w, h, clock)
                    }
                    #[cfg(not(target_os = "android"))]
                    Surface::Scene => Ok(false),
                },
            );
        if let Err(error) = result {
            if !matches!(surface, Surface::Gpu(_)) {
                return Err(error);
            }
            #[cfg(not(target_os = "android"))]
            win.present_failed();
            log::warn!("{:?} presentation failed: {error}", self.plan.status.active);
            // A driver that was reset takes its devices along and gives another at once. One that never presented, or
            // fails again soon, is not asked again.
            let now = Instant::now();
            let proven = self.device.as_ref().is_some_and(|device| device.proven);
            let again = proven
                && self
                    .renewed
                    .is_none_or(|last| now.duration_since(last) > Duration::from_secs(10));
            if again {
                self.renewed = Some(now);
            } else if !self.plan.advance(RendererFailure::Presentation) {
                return Err(error);
            }
            self.reattach()?;
            #[cfg(not(target_os = "android"))]
            self.all_share_renderer()?;
        }
        #[cfg(not(target_os = "android"))]
        if !self.own.places.is_empty()
            && let Some((win, _)) = &self.own.active
        {
            win.settle_satellites();
        }
        Ok(())
    }

    /// Prepares the scene at hand for what presents it, with what stands inside it. The presenter has room for so many
    /// rows of the atlas.
    fn prepare(&mut self, scale: f32, rows: u32) {
        #[cfg(not(target_os = "android"))]
        self.fill(false);
        (self.own.raster).prepare_within(&self.own.scene, scale, rows);
        #[cfg(not(target_os = "android"))]
        self.own.scene.empty();
    }

    /// Tells the system where the caret is of the field that is written in, in this window or in one that shares its
    /// keyboard.
    #[cfg(not(target_os = "android"))]
    fn sync_ime(&mut self) {
        self.own.keyboard.written = written(&mut self.app, self.own.scene.ui_scale);
        self.tell_caret();
    }

    #[cfg(not(target_os = "android"))]
    fn tell_caret(&mut self) {
        // The system knows of it through the window it gave the keyboard to.
        if self.own.shares_keyboard() {
            let seat = self.seat(self.own.key);
            if seat != self.own.key {
                self.within(seat, Self::tell_caret);
            }
            return;
        }
        let now = self.written_here();
        let before = std::mem::replace(&mut self.own.written, now);
        if let Some((win, _)) = &self.own.active {
            for step in text_input(before, now).into_iter().flatten() {
                win.ime(step);
            }
        }
    }

    #[cfg(not(target_os = "android"))]
    fn sync_targets(&mut self) {
        if self.own.beside.is_some()
            || self.manual.is_none() && self.own.pending_scroll != PendingScroll::None
        {
            // A second event may target a different row or nested viewport.
            // Refresh the map before the current input batch is presented.
            self.compose_targets();
        }
    }

    /// What stands where after a scroll, before it is shown.
    fn compose_targets(&mut self) {
        #[cfg(not(target_os = "android"))]
        if let Some((_, bounds)) = self.own.beside {
            return self.sync_satellite(bounds);
        }
        let _ = self.compose();
    }

    /// Whether what a touch lands on is no part of the content that glided under it, `towards` its end or its beginning
    /// (D-0070). It is asked the way it can be seen: the content goes on a little, and what is above it stays.
    fn is_apart(
        &mut self,
        kind: PointerKind,
        pos: Point,
        (content, towards): (T::Action, f32),
    ) -> bool {
        // Enough to be seen of content that stands on whole units.
        const STEP: f32 = 2.;
        let Some(landed) = self.landed(kind, pos) else {
            return false;
        };
        // The ground of the content, or a part longer than what is seen of it, looks the same wherever that is.
        let long = |(seen, axis): (Rect, ScrollAxis)| {
            axis.coordinate((landed.1.w, landed.1.h)) > axis.coordinate((seen.w, seen.h)) / 2.
        };
        let region = self.own.scene.scroll_region(content, pos.0, pos.1);
        if region.is_none_or(long) {
            return false;
        }
        let on = Event::Scroll(Scroll::Pixels(STEP.copysign(towards)));
        if self.app.event(content, on) {
            self.own.pending_scroll = PendingScroll::Drag;
            self.compose_targets();
            self.request_redraw();
        }
        self.landed(kind, pos) == Some(landed)
    }

    /// What a pointer would press at a point, or the field it would write in, and where that is.
    fn landed(&mut self, kind: PointerKind, pos: Point) -> Option<(T::Action, Rect)> {
        if self.in_window()
            && let Some((target, editor)) = self.app.editor()
            && editor.contains(pos)
        {
            return Some((target, editor.place_now()));
        }
        let hit = self.own.scene.pointer_target(pointer(kind), pos.0, pos.1)?;
        Some((hit.action, hit.bounds))
    }

    /// The wheel turned under the mouse.
    #[cfg(not(target_os = "android"))]
    fn wheel(&mut self, delta: Wheel) -> bool {
        let inside = || self.guest(PointerKind::Mouse).map(|guest| guest.point);
        let at = self.own.input.mouse.or_else(inside);
        at.is_some_and(|point| self.wheel_over(point, delta))
    }

    /// The wheel turned over a point of the scene at hand itself.
    #[cfg(not(target_os = "android"))]
    fn wheel_here(&mut self, point: Point, delta: Wheel) -> bool {
        let (travel, precise) = wheel(delta, self.units());
        let handled = self.wheel_at(point, travel, precise);
        if handled {
            self.own.pending_scroll = PendingScroll::Wheel;
        }
        handled
    }

    // Both native routes offer raw travel first, then project it once onto the scroll region.
    fn wheel_at(&mut self, point: Point, delta: Point, precise: bool) -> bool {
        if let Some(target) = self.own.scene.wheel_target(point.0, point.1)
            && self.app.event(
                target,
                Event::Wheel {
                    point,
                    delta,
                    precise,
                    modifiers: self.own.input.modifiers,
                },
            )
        {
            self.own.input.cancel_press();
            self.refresh_feedback();
            return true;
        }
        // Let explicit horizontal wheel input and Shift+vertical wheel reach
        // horizontal controls, but never let a small cross-axis drift decide.
        let wanted = if self.own.input.modifiers.shift() && delta.0 == 0. {
            ScrollAxis::Horizontal
        } else {
            self.app.gestures().scroll_axis(delta)
        };
        let (id, axis, scale) = {
            let mut candidates = self.own.scene.scroll_regions_at(point.0, point.1);
            let Some(top) = candidates.next() else {
                return false;
            };
            if top.1 == wanted {
                top
            } else {
                // Only if there is no region for that direction do we project
                // onto the topmost region using its original wheel convention.
                candidates
                    .find(|(_, axis, _)| *axis == wanted)
                    .unwrap_or(top)
            }
        };
        let distance = if axis == ScrollAxis::Horizontal && delta.0 != 0. {
            delta.0
        } else {
            delta.1
        };
        if distance == 0. || !distance.is_finite() {
            return false;
        }
        let by = if precise {
            Scroll::Pixels(distance / scale)
        } else {
            Scroll::Lines(distance)
        };
        self.own.input.cancel_press();
        self.refresh_feedback();
        self.app.event(id, Event::Scroll(by))
    }
    /// A key as the platform reports it, with the modifiers this host knows to be held.
    #[cfg(not(target_os = "android"))]
    fn keyboard_input(&mut self, stroke: Keystroke, pressed: bool) -> Option<Command<T::Action>> {
        let stroke = stroke.modifiers(self.own.input.modifiers);
        self.key_input(&stroke, pressed, logical_key(&stroke))
    }

    #[cfg(not(target_os = "android"))]
    fn key_input(
        &mut self,
        stroke: &Keystroke,
        pressed: bool,
        key: Option<Key>,
    ) -> Option<Command<T::Action>> {
        if let Some(seat) = self.hearing {
            self.used_by(self.who_is_at(seat));
        }
        // Whoever is typed in, it is about the window in hand.
        if pressed && stroke.key == KeyValue::Named(NamedKey::Escape) && self.escape_pull() {
            return None;
        }
        if pressed {
            self.sync_targets();
        }
        let effect = self.route_key(stroke, pressed, key)?;
        self.finish_key(effect)
    }

    #[cfg(any(test, target_os = "android"))]
    fn android_modifiers(&mut self, mods: Modifiers) {
        if self.own.input.modifiers != mods {
            self.own.input.modifiers = mods;
            if self.app.modifiers_changed(mods) {
                self.request_redraw();
            }
        }
    }

    fn route_key(
        &mut self,
        stroke: &Keystroke,
        pressed: bool,
        key: Option<Key>,
    ) -> Option<KeyEffect<T::Action>> {
        if !pressed {
            return self.app.key_up(stroke).then_some(KeyEffect::Redraw);
        }
        if self.app.key(stroke) {
            return Some(KeyEffect::Redraw);
        }
        if let Some((target, editor)) = self.app.editor() {
            // A key hook may have activated a platform editor.
            #[cfg(target_os = "android")]
            if self.ime.is_some() {
                return None;
            }
            if let Some(input) = editor.key(stroke) {
                return Some(KeyEffect::Input(target, input));
            }
            // Only Tab may leave a focused editor for keyboard navigation.
            if stroke.key != KeyValue::Named(NamedKey::Tab) {
                return None;
            }
        }
        #[cfg(not(target_os = "android"))]
        if let Some(tab @ (Key::Tab | Key::BackTab)) = key {
            self.passed = 0;
            if self.goes_past(tab) {
                return self.tab_out(tab);
            }
        }
        self.own
            .input
            .navigation(&self.own.scene, key?, stroke.repeat)
            .map(KeyEffect::Command)
    }

    fn finish_key(&mut self, effect: KeyEffect<T::Action>) -> Option<Command<T::Action>> {
        match effect {
            KeyEffect::Command(cmd) => return Some(cmd),
            KeyEffect::Input(target, input) => {
                self.app.event(target, Event::Input(input));
            }
            KeyEffect::Redraw => {}
        }
        self.request_redraw();
        None
    }

    fn refresh_feedback(&self) {
        if self.own.feedback() != self.own.scene.feedback {
            self.request_redraw();
        }
    }

    /// A button that neither presses nor asks for a menu: a region of `Scene::on_buttons` may take it, and the middle
    /// one pastes the primary selection into the focused field under it. Returns whether the frame changed at once.
    #[cfg(not(target_os = "android"))]
    fn other_button(
        &mut self,
        kind: PointerKind,
        button: PointerButton,
        pressed: bool,
        point: (f32, f32),
    ) -> bool {
        if self.button(kind, button, pressed, point)
            || !pressed
            || button != PointerButton::Middle
            || self.pointer_owner().is_some()
        {
            return false;
        }
        let Some((target, editor)) = self
            .scene_editor()
            .filter(|(_, editor)| editor.contains(point))
        else {
            return false;
        };
        if !editor.paste_primary(point) {
            return false;
        }
        self.app.event(target, Event::Input(Input::Type));
        true
    }

    /// A secondary press at `point` (scene units) goes to the target under it, unless a gesture holds the pointer.
    /// Returns whether the application took it.
    #[cfg(not(target_os = "android"))]
    fn secondary(&mut self, point: (f32, f32)) -> bool {
        if self.own.captured.is_some() || self.pointer_owner().is_some() {
            return false;
        }
        let Some(target) = self.own.scene.target(point.0, point.1) else {
            return false;
        };
        self.app.event(target, Event::Secondary { point })
    }

    fn dispatch(&mut self, event: Interaction<T::Action>) -> Result<(), String> {
        self.dispatch_at(event, self.now().saturating_duration_since(self.origin))
    }
    fn dispatch_at(&mut self, event: Interaction<T::Action>, at: Duration) -> Result<(), String> {
        #[cfg(not(target_os = "android"))]
        if self.pulls(&event) {
            return Ok(());
        }
        match event {
            Interaction::Press(kind, pos)
                if self.button(kind, PointerButton::Primary, true, pos) =>
            {
                if self.app.observe_press(pointer(kind), pos, at) {
                    self.request_redraw();
                }
                return Ok(());
            }
            Interaction::Release(kind, pos)
                if self.button(kind, PointerButton::Primary, false, pos) =>
            {
                return Ok(());
            }
            Interaction::Move(kind, pos) if self.button_moved(kind, pos) => return Ok(()),
            Interaction::Leave(kind, _)
                if self.own.buttons.owner() == Some(kind) && self.cancel_buttons() =>
            {
                self.request_redraw();
            }
            _ => {}
        }
        // A hold belongs to one press: travel past the slop, the release or the departure of that pointer ends it
        // before the event is routed, and only a press that nothing captured arms the next one.
        let owner = self.pointer_owner();
        if owner.is_none() && matches!(event, Interaction::Press(..)) {
            self.own.input.tuning = self.app.gestures();
        }
        let pressed = match &event {
            Interaction::Press(kind, pos) if owner.is_none() => Some((*kind, *pos)),
            Interaction::Press(..) => None,
            Interaction::Move(kind, pos) => {
                self.hold_moved(*kind, *pos);
                None
            }
            Interaction::Release(kind, _) | Interaction::Leave(kind, _) => {
                if owner == Some(*kind) {
                    self.disarm_hold();
                }
                None
            }
            #[cfg(any(test, target_os = "android"))]
            Interaction::AndroidWheel(..) => {
                self.disarm_hold();
                None
            }
            Interaction::Command(_) => {
                self.disarm_hold();
                None
            }
        };
        let result = self.route_at(event, at);
        if let Some((kind, pos)) = pressed
            && self.own.captured.is_none()
            && self.own.input.owner() == Some(kind)
        {
            self.arm_hold(kind, pos);
        }
        if self.hover(self.own.input.over(), true) {
            self.request_redraw();
        }
        // The down has already been routed, even if it hit nothing. Observing it
        // cannot change the offer, capture or hold decision for this gesture.
        if let Some((kind, pos)) = pressed
            && self.app.observe_press(pointer(kind), pos, at)
        {
            self.request_redraw();
        }
        result
    }
    fn route_at(&mut self, event: Interaction<T::Action>, at: Duration) -> Result<(), String> {
        if let Some(owner) = self.pointer_owner() {
            match event {
                Interaction::Press(..) => return Ok(()),
                Interaction::Move(kind, _) | Interaction::Release(kind, _) if kind != owner => {
                    return Ok(());
                }
                Interaction::Leave(kind, _) if kind != owner => {
                    self.own.input.leave(kind);
                    return Ok(());
                }
                _ => {}
            }
        }
        let mut started = false;
        if self.own.captured.is_none()
            && let Interaction::Move(kind, pos) | Interaction::Release(kind, pos) = event
            && let Some((target, drag)) = self.own.input.drag_offer(kind, pos)
            && self.app.event(target, Event::Drag(drag))
        {
            // Deliver the crossing update too, through the ordinary capture path.
            // On decline the original press is still intact for scroll and swipe.
            self.own.input.cancel_press();
            self.own.captured = Some(Capture::new(kind, target, drag));
            started = true;
        }
        if let Some(capture) = &mut self.own.captured
            && let Interaction::Move(_, pos) | Interaction::Release(_, pos) = event
        {
            let z = self.own.scene.ui_scale;
            let released = matches!(event, Interaction::Release(..));
            capture.drag.point = (pos.0 * z, pos.1 * z);
            capture.drag.time = at;
            capture.drag.phase = if released {
                DragPhase::End
            } else {
                DragPhase::Move
            };
            let handled = self.app.event(capture.target, Event::Drag(capture.drag));
            if released {
                // Captured motion bypasses Input::motion. Reconcile hover at
                // release, even if the pointer never moves again.
                self.own.input.place(capture.owner, pos);
                self.own.captured = None;
            }
            return if handled || started {
                self.draw()
            } else {
                Ok(())
            };
        }
        let cmd = match event {
            Interaction::Press(kind, pos) => {
                match self.own.pending_scroll {
                    #[cfg(not(target_os = "android"))]
                    PendingScroll::Drag if self.more => self.sync_targets(),
                    PendingScroll::Drag => self.draw()?,
                    #[cfg(not(target_os = "android"))]
                    PendingScroll::Wheel => self.sync_targets(),
                    PendingScroll::None => {}
                }
                // Direction is not known yet. Record the time at zero travel,
                // and arrest a fling even through a strip in the moving page.
                let under = self
                    .own
                    .scene
                    .scroll_gestures_at(pos.0, pos.1)
                    .map(|(id, _, _)| id);
                let stopped = self.own.input.kinetic.begin(at, 0., under);
                if matches!(kind, PointerKind::Touch(_))
                    && stopped.is_some_and(|gliding| !self.is_apart(kind, pos, gliding))
                {
                    // A touch arrests a fling; it must not activate a control
                    // sliding under the finger. A subsequent drag still works.
                    self.own.input.press(&self.own.scene, kind, pos);
                    self.own.input.suppress_tap(true);
                    self.refresh_feedback();
                    return Ok(());
                }
                if self.in_window()
                    && let Some((target, editor)) = self.app.editor()
                {
                    if editor.contains(pos) {
                        editor.dragging = true;
                        // Android needs the pointer owner until Up, independent
                        // of any scroll region under the editor.
                        self.own.input.press(&self.own.scene, kind, pos);
                        self.own.input.suppress_tap(false);
                        editor.place_at(pos, false);
                        return self.draw();
                    }
                    self.blur(target);
                }
                let mut deferred = None;
                if let Some(hit) = self.own.scene.pointer_target(pointer(kind), pos.0, pos.1) {
                    let (target, bounds, policy) = (hit.action, hit.bounds, hit.offer);
                    let z = self.own.scene.ui_scale;
                    let drag = Drag {
                        phase: DragPhase::Start,
                        pointer: pointer(kind),
                        time: at,
                        point: (pos.0 * z, pos.1 * z),
                        bounds: Rect::new(bounds.x * z, bounds.y * z, bounds.w * z, bounds.h * z),
                    };
                    if policy != DragOffer::Any {
                        deferred = Some((policy, drag));
                    } else if self.app.event(target, Event::Drag(drag)) {
                        self.own.captured = Some(Capture::new(kind, target, drag));
                        return self.draw();
                    }
                }
                self.own.input.press(&self.own.scene, kind, pos);
                if let Some((policy, drag)) = deferred {
                    self.own.input.defer_drag(policy, drag);
                }
                self.refresh_feedback();
                return Ok(());
            }
            Interaction::Move(kind, pos) => {
                if let Some((_, editor)) = self.scene_editor().filter(|(_, e)| e.dragging) {
                    editor.place_at(pos, true);
                    return self.draw();
                }
                if let Some((a, delta)) = self.own.input.motion(kind, pos)
                    && self.app.event(a, Event::Scroll(delta))
                {
                    if matches!(kind, PointerKind::Touch(_)) {
                        self.own.input.record_scroll(at, a);
                    }
                    self.own.pending_scroll = PendingScroll::Drag;
                    self.request_redraw();
                } else {
                    self.refresh_feedback();
                }
                return Ok(());
            }
            Interaction::Leave(kind, pos) => {
                if let (Some(capture), Some((x, y))) = (&mut self.own.captured, pos) {
                    let z = self.own.scene.ui_scale;
                    capture.drag.point = (x * z, y * z);
                    capture.drag.time = at;
                }
                self.own.input.kinetic = Default::default();
                // Whatever it was doing, it is over nothing from here on.
                self.own.input.leave(kind);
                if self.cancel_capture() {
                    return self.draw();
                }
                if let Some((_, editor)) = self.scene_editor() {
                    editor.release_pointer();
                }
                self.refresh_feedback();
                return Ok(());
            }
            Interaction::Release(kind, pos) => {
                if let Some((_, editor)) = self.scene_editor().filter(|(_, e)| e.dragging) {
                    editor.release_pointer();
                    #[cfg(not(target_os = "android"))]
                    editor.offer_selection();
                    self.own.input.cancel_press();
                    return Ok(());
                }
                let swipe = self.own.input.swipe(kind, pos);
                if let Some((target, dx)) = swipe
                    && self.app.event(target, Event::Swipe { dx })
                {
                    self.own.input.cancel_press();
                    return self.draw();
                }
                if matches!(kind, PointerKind::Touch(_))
                    && swipe.is_none()
                    && self
                        .own
                        .input
                        .kinetic
                        .lift(at, self.now(), |target| self.app.scroll_physics(target))
                {
                    self.request_redraw();
                }
                let Some(action) = self.own.input.release(&self.own.scene, kind, pos) else {
                    self.refresh_feedback();
                    return Ok(());
                };
                Command::Activate(action)
            }
            #[cfg(any(test, target_os = "android"))]
            Interaction::AndroidWheel(point, (x, y)) => {
                // Android HSCROLL is positive right, VSCROLL is positive up.
                return if self.wheel_at(point, (x, -y), false) {
                    self.draw()
                } else {
                    Ok(())
                };
            }
            Interaction::Command(cmd) => cmd,
        };
        self.own.input.cancel_press();
        let handled = match cmd {
            Command::Focus(action) => {
                if let Some((target, _)) = self.app.editor() {
                    self.blur(target);
                }
                self.own.input.focus(action);
                self.refresh_feedback();
                #[cfg(not(target_os = "android"))]
                self.tab_in(action);
                return Ok(());
            }
            Command::Activate(a) => self.app.event(a, Event::Press),
            Command::Scroll(a, delta) => self.app.event(a, Event::Scroll(delta)),
        };
        if handled {
            self.draw()
        } else {
            self.refresh_feedback();
            Ok(())
        }
    }
}

/// The field that is written in, where the application's zoom is `zoom`.
#[cfg(not(target_os = "android"))]
fn written<T: Render>(
    app: &mut content::Both<T>,
    zoom: f32,
) -> Option<keyboard::Written<T::Action>> {
    let (name, editor) = app.editor()?;
    let caret = editor.caret();
    (caret.w > 0. && caret.h > 0.).then(|| keyboard::Written {
        name,
        field: port::Field {
            caret: Rect::new(
                caret.x * zoom,
                caret.y * zoom,
                caret.w * zoom,
                caret.h * zoom,
            ),
            secret: editor.is_secret(),
        },
    })
}

/// What the system's text input is to hear as what is written in, and where its caret is, become `now`.
#[cfg(not(target_os = "android"))]
fn text_input<F: PartialEq>(
    before: Option<keyboard::Written<F>>,
    now: Option<keyboard::Written<F>>,
) -> [Option<port::Ime>; 2] {
    use port::Ime;
    match (before, now) {
        (Some(old), Some(new)) if old.goes_on(&new) => {
            let (from, to) = (old.field.caret, new.field.caret);
            [(from != to).then_some(Ime::Update(to)), None]
        }
        (old, new) => [
            old.map(|_| Ime::Disable),
            new.map(|new| Ime::Enable(new.field)),
        ],
    }
}

/// The cursor that says which way an edge of the window moves.
#[cfg(not(target_os = "android"))]
fn edge_cursor(edge: ResizeEdge) -> Cursor {
    match edge {
        ResizeEdge::North | ResizeEdge::South => Cursor::ResizeVertical,
        ResizeEdge::East | ResizeEdge::West => Cursor::ResizeHorizontal,
        ResizeEdge::NorthWest | ResizeEdge::SouthEast => Cursor::ResizeFalling,
        ResizeEdge::NorthEast | ResizeEdge::SouthWest => Cursor::ResizeRising,
    }
}

#[cfg(not(target_os = "android"))]
impl<T: Render> Host<T> {
    /// The edge of an undecorated window a point is on, when the window can be resized from there: the border the
    /// scene asked for, or five units around a caption the application paints.
    fn resize_edge(&mut self, (x, y): Point) -> Option<ResizeEdge> {
        // A satellite has no edge that resizes the window, and nor has a place that only mirrors it.
        if self.own.beside.is_some() || self.own.hand.mirrored {
            return None;
        }
        let border = match self.own.scene.window_border() {
            asked if asked > 0. => asked,
            _ if self.own.is_alone() && self.app.caption_height().is_some() => 5.,
            _ => return None,
        };
        let state = self
            .own
            .window
            .filter(|state| self.own.options.resizable && !state.maximized && !state.fullscreen)?;
        let zoom = self.own.scene.ui_scale;
        let (before, after) = self.held_sides();
        let edge = |v: f32, extent: f32, before: bool, after: bool| {
            if v < border && !before {
                -1
            } else if v >= extent / zoom - border && !after {
                1
            } else {
                0
            }
        };
        let across = edge(x, state.size.0, before.0, after.0);
        let down = edge(y, state.size.1, before.1, after.1);
        Some(match (across, down) {
            (-1, -1) => ResizeEdge::NorthWest,
            (1, -1) => ResizeEdge::NorthEast,
            (-1, 1) => ResizeEdge::SouthWest,
            (1, 1) => ResizeEdge::SouthEast,
            (-1, 0) => ResizeEdge::West,
            (1, 0) => ResizeEdge::East,
            (0, -1) => ResizeEdge::North,
            (0, 1) => ResizeEdge::South,
            _ => return None,
        })
    }

    /// Whether a press belonged to the window's frame rather than to the scene: an edge resizes, a caption moves,
    /// and a second press in the same place maximises or restores.
    fn frame_press(&mut self, pos: Point) -> bool {
        // Nor a caption that moves it: an application that wants one answers a press with `WindowCommand::Drag`.
        // The system moves what stands on the desktop on its own, and nothing else, and only by a pointer it has there.
        // An outlet is asked for the same.
        let framed = self.own.is_alone() || self.own.outlet.is_some();
        if self.own.beside.is_some() || !framed || self.own.hand.mirrored {
            return false;
        }
        if self.own.active.is_none() {
            return false;
        }
        let command = if let Some(edge) = self.resize_edge(pos) {
            WindowCommand::Resize(edge)
        } else {
            match self.caption_press(pos) {
                None => return false,
                Some(true) if self.own.options.resizable => WindowCommand::ToggleMaximize,
                Some(true) => return true,
                Some(false) => WindowCommand::Drag,
            }
        };
        self.command(command);
        true
    }

    /// Whether a point of the window at hand is on the frame that the application paints for it: on an edge that sizes it,
    /// or on a caption that moves it.
    pub(super) fn is_frame(&mut self, at: Point) -> bool {
        // By a place that only mirrors the window nobody holds it.
        !self.own.hand.mirrored && (self.is_edge(at) || self.is_caption(at))
    }

    /// Whether a point of the window at hand is on an edge that sizes it.
    pub(super) fn is_edge(&mut self, at: Point) -> bool {
        self.resize_edge(at).is_some()
    }

    fn is_caption(&mut self, (x, y): Point) -> bool {
        let strip = self.app.caption_height();
        strip.is_some_and(|height| y < height && self.own.scene.target(x, y).is_none())
            || self.own.scene.window_drag_at(x, y)
    }

    /// Whether a press is on a caption, and if it is, whether it is the second in the same place.
    fn caption_press(&mut self, (x, y): Point) -> Option<bool> {
        if !self.is_caption((x, y)) {
            self.own.caption_press = None;
            return None;
        }
        let now = self.now();
        let tuning = self.app.gestures();
        let again = self.own.caption_press.take().is_some_and(|(t, (a, b))| {
            tuning
                .double_press
                .is_some_and(|within| now.saturating_duration_since(t) < within)
                && (x - a).hypot(y - b) <= tuning.travel()
        });
        if !again {
            self.own.caption_press = Some((now, (x, y)));
        }
        Some(again)
    }

    /// The pointer shape the scene asks for under whatever hovers.
    fn cursor(&mut self) -> Cursor {
        // What is held stays in the hand, wherever the pointer went: an edge or the window may have stayed behind.
        if let Some(pull) = &self.own.pull {
            let (_, _, (x, y)) = pull.held();
            let taken = || self.own.scene.cursor_at(x, y).unwrap_or_default();
            return pull.edge().map_or_else(taken, edge_cursor);
        }
        let Some((x, y)) = self.own.input.over() else {
            return Cursor::Default;
        };
        let edge = self.resize_edge((x, y)).map(edge_cursor);
        edge.or_else(|| self.own.scene.cursor_at(x, y))
            .unwrap_or_default()
    }

    /// Gives the window that pointer shape.
    fn sync_cursor(&mut self) {
        // Over a satellite the shape is that satellite's to say. One that stands inside another says it with that one.
        let elsewhere = self.own.over.is_some() && self.own.beside.is_none();
        if elsewhere || self.own.room.is_some() || self.leaving() {
            return;
        }
        let cursor = self.cursor_within();
        if cursor == self.own.cursor {
            return;
        }
        if self.own.outlet.is_some() {
            // An outlet is told of it with a frame, the next one that it takes.
            if self.outlet_takes() {
                self.request_redraw();
            }
        } else if let Some((win, _)) = &self.own.active {
            self.own.cursor = cursor;
            win.set_cursor(cursor);
        }
    }

    /// Reads the window's state from the platform and tells the application when it changed. Some of these
    /// questions are a round trip to the display server, so this follows the events that can change the answer
    /// rather than every frame.
    fn sync_window(&mut self) {
        let Some((win, _)) = &self.own.active else {
            if let Some(mut state) = self.own.window {
                (state.dark, state.buttons) = (self.taste.dark, self.taste.buttons);
                // Nobody but the host knows which of the windows that share a keyboard has it.
                let shares = |one: &Own<_>| one.has_parent() || !one.scene.windows().is_empty();
                if self.all().any(shares) {
                    state.focused = self.own.focused.unwrap_or(false);
                    state.active = self.is_active(self.own.key);
                }
                self.report_window(state);
            }
            return;
        };
        // The system has yet to say how large that makes it.
        if self.own.has_no_size() && !win.takes_frames() {
            return;
        }
        let scale = win.scale_factor() as f32;
        let (width, height) = win.surface_size();
        // One that is put away may have no surface. It comes back as large as it was.
        let told = self.own.window.filter(|_| width == 0 || height == 0);
        let size = (width as f32 / scale, height as f32 / scale);
        let size = self.own.units().unwrap_or(size);
        let minimized = win.is_minimized();
        let state = WindowState {
            size: told.map_or(size, |told| told.size),
            // Put away it is nowhere, whatever the system says of that, and it comes back to where it was.
            position: match self.own.window {
                Some(told) if minimized => told.position,
                _ => win.position().filter(|_| !minimized),
            },
            reach: if minimized { None } else { self.reach(win) },
            scale,
            maximized: win.is_maximized(),
            minimized,
            fullscreen: win.is_fullscreen(),
            tiled: win.tiled(),
            focused: self.own.focused.unwrap_or(false),
            visible: !self.own.occluded && win.is_visible(),
            outline: self.own.cuts() && !self.stands_in_uncut(),
            satellites: win.takes_satellites(),
            windows: win.takes_windows(),
            carry: win.takes_carry(),
            carries_windows: win.carries_windows(),
            attached: win.takes_attached(),
            stands: self.own.stand.stands(),
            active: false,
            around: win.around(),
            dark: self.taste.dark,
            buttons: self.taste.buttons,
        };
        self.window_became(self.in_its_place(state));
    }

    /// What the person chose in the system for every program, from now on: every window is told.
    fn suit(&mut self, taste: port::Taste) -> Result<(), String> {
        if std::mem::replace(&mut self.taste, taste) == taste {
            return Ok(());
        }
        self.sync_window();
        self.others(
            |_| true,
            |host| {
                host.sync_window();
                Ok(())
            },
        )
    }

    /// Tells the application what the window at hand became, and what became with that of each that goes by it.
    fn window_became(&mut self, state: WindowState) {
        let before = self.own.window;
        self.report_window(state);
        // What is inside it is seen with it, and among the same colours. Before it said how it is, it hid nothing.
        let seen = before.is_none_or(|before| before.visible);
        let around = before.and_then(|before| before.around);
        if (seen, around) != (state.visible, state.around) {
            self.sync_inside();
        }
        if before.is_some_and(|before| before.reach != state.reach) {
            self.sync_attached();
        }
    }

    /// Asks the application whether files held at a point would be taken there, or tells it they left (`None`). A
    /// window inside is asked first. The point is one of the window's scene, also over a satellite: a system says no more
    /// of that than where it is.
    fn files_hover(&mut self, at: Option<Point>) -> bool {
        if self.files_inside(at) {
            // They left what is around it.
            if self.own.files_wanted {
                self.files_here(None);
            }
            return true;
        }
        self.files_here(at)
    }

    fn files_here(&mut self, at: Option<Point>) -> bool {
        let answer = self.app.files_hovered(at.map(FileHover::new));
        let wanted = at.is_some() && answer;
        // An accepted point is drawn, and so is the frame in which acceptance ends.
        if answer || self.own.files_wanted {
            self.request_redraw();
        }
        self.own.files_wanted = wanted;
        wanted
    }

    /// Ends a hover the application accepted with the paths that were dropped; a drop that named no local file is
    /// files that left.
    fn files_drop(&mut self, paths: &[std::path::PathBuf], point: Point) {
        if paths.is_empty() {
            self.files_hover(None);
            return;
        }
        if self.files_dropped_inside(paths, point) {
            return;
        }
        self.own.files_wanted = false;
        self.app.files_dropped(paths, point);
        self.request_redraw();
    }

    /// Physical pixels to one unit of the scene at hand.
    fn units(&self) -> f32 {
        self.pointer_scale()
            .unwrap_or(self.own.dpi * self.own.scene.ui_scale)
    }

    /// Physical pixels to one scene unit: the system's scale times the application's zoom. `None` without a window.
    fn pointer_scale(&self) -> Option<f32> {
        let (win, _) = self.own.active.as_ref()?;
        Some(win.scale_factor() as f32 * self.own.scene.ui_scale)
    }

    /// Hears the outlets, and draws the windows whose frame was put off until every event at hand was heard.
    fn catch_up(&mut self) -> Result<(), String> {
        self.hear_outlets()?;
        self.more = false;
        let owes = |one: &Own<T::Action>| one.put_off != PutOff::Nothing && one.room.is_none();
        if owes(&self.own) {
            self.draw()?;
            self.after_event();
        }
        self.others(owes, |host| {
            host.draw()?;
            host.after_event();
            Ok(())
        })?;
        self.ask_around();
        Ok(())
    }

    /// Does `act`, which is about something that the platform told of the window at hand. Whoever did it types through
    /// that window and has its clipboard, wherever that leads.
    fn hear<R>(&mut self, act: impl FnOnce(&mut Self) -> R) -> R {
        if self.hearing.is_some() {
            return act(self);
        }
        self.hearing = Some(self.seat(self.own.key));
        crate::clipboard::turn(self.aside());
        let result = act(self);
        self.hearing = None;
        crate::clipboard::turn(self.aside());
        result
    }

    /// One thing the platform reports of the window. The platform follows it with [`after_event`](Self::after_event).
    ///
    /// What was done in a window inside this one is that window's, and what is typed goes to the one that is typed in.
    fn window_event(&mut self, event: port::Event) -> Result<(), String> {
        self.hear(|host| host.told(event))
    }

    fn told(&mut self, event: port::Event) -> Result<(), String> {
        // A pointer that only moves is measured from where it went down. Everything else looks for a target, which the
        // events before it may have moved.
        if self.own.put_off == PutOff::Targets
            && self.own.beside.is_none()
            && !matches!(event, port::Event::PointerMoved { .. })
        {
            let _ = self.compose();
        }
        if let port::Event::Modifiers(mods) = event {
            // A pointer reads them here, whoever is typed in.
            self.own.input.modifiers = mods;
        }
        if matches!(
            event,
            port::Event::Key { .. } | port::Event::Modifiers(_) | port::Event::Composition(_)
        ) {
            return match self.type_on(event) {
                Ok(done) => done,
                Err(event) => self.event_here(event),
            };
        }
        let Some((kind, step, position)) = event.pointer() else {
            // Two contacts of a touchpad are about what the mouse is over.
            if matches!(
                event,
                port::Event::Pinch { .. } | port::Event::Rotation { .. }
            ) {
                return self.pinched_at(event);
            }
            return self.event_here(event);
        };
        if self.own.active.is_none() {
            return Ok(());
        }
        let units = self.units();
        // One that left is where it was last.
        let position = position.unwrap_or((0., 0.));
        let point = (position.0 / units, position.1 / units);
        let here = self.own.key;
        self.guide(kind, step, point, |host, (x, y)| {
            // Unless it went into another window it is where the system said, to the last bit.
            let event = if host.own.key == here {
                event
            } else {
                let units = host.units();
                event.placed((x * units, y * units))
            };
            host.event_here(event)
        })
        .unwrap_or(Ok(()))
    }

    /// Two contacts of a touchpad did something: it is about what the mouse is over.
    fn pinched_at(&mut self, event: port::Event) -> Result<(), String> {
        let guest = self.guest(PointerKind::Mouse);
        let Some(guest) = guest.filter(|guest| self.is_told(guest.window)) else {
            return self.event_here(event);
        };
        self.within(guest.window, |host| {
            match host.comes_to(guest.place.hand()) {
                true => host.pinched_at(event),
                false => Ok(()),
            }
        })
        .unwrap_or(Ok(()))
    }

    /// One thing that happened in the window at hand itself.
    fn event_here(&mut self, event: port::Event) -> Result<(), String> {
        use port::Button;
        if self.own.put_off == PutOff::Targets
            && self.own.beside.is_none()
            && self.hearing != Some(self.own.key)
            && !matches!(event, port::Event::PointerMoved { .. })
        {
            let _ = self.compose();
        }
        self.own.repaint.window_event(&event);
        let system = self.own.active.as_ref().map(|(win, _)| win.clone());
        // In a test a window of the desktop is there without one of a system.
        let there = system.is_some();
        #[cfg(not(target_os = "android"))]
        let there = there || self.manual.is_some();
        if !there {
            return Ok(());
        }
        let drawn_again = || {
            if let Some(win) = &system {
                win.request_redraw();
            }
        };
        let scale = self.units();
        let at = |(x, y): Point| (x / scale, y / scale);
        // Every contact is a touch before it is a pointer: the application or a two-contact gesture may take it,
        // and then it presses, scrolls and drags nothing.
        let taken = match &event {
            port::Event::Button {
                button: Button::Contact(PointerKind::Touch(id)),
                pressed,
                position,
                ..
            } => {
                let phase = if *pressed {
                    TouchPhase::Start
                } else {
                    TouchPhase::End
                };
                self.touch(*id, phase, at(*position))
            }
            port::Event::PointerMoved {
                kind: PointerKind::Touch(id),
                position,
                ..
            } => self.touch(*id, TouchPhase::Move, at(*position)),
            // A contact that leaves while it is still down was taken away by the platform.
            port::Event::PointerLeft {
                kind: PointerKind::Touch(id),
                position,
            } => self
                .touch_place(*id)
                .is_some_and(|last| self.touch(*id, TouchPhase::Cancel, position.map_or(last, at))),
            _ => false,
        };
        if taken {
            return Ok(());
        }
        match event {
            port::Event::Close => {
                self.close_asked();
                Ok(())
            }
            port::Event::Redraw => self.draw(),
            // Asked for by the host: what changed since says whether it is composed anew.
            port::Event::Requested => self.show(),
            port::Event::Reshaped => {
                drawn_again();
                // The system sizes what stands alone, and has the pointer while it does. One that is attached changes
                // with its place, which may be the doing of a pointer that is down in it.
                if self.own.is_alone() {
                    self.reset_input();
                }
                self.sync_window();
                Ok(())
            }
            port::Event::Moved => {
                self.sync_window();
                Ok(())
            }
            port::Event::Occluded(occluded) => {
                self.own.occluded = occluded;
                if !occluded {
                    drawn_again();
                }
                self.sync_window();
                Ok(())
            }
            port::Event::Focused(focused) => {
                self.focus(focused);
                self.sync_window();
                Ok(())
            }
            port::Event::Dismissed => {
                self.dismissed();
                Ok(())
            }
            port::Event::Reopened => {
                self.reopened();
                Ok(())
            }
            // Desktop cancellation keeps the last point delivered to the drag target.
            port::Event::PointerLeft { kind, .. } => self.dispatch(Interaction::Leave(kind, None)),
            // A contact is told of as it goes down.
            port::Event::PointerEntered { kind, position }
                if !matches!(kind, PointerKind::Touch(_)) =>
            {
                self.dispatch(Interaction::Move(kind, at(position)))
            }
            port::Event::PointerMoved {
                kind,
                position,
                primary: true,
            } => self.dispatch(Interaction::Move(kind, at(position))),
            port::Event::Wheel(delta) => {
                self.wheel(delta);
                Ok(())
            }
            port::Event::Pinch { delta, phase } => {
                if self.pad_gesture(false, phase, delta) {
                    self.request_redraw();
                }
                Ok(())
            }
            port::Event::Rotation { delta, phase } => {
                if self.pad_gesture(true, phase, delta) {
                    self.request_redraw();
                }
                Ok(())
            }
            port::Event::Modifiers(mods) => {
                self.own.input.modifiers = mods;
                if self.app.modifiers_changed(mods) {
                    self.request_redraw();
                }
                Ok(())
            }
            port::Event::Composition(change) => {
                if let Some(seat) = self.hearing {
                    self.used_by(self.who_is_at(seat));
                }
                let Some((target, editor)) = self.app.editor() else {
                    return Ok(());
                };
                if let Some(change) = change {
                    editor.ime(change);
                }
                self.app.event(target, Event::Input(Input::Type));
                self.draw()
            }
            port::Event::Key { stroke, pressed } => match self.keyboard_input(stroke, pressed) {
                Some(cmd) => self.dispatch(Interaction::Command(cmd)),
                None => Ok(()),
            },
            port::Event::Button {
                button: Button::Secondary(kind),
                pressed,
                position,
                ..
            } => {
                let pos = at(position);
                if !self.button(kind, PointerButton::Secondary, pressed, pos)
                    && pressed
                    && self.secondary(pos)
                {
                    self.draw()
                } else {
                    Ok(())
                }
            }
            port::Event::Button {
                button: Button::Other(kind, button),
                pressed,
                position,
                ..
            } => {
                if self.other_button(kind, button, pressed, at(position)) {
                    self.draw()
                } else {
                    Ok(())
                }
            }
            port::Event::Button {
                button: Button::Contact(kind),
                pressed,
                position,
                primary: true,
            } => {
                let pos = at(position);
                if pressed {
                    if self.frame_press(pos) {
                        return Ok(());
                    }
                    self.dispatch(Interaction::Press(kind, pos))
                } else {
                    self.dispatch(Interaction::Release(kind, pos))
                }
            }
            // A pointer that is not the one the system follows.
            port::Event::PointerEntered { .. }
            | port::Event::PointerMoved { .. }
            | port::Event::Button { .. } => Ok(()),
        }
    }
}

#[cfg(not(target_os = "android"))]
impl<T: Render> Host<T> {
    /// What follows every event the platform delivered: the cursor, and what the application asked of its window.
    fn after_event(&mut self) {
        // What it asked for in a window inside this one is taken with the others', before the host sleeps.
        self.sync_cursor();
        self.take_orders();
        self.take_carry();
    }

    /// Does what the application asked of the window at hand.
    fn take_orders(&mut self) {
        if self.leaving() {
            return;
        }
        self.settle_focus();
        // A frame may ask for several things of its window; an application that never stops asking is not let
        // to hold the loop.
        let mut commanded = false;
        for _ in 0..8 {
            let Some(command) = self.app.take_window_command() else {
                break;
            };
            self.command(command);
            commanded = true;
        }
        if let Some(title) = self.app.take_window_title() {
            if let Some(outlet) = &self.own.outlet {
                outlet.titled(&title);
            } else if let Some((win, _)) = &self.own.active {
                win.set_title(&title);
            }
            #[cfg(not(target_os = "android"))]
            if let Some(id) = self.own.id {
                self.titles.retain(|(one, _)| *one != id);
                self.titles.push((id, title));
            }
        }
        if commanded {
            self.sync_window();
            if let Some((win, _)) = &self.own.active {
                win.request_redraw();
            }
        }
    }

    /// Offers every hold whose time has come, in the window and in its satellites. Returns whether the application
    /// took one.
    fn poll_holds(&mut self) -> bool {
        let taken = self.poll_hold();
        self.poll_satellite_holds() || taken
    }

    /// The host's turn once the platform has nothing more to deliver: the work no event asked for, then how long
    /// the loop may sleep.
    fn idle(&mut self) -> Result<port::Wait, String> {
        self.idle_here()?;
        let now = self.now();
        if self.carried_due().is_some_and(|due| due <= now) {
            self.draw_carried();
        }
        self.idle_others()?;
        self.tend_opening()?;
        self.ask_around();
        // Only now is it known which of them are to be drawn at once.
        let carried = self
            .carried_due()
            .map_or(port::Wait::Event, port::Wait::Until);
        let waits = self.all().map(Own::wait);
        Ok(waits.fold(carried, port::Wait::sooner))
    }

    /// The part of the window at hand in it.
    fn idle_here(&mut self) -> Result<(), String> {
        if self.own.room.is_some() {
            self.idle_room();
            return Ok(());
        }
        // X11, Windows and macOS deliver all their own notifications before this point. Only work not already
        // consumed by a real redraw remains. Elsewhere a request goes to the system, which answers it.
        // A timer wake is already our turn to draw. Do not send an elapsed deadline
        // through a second event-loop iteration before starting the animation frame.
        let due = self.own.repaint.source == Provenance::Local
            && self.own.due.is_some_and(|due| due <= self.now());
        let local = self.own.repaint.pending.get() || due;
        if due || self.own.pending_scroll == PendingScroll::Wheel {
            self.draw()?;
        } else if local {
            self.show()?;
        }
        if local {
            self.after_event();
        }
        self.poll_keyboard();
        // A press that rested long enough becomes a hold here, where no input is waiting to contradict it.
        if self.poll_holds() {
            self.draw()?;
        }
        if self.own.repaint.source != Provenance::Local
            && self.own.due.is_some_and(|due| due <= self.now())
            && self.own.active.is_some()
        {
            self.own.due = None;
            self.request_redraw();
        }
        Ok(())
    }
}
/// Run the application with exactly `backend`, returning an error rather than falling back.
/// On Android, pass the activity handle supplied to the native entry point.
/// If [`Render::native_ime`] requests a bridge, an error creating it ends the run
/// before the first surface is attached.
pub fn run<T: Render + 'static>(
    title: &str,
    backend: Backend,
    app: T,
    #[cfg(target_os = "android")] android: AndroidApp,
) -> Result<(), String> {
    run_with_renderer(
        title,
        Renderer::Exact(backend),
        app,
        #[cfg(target_os = "android")]
        android,
    )
}
/// Start one event loop. Switching renderer only replaces the presentation surface.
/// The preference determines which failures allow fallback. An unrecovered host or
/// renderer error ends the run with `Err`.
pub fn run_with_renderer<T: Render + 'static>(
    title: &str,
    preference: Renderer,
    app: T,
    #[cfg(target_os = "android")] android: AndroidApp,
) -> Result<(), String> {
    run_with_options(
        WindowOptions::new(title).renderer(preference),
        app,
        #[cfg(target_os = "android")]
        android,
    )
}
/// Start one event loop with a window opened as `options` say: its size and limits, where it stands, whether the
/// system frames it, and the renderer preference. [`run`] and [`run_with_renderer`] are this with the default
/// window. An unrecovered host or renderer error ends the run with `Err`.
pub fn run_with_options<T: Render + 'static>(
    options: WindowOptions,
    app: T,
    #[cfg(target_os = "android")] android: AndroidApp,
) -> Result<(), String> {
    let host = Host::new(options, app);
    #[cfg(target_os = "android")]
    {
        android::run(host, android)
    }
    #[cfg(not(target_os = "android"))]
    {
        start(host)
    }
}
/// Start one event loop without a window: the application names every one of them in [`Render::windows`], the first
/// like all that follow, and opens and closes them in any order. [`Render::in_window`] never says `None` then. They
/// share the renderer `renderer` stands for, whose driver is opened with the first window that is drawn by it.
///
/// The run ends when no window is left that stands on its own, at once if there never is one, unless
/// [`Windows::keep_running`](crate::Windows::keep_running) says that it goes on: so a program can begin with nothing to
/// see. An unrecovered host or renderer error ends the run with `Err`. There is no such run on Android, where the
/// system has one window for each program.
#[cfg(not(target_os = "android"))]
pub fn run_windows<T: Render + 'static>(renderer: Renderer, app: T) -> Result<(), String> {
    start(Host::without_window(renderer, app))
}
/// Each system is served by this crate's own host (D-0041).
#[cfg(not(target_os = "android"))]
fn start<T: Render + 'static>(#[allow(unused_mut)] mut host: Host<T>) -> Result<(), String> {
    // Dropped last: a program that ends while a driver is being opened crashes in it.
    let _threads = host.threads.clone();
    #[cfg(windows)]
    {
        win32::run(host)
    }
    #[cfg(target_os = "macos")]
    {
        appkit::run(host)
    }
    // A session that offers Wayland is a Wayland session, whatever else it also offers.
    #[cfg(all(unix, not(target_vendor = "apple")))]
    {
        // A program that was started because of what a person did elsewhere comes to the front with its first window.
        host.has_leave(Handover::at_start());
        let ended = if wayland::offered() {
            wayland::run(host)
        } else if x11::offered() {
            x11::run(host)
        } else {
            Err("no window system: neither WAYLAND_DISPLAY nor DISPLAY names one".to_owned())
        };
        selection::leave();
        ended
    }
    #[cfg(not(any(windows, target_os = "macos", all(unix, not(target_vendor = "apple")))))]
    {
        let _ = host;
        Err("this system has no host".to_owned())
    }
}
