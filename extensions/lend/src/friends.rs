//! What an application knows of the others: its own key, who it is paired with, and what each of them may always do.
use crate::{Id, Introduction, Key, Name, Offer, Shut, names::names_view, secret::Secret};
use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    thread,
    time::{Duration, Instant},
};

/// What one application may do with a view of another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rights {
    /// See it.
    pub see: bool,
    /// Use it, with the pointer and the keys. Whoever may, may see it.
    pub act: bool,
    /// Give it what is on the clipboard. Whoever may, may use it.
    pub paste: bool,
}

impl Rights {
    /// To look, and nothing else.
    pub const SEE: Self = Self {
        see: true,
        act: false,
        paste: false,
    };
    /// To use it as if it were at home. What is copied in it by a stroke or a press goes to the one who uses it, with
    /// no other right: whoever types in a view can have all that can be copied there. What is on the clipboard of the
    /// one who uses it does not come here.
    pub const ACT: Self = Self {
        act: true,
        ..Self::SEE
    };
    /// All there is.
    pub const PASTE: Self = Self {
        paste: true,
        ..Self::ACT
    };

    /// The same, with what each right is of no use without.
    pub(crate) fn whole(self) -> Self {
        let act = self.act || self.paste;
        Self {
            see: self.see || act,
            act,
            paste: self.paste,
        }
    }

    /// What both allow.
    fn within(self, most: Self) -> Self {
        Self {
            see: self.see && most.see,
            act: self.act && most.act,
            paste: self.paste && most.paste,
        }
    }

    fn bits(self) -> u8 {
        u8::from(self.see) | u8::from(self.act) << 1 | u8::from(self.paste) << 2
    }

    fn of_bits(bits: u8) -> Option<Self> {
        let rights = Self {
            see: bits & 1 != 0,
            act: bits & 2 != 0,
            paste: bits & 4 != 0,
        };
        (bits < 8 && rights == rights.whole()).then_some(rights)
    }
}

/// An application this one is paired with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Friend {
    /// What it is known by.
    pub key: Key,
    /// The door it was found at, or says it has. No other friend has the same: one that is paired under the identity
    /// of another takes its place, and the person is [told so](crate::Stranger::replaces) before.
    pub id: Id,
    /// What it calls itself. It said so when the two were paired, and cannot say otherwise since.
    pub name: Name,
    /// The program that was at the other end when the two were paired, if the system told. If it did not, nobody can see
    /// that another one is there later: the key is all this one is known by.
    pub program: Option<PathBuf>,
    /// What it may do with which view until that is taken back.
    pub rights: Vec<(String, Rights)>,
    /// What it lends, as it said last: with every view it was asked for, and when this side
    /// [asked](crate::Borrower::refresh). It is something to show, also while it does not run, and gives no right.
    pub offers: Vec<Offer>,
}

/// Where an application keeps what it knows of others, and with it the secret half of its own key.
///
/// Whoever can read this can speak as the application. A file only its person can open keeps other people out, and does
/// not keep out a program that already runs as that person. An application that has a safer place gives its own keeper.
pub trait Keeper: Send {
    /// What was kept last, or `None` the first time. It is asked again before every change, and before a friend is let
    /// in: the application may run twice.
    fn load(&mut self) -> io::Result<Option<Vec<u8>>>;
    /// Keeps this in the place of what was kept before: all of it, or nothing of it.
    fn keep(&mut self, what: &[u8]) -> io::Result<()>;
    /// Lets no other run of the application change it until what this returns is dropped. It is held from before
    /// [`load`](Self::load) until after [`keep`](Self::keep): without it two runs that change something at the same
    /// time could bring back what one of them took away. The default holds nobody, for a place only one run has.
    fn alone(&mut self) -> io::Result<Box<dyn Send>> {
        Ok(Box::new(()))
    }
}

/// Keeps it in a file that only its person can open.
#[derive(Clone, Debug)]
pub struct InFile(PathBuf);

impl InFile {
    /// `path` is a file of the application's own. Directories that are missing are made.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// The directory it is in, which exists from here on.
    fn directory(&self) -> io::Result<&Path> {
        let directory = match self.0.parent() {
            Some(directory) if directory != Path::new("") => directory,
            _ => Path::new("."),
        };
        fs::create_dir_all(directory)?;
        Ok(directory)
    }

