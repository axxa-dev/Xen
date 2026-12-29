#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![doc = include_str!("../.github/README.md")]
pub use xen_draw::{Align, Label, TextSize, Typeface, coverage};
pub use xen_scene::*;
mod editor;
mod extension;
pub use editor::{Editor, InputKind, Placement};
pub use extension::{Extend, Extended, Extension};
#[cfg(any(test, target_os = "android"))]
mod android_cpu;
pub mod clipboard;
mod damage;
#[cfg(feature = "_gpu")]
mod gpu;
#[cfg(not(feature = "_gpu"))]
#[path = "gpu/none.rs"]
mod gpu;
#[cfg_attr(
    target_os = "android",
    allow(
        dead_code,
        reason = "the system has one window for each program, and shows programs itself"
    )
)]
mod handover;
pub use handover::Handover;
mod host;
mod input;
mod kinetic;
pub use kinetic::ScrollPhysics;
mod carry;
mod outlet;
pub use outlet::{Act, Around, Did, Outlet, OutletFrame, OutletView, OutletWaker, OwnedKey, Paste};
#[cfg(all(test, not(target_os = "android")))]
mod font_tests;
mod raster;
mod renderer;
#[cfg(test)]
mod testfont;
mod timing;
mod window;
/// The Android activity handle required by the Android entry points.
#[cfg(target_os = "android")]
pub use android_activity::AndroidApp;
pub use carry::{Carry, CarryEnd, Content};
#[cfg(not(target_os = "android"))]
pub use host::headless::Headless;
#[cfg(not(target_os = "android"))]
pub use host::run_windows;
pub use host::{run, run_with_options, run_with_renderer};
pub use raster::{PrepareStats, Raster, glyphs::Glyph};
pub use renderer::{Presentation, Renderer, RendererFailure, RendererStatus};
use std::time::Duration;
pub use window::{
    FileHover, Monitor, Pulled, ResizeEdge, Sides, Stands, WindowButton, WindowButtons, WindowKind,
    WindowLevel, WindowOptions, WindowState, Windows, file_uri_path,
};
/// A specific rendering implementation. Use [`Renderer`] to choose a fallback policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// Rasterize into a CPU pixel buffer without a GPU adapter.
    Software,
    /// Use the OpenGL backend, including OpenGL ES on supported devices.
    OpenGl,
    /// Use the Vulkan backend. On macOS this is Vulkan translated to Metal by a loader and driver the user
    /// installed (MoltenVK); without them the request fails.
    Vulkan,
    /// Use the Metal backend, the graphics interface of Apple systems. Not part of a build for any other system.
    Metal,
}

impl Backend {
    /// Validate an explicit choice without probing the platform or falling back.
    /// The caller sets its default only when no value was supplied.
    /// Accepted names are `software`, `gl`, `vulkan` and `metal`, matched exactly.
    pub const fn from_name(name: &str) -> Result<Self, &'static str> {
        match name.as_bytes() {
            b"software" => Ok(Self::Software),
            b"gl" => Ok(Self::OpenGl),
            b"vulkan" => Ok(Self::Vulkan),
            b"metal" => Ok(Self::Metal),
            _ => Err("software | gl | vulkan | metal"),
        }
    }
}

/// Reaches the host from outside of its hooks, from any thread and for as long as it runs.
///
/// Above all it is a request for a future frame, not a queue of events. Publish your data before requesting; multiple
/// requests may share a single frame.
#[derive(Clone)]
pub struct Redraw {
    // A worker finishing after the loop exits must not retain its native waker.
    wake: std::sync::Weak<dyn Fn() + Send + Sync>,
    desk: std::sync::Weak<handover::Desk>,
}

impl Redraw {
    /// Wake the host from any thread. Once the host releases its waker this is a no-op.
    pub fn request(&self) {
        if let Some(wake) = self.wake.upgrade() {
            wake();
        }
    }

