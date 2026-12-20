//! Files a person drags over the window from another program.
//!
//! The compositor introduces an offer, says where it is held, and at the drop lets the window read the list of
//! names through a pipe. Until then the application is asked about the place alone, and a drop it did not accept
//! is never read.

use super::{Report as Queued, State};
use crate::{Render, host::Host, input::Point};
use std::{
    io::{PipeReader, Read},
    os::fd::{AsFd, BorrowedFd},
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, event_created_child,
    protocol::{
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::DndAction,
        wl_data_offer::{self, WlDataOffer},
    },
};

/// The form in which a file manager names what it drags.
const LIST: &str = "text/uri-list";
/// More than any list of names a person drags; a source that sends more is not read to its end.
const MOST: usize = 4 << 20;

/// What happened to files over the window, for the host's turn.
pub(super) enum Report {
    /// They are held at a new place.
    At,
    /// They left, or the drag ended elsewhere.
    Gone,
    /// They were let go over the window.
    Dropped,
    /// The list of names arrived whole.
    Read(Vec<u8>, Point),
}

struct Held {
    offer: WlDataOffer,
    serial: u32,
    /// Where on the surface, in its logical units.
    at: (f64, f64),
    /// The same place as the application was last asked about it, in scene units.
    point: Point,
}

struct Reading {
    offer: WlDataOffer,
    pipe: PipeReader,
    list: Vec<u8>,
    point: Point,
}

/// The offers and the one drag the window knows of.
#[derive(Default)]
pub(super) struct Files {
    /// Offers the compositor introduced and has not yet said the purpose of, with whether each names files.
    offers: Vec<(WlDataOffer, bool)>,
    held: Option<Held>,
    dropped: Option<Held>,
    reading: Option<Reading>,
}

impl Files {
    /// The pipe a dropped list is arriving through, for the loop to wait on.
    pub(super) fn incoming(&self) -> Option<BorrowedFd<'_>> {
        self.reading.as_ref().map(|reading| reading.pipe.as_fd())
    }
}

impl State {
    /// Reads what has arrived of a dropped list; at its end the host is told.
    pub(super) fn read_files(&mut self) {
        let Some(reading) = &mut self.files.reading else {
            return;
        };
        let mut part = [0; 4096];
        match reading.pipe.read(&mut part) {
            Ok(count) if count > 0 && reading.list.len() + count <= MOST => {
                reading.list.extend_from_slice(&part[..count]);
            }
            // The source closed its end, or failed, or sent what no list of names is.
            _ => {
                let Some(done) = self.files.reading.take() else {
                    return;
                };
                if done.offer.version() >= 3 {
                    done.offer.finish();
                }
                done.offer.destroy();
                self.reports
                    .push_back(Queued::Files(Report::Read(done.list, done.point)));
            }
        }
    }

    /// The host's turn for files: the application is asked or told, and the source is answered.
    pub(super) fn files_report<T: Render>(&mut self, host: &mut Host<T>, report: Report) {
        match report {
            Report::At => {
                let (Some(held), Some(unit)) = (&mut self.files.held, host.pointer_scale()) else {
                    return;
                };
                let scale = self.window.scale();
                held.point = (
                    (held.at.0 * scale) as f32 / unit,
                    (held.at.1 * scale) as f32 / unit,
                );
                let wanted = host.files_hover(Some(held.point));
                held.offer
                    .accept(held.serial, wanted.then(|| LIST.to_owned()));
                if held.offer.version() >= 3 {
                    let action = if wanted {
                        DndAction::Copy
                    } else {
                        DndAction::None
                    };
                    held.offer.set_actions(action, action);
                }
            }
            Report::Gone => {
                host.files_hover(None);
            }
            Report::Dropped => {
                let Some(held) = self.files.dropped.take() else {
                    return;
                };
                match std::io::pipe() {
                    Ok((pipe, source)) if host.files_wanted => {
                        // The source writes into its copy of this end; ours closes here, so the list ends
                        // when the source is done.
                        held.offer.receive(LIST.to_owned(), source.as_fd());
                        self.files.reading = Some(Reading {
                            offer: held.offer,
                            pipe,
                            list: Vec::new(),
                            point: held.point,
                        });
                    }
                    _ => {
                        host.files_hover(None);
                        held.offer.destroy();
                    }
                }
            }
            Report::Read(list, point) => {
                host.files_drop(&crate::host::unix::listed(&list), point);
            }
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let files = &mut state.files;
        let mut say = |report| state.reports.push_back(Queued::Files(report));
        match event {
            wl_data_device::Event::DataOffer { id } => files.offers.push((id, false)),
            wl_data_device::Event::Enter {
                serial,
                surface,
                x,
                y,
                id,
            } => {
                if let Some(stale) = files.held.take() {
                    stale.offer.destroy();
                    say(Report::Gone);
                }
                let Some(offer) = id else { return };
                let names_files = files
                    .offers
                    .iter()
                    .position(|(known, _)| *known == offer)
                    .is_some_and(|at| files.offers.remove(at).1);
                if names_files && surface == *state.window.wl() {
                    files.held = Some(Held {
                        offer,
                        serial,
                        at: (x, y),
                        point: (0., 0.),
                    });
                    say(Report::At);
                } else {
                    offer.accept(serial, None);
                    offer.destroy();
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                if let Some(held) = &mut files.held {
                    held.at = (x, y);
                    say(Report::At);
                }
            }
            wl_data_device::Event::Leave => {
                if let Some(held) = files.held.take() {
                    held.offer.destroy();
                    say(Report::Gone);
                }
            }
            wl_data_device::Event::Drop => {
                if let Some(held) = files.held.take() {
                    files.dropped = Some(held);
                    say(Report::Dropped);
                }
            }
            // What another program copied: the clipboard is read elsewhere, on a connection of its own.
            wl_data_device::Event::Selection { id: Some(offer) } => {
                files.offers.retain(|(known, _)| *known != offer);
                offer.destroy();
            }
            _ => {}
        }
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for State {
    fn event(
        state: &mut Self,
        offer: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event
            && mime_type == LIST
            && let Some((_, names_files)) = state
                .files
                .offers
                .iter_mut()
                .find(|(known, _)| known == offer)
        {
            *names_files = true;
        }
    }
}