    /// A file beside it, for this person alone.
    fn beside(&self, end: &str) -> PathBuf {
        let mut beside = self.0.clone().into_os_string();
        beside.push(end);
        beside.into()
    }
}

/// How to make a file that nobody else can open.
fn closed() -> fs::OpenOptions {
    let mut options = fs::File::options();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

/// Keeps it for as long as the application runs: every start is a new acquaintance.
#[derive(Clone, Debug, Default)]
pub struct InMemory(Option<Vec<u8>>);

impl Keeper for InMemory {
    fn load(&mut self) -> io::Result<Option<Vec<u8>>> {
        Ok(self.0.clone())
    }
    fn keep(&mut self, what: &[u8]) -> io::Result<()> {
        self.0 = Some(what.to_vec());
        Ok(())
    }
}

impl Keeper for InFile {
    fn load(&mut self) -> io::Result<Option<Vec<u8>>> {
        let found = match fs::symlink_metadata(&self.0) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            found => found?,
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if found.mode() & 0o077 != 0 {
                return Err(io::Error::other("others can open it"));
            }
        }
        if !found.is_file() || found.len() > LARGEST as u64 {
            return Err(io::Error::other("it is not what was kept"));
        }
        fs::read(&self.0).map(Some)
    }

    fn keep(&mut self, what: &[u8]) -> io::Result<()> {
        use io::Write;
        let directory = self.directory()?;
        let beside = self.beside(".new");
        // One that was left by a run that ended in the middle.
        match fs::remove_file(&beside) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut file = closed().create_new(true).open(&beside)?;
        file.write_all(what)?;
        file.sync_all()?;
        fs::rename(&beside, &self.0)?;
        // Only then does it have the name after a loss of power too.
        #[cfg(unix)]
        fs::File::open(directory)?.sync_all()?;
        #[cfg(not(unix))]
        let _ = directory;
        Ok(())
    }

    fn alone(&mut self) -> io::Result<Box<dyn Send>> {
        self.directory()?;
        let held = closed()
            .create(true)
            .truncate(false)
            .open(self.beside(".held"))?;
        let late = Instant::now() + OTHER;
        loop {
            match held.try_lock() {
                Ok(()) => return Ok(Box::new(held)),
                Err(fs::TryLockError::WouldBlock) if Instant::now() < late => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(fs::TryLockError::WouldBlock) => {
                    return Err(io::Error::other("somebody else is changing it"));
                }
                // A file system without locks: there is only what the two do one after the other.
                Err(fs::TryLockError::Error(_)) => return Ok(Box::new(())),
            }
        }
    }
}

/// So long another run of the application may take to change something. A person waits for it.
const OTHER: Duration = Duration::from_millis(500);

/// More than all of it can be.
const LARGEST: usize = 1 << 24;
/// Nobody has more, and nobody who gets in can make it more.
const FRIENDS: usize = 256;
const VIEWS: usize = 64;

struct Book {
    own: Introduction,
    secret: Secret,
    key: Key,
    friends: Vec<Friend>,
    keeper: Box<dyn Keeper>,
    /// What was taken from friends and could not be kept yet.
    owed: Vec<Taken>,
    sides: Vec<Weak<dyn Dealings>>,
}

/// What one side of the application has going on with its friends.
pub(crate) trait Dealings: Send + Sync {
    /// Ends all of it that is with this one: it is no friend any more, or was paired anew.
    fn end_with(&self, friend: &Key);
}

/// What was taken from a friend.
struct Taken {
    from: Key,
    what: What,
}

enum What {
    /// The two are no longer paired.
    All,
    /// It keeps none of its rights.
    Rights,
    /// It keeps at most this one with the view.
    Beyond(String, Rights),
}

impl Taken {
    fn from(&self, friends: &mut Vec<Friend>) {
        if matches!(self.what, What::All) {
            friends.retain(|one| one.key != self.from);
        }
        let Some(friend) = friends.iter_mut().find(|one| one.key == self.from) else {
            return;
        };
        match &self.what {
            What::All => {}
            What::Rights => friend.rights.clear(),
            What::Beyond(view, most) => friend.rights.retain_mut(|(name, rights)| {
                if name == view {
                    *rights = rights.within(*most);
                }
                *rights != Rights::default()
            }),
        }
    }
}

