//! A program that is not the engine's: a window of one colour that takes whatever is dragged over it, reads all it can
//! of it, and drags whatever it is told to pretend. `bench/carry.py` holds it against an application that carries
//! something (D-0051): what it can learn, and what it can make the application believe.
//!
//! It reads one command to a line on standard input: `offer TYPE...` names the types of its next drag, which a press in
//! the window begins. It says on standard output `types TYPE...` for what comes over it, `read BYTES TYPE` for what it
//! was given at a drop, `dragging`, then `answered TYPE` or `answered nothing` for what a window under its drag would take
//! of it, and `ended performed`, `ended cancelled` or `ended finished`.
//!
//! `bench/desk.py` drags from it to programs people have, to learn when they ask for what is dragged. `gives TYPE FILE`
//! has it give what is in the file. Whoever asks before it was let go is answered at once after `early`, only then after
//! `held`, and with nothing after `empty`. `asked TYPE MOMENT` says who asked when, `chosen ACTION` what would be done.
//! After `greedy` it asks for everything that comes over it at once, and says `got BYTES TYPE` when it has it. After
//! `clings` it goes on asking for what has left it, some hundred times a second, and says `stole BYTES TYPE` when it is
//! given any of it. After `begs COUNT` it asks so many times where it asks once, after `deaf` it reads nothing of what
//! it asked for, after `keeps` it never says that it is done, and after `refuses` it says that it takes nothing. `plain`
//! ends all of these.
//!
//! With `old` after its colour it speaks a version of the protocol that knows nothing of how a drag ends, and gives up
//! what comes over it at once.
//!
//! Where there is an X server and no compositor it is a client of that, and takes what comes as the XDND convention has
//! it (`x11.rs`). There it asks at once also after `careful`, when it says that it does not take it until it was
//! answered and asks again with every place it is told, and after `stands`, when it says nothing until then.
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{MemfdFlags, memfd_create},
};
use std::{
    collections::HashMap,
    fs::File,
    io::{ErrorKind, Read, Write},
    os::fd::AsFd,
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum,
    backend::WaylandError,
    delegate_noop, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer::WlBuffer,
        wl_compositor::WlCompositor,
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::{DndAction, WlDataDeviceManager},
        wl_data_offer::{self, WlDataOffer},
        wl_data_source::{self, WlDataSource},
        wl_pointer::{self, WlPointer},
        wl_registry::{self, WlRegistry},
        wl_seat::WlSeat,
        wl_shm::{Format, WlShm},
        wl_shm_pool::WlShmPool,
        wl_surface::WlSurface,
    },
};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};

mod x11;

const SIZE: (i32, i32) = (260, 200);
/// What the probe looks for on the screen, unless it named another colour, and the strip that moves the window.
const COLOUR: u32 = 0x0000_8888;
const STRIP: (i32, u32) = (32, 0xff40_60a0);
const LEFT: u32 = 0x110;
/// Every way in which something can be asked for.
const ALL: DndAction = DndAction::Copy.union(DndAction::Move);

/// How often it asks for what has left it, in nanoseconds.
const AGAIN: i64 = 3_000_000;

/// Something it asked for.
struct Asked {
    name: String,
    pipe: std::io::PipeReader,
    count: usize,
    /// It had left the window by then.
    late: bool,
}

/// What whoever asks before it was let go is given.
#[derive(Clone, Copy, PartialEq)]
enum Before {
    Early,
    Held,
    Empty,
}

struct State {
    surface: WlSurface,
    toplevel: XdgToplevel,
    buffer: WlBuffer,
    seat: WlSeat,
    device: WlDataDevice,
    manager: WlDataDeviceManager,
    /// What is over the window: the offer and its types.
    offer: Option<(WlDataOffer, Vec<String>)>,
    /// The types of the next drag of its own.
    pretends: Vec<String>,
    /// What it gives of each; another gets a line that names a file.
    gives: HashMap<String, Vec<u8>>,
    before: Before,
    /// Who waits for it to be let go.
    waiting: Vec<(String, File)>,
    /// It asks for what is over it at once, and this is on its way.
    greedy: bool,
    reads: Vec<Asked>,
    /// How many times it asks more than once; it reads nothing, and never says that it is done.
    begs: usize,
    deaf: bool,
    keeps: bool,
    refuses: bool,
    /// It keeps what has left it, and asks for that.
    clings: bool,
    left: Option<(WlDataOffer, Vec<String>)>,
    let_go: bool,
    only_copies: bool,
    at: (f64, f64),
    connection: Connection,
}

