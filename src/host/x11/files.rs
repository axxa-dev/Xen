//! Files a person drags over the window from another program, as the XDND convention has it.
//!
//! The source says it entered, where it holds the files, and that it let go. Until the drop the application is
//! asked about the place alone; the list of names is then asked of the source as a selection, and a drop the
//! application did not accept is never read.

use super::State;
use crate::{
    Render,
    host::{
        Host,
        unix::{SILENT, listed, whole},
    },
    input::Point,
};
use std::time::Instant;
use x11rb::{
    CURRENT_TIME, NONE,
    protocol::xproto::{
        AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, Property, PropertyNotifyEvent,
        SelectionNotifyEvent,
    },
};

/// The version of the convention these windows speak.
pub(super) const VERSION: u32 = 5;
/// More than any list of names a person drags. One that is longer is not taken at all: its beginning would end in the
/// name of another file.
const MOST: usize = 4 << 20;

/// Files held over the window.
struct Held {
    source: u32,
    /// Whether the source offers a list of names.
    lists: bool,
    /// Where they are held, as the application was last asked about it.
    point: Point,
}

/// A dropped list on its way from the source.
struct Reading {
    source: u32,
    point: Point,
    list: Vec<u8>,
    /// The source sends the list in parts, each announced by the property changing.
    parts: bool,
    /// The time it was asked with, which its answer names again: one that was asked before may only answer now.
    time: u32,
    /// It is given up if nothing comes until then.
    until: Instant,
}

/// The one drag a window knows of.
#[derive(Default)]
pub(super) struct Files {
    held: Option<Held>,
    reading: Option<Reading>,
}

impl State {
    fn to_source(&self, at: usize, source: u32, kind: u32, data: [u32; 4]) {
        let window = self.windows[at].window.id();
        let message = ClientMessageEvent::new(
            32,
            source,
            kind,
            [window, data[0], data[1], data[2], data[3]],
        );
        let _ = self
            .conn
            .send_event(false, source, EventMask::NO_EVENT, message);
    }

    /// Tells the source the drop is over, and whether its files were taken.
    fn finished(&self, at: usize, source: u32, taken: bool) {
        let action = if taken {
            self.atoms.XdndActionCopy
        } else {
            NONE
        };
        self.to_source(
            at,
            source,
            self.atoms.XdndFinished,
            [u32::from(taken), action, 0, 0],
        );
    }

    /// One message of the convention for the window at `at`. `false` for a message that is none of its own.
    pub(super) fn files_message<T: Render>(
        &mut self,
        host: &mut Host<T>,
        at: usize,
        event: &ClientMessageEvent,
    ) -> bool {
        // Of a window that is gone the application is told nothing; its source is, and hears that nothing was taken.
        let told = host.turn_to(self.windows[at].window.key);
        let atoms = self.atoms;
        let data = event.data.as_data32();
        let source = data[0];
        let own = &mut self.windows[at];
        let ours = own
            .files
            .held
            .as_ref()
            .is_some_and(|held| held.source == source);
        if event.type_ == atoms.XdndEnter {
            if own.files.held.take().is_some() && told {
                host.files_hover(None);
            }
            // Three kinds fit in the message; a source with more publishes them all on its window.
            let kinds = if data[1] & 1 == 0 {
                data[2..].to_vec()
            } else {
                self.conn
                    .get_property(false, source, atoms.XdndTypeList, AtomEnum::ATOM, 0, 1024)
                    .ok()
                    .and_then(|cookie| cookie.reply().ok())
                    .and_then(|reply| reply.value32().map(Iterator::collect))
                    .unwrap_or_default()
            };
            own.files.held = Some(Held {
                source,
                lists: kinds.contains(&atoms.text_uri_list),
                point: (0., 0.),
            });
        } else if event.type_ == atoms.XdndPosition {
            if !ours {
                return true;
            }
            // The place is on the root, in two halves of one number.
            let root = (i32::from((data[2] >> 16) as u16), i32::from(data[2] as u16));
            let origin = own.origin;
            let unit = host.pointer_scale().filter(|_| told);
            let wanted = match (&mut own.files.held, unit) {
                (Some(held), Some(unit)) if held.lists => {
                    held.point = (
                        (root.0 - origin.0) as f32 / unit,
                        (root.1 - origin.1) as f32 / unit,
                    );
                    host.files_hover(Some(held.point))
                }
                _ => false,
            };
            let action = if wanted { atoms.XdndActionCopy } else { NONE };
            // The second bit asks to hear of every move, whatever rectangle the answer names.
            self.to_source(
                at,
                source,
                atoms.XdndStatus,
                [u32::from(wanted) | 2, 0, 0, action],
            );
        } else if event.type_ == atoms.XdndLeave {
            if ours {
                own.files.held = None;
                if told {
                    host.files_hover(None);
                }
            }
        } else if event.type_ == atoms.XdndDrop {
            let Some(held) = own.files.held.take_if(|_| ours) else {
                return true;
            };
            if told && host.own.files_wanted && held.lists {
                let time = data[2];
                let _ = self.conn.convert_selection(
                    own.window.id(),
                    atoms.XdndSelection,
                    atoms.text_uri_list,
                    atoms.XEN_DROPPED,
                    time,
                );
                own.files.reading = Some(Reading {
                    source,
                    point: held.point,
                    list: Vec::new(),
                    parts: false,
                    time,
                    until: Instant::now() + SILENT,
                });
            } else {
                self.finished(at, source, false);
                if told {
                    host.files_hover(None);
                }
            }
        } else {
            return false;
        }
        true
    }

