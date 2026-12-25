//! Files a person drags over a window from another program.
//!
//! The compositor introduces an offer, says where it is held, and at the drop lets that window read the list of
//! names through a pipe. Until then the application is asked about the place alone, and a drop it did not accept
//! is never read.

use super::{Report as Queued, State};
use crate::{
    Render,
    host::{
        Host,
        unix::{SILENT, listed, whole},
    },
    input::Point,
};
use std::{
    io::{ErrorKind, PipeReader, Read},
    os::fd::{AsFd, BorrowedFd},
    time::Instant,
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
/// More than any list of names a person drags. One that is longer is not taken at all: its beginning would end in the
/// name of another file.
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
    /// The window they are over.
    window: u32,
    offer: WlDataOffer,
    serial: u32,
    /// Where on the surface, in its logical units.
    at: (f64, f64),
    /// The same place as the application was last asked about it, in scene units.
    point: Point,
}

struct Reading {
    /// The window they were let go over.
    window: u32,
    offer: WlDataOffer,
    pipe: PipeReader,
    list: Vec<u8>,
    point: Point,
    /// It is given up if nothing comes until then.
    until: Instant,
}

/// What an offer names, as far as its types were told.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Names {
    Nothing,
    Files,
    /// What the application itself carries.
    Carried,
}

/// The offers and the one drag the window knows of.
#[derive(Default)]
pub(super) struct Files {
    /// Offers the compositor introduced and has not yet said the purpose of.
    offers: Vec<(WlDataOffer, Names)>,
    /// What is over a window and not for it. Weston tells the program that drags it that the drag is over once this
    /// is destroyed, so it is kept until it has left.
    refused: Option<WlDataOffer>,
    held: Option<Held>,
    dropped: Option<Held>,
    reading: Option<Reading>,
}

impl Files {
    /// The pipe a dropped list is arriving through, for the loop to wait on.
    pub(super) fn incoming(&self) -> Option<BorrowedFd<'_>> {
        self.reading.as_ref().map(|reading| reading.pipe.as_fd())
    }

    /// When a dropped list is given up.
    pub(super) fn until(&self) -> Option<Instant> {
        self.reading.as_ref().map(|reading| reading.until)
    }

    /// Takes nothing of what came over a window.
    pub(super) fn refuse(&mut self, offer: WlDataOffer, serial: u32) {
        offer.accept(serial, None);
        self.forget();
        self.refused = Some(offer);
    }

    /// What was refused is over no window any more.
    fn forget(&mut self) {
        if let Some(offer) = self.refused.take() {
            offer.destroy();
        }
    }

    /// The window `key` closed: what was held over it or let go there is nobody's.
    pub(super) fn window_gone(&mut self, key: u32) {
        for held in [&mut self.held, &mut self.dropped] {
            if let Some(held) = held.take_if(|held| held.window == key) {
                held.offer.destroy();
            }
        }
        if let Some(reading) = self.reading.take_if(|reading| reading.window == key) {
            reading.offer.destroy();
        }
    }
}

impl State {
    /// Reads what has arrived of a dropped list; at its end the host is told.
    pub(super) fn read_files(&mut self) {
        let Some(reading) = &mut self.files.reading else {
            return;
        };
        let now = Instant::now();
        let mut part = [0; 4096];
        let ended = match reading.pipe.read(&mut part) {
            Ok(0) => true,
            Ok(count) if reading.list.len() + count <= MOST => {
                reading.list.extend_from_slice(&part[..count]);
                reading.until = now + SILENT;
                return;
            }
            // Nothing is there. Whoever writes to a pipe can read from it too, and have it before this does.
            Err(error)
                if now < reading.until
                    && matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
            {
                return;
            }
            // The source was silent for too long, or sent what no list of names is.
            _ => false,
        };
        let Some(done) = self.files.reading.take() else {
            return;
        };
        let list = if ended { whole(done.list) } else { Vec::new() };
        if done.offer.version() >= 3 && !list.is_empty() {
            done.offer.finish();
        }
        done.offer.destroy();
        let read = Report::Read(list, done.point);
        self.reports.push_back((done.window, Queued::Files(read)));
    }

