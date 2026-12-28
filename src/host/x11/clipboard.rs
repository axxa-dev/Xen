//! The clipboard as X11 has it (D-0063): whoever copied something owns a selection, and every program that pastes asks the
//! owner for it. Text that is only selected is another one of the kind (D-0047).
//!
//! What is copied here is given out by a thread with a connection of its own. It takes the selection, sleeps until somebody
//! asks, and ends when somebody else copies something. So nobody who pastes waits for the loop, the loop does not wait for
//! itself when it pastes what was copied here, and a server that stands still holds up nobody who copies.
//!
//! It ends with the program. A desktop may have a program that keeps what was copied (the clipboard manager of
//! freedesktop.org): that one is asked to, and given the time to take it. Others take it by themselves as soon as they hear
//! that something was copied, and are given the time to hear it.

use super::{
    connect,
    gives::{self, Form},
};
use crate::{
    clipboard::Files,
    host::{
        selection::{self, LONGEST, Offer, TEXT},
        unix::MOST,
    },
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::{
    cell::Cell,
    io::{PipeReader, PipeWriter, pipe},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};
use x11rb::{
    COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, CURRENT_TIME, NONE,
    connection::{Connection as _, RequestConnection as _},
    protocol::{
        Event,
        xproto::{
            AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask,
            PropMode, Property, PropertyNotifyEvent, SelectionRequestEvent, WindowClass,
        },
    },
    wrapper::ConnectionExt as _,
    xcb_ffi::XCBConnection,
};

/// How long a program that ends waits for the one that keeps what was copied.
const KEEPS: Duration = Duration::from_millis(200);
/// How long after it was copied it is given out in any case, for those that only listen.
const HEARS: Duration = Duration::from_millis(100);
/// The most forms somebody may ask for in one question.
const AT_ONCE: u32 = 64;
/// How much there is of what is too long for one answer in each part of it.
const PART: usize = 1 << 20;
/// How long those who have not all of it yet are given the rest once something else was copied.
const RESTS: Duration = Duration::from_secs(5);

/// The two there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::host) enum Which {
    /// What was copied or cut.
    Copied,
    /// The text that was selected last.
    Selected,
}

x11rb::atom_manager! {
    /// The names a selection is asked for by.
    Atoms: AtomsCookie {
        CLIPBOARD,
        CLIPBOARD_MANAGER,
        TARGETS,
        MULTIPLE,
        TIMESTAMP,
        SAVE_TARGETS,
        NULL,
        INCR,
    }
}

/// A connection for this alone, and the window that stands for whoever copies or pastes with it.
struct Board {
    conn: XCBConnection,
    atoms: Atoms,
    window: u32,
    /// The selection it is about, and the property of the window what it holds is put into.
    selection: u32,
}