impl Book {
    /// The friends that are kept now. `None` if nothing is.
    fn kept(&mut self) -> Result<Option<Vec<Friend>>, Shut> {
        let kept = self.keeper.load().map_err(|error| Shut::keeper(&error))?;
        match kept.as_deref().map(read) {
            None => Ok(None),
            Some(Some((_, key, friends))) if key == self.key => Ok(Some(friends)),
            Some(_) => Err(Shut::Keeper("something else is kept there now".into())),
        }
    }

    /// The same without what was taken from them since and could not be kept.
    fn without_owed(&self, mut friends: Vec<Friend>) -> Vec<Friend> {
        for taken in &self.owed {
            taken.from(&mut friends);
        }
        friends
    }
}

/// The applications this one is paired with, and what it is known by itself. Clones are the same: one that lends and
/// borrows gives it to both.
#[derive(Clone)]
pub struct Friends(Arc<Mutex<Book>>);

impl fmt::Debug for Friends {
    /// Nothing of the secret.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let book = self.book();
        f.debug_struct("Friends")
            .field("own", &book.own)
            .field("key", &book.key)
            .field("friends", &book.friends)
            .finish()
    }
}

impl Friends {
    /// What `keeper` has, or a new key and nobody. `own` is what the others are told of this application.
    ///
    /// What was kept and cannot be read is an error and is left as it is: the friends in it, and what they were
    /// allowed, are the person's.
    pub fn open(own: Introduction, keeper: impl Keeper + 'static) -> Result<Self, Shut> {
        let mut keeper: Box<dyn Keeper> = Box::new(keeper);
        let kept = keeper.load().map_err(|error| Shut::keeper(&error))?;
        let (secret, key, friends) = match kept {
            Some(kept) => read(&kept).ok_or_else(|| Shut::Keeper("it cannot be read".into()))?,
            None => {
                let (secret, key) = Secret::new().ok_or(Shut::NoKey)?;
                keeper
                    .keep(write(&secret, &key, &[]).as_bytes())
                    .map_err(|error| Shut::keeper(&error))?;
                (secret, key, Vec::new())
            }
        };
        Ok(Self(Arc::new(Mutex::new(Book {
            own,
            secret,
            key,
            friends,
            keeper,
            owed: Vec::new(),
            sides: Vec::new(),
        }))))
    }

    /// Has `side` end what it has with whoever is no friend any more from here on, whichever side that happens on.
    pub(crate) fn tell(&self, side: Weak<dyn Dealings>) {
        let sides = &mut self.book().sides;
        sides.retain(|one| one.strong_count() > 0 && !one.ptr_eq(&side));
        sides.push(side);
    }

    /// Neither side is told while the book is open: both of them open it.
    fn end_with(&self, gone: &[Key]) {
        if gone.is_empty() {
            return;
        }
        let sides = self.book().sides.clone();
        for side in sides.iter().filter_map(Weak::upgrade) {
            for friend in gone {
                side.end_with(friend);
            }
        }
    }

    /// Changes who the friends are, and has everything end that there is with those who are none after it.
    fn settle<R>(&self, change: impl FnOnce(&mut Book) -> R) -> R {
        let mut book = self.book();
        let mut gone: Vec<Key> = book.friends.iter().map(|one| one.key).collect();
        let done = change(&mut book);
        gone.retain(|key| book.friends.iter().all(|one| one.key != *key));
        drop(book);
        self.end_with(&gone);
        done
    }

    fn book(&self) -> MutexGuard<'_, Book> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the others are told of this application.
    pub fn own(&self) -> Introduction {
        self.book().own.clone()
    }

