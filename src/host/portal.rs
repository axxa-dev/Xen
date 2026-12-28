//! What the person chose in the desktop for every program, as the desktop's settings portal says it: whether programs are
//! dark, and which buttons the frame of a window has, and where (D-0071).
//!
//! It is asked as the host starts, while the first window opens, and says by itself when something changes.

use super::{
    bus::{Bus, Message, RETURN, RUNNING, Reader, SIGNAL, Writer},
    port::Taste,
};
use crate::{WindowButton, WindowButtons};
use std::{
    os::fd::{AsFd, BorrowedFd},
    time::{Duration, Instant},
};

/// How long the first window waits to be painted for a portal that is there: without it, a program on a dark desktop
/// would flash up light. One that has yet to be started is not waited for.
const FIRST: Duration = Duration::from_millis(100);

/// The bus itself, as whoever is on it speaks to it.
const BUS: &str = "org.freedesktop.DBus";
/// The portal, its place on the bus and what it answers to there.
const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PLACE: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
/// What is said there under names that are common to every desktop.
const APPEARANCE: &str = "org.freedesktop.appearance";
/// What GNOME says besides: the buttons, by a name of its own from before there was a common one.
const GNOME: &str = "org.gnome.desktop.wm.preferences";

/// What the portal said, as far as the host reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Said {
    dark: Option<bool>,
    buttons: Option<WindowButtons>,
    /// The buttons by GNOME's own name.
    layout: Option<WindowButtons>,
}

impl Said {
    /// Takes in one setting, whose value is a variant.
    fn take(&mut self, namespace: &str, key: &str, mut value: Reader) -> Option<()> {
        match (namespace, key, value.signature()?) {
            (APPEARANCE, "color-scheme", "u") => {
                self.dark = match value.u32()? {
                    1 => Some(true),
                    2 => Some(false),
                    // No preference, and whatever a later version says.
                    _ => None,
                };
            }
            (APPEARANCE, "button-placement", "(asas)") => {
                value.align(8);
                let (leading, trailing) = (names(&mut value)?, names(&mut value)?);
                self.buttons = Some(WindowButtons::new(leading, trailing));
            }
            (GNOME, "button-layout", "s") => self.layout = Some(layout(value.string()?)),
            _ => {}
        }
        Some(())
    }

    /// All that is said of `a{sa{sv}}`: for each namespace its keys, and for each of those its value.
    fn all(body: &mut Reader) -> Option<Self> {
        let mut said = Self::default();
        let mut namespaces = body.array(8)?;
        while !namespaces.is_done() {
            namespaces.align(8);
            let namespace = namespaces.string()?;
            let mut keys = namespaces.array(8)?;
            while !keys.is_done() {
                keys.align(8);
                let key = keys.string()?;
                let value = keys.clone();
                keys.pass(&mut "v", 8)?;
                // One this host cannot read is one nobody said.
                let _ = said.take(namespace, key, value);
            }
        }
        Some(said)
    }
}

fn button(name: &str) -> Option<WindowButton> {
    Some(match name.trim() {
        "close" => WindowButton::Close,
        "minimize" => WindowButton::Minimize,
        "maximize" => WindowButton::Maximize,
        // A menu, an icon, a gap: not a button every window has.
        _ => return None,
    })
}

/// The buttons a list of names has.
fn names(body: &mut Reader) -> Option<Vec<WindowButton>> {
    let mut list = body.array(4)?;
    let mut found = Vec::new();
    while !list.is_done() {
        found.extend(button(list.string()?));
    }
    Some(found)
}

/// The buttons as GNOME writes them: those that lead, a colon, those that trail.
fn layout(text: &str) -> WindowButtons {
    let (leading, trailing) = text.split_once(':').unwrap_or((text, ""));
    let list = |part: &str| part.split(',').filter_map(button).collect::<Vec<_>>();
    WindowButtons::new(list(leading), list(trailing))
}

/// The conversation with the portal.
pub(super) struct Settings {
    /// `None` where the session has no bus, and once that is gone.
    bus: Option<Bus>,
    /// The question that has yet to be answered.
    asked: Option<u32>,
    /// Whether the bus may start the portal for it. It is asked without that first.
    starts: bool,
    /// Whether GNOME's own name counts. On another desktop it holds what nobody chose.
    gnome: bool,
    said: Said,
}

