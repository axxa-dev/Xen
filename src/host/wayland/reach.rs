//! How far the screen goes around a window that others are attached to (D-0056).
//!
//! No program is told where its windows stand. But a popup can ask to be made smaller where it does not fit, and the
//! compositor says how large that is before the popup shows anything. So the compositor is asked for a popup of the
//! window, larger than any screen, and once it answered the popup is gone. What was left of it is the screen, or the part
//! of it a desktop has for windows, measured from the corner of the window. One answer serves all that is attached to
//! it, and nothing is asked while one of those is pulled along its parent. A popup of the size and the place of an
//! attached window would not do: of one that is wholly past the edge KWin says that it fits, and what Mutter says is no
//! place.
//!
//! Nobody is told that a window was moved. So it is asked again when it may have been: when the window is sized, comes to
//! another screen, and when a person comes back to it, as the pointer does at the end of a move.
//!
//! It is asked of a window from the first one on that is attached to it, also while there is none: whoever took that away
//! for want of room hears when there is some again. Of a window that never had any nothing is asked.
//!
//! A window that is minimised must not be asked of: GNOME Shell brings it back for that, Mutter shows what is attached
//! to it, and Weston falls over. So nothing is asked of a window that is not the active one, nor after the application
//! had it minimised.
use super::{Native, Output, Services, State, satellites};
use crate::host::port::{self, Area, Place};
use wayland_client::{Connection, Dispatch, QueueHandle, protocol::wl_surface::WlSurface};
use wayland_protocols::xdg::shell::client::{
    xdg_popup::{self, XdgPopup},
    xdg_positioner::ConstraintAdjustment,
    xdg_surface::{self, XdgSurface},
};

/// How far the popup nobody sees goes to each side, in logical units.
const FAR: i32 = 20_000;

/// The popup nobody sees, until the compositor answered.
#[derive(Debug)]
pub(super) struct Asked {
    popup: XdgPopup,
    xdg: XdgSurface,
    surface: WlSurface,
    /// What is left of it, from the corner of what the shell counts as the window.
    left: Option<Area>,
}

/// The name of the window whose popup nobody sees.
#[derive(Clone, Copy, Debug)]
pub(super) struct Asks(u32);

/// The screens as they lie around the content of a window that is `size` large, from its corner. The compositor said what
/// is `free` of the one it has the window on, and where each of `all` is on the desktop. `None` if it did not of one of
/// several.
///
/// Which one it has the window on it did not say: only that the window is seen on those that are `on`. It is the one from
/// whose corner the window would be seen on just these.
fn screens(
    free: Area,
    size: (u32, u32),
    on: &[u32],
    all: &[(u32, Option<Area>)],
) -> Option<Vec<Area>> {
    if all.len() < 2 {
        return Some(vec![free]);
    }
    let known = all.iter().map(|&(name, area)| Some((name, area?)));
    let known: Vec<(u32, Area)> = known.collect::<Option<_>>()?;
    // Where the window is on the desktop if that is its screen. What a bar keeps for itself there it did not say either.
    let corner = |((x, y), _): Area| (x - free.0.0, y - free.0.1);
    let shares = |here: Area, (x, y): (i32, i32)| {
        let along = |at: i32, length: u32, from: i32, long: u32| {
            at < from.saturating_add_unsigned(long) && from < at.saturating_add_unsigned(length)
        };
        let ((left, top), (width, height)) = here;
        along(x, size.0, left, width) && along(y, size.1, top, height)
    };
    let seen_on = |at: (i32, i32)| {
        known
            .iter()
            .all(|&(name, area)| shares(area, at) == on.contains(&name))
    };
    let own = known.iter().filter(|(name, _)| on.contains(name));
    let own = own
        .clone()
        .find(|(_, area)| seen_on(corner(*area)))
        .or(own.clone().next());
    let mut screens = vec![free];
    if let Some(&(own, area)) = own {
        let (x, y) = corner(area);
        let others = known.iter().filter(|(name, _)| *name != own);
        screens.extend(others.map(|&(_, ((left, top), size))| ((left - x, top - y), size)));
    }
    Some(screens)
}

impl Asked {
    /// Asks how far the screen goes around `window`, which is shown.
    fn new(services: &Services, window: &Native) -> Option<Self> {
        let (shell, _) = window.shell()?;
        let (queue, asks) = (&services.queue, Asks(window.key));
        let surface = services.compositor.create_surface(queue, ());
        let xdg = services.wm.get_xdg_surface(&surface, queue, asks);
        let far = Place {
            key: 0,
            x: -FAR,
            y: -FAR,
            width: 2 * FAR as u32,
            height: 2 * FAR as u32,
            reached: false,
        };
        let positioner = satellites::positioner(&services.wm, queue, far, (0, 0));
        positioner.set_constraint_adjustment(
            ConstraintAdjustment::ResizeX | ConstraintAdjustment::ResizeY,
        );
        let popup = xdg.get_popup(Some(&shell), &positioner, queue, asks);
        positioner.destroy();
        surface.commit();
        Some(Self {
            popup,
            xdg,
            surface,
            left: None,
        })
    }
}

