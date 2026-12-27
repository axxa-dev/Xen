//! Files a person drags over a window from another program.
//!
//! The compositor introduces an offer, says where it is held, and at the drop lets that window read the list of
//! names through a pipe. Until then the application is asked about the place alone, and a drop it did not accept
//! is never read.

use super::{
    Report as Queued, State, clipboard,
    seat::{On, moved_on, worked_at},
};
use crate::{
    Render,
    host::{
        Host,
        selection::{self, LIST},
        unix::{MOST, SILENT, listed, whole},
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
    /// The window they are over, or the satellite of it.
    on: On,
    offer: WlDataOffer,
    serial: u32,
    /// Where from the corner of the window's content, in its logical units.
    at: (f64, f64),
    /// The same place as the application was last asked about it, in scene units, and whether it would take them there.
    point: Point,
    wanted: bool,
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

/// What an offer names, as far as its types were told. Only then is it said whether it is held over a window or was
/// copied.
#[derive(Default)]
struct Names {
    /// What the application itself carries.
    carried: bool,
    /// The forms that are known here.
    forms: Vec<&'static str>,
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

    /// What an offer names of which the compositor says now what it is for.
    fn named(&mut self, offer: &WlDataOffer) -> Names {
        let at = self.offers.iter().position(|(known, _)| known == offer);
        at.map_or_else(Names::default, |at| self.offers.remove(at).1)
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
            if let Some(held) = held.take_if(|held| held.on.window == key) {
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
                // By now they may be over another window, which is told of that itself.
                let held = self.files.held.as_mut();
                let held = held.filter(|held| held.on.window == host.own.key);
                let (Some(held), Some(unit)) = (held, host.pointer_scale()) else {
                    return;
                };
                let window = |own: &&super::Own| own.window.key == held.on.window;
                let Some(own) = self.windows.iter().find(window) else {
                    return;
                };
                let scale = own.window.scale();
                held.point = (
                    (held.at.0 * scale) as f32 / unit,
                    (held.at.1 * scale) as f32 / unit,
                );
                let wanted = host.files_hover(Some(held.point));
                held.wanted = wanted;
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
                // From the window to a satellite of it or back they did not leave.
                let over = self.files.held.as_ref().map(|held| held.on.window);
                if over != Some(host.own.key) {
                    host.files_hover(None);
                }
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
                    Ok((pipe, source)) if held.wanted => {
                        // The source writes into its copy of this end; ours closes here, so the list ends
                        // when the source is done.
                        held.offer.receive(LIST.to_owned(), source.as_fd());
                        self.files.reading = Some(Reading {
                            window: held.on.window,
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
            wl_data_device::Event::DataOffer { id } => files.offers.push((id, Names::default())),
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
                    say(stale.on.window, Report::Gone);
                }
                let Some(offer) = id else { return };
                let names = files.named(&offer);
                if names.carried {
                    return state.drag_entered(device, offer, serial, &surface, (x, y));
                }
                let over = worked_at(&state.windows, &surface, (x, y));
                if let Some((on, at)) = over.filter(|_| names.forms.contains(&LIST)) {
                    files.held = Some(Held {
                        on,
                        offer,
                        serial,
                        at,
                        point: (0., 0.),
                        wanted: false,
                    });
                    say(on.window, Report::At);
                } else {
                    files.refuse(offer, serial);
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                if let Some(held) = &mut files.held
                    && let Some(at) = moved_on(&state.windows, held.on, (x, y))
                {
                    held.at = at;
                    say(held.on.window, Report::At);
                }
                state.drag_moved(device, (x, y));
            }
            wl_data_device::Event::Leave => {
                files.forget();
                if let Some(held) = files.held.take() {
                    held.offer.destroy();
                    say(held.on.window, Report::Gone);
                }
                state.drag_left(device);
            }
            wl_data_device::Event::Drop => {
                files.forget();
                if let Some(held) = files.held.take() {
                    say(held.on.window, Report::Dropped);
                    files.dropped = Some(held);
                }
                state.drag_dropped(device);
            }
            wl_data_device::Event::Selection { id } => {
                let theirs = id.map(|offer| {
                    let forms = files.named(&offer).forms;
                    (offer, forms)
                });
                let mut seats = state.seats.iter();
                match seats.find(|seat| seat.data.as_ref() == Some(device)) {
                    Some(seat) => seat.clipboard.offered(theirs),
                    None => theirs.into_iter().for_each(|(offer, _)| offer.destroy()),
                }
            }
            _ => {}
        }
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, clipboard::introduced()),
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
            names.carried = true;
        } else if let Some(name) = selection::known(&mime_type)
            && !names.forms.contains(&name)
        {
            names.forms.push(name);
        }
    }
}