    /// Takes what the source put in the property, and empties it: that is what asks for the next part. `None` for more
    /// than is read.
    fn dropped_part(&self, at: usize) -> Option<(u32, Vec<u8>)> {
        let reply = self
            .conn
            .get_property(
                true,
                self.windows[at].window.id(),
                self.atoms.XEN_DROPPED,
                AtomEnum::ANY,
                0,
                (MOST / 4) as u32,
            )
            .ok()?
            .reply()
            .ok()?;
        (reply.bytes_after == 0).then_some((reply.type_, reply.value))
    }

    /// The source answered the request for the list.
    pub(super) fn files_selection<T: Render>(
        &mut self,
        host: &mut Host<T>,
        at: usize,
        event: &SelectionNotifyEvent,
    ) {
        let Some(reading) = &self.windows[at].files.reading else {
            return;
        };
        // Not every program names the time again.
        let times = [reading.time, event.time];
        let another = times[0] != times[1] && !times.contains(&CURRENT_TIME);
        if event.selection != self.atoms.XdndSelection || another {
            return;
        }
        let part = (event.property != NONE)
            .then(|| self.dropped_part(at))
            .flatten();
        match (part, &mut self.windows[at].files.reading) {
            (Some((kind, _)), Some(reading)) if kind == self.atoms.INCR => reading.parts = true,
            (Some((_, list)), Some(reading)) => {
                reading.list = list;
                self.files_read(host, at);
            }
            // The source refused, or is gone.
            _ => self.files_read(host, at),
        }
    }

    /// The property a list arrives in changed: its next part is there, and an empty one is its end.
    pub(super) fn files_property<T: Render>(
        &mut self,
        host: &mut Host<T>,
        at: usize,
        event: &PropertyNotifyEvent,
    ) {
        if event.state != Property::NEW_VALUE
            || !self.windows[at]
                .files
                .reading
                .as_ref()
                .is_some_and(|reading| reading.parts)
        {
            return;
        }
        let part = self.dropped_part(at);
        let Some(reading) = &mut self.windows[at].files.reading else {
            return;
        };
        match part {
            Some((_, part)) if part.is_empty() => {
                reading.list = whole(std::mem::take(&mut reading.list));
                self.files_read(host, at);
            }
            Some((_, part)) if reading.list.len() + part.len() <= MOST => {
                reading.list.extend_from_slice(&part);
                reading.until = Instant::now() + SILENT;
            }
            _ => {
                reading.list.clear();
                self.files_read(host, at);
            }
        }
    }

    /// When a dropped list is given up.
    pub(super) fn files_until(&self) -> Option<Instant> {
        let reading = self
            .windows
            .iter()
            .filter_map(|own| own.files.reading.as_ref());
        reading.map(|reading| reading.until).min()
    }

    /// Gives up the lists whose source was silent for too long.
    pub(super) fn files_late<T: Render>(&mut self, host: &mut Host<T>) {
        for at in 0..self.windows.len() {
            let reading = self.windows[at].files.reading.as_mut();
            if let Some(late) = reading.filter(|reading| reading.until <= Instant::now()) {
                late.list.clear();
                self.files_read(host, at);
            }
        }
    }

    /// The list is whole, or there is none: the source is released and the host told.
    fn files_read<T: Render>(&mut self, host: &mut Host<T>, at: usize) {
        let Some(reading) = self.windows[at].files.reading.take() else {
            return;
        };
        let told = host.turn_to(self.windows[at].window.key);
        let paths = listed(&reading.list);
        self.finished(at, reading.source, told && !paths.is_empty());
        if told {
            host.files_drop(&paths, reading.point);
        }
    }
}
