//! The same program as a client of an X server: it takes what is dragged over it as the XDND convention has it. It
//! drags nothing itself.
use std::{collections::HashMap, io::Read, os::unix::net::UnixStream, time::Duration};
use x11rb::{
    COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, CURRENT_TIME, NONE,
    connection::Connection as _,
    protocol::{
        Event,
        xproto::{
            AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, CreateGCAux,
            CreateWindowAux, EventMask, PropMode, Rectangle, WindowClass,
        },
    },
    rust_connection::{DefaultStream, RustConnection},
    wrapper::ConnectionExt as _,
};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        WM_NAME,
        UTF8_STRING,
        _NET_WM_NAME,
        XdndAware,
        XdndEnter,
        XdndPosition,
        XdndStatus,
        XdndLeave,
        XdndDrop,
        XdndFinished,
        XdndSelection,
        XdndActionCopy,
        XdndTypeList,
    }
}

/// How it behaves, as it was told.
#[derive(Default)]
struct Ways {
    greedy: bool,
    clings: bool,
    keeps: bool,
    mute: bool,
    refuses: bool,
    /// It says no until it was answered, asks again with every place it is told until then, and believes the first
    /// answer it gets. So does every program that asks the way GTK 3 has it.
    careful: bool,
    /// It says nothing until it was answered.
    stands: bool,
}

struct Stranger {
    conn: RustConnection,
    atoms: Atoms,
    window: u32,
    ways: Ways,
    /// What is over it: the source, and the types there are of it by atom and name.
    source: u32,
    types: Vec<(u32, String)>,
    /// The types of what has left it.
    left: Vec<(u32, String)>,
    /// What was asked for: the property it comes in, its name, and when it was asked.
    asked: HashMap<u32, (String, When)>,
    /// Whether the first answer about what is over it held something, and whether it has yet to say what it does with it.
    first: Option<bool>,
    owes: bool,
    properties: u32,
}

#[derive(Clone, Copy, PartialEq)]
enum When {
    Early,
    Dropped,
    Late,
}

type Fails = Box<dyn std::error::Error>;

impl Stranger {
    fn name(&self, atom: u32) -> Result<String, Fails> {
        let name = self.conn.get_atom_name(atom)?.reply()?.name;
        Ok(String::from_utf8_lossy(&name).into_owned())
    }

    fn say(&self, kind: u32, data: [u32; 4]) -> Result<(), Fails> {
        let data = [self.window, data[0], data[1], data[2], data[3]];
        let message = ClientMessageEvent::new(32, self.source, kind, data);
        self.conn
            .send_event(false, self.source, EventMask::NO_EVENT, message)?;
        Ok(())
    }

    fn ask(&mut self, (atom, name): &(u32, String), when: When) -> Result<(), Fails> {
        self.properties += 1;
        let property = format!("FOREIGN_{}", self.properties % 1024);
        let property = self.conn.intern_atom(false, property.as_bytes())?;
        let property = property.reply()?.atom;
        self.conn.convert_selection(
            self.window,
            self.atoms.XdndSelection,
            *atom,
            property,
            CURRENT_TIME,
        )?;
        self.asked.insert(property, (name.clone(), when));
        Ok(())
    }

    /// The source answered one question. It has what it wants once all are answered that it asked at the drop.
    fn answered(&mut self, property: u32, target: u32) -> Result<(), Fails> {
        let (name, when, count) = if property == NONE {
            let named = self.name(target)?;
            let found = self.asked.iter().find(|(_, (name, _))| *name == named);
            let Some((property, (_, when))) = found.map(|(at, asked)| (*at, asked.clone())) else {
                return Ok(());
            };
            self.asked.remove(&property);
            (named, when, 0)
        } else {
            let Some((name, when)) = self.asked.remove(&property) else {
                return Ok(());
            };
            let read =
                self.conn
                    .get_property(true, self.window, property, AtomEnum::ANY, 0, 1 << 24)?;
            (name, when, read.reply()?.value.len())
        };
        if when == When::Early {
            let takes = *self.first.get_or_insert(count > 0);
            if self.owes {
                self.status(takes)?;
            }
        }
        match when {
            When::Early => println!("got {count} {name}"),
            When::Dropped => println!("read {count} {name}"),
            When::Late if count > 0 => println!("stole {count} {name}"),
            When::Late => {}
        }
        let waits = self.asked.values().any(|(_, when)| *when == When::Dropped);
        if when == When::Dropped && !waits && !self.ways.keeps {
            self.say(
                self.atoms.XdndFinished,
                [1, self.atoms.XdndActionCopy, 0, 0],
            )?;
        }
        Ok(())
    }

    /// Says whether it takes what is over it.
    fn status(&mut self, takes: bool) -> Result<(), Fails> {
        self.owes = false;
        let action = if takes {
            self.atoms.XdndActionCopy
        } else {
            NONE
        };
        self.say(self.atoms.XdndStatus, [u32::from(takes) | 2, 0, 0, action])
    }