impl Settings {
    /// Asks, and does not wait for the answer.
    pub(super) fn open() -> Self {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let gnome = desktop.split(':').any(|name| name == "GNOME");
        let mut settings = Self {
            bus: Bus::session(),
            asked: None,
            starts: false,
            gnome,
            said: Said::default(),
        };
        if settings.listen().is_none() {
            settings.bus = None;
        }
        settings
    }

    fn listen(&mut self) -> Option<()> {
        // What changes is asked for before what is: nothing is missed between the two.
        let changes = format!(
            "type='signal',sender='{PORTAL}',path='{PLACE}',interface='{SETTINGS}',member='SettingChanged'"
        );
        // One that starts again, or for the first time, may say something else.
        let starts = format!(
            "type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{PORTAL}'"
        );
        for rule in [changes, starts] {
            let mut body = Writer::default();
            body.string(&rule);
            let to = (BUS, "/org/freedesktop/DBus", BUS, "AddMatch");
            self.bus.as_mut()?.tell(to, "s", &body.0)?;
        }
        self.ask()
    }

    fn ask(&mut self) -> Option<()> {
        let mut namespaces = Writer::default();
        namespaces.string(APPEARANCE);
        if self.gnome {
            namespaces.string(GNOME);
        }
        let mut body = Writer::default();
        body.u32(namespaces.0.len() as u32);
        body.0.extend(namespaces.0);
        let to = (PORTAL, PLACE, SETTINGS, "ReadAll");
        let flags = if self.starts { 0 } else { RUNNING };
        self.asked = Some(self.bus.as_mut()?.send(flags, to, "as", &body.0)?);
        Some(())
    }

    /// What is known before the first window is painted: a portal that is there is given the time to answer.
    pub(super) fn first(&mut self) -> Taste {
        let until = Instant::now() + FIRST;
        self.heard();
        while self.asked.is_some()
            && !self.starts
            && (self.bus.as_ref()).is_some_and(|bus| bus.wait(until))
        {
            self.heard();
        }
        self.taste()
    }

