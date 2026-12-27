//! The screens on X11, what panels leave of each, and the first size of a window that is to fit one (D-0066).
//!
//! The server knows the screens. What is free of them the window manager says, and so it does how thick the frame of a
//! window is. An estimate of that before the window is shown is of no use: Mutter answers with zeros, KWin with nothing.
//! So the window is shown as it was asked for, and nothing is told of it or drawn in it before it has the size it keeps.
//! A person sees nothing of a window before the window manager showed it either way.
use super::{Atoms, Own, Screen, State, numbers, physical};
use crate::{
    Render,
    host::{
        Host,
        port::{self, Area},
    },
};
use std::time::{Duration, Instant};
use x11rb::{
    NONE,
    connection::Connection as _,
    protocol::{
        randr::ConnectionExt as _,
        xproto::{AtomEnum, ConnectionExt as _},
    },
    xcb_ffi::XCBConnection,
};

/// How far a window is that is to fit its screen, while the window manager has a say in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum First {
    /// The window manager has yet to show it. Nobody can see it before, however long that takes.
    Unshown,
    /// It is shown, and how thick its frame is has yet to be said.
    Shown(Instant),
    /// It is too large for one of several screens, and the window manager may still be putting it on another.
    Placed(Instant),
    /// It is to become smaller.
    Asked(Instant),
}

/// How long a window that is shown waits for what the window manager has to say of it, and for its place: KWin puts it
/// there up to 5 ms after it is shown, Mutter up to 30.
const ANSWERS: Duration = Duration::from_secs(1);
const PLACES: Duration = Duration::from_millis(50);

impl First {
    /// When it is gone on with at the latest.
    fn until(self) -> Option<Instant> {
        match self {
            Self::Unshown => None,
            Self::Shown(until) | Self::Placed(until) | Self::Asked(until) => Some(until),
        }
    }
}

impl Screen {
    pub fn area(self) -> Area {
        (self.position, self.size)
    }
}

/// Every screen, the one the desktop calls its first before the others. Where the server tells of none, all there is
/// counts as one.
pub(super) fn screens(conn: &XCBConnection, root: u32) -> Vec<Screen> {
    let told = conn.randr_get_monitors(root, true).ok();
    let told = told.and_then(|cookie| cookie.reply().ok());
    let mut monitors = told.map_or_else(Vec::new, |told| told.monitors);
    monitors.sort_by_key(|monitor| !monitor.primary);
    let mut screens: Vec<_> = monitors
        .iter()
        .map(|monitor| Screen {
            position: (monitor.x.into(), monitor.y.into()),
            size: (monitor.width.into(), monitor.height.into()),
            millimetres: (monitor.width_in_millimeters, monitor.height_in_millimeters),
        })
        .collect();
    if screens.is_empty() {
        let mut roots = conn.setup().roots.iter();
        screens.extend(roots.find(|all| all.root == root).map(|all| Screen {
            position: (0, 0),
            size: (all.width_in_pixels.into(), all.height_in_pixels.into()),
            millimetres: (
                all.width_in_millimeters.into(),
                all.height_in_millimeters.into(),
            ),
        }));
    }
    screens
}

/// What the window manager says is free on the desktop a person sees: an area for each screen from one that counts
/// them, else one for all of them together. None where nobody says any.
pub(super) fn told_areas(conn: &XCBConnection, root: u32, atoms: &Atoms) -> Vec<Area> {
    let read = |property| numbers(conn, root, property, AtomEnum::CARDINAL);
    let desktop = read(atoms._NET_CURRENT_DESKTOP);
    let desktop = desktop.first().copied().unwrap_or(0);
    let each = conn.intern_atom(true, format!("_GTK_WORKAREAS_D{desktop}").as_bytes());
    let each = each.ok().and_then(|cookie| cookie.reply().ok());
    let mut told = match each {
        Some(each) if each.atom != NONE => read(each.atom),
        _ => Vec::new(),
    };
    if told.is_empty() {
        // Four numbers for each desktop.
        told = read(atoms._NET_WORKAREA);
        told.drain(..told.len().min(desktop as usize * 4));
        told.truncate(4);
    }
    let areas = told.chunks_exact(4);
    areas
        .map(|area| ((area[0] as i32, area[1] as i32), (area[2], area[3])))
        .collect()
}

