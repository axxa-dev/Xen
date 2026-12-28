//! Coming to the front because of what a person did in another program, and letting another one come there (D-0061).
//!
//! A desktop knows of what somebody did only in the program they did it in. So leave to come to the front is asked for
//! there: of the desktop if it was done in one of its windows, and of whoever is at an outlet if it was done there.
use super::{Host, outlets::Through, port::System, requests::Who};
use crate::{
    Handover, Render, WindowKind,
    handover::{Desk, Wish},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// How long leave that no window used yet is kept.
const KEPT: Duration = Duration::from_secs(10);

/// By what the windows of the run come to the front.
#[derive(Default)]
pub(super) struct Front {
    /// Where the application asks and says what it was given, from any thread.
    pub desk: Option<Arc<Desk>>,
    /// What another program gave, and until when it is good.
    leave: Option<(Handover, Instant)>,
    /// Who did something last in any window of the run.
    last: Option<Who>,
}

impl<T: Render> Host<T> {
    /// Somebody pressed or typed in the window at hand.
    pub(super) fn used_by(&mut self, who: Who) {
        self.own.by = Some(who);
        self.front.last = Some(who);
    }

    /// Another program gave this, or whoever started this one.
    pub(super) fn has_leave(&mut self, leave: Option<Handover>) {
        self.front.leave = leave.map(|leave| (leave, self.now() + KEPT));
    }

    /// Takes in what another program gave since the last time. Whoever wants to use it looks first: the application may
    /// hear why its window is to open in the very turn after it was given, before the host had one of its own.
    fn hear_leave(&mut self) {
        let given = self.front.desk.as_ref().and_then(|desk| desk.given());
        if given.is_some() {
            self.has_leave(given);
        }
    }

    /// What another program gave and no window used yet.
    pub(super) fn take_leave(&mut self) -> Option<Handover> {
        self.hear_leave();
        let (leave, until) = self.front.leave.take()?;
        (self.now() < until).then_some(leave)
    }

    /// The outlet where somebody did something last, if they were the last to do anything.
    fn used_last(&self) -> Option<&Through<T::Action>> {
        let Some(Who::There(key)) = self.front.last else {
            return None;
        };
        self.find(key)?.outlet.as_ref()
    }

    /// The window at hand can be seen on the desktop from now on. A new one is put where the desktop wants it, unless
    /// what it follows from was done in another program.
    pub(super) fn appeared(&mut self) {
        if !self.own.seen {
            return;
        }
        if std::mem::take(&mut self.own.comes) {
            return self.come_forward();
        }
        let comes = self.own.is_alone() && self.own.options.kind != WindowKind::Popup;
        // Without a desktop there is no front, and a test looks at what was given.
        if !comes || self.manual.is_some() {
            return;
        }
        self.hear_leave();
        if self.front.leave.is_some() || self.used_last().is_some() {
            self.come_forward();
        }
    }

    /// The window at hand is to come to the front of the desktop. One that nobody sees yet comes there as it appears: no
    /// system takes what is not on the screen to the front, and leave that was used for it would be gone.
    pub(super) fn come_forward(&mut self) {
        if !self.own.seen {
            self.own.comes = true;
            return;
        }
        let leave = self.take_leave();
        if leave.is_none()
            && let Some((outlet, desk)) = self.used_last().zip(self.front.desk.as_ref())
        {
            let (desk, key) = (Arc::downgrade(desk), self.own.key);
            let this = std::process::id();
            outlet.hand_over(Wish::new(Some(this), move |leave| {
                if let Some(desk) = desk.upgrade() {
                    desk.answer(key, leave);
                }
            }));
            return;
        }
        if let Some((win, _)) = &self.own.active {
            win.focus(leave);
        }
    }

    /// Takes in what was said of all this since the last time, from wherever.
    pub(super) fn settle_front(&mut self, mut system: Option<&mut dyn System>) {
        self.hear_leave();
        let Some((wishes, answers)) = self.front.desk.as_ref().map(|desk| desk.take()) else {
            return;
        };
        for (key, leave) in answers {
            let one = self.find(key).filter(|one| one.is_on_desktop());
            if let Some((win, _)) = one.and_then(|one| one.active.as_ref()) {
                win.focus(leave);
            }
        }
        for wish in wishes {
            if let Some(outlet) = self.used_last() {
                outlet.hand_over(wish);
            } else if let Some(system) = &mut system {
                system.hand_over(wish);
            } else if self.front.last.is_some() {
                // In a test the person is the test, and there is no desktop to say no.
                wish.settle(Some(Handover::granted()));
            }
        }
    }
}
