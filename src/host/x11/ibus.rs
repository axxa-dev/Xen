//! The desktop's input method, reached the way toolkits reach it: IBus, over its own message bus.
//!
//! X11 has an older way, a protocol of its own that hands text over in an encoding from before Unicode. The
//! services that compose text (IBus, and Fcitx through the IBus front it carries) speak D-Bus in UTF-8, so the
//! host speaks that: a field that takes focus gets an input context, a key is offered to it before it is typed,
//! and what the service composes or settles on comes back as signals.
//!
//! A key waits for the service's answer as long as the bus does (`bus.rs`), and one that takes longer is held while the
//! loop goes on.

use crate::host::bus::{Answer, Bus, Message, RETURN, Reader, SIGNAL, Writer, socket};
use std::{
    collections::VecDeque,
    os::fd::{AsFd, BorrowedFd},
    path::PathBuf,
    time::{Duration, Instant},
};

/// How long the service may hold a key before it is taken for gone and typing goes on without it.
const LIMIT: Duration = Duration::from_secs(3);

/// The service's name for itself, the object that makes contexts, and what a context answers to.
const SERVICE: &str = "org.freedesktop.IBus";
const MAKER: &str = "/org/freedesktop/IBus";
const CONTEXT: &str = "org.freedesktop.IBus.InputContext";
const OBJECT: &str = "org.freedesktop.IBus.Service";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// The context shows a composition in the field itself, and is told when the field has the keyboard.
const ABLE: u32 = 1 | 8;
/// What is typed into a context, and what is asked of who composes it: any text and nothing, or a password, of which
/// nothing is to be remembered.
const FREE: (u32, u32) = (0, 0);
const PASSWORD: (u32, u32) = (8, 1 << 11);
/// The bit of a key's state that says it came up.
const RELEASED: u32 = 1 << 30;

/// The text of the service's own kind of string, held in a variant; the reader is left behind the variant.
fn text(reader: &mut Reader) -> Option<String> {
    let mut types = reader.signature()?;
    // A name, properties, the text, and how to draw it.
    if !types.starts_with("(sa{sv}s") {
        return None;
    }
    let mut inside = reader.clone();
    inside.align(8);
    inside.string()?;
    let mut properties = "a{sv}";
    inside.pass(&mut properties, 8)?;
    let text = inside.string()?.to_owned();
    reader.pass(&mut types, 8)?;
    Some(text)
}

/// The name of the file in which the service of `display` on this `machine` says where it listens.
fn listing(machine: &str, display: &str) -> Option<String> {
    // A display is named `host:number.screen`, and one on this machine has no host.
    let (host, rest) = display.rsplit_once(':')?;
    let number = rest.split('.').next().filter(|number| !number.is_empty())?;
    let host = if host.is_empty() { "unix" } else { host };
    Some(format!("{machine}-{host}-{number}"))
}

/// Where the service of this session listens: where the environment says, or where the service wrote it down.
fn address() -> Option<String> {
    let set = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    if let Some(address) = set("IBUS_ADDRESS") {
        return Some(address);
    }
    let machine = ["/var/lib/dbus/machine-id", "/etc/machine-id"]
        .iter()
        .find_map(|path| std::fs::read_to_string(path).ok())?;
    let settings = set("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(set("HOME")?).join(".config")))?;
    let file = settings
        .join("ibus/bus")
        .join(listing(machine.trim(), &set("DISPLAY")?)?);
    std::fs::read_to_string(file)
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("IBUS_ADDRESS="))
        .map(str::to_owned)
}

/// Whether a message says the service took the key it was offered.
fn took(answer: &Message) -> bool {
    answer.kind == RETURN
        && Reader::new(&answer.body)
            .u32()
            .is_some_and(|taken| taken != 0)
}

/// What the input method said.
#[derive(Debug, PartialEq)]
pub(super) enum Said {
    /// Text it settled on.
    Commit(String),
    /// The text being composed, in place of the one before it; empty when there is none.
    Preedit(String),
    /// A key it was offered and hands back for the application, by the kernel's number for it.
    Key { code: u32, pressed: bool },
}

