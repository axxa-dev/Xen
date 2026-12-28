//! Where the applications of a person meet: a directory that is theirs alone, with a door for each that lends.
//!
//! The system keeps every other person out: the directory is in the one it made for the time this person is signed in,
//! and may be entered by nobody else. The other end of a connection is asked for its user all the same, before a byte
//! of it is read.
use crate::{Id, Introduction, Name, Shut};
use nix::{
    errno::Errno,
    fcntl::{Flock, FlockArg},
    poll::{PollFd, PollFlags, PollTimeout, poll},
    sys::{
        eventfd::{EfdFlags, EventFd},
        socket::{
            AddressFamily, SockFlag, SockType, UnixAddr, connect, getsockopt, socket, sockopt,
        },
    },
    unistd::geteuid,
};
use std::{
    fs::{self, DirBuilder, File},
    io::{self, ErrorKind},
    os::{
        fd::{AsFd, AsRawFd},
        unix::{
            fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The directory.
#[derive(Clone, Debug)]
pub(crate) struct Place(PathBuf);

/// The door of one application, for as long as this is kept.
#[derive(Debug)]
pub(crate) struct Door {
    listener: UnixListener,
    bell: Bell,
    path: PathBuf,
    /// Held while the door is there: one that is found without anybody holding this was left by a program that is gone.
    _held: Flock<File>,
}

/// Where others look for a door, and which one they are to find there.
#[derive(Clone, Debug)]
pub(crate) struct Sign {
    path: PathBuf,
    /// The device and the number of the file, which no other has while this one is there.
    file: (u64, u64),
}

impl Sign {
    /// Whether the door is where others look for it. Anything that runs as this person can move it away.
    pub fn is_there(&self) -> bool {
        door_at(&self.path) == Some(self.file)
    }
}

fn door_at(path: &Path) -> Option<(u64, u64)> {
    let found = fs::symlink_metadata(path).ok()?;
    let is_door = found.file_type().is_socket();
    is_door.then_some((found.dev(), found.ino()))
}

/// Ends the sleep of whoever stands at a door.
#[derive(Clone, Debug)]
pub(crate) struct Bell(Arc<EventFd>);

impl Bell {
    /// The door is shut: whoever stands there goes.
    pub fn shut(&self) {
        let _ = self.0.write(1);
    }
}

/// What the system says of the process at the other end.
///
/// It is who opened the connection, or stands at the door, and which file that process was started from. It is not whose
/// code runs in it: whoever may start programs as this person may start this one too, and have it load or be told what
/// it likes. So it tells an update or a thief that was careless from the application that was paired, and it stops
/// nobody who runs as this person and knows what it is about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Peer {
    /// Which one it is, if the system tells.
    pub process: Option<Process>,
    /// The program it runs, if the system tells.
    pub program: Option<PathBuf>,
}

/// One process and no later one: its number, and when it began in the system's own time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Process(i32, u64);

impl Process {
    #[cfg(test)]
    pub fn made_up(began: u64) -> Self {
        Self(1, began)
    }

    pub fn number(self) -> Option<u32> {
        u32::try_from(self.0).ok()
    }

    fn of(number: i32) -> Option<Self> {
        let told = fs::read(format!("/proc/{number}/stat")).ok()?;
        // The name of the program stands in brackets and may have anything in it, also what is no text. The start is the
        // 22nd word, and what follows the name begins with the third.
        let after = told.iter().rposition(|byte| *byte == b')')?;
        let after = std::str::from_utf8(&told[after + 1..]).ok()?;
        let began = after.split_ascii_whitespace().nth(22 - 3)?;
        Some(Self(number, began.parse().ok()?))
    }
}

/// Says at the door of an application that it waits to be paired, for as long as this is kept.
#[derive(Debug)]
pub(crate) struct Notice(PathBuf);

impl Drop for Notice {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// The longest there is: until when, and a name.
const NOTICE: u64 = 20 + 1 + 4 * Name::LONGEST as u64;

/// The clock on the wall. Two programs have no other in common that is kept in a file.
fn clock() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as u64)
}

impl Place {
    /// Has others find out that `own` waits to be paired for this long. It proves nothing, and whoever comes to the door
    /// is asked who it is. `None` if there is no way to say so: whoever knows of it can come all the same.
    pub fn put_up(&self, own: &Introduction, within: Duration) -> Option<Notice> {
        let path = self.path(&own.id, "pairs");
        clear(&path).ok()?;
        let until = clock().saturating_add(within.as_millis() as u64);
        // Under another name first: nobody reads half of one.
        let new = self.path(&own.id, "pairs-new");
        clear(&new).ok()?;
        fs::write(&new, format!("{until} {}", own.name)).ok()?;
        fs::rename(&new, &path).ok()?;
        Some(Notice(path))
    }

    /// Who waits to be paired now, as each says of itself.
    pub fn waiting(&self) -> Vec<Introduction> {
        let Ok(found) = fs::read_dir(&self.0) else {
            return Vec::new();
        };
        let mut waiting: Vec<_> = found
            .filter_map(|one| {
                let path = one.ok()?.path();
                let id = Id::new(path.file_name()?.to_str()?.strip_suffix(".pairs")?)?;
                let found = fs::symlink_metadata(&path).ok()?;
                let is_one = found.is_file() && found.len() <= NOTICE;
                let said = is_one.then(|| fs::read_to_string(&path).ok())??;
                let (until, name) = said.split_once(' ')?;
                // One that was left by a program which is gone.
                let waits =
                    clock() < until.parse().ok()? && door_at(&self.path(&id, "door")).is_some();
                let name = Name::new(name)?;
                waits.then_some(Introduction { id, name })
            })
            .collect();
        waiting.sort_unstable_by(|one, other| one.id.cmp(&other.id));
        waiting
    }

    /// The one of the person who runs this application.
    pub fn find() -> Result<Self, Shut> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        match runtime {
            Some(path) if path.is_absolute() => Self::within(&path),
            _ => Err(Shut::NoPlace),
        }
    }

    /// The one in `runtime`, which has to be this person's and open to nobody else.
    pub fn within(runtime: &Path) -> Result<Self, Shut> {
        if !is_private(runtime) {
            return Err(Shut::NoPlace);
        }
        let place = runtime.join("xen-lend");
        // It may have been there, made by anything that runs as this person, and be open to others or no directory at
        // all. That is set right: it would stay so after whoever did it is gone, and keep everybody from lending.
        for _ in 0..2 {
            match DirBuilder::new().mode(0o700).create(&place) {
                Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(shut(error)),
                _ => {}
            }
            if is_private(&place) || close(&place) {
                return Ok(Self(place));
            }
            clear(&place).map_err(shut)?;
        }
        Err(Shut::NoPlace)
    }

    fn path(&self, id: &Id, what: &str) -> PathBuf {
        self.0.join(format!("{id}.{what}"))
    }

    /// Opens the door of `id`, unless one of that name stands open.
    pub fn open(&self, id: &Id) -> Result<Door, Shut> {
        let path = self.path(id, "held");
        let held = match file_at(&path) {
            Ok(held) => held,
            Err(_) => {
                clear(&path).map_err(shut)?;
                file_at(&path).map_err(shut)?
            }
        };
        let held = Flock::lock(held, FlockArg::LockExclusiveNonblock).map_err(|_| Shut::Taken)?;
        let path = self.path(id, "door");
        clear(&path).map_err(shut)?;
        let listener = UnixListener::bind(&path).map_err(shut)?;
        listener.set_nonblocking(true).map_err(shut)?;
        let flags = EfdFlags::EFD_CLOEXEC | EfdFlags::EFD_NONBLOCK;
        let bell = EventFd::from_value_and_flags(0, flags).map_err(|error| shut(error.into()))?;
        Ok(Door {
            listener,
            bell: Bell(Arc::new(bell)),
            path,
            _held: held,
        })
    }

    /// Knocks at the door of `id`. `None` if there is none, or nobody answers it and a crowd waits there already.
    pub fn knock(&self, id: &Id) -> Option<UnixStream> {
        let door = UnixAddr::new(&self.path(id, "door")).ok()?;
        let flags = SockFlag::SOCK_CLOEXEC | SockFlag::SOCK_NONBLOCK;
        let stream = socket(AddressFamily::Unix, SockType::Stream, flags, None).ok()?;
        connect(stream.as_raw_fd(), &door).ok()?;
        Some(stream.into())
    }
}

