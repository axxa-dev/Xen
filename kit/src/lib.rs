#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Standard components built on the public API of [`xen`].
//!
//! The application owns the model, stable action identities and [`Theme`]. Compose
//! components in [`xen::Render::render`] and match the target in [`xen::Render::event`]
//! before reading a component's input. Selection mappers instead bind identities
//! while painting, once per visible item, and are not retained across frames.
//!
//! ```
//! use std::time::Duration;
//! use xen::{Element, Event, Rect, Render, Scene};
//! use xen_kit::{Switch, Theme};
//!
//! struct Mixer {
//!     theme: Theme,
//!     monitoring: bool,
//! }
//!
//! impl Render for Mixer {
//!     type Action = &'static str;
//!
//!     fn render(&mut self, scene: &mut Scene<Self::Action>, view: Rect) -> Option<Duration> {
//!         Switch::new("monitor", self.monitoring, &self.theme)
//!             .named("Monitor")
//!             .paint(scene, view.at(0., 0., 64., 32.));
//!         None
//!     }
//!
//!     fn event(&mut self, target: Self::Action, event: Event) -> bool {
//!         if target != "monitor" {
//!             return false;
//!         }
//!         let Some(on) = Switch::toggled(&event, self.monitoring) else {
//!             return false;
//!         };
//!         self.monitoring = on;
//!         true
//!     }
//! }
//!
//! let mut mixer = Mixer { theme: Theme::dark(), monitoring: false };
//! let view = Rect::new(0., 0., 320., 120.);
//! let mut scene = Scene::default();
//! scene.reset(view);
//! mixer.render(&mut scene, view);
//! let target = scene.target(32., 16.).unwrap();
//! assert!(mixer.event(target, Event::Press));
//! assert!(mixer.monitoring);
//! ```

mod button;
mod controls;
mod dialog;
mod field;
mod glide;
mod hold;
mod list;
pub mod motion;
mod popup;
mod scrollbar;
mod seen;
mod strip;
mod switch;
mod theme;
mod tooltip;

pub use button::Button;
pub use controls::{SegmentLook, Slider, TabLook, Tabs};
pub use dialog::Dialog;
pub use field::TextField;
pub use glide::{Glide, GlideState, OverflowLine};
pub use hold::{Held, HoldState};
pub use list::{List, ListRow};
pub use popup::{PopupPlacement, PopupSide};
pub use scrollbar::{
    Scrollbar, ScrollbarLook, ScrollbarState, ScrollbarTrack, ScrollbarVisibility, TrackPress,
};
pub use seen::EndSeen;
pub use strip::{Strip, StripItem, StripState};
pub use switch::{Gesture, Interaction, Seat, Switch, SwitchLook, SwitchState};
pub use theme::Theme;
pub use tooltip::{Tooltip, TooltipState};

// The guide for coding agents is compiled and run with the documentation tests, so its programs cannot drift.
#[cfg(doctest)]
#[doc = include_str!("../../skills/xen/SKILL.md")]
struct AgentGuide;

// Continuous axis scrolling already accounts for motion. A release-only
// swipe carries the finger displacement, opposite to the content offset.
fn horizontal_scroll(event: &xen::Event) -> Option<xen::Scroll> {
    use xen::{Event, Scroll};
    let by = match *event {
        Event::Scroll(by) => by,
        Event::Swipe { dx } => Scroll::Pixels(-dx),
        _ => return None,
    };
    match by {
        Scroll::Lines(n) | Scroll::Pixels(n) | Scroll::Pages(n) if !n.is_finite() || n == 0. => {
            None
        }
        _ => Some(by),
    }
}
