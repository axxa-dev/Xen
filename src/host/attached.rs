//! Windows that are attached to another (D-0056).
//!
//! Each is a window of the system with a surface of the run's renderer. The application says against which window it
//! stands and where; the host sees to it that a parent is there before what is attached to it, and goes after it. What
//! a system has to do is in the port: open a window against another, and move the two together.
use super::{Host, Own, Surface, inside::Grip, outlets::Nowhere, port, satellites};
use crate::{OutletView, Rect, Render, window::Stand};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// How often a window that the system took from the desktop is opened again in the same place. A system that will not
/// have it there is not asked for ever.
const REOPENINGS: u32 = 3;
/// How soon one time comes after the other then. What comes later has another reason: Sway closes what is attached to a
/// tile whenever the person goes to another window.
const SOON: Duration = Duration::from_secs(1);

/// How often the system took a window from where it stands, each time soon after the one before.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Refusals {
    times: u32,
    last: Option<Instant>,
}

impl Refusals {
    /// It did so once more. Returns whether it is no use to ask for that place again.
    pub(super) fn add(&mut self, now: Instant) -> bool {
        let soon = |last: Instant| now.duration_since(last) < SOON;
        let before = if self.last.is_some_and(soon) {
            self.times
        } else {
            0
        };
        (self.times, self.last) = (before + 1, Some(now));
        self.are_final()
    }

    pub(super) fn are_final(&self) -> bool {
        self.times > REOPENINGS
    }
}

/// What the system has against an attached window.
#[derive(Default)]
pub(super) struct Dismissal {
    /// It took the window, or shows it in another way, and the host has not closed it yet.
    now: bool,
    /// How often it did where the window stood last.
    there: Option<(port::Against, Refusals)>,
}

impl Dismissal {
    /// Whether it is no use to ask for that place again.
    fn is_final(&self, against: port::Against) -> bool {
        (self.there).is_some_and(|(there, refusals)| there == against && refusals.are_final())
    }
}

impl<T: Render> Host<T> {
    /// The window of the system that shows the one called `key`, and where `area` of that one's scene is in it, in its
    /// system logical units.
    fn on_desktop(&self, mut key: u32, mut area: Rect) -> Option<(u32, Rect)> {
        for _ in 0..=self.others.len() {
            let one = self.all().find(|one| one.key == key)?;
            let zoom = one.scene.ui_scale;
            area = Rect::new(area.x * zoom, area.y * zoom, area.w * zoom, area.h * zoom);
            if one.is_on_desktop() {
                return Some((key, area));
            }
            let at = one.at()?;
            (key, area) = (at.window(), at.outward(area));
        }
        None
    }

    /// Where a window stands on the desktop against another, if it can stand there now: that one has to be there, and
    /// the two have to touch.
    fn stands_against(&self, one: &Own<T::Action>) -> Option<port::Against> {
        let Stand::Against(_, bounds) = one.stand else {
            return None;
        };
        let (to, area) = self.on_desktop(self.parent(one)?, bounds)?;
        let parent = self.all().find(|other| other.key == to)?;
        let there =
            parent.seen && !parent.closing && (parent.is_alone() || parent.against.is_some());
        if !there || to == one.key {
            return None;
        }
        let place = satellites::place(one.key, area, 1.);
        let (width, height) = parent.size();
        let content = (width.round() as u32, height.round() as u32);
        let against = port::Against { to, place };
        (place.touches(content) && !one.dismissal.is_final(against)).then_some(against)
    }

    /// How far the screen goes around the window at hand, which `win` is to the system. That one says it of a window that
    /// stands alone; one that is attached stands so many units from the corner of its parent.
    pub(super) fn reach(&self, win: &super::Win) -> Option<Rect> {
        let Some(port::Against { to, place }) = self.own.against else {
            return win.reach();
        };
        let Rect { x, y, w, h } = self.find(to)?.window?.reach?;
        Some(Rect::new(x - place.x as f32, y - place.y as f32, w, h))
    }

    /// The screen goes otherwise around the window at hand than before, and so around what is attached to it.
    pub(super) fn sync_attached(&mut self) {
        let here = self.own.key;
        for at in 0..self.others.len() {
            let one = &self.others[at];
            if one.against.is_some_and(|against| against.to == here) {
                self.within(one.key, Self::sync_window);
            }
        }
    }

    /// Which sides of the window at hand stand at its parent: the left and the upper, then the right and the lower. One
    /// that does cannot be moved by itself.
    pub(super) fn held_sides(&self) -> ((bool, bool), (bool, bool)) {
        let held = self.own.against.and_then(|port::Against { to, place }| {
            let (width, height) = self.find(to)?.size();
            let (width, height) = (width.round() as i32, height.round() as i32);
            let end = |at: i32, length: u32| at.saturating_add_unsigned(length);
            Some((
                (place.x == width, place.y == height),
                (
                    end(place.x, place.width) == 0,
                    end(place.y, place.height) == 0,
                ),
            ))
        });
        held.unwrap_or_default()
    }

    /// The system took the window at hand from the desktop, or cannot move it to where it stands from now on.
    pub(super) fn dismissed(&mut self) {
        let Some(against) = self.own.against else {
            return;
        };
        let there = self.own.dismissal.there.filter(|(at, _)| *at == against);
        let mut refusals = there.map(|(_, refusals)| refusals).unwrap_or_default();
        if refusals.add(self.now()) {
            log::warn!("the system does not have a window where it is to stand: {against:?}");
        }
        self.own.dismissal = Dismissal {
            now: true,
            there: Some((against, refusals)),
        };
    }

