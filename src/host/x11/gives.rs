//! What other programs are given of what the application carries on X11 (D-0055): the side of the source in the XDND
//! convention, version 5.
//!
//! The source finds the window under the pointer itself, asks it with every place whether it would take what is
//! carried, and tells it when it is let go. What it holds is then asked of it as a selection. A window of its own that
//! is never seen stands for it: that has the selection, and what others say of the drag is said to it.
//!
//! The selection is taken while the pointer is still over a window of the program. A server inside another system
//! passes that on, and the system may take the window that is under the pointer then for the one it is carried from:
//! if that is another program's, the pointer goes there, and the server says that every button came up.
use super::{Atoms, State, files::VERSION};
use crate::host::{port, unix::Forms};
use std::sync::Arc;
use x11rb::{
    COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, NONE,
    connection::{Connection as _, RequestConnection as _},
    protocol::{
        Event,
        xproto::{
            AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, MapState,
            PropMode, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent,
            WindowClass,
        },
    },
    wrapper::ConnectionExt as _,
    xcb_ffi::XCBConnection,
};

/// The first version in which a target answers as it does now.
const OLDEST: u32 = 3;
/// How far down a window is looked for that hears of drags. A window manager puts one into a window of its own, or into
/// a few.
const DEEP: usize = 8;
/// How many questions may wait for it to be let go. A program made with GTK 3 asks one more with every step of the
/// pointer until it is answered, and believes the first answer: nobody is answered with nothing before.
const WAITING: usize = 4096;

/// A window that hears of drags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Aware {
    window: u32,
    /// The window that listens in its place, or itself.
    to: u32,
    version: u32,
}

/// The window the pointer is over, and what it was asked.
struct Over {
    aware: Aware,
    /// The place it was told last, which it has not answered yet while this `waits`.
    told: Option<(i32, i32)>,
    waits: bool,
    takes: bool,
    /// It was answered something it asked for, and not asked since whether it takes it.
    read: bool,
}

/// What other programs are given, and the one the pointer is over.
pub(super) struct Gives {
    conn: Arc<XCBConnection>,
    atoms: Atoms,
    root: u32,
    /// The part of a window's number that tells the windows of one program apart.
    own_part: u32,
    forms: Forms,
    /// Whoever the pointer is over is answered at once: the application has it so, or it was let go there.
    open: bool,
    /// The window that stands for it, and the types it can be asked for by.
    source: u32,
    types: Vec<(u32, &'static str)>,
    /// Whether other programs hear of it.
    offered: bool,
    /// The windows that were looked at, and whether they hear of drags.
    known: Vec<(u32, Option<Aware>)>,
    over: Option<Over>,
    /// The place the pointer is at, and when it came there.
    at: (i32, i32),
    time: u32,
    /// Who asked before it was let go, and is over there.
    waiting: Vec<SelectionRequestEvent>,
}

/// What a program that was told something said about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Heard {
    /// Nothing that ends it.
    Nothing,
    /// It has read what it wants.
    Finished,
}