impl Door {
    /// What shuts it from elsewhere.
    pub fn bell(&self) -> Bell {
        self.bell.clone()
    }

    /// Where it is now.
    pub fn sign(&self) -> Result<Sign, Shut> {
        let gone = || Shut::System("the door is gone already".into());
        Ok(Sign {
            path: self.path.clone(),
            file: door_at(&self.path).ok_or_else(gone)?,
        })
    }

    /// Waits until somebody knocks. `None` once it is shut.
    pub fn wait(&self) -> Option<UnixStream> {
        let mut patience = PollTimeout::NONE;
        loop {
            let mut fds = [
                PollFd::new(self.bell.0.as_fd(), PollFlags::POLLIN),
                PollFd::new(self.listener.as_fd(), PollFlags::POLLIN),
            ];
            // After an error only the bell is listened to, and only for a while.
            let count = if patience.is_none() { 2 } else { 1 };
            match poll(&mut fds[..count], patience) {
                Ok(_) | Err(Errno::EINTR) => {}
                Err(_) => return None,
            }
            if fds[0].any() == Some(true) {
                return None;
            }
            patience = PollTimeout::NONE;
            match self.listener.accept() {
                Ok((stream, _)) => return Some(stream),
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::WouldBlock
                            | ErrorKind::Interrupted
                            | ErrorKind::ConnectionAborted
                    ) => {}
                // No more files may be open now: whoever knocks waits, and this does not spin.
                Err(_) => patience = PollTimeout::from(100u8),
            }
        }
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        // While it is held no other has made a door of this name.
        let _ = fs::remove_file(&self.path);
    }
}