    /// The system shows the window at hand in another way from now on, and has to be asked for it again.
    pub(super) fn reopened(&mut self) {
        self.own.dismissal.now = self.own.against.is_some();
    }

    /// Opens, moves and closes the attached windows until each stands where the application says. One that cannot stand
    /// there now is not seen, and keeps everything but its window of the system.
    pub(super) fn settle_attached(
        &mut self,
        system: &mut Option<&mut dyn port::System>,
    ) -> Result<(), String> {
        let back = self.own.key;
        loop {
            let taken = self.all().find(|one| one.dismissal.now);
            let Some(key) = taken.map(|one| one.key) else {
                break;
            };
            self.bring(key);
            let grip = self.take_grip();
            self.leave_desktop(system);
            self.hold_on(grip);
        }
        // One can stand once its parent does, and may have to leave where it stood before that.
        for _ in 0..2 * self.all().count() {
            let changed = self.all().find_map(|one| {
                let wanted = self.stands_against(one);
                (one.against != wanted).then_some((one.key, wanted))
            });
            let Some((key, wanted)) = changed else {
                break;
            };
            self.bring(key);
            match (self.own.against, wanted) {
                (Some(there), Some(wanted)) if there.to == wanted.to => {
                    self.own.against = Some(wanted);
                    match system.as_mut() {
                        Some(system) => {
                            system.stand(key, wanted);
                            self.sync_window();
                        }
                        None => self.stand_nowhere(),
                    }
                }
                (there, wanted) => {
                    if there.is_some() {
                        let grip = self.moved_away();
                        self.leave_desktop(system);
                        self.hold_on(grip);
                    }
                    // What was attached to it went with it, and that may be what it is to stand against.
                    if wanted.is_some() && self.stands_against(&self.own) == wanted {
                        self.own.against = wanted;
                        self.give_window(system)?;
                        if self.own.keyboard.follows.is_some() {
                            self.take_keyboard();
                            self.focus_seat(key);
                        }
                    }
                }
            }
        }
        self.bring(back);
        Ok(())
    }

    /// Where there is no desktop an attached window has the size of its place all the same, and types through its
    /// parent.
    pub(super) fn stand_nowhere(&mut self) {
        let Some(port::Against { to, place }) = self.own.against else {
            return;
        };
        let parent = self.all().find(|one| one.key == to);
        let view = OutletView::new(
            (place.width as f32, place.height as f32),
            parent.map_or(1., |parent| parent.dpi),
        );
        self.own.repaint.source = super::Provenance::Local;
        self.own.active = Some((Arc::new(Nowhere::seen_as(view)), Surface::Scene));
        self.request_redraw();
        self.sync_window();
    }

    /// The application named the window at hand somewhere else. A person who holds it by its frame through the window
    /// around it may hold it on there. For anyone else that is where the pull went, and nobody need hear that it is over
    /// here.
    pub(super) fn moved_away(&mut self) -> Option<Grip> {
        let grip = self.take_grip();
        self.own.pull = None;
        grip
    }

    /// The window at hand lets go of its window of the system, and what is attached to it before that. Everything else
    /// it keeps.
    pub(super) fn leave_desktop(&mut self, system: &mut Option<&mut dyn port::System>) {
        let key = self.own.key;
        // Until somebody shows it again it is as large as it was.
        self.own.options.size = self.own.size();
        let desktop = self.own.is_on_desktop() && self.own.active.is_some();
        self.drop_attached(key, system);
        self.leave_room();
        self.detach();
        if let Some(system) = system.as_mut().filter(|_| desktop) {
            system.close(key);
        }
        self.own.dismissal.now = false;
        self.own.against = None;
        self.own.window = None;
    }

    /// Takes every window that is attached to the one called `key` from the desktop: that one goes. They come back once
    /// it does.
    pub(super) fn drop_attached(&mut self, key: u32, system: &mut Option<&mut dyn port::System>) {
        let back = self.own.key;
        loop {
            let to = |one: &&Own<T::Action>| one.against.is_some_and(|against| against.to == key);
            let one = self.all().find(to).map(|one| one.key);
            let Some(one) = one else { break };
            self.bring(one);
            self.leave_desktop(system);
        }
        self.bring(back);
    }
}

impl<A: Copy + Eq> Own<A> {
    /// The size of its content in system logical units: as the system told it, as it was composed last, or as it is to
    /// open.
    pub(super) fn size(&self) -> (f32, f32) {
        let composed = |(w, h, scale)| (w as f32 / scale, h as f32 / scale);
        let told = self.window.map(|state| state.size);
        told.or_else(|| self.repaint.composed.map(composed))
            .unwrap_or(self.options.size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_given_up_only_if_the_system_refuses_it_again_and_again() {
        let mut now = Instant::now();
        let mut comes = |refusals: &mut Refusals, after| {
            now += after;
            refusals.add(now)
        };
        // A person who goes to another window and comes back, for as long as they like.
        let mut refusals = Refusals::default();
        for _ in 0..10 {
            assert!(!comes(&mut refusals, SOON));
        }
        // As soon as it is opened.
        let refused = [(); 4].map(|()| comes(&mut refusals, Duration::from_millis(5)));
        assert_eq!(refused, [false, false, true, true]);
        assert!(refusals.are_final());
    }
}