    /// What the loop waits on to hear from the portal.
    pub(super) fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.bus.as_ref().map(|bus| bus.stream.as_fd())
    }

    /// Takes in what was said since. `Some` if the person's choice is another than it was.
    pub(super) fn heard(&mut self) -> Option<Taste> {
        let before = self.taste();
        let there = self.bus.as_mut()?.hear();
        while let Some(message) = self.bus.as_mut().and_then(|bus| bus.waiting.pop_front()) {
            // What cannot be read says nothing.
            let _ = self.hear(&message);
        }
        if !there {
            self.bus = None;
        }
        Some(self.taste()).filter(|now| *now != before)
    }

    fn taste(&self) -> Taste {
        let own = self.said.layout.filter(|_| self.gnome);
        Taste {
            dark: self.said.dark,
            buttons: self.said.buttons.or(own).unwrap_or_default(),
        }
    }

    fn hear(&mut self, message: &Message) -> Option<()> {
        let mut body = Reader::new(&message.body);
        if message.reply.is_some() {
            if message.reply == self.asked {
                self.asked = None;
                let answered = message.kind == RETURN;
                if !answered && !self.starts {
                    // It is not there. The bus knows whether there is one to start.
                    self.starts = true;
                    return self.ask();
                }
                let all = answered.then(|| Said::all(&mut body)).flatten();
                self.said = all.unwrap_or_default();
            }
            return Some(());
        }
        match (message.kind, message.member.as_str()) {
            (SIGNAL, "SettingChanged") => {
                let (namespace, key) = (body.string()?, body.string()?);
                self.said.take(namespace, key, body)?;
            }
            // Its name, who had it and who has it now. What is asked already starts it.
            (SIGNAL, "NameOwnerChanged") if self.asked.is_none() => {
                let [_, _, now] = [body.string()?, body.string()?, body.string()?];
                if !now.is_empty() {
                    self.ask()?;
                }
            }
            _ => {}
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::bus::{message, pair, signal};
    use super::*;
    use WindowButton::{Close, Maximize, Minimize};
    use std::{
        io::{Read as _, Write as _},
        os::unix::net::UnixStream,
    };

    /// A conversation that has begun, and the portal's end of it.
    fn settings(gnome: bool) -> (Settings, UnixStream) {
        let (bus, mut portal) = pair();
        let mut settings = Settings {
            bus: Some(bus),
            asked: None,
            starts: false,
            gnome,
            said: Said::default(),
        };
        assert_eq!(settings.listen(), Some(()));
        assert_eq!(asked(&mut portal), ["AddMatch", "AddMatch", "ReadAll"]);
        (settings, portal)
    }

    /// What the portal, or the bus, was asked since.
    fn asked(portal: &mut UnixStream) -> Vec<String> {
        let mut told = Vec::new();
        let _ = portal.read_to_end(&mut told);
        let next = || message(&mut told).unwrap();
        std::iter::from_fn(next).map(|one| one.member).collect()
    }

    fn scheme(body: &mut Writer, value: u32) {
        body.signature("u");
        body.u32(value);
    }

    /// The two lists of the common name.
    fn placement(body: &mut Writer, ends: [&[&str]; 2]) {
        body.signature("(asas)");
        body.align(8);
        for end in ends {
            let mut names = Writer::default();
            for name in end {
                names.string(name);
            }
            body.u32(names.0.len() as u32);
            body.0.extend(names.0);
        }
    }

    /// An array whose elements sit at multiples of eight. What `write` writes begins at one, as it will in the body.
    fn array(body: &mut Writer, write: impl FnOnce(&mut Writer)) {
        let mut inside = Writer::default();
        write(&mut inside);
        body.u32(inside.0.len() as u32);
        body.align(8);
        body.0.extend(inside.0);
    }

    fn entry(body: &mut Writer, name: &str, value: impl FnOnce(&mut Writer)) {
        body.align(8);
        body.string(name);
        value(body);
    }

    /// The answer to what was asked, with these settings of the common namespace and this one of GNOME's.
    fn answer(
        settings: &mut Settings,
        common: impl FnOnce(&mut Writer),
        gnome: Option<&str>,
    ) -> Option<Taste> {
        let mut body = Writer::default();
        array(&mut body, |all| {
            entry(all, APPEARANCE, |body| array(body, common));
            if let Some(gnome) = gnome {
                entry(all, GNOME, |body| {
                    array(body, |keys| {
                        entry(keys, "button-layout", |value| {
                            value.signature("s");
                            value.string(gnome);
                        });
                    });
                });
            }
        });
        say(settings, RETURN, body.0)
    }

    fn say(settings: &mut Settings, kind: u8, body: Vec<u8>) -> Option<Taste> {
        let message = Message {
            kind,
            reply: settings.asked,
            path: String::new(),
            member: String::new(),
            body,
        };
        settings.bus.as_mut().unwrap().waiting.push_back(message);
        settings.heard()
    }

    /// The portal says that a setting is another now.
    fn changed(
        portal: &mut UnixStream,
        (namespace, key): (&str, &str),
        value: impl FnOnce(&mut Writer),
    ) {
        let mut body = Writer::default();
        body.string(namespace);
        body.string(key);
        value(&mut body);
        let to = (PLACE, SETTINGS, "SettingChanged");
        portal.write_all(&signal(to, "ssv", &body.0)).unwrap();
    }

    /// The kind of an answer that says a call failed.
    const ERROR: u8 = 3;
    const DARK: (&str, &str) = (APPEARANCE, "color-scheme");
    const BUTTONS: (&str, &str) = (APPEARANCE, "button-placement");

    #[test]
    fn what_the_desktop_says_by_its_common_names_is_read_among_all_it_says() {
        let (mut settings, _portal) = settings(false);
        let chosen = answer(
            &mut settings,
            |keys| {
                entry(keys, "accent-color", |value| {
                    value.signature("(ddd)");
                    value.align(8);
                    value.0.extend([0; 24]);
                });
                entry(keys, "color-scheme", |value| scheme(value, 1));
                entry(keys, "contrast", |value| scheme(value, 1));
                entry(keys, "button-placement", |value| {
                    placement(value, [&["close", "shade"], &["minimize", "close"]]);
                });
            },
            None,
        );
        let buttons = WindowButtons::new([Close], [Minimize]);
        let dark = Some(true);
        assert_eq!(chosen, Some(Taste { dark, buttons }));
    }

    #[test]
    fn a_change_is_passed_on_once_and_a_value_nobody_knows_is_no_choice() {
        let (mut settings, mut portal) = settings(false);
        let light = |keys: &mut Writer| entry(keys, "color-scheme", |value| scheme(value, 2));
        let first = answer(&mut settings, light, None).unwrap();
        assert_eq!(first.dark, Some(false));
        let mut then = |value| {
            changed(&mut portal, DARK, |body| scheme(body, value));
            settings.heard().map(|taste| taste.dark)
        };
        assert_eq!(then(2), None, "as before");
        assert_eq!(then(1), Some(Some(true)));
        assert_eq!(then(0), Some(None));
        assert_eq!(then(7), None);
        // One of another type is not read, and what follows is.
        changed(&mut portal, DARK, |body| {
            body.signature("s");
            body.string("dark");
        });
        changed(&mut portal, BUTTONS, |body| placement(body, [&[], &[]]));
        let buttons = WindowButtons::new([], []);
        let dark = None;
        assert_eq!(settings.heard(), Some(Taste { dark, buttons }));
    }

    #[test]
    fn gnomes_own_name_for_the_buttons_counts_there_until_the_common_one_is_said() {
        let own = Some("close,appmenu:minimize, maximize");
        let (mut elsewhere, _portal) = settings(false);
        assert_eq!(answer(&mut elsewhere, |_| {}, own), None);
        let (mut gnome, mut portal) = settings(true);
        let chosen = answer(&mut gnome, |_| {}, own).unwrap();
        let buttons = WindowButtons::new([Close], [Minimize, Maximize]);
        assert_eq!(chosen.buttons, buttons);
        changed(&mut portal, (GNOME, "button-layout"), |body| {
            body.signature("s");
            body.string("appmenu:close");
        });
        let buttons = WindowButtons::new([], [Close]);
        assert_eq!(gnome.heard().unwrap().buttons, buttons);
        changed(&mut portal, BUTTONS, |body| {
            placement(body, [&["maximize"], &["close"]]);
        });
        let buttons = WindowButtons::new([Maximize], [Close]);
        assert_eq!(gnome.heard().unwrap().buttons, buttons);
    }

    #[test]
    fn a_portal_that_is_there_is_waited_for_and_one_that_has_to_start_is_not() {
        let dark = |keys: &mut Writer| entry(keys, "color-scheme", |value| scheme(value, 1));
        let (mut slow, _portal) = settings(false);
        let begun = Instant::now();
        assert_eq!(slow.first(), Taste::default());
        assert!(begun.elapsed() >= FIRST);
        assert!(answer(&mut slow, dark, None).is_some());
        let begun = Instant::now();
        assert_eq!(slow.first().dark, Some(true));
        // Nobody is there. It is asked once more, by a call that has the bus start it.
        let (mut absent, mut portal) = settings(false);
        assert_eq!(say(&mut absent, ERROR, Vec::new()), None);
        assert_eq!(asked(&mut portal), ["ReadAll"]);
        assert_eq!(absent.first(), Taste::default());
        assert!(begun.elapsed() < FIRST);
        // There is none to start either.
        assert_eq!(say(&mut absent, ERROR, Vec::new()), None);
        assert_eq!(asked(&mut portal), Vec::<String>::new());
    }

    #[test]
    fn a_portal_that_starts_again_is_asked_again_and_one_that_fails_then_says_nothing() {
        let (mut settings, mut portal) = settings(false);
        let owner = |portal: &mut UnixStream, now: &str| {
            let mut body = Writer::default();
            for name in [PORTAL, "", now] {
                body.string(name);
            }
            let to = ("/org/freedesktop/DBus", BUS, "NameOwnerChanged");
            portal.write_all(&signal(to, "sss", &body.0)).unwrap();
        };
        // It starts because it was asked.
        owner(&mut portal, ":1.7");
        assert_eq!(settings.heard(), None);
        assert_eq!(asked(&mut portal), Vec::<String>::new());
        let dark = |keys: &mut Writer| entry(keys, "color-scheme", |value| scheme(value, 1));
        assert!(answer(&mut settings, dark, None).is_some());
        owner(&mut portal, "");
        assert_eq!(settings.heard(), None, "what was said still holds");
        assert_eq!(asked(&mut portal), Vec::<String>::new());
        owner(&mut portal, ":1.9");
        assert_eq!(settings.heard(), None);
        assert_eq!(asked(&mut portal), ["ReadAll"]);
        assert_eq!(say(&mut settings, ERROR, Vec::new()), None);
        assert_eq!(asked(&mut portal), ["ReadAll"]);
        assert_eq!(
            say(&mut settings, ERROR, Vec::new()),
            Some(Taste::default())
        );
        // Without a bus there is nothing to wait on.
        drop(portal);
        assert_eq!(settings.heard(), None);
        assert!(settings.fd().is_none());
        assert_eq!(settings.heard(), None);
    }
}
