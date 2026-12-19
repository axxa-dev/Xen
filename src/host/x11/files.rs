//! Files a person drags over the window from another program, as the XDND convention has it.
//!
//! The source says it entered, where it holds the files, and that it let go. Until the drop the application is
//! asked about the place alone; the list of names is then asked of the source as a selection, and a drop the
//! application did not accept is never read.

use super::State;
use crate::{Render, host::Host, input::Point};
use x11rb::{
    CURRENT_TIME, NONE,
    protocol::xproto::{
        AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, Property, PropertyNotifyEvent,
        SelectionNotifyEvent,
    },
};

/// The version of the convention this window speaks.
pub(super) const VERSION: u32 = 5;
/// More than any list of names a person drags; a source that sends more is not read to its end.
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
}

/// The one drag the window knows of.
#[derive(Default)]
pub(super) struct Files {
    held: Option<Held>,
    reading: Option<Reading>,
}

impl State {
    fn to_source(&self, source: u32, kind: u32, data: [u32; 4]) {
        let message = ClientMessageEvent::new(
            32,
            source,
            kind,
            [self.id, data[0], data[1], data[2], data[3]],
        );
        let _ = self
            .conn
            .send_event(false, source, EventMask::NO_EVENT, message);
    }

    /// Tells the source the drop is over, and whether its files were taken.
    fn finished(&self, source: u32, taken: bool) {
        let action = if taken {
            self.atoms.XdndActionCopy
        } else {
            NONE
        };
        self.to_source(
            source,
            self.atoms.XdndFinished,
            [u32::from(taken), action, 0, 0],
        );
    }

    /// One message of the convention. `false` for a message that is none of its own.
    pub(super) fn files_message<T: Render>(
        &mut self,
        host: &mut Host<T>,
        event: &ClientMessageEvent,
    ) -> bool {
        let atoms = self.atoms;
        let data = event.data.as_data32();
        let source = data[0];
        let ours = |files: &Files| {
            files
                .held
                .as_ref()
                .is_some_and(|held| held.source == source)
        };
        if event.type_ == atoms.XdndEnter {
            if self.files.held.take().is_some() {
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
            self.files.held = Some(Held {
                source,
                lists: kinds.contains(&atoms.text_uri_list),
                point: (0., 0.),
            });
        } else if event.type_ == atoms.XdndPosition {
            if !ours(&self.files) {
                return true;
            }
            // The place is on the root, in two halves of one number.
            let root = (i32::from((data[2] >> 16) as u16), i32::from(data[2] as u16));
            let origin = self.origin;
            let unit = host.pointer_scale();
            let wanted = match (&mut self.files.held, unit) {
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
                source,
                atoms.XdndStatus,
                [u32::from(wanted) | 2, 0, 0, action],
            );
        } else if event.type_ == atoms.XdndLeave {
            if ours(&self.files) {
                self.files.held = None;
                host.files_hover(None);
            }
        } else if event.type_ == atoms.XdndDrop {
            if !ours(&self.files) {
                return true;
            }
            let Some(held) = self.files.held.take() else {
                return true;
            };
            if host.files_wanted && held.lists {
                let _ = self.conn.convert_selection(
                    self.id,
                    atoms.XdndSelection,
                    atoms.text_uri_list,
                    atoms.XEN_DROPPED,
                    if data[2] == 0 { CURRENT_TIME } else { data[2] },
                );
                self.files.reading = Some(Reading {
                    source,
                    point: held.point,
                    list: Vec::new(),
                    parts: false,
                });
            } else {
                self.finished(source, false);
                host.files_hover(None);
            }
        } else {
            return false;
        }
        true
    }

    /// Takes what the source put in the property, and empties it: that is what asks for the next part.
    fn dropped_part(&self) -> Option<(u32, Vec<u8>)> {
        let reply = self
            .conn
            .get_property(
                true,
                self.id,
                self.atoms.XEN_DROPPED,
                AtomEnum::ANY,
                0,
                (MOST / 4) as u32,
            )
            .ok()?
            .reply()
            .ok()?;
        Some((reply.type_, reply.value))
    }

    /// The source answered the request for the list.
    pub(super) fn files_selection<T: Render>(
        &mut self,
        host: &mut Host<T>,
        event: &SelectionNotifyEvent,
    ) {
        if event.selection != self.atoms.XdndSelection || self.files.reading.is_none() {
            return;
        }
        let part = (event.property != NONE)
            .then(|| self.dropped_part())
            .flatten();
        match (part, &mut self.files.reading) {
            (Some((kind, _)), Some(reading)) if kind == self.atoms.INCR => reading.parts = true,
            (Some((_, list)), Some(reading)) => {
                reading.list = list;
                self.files_read(host);
            }
            // The source refused, or is gone.
            _ => self.files_read(host),
        }
    }

    /// The property a list arrives in changed: its next part is there, and an empty one is its end.
    pub(super) fn files_property<T: Render>(
        &mut self,
        host: &mut Host<T>,
        event: &PropertyNotifyEvent,
    ) {
        if event.state != Property::NEW_VALUE
            || !self
                .files
                .reading
                .as_ref()
                .is_some_and(|reading| reading.parts)
        {
            return;
        }
        let part = self.dropped_part();
        let Some(reading) = &mut self.files.reading else {
            return;
        };
        match part {
            Some((_, part)) if !part.is_empty() && reading.list.len() + part.len() <= MOST => {
                reading.list.extend_from_slice(&part);
            }
            _ => self.files_read(host),
        }
    }

    /// The list is whole, or as much of it as will come: the source is released and the host told.
    fn files_read<T: Render>(&mut self, host: &mut Host<T>) {
        let Some(reading) = self.files.reading.take() else {
            return;
        };
        let paths = crate::host::unix::listed(&reading.list);
        self.finished(reading.source, !paths.is_empty());
        host.files_drop(&paths, reading.point);
    }
}
