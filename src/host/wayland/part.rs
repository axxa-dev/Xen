//! A surface that is a part of a window to the compositor (`wl_subsurface`): an attached window (D-0056) or a satellite
//! (D-0044).
//!
//! The compositor knows the two as one window, and so it stacks, lists, minimises and closes them as one, and a press in
//! either brings the keyboard to both. A part may lie outside of the window it is of. Where it stands is said by that
//! window, with a commit: the one that brings its next frame, or one that brings nothing else. A new size is shown in one
//! step with the place for it, because what a part shows can be held back until that commit.
use super::Native;
use wayland_client::protocol::{
    wl_subcompositor::WlSubcompositor, wl_subsurface::WlSubsurface, wl_surface::WlSurface,
};

/// Whether what stands against a window can be a part of it.
///
/// No compositor says what it does with what a window shows outside of itself. Those that were seen to show it, and that
/// keep a popup over the windows of every program or give a press in it no keyboard, are known by what they alone offer.
/// On all others it is a popup, which was seen everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Parts {
    /// GNOME Shell has extensions that shape windows, COSMIC shapes all, and niri those a person tells it to.
    Never,
    /// Those made with wlroots, unless the window is a tile: Sway cuts one at its sides.
    Free,
    /// KWin and Weston.
    Always,
}

impl Parts {
    /// `has` is whether the compositor offers what is called so.
    pub(super) fn of(has: impl Fn(&str) -> bool) -> Self {
        if has("org_kde_plasma_shell") || has("weston_desktop_shell") {
            Self::Always
        } else if has("zwlr_export_dmabuf_manager_v1") {
            Self::Free
        } else {
            Self::Never
        }
    }

    /// Whether what is attached to `window` can be a part of it as it stands now.
    pub(super) fn attaches(self, window: &Native) -> bool {
        let tile = || (window.line().last()).is_some_and(|alone| alone.shared().tiled.all());
        match self {
            Self::Never => false,
            Self::Free => !tile(),
            Self::Always => true,
        }
    }

    /// Whether a satellite of `window` can. Many are there for a moment, as a menu is, and nothing about the window is to
    /// change for that: where the compositor frames it, a satellite is a popup, since the frame could cut a part away.
    /// And a part of what is a part itself would lie under those beside it.
    pub(super) fn takes_satellites(self, window: &Native) -> bool {
        window.toplevel().is_some() && !window.shared().framed && self.attaches(window)
    }
}

/// A part, as the compositor was told of it.
#[derive(Debug)]
pub(super) struct Part {
    part: WlSubsurface,
    /// The corner the compositor was told last.
    told: Option<(i32, i32)>,
    /// What it shows is held back until its window is committed.
    held: bool,
}

impl Part {
    /// Makes `surface` a part of `window`. It lies over the window and over the parts made before it.
    pub(super) fn new(parts: &WlSubcompositor, surface: &WlSurface, window: &Native) -> Self {
        let part = parts.get_subsurface(surface, window.wl(), &window.queue, ());
        part.set_desync();
        Self {
            part,
            told: None,
            held: false,
        }
    }

    /// Whether the compositor was told that it stands there.
    pub(super) fn is_at(&self, corner: (i32, i32)) -> bool {
        self.told == Some(corner)
    }

    /// Has it stand there with the next commit of its window.
    pub(super) fn tell(&mut self, corner: (i32, i32)) {
        self.told = Some(corner);
        self.part.set_position(corner.0, corner.1);
    }

    /// Has what it shows from now on wait for the next commit of its window.
    pub(super) fn hold(&mut self) {
        self.held = true;
        self.part.set_sync();
    }

    /// Whether what it shows waits for the next commit of its window.
    pub(super) fn is_held(&self) -> bool {
        self.held
    }

    /// Its window was committed: what it shows from now on is seen at once again.
    pub(super) fn release(&mut self) {
        if std::mem::take(&mut self.held) {
            self.part.set_desync();
        }
    }

    /// Takes away what makes it a part, before its surface goes.
    pub(super) fn destroy(&self) {
        self.part.destroy();
    }
}