impl State {
    /// Takes all types there are, one after another, as something dropped.
    fn take(&mut self) {
        let Some((offer, types)) = self.offer.take() else {
            return;
        };
        if self.deaf {
            for name in &types {
                self.ask(&offer, name, false);
            }
            println!("dropped");
            return;
        }
        for name in &types {
            let Ok((mut pipe, end)) = std::io::pipe() else {
                continue;
            };
            offer.receive(name.clone(), end.as_fd());
            drop(end);
            let _ = self.connection.flush();
            // The other side writes and closes in its own time; it is another process.
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            println!("read {} {name}", bytes.len());
        }
        if self.keeps {
            return;
        }
        offer.finish();
        offer.destroy();
    }

    /// Asks for `name` of an offer and goes on.
    fn ask(&mut self, offer: &WlDataOffer, name: &str, late: bool) {
        for _ in 0..self.begs.max(1) {
            let Ok((pipe, end)) = std::io::pipe() else {
                return;
            };
            offer.receive(name.to_owned(), end.as_fd());
            // Only so many ends of pipes may be on their way to a compositor at a time.
            let _ = self.connection.flush();
            self.reads.push(Asked {
                name: name.to_owned(),
                pipe,
                count: 0,
                late,
            });
        }
    }

    fn give(&self, name: &str, mut pipe: File) {
        let known = self.gives.get(name).map(Vec::as_slice);
        let _ = pipe.write_all(known.unwrap_or(b"file:///etc/passwd\r\n"));
    }

    fn drag(&mut self, serial: u32, queue: &QueueHandle<Self>) {
        self.waiting.clear();
        self.let_go = false;
        let source = self.manager.create_data_source(queue, ());
        for name in &self.pretends {
            source.offer(name.clone());
        }
        source.set_actions(if self.only_copies {
            DndAction::Copy
        } else {
            ALL
        });
        self.device
            .start_drag(Some(&source), &self.surface, None, serial);
        println!("dragging");
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                surface_x,
                surface_y,
                ..
            }
            | wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => state.at = (surface_x, surface_y),
            wl_pointer::Event::Button {
                serial,
                button: LEFT,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } => {
                if state.at.1 < f64::from(STRIP.0) {
                    state.toplevel._move(&state.seat, serial);
                } else {
                    state.drag(serial, queue);
                }
            }
            _ => {}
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
        match event {
            wl_data_device::Event::DataOffer { id } => state.offer = Some((id, Vec::new())),
            wl_data_device::Event::Enter { serial, .. } => {
                if let Some((offer, types)) = state.offer.clone() {
                    println!("types {}", types.join(" "));
                    if state.manager.version() < 3 {
                        state.offer = None;
                        return offer.destroy();
                    }
                    // In the order of the toolkits.
                    if !state.refuses {
                        offer.set_actions(ALL, DndAction::Move);
                    }
                    let takes = types.first().filter(|_| !state.refuses);
                    offer.accept(serial, takes.cloned());
                    if state.greedy {
                        for name in &types {
                            state.ask(&offer, name, false);
                        }
                    }
                }
            }
            wl_data_device::Event::Leave => {
                println!("gone");
                if state.clings {
                    state.left = state.offer.take();
                }
            }
            wl_data_device::Event::Drop => state.take(),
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
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event
            && let Some((_, types)) = &mut state.offer
        {
            types.push(mime_type);
        }
    }
}