impl Gives {
    pub(super) fn new(state: &State, gives: Arc<port::Gives>) -> Option<Self> {
        let conn = &state.conn;
        let forms = Forms::new(gives.clone());
        let names: Vec<_> = forms.names().collect();
        let asked: Vec<_> = names
            .iter()
            .map(|name| conn.intern_atom(false, name.as_bytes()))
            .collect();
        let atoms = asked
            .into_iter()
            .map(|asked| Some(asked.ok()?.reply().ok()?.atom));
        let atoms: Vec<u32> = atoms.collect::<Option<_>>()?;
        let source = conn.generate_id().ok()?;
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            source,
            state.root.root,
            -1,
            -1,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            COPY_FROM_PARENT,
            &CreateWindowAux::new().override_redirect(1),
        )
        .ok()?;
        conn.change_property32(
            PropMode::REPLACE,
            source,
            state.atoms.XdndTypeList,
            AtomEnum::ATOM,
            &atoms,
        )
        .ok()?;
        Some(Self {
            conn: conn.clone(),
            atoms: state.atoms,
            root: state.root.root,
            own_part: state.conn.setup().resource_id_mask,
            open: gives.early,
            forms,
            source,
            types: atoms.into_iter().zip(names).collect(),
            offered: false,
            known: Vec::new(),
            over: None,
            at: (0, 0),
            time: 0,
            waiting: Vec::new(),
        })
    }

    /// Whether this window of the program stands for it.
    pub(super) fn is(&self, window: u32) -> bool {
        self.source == window
    }

    /// Has other programs hear of it from now on, if they do not yet. `time` is that of the last thing the person did.
    pub(super) fn offer(&mut self, time: u32) {
        if !std::mem::replace(&mut self.offered, true) {
            let named = self.atoms.XdndSelection;
            let _ = self.conn.set_selection_owner(self.source, named, time);
            let _ = self.conn.flush();
        }
    }

    /// The first number a property of a window has.
    fn property(&self, window: u32, name: u32, kind: AtomEnum) -> Option<u32> {
        let asked = self.conn.get_property(false, window, name, kind, 0, 1);
        let reply = asked.ok()?.reply().ok()?;
        reply.value32()?.next()
    }

    fn aware(&mut self, window: u32) -> Option<Aware> {
        if let Some((_, known)) = self.known.iter().find(|(known, _)| *known == window) {
            return *known;
        }
        // One that was left behind by a program that ended names a window that is gone, or somebody else's.
        let proxy = |window| self.property(window, self.atoms.XdndProxy, AtomEnum::WINDOW);
        let to = proxy(window).filter(|to| proxy(*to) == Some(*to));
        let to = to.unwrap_or(window);
        let version = self.property(to, self.atoms.XdndAware, AtomEnum::ATOM);
        let aware = version.filter(|version| *version >= OLDEST);
        let aware = aware.map(|version| Aware {
            window,
            to,
            version: version.min(VERSION),
        });
        self.known.push((window, aware));
        aware
    }

    /// The window where the pointer is that hears of drags, looked for from the screen down.
    fn under(&mut self) -> Option<Aware> {
        let (x, y) = (self.at.0 as i16, self.at.1 as i16);
        let mut window = self.root;
        for _ in 0..DEEP {
            let asked = self.conn.translate_coordinates(self.root, window, x, y);
            window = asked.ok()?.reply().ok()?.child;
            if window == NONE {
                break;
            }
            if let Some(aware) = self.aware(window) {
                return Some(aware);
            }
        }
        None
    }

    fn say(&self, aware: &Aware, kind: u32, data: [u32; 4]) {
        let data = [self.source, data[0], data[1], data[2], data[3]];
        let message = ClientMessageEvent::new(32, aware.window, kind, data);
        let _ = self
            .conn
            .send_event(false, aware.to, EventMask::NO_EVENT, message);
    }

    /// The pointer is at this place of the screen, and over no window of the program.
    pub(super) fn follow(&mut self, at: (i32, i32), time: u32) {
        (self.at, self.time) = (at, time);
        if !self.offered {
            return;
        }
        let under = self.under();
        if self.over.as_ref().map(|over| over.aware) != under {
            self.leave();
            let Some(aware) = under else { return };
            let mut data = [aware.version << 24, NONE, NONE, NONE];
            data[0] |= u32::from(self.types.len() > 3);
            for (place, (atom, _)) in data[1..].iter_mut().zip(&self.types) {
                *place = *atom;
            }
            self.say(&aware, self.atoms.XdndEnter, data);
            self.over = Some(Over {
                aware,
                told: None,
                waits: false,
                takes: false,
                read: false,
            });
        }
        self.tell();
    }

    /// Says to the window under the pointer where that is, unless it knows or has yet to answer the last time.
    pub(super) fn tell(&mut self) {
        let at = self.at;
        let Some(over) = &mut self.over else { return };
        if over.waits || over.told == Some(at) {
            return;
        }
        (over.waits, over.told, over.read) = (true, Some(at), false);
        let aware = over.aware;
        let place = u32::from(at.0 as u16) << 16 | u32::from(at.1 as u16);
        self.say(
            &aware,
            self.atoms.XdndPosition,
            [0, place, self.time, self.atoms.XdndActionCopy],
        );
    }

    /// Whether the program under the pointer takes it, or has yet to say so.
    pub(super) fn may_be_taken(&self) -> bool {
        (self.over.as_ref()).is_some_and(|over| over.waits || over.takes)
    }

    /// The pointer is over that window no more, or nothing is carried any longer. Who asked there gets nothing.
    pub(super) fn leave(&mut self) {
        for asked in std::mem::take(&mut self.waiting) {
            self.answer(&asked, None);
        }
        if let Some(over) = self.over.take() {
            self.say(&over.aware, self.atoms.XdndLeave, [0; 4]);
        }
    }

    /// Forgets the window the pointer was last found over if that is on the screen no more.
    pub(super) fn check(&mut self) {
        let shown = |over: &Over| {
            let asked = self.conn.get_window_attributes(over.aware.window);
            let reply = asked.ok().and_then(|asked| asked.reply().ok());
            reply.is_some_and(|reply| reply.map_state == MapState::VIEWABLE)
        };
        if !self.over.as_ref().is_none_or(shown) {
            self.leave();
        }
    }

    /// It is let go where the pointer is. Returns whether the program there takes it; `None` while that has not said so
    /// of this place.
    ///
    /// Who asked there is answered from here on, before anything is said about taking it: some say nothing until they
    /// have read it, and some that they do not take it. Those are asked once more.
    pub(super) fn let_go(&mut self) -> Option<bool> {
        self.open = true;
        let mut most = self.most();
        for asked in std::mem::take(&mut self.waiting) {
            most -= self.asked(asked, most);
        }
        if let Some(over) = &mut self.over
            && over.read
            && !over.waits
            && !over.takes
        {
            over.told = None;
        }
        self.tell();
        let Some(over) = &self.over else {
            return Some(false);
        };
        if over.waits {
            return None;
        }
        let (takes, aware) = (over.takes, over.aware);
        if takes {
            self.say(&aware, self.atoms.XdndDrop, [0, self.time, 0, 0]);
        } else {
            self.leave();
        }
        Some(takes)
    }

    /// What other programs say to the window that stands for it.
    pub(super) fn hear(&mut self, event: &Event) -> Heard {
        match event {
            Event::ClientMessage(event) if event.format == 32 => {
                let data = event.data.as_data32();
                let Some(over) = &mut self.over else {
                    return Heard::Nothing;
                };
                // Nobody else has a word in it.
                if data[0] != over.aware.window {
                    return Heard::Nothing;
                }
                if event.type_ == self.atoms.XdndFinished {
                    return Heard::Finished;
                }
                if event.type_ == self.atoms.XdndStatus {
                    over.waits = false;
                    over.takes = data[1] & 1 != 0;
                }
            }
            Event::SelectionRequest(event) => {
                self.asked(*event, self.most());
            }
            _ => {}
        }
        Heard::Nothing
    }

    /// Whether this window is of the program the pointer is over.
    fn is_there(&self, window: u32) -> bool {
        let same = |one: u32| (one ^ window) & !self.own_part == 0;
        let over = self.over.as_ref();
        over.is_some_and(|over| same(over.aware.window) || same(over.aware.to))
    }

    /// How many bytes fit into one request to the server. What does not is not given.
    fn most(&self) -> usize {
        self.conn.maximum_request_bytes().saturating_sub(64)
    }

    /// A program asks for one of the types. It is given no more than `most` bytes; returns how many.
    fn asked(&mut self, event: SelectionRequestEvent, most: usize) -> usize {
        if event.target == self.atoms.TARGETS {
            // Anybody can read them on the window that stands for it.
            let types: Vec<u32> = self.types.iter().map(|(atom, _)| *atom).collect();
            let bytes = bytemuck::cast_slice(&types);
            self.answer(&event, Some((AtomEnum::ATOM.into(), 32, bytes)));
            return 0;
        }
        let known = self.types.iter().find(|(atom, _)| *atom == event.target);
        let Some(&(_, name)) = known.filter(|_| self.is_there(event.requestor)) else {
            self.answer(&event, None);
            return 0;
        };
        if !self.open {
            // One more than that is not answered at all: "nothing" would be the first answer it gets.
            if self.waiting.len() < WAITING {
                self.waiting.push(event);
            }
            return 0;
        }
        let bytes = self.forms.bytes(name);
        let bytes = bytes.filter(|bytes| bytes.len() <= most);
        self.answer(
            &event,
            bytes.as_deref().map(|bytes| (event.target, 8, bytes)),
        );
        if let Some(over) = &mut self.over {
            over.read = true;
        }
        bytes.map_or(0, |bytes| bytes.len())
    }

    fn answer(&self, event: &SelectionRequestEvent, given: Option<Form<'_>>) {
        answer(&self.conn, event, given);
    }
}

