//! What stands in for a channel on a system that has none here yet: a door that cannot be opened, and lines nobody has.
//! Everything else of the package is the same, and finds that out with the first question.
use crate::{Id, Introduction, Key, Shut, secret::Secret};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[path = "channel/pair.rs"]
pub(crate) mod pair;

/// Of which there is none.
enum Never {}

/// Why a line is over, or never was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code, reason = "nothing is said here that could be any of it")]
pub(crate) enum Lost {
    Gone,
    Broken,
    Late,
    Unknown,
    Version,
}

#[allow(dead_code, reason = "nobody is heard here")]
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    Message,
    Poke,
    Left,
    Late,
}

pub(crate) struct Ear {
    pub message: Vec<u8>,
}

impl Ear {
    pub fn new(_longest: usize) -> Self {
        Self {
            message: Vec::new(),
        }
    }
}

pub(crate) struct Line(Never);

impl Line {
    pub fn allow(&self, _bytes: usize) {
        match self.0 {}
    }
    pub fn poke(&self) {
        match self.0 {}
    }
    pub fn waits(&self) -> bool {
        match self.0 {}
    }
    pub fn say(&self, _message: &[u8]) -> Result<(), Lost> {
        match self.0 {}
    }
    pub fn say_all(&self, _message: &[&[u8]]) -> Result<(), Lost> {
        match self.0 {}
    }
    pub fn hang_up(&self) {
        match self.0 {}
    }
    pub fn listen(&self, _ear: &mut Ear, _late: Option<Instant>) -> Result<Heard, Lost> {
        match self.0 {}
    }
}

pub(crate) struct Stream(Never);

pub(crate) struct End(Never);

impl End {
    pub fn of(stream: &Stream) -> Option<Self> {
        match stream.0 {}
    }
    pub fn hang_up(&self) {
        match self.0 {}
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Peer {
    pub process: Option<Process>,
    pub program: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Process(());

impl Process {
    pub fn number(self) -> Option<u32> {
        None
    }
}

pub(crate) fn peer(stream: &Stream) -> Option<Peer> {
    match stream.0 {}
}

pub(crate) struct Place(Never);

impl Place {
    pub fn find() -> Result<Self, Shut> {
        Err(Shut::NotHere)
    }
    pub fn within(_runtime: &Path) -> Result<Self, Shut> {
        Err(Shut::NotHere)
    }
    pub fn open(&self, _id: &Id) -> Result<Door, Shut> {
        match self.0 {}
    }
    pub fn knock(&self, _id: &Id) -> Option<Stream> {
        match self.0 {}
    }
    pub fn put_up(&self, _own: &Introduction, _within: Duration) -> Option<Notice> {
        match self.0 {}
    }
    pub fn waiting(&self) -> Vec<Introduction> {
        match self.0 {}
    }
}

#[derive(Debug)]
pub(crate) struct Notice(());

pub(crate) struct Door(Never);

impl Door {
    pub fn bell(&self) -> Bell {
        match self.0 {}
    }
    pub fn sign(&self) -> Result<Sign, Shut> {
        match self.0 {}
    }
    pub fn wait(&self) -> Option<Stream> {
        match self.0 {}
    }
}

pub(crate) struct Sign(Never);

impl Sign {
    pub fn is_there(&self) -> bool {
        match self.0 {}
    }
}

pub(crate) struct Bell(Never);

impl Bell {
    pub fn shut(&self) {
        match self.0 {}
    }
}

#[allow(dead_code, reason = "nobody comes here")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Errand {
    Ask,
    Pair,
}

pub(crate) struct Met {
    pub line: Line,
    pub errand: Errand,
    pub key: Key,
    pub mark: [u8; 32],
}

pub(crate) fn call(
    stream: Stream,
    _late: Instant,
    _own: &Secret,
    _called: &Id,
    _key: Option<&Key>,
) -> Result<Met, Lost> {
    match stream.0 {}
}

pub(crate) fn answer(
    stream: Stream,
    _late: Instant,
    _own: &Secret,
    _called: &Id,
    _knows: impl Fn(&Key) -> bool,
    _open: impl FnOnce() -> bool,
) -> Result<Met, Lost> {
    match stream.0 {}
}
