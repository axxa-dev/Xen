//! Windows that are attached to another on X11 (D-0056).
//!
//! The server knows nothing of windows that belong together. A window manager does, of a window that is transient for
//! another: that one lies over the other and under everything that lies over the other, and both are put away as one.
//! They are not moved as one. That is done here, for everything that stands against a window and against that, in one
//! round for all the server said together.
//!
//! So an attached window is the window manager's if that one says that it puts windows where a program asks for them.
//! One that does not say so, and a server without any, leave the rest to be done here as well: the window is the
//! server's alone, is kept over the one it stands against, and goes from the screen with it.
//!
//! It is given no keyboard. That stays with the window that stands alone, and with it the look of the title bar the
//! window manager paints there; and to a window it does not have a window manager gives none.
use super::{Own, Position, State, length, numbers};
use crate::{
    Render,
    host::{
        Host,
        port::{self, Against, Place, Window as _},
    },
};
use x11rb::{
    NONE,
    connection::Connection as _,
    protocol::xproto::{
        AtomEnum, ChangeWindowAttributesAux, ConfigureWindowAux, ConnectionExt as _, EventMask,
        StackMode,
    },
};

/// What the window manager does, as it says of itself. Nothing of all that where there is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Manager {
    /// There is one.
    pub runs: bool,
    /// It puts a window where the program asks for it.
    pub places: bool,
    /// It gives the keyboard to a window that asks for it.
    pub activates: bool,
    /// It says how thick the frame is that it put around a window.
    pub frames: bool,
    /// It lets a window stay out of what the keyboard goes through from window to window. The one that says so took
    /// palettes from the screen, up to KWin 6.3, while another program had the keyboard.
    switches: bool,
}

/// A part of the screen, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Area {
    pub corner: (i32, i32),
    pub size: (u32, u32),
}

/// What makes a window one that is attached to another.
#[derive(Clone, Copy, Debug)]
pub(super) struct Attached {
    /// Where the host has it stand.
    pub against: Against,
    /// Where it was last asked to be, and where it was then.
    asked: Area,
    was: Area,
}

impl Area {
    /// Where `place` is on the screen, against a window that is here.
    fn beside(self, place: Place, scale: f64) -> Self {
        let (x, width) = along(place.x, place.width, self.size.0, scale);
        let (y, height) = along(place.y, place.height, self.size.1, scale);
        // What the protocol carries.
        let on_screen = |at: i32| at.clamp(i16::MIN.into(), i16::MAX.into());
        Self {
            corner: (
                on_screen(self.corner.0.saturating_add(x)),
                on_screen(self.corner.1.saturating_add(y)),
            ),
            size: (width, height),
        }
    }
}

/// Where `length` units from `at` on begin, and how long they are, in physical pixels along a side that is `side` of
/// those long.
///
/// Whole units need not end on a pixel, and a side need not be whole units long. What ends where the side does ends
/// there to the pixel, so that nothing shows between the two and nothing is covered.
fn along(at: i32, length: u32, side: u32, scale: f64) -> (i32, u32) {
    let whole = (f64::from(side) / scale).round() as i32;
    let end = |at: i32| match at {
        0 => Some(0),
        at => (at == whole).then_some(side as i32),
    };
    let own = self::length(f64::from(length) * scale);
    match (end(at), end(at.saturating_add_unsigned(length))) {
        (Some(from), Some(to)) => (from, to.abs_diff(from)),
        (None, Some(to)) => (to - own as i32, own),
        (Some(from), None) => (from, own),
        (None, None) => ((f64::from(at) * scale).round() as i32, own),
    }
}

impl Attached {
    pub fn new(against: Against, area: Area) -> Self {
        Self {
            against,
            asked: area,
            was: area,
        }
    }

    /// Whether somebody else put it elsewhere, and it has not been asked for since. A window manager that will not have
    /// it where it is to be is not asked for ever.
    fn is_astray(&mut self, is: Area) -> bool {
        if is == self.asked {
            self.was = is;
        }
        is != self.was
    }
}

impl Own {
    /// Where the server says it is.
    fn area(&self) -> Area {
        Area {
            corner: self.origin,
            size: self.window.shared().size,
        }
    }
}

impl State {
    /// What the window manager does. It is asked once, and again when it said something new of itself.
    pub(super) fn manager(&mut self) -> Manager {
        let known = self.manager.unwrap_or_else(|| self.ask_manager());
        *self.manager.insert(known)
    }