/// What is put into a property for whoever asked: its type, how many bits a number in it has, and its bytes.
pub(super) type Form<'a> = (u32, u8, &'a [u8]);

/// Puts it into a `property` of `window`. Returns whether the server had room for it.
pub(super) fn put(conn: &XCBConnection, window: u32, property: u32, form: Form<'_>) -> bool {
    let (kind, format, bytes) = form;
    let count = bytes.len() as u32 / (u32::from(format) / 8);
    let mode = PropMode::REPLACE;
    let asked = conn.change_property(mode, window, property, kind, format, count, bytes);
    asked.is_ok_and(|asked| asked.check().is_ok())
}

/// The property that somebody wants an answer in. One that is older than this names none.
pub(super) fn place(event: &SelectionRequestEvent) -> u32 {
    if event.property == NONE {
        event.target
    } else {
        event.property
    }
}

/// Puts a selection where it was asked for and says so, or that there is nothing.
pub(super) fn answer(conn: &XCBConnection, event: &SelectionRequestEvent, given: Option<Form<'_>>) {
    let property = place(event);
    let there = given.is_some_and(|form| put(conn, event.requestor, property, form));
    let done = SelectionNotifyEvent {
        response_type: SELECTION_NOTIFY_EVENT,
        sequence: 0,
        time: event.time,
        requestor: event.requestor,
        selection: event.selection,
        target: event.target,
        property: if there { property } else { NONE },
    };
    let _ = conn.send_event(false, event.requestor, EventMask::NO_EVENT, done);
}

impl Drop for Gives {
    fn drop(&mut self) {
        for asked in std::mem::take(&mut self.waiting) {
            self.answer(&asked, None);
        }
        // The selection goes with the window.
        let _ = self.conn.destroy_window(self.source);
    }
}
