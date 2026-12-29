//! Leave to come to the front, from one program to another (D-0061).
use std::{
    process::Command,
    sync::{Mutex, MutexGuard, PoisonError, Weak},
};

/// Leave to come to the front, from the program a person is using to another one.
///
/// A desktop puts a window before what somebody is doing only if it follows from what they did, and it knows of that
/// only in the program they did it in. That program asks for leave with [`Redraw::hand_over`](crate::Redraw::hand_over),
/// and gives it to the other as [text](Self::as_str), in whatever way the two talk. The other says
/// [`Redraw::handed`](crate::Redraw::handed), and the next of its windows that opens or asks for the focus comes to the
/// front.
///
/// It is good once and for a short time, and it is the desktop that decides in the end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handover(String);

/// More than any desktop writes.
const LONGEST: usize = 1024;

impl Handover {
    /// What the other program read from its own with [`as_str`](Self::as_str). `None` for what no desktop gives: nothing,
    /// more than 1,024 bytes, or a control character.
    pub fn from_text(text: &str) -> Option<Self> {
        let sound = !text.is_empty() && text.len() <= LONGEST && !text.contains(char::is_control);
        sound.then(|| Self(text.to_owned()))
    }

    /// It, as one line of text for the other program.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Has the first window of a program that is about to be started come to the front: the program finds it where one
    /// started by the desktop does. Windows and macOS let a program that was started from the one in front come there by
    /// themselves.
    pub fn give_to(&self, program: &mut Command) {
        program.env(TOKEN, &self.0).env(STARTUP, &self.0);
    }

    /// What this program was started with, for one that does not come to the front itself: it finds that another run of it
    /// is there, tells that one what it was started for, together with this, and ends. No run has to begin for it.
    ///
    /// A run of this engine takes it by itself for its first window, and it is good once: whoever gives it away shows
    /// nothing. `None` where nobody gave any, and on Android. On macOS only another program gives it: the system tells the
    /// one that is there what is opened ([`Render::files_opened`](crate::Render::files_opened)).
    pub fn at_start() -> Option<Self> {
        #[cfg(all(unix, not(target_os = "android")))]
        {
            let given = |name| Self::from_text(&std::env::var(name).ok()?);
            given(TOKEN).or_else(|| given(STARTUP))
        }
        // Whoever starts a program from the front lets it come there, and it can let others.
        #[cfg(windows)]
        {
            xen_win32::let_forward(None).then(Self::granted)
        }
        #[cfg(not(any(windows, all(unix, not(target_os = "android")))))]
        None
    }

    /// Leave that the system keeps in mind itself, with no word for it.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn granted() -> Self {
        Self("granted".into())
    }

    /// When the person did what it follows from, as an X server counts time, if it says.
    #[cfg(all(unix, not(any(target_vendor = "apple", target_os = "android"))))]
    pub(crate) fn time(&self) -> Option<u32> {
        let (_, time) = self.0.rsplit_once("_TIME")?;
        // Zero is what a desktop writes that knows of none.
        time.parse().ok().filter(|time| *time != 0)
    }
}

/// Where a program that was started finds it: one that talks to a Wayland compositor, and one that talks to an X server.
const TOKEN: &str = "XDG_ACTIVATION_TOKEN";
const STARTUP: &str = "DESKTOP_STARTUP_ID";

/// Somebody waits for leave for another program. They are answered whatever happens: one that is dropped has none.
pub(crate) struct Wish {
    /// The number of that program's process, if it is one that runs.
    pub to: Option<u32>,
    then: Option<Answer>,
}
type Answer = Box<dyn FnOnce(Option<Handover>) + Send>;

impl Wish {
    pub fn new(to: Option<u32>, then: impl FnOnce(Option<Handover>) + Send + 'static) -> Self {
        Self {
            to,
            then: Some(Box::new(then)),
        }
    }

    pub fn settle(mut self, leave: Option<Handover>) {
        self.answer(leave);
    }