    pub(crate) fn secret(&self) -> Secret {
        self.book().secret.clone()
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn key(&self) -> Key {
        self.book().key
    }

    /// Everybody.
    pub fn all(&self) -> Vec<Friend> {
        self.book().friends.clone()
    }

    /// The one with this key.
    pub fn by_key(&self, key: &Key) -> Option<Friend> {
        let book = self.book();
        book.friends.iter().find(|one| one.key == *key).cloned()
    }

    /// The one that has the door `id`.
    pub fn by_id(&self, id: &Id) -> Option<Friend> {
        let book = self.book();
        book.friends.iter().rev().find(|one| one.id == *id).cloned()
    }

    /// The one whose place an application with this key would take, if it were paired under the identity `id`.
    pub(crate) fn replaced(&self, id: &Id, key: &Key) -> Option<Friend> {
        self.by_id(id).filter(|one| one.key != *key)
    }

    /// Looks at what is kept. The application may run twice, and what a person took back in the other is not allowed
    /// here either. What cannot be read changes nothing.
    pub(crate) fn refresh(&self) {
        self.settle(|book| {
            if let Ok(Some(friends)) = book.kept() {
                book.friends = book.without_owed(friends);
            }
        });
    }

    /// Changes something and has it kept. What cannot be kept is not changed, but for what is `taken` away: that holds
    /// at once, and is kept with the next change that can be.
    ///
    /// The application may run twice, and the other may have changed what is kept: that is what is changed. What was
    /// taken back there does not come back with what this one remembers.
    fn change<R>(
        &self,
        taken: Option<Taken>,
        act: impl FnOnce(&mut Vec<Friend>) -> R,
    ) -> Result<R, Shut> {
        self.settle(|book| {
            if let Some(taken) = taken {
                taken.from(&mut book.friends);
                book.owed.push(taken);
            }
            let _alone = book.keeper.alone().map_err(|error| Shut::keeper(&error))?;
            let before = book.kept()?;
            let known = before.clone().unwrap_or_else(|| book.friends.clone());
            let mut friends = book.without_owed(known);
            let done = act(&mut friends);
            if before.as_ref() != Some(&friends) {
                let kept = write(&book.secret, &book.key, &friends);
                book.keeper
                    .keep(kept.as_bytes())
                    .map_err(|error| Shut::keeper(&error))?;
            }
            book.owed.clear();
            book.friends = friends;
            Ok(done)
        })
    }

    /// The two are paired. One that was before begins anew and keeps nothing it had, and one that had the same identity
    /// is no friend any more.
    pub(crate) fn meet(&self, friend: Friend) -> Result<(), Shut> {
        let key = friend.key;
        self.change(None, |friends| {
            let stays = |one: &Friend| one.key != friend.key && one.id != friend.id;
            if friends.iter().filter(|one| stays(one)).count() >= FRIENDS {
                return Err(Shut::Keeper("there are too many".into()));
            }
            friends.retain(stays);
            friends.push(friend);
            Ok(())
        })??;
        self.end_with(&[key]);
        Ok(())
    }

    /// The two are no longer paired. Whatever either has of the other here ends at once, and it is a stranger from here
    /// on. Where the application runs twice, the other one finds out as soon as somebody calls it.
    ///
    /// An error says that it could not be kept: the two may be paired again once this application was started anew.
    pub fn part(&self, key: &Key) -> Result<(), Shut> {
        let taken = Taken {
            from: *key,
            what: What::All,
        };
        self.change(Some(taken), |_| ())
    }

    /// The person says that a friend runs `program` from now on: the one it was asked about in
    /// [`Ended::Moved`](crate::Ended::Moved) or [`Question::moved`](crate::Question::moved), and knows to be the same
    /// application. It keeps none of the rights it had: they were another program's.
    pub fn accept(&self, key: &Key, program: Option<PathBuf>) -> Result<(), Shut> {
        let taken = Taken {
            from: *key,
            what: What::Rights,
        };
        self.change(Some(taken), |friends| {
            if let Some(friend) = friends.iter_mut().find(|one| one.key == *key) {
                friend.program = program;
            }
        })
    }

    /// What a friend lends, as it says now. Returns whether that is news.
    pub(crate) fn lends(&self, key: &Key, mut offers: Vec<Offer>) -> bool {
        offers.truncate(VIEWS);
        if self.by_key(key).is_none_or(|one| one.offers == offers) {
            return false;
        }
        let set = |friends: &mut Vec<Friend>| {
            if let Some(friend) = friends.iter_mut().find(|one| one.key == *key) {
                friend.offers.clone_from(&offers);
            }
        };
        // It is what a menu shows. Where it cannot be kept it is heard again after the next start.
        if self.change(None, set).is_err() {
            self.settle(|book| set(&mut book.friends));
        }
        true
    }

    /// What a friend may always do with a view.
    pub(crate) fn may(&self, key: &Key, view: &str) -> Rights {
        let friend = self.by_key(key);
        let rights = friend.and_then(|one| {
            let mut rights = one.rights.into_iter();
            rights.find(|(name, _)| name == view)
        });
        rights.map_or(Rights::default(), |(_, rights)| rights)
    }

    /// Lets a friend do this with a view until it is taken back, and no more than this; nothing takes it back. The
    /// person agreed that it runs `program` now. One the system does not tell is let nothing: any other would be let
    /// the same.
    pub(crate) fn allow(
        &self,
        key: &Key,
        view: &str,
        rights: Rights,
        program: Option<PathBuf>,
    ) -> Result<(), Shut> {
        let taken = Taken {
            from: *key,
            what: What::Beyond(view.to_owned(), rights.whole()),
        };
        self.change(Some(taken), |friends| {
            let Some(friend) = friends.iter_mut().find(|one| one.key == *key) else {
                return;
            };
            if program.is_none() {
                return;
            }
            if friend.program != program {
                // What was allowed was allowed to another program.
                friend.rights.clear();
                friend.program = program;
            }
            friend.rights.retain(|(name, _)| name != view);
            if rights != Rights::default() && friend.rights.len() < VIEWS && names_view(view) {
                friend.rights.push((view.to_owned(), rights.whole()));
            }
        })
    }
}

fn write(secret: &Secret, key: &Key, friends: &[Friend]) -> String {
    use fmt::Write;
    fn hex(bytes: &[u8]) -> String {
        bytes
            .iter()
            .fold(String::with_capacity(2 * bytes.len()), |mut all, byte| {
                let _ = write!(all, "{byte:02x}");
                all
            })
    }
    let mut kept = format!("xen-lend 1\nkey {} {}\n", hex(&secret.0), hex(&key.0));
    for one in friends {
        let program = one.program.as_deref().map_or("-".to_owned(), |path| {
            hex(path.as_os_str().as_encoded_bytes())
        });
        let name = hex(one.name.as_str().as_bytes());
        let _ = writeln!(
            kept,
            "friend {} {} {name} {program}",
            hex(&one.key.0),
            one.id
        );
        for (view, rights) in &one.rights {
            let _ = writeln!(kept, "may {view} {}", rights.bits());
        }
        for (view, title, kinds) in one.offers.iter().map(Offer::told) {
            let _ = writeln!(kept, "lends {view} {kinds} {}", hex(title.as_bytes()));
        }
    }
    kept
}

fn read(kept: &[u8]) -> Option<(Secret, Key, Vec<Friend>)> {
    fn hex(text: &str) -> Option<Vec<u8>> {
        let digits = text.as_bytes();
        let digit = |byte: u8| char::from(byte).to_digit(16);
        digits
            .chunks(2)
            .map(|pair| match pair {
                [high, low] => Some((digit(*high)? << 4 | digit(*low)?) as u8),
                _ => None,
            })
            .collect()
    }
    let key = |text: &str| <[u8; 32]>::try_from(hex(text)?).ok();
    let word = |text: &str| String::from_utf8(hex(text)?).ok();
    if kept.len() > LARGEST {
        return None;
    }
    let mut lines = std::str::from_utf8(kept).ok()?.lines();
    if lines.next()? != "xen-lend 1" {
        return None;
    }
    let [secret, own] = lines
        .next()?
        .strip_prefix("key ")?
        .split(' ')
        .collect::<Vec<_>>()
        .try_into()
        .ok()?;
    let mut friends: Vec<Friend> = Vec::new();
    for line in lines {
        let words: Vec<_> = line.split(' ').collect();
        match words[..] {
            ["friend", friend, id, name, program] if friends.len() < FRIENDS => {
                let program = match program {
                    "-" => None,
                    path => Some(path_of(hex(path)?)?),
                };
                friends.push(Friend {
                    key: Key(key(friend)?),
                    id: Id::new(id)?,
                    name: Name::new(&word(name)?)?,
                    program,
                    rights: Vec::new(),
                    offers: Vec::new(),
                });
            }
            ["may", view, bits] if names_view(view) => {
                let rights = Rights::of_bits(bits.parse().ok()?)?;
                let friend = friends.last_mut()?;
                if friend.rights.len() >= VIEWS {
                    return None;
                }
                friend.rights.push((view.to_owned(), rights));
            }
            ["lends", view, kinds, title] => {
                let offer = Offer::of(view, &word(title)?, kinds.parse().ok()?)?;
                let friend = friends.last_mut()?;
                if friend.offers.len() >= VIEWS {
                    return None;
                }
                friend.offers.push(offer);
            }
            _ => return None,
        }
    }
    Some((Secret(key(secret)?), Key(key(own)?), friends))
}

/// The path these bytes were.
fn path_of(bytes: Vec<u8>) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Some(std::ffi::OsString::from_vec(bytes).into())
    }
    #[cfg(not(unix))]
    {
        String::from_utf8(bytes).ok().map(PathBuf::from)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::channel::tests::Private;

    fn own() -> Introduction {
        Introduction {
            id: Id::new("org.example.home").unwrap(),
            name: Name::new("Home").unwrap(),
        }
    }

    fn friend(at: u8) -> Friend {
        let id = match at {
            1 => "org.example.guest".to_owned(),
            other => format!("org.example.guest-{other}"),
        };
        Friend {
            key: Key([at; 32]),
            id: Id::new(&id).unwrap(),
            name: Name::new("Guest ș").unwrap(),
            program: Some("/usr/bin/guest with a space".into()),
            rights: Vec::new(),
            offers: Vec::new(),
        }
    }

    #[test]
    fn what_is_known_outlives_the_application() {
        let place = Private::new();
        let path = place.path().join("deep/lend");
        let open = || Friends::open(own(), InFile::new(&path)).unwrap();
        let friends = open();
        friends.meet(friend(1)).unwrap();
        friends
            .meet(Friend {
                program: None,
                ..friend(2)
            })
            .unwrap();
        let program = friend(1).program;
        let allow = |view, rights| friends.allow(&Key([1; 32]), view, rights, program.clone());
        allow("terminal", Rights::PASTE).unwrap();
        allow("editor", Rights::SEE).unwrap();
        let again = open();
        assert_eq!(again.all(), friends.all());
        assert_eq!(
            again.secret().0,
            friends.secret().0,
            "and it is the same itself"
        );
        assert_eq!(again.may(&Key([1; 32]), "terminal"), Rights::PASTE);
        assert_eq!(again.may(&Key([1; 32]), "another"), Rights::default());
        assert_eq!(again.may(&Key([2; 32]), "terminal"), Rights::default());
        assert_eq!(again.may(&Key([3; 32]), "terminal"), Rights::default());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            let opened = Friends::open(own(), InFile::new(&path));
            assert!(matches!(opened, Err(Shut::Keeper(_))), "others can read it");
        }
    }

    #[test]
    fn a_right_is_taken_back_and_belongs_to_one_program() {
        let friends = Friends::open(own(), InMemory::default()).unwrap();
        friends.meet(friend(1)).unwrap();
        let key = Key([1; 32]);
        let program = friend(1).program;
        friends
            .allow(&key, "terminal", Rights::ACT, program.clone())
            .unwrap();
        friends
            .allow(&key, "terminal", Rights::default(), program.clone())
            .unwrap();
        assert_eq!(friends.may(&key, "terminal"), Rights::default());
        friends
            .allow(&key, "terminal", Rights::ACT, program)
            .unwrap();
        // Another program has its key now, and the person agrees to one view for it.
        friends
            .allow(&key, "editor", Rights::SEE, Some("/tmp/guest".into()))
            .unwrap();
        assert_eq!(friends.may(&key, "terminal"), Rights::default());
        assert_eq!(friends.may(&key, "editor"), Rights::SEE);
        // Paired anew, it begins with nothing.
        friends.meet(friend(1)).unwrap();
        assert_eq!(friends.may(&key, "editor"), Rights::default());
        // One the system does not tell is let nothing for good, and what it had shrinks with what it is let now.
        allow_all(&friends, 1);
        friends.allow(&key, "terminal", Rights::SEE, None).unwrap();
        assert_eq!(friends.may(&key, "terminal"), Rights::SEE);
        friends
            .allow(&key, "terminal", Rights::PASTE, None)
            .unwrap();
        assert_eq!(friends.may(&key, "terminal"), Rights::SEE);
        friends.part(&key).unwrap();
        friends.part(&key).unwrap();
        assert_eq!(friends.all(), []);
    }

    fn allow_all(friends: &Friends, at: u8) {
        let one = friend(at);
        friends
            .allow(&one.key, "terminal", Rights::PASTE, one.program)
            .unwrap();
    }

    #[test]
    fn an_identity_is_one_friends() {
        let friends = Friends::open(own(), InMemory::default()).unwrap();
        friends.meet(friend(1)).unwrap();
        friends.meet(friend(2)).unwrap();
        allow_all(&friends, 1);
        // Another key under the identity of the first: whoever is asked for by it is that one from now on.
        let another = Friend {
            key: Key([3; 32]),
            ..friend(1)
        };
        assert_eq!(
            friends.replaced(&another.id, &another.key),
            friends.by_key(&Key([1; 32]))
        );
        assert_eq!(friends.replaced(&friend(2).id, &Key([2; 32])), None);
        friends.meet(another.clone()).unwrap();
        assert_eq!(friends.all(), [friend(2), another.clone()]);
        assert_eq!(friends.by_id(&another.id), Some(another));
    }

    #[test]
    fn what_one_of_two_that_run_takes_back_the_other_does_not_bring_back() {
        let place = Private::new();
        let path = place.path().join("friends");
        let open = || Friends::open(own(), InFile::new(&path)).unwrap();
        let first = open();
        let (key, program) = (Key([1; 32]), friend(1).program);
        first.meet(friend(1)).unwrap();
        let allow = |friends: &Friends, view, rights| {
            friends.allow(&key, view, rights, program.clone()).unwrap();
        };
        allow(&first, "terminal", Rights::ACT);
        let second = open();
        allow(&first, "terminal", Rights::default());
        // The second still remembers the right as it writes something else.
        allow(&second, "editor", Rights::SEE);
        for friends in [&second, &open()] {
            assert_eq!(friends.may(&key, "terminal"), Rights::default());
            assert_eq!(friends.may(&key, "editor"), Rights::SEE);
        }
        // Another application of the same name that found the same place writes nothing over it.
        fs::remove_file(&path).unwrap();
        let another = open();
        assert!(matches!(second.part(&key), Err(Shut::Keeper(_))));
        assert_eq!(open().secret().0, another.secret().0);
    }

    #[test]
    fn what_was_taken_back_in_another_run_is_not_allowed_here() {
        let place = Private::new();
        let path = place.path().join("friends");
        let open = || Friends::open(own(), InFile::new(&path)).unwrap();
        let first = open();
        first.meet(friend(1)).unwrap();
        first.meet(friend(2)).unwrap();
        allow_all(&first, 1);
        let second = open();
        second.part(&Key([2; 32])).unwrap();
        second
            .allow(&Key([1; 32]), "terminal", Rights::default(), None)
            .unwrap();
        first.refresh();
        assert_eq!(first.may(&Key([1; 32]), "terminal"), Rights::default());
        assert_eq!(first.by_key(&Key([2; 32])), None);
        // What cannot be read changes nothing.
        fs::write(&path, "damaged").unwrap();
        first.refresh();
        assert_eq!(first.all().len(), 1);
    }

    #[test]
    fn two_that_run_do_not_change_it_at_the_same_time() {
        let place = Private::new();
        let path = place.path().join("friends");
        let open = || Friends::open(own(), InFile::new(&path)).unwrap();
        let first = open();
        first.meet(friend(1)).unwrap();
        // Many changes from two runs, and none is lost. One that changes it without a pause can leave the other no turn
        // for longer than that one waits, which is then told so and asks again.
        let late = Instant::now() + Duration::from_secs(60);
        thread::scope(|scope| {
            for run in 0..2 {
                let friends = open();
                scope.spawn(move || {
                    for at in 0..20 {
                        while let Err(refused) = friends.meet(friend(10 + run * 20 + at)) {
                            assert!(Instant::now() < late, "{refused}");
                        }
                    }
                });
            }
        });
        assert_eq!(open().all().len(), 41);
        // One that holds it and does not let go keeps nobody from taking something back.
        let held = InFile::new(&path).alone().unwrap();
        assert!(matches!(first.part(&Key([1; 32])), Err(Shut::Keeper(_))));
        assert_eq!(first.by_key(&Key([1; 32])), None);
        first.refresh();
        assert_eq!(first.by_key(&Key([1; 32])), None, "nor does it come back");
        assert_eq!(first.all().len(), 40);
        assert!(open().by_key(&Key([1; 32])).is_some());
        drop(held);
        first.meet(friend(9)).unwrap();
        assert_eq!(open().by_key(&Key([1; 32])), None, "it is kept with that");
    }

    #[test]
    fn what_cannot_be_read_is_not_thrown_away() {
        struct Damaged(Vec<u8>);
        impl Keeper for Damaged {
            fn load(&mut self) -> io::Result<Option<Vec<u8>>> {
                Ok(Some(self.0.clone()))
            }
            fn keep(&mut self, _what: &[u8]) -> io::Result<()> {
                panic!("nothing takes its place");
            }
        }
        let (secret, key) = Secret::new().unwrap();
        let mut one = friend(1);
        one.rights.push(("terminal".into(), Rights::ACT));
        let sound = write(&secret, &key, &[one]);
        assert!(read(sound.as_bytes()).is_some());
        let line = |at: usize| sound.lines().nth(at).unwrap();
        for wrong in [
            String::new(),
            sound.replace("xen-lend 1", "xen-lend 2"),
            sound.replace("key ", "kye "),
            sound[..60].to_owned(),
            sound.replace("may terminal 3", "may terminal 2"),
            sound.replace("may terminal 3", "may terminal 9"),
            sound.replace("may terminal", "may ../terminal"),
            sound.replace("org.example.guest", "../guest"),
            format!("{}\n{}\n{}\n", line(0), line(1), line(3)),
            format!("{sound}more\n"),
        ] {
            let opened = Friends::open(own(), Damaged(wrong.clone().into_bytes()));
            assert!(matches!(opened, Err(Shut::Keeper(_))), "{wrong}");
        }
    }

    #[test]
    fn nothing_is_given_that_could_not_be_kept_and_everything_is_taken() {
        use std::sync::atomic::{AtomicBool, Ordering};
        /// Has no room while it is told so.
        struct Full(InMemory, Arc<AtomicBool>);
        impl Keeper for Full {
            fn load(&mut self) -> io::Result<Option<Vec<u8>>> {
                self.0.load()
            }
            fn keep(&mut self, what: &[u8]) -> io::Result<()> {
                if self.1.load(Ordering::Relaxed) {
                    return Err(io::Error::other("no room"));
                }
                self.0.keep(what)
            }
        }
        let full = Arc::new(AtomicBool::new(false));
        let friends = Friends::open(own(), Full(InMemory::default(), full.clone())).unwrap();
        let (one, two) = (Key([1; 32]), Key([2; 32]));
        friends.meet(friend(1)).unwrap();
        friends.meet(friend(2)).unwrap();
        allow_all(&friends, 1);
        allow_all(&friends, 2);
        full.store(true, Ordering::Relaxed);
        let refused = |done: Result<(), Shut>| assert!(matches!(done, Err(Shut::Keeper(_))));
        refused(friends.meet(friend(3)).map(|_| ()));
        assert_eq!(friends.all().len(), 2);
        let program = friend(1).program;
        let allow = |view, rights| friends.allow(&one, view, rights, program.clone());
        refused(allow("editor", Rights::SEE));
        assert_eq!(friends.may(&one, "editor"), Rights::default());
        // What is taken back is gone from here on, and the application is told that it is not for good yet.
        refused(allow("terminal", Rights::SEE));
        assert_eq!(friends.may(&one, "terminal"), Rights::SEE);
        refused(allow("terminal", Rights::default()));
        refused(friends.part(&two));
        for _ in 0..2 {
            assert_eq!(friends.may(&one, "terminal"), Rights::default());
            assert_eq!(friends.by_key(&two), None);
            friends.refresh();
        }
        // It is kept with the next thing that can be.
        full.store(false, Ordering::Relaxed);
        allow("editor", Rights::ACT).unwrap();
        friends.refresh();
        assert_eq!(friends.all().len(), 1);
        assert_eq!(
            friends.all()[0].rights,
            [("editor".to_owned(), Rights::ACT)]
        );
    }
}