    fn ask_manager(&self) -> Manager {
        let (root, atoms) = (self.root.root, &self.atoms);
        let check = |window: u32| {
            let named = atoms._NET_SUPPORTING_WM_CHECK;
            let named = numbers(&self.conn, window, named, AtomEnum::WINDOW);
            named.first().copied()
        };
        // One that ended without a word leaves what it said behind, but not the window it named.
        if check(root).is_none_or(|window| check(window) != Some(window)) {
            return Manager::default();
        }
        let does = numbers(&self.conn, root, atoms._NET_SUPPORTED, AtomEnum::ATOM);
        Manager {
            runs: true,
            places: does.contains(&atoms._NET_MOVERESIZE_WINDOW),
            activates: does.contains(&atoms._NET_ACTIVE_WINDOW),
            frames: does.contains(&atoms._NET_FRAME_EXTENTS),
            switches: does.contains(&atoms._KDE_NET_WM_STATE_SKIP_SWITCHER),
        }
    }

    /// Where a window that is to stand `against` another is to open, and whether it is the window manager's then. What
    /// stands against a window that is the server's alone is so too: a window manager could not keep it over that one.
    /// `None` without that other window.
    pub(super) fn attach(&mut self, against: Against) -> Option<(Attached, Area, bool)> {
        let to = self.keyed(against.to)?;
        let area = self.settled_at(to).beside(against.place, self.scale);
        let managed = self.windows[to].managed && self.manager().places;
        Some((Attached::new(against, area), area, managed))
    }

    /// The kind of window an attached one is to the window manager: one that stays while its program is at work, is not
    /// placed by any rule of the desktop's and opens without a show; or a dialogue, where such ones are put away.
    pub(super) fn attached_kind(&mut self) -> u32 {
        if self.manager().switches {
            self.atoms._NET_WM_WINDOW_TYPE_DIALOG
        } else {
            self.atoms._NET_WM_WINDOW_TYPE_UTILITY
        }
    }

    /// The place of the window that has the keyboard for the one at `at`: the one that stands alone, at the end of
    /// however many the two are attached by.
    pub(super) fn seat(&self, mut at: usize) -> usize {
        let to = |at: usize| self.keyed(self.windows[at].attached?.against.to);
        // What a window stands against was opened before it.
        while let Some(before) = to(at).filter(|before| *before < at) {
            at = before;
        }
        at
    }

    /// Where the window at `at` is, for what stands against it: where it was asked to be if it is attached itself, for
    /// it goes there together with that.
    fn settled_at(&self, at: usize) -> Area {
        let own = &self.windows[at];
        (own.attached).map_or_else(|| own.area(), |attached| attached.asked)
    }

    /// Has every attached window where it is to stand, as large as its place, and on the screen for as long as the
    /// window it stands against is. Called once for all that was said together, so that what stands against a window
    /// moves with it in one round, however often it was said to have moved.
    pub(super) fn settle_attached<T: Render>(&mut self, host: &mut Host<T>) -> Result<(), String> {
        let stirred = std::mem::take(&mut self.stirred);
        let mut asked = false;
        // Not every window manager says where a window is while a person still moves it, as Openbox does not. The server
        // says at once that the frame around it moved.
        for at in 0..self.windows.len() {
            if stirred && self.windows[at].frame.is_some() {
                self.windows[at].origin = self.corner(at);
                if self.windows[at].placed() {
                    self.say(host, at, port::Event::Moved)?;
                }
            }
        }
        // What a window stands against has its turn before it.
        for at in 0..self.windows.len() {
            let is = self.windows[at].area();
            let own = &mut self.windows[at];
            let (managed, shown) = (own.managed, own.shown);
            let Some(attached) = &mut own.attached else {
                continue;
            };
            let astray = attached.is_astray(is);
            let (against, before) = (attached.against, attached.asked);
            let Some(to) = self.keyed(against.to) else {
                continue;
            };
            // The frame around the window that stands alone has to be known to be heard of.
            let seat = self.seat(at);
            self.top(seat);
            let wanted = self.settled_at(to).beside(against.place, self.scale);
            if wanted != before || astray || stirred && !managed {
                self.put(at, wanted);
                asked = true;
            }
            let shows = self.windows[to].shown;
            if shows != shown {
                self.windows[at].shown = shows;
                self.windows[at].window.set_visible(shows);
                self.say(host, at, port::Event::Moved)?;
                asked = true;
            }
        }
        if asked {
            let _ = self.conn.flush();
        }
        Ok(())
    }

    /// Asks for the content of the window at `at`, which stands alone, to begin there.
    pub(super) fn move_to(&mut self, at: usize, corner: (i32, i32)) {
        let told = self.windows[at].managed && self.manager().places;
        let window = &self.windows[at].window;
        if told {
            return window.ask_place(corner, None);
        }
        // Nobody else brings it forward either.
        let there = ConfigureWindowAux::new()
            .x(corner.0)
            .y(corner.1)
            .stack_mode(StackMode::ABOVE);
        let _ = self.conn.configure_window(window.id(), &there);
    }