    /// Asks the desktop for leave for another program to come to the front, because of what a person did in this one
    /// last: they pressed what the other one is about to show or to ask. `to` is the number of its process. Windows and
    /// macOS need it for a program that runs already; for one that is about to be [started](Handover::give_to) there is
    /// none.
    ///
    /// `then` is called once whatever happens, soon and mostly on the thread of the event loop. It has none where the
    /// desktop knows no such thing, where nobody did anything here yet, and once the run is over. Ask right after what
    /// was done: a desktop remembers it for a few seconds. If it was done in a window that an [`Outlet`] shows, whoever is
    /// there is asked ([`Outlet::hand_over`]).
    pub fn hand_over(&self, to: Option<u32>, then: impl FnOnce(Option<Handover>) + Send + 'static) {
        let wish = handover::Wish::new(to, then);
        if let Some(desk) = self.desk.upgrade() {
            desk.wish(wish);
        }
    }

    /// Another program gave this one leave to come to the front. The next of its windows that opens on its own, or asks
    /// for the [focus](WindowCommand::Focus), does so by it; it is forgotten after ten seconds. Say it before the
    /// application hears why the window is to open.
    pub fn handed(&self, leave: Handover) {
        if let Some(desk) = self.desk.upgrade() {
            desk.hand(leave);
        }
    }
}

/// What changed since the host last asked, as an application answers it in [`Render::woken`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed<A> {
    /// Every window may look different.
    All,
    /// Only this one does. `None` is the window of the run.
    Window(Option<A>),
    /// None does.
    Nothing,
}

impl<A: PartialEq> Changed<A> {
    /// What changed if both are so.
    pub fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Nothing, changed) | (changed, Self::Nothing) => changed,
            (one, other) if one == other => one,
            _ => Self::All,
        }
    }
}

/// Application-owned replies for one current request. A request may report
/// progress and completion. Starting another discards even unread old results.
pub struct Replies<T>(Option<std::sync::mpsc::Receiver<T>>);

impl<T> Default for Replies<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> Replies<T> {
    /// Replace the current request and get a callback suitable for a worker.
    /// Each successful send publishes the value before asking for a frame.
    /// The callback neither borrows the model nor keeps a window alive.
    pub fn start(
        &mut self,
        redraw: Option<&Redraw>,
    ) -> impl Fn(T) + Clone + Send + Sync + 'static + use<T>
    where
        T: Send + 'static,
    {
        let (send, receive) = std::sync::mpsc::channel();
        self.0 = Some(receive);
        let redraw = redraw.cloned();
        move |value| {
            if send.send(value).is_ok()
                && let Some(redraw) = &redraw
            {
                redraw.request();
            }
        }
    }

    /// Take one pending result without waiting. Drain until `None` in each
    /// frame, since several arrivals can share a single wake.
    pub fn take(&mut self) -> Option<T> {
        use std::sync::mpsc::TryRecvError;
        match self.0.as_ref()?.try_recv() {
            Ok(value) => Some(value),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.cancel();
                None
            }
        }
    }

    /// Discard this request's queue. Future callbacks for it do not wake the host.
    /// This does not cancel the underlying work or retract a wake already requested.
    pub fn cancel(&mut self) {
        self.0 = None;
    }
}

#[test]
fn redraw_does_not_keep_a_closed_loop_alive() {
    use std::sync::{Arc, mpsc};
    let (tx, rx) = mpsc::channel();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || tx.send(()).unwrap());
    let handle = Redraw {
        wake: Arc::downgrade(&wake),
        desk: std::sync::Weak::new(),
    };
    handle.request();
    assert_eq!(rx.try_recv(), Ok(()));
    drop(wake);
    handle.request();
    assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    let (tell, told) = mpsc::channel();
    handle.hand_over(None, move |leave| tell.send(leave).unwrap());
    assert_eq!(told.try_recv(), Ok(None));
}

