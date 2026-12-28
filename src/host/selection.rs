//! What is on the clipboard of the Unix desktops (D-0063, D-0072), and what is selected there (D-0047): the forms other
//! programs know it by, one set for both hosts, which of them is believed, and which way it goes.

use super::{
    unix::{self, MOST},
    wayland,
    x11::{self, clipboard::Which},
};
use crate::clipboard::{Files, WAIT, WAIT_IMAGE, names, waiting::apart};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::{
    os::fd::AsFd,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// Files, a URI to a line.
pub(super) const LIST: &str = "text/uri-list";
/// What to do with them, `copy` or `cut`, and then a URI to a line. It is what most file managers read.
const ACT: &str = "x-special/gnome-copied-files";
/// Whether those of the list were cut: `1` or `0`. Others read this.
const CUT: &str = "application/x-kde-cutselection";
/// Every form of a list of files, the best first. The last says only what to do with those of another.
pub(super) const FILES: [&str; 3] = [ACT, LIST, CUT];
/// A picture. A program that gives one has this form of it, whatever others it has.
pub(super) const IMAGE: &str = "image/png";
pub(super) const TEXT: [&str; 4] = [
    "text/plain;charset=utf-8",
    "text/plain;charset=UTF-8",
    "UTF8_STRING",
    "text/plain",
];
/// More than any text or picture a person pastes.
pub(super) const LONGEST: usize = 256 << 20;

/// Files can be given as cut.
pub(crate) const CUTS: bool = true;

/// The name of a form, if it is one that is read here.
pub(super) fn known(name: &str) -> Option<&'static str> {
    let mut known = FILES.into_iter().chain(TEXT).chain([IMAGE]);
    known.find(|known| *known == name)
}

/// Waits until something can be done with `file`, and no longer than `until`.
pub(super) fn ready(file: &impl AsFd, what: PollFlags, until: Instant) -> Option<()> {
    let mut files = [PollFd::new(file, what)];
    loop {
        let left = until.checked_duration_since(Instant::now())?;
        match poll(&mut files, Some(&Timespec::try_from(left).ok()?)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => {}
            Ok(_) => return Some(()),
            Err(_) => return None,
        }
    }
}

/// What is given to other programs, in every form it is had by, the best first. Empty, it takes away what was there.
#[derive(Default)]
pub(super) struct Offer(pub(super) Vec<(&'static str, Arc<[u8]>)>);

impl Offer {
    fn text(text: &str) -> Self {
        let text: Arc<[u8]> = text.as_bytes().into();
        Self(TEXT.map(|name| (name, text.clone())).into())
    }

    /// A list that is longer than is read here is not given either.
    fn files(paths: &[PathBuf], cut: bool) -> Option<Self> {
        let list = unix::list(paths);
        if list.len() > MOST {
            return None;
        }
        // Lines end in one character there, and the last does not.
        let act = std::str::from_utf8(&list).ok()?.replace("\r\n", "\n");
        let act = format!("{}\n{}", if cut { "cut" } else { "copy" }, act.trim_end());
        let mut forms: Vec<(_, Arc<[u8]>)> = vec![
            (ACT, act.into_bytes().into()),
            (LIST, list.into()),
            (CUT, (if cut { b"1" } else { b"0" })[..].into()),
        ];
        forms.extend(Self::text(&names(paths)).0);
        Some(Self(forms))
    }

    fn image(png: &[u8]) -> Self {
        Self(vec![(IMAGE, png.into())])
    }

    pub(super) fn get(&self, name: &str) -> Option<&Arc<[u8]>> {
        let form = self.0.iter().find(|(known, _)| *known == name);
        form.map(|(_, bytes)| bytes)
    }
}

/// The files somebody gives, who is asked for a form of them by `read`. The form that says what to do with them and which
/// they are at once comes first. Files nobody says anything else of were copied.
pub(super) fn files(mut read: impl FnMut(&str) -> Option<Vec<u8>>) -> Option<Files> {
    let (form, given) = match read(ACT) {
        Some(given) => (ACT, given),
        None => (LIST, read(LIST)?),
    };
    // Whoever is gone in the middle looks like one that is done, and the name it broke off in is that of another file.
    // It does not answer again.
    if unix::whole(given.clone()).is_empty() && read(form)? != given {
        return None;
    }
    let (cut, list) = if form == ACT {
        let end = given.iter().position(|byte| *byte == b'\n')?;
        let (act, list) = given.split_at(end);
        match act.trim_ascii_end() {
            b"copy" => (false, list),
            b"cut" => (true, list),
            _ => return None,
        }
    } else {
        let cut = read(CUT).is_some_and(|cut| cut.starts_with(b"1"));
        (cut, &given[..])
    };
    let paths = unix::listed(list);
    (!paths.is_empty()).then(|| Files::new(paths, cut))
}

/// Asks the X server for something, which is to be there `within` a time: it is told until when. A server can stand still,
/// or be held up by another program, and then every question waits: so they are asked apart, and given up like any other.
fn by_x11<T: Send + 'static>(
    within: Duration,
    ask: impl FnOnce(Instant) -> Option<T> + Send + 'static,
) -> Option<T> {
    let until = Instant::now() + within;
    x11::offered().then_some(())?;
    apart(within, move |send, _place| {
        let _ = ask(until).map(|said| send.send(said));
    })
}

/// The same for what is copied, which stays with the thread that takes it.
fn give_x11(which: Which, offer: Offer) -> bool {
    x11::offered() && x11::clipboard::write(which, offer, Instant::now() + WAIT)
}

/// Whether something is on the clipboard in one of these forms.
fn has(forms: &'static [&'static str]) -> bool {
    if wayland::offered() {
        let given = wayland::clipboard::given();
        given.is_some_and(|given| forms.iter().any(|name| given.has(name)))
    } else {
        let has = by_x11(WAIT, |until| x11::clipboard::has(forms, until));
        has.unwrap_or(false)
    }
}