impl Board {
    fn open(which: Which) -> Option<Self> {
        let (conn, screen) = connect().ok()?;
        let atoms = Atoms::new(&conn).ok()?.reply().ok()?;
        let window = conn.generate_id().ok()?;
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            window,
            conn.setup().roots.get(screen)?.root,
            -1,
            -1,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            COPY_FROM_PARENT,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )
        .ok()?;
        Some(Self {
            conn,
            atoms,
            window,
            selection: match which {
                Which::Copied => atoms.CLIPBOARD,
                Which::Selected => AtomEnum::PRIMARY.into(),
            },
        })
    }

    fn owner(&self, selection: u32) -> Option<u32> {
        let asked = self.conn.get_selection_owner(selection);
        let owner = asked.ok()?.reply().ok()?.owner;
        (owner != NONE).then_some(owner)
    }

    fn is_owner(&self) -> bool {
        self.owner(self.selection) == Some(self.window)
    }

    /// What the server calls these names.
    fn called<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Option<Vec<u32>> {
        let asked: Vec<_> = names
            .into_iter()
            .map(|name| self.conn.intern_atom(false, name.as_bytes()))
            .collect();
        let atoms = asked.into_iter();
        atoms
            .map(|asked| Some(asked.ok()?.reply().ok()?.atom))
            .collect()
    }

    /// The time by the clock of the server: it says when a property was changed, and nothing is added to this one.
    fn time(&self, until: Instant) -> Option<u32> {
        let (window, name) = (self.window, self.atoms.TIMESTAMP);
        let mode = PropMode::APPEND;
        self.conn
            .change_property8(mode, window, name, AtomEnum::STRING, &[])
            .ok()?;
        self.conn.flush().ok()?;
        loop {
            if let Event::PropertyNotify(event) = self.hear(until)? {
                return Some(event.time);
            }
        }
    }

    /// Takes the selection for what is offered, unless it is later than `until`: nobody is told of it any more then.
    fn take(self, offer: Offer, until: Instant) -> Option<Owner> {
        let mut types = self.called(offer.0.iter().map(|(name, _)| *name))?;
        let atoms = self.atoms;
        types.extend([
            atoms.TARGETS,
            atoms.MULTIPLE,
            atoms.TIMESTAMP,
            atoms.SAVE_TARGETS,
        ]);
        let time = self.time(until)?;
        let (window, selection) = (self.window, self.selection);
        self.conn
            .set_selection_owner(window, selection, time)
            .ok()?;
        self.is_owner().then(|| Owner {
            board: self,
            offer,
            types,
            time: [time],
            since: Instant::now(),
        })
    }

    /// What the server says next. The connection is nobody else's, so nobody misses it.
    fn hear(&self, until: Instant) -> Option<Event> {
        loop {
            if let Some(event) = self.conn.poll_for_event().ok()? {
                return Some(event);
            }
            selection::ready(&self.conn, PollFlags::IN, until)?;
        }
    }

    /// Those of the `known` forms that the owner says by `until` it has, and what the server calls them.
    fn forms(&self, known: &[&'static str], until: Instant) -> Option<Vec<(&'static str, u32)>> {
        let known = known.iter().copied();
        let atoms = self.called(known.clone())?;
        let has = self.get(self.atoms.TARGETS, MOST, until)?;
        let has = |atom: u32| has.chunks_exact(4).any(|one| one == atom.to_ne_bytes());
        let forms = known.zip(atoms);
        Some(forms.filter(|(_, atom)| has(*atom)).collect())
    }

    /// Asks the owner for one form of what it has: whole, no longer than `most` bytes, and by `until`.
    fn get(&self, form: u32, most: usize, until: Instant) -> Option<Vec<u8>> {
        let (conn, selection) = (&self.conn, self.selection);
        conn.convert_selection(self.window, selection, form, selection, CURRENT_TIME)
            .ok()?;
        conn.flush().ok()?;
        loop {
            if let Event::SelectionNotify(answer) = self.hear(until)?
                && answer.target == form
            {
                if answer.property == NONE {
                    return None;
                }
                break;
            }
        }
        // It lies in a property of the window. What is too long for one comes in parts: each time the last is taken
        // away the next is put there, and an empty one is the end.
        let (mut whole, mut parts) = (Vec::new(), false);
        loop {
            let any = AtomEnum::ANY;
            let part = conn.get_property(true, self.window, selection, any, 0, most as u32 / 4);
            let part = part.ok()?.reply().ok()?;
            if part.bytes_after > 0 || whole.len() + part.value.len() > most {
                return None;
            }
            // It says that it is there, and the server had no room for it.
            if part.type_ == NONE {
                return None;
            }
            if part.type_ == self.atoms.INCR && !parts {
                parts = true;
            } else if !parts {
                return Some(part.value);
            } else if part.value.is_empty() {
                return Some(whole);
            } else {
                whole.extend(part.value);
            }
            loop {
                if let Event::PropertyNotify(event) = self.hear(until)?
                    && event.atom == selection
                    && event.state == Property::NEW_VALUE
                {
                    break;
                }
            }
        }
    }
}

/// What is too long for one answer, on its way to somebody who asked for it. That one takes each part away from its window,
/// and the next is put there. An empty one is the end.
struct Long<'a> {
    window: u32,
    property: u32,
    form: u32,
    rest: &'a [u8],
}