/// A one-shot request returned by [`Render::take_window_command`]. It is asked of whoever shows the window, so that what
/// is in a window need not know where that stands: of the desktop, of the application for a window that belongs to
/// another ([`Render::window_asked`]), and of the outlet for one that is shown there ([`Outlet::asked`]). On Android the
/// system sizes the one surface, and honours only [`Close`](Self::Close); a headless host has no desktop and leaves what
/// is asked of it to the test.
///
/// It is `Eq` and `Hash` so that an application's action type can carry one (a caption button whose action is
/// the command it sends).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WindowCommand {
    /// Ask the desktop window manager to minimize the window.
    Minimize,
    /// Switch the desktop window between maximized and restored states.
    ToggleMaximize,
    /// Exit the desktop loop or ask the Android activity to finish through its input bridge.
    /// Without [the bridge](Render::native_ime), only the system can close an Android window.
    Close,
    /// Maximise the window, or restore it.
    Maximize(bool),
    /// Cover the whole screen without a frame, or return to a window.
    Fullscreen(bool),
    /// Show the window or hide it without closing it. A hidden window draws nothing and receives no input.
    Visible(bool),
    /// Bring the window to the front and give it the keyboard. The desktop decides: it is told which press or key of the
    /// application the request follows, and one that follows none is mostly only marked as wanting attention. What a
    /// person did in another program counts if that one gave [leave](Redraw::handed). A window that nobody sees yet comes
    /// as it appears, and one [inside](Windows::inside) another gets the keyboard of the window around it.
    Focus,
    /// Give the keyboard to what is around the window: to the one it is [inside](Windows::inside), or
    /// [attached](Windows::attached) to. The Tab key does so past the last stop of a window that leaves that key alone;
    /// one that takes every key for itself, a terminal or a canvas, has this to let a person out again without a pointer.
    /// A window that stands on its own keeps the keyboard.
    Leave,
    /// Ask for the person's attention (a flashing task bar entry, a bouncing icon) without taking the keyboard.
    Attention,
    /// Give the content this size, in whole system logical units. The window manager may refuse or adjust it.
    Size(u32, u32),
    /// Put the outer top-left corner here, in the desktop's physical pixels. Wayland ignores it.
    Position(i32, i32),
    /// Change where the window stands among the others.
    Level(WindowLevel),
    /// Let the pointer that is pressed right now move the window: answer a press with it to make any gesture a
    /// caption. Without a pressed pointer nothing happens. A window that belongs to another is held by that pointer from
    /// then on as by a caption it paints itself: see [`Render::window_asked`].
    Drag,
    /// Let the pointer that is pressed right now resize the window from this edge.
    Resize(ResizeEdge),
    /// Paste what is on the clipboard: into the field that is written in, or to [`Render::pasted`] where none is, as
    /// with an editor that is [`Direct`](InputKind::Direct). For a menu, a button or a key of the application's own. It is the clipboard of whoever pressed or typed in the window
    /// last, wherever they are, and where that is not at this desktop the text comes a little later.
    Paste,
    /// The same with what is only selected, where there is a [primary selection](clipboard::has_primary).
    PastePrimary,
}