/// Whether there are files on the clipboard, by the forms there are.
pub(crate) fn has_files() -> bool {
    has(&[ACT, LIST])
}

/// Whether there is a picture on the clipboard.
pub(crate) fn has_image() -> bool {
    has(&[IMAGE])
}

/// The picture on the clipboard, as somebody gives it. On Wayland it goes by the seat alone.
pub(crate) fn read_image() -> Option<Vec<u8>> {
    if wayland::offered() {
        let until = Instant::now() + WAIT_IMAGE;
        wayland::clipboard::given()?.get(IMAGE, LONGEST, until)
    } else {
        by_x11(WAIT_IMAGE, x11::clipboard::read_image)
    }
}

/// Gives a picture, the same way. Returns whether it was taken.
pub(crate) fn write_image(png: &[u8]) -> bool {
    give(Offer::image(png))
}

/// The files on the clipboard. On Wayland they go by the seat alone.
pub(crate) fn read_files() -> Option<Files> {
    if wayland::offered() {
        let until = Instant::now() + WAIT;
        let given = wayland::clipboard::given()?;
        files(|name| given.get(name, MOST, until))
    } else {
        by_x11(WAIT, x11::clipboard::read_files)
    }
}

/// Gives files, as copied or as cut. Returns whether they were taken.
pub(crate) fn write_files(paths: &[PathBuf], cut: bool) -> bool {
    Offer::files(paths, cut).is_some_and(give)
}

/// Takes these files off the clipboard, if they are what is there and were cut.
pub(crate) fn clear_cut(paths: Vec<PathBuf>) {
    if read_files().is_some_and(|now| now.cut && now.paths == paths) {
        give(Offer::default());
    }
}

fn give(offer: Offer) -> bool {
    if wayland::offered() {
        wayland::clipboard::write(offer) == Some(true)
    } else {
        give_x11(Which::Copied, offer)
    }
}

/// The text on the clipboard. On Wayland it goes by the seat while a window here has the keyboard. While none has, it
/// goes by the X server beside the compositor, if there is one.
pub(crate) fn read() -> Option<String> {
    let seat = wayland::offered().then(wayland::clipboard::given).flatten();
    let Some(given) = seat else {
        return by_x11(WAIT, |until| x11::clipboard::read(Which::Copied, until));
    };
    let until = Instant::now() + WAIT;
    let mut forms = TEXT.into_iter();
    let text = forms.find_map(|name| given.get(name, LONGEST, until))?;
    String::from_utf8(text).ok()
}

/// Gives text, the same way. Returns whether it was taken.
pub(crate) fn write(text: &str) -> bool {
    let seat = wayland::offered().then(|| wayland::clipboard::write(Offer::text(text)));
    let taken = seat.flatten();
    taken.unwrap_or_else(|| give_x11(Which::Copied, Offer::text(text)))
}

