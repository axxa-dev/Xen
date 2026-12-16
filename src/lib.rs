#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![doc = include_str!("../README.md")]
pub use xen_scene::*;
mod typeface;
mod vector;
pub use typeface::Typeface;
mod editor;
pub use editor::{Editor, InputKind, Placement};
#[cfg(any(test, target_os = "android"))]
mod android_cpu;
mod damage;
mod gpu;
mod host;
mod input;
mod kinetic;
pub use kinetic::ScrollPhysics;
mod label;
pub use label::{Align, Label, TextSize};
mod raster;
mod renderer;
#[cfg(test)]
mod testfont;
mod timing;
#[cfg(not(target_os = "android"))]
pub use host::headless::{Headless, Pointer};
pub use host::{run, run_with_renderer};
pub use raster::{PrepareStats, Raster};
pub use renderer::{Renderer, RendererFailure, RendererStatus};
use std::time::Duration;
/// The Android activity handle required by the Android entry points.
#[cfg(target_os = "android")]
pub use winit::platform::android::activity::AndroidApp;
/// A specific rendering implementation. Use [`Renderer`] to choose a fallback policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// Rasterize into a CPU pixel buffer without a GPU adapter.
    Software,
    /// Use the OpenGL backend, including OpenGL ES on supported devices.
    OpenGl,
    /// Use the Vulkan backend.
    Vulkan,
}

impl Backend {
    /// Validate an explicit choice without probing the platform or falling back.
    /// The caller sets its default only when no value was supplied.
    /// Accepted names are `software`, `gl` and `vulkan`, matched exactly.
    pub const fn from_name(name: &str) -> Result<Self, &'static str> {
        match name.as_bytes() {
            b"software" => Ok(Self::Software),
            b"gl" => Ok(Self::OpenGl),
            b"vulkan" => Ok(Self::Vulkan),
            _ => Err("software | gl | vulkan"),
        }
    }
}

/// A thread-safe request for a future frame, not a queue of events. Publish
/// your data before requesting; multiple requests may share a single frame.
#[derive(Clone)]
pub struct Redraw(std::sync::Weak<dyn Fn() + Send + Sync>);

impl Redraw {
    /// Wake the host from any thread. Once the host releases its waker this is a no-op.
    pub fn request(&self) {
        // A worker finishing after the loop exits must not retain its native waker.
        if let Some(wake) = self.0.upgrade() {
            wake();
        }
    }
}

#[test]
fn redraw_does_not_keep_a_closed_loop_alive() {
    use std::sync::{Arc, mpsc};
    let (tx, rx) = mpsc::channel();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || tx.send(()).unwrap());
    let handle = Redraw(Arc::downgrade(&wake));
    handle.request();
    assert_eq!(rx.try_recv(), Ok(()));
    drop(wake);
    handle.request();
    assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}

/// A one-shot request returned by [`Render::take_window_command`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowCommand {
    /// Ask the desktop window manager to minimize the window.
    Minimize,
    /// Switch the desktop window between maximized and restored states.
    ToggleMaximize,
    /// Exit the desktop loop or ask the Android activity to finish through its input bridge.
    /// Without [the bridge](Render::native_ime), only the system can close an Android window.
    Close,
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
    fn renderer_changed(&mut self, _status: RendererStatus) {}
    /// Called on the event-loop thread before a frame is composed and after it was presented or failed, so a
    /// watchdog can tell a frame that never completes (a stuck driver call, a blocked present) from an idle loop.
    fn frame_started(&mut self) {}
    /// Called when a draw attempt returns, even on failure. This does not imply
    /// that the display has shown the frame.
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
    /// The held modifiers changed, including when no key reaches the
    /// application (a pointer gesture reads them here). Return true to redraw.
    fn modifiers_changed(&mut self, _mods: Modifiers) -> bool {
        false
    }
    /// The window gained or lost the keyboard; a loss is reported once,
    /// before an active drag is cancelled. Return true to redraw.
    fn focus_changed(&mut self, _focused: bool) -> bool {
        false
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

    /// Settings for touch release on this viewport. Return None for a surface
    /// that must stop immediately. Wheel and mouse input never add momentum.
    fn scroll_physics(&self, _target: Self::Action) -> Option<ScrollPhysics> {
        Some(ScrollPhysics::default())
    }
    /// Compose drawing and targets in logical scene bounds, including any content offset.
    /// Return a delay from frame start to request another frame, or `None` to add no deadline.
    /// The host may recompose for hit testing without presenting pixels.
    fn render(&mut self, s: &mut Scene<Self::Action>, bounds: Rect) -> Option<Duration>;
}
