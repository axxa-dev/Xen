//! The clipboard of a seat (D-0063), on the connection the windows are on. It goes with the keyboard: the compositor tells
//! what was copied to whoever has that, and takes it from nobody else.
//!
//! What other programs ask for is written like what is carried to them ([`gives`]), as the loop hears of it. What they
//! have is read at once, on whichever thread somebody pastes.

use super::{State, gives};
use crate::{
    clipboard::WAIT,
    host::{
        selection::{self, Offer},
        unix::Waker,
    },
};
use rustix::event::PollFlags;
use std::{
    io::{ErrorKind, Read},
    os::fd::{AsFd, OwnedFd},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
    time::Instant,
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle,
    backend::WaylandError,
    protocol::{
        wl_callback::{self, WlCallback},
        wl_data_device::WlDataDevice,
        wl_data_device_manager::WlDataDeviceManager,
        wl_data_offer::WlDataOffer,
        wl_data_source::{self, WlDataSource},
    },
};

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What somebody else copied, and the forms of it that are known here.
type Theirs = (WlDataOffer, Vec<&'static str>);

#[derive(Default)]
struct Held {
    theirs: Option<Theirs>,
    /// What was copied here, until somebody else copies something.
    own: Option<WlDataSource>,
    writers: gives::Writers,
}

/// What is on the clipboard of one seat, as far as it was told here.
#[derive(Clone, Default)]
pub(super) struct Selection(Arc<Mutex<Held>>);

impl Selection {
    /// The compositor says what was copied, which can be nothing.
    pub(super) fn offered(&self, theirs: Option<Theirs>) {
        let old = std::mem::replace(&mut lock(&self.0).theirs, theirs);
        if let Some((old, _)) = old {
            old.destroy();
        }
    }

    /// The seat is gone.
    pub(super) fn ended(&self) {
        self.offered(None);
        if let Some(own) = lock(&self.0).own.take() {
            own.destroy();
        }
    }
}

/// The seat something was done with last.
struct At {
    device: WlDataDevice,
    /// What was done, which is the reason to copy something.
    serial: u32,
    /// A window here has the keyboard of it.
    typed_in: bool,
    selection: Selection,
}

/// What copying and pasting take, for whoever does it: that is seldom somebody who has the loop at hand.
struct Board {
    connection: Connection,
    queue: QueueHandle<State>,
    manager: WlDataDeviceManager,
    /// Wakes the loop.
    waker: Arc<Waker>,
    at: Option<At>,
}

static BOARD: Mutex<Option<Board>> = Mutex::new(None);

/// The clipboard is there for as long as this is.
pub(super) struct Open;

/// Opens the clipboard for the application, where the compositor has one.
pub(super) fn open(connection: &Connection, state: &State, waker: Arc<Waker>) -> Open {
    *lock(&BOARD) = state.devices.data.clone().map(|manager| Board {
        connection: connection.clone(),
        queue: state.services.queue.clone(),
        manager,
        waker,
        at: None,
    });
    Open
}

impl Drop for Open {
    fn drop(&mut self) {
        *lock(&BOARD) = None;
    }
}

impl State {
    /// Whoever copies or pastes from here on does it with the seat something was done with last.
    pub(super) fn clipboard_turn(&self) {
        let at = self.input.as_ref().and_then(|did| {
            let seat = self.seats.iter().find(|seat| seat.seat == did.seat)?;
            Some(At {
                device: seat.data.clone()?,
                serial: did.serial,
                typed_in: seat.is_typed_in(),
                selection: seat.clipboard.clone(),
            })
        });
        if let Some(board) = &mut *lock(&BOARD) {
            board.at = at;
        }
    }
}

/// How many offers the compositor has introduced. With everything that is copied one comes to whoever has the keyboard,
/// also to who copied it. It is counted when it is read, on whichever thread, and not when the loop gets to it.
static INTRODUCED: AtomicU32 = AtomicU32::new(0);

/// The data of an offer, made as that is introduced.
pub(super) fn introduced() {
    INTRODUCED.fetch_add(1, Relaxed);
}

struct Answered(bool);

impl Dispatch<WlCallback, ()> for Answered {
    fn event(
        answered: &mut Self,
        _: &WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        answered.0 = true;
    }
}

/// Sends what was asked of the compositor.
fn send(connection: &Connection, until: Instant) -> Option<()> {
    while let Err(error) = connection.flush() {
        match error {
            WaylandError::Io(error) if error.kind() == ErrorKind::WouldBlock => {
                selection::ready(connection, PollFlags::OUT, until)?;
            }
            _ => return None,
        }
    }
    Some(())
}

/// Waits until the compositor has answered for all that was asked of it. What it says meanwhile is left for the loop.
fn answered(connection: &Connection, until: Instant) -> Option<()> {
    let mut queue = connection.new_event_queue();
    connection.display().sync(&queue.handle(), ());
    let mut answered = Answered(false);
    while !answered.0 {
        send(connection, until)?;
        if let Some(guard) = queue.prepare_read() {
            selection::ready(connection, PollFlags::IN, until)?;
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
                Err(_) => return None,
            }
        }
        queue.dispatch_pending(&mut answered).ok()?;
    }
    Some(())
}