    fn answer(&mut self, leave: Option<Handover>) {
        if let Some(then) = self.then.take() {
            then(leave);
        }
    }
}

impl Drop for Wish {
    fn drop(&mut self) {
        self.answer(None);
    }
}

impl std::fmt::Debug for Wish {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Wish").field("to", &self.to).finish()
    }
}

/// What the application said of this from outside of the host's turn, until the host looks.
pub(crate) struct Desk {
    /// Ends the host's sleep.
    wake: Weak<dyn Fn() + Send + Sync>,
    said: Mutex<Said>,
}

/// That, all of it since the last time.
#[derive(Default)]
struct Said {
    wishes: Vec<Wish>,
    /// What another program gave last.
    given: Option<Handover>,
    answers: Vec<For>,
}

/// What came for a window of this run, by the host's name for it, from whoever was asked for it.
type For = (u32, Option<Handover>);

impl Desk {
    pub fn new(wake: Weak<dyn Fn() + Send + Sync>) -> Self {
        Self {
            wake,
            said: Mutex::default(),
        }
    }

    pub fn wish(&self, wish: Wish) {
        self.say(|said| said.wishes.push(wish));
    }

    pub fn hand(&self, leave: Handover) {
        self.say(|said| said.given = Some(leave));
    }

    pub fn answer(&self, window: u32, leave: Option<Handover>) {
        self.say(|said| said.answers.push((window, leave)));
    }

    fn say(&self, say: impl FnOnce(&mut Said)) {
        say(&mut self.said());
        if let Some(wake) = self.wake.upgrade() {
            wake();
        }
    }

    /// What another program gave since the last time.
    pub fn given(&self) -> Option<Handover> {
        self.said().given.take()
    }

    /// Who waits for leave for another program, and what came for windows of this one.
    pub fn take(&self) -> (Vec<Wish>, Vec<For>) {
        let mut said = self.said();
        (
            std::mem::take(&mut said.wishes),
            std::mem::take(&mut said.answers),
        )
    }

    fn said(&self) -> MutexGuard<'_, Said> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, mpsc};

    #[test]
    fn only_what_a_desktop_could_have_written_is_one() {
        for good in ["a", "xen 7/one_TIME12", &"x".repeat(LONGEST)] {
            assert_eq!(
                Handover::from_text(good).as_ref().map(Handover::as_str),
                Some(good)
            );
        }
        for bad in ["", "two\nlines", "\0", &"x".repeat(LONGEST + 1)] {
            assert_eq!(Handover::from_text(bad), None, "{bad:?}");
        }
    }

    #[test]
    #[cfg(all(unix, not(target_vendor = "apple")))]
    fn the_time_of_an_x_server_is_the_last_thing_in_it() {
        let time = |text| Handover::from_text(text).unwrap().time();
        assert_eq!(time("xen-41_TIME90210"), Some(90210));
        assert_eq!(time("a_TIME1_TIME2"), Some(2));
        for none in [
            "b3f1",
            "shell_TIME0",
            "a_TIME",
            "a_TIME-4",
            "a_TIME5000000000",
        ] {
            assert_eq!(time(none), None, "{none}");
        }
    }

    #[test]
    fn who_wishes_is_answered_once_whatever_becomes_of_it() {
        let (tell, told) = mpsc::channel();
        let wish = || {
            let tell = tell.clone();
            Wish::new(None, move |leave| tell.send(leave).unwrap())
        };
        let leave = Handover::from_text("leave");
        wish().settle(leave.clone());
        assert_eq!(told.try_recv(), Ok(leave));
        drop(wish());
        assert_eq!(told.try_recv(), Ok(None));
        // Nobody ever looked at the desk.
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let desk = Desk::new(Arc::downgrade(&wake));
        desk.wish(wish());
        assert!(told.try_recv().is_err());
        drop(desk);
        assert_eq!(told.try_recv(), Ok(None));
        assert!(told.try_recv().is_err());
    }
}
