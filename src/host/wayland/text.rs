//! The compositor's text input: an input method composes, and the focused field is told what to show and what
//! to keep.

use super::{Report, Reports, State};
use crate::{
    Rect,
    editor::Composition,
    host::port::{self, Event},
};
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
    /// The window the seat's keyboard is on: only there may the text input be used.
    entered: Option<u32>,
    pending: Pending,
    /// The field shows no composition: there is none to clear.
    clear: bool,
}

impl Text {
    pub(super) fn new(input: ZwpTextInputV3) -> Self {
        Self {
            input,
            entered: None,
            pending: Pending::default(),
            clear: true,
        }
    }

    pub(super) fn destroy(self) {
        self.input.destroy();
    }

    /// Turns the input method on for a field.
    fn enable(&self, field: port::Field) {
        self.input.enable();
        // The keyboard on a screen is an input method too, so a password is told as one and not typed without any.
        let (hint, purpose) = if field.secret {
            (
                ContentHint::HiddenText | ContentHint::SensitiveData,
                ContentPurpose::Password,
            )
        } else {
            (ContentHint::None, ContentPurpose::Normal)
        };
        self.input.set_content_type(hint, purpose);
        self.place(field.caret);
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

/// What the host is told of an input method, for the window it types in.
fn say(reports: &mut Reports, window: u32, change: Option<Composition>) {
    reports.push_back((window, Report::Event(Event::Composition(change))));
}

impl State {
    /// Carries out what the host asked of the text input in the window `key`. Turning it on or off is itself reported,
    /// which is how the focused field learns that an input method may now speak, or no longer will. A window that does
    /// not have the keyboard gets its text input once it does.
    pub(super) fn text_input(&mut self, key: u32, request: port::Ime) {
        let Some(own) = self.windows.iter_mut().find(|own| own.window.key == key) else {
            return;
        };
        let texts = || {
            let texts = self.seats.iter().filter_map(|seat| seat.text.as_ref());
            texts.filter(|text| text.entered == Some(key))
        };
        match request {
            port::Ime::Enable(field) => {
                let was = own.ime.replace(field);
                texts().for_each(|text| text.enable(field));
                if was.is_none() {
                    say(&mut self.reports, key, None);
                }
            }
            port::Ime::Update(area) => {
                if let Some(field) = &mut own.ime {
                    field.caret = area;
                    texts().for_each(|text| text.place(area));
                }
            }
            port::Ime::Disable => {
                if own.ime.take().is_some() {
                    texts().for_each(|text| text.disable());
                }
                say(&mut self.reports, key, Some(Composition::Disabled));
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
        let Some(text) = state
            .seats
            .iter_mut()
            .find(|seat| seat.name == *name)
            .and_then(|seat| seat.text.as_mut())
        else {
            return;
        };
        match event {
            zwp_text_input_v3::Event::Enter { surface } => {
                let on = state.windows.iter().find(|own| *own.window.wl() == surface);
                text.entered = on.map(|own| own.window.key);
                if let Some(own) = on
                    && let Some(field) = own.ime
                {
                    text.enable(field);
                    // An input method need not answer: its arrival is said for it.
                    say(&mut state.reports, own.window.key, None);
                }
            }
            zwp_text_input_v3::Event::Leave { .. } => {
                text.pending = Pending::default();
                text.clear = true;
                text.disable();
                if let Some(window) = text.entered.take() {
                    say(&mut state.reports, window, Some(Composition::Disabled));
                }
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
                let said = std::mem::take(&mut text.pending);
                // An input method that speaks to a window whose field is not listening is not heard.
                let listens = |key: &u32| {
                    let mut all = state.windows.iter();
                    all.any(|own| own.window.key == *key && own.ime.is_some())
                };
                let Some(window) = text.entered.filter(listens) else {
                    return;
                };
                let reports = &mut state.reports;
                if let Some((before, after)) = said.delete {
                    let delete = Composition::DeleteSurrounding {
                        before_bytes: before as usize,
                        after_bytes: after as usize,
                    };
                    say(reports, window, Some(delete));
                }
                if let Some(commit) = said.commit {
                    text.clear = true;
                    say(reports, window, Some(Composition::Commit(commit)));
                } else if said.preedit.is_none() && !text.clear {
                    text.clear = true;
                    say(reports, window, Some(Composition::Preedit(String::new())));
                }
                if let Some(preedit) = said.preedit {
                    text.clear = false;
                    say(reports, window, Some(Composition::Preedit(preedit)));
                }
            }
            _ => {}
        }
    }
}