impl Drop for Asked {
    fn drop(&mut self) {
        self.popup.destroy();
        self.xdg.destroy();
        self.surface.destroy();
    }
}

impl Native {
    /// The window may have been moved.
    pub(super) fn strays(&self) {
        self.shared().strayed = true;
    }
}

impl State {
    /// Asks how far the screen goes around each window that something is attached to, or was, if it may have been moved
    /// since that was asked.
    pub(super) fn settle_reaches(&self) {
        for own in &self.windows {
            let alone = &own.window;
            if alone.toplevel().is_none() {
                continue;
            }
            let all = self.windows.iter().map(|own| &own.window);
            let group = all.filter(|one| one.line().any(|one| one.key == alone.key));
            let asks = {
                let mut shared = alone.shared();
                shared.holds |= group.clone().count() > 1;
                let there = own.active && !shared.leaves && shared.shows != (0, 0);
                shared.holds && there && shared.asked.is_none()
            };
            if asks && group.clone().any(|one| one.shared().strayed) {
                group.for_each(|one| one.shared().strayed = false);
                let asked = Asked::new(&self.services, alone);
                alone.shared().asked = asked;
            }
        }
    }

    /// The compositor said what is left of the popup nobody sees of the window `key`.
    fn reaches(&mut self, key: u32, left: Option<Area>) {
        let Some(own) = self.windows.iter().find(|own| own.window.key == key) else {
            return;
        };
        let mut shared = own.window.shared();
        // One that is as large as it asked to be was not made to fit.
        let left = left.filter(|(_, (width, height))| (*width).max(*height) < 2 * FAR as u32);
        let reach = left.and_then(|((x, y), free)| {
            let free = ((x, y - shared.bar as i32), free);
            let all = self
                .outputs
                .iter()
                .map(|output: &Output| (output.name, output.area()));
            let screens = screens(free, shared.size, &own.screens, &all.collect::<Vec<_>>())?;
            port::reach(((0, 0), shared.size), shared.fullscreen, screens, 1.)
        });
        if std::mem::replace(&mut shared.reach, reach) != reach {
            drop(shared);
            own.report(&mut self.reports, port::Event::Moved);
        }
    }
}

impl Dispatch<XdgPopup, Asks> for State {
    fn event(
        state: &mut Self,
        popup: &XdgPopup,
        event: xdg_popup::Event,
        &Asks(key): &Asks,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some((own, ..)) = state.window(key) else {
            return;
        };
        let mut shared = own.window.shared();
        let asked = shared.asked.as_mut();
        let Some(asked) = asked.filter(|asked| asked.popup == *popup) else {
            return;
        };
        match event {
            xdg_popup::Event::Configure {
                x,
                y,
                width,
                height,
            } => asked.left = Some(((x, y), (width.max(0) as u32, height.max(0) as u32))),
            xdg_popup::Event::PopupDone => {
                shared.asked = None;
                drop(shared);
                state.reaches(key, None);
            }
            _ => {}
        }
    }
}

impl Dispatch<XdgSurface, Asks> for State {
    fn event(
        state: &mut Self,
        xdg: &XdgSurface,
        event: xdg_surface::Event,
        &Asks(key): &Asks,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let xdg_surface::Event::Configure { .. } = event else {
            return;
        };
        let Some((own, ..)) = state.window(key) else {
            return;
        };
        let left = {
            let asked = &mut own.window.shared().asked;
            if asked.as_ref().is_none_or(|asked| asked.xdg != *xdg) {
                return;
            }
            asked.take().and_then(|asked| asked.left)
        };
        state.reaches(key, left);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: (u32, Option<Area>) = (1, Some(((0, 0), (1920, 1080))));
    const RIGHT: (u32, Option<Area>) = (2, Some(((1920, 200), (1280, 1024))));

    /// What is free of a screen of the size of the left one but for a bar at its top, around a window that stands so many
    /// units from its left.
    fn free(from: i32) -> Area {
        ((-from, -100), (1920, 1040))
    }

    #[test]
    fn the_screen_beside_the_one_a_window_is_on_lies_where_the_desktop_has_it() {
        let size = (400, 300);
        let on_left = screens(free(1000), size, &[1], &[LEFT, RIGHT]);
        assert_eq!(on_left, Some(vec![free(1000), ((920, 100), (1280, 1024))]));
        // On both of them the compositor spoke of one: there the window begins, or it would be on the other alone.
        let both = screens(free(1700), size, &[2, 1], &[LEFT, RIGHT]);
        assert_eq!(both, Some(vec![free(1700), ((220, 100), (1280, 1024))]));
        let right = ((-100, -150), (1280, 1024));
        let on_right = screens(right, size, &[2], &[LEFT, RIGHT]);
        assert_eq!(on_right, Some(vec![right, ((-2020, -350), (1920, 1080))]));
    }

    #[test]
    fn a_screen_that_is_nowhere_leaves_only_one_that_is_alone() {
        let size = (400, 300);
        assert_eq!(screens(free(0), size, &[1], &[LEFT]), Some(vec![free(0)]));
        assert_eq!(screens(free(0), size, &[], &[]), Some(vec![free(0)]));
        assert_eq!(screens(free(0), size, &[1], &[LEFT, (2, None)]), None);
    }
}
