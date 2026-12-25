//! A lent view, as the host shows it: a window of the application whose frames cross (D-0052).
use crate::{
    lender::{Call, Hall},
    picture::{Frame, Lent, Next},
    wire::{Error, Reason, ToBorrower, clean},
};
use std::{cell::Cell, sync::Arc, time::Instant};
use xen::{Act, Outlet, OutletFrame, OutletView, OutletWaker, Painting};

/// Frames whose picture somebody may still look at.
const SHOWN: usize = 8;

thread_local! {
    /// Whether the host of this thread does what somebody did in a lent window just now.
    static DOES: Cell<bool> = const { Cell::new(false) };
}

/// Whether what the application is told now was done in a window it lends. A view it borrowed takes none of that: the
/// person let this application use it, and not whoever that one lends to.
pub(crate) fn is_from_elsewhere() -> bool {
    DOES.get()
}

pub(crate) struct LoanOutlet {
    hall: Arc<Hall>,
    call: Arc<Call>,
    waker: OutletWaker,
    /// `None` if the two agreed on something this side does not have: nothing is shown then.
    lent: Option<Lent>,
    painting: Painting,
    /// The pictures that crossed last, each with the newest frame that looks like it. What a person does names a
    /// picture, and the host knows frames.
    shown: [(u32, u64); SHOWN],
    /// The title that was not said yet, because nothing of the view may cross.
    title: Option<String>,
    /// When the host began with the picture that is made now.
    began: Option<Instant>,
}

impl LoanOutlet {
    pub fn new(hall: Arc<Hall>, call: Arc<Call>, waker: OutletWaker) -> Self {
        let mut state = call.state();
        state.show_in(waker.clone());
        let both = state.both.clone();
        drop(state);
        let lent = hall
            .faces
            .get()
            .and_then(|faces| Lent::new(call.limits().clone(), faces, &both).ok());
        Self {
            hall,
            call,
            waker,
            lent,
            painting: Painting::default(),
            shown: [(0, 0); SHOWN],
            title: None,
            began: None,
        }
    }

    fn say_title(&mut self) {
        if self.title.is_some()
            && let Some(_crosses) = self.call.open()
        {
            let title = self.title.take().unwrap_or_default();
            self.call.say(&ToBorrower::Title(&title));
        }
    }

    /// Writes what the frame shows, if anything of the view may cross.
    fn cross<A: Copy>(&mut self, frame: &OutletFrame<'_, A>) -> Result<(), Error> {
        let Some(lent) = &mut self.lent else {
            return Ok(());
        };
        // It may have been covered while this was composed, and because of what this shows.
        let Some(_crosses) = self.call.open() else {
            return Ok(());
        };
        let mut state = self.call.state();
        let Some(have) = state.want else {
            return Ok(());
        };
        let answered = state.answered;
        // Nobody speaks of the last picture once the next is on its way.
        let last = state.last.take();
        drop(state);
        self.painting.take(frame.scene);
        let told = Frame {
            have,
            answered,
            caret: frame.caret,
            cursor: frame.cursor,
            fallbacks: &frame.scene.fallback_fonts,
            provider: frame.scene.font_provider.as_ref(),
        };
        let line = &self.call.line;
        let next = lent.next(&mut self.painting, &told, &mut |parts| {
            let _ = line.say_all(parts);
        })?;
        let mut state = self.call.state();
        match next {
            Next::Picture(message) => {
                let _ = line.say(message);
                state.want = None;
                state.last = Some((lent.number(), lent.sum()));
            }
            Next::Same(message) => {
                // Nothing is new, and it waits for a picture still. It is told so if it waits to hear that what was done
                // there arrived.
                if state.unanswered(answered) {
                    let _ = line.say(message);
                }
                state.last = last;
            }
        }
        state.told(answered);
        drop(state);
        let number = lent.number();
        let slot = &mut self.shown[number as usize % SHOWN];
        *slot = (number, frame.number);
        Ok(())
    }
}

impl Drop for LoanOutlet {
    fn drop(&mut self) {
        DOES.set(false);
        // Another window for the same loan would know nothing of what crossed. Of one that is over already nothing more
        // is said.
        self.call.end(Reason::Gone);
    }
}

impl<A: Copy> Outlet<A> for LoanOutlet {
    fn view(&mut self) -> Option<OutletView> {
        DOES.set(false);
        self.say_title();
        let mut state = self.call.state();
        let missed = state.was_covered();
        let view = state.view()?;
        if !missed {
            state.heard_view();
        }
        drop(state);
        if missed {
            // It was covered and is not any more, and the host did not look in between. What it composed then did not
            // cross: it has to know that nobody saw it.
            self.waker.wake();
            return None;
        }
        self.lent.as_mut()?.look(view);
        Some(view)
    }

    fn ready(&mut self) -> bool {
        DOES.set(false);
        // Whatever is asked for, the application has half of the time of this thread for itself.
        let rests = self.hall.rests(&self.call.key);
        let mut state = self.call.state();
        // Whoever asks for the next before it read the last has it after that: no more than one is kept for it.
        let wants = state.is_open() && state.want.is_some() && !state.behind;
        let could = wants && !self.call.line.waits();
        if could && rests.is_some() && state.rests != rests {
            state.rests = rests;
            // The thread that listens wakes the host then.
            self.call.line.poke();
        }
        let takes = could && rests.is_none();
        state.owed |= !takes;
        self.began = takes.then(Instant::now);
        takes
    }

    fn next(&mut self) -> Option<Act> {
        let act = self.call.state().next();
        DOES.set(act.is_some());
        let mut act = act?;
        let picture = act.frame;
        let shown = self.shown.iter();
        let known = shown.filter(|(number, _)| u64::from(*number) == picture && picture > 0);
        act.frame = known.map(|(_, frame)| *frame).max().unwrap_or(0);
        Some(act)
    }

    fn show(&mut self, frame: OutletFrame<'_, A>) {
        if let Err(error) = self.cross(&frame) {
            self.call.end(Reason::from(error));
        }
        if let Some(began) = self.began.take() {
            self.hall.made(&self.call.key, began);
        }
    }

    fn titled(&mut self, title: &str) {
        let title = clean(title, self.call.limits().name);
        if !title.is_empty() {
            self.title = Some(title.into_owned());
            self.say_title();
        }
    }

    fn copied(&mut self, text: &str) -> bool {
        // One that is too long is not cut: half of what was copied is something else.
        let crosses = self.call.open();
        crosses.is_some() && self.call.say(&ToBorrower::Copied(text))
    }

    fn pasted(&mut self) -> Option<String> {
        self.call.state().pasted()
    }
}