    /// Asks for the attached window at `at` to be there.
    pub(super) fn put(&mut self, at: usize, area: Area) {
        let own = &self.windows[at];
        let told = own.managed && own.shown && self.manager().places;
        let beneath = (!self.windows[at].managed).then(|| self.beneath(at));
        let own = &mut self.windows[at];
        let is = own.area();
        let Some(attached) = &mut own.attached else {
            return;
        };
        let sized = attached.asked.size != area.size;
        (attached.asked, attached.was) = (area, is);
        let ((x, y), (width, height)) = (area.corner, area.size);
        if sized {
            // A window of one size is told so by its limits, which would refuse the new one.
            let corner = Position::Outer(area.corner);
            own.window.hint(area.size, self.scale, Some(corner));
        }
        if told {
            own.window.ask_place(area.corner, Some(area.size));
            return;
        }
        let mut there = ConfigureWindowAux::new()
            .x(x)
            .y(y)
            .width(width)
            .height(height);
        if let Some(beneath) = beneath {
            there = there.sibling(beneath).stack_mode(StackMode::ABOVE);
        }
        let _ = self.conn.configure_window(own.window.id(), &there);
    }

    /// What a window that is the server's alone is to lie over directly: the one before it that belongs to the same
    /// window, or that one itself. So they lie in one row over it, and asking for that again changes nothing.
    fn beneath(&mut self, at: usize) -> u32 {
        let seat = self.seat(at);
        let same = |other: &usize| !self.windows[*other].managed && self.seat(*other) == seat;
        match (seat + 1..at).rev().find(same) {
            Some(before) => self.windows[before].window.id(),
            None => self.top(seat),
        }
    }

    /// The window that lies on the screen for the one at `at`: itself, or the outermost a window manager put around it.
    /// Of that one the server says from now on when it is moved or raised.
    pub(super) fn top(&mut self, at: usize) -> u32 {
        let own = &self.windows[at];
        let mut top = own.window.id();
        if !own.framed {
            return top;
        }
        if let Some(frame) = own.frame {
            return frame;
        }
        let around = |window| Some(self.conn.query_tree(window).ok()?.reply().ok()?.parent);
        while let Some(parent) = around(top).filter(|one| ![NONE, self.root.root].contains(one)) {
            top = parent;
        }
        // It was taken out of there again, which is still to be heard. What is asked for of the window itself stays.
        if top == own.window.id() {
            return top;
        }
        let heard = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
        let _ = self.conn.change_window_attributes(top, &heard);
        self.windows[at].frame = Some(top);
        top
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: i32, y: i32, width: u32, height: u32) -> Area {
        Area {
            corner: (x, y),
            size: (width, height),
        }
    }

    #[test]
    fn what_touches_a_side_does_so_to_the_pixel_at_any_scale() {
        for scale in [1., 1.25, 1.5, 1.75, 2., 3.] {
            for side in 300..320 {
                // As the host counts it: in whole units.
                let whole = (f64::from(side) / scale).round() as i32;
                let (right, _) = along(whole, 160, side, scale);
                assert_eq!(right, side as i32, "beyond the far end, at {scale}");
                let (left, own) = along(-160, 160, side, scale);
                assert_eq!(left + own as i32, 0, "before the near end, at {scale}");
                let (flush, own) = along(whole - 100, 100, side, scale);
                assert_eq!(flush + own as i32, side as i32, "far ends, at {scale}");
                assert_eq!(along(0, whole as u32, side, scale), (0, side), "all of it");
            }
        }
    }

    #[test]
    fn a_window_that_slides_along_a_side_keeps_its_length() {
        let lengths = (-159..300).map(|at| along(at, 160, 451, 1.25).1);
        assert!(lengths.into_iter().all(|length| length == 200));
        assert_eq!(along(41, 160, 451, 1.25), (51, 200));
    }

    #[test]
    fn a_place_is_measured_from_where_the_content_of_the_other_window_is() {
        let place = Place {
            key: 0,
            x: 360,
            y: -140,
            width: 160,
            height: 140,
            reached: true,
        };
        let parent = area(-20, 300, 720, 480);
        assert_eq!(parent.beside(place, 2.), area(700, 20, 320, 280));
    }

    #[test]
    fn a_window_put_elsewhere_is_asked_back_once() {
        let place = Place {
            key: 0,
            x: 0,
            y: 0,
            width: 10,
            height: 10,
            reached: true,
        };
        let (home, edge) = (area(-40, 0, 10, 10), area(0, 0, 10, 10));
        let mut attached = Attached::new(Against { to: 0, place }, home);
        assert!(!attached.is_astray(home));
        assert!(attached.is_astray(edge), "somebody moved it");
        // Asked for again, as `put` notes it: the window manager will not have it there.
        attached.was = edge;
        assert!(!attached.is_astray(edge), "it is not asked for ever");
        assert!(attached.is_astray(area(5, 5, 10, 10)), "moved again");
        assert!(!attached.is_astray(home), "back where it is to be");
        assert!(attached.is_astray(edge), "and moved away from there again");
    }
}