/// The part of a screen that is free, of what the window manager told of all: an area that is for several screens is
/// free on each as far as it lies on that one.
pub(super) fn free_part(screen: Area, told: &[Area]) -> Option<Area> {
    let parts = told.iter().filter_map(|area| common(screen, *area));
    parts.max_by_key(|part| pixels(*part))
}

/// What panels leave of every screen, in the order of [`screens`]: all of one where nobody says.
pub(super) fn work_areas(conn: &XCBConnection, root: u32, atoms: &Atoms) -> Vec<Area> {
    let told = told_areas(conn, root, atoms);
    let screens = screens(conn, root).into_iter().map(Screen::area);
    screens
        .map(|screen| free_part(screen, &told).unwrap_or(screen))
        .collect()
}

/// What two parts of the desktop have in common.
fn common(one: Area, other: Area) -> Option<Area> {
    let along = |(at, length): (i32, u32), (from, long): (i32, u32)| {
        let end = |at: i32, length| at.saturating_add_unsigned(length);
        let (at, end) = (at.max(from), end(at, length).min(end(from, long)));
        (at < end).then(|| (at, end.abs_diff(at)))
    };
    let (x, width) = along((one.0.0, one.1.0), (other.0.0, other.1.0))?;
    let (y, height) = along((one.0.1, one.1.1), (other.0.1, other.1.1))?;
    Some(((x, y), (width, height)))
}

fn pixels((_, (width, height)): Area) -> u64 {
    u64::from(width) * u64::from(height)
}

/// The area most of `window` is in, or the first.
fn most(window: Area, areas: &[Area]) -> Option<Area> {
    let shares = |area: &&Area| common(window, **area).map_or(0, pixels);
    // The last of those that have as much of it as any is found.
    areas.iter().rev().max_by_key(shares).copied()
}

impl State {
    /// Has a window that opens fit its screen: at once if there is nobody but the server to ask, else once the window
    /// manager has shown it.
    pub(super) fn begin_first(&mut self, at: usize) {
        if self.windows[at].managed && self.manager().runs {
            self.windows[at].window.shared().first = Some(First::Unshown);
        } else if let Some((corner, size)) = self.fitting(at) {
            let own = &mut self.windows[at];
            own.origin = corner;
            own.window.shared().size = size;
            own.window.ask(size, (Some(corner.0), Some(corner.1)));
        }
    }

    /// When a window that waits for its first size is gone on with, whatever was said by then.
    pub(super) fn first_until(&self) -> Option<Instant> {
        let first = |own: &Own| own.window.shared().first?.until();
        self.windows.iter().filter_map(first).min()
    }

    /// Goes on with every window that is to fit its screen and is not settled yet. Once one is, the host reads it anew.
    pub(super) fn settle_first<T: Render>(&mut self, host: &mut Host<T>) -> Result<(), String> {
        for at in 0..self.windows.len() {
            let Some(first) = self.windows[at].window.shared().first else {
                continue;
            };
            let next = self.next_first(at, first);
            {
                let mut shared = self.windows[at].window.shared();
                shared.first = next;
                shared.redraw |= next.is_none();
            }
            if next.is_none() {
                self.say(host, at, port::Event::Reshaped)?;
            }
        }
        Ok(())
    }