/// What was copied here, and the board it is given out on.
struct Owner {
    board: Board,
    offer: Offer,
    /// The forms of it in their order, and then what else can be asked.
    types: Vec<u32>,
    /// When it was taken, by the clock of the server and by that of this program.
    time: [u32; 1],
    since: Instant,
}

impl Owner {
    /// What somebody who asks for `target` is given.
    fn form(&self, target: u32) -> Option<Form<'_>> {
        let atoms = &self.board.atoms;
        let at = self.types.iter().position(|atom| *atom == target)?;
        match self.offer.0.get(at) {
            Some((_, bytes)) => Some((target, 8, bytes)),
            None if target == atoms.TARGETS => {
                let types = bytemuck::cast_slice(&self.types);
                Some((AtomEnum::ATOM.into(), 32, types))
            }
            None if target == atoms.TIMESTAMP => {
                let time = bytemuck::cast_slice(&self.time);
                Some((AtomEnum::INTEGER.into(), 32, time))
            }
            // It is there to say that this program asks to have it kept, and nothing is done for it.
            None if target == atoms.SAVE_TARGETS => Some((atoms.NULL, 32, &[])),
            None => None,
        }
    }

    /// Answers whoever asks for one form.
    fn answer_one<'a>(&'a self, asked: &SelectionRequestEvent, long: &mut Vec<Long<'a>>) {
        let conn = &self.board.conn;
        let form = self.form(asked.target);
        // The server tells how long a request may be: 16 MB is what X.Org takes.
        let most = conn.maximum_request_bytes().saturating_sub(64);
        let Some((form, _, rest)) = form.filter(|(_, _, bytes)| bytes.len() > most) else {
            return gives::answer(conn, asked, form);
        };
        let (window, property) = (asked.requestor, gives::place(asked));
        self.hear_of(
            window,
            EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY,
        );
        long.retain(|one| (one.window, one.property) != (window, property));
        long.push(Long {
            window,
            property,
            form,
            rest,
        });
        // How long it is at least, for whoever makes room for it.
        let size = [u32::try_from(rest.len()).unwrap_or(u32::MAX)];
        let size = bytemuck::cast_slice(&size);
        gives::answer(conn, asked, Some((self.board.atoms.INCR, 32, size)));
    }

    /// Has the server tell what becomes of a window of somebody else.
    fn hear_of(&self, window: u32, what: EventMask) {
        let what = ChangeWindowAttributesAux::new().event_mask(what);
        let _ = self.board.conn.change_window_attributes(window, &what);
    }

    /// Somebody took away what was in a property: the next part, if it is one that has parts.
    fn go_on(&self, taken: &PropertyNotifyEvent, long: &mut Vec<Long<'_>>) {
        let mut each = long.iter();
        let this = |one: &Long<'_>| (one.window, one.property) == (taken.window, taken.atom);
        let Some(at) = each.position(this) else {
            return;
        };
        let one = &mut long[at];
        let (part, rest) = one.rest.split_at(one.rest.len().min(PART));
        one.rest = rest;
        let form = (one.form, 8, part);
        if !gives::put(&self.board.conn, one.window, one.property, form) || part.is_empty() {
            long.swap_remove(at);
            if long.iter().all(|one| one.window != taken.window) {
                self.hear_of(taken.window, EventMask::NO_EVENT);
            }
        }
    }

    /// Answers whoever asks for many forms at once. The property that was named with the question has them, and for each
    /// the property it is to be put into. It has [`NONE`] in the place of those that are not there.
    fn answer_each(&self, asked: &SelectionRequestEvent) {
        let conn = &self.board.conn;
        let (from, most) = (asked.requestor, 2 * AT_ONCE);
        let list = conn.get_property(false, from, asked.property, AtomEnum::ANY, 0, most);
        let list = list.ok().and_then(|list| list.reply().ok());
        let list = list.filter(|list| list.bytes_after == 0);
        let named = list.and_then(|list| Some((list.type_, list.value32()?.collect::<Vec<_>>())));
        let Some((kind, mut list)) = named.filter(|_| asked.property != NONE) else {
            return gives::answer(conn, asked, None);
        };
        for one in list.chunks_exact_mut(2) {
            let form = self.form(one[0]).filter(|_| one[1] != NONE);
            if !form.is_some_and(|form| gives::put(conn, from, one[1], form)) {
                one[0] = NONE;
            }
        }
        gives::answer(conn, asked, Some((kind, 32, bytemuck::cast_slice(&list))));
    }

    /// Answers whoever asks, until something else was copied. The other end of `held` is gone once the program may end:
    /// it is `told` then when nobody has to be waited for any more.
    fn answer(&self, mut held: Option<PipeReader>, told: &Sender<()>) {
        let conn = &self.board.conn;
        let (mut heard, mut over) = (None, None);
        let mut long = Vec::new();
        loop {
            match conn.poll_for_event() {
                Ok(Some(event)) => {
                    match event {
                        Event::SelectionClear(_) => {
                            // Whoever asked before that has its answer only once the server read it, and it reads
                            // nothing more of one that hung up.
                            let _ = conn.sync();
                            over = Some(Instant::now() + RESTS);
                        }
                        Event::PropertyNotify(taken) if taken.state == Property::DELETE => {
                            self.go_on(&taken, &mut long);
                        }
                        Event::DestroyNotify(gone) => {
                            long.retain(|one| one.window != gone.window);
                        }
                        // The one that keeps it has it, or does not want it.
                        Event::SelectionNotify(_) => _ = told.send(()),
                        Event::SelectionRequest(asked)
                            if asked.target == self.board.atoms.MULTIPLE =>
                        {
                            self.answer_each(&asked);
                        }
                        Event::SelectionRequest(asked) => self.answer_one(&asked, &mut long),
                        _ => {}
                    }
                    continue;
                }
                Ok(None) => {}
                Err(_) => return,
            }
            if conn.flush().is_err() || over.is_some() && long.is_empty() {
                return;
            }
            let next: Option<Instant> = over.or(heard);
            let left = next.map(|at| at.saturating_duration_since(Instant::now()));
            if left == Some(Duration::ZERO) {
                if over.is_some() {
                    return;
                }
                let _ = told.send(());
                heard = None;
                continue;
            }
            let left = left.and_then(|left| Timespec::try_from(left).ok());
            let mut files = vec![PollFd::new(conn, PollFlags::IN)];
            files.extend((held.as_ref()).map(|held| PollFd::new(held, PollFlags::IN)));
            let _ = poll(&mut files, left.as_ref());
            if files.get(1).is_some_and(|held| !held.revents().is_empty()) {
                held = None;
                heard = self.leave();
            }
        }
    }

    /// The program may end. Asks the one that keeps what was copied to take it, which tells when it did. Where there is none
    /// it says until when those are waited for that only listen.
    fn leave(&self) -> Option<Instant> {
        let Board {
            conn,
            atoms,
            window,
            ..
        } = &self.board;
        let (manager, save) = (atoms.CLIPBOARD_MANAGER, atoms.SAVE_TARGETS);
        if !self.board.is_owner() {
            return Some(Instant::now());
        }
        if self.board.owner(manager).is_none() {
            return Some(self.since + HEARS);
        }
        // It asks for the forms there are, takes them one after the other and then the selection, as of the time that is
        // said here: not from somebody who copied something since.
        let asked = conn.convert_selection(*window, manager, save, save, self.time[0]);
        asked.is_err().then(Instant::now)
    }
}