/// Application state and hooks for one host run. The same application outlives surface
/// changes and composes a fresh scene whenever the host needs updated drawing or targets.
pub trait Render {
    /// Application-defined target identity. Keep it stable across frames and reordering;
    /// equal values denote the same logical target.
    type Action: Copy + Eq;
    /// A one-shot request. Returning None retains the current surface, including a fallback.
    fn take_renderer_change(&mut self) -> Option<Renderer> {
        None
    }
    /// Report the selected backend and preceding failures after surface attachment
    /// or reuse for a renderer change.
    /// It comes after the first frames, which are drawn in software while the driver is opened, and says nothing of
    /// that. With [`WindowOptions::software_first`] set to `false` it comes before them.
    fn renderer_changed(&mut self, _status: RendererStatus) {}
    /// Called on the event-loop thread before composition. Together with [`Self::frame_finished`],
    /// lets a watchdog tell a stuck driver or blocked present from an idle loop.
    fn frame_started(&mut self) {}
    /// Called when a draw attempt returns, even on failure or when unchanged pixels were reused.
    /// This does not imply that the display has shown the frame.
    fn frame_finished(&mut self) {}
    /// Zoom requested for the viewport in system logical units (not zoomed units).
    /// The host clamps finite results to 0.25–4 and uses one for non-finite results.
    fn ui_scale(&self, _width: f32, _height: f32) -> f32 {
        1.
    }
    /// The single delivery path for targeted input. Return true to consume
    /// the event and request a frame. Accepting [`DragPhase::Start`] captures
    /// the pointer for this target until release or cancellation; declining
    /// leaves press, scroll and swipe recognition available.
    fn event(&mut self, _target: Self::Action, _event: Event) -> bool {
        false
    }
    /// Opt in to a client-drawn caption. Unclaimed space in this strip drags the window.
    /// Return its height in logical scene pixels, or `None` for system decorations.
    fn caption_height(&self) -> Option<f32> {
        None
    }
    /// Take one pending window request, returning `None` if there is none.
    /// Android handles only close requests and requires a native input bridge.
    fn take_window_command(&mut self) -> Option<WindowCommand> {
        None
    }
    /// Called once per run, not once per surface or frame. Keep subscriptions
    /// in the app and cancel them when it drops. No window is required here.
    fn mounted(&mut self, _redraw: Redraw) {}
    /// The application woke the host with [`Redraw::request`]. What came meanwhile from a worker or from elsewhere is
    /// best taken in here: it is called once for all requests since the last time, before anything is composed, and
    /// also while no window is seen and none would be.
    ///
    /// Only what changed is composed. The default is [`Changed::All`].
    fn woken(&mut self) -> Changed<Self::Action> {
        Changed::All
    }
    /// Give the keyboard focus to this control of the window at hand, as the Tab key does, or to none (`Some(None)`).
    /// Taken once after each event, like [`take_window_command`](Self::take_window_command).
    ///
    /// Tab brings the focus to a control, and it stays there: Enter and the space bar press that one. An application
    /// whose own keys take over again, those of a list or a canvas, says `Some(None)`; the Tab key goes on from where it
    /// was. One that closes a menu gives the focus back to the button that opened it. A control that the next frame does
    /// not have gets none.
    fn take_focus(&mut self) -> Option<Option<Self::Action>> {
        None
    }
    /// Return the focused editor and its target for [`Event::Input`] notifications.
    /// Return `None` when no field is active. The editor remains owned by the application.
    fn editor(&mut self) -> Option<(Self::Action, &mut Editor)> {
        None
    }
    /// Consume a press before the active editor and navigation commands see it.
    /// Return `true` to request a frame and stop routing, `false` to continue.
    fn key(&mut self, _key: &Keystroke) -> bool {
        false
    }
    /// Releases are delivered here only, never to the editor or navigation.
    /// Return `true` to request a frame, `false` for no redraw from this hook.
    fn key_up(&mut self, _key: &Keystroke) -> bool {
        false
    }
    /// Text was pasted in the window at hand while no [editor](Self::editor) is active there, or one that is
    /// [`Direct`](InputKind::Direct): what [`WindowCommand::Paste`] asked for, or what a person gave a window that is
    /// shown elsewhere. It is never empty. Return true to redraw.
    fn pasted(&mut self, _text: &str) -> bool {
        false
    }
    /// The held modifiers changed, including when no key reaches the
    /// application (a pointer gesture reads them here). Return true to redraw.
    fn modifiers_changed(&mut self, _mods: Modifiers) -> bool {
        false
    }
    /// The window gained or lost the keyboard; a loss is reported once,
    /// before an active drag is cancelled. Return true to redraw. What is only painted another way needs no hook:
    /// [`Feedback::window_focused`] says so in every frame.
    fn focus_changed(&mut self, _focused: bool) -> bool {
        false
    }
    /// The window's size, position, scale, or its maximised, minimised, full-screen, focused or visible state
    /// changed; also called once when the window opens. Return true to redraw.
    fn window_changed(&mut self, _state: &WindowState) -> bool {
        false
    }
    /// A new title for the window, taken after each event like [`take_window_command`](Self::take_window_command). It is
    /// called so from then on, also where it stands later: on the desktop, or in an [`Outlet`].
    fn take_window_title(&mut self) -> Option<String> {
        None
    }
    /// Name the windows there are now besides the first, from the application's state, and where each stands: on its own
    /// ([`Windows::show`]), attached to another ([`Windows::attached`]) or inside another ([`Windows::inside`]). The host
    /// asks after events, wakes and deadlines, before it sleeps; it opens what is named for the first time, moves what is
    /// named another way and closes what is no longer named. The default names none: the run has the one window it was
    /// started with.
    ///
    /// The window of the run is not named here. It closes like any other, and the run ends when no window is left that
    /// stands on its own.
    fn windows(&self, _windows: &mut Windows<Self::Action>) {}
    /// Everything the host calls from now on is about this window, until it says another: composing, events, keys, the
    /// editor, dropped files, the state reported, the commands and the title taken. `None` is the window of the run.
    /// An application that names no window is never told.
    ///
    /// A window that is no longer named, or was closed with [`close_asked`](Self::close_asked), is not heard of again.
    fn in_window(&mut self, _window: Option<Self::Action>) {}
    /// What is in this window, if that is a value of its own with hooks of its own: a page, a document, a canvas, a view
    /// that another application lends. `None`, the default, is the application itself. The host then calls that value for
    /// what is about the window, and the application forwards nothing. It is asked for before each use, so it may be
    /// another whenever the application's state says so; what is not there any more hears nothing. What comes later is
    /// not told again what the window heard before, and finds in every frame whether that has the keyboard
    /// ([`Feedback::window_focused`]).
    ///
    /// - **The content** composes the window and its satellites, has the editor, the caption and what is pasted. Of
    ///   events, files, commands, the title and what is carried, the application has what the content leaves.
    /// - **The application** hears first of keys and contacts, for what it takes in every window, and alone of everything
    ///   about the run and about where windows stand: [`files_opened`](Self::files_opened), [`windows`](Self::windows),
    ///   [`window_asked`](Self::window_asked), [`window_pulled`](Self::window_pulled),
    ///   [`carried_window`](Self::carried_window). A content that wants its window moved asks with a [`WindowCommand`], as
    ///   everything does that does not know where it stands.
    /// - **Both** hear of the window's state, its focus, held modifiers, released keys and presses, and of a wake
    ///   ([`woken`](Self::woken), where a content answers for its own window). A window closes if neither says no.
    /// - Their zooms are multiplied. Of [`gestures`](Self::gestures) and [`scroll_physics`](Self::scroll_physics) the
    ///   content's hold where they are not the defaults, and else the application's.
    ///
    /// The hooks of a content that are the application's alone are never called.
    fn content(
        &mut self,
        _window: Option<Self::Action>,
    ) -> Option<&mut dyn Render<Action = Self::Action>> {
        None
    }
    /// The person asked the system to close the window at hand. `true`, the default, closes it; `false` keeps it and
    /// requests a frame, for an application that has something to ask first.
    ///
    /// A free window closed this way stays closed until [`windows`](Self::windows) has stopped naming it once.
    fn close_asked(&mut self) -> bool {
        true
    }
    /// The window at hand belongs to another, being [attached](Windows::attached) to it or [inside](Windows::inside)
    /// it, and is asked for what the system does with a window that stands alone. A person pulls at its caption
    /// ([`Scene::window_drag`], [`Self::caption_height`]): that is [`WindowCommand::Drag`], once the pointer left its
    /// place. A double press there is [`WindowCommand::ToggleMaximize`]. The application's own commands for it that only
    /// a window alone can obey come here too, so what is in the window need not know where it stands.
    ///
    /// Where it goes is the application's to say. To let a person pull it out of its parent, return true for the drag
    /// and [carry](Self::take_carry) the window itself ([`Carry::window`]). A drag that is declined goes on as
    /// [`Self::window_pulled`]. Return true for what was done; it requests a frame of the window and of its parent.
    fn window_asked(&mut self, _command: WindowCommand) -> bool {
        false
    }
    /// A person sizes the window at hand by an edge ([`Scene::window_resize`]), or moves it by its caption after
    /// [`Self::window_asked`] declined the drag, and it belongs to another window. [`Pulled`] says where it would stand
    /// then, and whether the person let go. Return true to have taken that: name the window so from now on, with
    /// [`Windows::attached`] or where the parent's scene shows it, or anywhere else. The default leaves it where it is.
    ///
    /// A window that is taken inside its parent is held on as it goes to a side of that one and in again. One that is
    /// attached as it is taken is held by a window of its own: let it lie over the parent, where it looks as it does
    /// inside, and name it there once it is let go. One that goes to stand on its own or with another window hears no
    /// more of it ([`Self::take_carry`] is for that).
    fn window_pulled(&mut self, _pulled: Pulled) -> bool {
        false
    }
    /// Observe the start of a primary pointer gesture anywhere in the scene,
    /// including empty or shielded space. The point is in logical scene units;
    /// time is on the same input clock as [Drag::time]. Routing has already run:
    /// returning true requests a frame only, never consumes or redirects input.
    /// Excludes secondary buttons, keyboard activation, window frame actions,
    /// additional contacts and touches taken before routing (see [Self::touch]).
    fn observe_press(&mut self, _pointer: Pointer, _point: (f32, f32), _time: Duration) -> bool {
        false
    }
    /// One contact of a touch screen, before any gesture is recognised from it. The answer to
    /// [`TouchPhase::Start`] decides the contact: `true` takes it for its whole life, so that it never presses,
    /// drags, scrolls or joins a pinch, and requests a frame; `false` leaves it to the usual routing. Later phases
    /// of every contact are still reported here, and their answer only requests a frame.
    fn touch(&mut self, _touch: &Touch) -> bool {
        false
    }
    /// Files are held over the window at `hover.point`, or left it without being dropped (`None`). Return `true`
    /// for a point where a drop would be taken: the platform then shows that the drop is accepted, a frame is
    /// requested, and a release delivers [`files_dropped`](Self::files_dropped). The default refuses every drop.
    /// For `None` the answer only requests a frame.
    ///
    /// Files are over a [satellite](Scene::satellite) as they are over the window, and do not leave as they go from the
    /// one to the other. The point is then in the bounds the satellite was named with, which may be past the window's
    /// edge. What is under it is covered there, so look for the point in the satellites first.
    fn files_hovered(&mut self, _hover: Option<FileHover>) -> bool {
        false
    }
    /// Files were dropped at `point` (logical scene pixels) after [`files_hovered`](Self::files_hovered) accepted
    /// that point. `paths` are local paths; entries that are not local files were left out. Return true to redraw.
    fn files_dropped(&mut self, _paths: &[std::path::PathBuf], _point: (f32, f32)) -> bool {
        false
    }
    /// The person opened these files with this application from elsewhere: in a file manager, from another program, on
    /// its icon. It is about no window, and is said also while there is none; where a file is shown is the application's
    /// to say, in a window it names from now on ([`Self::windows`]) or in one that is there. `paths` are local paths;
    /// what is no file of this computer was left out. Return what looks different, as from [`Self::woken`].
    ///
    /// Only macOS says so. It has one run of an application and tells that one. One that it started for the files hears
    /// of them after [`Self::mounted`] and before the first [`Self::windows`]; they are not among its arguments. It offers
    /// an application the kinds of files that are named in its bundle. Windows and the desktops of Linux start the program
    /// again, with the files as arguments: an application that is to run once looks for itself as it starts, hands them
    /// over in a way of its own, and lets the one that runs come to the front ([`Handover`]). Android starts an activity
    /// with an intent.
    fn files_opened(&mut self, _paths: &[std::path::PathBuf]) -> Changed<Self::Action> {
        Changed::Nothing
    }
    /// Request the platform text input bridge. The default is `false`.
    /// Android asks once after [mounting](Self::mounted); desktop and headless hosts
    /// never call this hook. If construction fails, [`run`] returns an error naming the cause.
    ///
    /// On Android, returning `true` requires an activity extending `dev.xen.ui.XenActivity`,
    /// `minSdk` ≥ 30 and `compileSdk` ≥ 33. Name the native library in `android.app.lib_name`
    /// and load it in a static initializer.
    fn native_ime(&self) -> bool {
        false
    }