    /// What is waited for next of the window at `at`. `None` once it has the size it keeps.
    fn next_first(&mut self, at: usize, first: First) -> Option<First> {
        let now = Instant::now();
        let frames = self.manager().frames;
        let led = self.led().map(|(key, _)| key);
        let own = &self.windows[at];
        if !own.shown {
            return Some(First::Unshown);
        }
        let first = match first {
            First::Unshown => First::Shown(now + ANSWERS),
            first => first,
        };
        // The pointer has the place of one that is carried.
        let (named, led) = (own.named.is_some(), led == Some(own.window.key));
        let over = first.until().is_some_and(|until| until <= now);
        let asked = matches!(first, First::Asked(_));
        match first {
            First::Shown(_) if frames && own.borders.is_none() && !over => return Some(first),
            First::Asked(_) if over => return None,
            _ if asked || named || led || over || !self.depends(at) => {}
            First::Placed(_) => return Some(first),
            _ => return Some(First::Placed(now + PLACES)),
        }
        let (corner, size) = self.fitting(at)?;
        let own = &self.windows[at];
        let (is, held) = {
            let shared = own.window.shared();
            (shared.size, shared.maximized)
        };
        if !(asked || held) {
            // The window manager chose a place for a side that has room, and may not have told of it yet.
            let x = (named || is.0 != size.0 && !led).then_some(corner.0);
            let y = (named || is.1 != size.1 && !led).then_some(corner.1);
            own.window.ask(size, (x, y));
        }
        // Where the window stands is the window manager's in the end.
        (is != size).then_some(if asked {
            first
        } else {
            First::Asked(now + ANSWERS)
        })
    }

    /// Whether the size of the window at `at` depends on which of several screens it is on.
    fn depends(&self, at: usize) -> bool {
        let ((_, (width, height)), _) = self.windows[at].outer();
        let areas = work_areas(&self.conn, self.root.root, &self.atoms);
        let small = |(_, room): &Area| width > room.0 || height > room.1;
        areas.len() > 1 && areas.iter().any(small)
    }

    /// The outer corner and the size of the content with which the window at `at` fits the screen most of it is on.
    /// `None` if it does as it is.
    fn fitting(&self, at: usize) -> Option<Area> {
        let own = &self.windows[at];
        let (outer, frame) = own.outer();
        let least = own.window.limits.min;
        let least = least.map_or((0, 0), |least| physical(least, self.scale));
        let areas = work_areas(&self.conn, self.root.root, &self.atoms);
        let (corner, size) = port::fit(outer, frame, least, most(outer, &areas)?);
        ((corner, size) != outer).then_some((corner, (size.0 - frame.0, size.1 - frame.1)))
    }
}

impl Own {
    /// Where the window is with its frame, as far as that is known, and what the frame takes of it. Where the
    /// application named a place, that is where it is to be.
    fn outer(&self) -> (Area, (u32, u32)) {
        let [left, right, top, bottom] = self.borders.unwrap_or_default();
        let frame = (left + right, top + bottom);
        let (width, height) = self.window.shared().size;
        let corner = (self.origin.0 - left as i32, self.origin.1 - top as i32);
        let corner = self.named.unwrap_or(corner);
        ((corner, (width + frame.0, height + frame.1)), frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Area = ((0, 0), (1280, 960));
    const RIGHT: Area = ((1280, 0), (800, 600));

    #[test]
    fn a_screen_has_the_part_of_the_free_area_that_lies_on_it() {
        // One area for each screen, in whichever order.
        let each = [((1280, 32), (800, 568)), ((0, 0), (1280, 912))];
        assert_eq!(free_part(LEFT, &each), Some(((0, 0), (1280, 912))));
        assert_eq!(free_part(RIGHT, &each), Some(((1280, 32), (800, 568))));
        // One for both together: the panel under the left one is below the right one.
        let all = [((0, 0), (2080, 912))];
        assert_eq!(free_part(LEFT, &all), Some(((0, 0), (1280, 912))));
        assert_eq!(free_part(RIGHT, &all), Some(RIGHT));
        // Nobody said anything, or something of another screen.
        assert_eq!(free_part(LEFT, &[]), None);
        assert_eq!(free_part(LEFT, &[((1280, 0), (800, 600))]), None);
    }

    #[test]
    fn a_window_is_on_the_screen_that_has_most_of_it() {
        let areas = [LEFT, RIGHT];
        assert_eq!(most(((1000, 100), (700, 300)), &areas), Some(RIGHT));
        assert_eq!(most(((1000, 100), (500, 300)), &areas), Some(LEFT));
        assert_eq!(
            most(((5000, 5000), (500, 300)), &areas),
            Some(LEFT),
            "on none of them: the first"
        );
    }
}