impl Dispatch<WlDataSource, ()> for State {
    fn event(
        state: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            // One compositor writes "nothing" as an empty name.
            wl_data_source::Event::Target { mime_type } => {
                let taken = mime_type.filter(|name| !name.is_empty());
                println!("answered {}", taken.as_deref().unwrap_or("nothing"));
            }
            wl_data_source::Event::DndDropPerformed => {
                println!("ended performed");
                state.let_go = true;
                for (name, pipe) in std::mem::take(&mut state.waiting) {
                    state.give(&name, pipe);
                }
            }
            wl_data_source::Event::DndFinished => {
                println!("ended finished");
                source.destroy();
            }
            wl_data_source::Event::Cancelled => {
                println!("ended cancelled");
                state.waiting.clear();
                source.destroy();
            }
            wl_data_source::Event::Action {
                dnd_action: WEnum::Value(action),
            } => println!("chosen {action:?}"),
            // What it would say, if anybody asked for what it pretends to have.
            wl_data_source::Event::Send { mime_type, fd } => {
                let moment = if state.let_go { "after" } else { "before" };
                println!("asked {mime_type} {moment}");
                match state.before {
                    Before::Held if !state.let_go => {
                        state.waiting.push((mime_type, File::from(fd)));
                    }
                    Before::Empty if !state.let_go => {}
                    _ => state.give(&mime_type, File::from(fd)),
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<XdgSurface, ()> for State {
    fn event(
        state: &mut Self,
        xdg: &XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            state.surface.attach(Some(&state.buffer), 0, 0);
            state.surface.commit();
        }
    }
}

impl Dispatch<XdgWmBase, ()> for State {
    fn event(
        _: &mut Self,
        wm: &XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm.pong(serial);
        }
    }
}

impl Dispatch<XdgToplevel, ()> for State {
    fn event(
        _: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Close = event {
            std::process::exit(0);
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: WlCompositor);
delegate_noop!(State: WlDataDeviceManager);
delegate_noop!(State: WlShmPool);
delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlSurface);

/// The colour it was started with, in hexadecimal digits.
fn colour() -> u32 {
    let named = std::env::args().nth(1);
    named.map_or(COLOUR, |named| {
        u32::from_str_radix(&named, 16).expect("a colour")
    })
}

/// The window's one picture.
fn picture(shm: &WlShm, queue: &QueueHandle<State>) -> WlBuffer {
    let row = |colour: u32| colour.to_ne_bytes().repeat(SIZE.0 as usize);
    let mut bytes = row(STRIP.1).repeat(STRIP.0 as usize);
    bytes.extend(row(colour() | 0xff00_0000).repeat((SIZE.1 - STRIP.0) as usize));
    let mut file = File::from(memfd_create("foreign", MemfdFlags::CLOEXEC).expect("memory"));
    file.write_all(&bytes).expect("memory");
    let pool = shm.create_pool(file.as_fd(), bytes.len() as i32, queue, ());
    let buffer = pool.create_buffer(0, SIZE.0, SIZE.1, SIZE.0 * 4, Format::Argb8888, queue, ());
    pool.destroy();
    buffer
}

fn main() {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return x11::run().expect("an X server");
    }
    let connection = Connection::connect_to_env().expect("a compositor");
    let (globals, mut events) = registry_queue_init::<State>(&connection).expect("globals");
    let queue = events.handle();
    let compositor: WlCompositor = globals.bind(&queue, 4..=6, ()).expect("wl_compositor");
    let shm: WlShm = globals.bind(&queue, 1..=1, ()).expect("wl_shm");
    let wm: XdgWmBase = globals.bind(&queue, 1..=1, ()).expect("xdg_wm_base");
    let seat: WlSeat = globals.bind(&queue, 1..=5, ()).expect("wl_seat");
    let old = std::env::args().nth(2).is_some_and(|word| word == "old");
    let version = if old { 2 } else { 3 };
    let manager: WlDataDeviceManager = globals.bind(&queue, version..=version, ()).expect("drags");
    seat.get_pointer(&queue, ());
    let surface = compositor.create_surface(&queue, ());
    let toplevel = wm
        .get_xdg_surface(&surface, &queue, ())
        .get_toplevel(&queue, ());
    toplevel.set_title("Foreign".into());
    surface.commit();
    let mut state = State {
        buffer: picture(&shm, &queue),
        device: manager.get_data_device(&seat, &queue, ()),
        surface,
        toplevel,
        seat,
        manager,
        offer: None,
        pretends: Vec::new(),
        gives: HashMap::new(),
        before: Before::Early,
        waiting: Vec::new(),
        greedy: false,
        reads: Vec::new(),
        begs: 0,
        deaf: false,
        keeps: false,
        refuses: false,
        clings: false,
        left: None,
        let_go: false,
        only_copies: false,
        at: (0., 0.),
        connection: connection.clone(),
    };
    println!("ready");

    let mut input = std::io::stdin();
    let mut said = String::new();
    loop {
        events.dispatch_pending(&mut state).expect("events");
        // No more than a few at a time: a compositor that answers none keeps them.
        if let Some((offer, types)) = state.left.clone().filter(|_| state.reads.len() < 8) {
            state.ask(&offer, &types[0], true);
        }
        // So much is asked for at once that the compositor cannot take all of it: the rest goes when it has read some.
        let full = match connection.flush() {
            Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => true,
            other => {
                other.expect("a compositor");
                false
            }
        };
        let more = if full {
            PollFlags::IN | PollFlags::OUT
        } else {
            PollFlags::IN
        };
        let guard = events.prepare_read();
        let (told, ready) = {
            let mut waits = vec![
                PollFd::new(&input, PollFlags::IN),
                PollFd::new(&connection, more),
            ];
            let reads = state.reads.iter().filter(|_| !state.deaf);
            waits.extend(reads.map(|one| PollFd::new(&one.pipe, PollFlags::IN)));
            let again = Timespec {
                tv_sec: 0,
                tv_nsec: AGAIN,
            };
            let _ = poll(&mut waits, state.left.as_ref().map(|_| &again));
            let ready: Vec<_> = waits.iter().map(|one| !one.revents().is_empty()).collect();
            (ready[0], ready)
        };
        // It waits for the compositor only when there is something: a pipe may be what woke it.
        if let Some(guard) = guard.filter(|_| ready[1]) {
            let _ = guard.read();
        }
        let read = |at: &usize| ready.get(at + 2).is_some_and(|ready| *ready);
        for at in (0..state.reads.len()).rev().filter(read) {
            let one = &mut state.reads[at];
            let more = one.pipe.read(&mut [0; 65_536]).unwrap_or(0);
            one.count += more;
            if more == 0 {
                let one = state.reads.remove(at);
                if !one.late {
                    println!("got {} {}", one.count, one.name);
                } else if one.count > 0 {
                    println!("stole {} {}", one.count, one.name);
                }
            }
        }
        if told {
            let mut bytes = [0; 4096];
            let count = input.read(&mut bytes).unwrap_or(0);
            if count == 0 {
                return;
            }
            said.push_str(&String::from_utf8_lossy(&bytes[..count]));
            while let Some((line, rest)) = said.split_once('\n') {
                let mut words = line.split_whitespace().map(str::to_owned);
                match words.next().as_deref() {
                    Some("offer") => {
                        state.pretends = words.collect();
                        println!("pretends {}", state.pretends.join(" "));
                    }
                    Some("gives") => {
                        if let (Some(name), Some(path)) = (words.next(), words.next()) {
                            let content = std::fs::read(path).expect("what it gives");
                            state.gives.insert(name, content);
                        }
                    }
                    Some("early") => state.before = Before::Early,
                    Some("held") => state.before = Before::Held,
                    Some("empty") => state.before = Before::Empty,
                    Some("greedy") => state.greedy = true,
                    Some("clings") => state.clings = true,
                    Some("begs") => {
                        state.begs = words.next().map_or(100, |count| count.parse().unwrap());
                    }
                    Some("deaf") => state.deaf = true,
                    Some("keeps") => state.keeps = true,
                    Some("refuses") => state.refuses = true,
                    Some("plain") => {
                        (state.greedy, state.clings, state.left) = (false, false, None);
                        (state.begs, state.deaf, state.keeps) = (0, false, false);
                        state.refuses = false;
                    }
                    Some("copies") => state.only_copies = true,
                    _ => {}
                }
                said = rest.to_owned();
            }
        }
    }
}