/// Copies something. Returns whether that is on the clipboard now, or `None` if it is not for the seat to say: no window
/// here has its keyboard, and it takes nothing from anybody else.
pub(in crate::host) fn write(offer: Offer) -> Option<bool> {
    let names: Vec<_> = offer.0.iter().map(|(name, _)| *name).collect();
    let (connection, source, device, serial, selection, waker) = {
        let board = lock(&BOARD);
        let board = board.as_ref()?;
        let at = board.at.as_ref().filter(|at| at.typed_in)?;
        let source = board.manager.create_data_source(&board.queue, offer);
        let (device, selection) = (at.device.clone(), at.selection.clone());
        (
            board.connection.clone(),
            source,
            device,
            at.serial,
            selection,
            board.waker.clone(),
        )
    };
    // Whoever wants it sends a file along, and some ask before anybody pastes. The loop answers once this is let go.
    gives::make_room();
    let mut held = lock(&selection.0);
    for name in &names {
        source.offer((*name).to_owned());
    }
    let before = INTRODUCED.load(Relaxed);
    device.set_selection(Some(&source), serial);
    // Somebody it is not taken from is told nothing, or that it is over: the keyboard went away, or one compositor has
    // seen the serial with something that was copied before. Of nothing, which takes away what was there, some tell nobody.
    let told = answered(&connection, Instant::now() + WAIT).is_some();
    // What else was read is the loop's to answer, and nothing comes over the connection for it again.
    waker.stir();
    let taken = names.is_empty() || told && INTRODUCED.load(Relaxed) != before;
    // What was there stays until then: without its source it would be gone.
    let over = if taken {
        held.own.replace(source)
    } else {
        Some(source)
    };
    if let Some(over) = over {
        over.destroy();
    }
    let _ = connection.flush();
    Some(taken)
}

/// What there is to paste, the same for all the forms of it that are asked for.
pub(in crate::host) enum Given {
    /// It was copied here. The compositor would ask the loop for it, which waits for whoever pastes.
    Here(WlDataSource),
    There(Connection, Option<Theirs>),
}

/// What there is to paste, or `None` if nobody says: no window here has the keyboard. What was copied here is known.
pub(in crate::host) fn given() -> Option<Given> {
    let board = lock(&BOARD);
    let board = board.as_ref()?;
    let at = board.at.as_ref()?;
    let held = lock(&at.selection.0);
    if let Some(own) = &held.own {
        return Some(Given::Here(own.clone()));
    }
    let theirs = at.typed_in.then(|| held.theirs.clone())?;
    Some(Given::There(board.connection.clone(), theirs))
}

impl Given {
    /// Whether it is there in this form.
    pub(in crate::host) fn has(&self, name: &str) -> bool {
        match self {
            Self::Here(own) => own
                .data::<Offer>()
                .is_some_and(|offer| offer.get(name).is_some()),
            Self::There(_, theirs) => theirs
                .as_ref()
                .is_some_and(|(_, names)| names.contains(&name)),
        }
    }

    /// One form of it: no more than `most` bytes, whole, and by `until`. Nothing is as good as none.
    pub(in crate::host) fn get(&self, name: &str, most: usize, until: Instant) -> Option<Vec<u8>> {
        let (connection, offer) = match self {
            Self::Here(own) => return Some(own.data::<Offer>()?.get(name)?.to_vec()),
            Self::There(connection, Some((offer, names))) if names.contains(&name) => {
                (connection, offer)
            }
            Self::There(..) => return None,
        };
        let (mut pipe, end) = std::io::pipe().ok()?;
        rustix::io::ioctl_fionbio(&pipe, true).ok()?;
        let end = OwnedFd::from(end);
        offer.receive(name.to_owned(), end.as_fd());
        drop(end);
        send(connection, until)?;
        let (mut bytes, mut part) = (Vec::new(), [0; 1 << 14]);
        loop {
            selection::ready(&pipe, PollFlags::IN, until)?;
            match pipe.read(&mut part) {
                Ok(0) => return (!bytes.is_empty()).then_some(bytes),
                Ok(count) if bytes.len() + count <= most => {
                    bytes.extend_from_slice(&part[..count]);
                }
                Err(error)
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                _ => return None,
            }
        }
    }
}

impl Dispatch<WlDataSource, Offer> for State {
    fn event(
        state: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        offer: &Offer,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut seats = state.seats.iter().map(|seat| lock(&seat.clipboard.0));
        let held = seats.find(|held| held.own.as_ref() == Some(source));
        match (event, held) {
            (wl_data_source::Event::Send { mime_type, fd }, held) => {
                match (held, offer.get(&mime_type)) {
                    (Some(mut held), Some(bytes)) => held.writers.write(bytes.clone(), fd),
                    _ => gives::refuse(fd),
                }
            }
            // Somebody else copied something, or this was not taken. Whoever reads it still has it to the end.
            (wl_data_source::Event::Cancelled, Some(mut held)) => {
                held.own = None;
                source.destroy();
            }
            _ => {}
        }
    }
}