/// What became of a key the input method was offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Taken {
    /// It took the key: the key types nothing.
    Yes,
    /// It has no use for the key.
    No,
    /// It has not said yet. The key is held, and comes back from [`Method::heard`] if it is not taken.
    Later,
}

/// A key whose answer has not come.
struct Held {
    /// The window it was typed in.
    window: u32,
    serial: u32,
    code: u32,
    pressed: bool,
    since: Instant,
}

/// What the service keeps for the one field of a window.
struct Context {
    window: u32,
    /// Its place on the bus.
    path: String,
    /// The composition the service last sent, and what the field shows of it.
    composed: String,
    shown: String,
    /// The call that told the service that the field was left, until it is answered.
    left: Option<u32>,
    /// Whether the service takes what is typed there for a password.
    secret: bool,
}

/// The conversation with the service: one connection, and an input context for each window that had a field to type
/// into, so that what is composed in one window never reaches another.
pub(super) struct Method {
    bus: Bus,
    contexts: Vec<Context>,
    /// Keys the service was offered and has not answered for, oldest first.
    held: VecDeque<Held>,
}

impl Method {
    /// Reaches the service of this session. `None` when none is running.
    pub(super) fn open() -> Option<Self> {
        Some(Self {
            bus: Bus::connect(&socket(&address()?)?)?,
            contexts: Vec::new(),
            held: VecDeque::new(),
        })
    }

    /// The place on the bus of a window's context, which is made when the window has none. `None` when the service
    /// refuses it or is gone.
    fn context(&mut self, window: u32) -> Option<String> {
        if let Some(known) = self.contexts.iter().find(|known| known.window == window) {
            return Some(known.path.clone());
        }
        let mut name = Writer::default();
        name.string("xen");
        let made = self.bus.ask(
            (SERVICE, MAKER, SERVICE, "CreateInputContext"),
            "s",
            &name.0,
        )?;
        let path = Reader::new(&made.body).string()?.to_owned();
        let mut able = Writer::default();
        able.u32(ABLE);
        self.bus
            .tell((SERVICE, &path, CONTEXT, "SetCapabilities"), "u", &able.0)?;
        self.contexts.push(Context {
            window,
            path: path.clone(),
            composed: String::new(),
            shown: String::new(),
            left: None,
            secret: false,
        });
        Some(path)
    }

    fn tell(&mut self, window: u32, member: &str, signature: &str, body: &[u8]) -> Option<()> {
        let context = self.context(window)?;
        self.bus
            .tell((SERVICE, &context, CONTEXT, member), signature, body)
    }

    /// The window is gone, and what the service kept for it goes too. `None` once the service is gone.
    pub(super) fn close(&mut self, window: u32) -> Option<()> {
        self.held.retain(|held| held.window != window);
        let Some(at) = self.contexts.iter().position(|one| one.window == window) else {
            return Some(());
        };
        let context = self.contexts.swap_remove(at).path;
        self.bus
            .tell((SERVICE, &context, OBJECT, "Destroy"), "", &[])
    }