fn shut(error: io::Error) -> Shut {
    Shut::System(error.to_string())
}

/// Whether it is a directory, itself and not a link to one, of this user, that no other may enter.
fn is_private(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|found| {
        found.is_dir() && found.uid() == geteuid().as_raw() && found.mode() & 0o777 == 0o700
    })
}

/// Lets nobody but this user enter a directory of this user's. Returns whether it is one, and closed now.
fn close(path: &Path) -> bool {
    let ours = fs::symlink_metadata(path)
        .is_ok_and(|found| found.is_dir() && found.uid() == geteuid().as_raw());
    let closed = || fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    ours && closed().is_ok() && is_private(path)
}

/// Opens a file of this user's for the lock on it, or makes it. An error is something else of that name.
fn file_at(path: &Path) -> io::Result<File> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        // Nor does it wait for somebody at the other end of a pipe.
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(path)?;
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(io::Error::other("it is no file"))
    }
}

/// Makes room at a name that is an application's own. What is no directory goes; a directory, which none of ours is, is
/// moved out of the way with all that is in it.
fn clear(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(found) if found.is_dir() => {
            let away = |number| {
                let mut name = path.as_os_str().to_owned();
                name.push(format!(".away-{number}"));
                fs::rename(path, name)
            };
            // Any of these may have been taken by the last one.
            let moved = (0..99).find_map(|number| away(number).ok());
            moved.map_or_else(|| away(99), Ok)
        }
        Ok(_) => fs::remove_file(path),
    }
}