/// Whether there is a selection beside the clipboard. The X server has it, also the one beside a compositor.
pub(crate) fn has_primary() -> bool {
    static THERE: AtomicBool = AtomicBool::new(false);
    if !THERE.load(Relaxed) {
        let there = by_x11(WAIT, |_| Some(x11::clipboard::is_there()));
        THERE.store(there.unwrap_or(false), Relaxed);
    }
    THERE.load(Relaxed)
}

/// The text that was selected last.
pub(crate) fn read_primary() -> Option<String> {
    by_x11(WAIT, |until| x11::clipboard::read(Which::Selected, until))
}

/// Says that this text is selected. Returns whether that was taken.
pub(crate) fn write_primary(text: &str) -> bool {
    give_x11(Which::Selected, Offer::text(text))
}

/// The run has ended, and the program most likely ends with it: what was copied is for whoever keeps it on this desktop.
pub(crate) fn leave() {
    x11::clipboard::leave(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a program gives that has these forms alone.
    fn given(forms: &[(&str, &[u8])]) -> Option<(Vec<PathBuf>, bool)> {
        let one = |name: &str| forms.iter().find(|(known, _)| *known == name);
        let files = files(|name| one(name).map(|(_, bytes)| bytes.to_vec()))?;
        Some((files.paths, files.cut))
    }

    #[test]
    fn every_program_finds_the_files_and_what_to_do_with_them_in_the_form_it_knows() {
        // The end of a line in a name begins no other file, whoever reads it.
        let paths = [PathBuf::from("/a b#%"), PathBuf::from("/c\n/d")];
        for cut in [false, true] {
            let offer = Offer::files(&paths, cut).unwrap();
            let form = |name: &'static str| (name, &**offer.get(name).unwrap());
            let act: &[u8] = if cut {
                b"cut\nfile:///a%20b%23%25\nfile:///c%0A/d"
            } else {
                b"copy\nfile:///a%20b%23%25\nfile:///c%0A/d"
            };
            assert_eq!(form(ACT).1, act);
            assert_eq!(form(LIST).1, b"file:///a%20b%23%25\r\nfile:///c%0A/d\r\n");
            assert_eq!(form("text/plain").1, b"/a b#%\n/c\n/d");
            let both = Some((paths.to_vec(), cut));
            assert_eq!(given(&[form(ACT)]), both);
            assert_eq!(given(&[form(LIST), form(CUT)]), both);
            assert_eq!(given(&[form(LIST)]), Some((paths.to_vec(), false)));
        }
    }

    #[test]
    fn only_files_of_this_computer_are_taken_and_only_with_a_word_that_is_known() {
        let one = |list: &[u8]| given(&[(ACT, list), (CUT, b"1")]);
        assert_eq!(
            one(b"copy\r\nfile:///a\r\n\0"),
            Some((vec!["/a".into()], false))
        );
        for list in [
            &b"cut"[..],
            b"copy\n",
            b"link\nfile:///a",
            b"cut\nfile://elsewhere/a",
            b"cut\nsftp://elsewhere/a",
            b"cut\nfile:///a%00b",
        ] {
            assert_eq!(one(list), None, "{}", list.escape_ascii());
        }
    }

    #[test]
    fn a_list_that_may_have_broken_off_is_asked_for_again() {
        // The last line stays open, as some leave it, and is longer than a pipe takes at once.
        let paths: Vec<PathBuf> = (0..400).map(|at| format!("/home/u/{at}").into()).collect();
        let whole = Offer::files(&paths, true)
            .unwrap()
            .get(ACT)
            .unwrap()
            .to_vec();
        assert!(whole.len() > 4096 && !whole.ends_with(b"\n"));
        let part = whole[..whole.len() - 2].to_vec();
        let asked = |answers: &[Option<&Vec<u8>>]| {
            let mut answers = answers.iter().copied();
            let files = files(|name| answers.next().filter(|_| name == ACT)?.cloned());
            files.map(|files| files.paths)
        };
        assert_eq!(asked(&[Some(&whole), Some(&whole)]), Some(paths));
        for second in [None, Some(&whole), Some(&Vec::new())] {
            assert_eq!(asked(&[Some(&part), second]), None);
        }
    }
}
