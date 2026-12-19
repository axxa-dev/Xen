//! The compositor's text input: an input method composes, and the focused field is told what to show and what
//! to keep.

use super::{Report, State};
use crate::{
    Rect,
    editor::Composition,
    host::port::{self, Event},
};
use std::collections::VecDeque;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    self, ContentHint, ContentPurpose, ZwpTextInputV3,
};

/// What an input method said since it last said it was done. It takes effect together.
#[derive(Default)]
struct Pending {
    preedit: Option<String>,
    commit: Option<String>,
    delete: Option<(u32, u32)>,
}

/// One seat's text input.
pub(super) struct Text {
    input: ZwpTextInputV3,
    /// The seat's keyboard is on the window: only then may the text input be used.
    entered: bool,
    pending: Pending,
    /// The field shows no composition: there is none to clear.
    clear: bool,
}

impl Text {
    pub(super) fn new(input: ZwpTextInputV3) -> Self {
        Self {
            input,
            entered: false,
            pending: Pending::default(),
            clear: true,
        }
    }

    pub(super) fn destroy(self) {
        self.input.destroy();
    }

    /// Turns the input method on for a caret at `area`, in the surface's logical units.
    fn enable(&self, area: Rect) {
        self.input.enable();
        self.input
            .set_content_type(ContentHint::None, ContentPurpose::Normal);
        self.place(area);
    }

    /// Says where the caret is, so the input method's own window stands beside it.
    fn place(&self, area: Rect) {
        self.input.set_cursor_rectangle(
            area.x.round() as i32,
            area.y.round() as i32,
            area.w.round() as i32,
            area.h.round() as i32,
        );
        self.input.commit();
    }

    fn disable(&self) {
        self.input.disable();
        self.input.commit();
    }
}

/// What the host is told of an input method.
fn say(reports: &mut VecDeque<Report>, change: Option<Composition>) {
    reports.push_back(Report::Event(Event::Composition(change)));
}

impl State {
    /// Carries out what the host asked of the text input. Turning it on or off is itself reported, which is how
    /// the focused field learns that an input method may now speak, or no longer will.
    pub(super) fn text_input(&mut self, request: port::Ime) {
        let texts = || self.seats.iter().filter_map(|seat| seat.text.as_ref());
        match request {
            port::Ime::Enable(area) => {
                let was = self.ime.replace(area);
                texts()
                    .filter(|text| text.entered)
                    .for_each(|text| text.enable(area));
                if was.is_none() {
                    say(&mut self.reports, None);
                }
            }
            port::Ime::Update(area) => {
                if self.ime.is_some() {
                    self.ime = Some(area);
                    texts()
                        .filter(|text| text.entered)
                        .for_each(|text| text.place(area));
                }
            }
            port::Ime::Disable => {
                if self.ime.take().is_some() {
                    texts()
                        .filter(|text| text.entered)
                        .for_each(|text| text.disable());
                }
                say(&mut self.reports, Some(Composition::Disabled));
            }
        }
    }
}

impl Dispatch<ZwpTextInputV3, u32> for State {
    fn event(
        state: &mut Self,
        _: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let area = state.ime;
        let Some(text) = state
            .seats
            .iter_mut()
            .find(|seat| seat.name == *name)
            .and_then(|seat| seat.text.as_mut())
        else {
            return;
        };
        match event {
            zwp_text_input_v3::Event::Enter { .. } => {
                text.entered = true;
                if let Some(area) = area {
                    text.enable(area);
                    // An input method need not answer: its arrival is said for it.
                    say(&mut state.reports, None);
                }
            }
            zwp_text_input_v3::Event::Leave { .. } => {
                text.entered = false;
                text.pending = Pending::default();
                text.clear = true;
                text.disable();
                say(&mut state.reports, Some(Composition::Disabled));
            }
            zwp_text_input_v3::Event::PreeditString { text: preedit, .. } => {
                text.pending.preedit = Some(preedit.unwrap_or_default());
            }
            zwp_text_input_v3::Event::CommitString { text: commit } => {
                text.pending.commit = Some(commit.unwrap_or_default());
            }
            zwp_text_input_v3::Event::DeleteSurroundingText {
                before_length,
                after_length,
            } => text.pending.delete = Some((before_length, after_length)),
            // The order the protocol gives: the composition shown is replaced, the text around the caret
            // deleted, the settled text inserted, and then the new composition shown.
            zwp_text_input_v3::Event::Done { .. } => {
                // An input method that speaks to a window whose field is not listening is not heard.
                if area.is_none() {
                    text.pending = Pending::default();
                    return;
                }
                let said = std::mem::take(&mut text.pending);
                let reports = &mut state.reports;
                if let Some((before, after)) = said.delete {
                    let delete = Composition::DeleteSurrounding {
                        before_bytes: before as usize,
                        after_bytes: after as usize,
                    };
                    say(reports, Some(delete));
                }
                if let Some(commit) = said.commit {
                    text.clear = true;
                    say(reports, Some(Composition::Commit(commit)));
                } else if said.preedit.is_none() && !text.clear {
                    text.clear = true;
                    say(reports, Some(Composition::Preedit(String::new())));
                }
                if let Some(preedit) = said.preedit {
                    text.clear = false;
                    say(reports, Some(Composition::Preedit(preedit)));
                }
            }
            _ => {}
        }
    }
}