/// What was copied here last, for as long as the program goes on.
struct Last {
    number: u64,
    /// Somebody who copied something hangs up here as the program ends.
    held: PipeWriter,
    /// Nobody has to be waited for any more. The other end is gone once something else was copied.
    told: Receiver<()>,
}

/// It is here, whichever thread copied it.
static LAST: Mutex<Option<Last>> = Mutex::new(None);

/// The number of what a thread copied last. A program that never had a window ends with the thread that copied.
struct Mine(Cell<u64>);

thread_local! {
    static MINE: Mine = const { Mine(Cell::new(0)) };
}

impl Drop for Mine {
    fn drop(&mut self) {
        leave(Some(self.0.get()));
    }
}

/// The program ends. What was copied last is given to whoever keeps it on this desktop, and that is waited for, though not
/// for long; with a `number`, only if it is that one.
pub(in crate::host) fn leave(number: Option<u64>) {
    let last = {
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        last.take_if(|last| number.is_none_or(|number| last.number == number))
    };
    if let Some(Last { held, told, .. }) = last {
        drop(held);
        let _ = told.recv_timeout(KEEPS);
    }
}

/// Whether there is a server that can be reached.
pub(in crate::host) fn is_there() -> bool {
    Board::open(Which::Copied).is_some()
}