    /// What the loop waits on to hear from the service.
    pub(super) fn fd(&self) -> BorrowedFd<'_> {
        self.bus.stream.as_fd()
    }

    /// The field of a window took the keyboard. What is typed in one that is `secret` is a password: the service lets its
    /// keys through, or does with them what the person chose for that. `None` once the service is gone.
    pub(super) fn enter(&mut self, window: u32, secret: bool) -> Option<()> {
        let path = self.context(window)?;
        let mut contexts = self.contexts.iter_mut();
        let context = contexts.find(|context| context.window == window)?;
        if std::mem::replace(&mut context.secret, secret) != secret {
            let (purpose, hints) = if secret { PASSWORD } else { FREE };
            let mut kind = Writer::default();
            kind.string(CONTEXT);
            kind.string("ContentType");
            kind.signature("(uu)");
            kind.align(8);
            kind.u32(purpose);
            kind.u32(hints);
            self.bus
                .tell((SERVICE, &path, PROPERTIES, "Set"), "ssv", &kind.0)?;
        }
        self.tell(window, "FocusIn", "", &[])
    }

    /// The field of a window lost the keyboard. `None` once the service is gone.
    ///
    /// The service settles on what was being composed as it hears of that, and says so when another field may be written
    /// in already. The field that is left has kept that text, so until this call is answered nothing the service says of
    /// the context counts.
    pub(super) fn leave(&mut self, window: u32) -> Option<()> {
        let path = self.context(window)?;
        let serial = (self.bus).send(0, (SERVICE, &path, CONTEXT, "FocusOut"), "", &[])?;
        let mut contexts = self.contexts.iter_mut();
        if let Some(context) = contexts.find(|context| context.window == window) {
            context.left = Some(serial);
            context.composed.clear();
            context.shown.clear();
        }
        Some(())
    }

    /// Where the caret is on the screen, in physical pixels: the service shows its candidates beside it.
    pub(super) fn caret(
        &mut self,
        window: u32,
        (x, y, width, height): (i32, i32, i32, i32),
    ) -> Option<()> {
        let mut area = Writer::default();
        for value in [x, y, width, height] {
            area.i32(value);
        }
        self.tell(window, "SetCursorLocation", "iiii", &area.0)
    }

    /// Offers the service a key before it is typed in a window: its symbol, the kernel's number for it and the modifiers
    /// the server reports. A service that takes long to answer keeps the key, and every key after it, until
    /// it does: keys are never typed out of their order. `None` once the service is gone.
    pub(super) fn key(
        &mut self,
        window: u32,
        symbol: u32,
        code: u32,
        state: u32,
        pressed: bool,
    ) -> Option<Taken> {
        let mut key = Writer::default();
        key.u32(symbol);
        key.u32(code);
        key.u32(if pressed { state } else { state | RELEASED });
        let context = self.context(window)?;
        let serial = self.bus.send(
            0,
            (SERVICE, &context, CONTEXT, "ProcessKeyEvent"),
            "uuu",
            &key.0,
        )?;
        if self.held.is_empty() {
            match self.bus.answer(serial) {
                Answer::Given(answer) => {
                    return Some(if took(&answer) { Taken::Yes } else { Taken::No });
                }
                Answer::Gone => return None,
                Answer::Late => {}
            }
        }
        self.held.push_back(Held {
            window,
            serial,
            code,
            pressed,
            since: Instant::now(),
        });
        Some(Taken::Later)
    }

    /// When the service has held a key for too long to be taken for alive.
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.held.front().map(|held| held.since + LIMIT)
    }

    /// Reads what the service said since it was last heard, in the order it said it, each with the window it is about.
    /// The second value is `false` once the service is gone or has held a key for too long: the keys it held are then
    /// handed back, and it is not to be asked again.
    pub(super) fn heard(&mut self) -> (Vec<(u32, Said)>, bool) {
        let mut alive = self.bus.hear();
        let mut said = Vec::new();
        while let Some(message) = self.bus.waiting.pop_front() {
            // The answer for a held key: one the service has no use for is typed after all.
            if let Some(index) = self
                .held
                .iter()
                .position(|held| message.reply == Some(held.serial))
            {
                if let Some(held) = self.held.remove(index)
                    && !took(&message)
                {
                    said.push(held.back());
                }
                continue;
            }
            let mut contexts = self.contexts.iter_mut();
            if let Some(reply) = message.reply {
                if let Some(context) = contexts.find(|context| context.left == Some(reply)) {
                    context.left = None;
                }
                continue;
            }
            let context = contexts
                .find(|context| message.kind == SIGNAL && message.path == context.path)
                .filter(|context| context.left.is_none());
            if let Some(context) = context {
                let mut body = Reader::new(&message.body);
                // A signal this host cannot read is one it does without.
                let _ = context.signal(&message.member, &mut body, &mut said);
            }
        }
        if self
            .deadline()
            .is_some_and(|deadline| deadline <= Instant::now())
        {
            alive = false;
        }
        if !alive {
            said.extend(self.held.drain(..).map(|held| held.back()));
        }
        (said, alive)
    }
}