    /// Measures for a press, hold, drag, scroll, swipe and double press. The
    /// host samples them on each new press and for each wheel direction decision.
    fn gestures(&self) -> Gestures {
        Gestures::default()
    }
    /// Settings for touch release on this viewport. Return None for a surface
    /// that must stop immediately. Wheel and mouse input never add momentum.
    fn scroll_physics(&self, _target: Self::Action) -> Option<ScrollPhysics> {
        Some(ScrollPhysics::default())
    }
    /// Compose drawing and targets in logical scene bounds, including any content offset.
    /// Return a delay from frame start to request another frame, or `None` to add no deadline.
    /// The host may recompose for hit testing without presenting pixels.
    fn render(&mut self, s: &mut Scene<Self::Action>, bounds: Rect) -> Option<Duration>;
    /// Begin to carry something over the application's windows (D-0051). Asked after each event; take it once, while the
    /// pointer that drags it is still down: from a [`Drag`] that left its place, for one. The element that had the
    /// gesture hears no more of it, neither an end nor a cancellation. What the pointer passes is told as
    /// [`Event::Carry`] to the regions registered with [`Scene::on_carry`] in every window and satellite, and
    /// [`Self::carry_ended`] says how it ended. One thing is carried at a time. It can be let go over another program
    /// too, which is then given what [`Carry::contents`] names (D-0055).
    fn take_carry(&mut self) -> Option<Carry> {
        None
    }
    /// Paint what is under the pointer while something is carried, in a scene of its own that is as large as
    /// [`Carry::size`] said. Asked at the beginning, with every frame of a window, and after the delay returned here.
    /// What it registers is not reached.
    fn render_carried(&mut self, _s: &mut Scene<Self::Action>, _bounds: Rect) -> Option<Duration> {
        None
    }
    /// The window that stands under the pointer in place of the picture while something is carried, from the
    /// application's state: one that [`Self::windows`] names with [`Windows::show`]. `None`, the default, is the
    /// picture. It may change at any moment on the way: the picture over a place that shows itself what would become of
    /// the window there, the window anywhere else. One that is named for the first time meanwhile opens there.
    ///
    /// The window is held at [`Carry::window_grip`]. It is no place to let go over, and neither is what is attached to
    /// it: what is under it is told. It stays where the pointer lets go of it, also on a system that does not say where
    /// that is ([`CarryEnd::Left`]), and one that stood on the desktop before goes back there if the person thinks
    /// better of it, where the system can.
    ///
    /// Whether the system can is [`WindowState::carries_windows`]. Where it cannot, there is the picture.
    fn carried_window(&self) -> Option<Self::Action> {
        None
    }
    /// Carrying ended, in one of the ways [`CarryEnd`] names. Said once for each [`Self::take_carry`] that gave
    /// something, also when it could not begin. It is about no window in particular. Return true to request a frame of
    /// every window that is seen.
    fn carry_ended(&mut self, _end: CarryEnd) -> bool {
        false
    }
    /// Compose what the satellite `id` shows, after a frame that named it with [`Scene::satellite`]. `s` is a scene
    /// of its own and `bounds` is where the satellite stands in the window's scene: draw and register inside it, in
    /// those coordinates. Its targets are answered by [`Self::event`], whose points are in the same coordinates.
    /// Return a delay as [`Self::render`] does.
    ///
    /// A satellite that a pointer is down on keeps the bounds it was pressed at until the pointer is let go,
    /// whatever the frames in between name. To show it carried, name another where it would go and paint nothing in
    /// this one: it is not seen then, and keeps the pointer as long as its scene registers the target.
    fn render_satellite(
        &mut self,
        _id: Self::Action,
        _s: &mut Scene<Self::Action>,
        _bounds: Rect,
    ) -> Option<Duration> {
        None
    }
}