    /// The host's turn for files: the application is asked or told, and the source is answered.
    pub(super) fn files_report<T: Render>(&mut self, host: &mut Host<T>, report: Report) {
        match report {
            Report::At => {
                let (Some(held), Some(unit)) = (&mut self.files.held, host.pointer_scale()) else {
                    return;
                };
                let window = |own: &&super::Own| own.window.key == held.window;
                let Some(own) = self.windows.iter().find(window) else {
                    return;
                };
                let scale = own.window.scale();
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
                // The loop reads it, and never waits there: see `read_files`.
                let made = std::io::pipe().and_then(|(pipe, source)| {
                    rustix::io::ioctl_fionbio(&pipe, true)?;
                    Ok((pipe, source))
                });
                match made {
                    Ok((pipe, source)) if host.own.files_wanted => {
                        // The source writes into its copy of this end; ours closes here, so the list ends
                        // when the source is done.
                        held.offer.receive(LIST.to_owned(), source.as_fd());
                        self.files.reading = Some(Reading {
                            window: held.window,
                            offer: held.offer,
                            pipe,
                            list: Vec::new(),
                            point: held.point,
                            until: Instant::now() + SILENT,
                        });
                    }
                    _ => {
                        host.files_hover(None);
                        held.offer.destroy();
                    }
                }
            }
            Report::Read(list, point) => {
                host.files_drop(&listed(&list), point);
            }
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        device: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let files = &mut state.files;
        let mut say = |window, report| state.reports.push_back((window, Queued::Files(report)));
        match event {
            wl_data_device::Event::DataOffer { id } => files.offers.push((id, Names::Nothing)),
            wl_data_device::Event::Enter {
                serial,
                surface,
                x,
                y,
                id,
            } => {
                files.forget();
                if let Some(stale) = files.held.take() {
                    stale.offer.destroy();
                    say(stale.window, Report::Gone);
                }
                let Some(offer) = id else { return };
                let names = files
                    .offers
                    .iter()
                    .position(|(known, _)| *known == offer)
                    .map_or(Names::Nothing, |at| files.offers.remove(at).1);
                if names == Names::Carried {
                    return state.drag_entered(device, offer, serial, &surface, (x, y));
                }
                let over = state
                    .windows
                    .iter()
                    .find(|own| names == Names::Files && *own.window.wl() == surface);
                if let Some(own) = over {
                    let window = own.window.key;
                    files.held = Some(Held {
                        window,
                        offer,
                        serial,
                        at: (x, y),
                        point: (0., 0.),
                    });
                    say(window, Report::At);
                } else {
                    files.refuse(offer, serial);
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                if let Some(held) = &mut files.held {
                    held.at = (x, y);
                    say(held.window, Report::At);
                }
                state.drag_moved(device, (x, y));
            }
            wl_data_device::Event::Leave => {
                files.forget();
                if let Some(held) = files.held.take() {
                    held.offer.destroy();
                    say(held.window, Report::Gone);
                }
                state.drag_left(device);
            }
            wl_data_device::Event::Drop => {
                files.forget();
                if let Some(held) = files.held.take() {
                    say(held.window, Report::Dropped);
                    files.dropped = Some(held);
                }
                state.drag_dropped(device);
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
        let wl_data_offer::Event::Offer { mime_type } = event else {
            return;
        };
        let known = state.files.offers.iter_mut();
        let Some((_, names)) = known.into_iter().find(|(known, _)| known == offer) else {
            return;
        };
        if state
            .drag
            .as_ref()
            .is_some_and(|drag| drag.is_named(&mime_type))
        {
            *names = Names::Carried;
        } else if mime_type == LIST && *names == Names::Nothing {
            *names = Names::Files;
        }
    }
}