impl Held {
    /// The key, for the application after all.
    fn back(&self) -> (u32, Said) {
        let (code, pressed) = (self.code, self.pressed);
        (self.window, Said::Key { code, pressed })
    }
}

impl Context {
    /// Shows the composition or hides it, and says so when that changes what the field shows.
    fn show(&mut self, visible: bool, said: &mut Vec<(u32, Said)>) {
        let now = if visible { self.composed.as_str() } else { "" };
        if self.shown != now {
            self.shown = now.to_owned();
            said.push((self.window, Said::Preedit(self.shown.clone())));
        }
    }

    fn signal(
        &mut self,
        member: &str,
        body: &mut Reader,
        said: &mut Vec<(u32, Said)>,
    ) -> Option<()> {
        match member {
            "CommitText" => {
                let settled = text(body)?;
                // What was being composed became this text: the field shows no composition beside it.
                self.shown.clear();
                said.push((self.window, Said::Commit(settled)));
            }
            "UpdatePreeditText" | "UpdatePreeditTextWithMode" => {
                self.composed = text(body)?;
                // Where the caret stands in the composition, which a field does not show.
                body.u32()?;
                let visible = body.u32()? != 0;
                self.show(visible, said);
            }
            "ShowPreeditText" => self.show(true, said),
            "HidePreeditText" => self.show(false, said),
            "ForwardKeyEvent" => {
                body.u32()?;
                let code = body.u32()?;
                let state = body.u32()?;
                let pressed = state & RELEASED == 0;
                said.push((self.window, Said::Key { code, pressed }));
            }
            _ => {}
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::bus::{message, pair, signal};
    use std::{
        io::{Read as _, Write as _},
        os::unix::net::UnixStream,
    };

    /// The service's kind of string, in a variant.
    fn composed(body: &mut Writer, text: &str) {
        body.signature("(sa{sv}sv)");
        body.align(8);
        body.string("IBusText");
        // No properties: an empty array still leaves the gap its elements would begin after.
        body.u32(0);
        body.align(8);
        body.string(text);
        body.signature("(sa{sv}av)");
        body.align(8);
        body.string("IBusAttrList");
        body.u32(0);
        body.align(8);
        body.u32(0);
    }

    /// The windows of these tests: the first has a context.
    const WINDOW: u32 = 7;
    const OTHER: u32 = 9;

    fn context(window: u32, number: u32) -> Context {
        Context {
            window,
            path: format!("/org/freedesktop/IBus/InputContext_{number}"),
            composed: String::new(),
            shown: String::new(),
            left: None,
            secret: false,
        }
    }

    /// A conversation with one context, and the service's end of its connection.
    fn method() -> (Method, UnixStream) {
        let (bus, service) = pair();
        let method = Method {
            bus,
            contexts: vec![context(WINDOW, 3)],
            held: VecDeque::new(),
        };
        (method, service)
    }

    /// The answer to the call numbered `serial`: whether the key was taken.
    fn answered(serial: u32, taken: bool) -> Message {
        Message {
            kind: RETURN,
            reply: Some(serial),
            path: String::new(),
            member: String::new(),
            body: u32::from(taken).to_le_bytes().to_vec(),
        }
    }

    #[test]
    fn a_key_the_service_is_slow_to_answer_for_is_held_and_typed_in_its_order() {
        let (mut method, _service) = method();
        let hold = |method: &mut Method, serial, code, since| {
            method.held.push_back(Held {
                window: WINDOW,
                serial,
                code,
                pressed: true,
                since,
            })
        };
        let now = Instant::now();
        hold(&mut method, 4, 30, now);
        hold(&mut method, 5, 31, now);
        hold(&mut method, 6, 32, now);
        assert_eq!(method.deadline(), Some(now + LIMIT));
        // The first is not wanted, the second is taken; the third has no answer yet.
        method.bus.waiting.push_back(answered(4, false));
        method.bus.waiting.push_back(answered(5, true));
        let (said, alive) = method.heard();
        assert_eq!(
            said,
            [(
                WINDOW,
                Said::Key {
                    code: 30,
                    pressed: true
                }
            )]
        );
        assert!(alive);
        assert_eq!(method.held.len(), 1);
        // A service that keeps a key too long is gone, and the key is typed without it.
        method.held[0].since = now.checked_sub(LIMIT * 2).unwrap();
        let (said, alive) = method.heard();
        assert_eq!(
            said,
            [(
                WINDOW,
                Said::Key {
                    code: 32,
                    pressed: true
                }
            )]
        );
        assert!(!alive);
        assert!(method.held.is_empty());
    }

    #[test]
    fn what_the_service_settles_on_as_a_field_is_left_is_not_typed_into_the_next() {
        let (mut method, _service) = method();
        let mut settled = Writer::default();
        composed(&mut settled, "한");
        let commit = || Message {
            kind: SIGNAL,
            reply: None,
            path: context(WINDOW, 3).path,
            member: "CommitText".to_owned(),
            body: settled.0.clone(),
        };
        assert_eq!(method.leave(WINDOW), Some(()));
        assert_eq!(method.enter(WINDOW, false), Some(()));
        method.bus.waiting.push_back(commit());
        assert_eq!(method.heard(), (vec![], true));
        // The first call is answered: from here on it speaks of the field that is written in now.
        method.bus.waiting.push_back(answered(1, false));
        method.bus.waiting.push_back(commit());
        let text = Said::Commit("한".to_owned());
        assert_eq!(method.heard(), (vec![(WINDOW, text)], true));
    }

    #[test]
    fn the_service_hears_that_a_field_takes_a_password_before_that_has_the_keyboard() {
        let (mut method, mut service) = method();
        let mut told = |method: &mut Method, secret| {
            assert_eq!(method.enter(WINDOW, secret), Some(()));
            let (mut told, mut all) = (Vec::new(), Vec::new());
            let _ = service.read_to_end(&mut told);
            while let Some(one) = message(&mut told).unwrap() {
                assert_eq!(one.path, "/org/freedesktop/IBus/InputContext_3");
                let mut body = Reader::new(&one.body);
                let kind = (one.member == "Set").then(|| {
                    assert_eq!(body.string(), Some(CONTEXT));
                    assert_eq!(body.string(), Some("ContentType"));
                    assert_eq!(body.signature(), Some("(uu)"));
                    body.align(8);
                    (body.u32().unwrap(), body.u32().unwrap())
                });
                assert!(body.is_done());
                all.push((one.member, kind));
            }
            all
        };
        let set = |kind| ("Set".to_owned(), Some(kind));
        let focus = || ("FocusIn".to_owned(), None);
        // What it takes any context for is not said.
        assert_eq!(told(&mut method, false), [focus()]);
        assert_eq!(told(&mut method, true), [set(PASSWORD), focus()]);
        assert_eq!(told(&mut method, true), [focus()]);
        assert_eq!(told(&mut method, false), [set(FREE), focus()]);
    }

    #[test]
    fn what_is_composed_in_one_window_is_said_of_it_and_goes_with_it() {
        let (mut method, mut service) = method();
        method.contexts.push(context(OTHER, 4));
        let mut settled = Writer::default();
        composed(&mut settled, "한");
        let commit = |number: u32| {
            let place = format!("/org/freedesktop/IBus/InputContext_{number}");
            signal((&place, CONTEXT, "CommitText"), "v", &settled.0)
        };
        // The second is a window that has no context here.
        for number in [4, 5, 3] {
            service.write_all(&commit(number)).unwrap();
        }
        let text = || Said::Commit("한".to_owned());
        assert_eq!(
            method.heard(),
            (vec![(OTHER, text()), (WINDOW, text())], true)
        );
        // A window that closes takes its keys and its context, and the other's stay.
        for window in [WINDOW, OTHER] {
            method.held.push_back(Held {
                window,
                serial: window,
                code: 30,
                pressed: true,
                since: Instant::now(),
            });
        }
        assert_eq!(method.close(WINDOW), Some(()));
        assert_eq!(
            method.close(WINDOW),
            Some(()),
            "and there is nothing left of it"
        );
        let mut told = Vec::new();
        let _ = service.read_to_end(&mut told);
        let asked = message(&mut told).unwrap().unwrap();
        assert_eq!(asked.path, "/org/freedesktop/IBus/InputContext_3");
        assert_eq!(asked.member, "Destroy");
        assert!(told.is_empty());
        service.write_all(&commit(3)).unwrap();
        assert_eq!(method.heard(), (vec![], true));
        assert_eq!((method.held.len(), method.contexts.len()), (1, 1));
    }

    #[test]
    fn a_service_that_hangs_up_is_gone() {
        let (mut method, service) = method();
        assert_eq!(
            method.heard(),
            (vec![], true),
            "nothing said, and still there"
        );
        drop(service);
        assert_eq!(method.heard(), (vec![], false));
    }

    #[test]
    fn the_services_kind_of_text_is_read_and_what_follows_it_too() {
        let mut body = Writer::default();
        composed(&mut body, "한");
        body.u32(1);
        body.u32(1);
        let mut reader = Reader::new(&body.0);
        assert_eq!(text(&mut reader).as_deref(), Some("한"));
        assert_eq!((reader.u32(), reader.u32()), (Some(1), Some(1)));
        assert!(reader.is_done());
    }

    #[test]
    fn a_composition_is_said_when_what_the_field_shows_changes() {
        let mut method = context(WINDOW, 3);
        let mut said = Vec::new();
        let update = |text: &str, visible: u32| {
            let mut body = Writer::default();
            composed(&mut body, text);
            body.u32(text.chars().count() as u32);
            body.u32(visible);
            body.0
        };
        let hear =
            |method: &mut Context, member: &str, body: &[u8], said: &mut Vec<(u32, Said)>| {
                method.signal(member, &mut Reader::new(body), said)
            };
        hear(
            &mut method,
            "UpdatePreeditText",
            &update("ㅎ", 1),
            &mut said,
        );
        hear(
            &mut method,
            "UpdatePreeditText",
            &update("하", 1),
            &mut said,
        );
        hear(
            &mut method,
            "UpdatePreeditText",
            &update("하", 1),
            &mut said,
        );
        hear(&mut method, "HidePreeditText", &[], &mut said);
        hear(&mut method, "HidePreeditText", &[], &mut said);
        hear(&mut method, "ShowPreeditText", &[], &mut said);
        let mut settled = Writer::default();
        composed(&mut settled, "한");
        hear(&mut method, "CommitText", &settled.0, &mut said);
        // The service clears its composition after settling; the field already shows none.
        hear(&mut method, "UpdatePreeditText", &update("", 0), &mut said);
        let mut key = Writer::default();
        for value in [0xff0d, 28, RELEASED | 4] {
            key.u32(value);
        }
        hear(&mut method, "ForwardKeyEvent", &key.0, &mut said);
        assert_eq!(hear(&mut method, "CommitText", &[1, 2], &mut said), None);
        assert!(said.iter().all(|(window, _)| *window == WINDOW));
        let said: Vec<_> = said.into_iter().map(|(_, said)| said).collect();
        let preedit = |text: &str| Said::Preedit(text.to_owned());
        assert_eq!(
            said,
            [
                preedit("ㅎ"),
                preedit("하"),
                preedit(""),
                preedit("하"),
                Said::Commit("한".to_owned()),
                Said::Key {
                    code: 28,
                    pressed: false
                },
            ]
        );
    }

    #[test]
    fn a_display_names_the_file_its_service_writes_the_address_in() {
        assert_eq!(listing("abc", ":0").as_deref(), Some("abc-unix-0"));
        assert_eq!(listing("abc", ":12.0").as_deref(), Some("abc-unix-12"));
        assert_eq!(listing("abc", "far:3").as_deref(), Some("abc-far-3"));
        assert_eq!(listing("abc", "nothing"), None);
        assert_eq!(listing("abc", ":"), None);
    }
}