/// Who is at the other end. `None` if it is not this user, or the system does not say: nothing may be read from it.
pub(crate) fn peer(stream: &UnixStream) -> Option<Peer> {
    let found = getsockopt(stream, sockopt::PeerCredentials).ok()?;
    if found.uid() != geteuid().as_raw() {
        return None;
    }
    // A process outside of the container this one runs in has no number here.
    let program = (found.pid() > 0)
        .then(|| fs::read_link(format!("/proc/{}/exe", found.pid())).ok())
        .flatten()
        .map(as_it_was);
    let process = Process::of(found.pid());
    // The number may be another's by now, if the process ended meanwhile. Then nothing is known of either.
    let same = match getsockopt(stream, sockopt::PeerPidfd) {
        Ok(process) => {
            let mut ended = [PollFd::new(process.as_fd(), PollFlags::POLLIN)];
            poll(&mut ended, PollTimeout::ZERO) == Ok(0)
        }
        // Linux says it since 6.5. Of a process that is gone it says nothing.
        Err(error) => error == Errno::ENOPROTOOPT,
    };
    Some(if same {
        Peer { process, program }
    } else {
        Peer::default()
    })
}

/// The path a program was started from. The system adds a word to one whose file is gone since: that of an application
/// that was updated while it runs. Nobody can use that who could not have put a program of its own at that path before.
fn as_it_was(path: PathBuf) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    let gone = path.as_os_str().as_bytes().strip_suffix(b" (deleted)");
    match gone.map(|path| PathBuf::from(std::ffi::OsStr::from_bytes(path))) {
        Some(before) if !path.exists() => before,
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::tests::Private;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_program_that_was_updated_while_it_runs_is_the_same() {
        let place = Private::new();
        let path = |name: &str| place.path().join(name);
        assert_eq!(as_it_was(path("guest (deleted)")), path("guest"));
        assert_eq!(as_it_was(path("guest")), path("guest"));
        // One that is really called so.
        fs::write(path("odd (deleted)"), "").unwrap();
        assert_eq!(as_it_was(path("odd (deleted)")), path("odd (deleted)"));
    }

    fn id(text: &str) -> Id {
        Id::new(text).unwrap()
    }

    #[test]
    fn a_door_is_one_applications_and_goes_with_it() {
        let runtime = Private::new();
        let place = Place::within(runtime.path()).unwrap();
        let home = id("org.example.home");
        assert!(place.knock(&home).is_none());
        let door = place.open(&home).unwrap();
        assert!(matches!(place.open(&home), Err(Shut::Taken)));
        let caller = place.knock(&home).unwrap();
        let called = door.wait().unwrap();
        let own = std::env::current_exe().unwrap();
        for end in [caller, called] {
            let peer = peer(&end).unwrap();
            assert_eq!(peer.program.as_deref(), Some(own.as_path()));
            // Both ends are this very process.
            assert_eq!(peer.process, Process::of(std::process::id() as i32));
            assert!(peer.process.is_some_and(|process| process.1 > 0));
        }
        let bell = door.bell();
        std::thread::scope(|scope| {
            let stands = scope.spawn(|| door.wait().is_none());
            bell.shut();
            assert!(stands.join().unwrap());
        });
        drop(door);
        assert!(place.knock(&home).is_none());
        // What one that was ended left behind is no door.
        drop(UnixListener::bind(runtime.path().join("xen-lend/org.example.home.door")).unwrap());
        assert!(place.knock(&home).is_none());
        let door = place.open(&home).unwrap();
        assert!(place.knock(&home).is_some());
        drop(door);
    }

    #[test]
    fn a_directory_others_may_enter_is_no_place() {
        let runtime = Private::new();
        let open = |mode| {
            fs::set_permissions(runtime.path(), fs::Permissions::from_mode(mode)).unwrap();
            Place::within(runtime.path())
        };
        for mode in [0o755, 0o701, 0o770, 0o707] {
            assert!(matches!(open(mode), Err(Shut::NoPlace)), "{mode:o}");
        }
        assert!(open(0o700).is_ok());
        assert!(matches!(
            Place::within(Path::new("/nowhere/at/all")),
            Err(Shut::NoPlace)
        ));
    }

    #[test]
    fn what_somebody_left_in_the_way_keeps_nobody_from_lending() {
        let runtime = Private::new();
        let path = |name: &str| runtime.path().join("xen-lend").join(name);
        let mode = |path: &Path| fs::symlink_metadata(path).unwrap().mode() & 0o777;
        let mut place = Place::within(runtime.path()).unwrap();
        // The directory itself: open to others, a link to another one, a file.
        let inner = runtime.path().join("xen-lend");
        let other = place.open(&id("org.example.other")).unwrap();
        for wrong in [0o750, 0o000] {
            fs::set_permissions(&inner, fs::Permissions::from_mode(wrong)).unwrap();
            place = Place::within(runtime.path()).unwrap();
            assert_eq!(mode(&inner), 0o700);
            // It is the same one, with the doors of whoever lends already.
            assert!(place.knock(&id("org.example.other")).is_some());
        }
        drop(other);
        let elsewhere = Private::new();
        fs::set_permissions(elsewhere.path(), fs::Permissions::from_mode(0o755)).unwrap();
        for file in [false, true] {
            fs::rename(&inner, runtime.path().join(format!("before-{file}"))).unwrap();
            if file {
                fs::write(&inner, "").unwrap();
            } else {
                std::os::unix::fs::symlink(elsewhere.path(), &inner).unwrap();
            }
            place = Place::within(runtime.path()).unwrap();
            assert!(is_private(&inner));
            assert_eq!(mode(elsewhere.path()), 0o755, "and nothing else is changed");
        }
        // The names of a door: a link, a directory with something in it, a pipe nobody reads.
        let home = id("org.example.home");
        let kept = elsewhere.path().join("kept");
        fs::write(&kept, "as it was").unwrap();
        for name in ["org.example.home.held", "org.example.home.door"] {
            let there = path(name);
            for wrong in 0..3 {
                let _ = fs::remove_file(&there);
                match wrong {
                    0 => std::os::unix::fs::symlink(&kept, &there).unwrap(),
                    1 => {
                        fs::create_dir(&there).unwrap();
                        fs::write(there.join("something"), "").unwrap();
                    }
                    _ => nix::unistd::mkfifo(&there, nix::sys::stat::Mode::S_IRWXU).unwrap(),
                }
                let door = place.open(&home).unwrap();
                assert!(place.knock(&home).is_some() && door.wait().is_some());
            }
        }
        assert_eq!(fs::read_to_string(&kept).unwrap(), "as it was");
    }

    #[test]
    fn a_door_that_was_moved_away_is_not_there() {
        let runtime = Private::new();
        let place = Place::within(runtime.path()).unwrap();
        let home = id("org.example.home");
        let door = place.open(&home).unwrap();
        let sign = door.sign().unwrap();
        assert!(sign.is_there());
        let path = runtime.path().join("xen-lend/org.example.home.door");
        let away = runtime.path().join("away");
        fs::rename(&path, &away).unwrap();
        assert!(!sign.is_there() && door.sign().is_err());
        // Another in its place is not it either.
        let other = UnixListener::bind(&path).unwrap();
        assert!(!sign.is_there());
        drop(other);
        fs::rename(&away, &path).unwrap();
        assert!(sign.is_there());
        drop(door);
        assert!(!sign.is_there());
    }

    #[test]
    fn a_process_may_be_called_anything() {
        use std::os::unix::ffi::OsStrExt;
        let place = Private::new();
        let odd = std::ffi::OsStr::from_bytes(b"1) S 2 \xff");
        let shell = place.path().join(odd);
        std::os::unix::fs::symlink("/bin/sh", &shell).unwrap();
        let mut waits = std::process::Command::new(shell)
            .args(["-c", "read _"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let number = waits.id() as i32;
        let process = Process::of(number).unwrap();
        assert_eq!(process.0, number);
        assert!(process.1 >= Process::of(std::process::id() as i32).unwrap().1);
        waits.kill().unwrap();
        waits.wait().unwrap();
        assert_eq!(Process::of(number), None);
    }
}