/// Whether the owner says by `until` that it has one of these forms.
pub(in crate::host) fn has(forms: &[&'static str], until: Instant) -> Option<bool> {
    let board = Board::open(Which::Copied)?;
    board.owner(board.selection)?;
    Some(!board.forms(forms, until)?.is_empty())
}

/// The picture on the clipboard, had by `until`.
pub(in crate::host) fn read_image(until: Instant) -> Option<Vec<u8>> {
    let board = Board::open(Which::Copied)?;
    board.owner(board.selection)?;
    let form = board.called([selection::IMAGE])?;
    board.get(*form.first()?, LONGEST, until)
}

/// The files on the clipboard, had by `until`.
pub(in crate::host) fn read_files(until: Instant) -> Option<Files> {
    let board = Board::open(Which::Copied)?;
    let owner = board.owner(board.selection)?;
    let forms = board.forms(&selection::FILES, until)?;
    let files = selection::files(|name| {
        let (_, atom) = forms.iter().find(|(known, _)| *known == name)?;
        board.get(*atom, MOST, until)
    })?;
    // What somebody else copied meanwhile says nothing of these files.
    (board.owner(board.selection)? == owner).then_some(files)
}

/// The text there is, had by `until`.
pub(in crate::host) fn read(which: Which, until: Instant) -> Option<String> {
    let board = Board::open(which)?;
    board.owner(board.selection)?;
    // The name every program knows goes first: one that is asked for another may not answer at all.
    let mut names = TEXT;
    names.sort_by_key(|name| *name != "UTF8_STRING");
    let mut forms = board.called(names)?.into_iter();
    // Some give what they have by whatever name it is asked for.
    let text = forms.find_map(|form| String::from_utf8(board.get(form, LONGEST, until)?).ok());
    text.or_else(|| {
        // An old program has only this one, where each byte is a letter of Latin-1. One that says it has something else
        // may give that by this name too, and a picture is no text.
        let said = board.forms(&["STRING"], until);
        if said.is_some_and(|forms| forms.is_empty()) {
            return None;
        }
        let text = board.get(AtomEnum::STRING.into(), LONGEST, until)?;
        Some(text.into_iter().map(char::from).collect())
    })
}

/// Copies something, or says that it is selected. Returns whether the server took it by `until`.
pub(in crate::host) fn write(which: Which, offer: Offer, until: Instant) -> bool {
    static COPIES: AtomicU64 = AtomicU64::new(1);
    let (tell, told) = channel();
    // What is only selected is kept by nobody.
    let ends = (which == Which::Copied).then(pipe);
    let Ok(ends) = ends.transpose() else {
        return false;
    };
    let (ends, held) = ends.unzip();
    let gives = std::thread::Builder::new().name("xen clipboard".into());
    let gives = gives.spawn(move || {
        let owner = Board::open(which).and_then(|board| board.take(offer, until));
        if let Some(owner) = owner {
            let _ = tell.send(());
            owner.answer(ends, &tell);
        }
    });
    let left = until.saturating_duration_since(Instant::now());
    if gives.is_err() || told.recv_timeout(left).is_err() {
        return false;
    }
    if let Some(held) = held {
        let number = COPIES.fetch_add(1, Relaxed);
        let last = Last { number, held, told };
        *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some(last);
        let _ = MINE.try_with(|mine| mine.0.set(number));
    }
    true
}