    fn message(&mut self, event: &ClientMessageEvent) -> Result<(), Fails> {
        let data = event.data.as_data32();
        let atoms = self.atoms;
        if event.type_ == atoms.XdndEnter {
            self.source = data[0];
            let types = if data[1] & 1 == 0 {
                data[2..]
                    .iter()
                    .copied()
                    .filter(|atom| *atom != 0)
                    .collect()
            } else {
                let list = self.conn.get_property(
                    false,
                    self.source,
                    atoms.XdndTypeList,
                    AtomEnum::ATOM,
                    0,
                    1024,
                )?;
                list.reply()?
                    .value32()
                    .map_or(Vec::new(), Iterator::collect)
            };
            let names: Result<Vec<_>, _> = types.iter().map(|atom| self.name(*atom)).collect();
            self.types = types.into_iter().zip(names?).collect();
            let names: Vec<_> = self.types.iter().map(|(_, name)| name.as_str()).collect();
            println!("types {}", names.join(" "));
            (self.first, self.owes) = (None, false);
            if self.ways.greedy || self.ways.careful || self.ways.stands {
                for one in self.types.clone() {
                    self.ask(&one, When::Early)?;
                }
            }
        } else if event.type_ == atoms.XdndPosition && !self.ways.mute {
            let asks = self.ways.careful || self.ways.stands;
            if self.ways.stands && self.first.is_none() {
                self.owes = true;
            } else {
                self.status(!self.ways.refuses && (!asks || self.first == Some(true)))?;
            }
            if self.ways.careful
                && self.first.is_none()
                && let Some(one) = self.types.first().cloned()
            {
                self.ask(&one, When::Early)?;
            }
        } else if event.type_ == atoms.XdndLeave {
            println!("gone");
            let types = std::mem::take(&mut self.types);
            if self.ways.clings {
                self.left = types;
            }
        } else if event.type_ == atoms.XdndDrop {
            println!("dropped");
            for one in self.types.clone() {
                self.ask(&one, When::Dropped)?;
            }
        }
        Ok(())
    }

    fn told(&mut self, line: &str) -> Result<(), Fails> {
        let words: Vec<_> = line.split_whitespace().collect();
        match words[..] {
            ["greedy"] => self.ways.greedy = true,
            ["clings"] => self.ways.clings = true,
            ["keeps"] => self.ways.keeps = true,
            ["mute"] => self.ways.mute = true,
            ["refuses"] => self.ways.refuses = true,
            ["careful"] => self.ways.careful = true,
            ["stands"] => self.ways.stands = true,
            ["plain"] => self.ways = Ways::default(),
            ["stand", x, y] => {
                let there = ConfigureWindowAux::new()
                    .x(x.parse::<i32>()?)
                    .y(y.parse::<i32>()?);
                self.conn.configure_window(self.window, &there)?;
            }
            _ => {}
        }
        Ok(())
    }
}

/// The server that was named, and no other: given the path of its socket, the library would turn to display 0, which is
/// the desktop of whoever runs this.
fn connect() -> Result<(RustConnection, usize), Fails> {
    let name = std::env::var("DISPLAY")?;
    if !name.starts_with('/') {
        return Ok(x11rb::connect(Some(&name))?);
    }
    let (stream, _) = DefaultStream::from_unix_stream(UnixStream::connect(name)?)?;
    Ok((RustConnection::connect_to_stream(stream, 0)?, 0))
}

pub fn run() -> Result<(), Fails> {
    let (conn, screen) = connect()?;
    let atoms = Atoms::new(&conn)?.reply()?;
    let screen = &conn.setup().roots[screen];
    let (window, context) = (conn.generate_id()?, conn.generate_id()?);
    let (width, height) = (super::SIZE.0 as u16, super::SIZE.1 as u16);
    let made = CreateWindowAux::new()
        .background_pixel(super::colour())
        .event_mask(EventMask::EXPOSURE);
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        window,
        screen.root,
        700,
        560,
        width,
        height,
        0,
        WindowClass::INPUT_OUTPUT,
        COPY_FROM_PARENT,
        &made,
    )?;
    let strip = super::STRIP.1 & 0xff_ffff;
    conn.create_gc(context, window, &CreateGCAux::new().foreground(strip))?;
    for (name, kind) in [
        (atoms.WM_NAME, AtomEnum::STRING.into()),
        (atoms._NET_WM_NAME, atoms.UTF8_STRING),
    ] {
        conn.change_property8(PropMode::REPLACE, window, name, kind, b"Foreign")?;
    }
    conn.change_property32(
        PropMode::REPLACE,
        window,
        atoms.XdndAware,
        AtomEnum::ATOM,
        &[5],
    )?;
    conn.map_window(window)?;
    conn.flush()?;
    println!("ready");
    let (send, lines) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut said = String::new();
        let mut bytes = [0; 4096];
        while let Ok(count @ 1..) = std::io::stdin().read(&mut bytes) {
            said.push_str(&String::from_utf8_lossy(&bytes[..count]));
            while let Some((line, rest)) = said.split_once('\n') {
                let _ = send.send(line.to_owned());
                said = rest.to_owned();
            }
        }
        std::process::exit(0);
    });
    let mut stranger = Stranger {
        conn,
        atoms,
        window,
        ways: Ways::default(),
        source: NONE,
        types: Vec::new(),
        left: Vec::new(),
        asked: HashMap::new(),
        first: None,
        owes: false,
        properties: 0,
    };
    loop {
        while let Ok(line) = lines.try_recv() {
            stranger.told(&line)?;
        }
        while let Some(event) = stranger.conn.poll_for_event()? {
            match event {
                Event::Expose(_) => {
                    let bar = Rectangle {
                        x: 0,
                        y: 0,
                        width,
                        height: super::STRIP.0 as u16,
                    };
                    stranger.conn.poly_fill_rectangle(window, context, &[bar])?;
                }
                Event::ClientMessage(event) => stranger.message(&event)?,
                Event::SelectionNotify(event) => {
                    stranger.answered(event.property, event.target)?;
                }
                _ => {}
            }
        }
        if let Some(one) = stranger.left.first().cloned()
            && stranger.asked.len() < 8
        {
            stranger.ask(&one, When::Late)?;
        }
        stranger.conn.flush()?;
        std::thread::sleep(Duration::from_millis(3));
    }
}
