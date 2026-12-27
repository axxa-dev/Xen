//! Something the application carries from one window to another on X11 (D-0051), or to another program (D-0055).
//!
//! The program follows the pointer itself, and other programs hear nothing of it. It takes the pointer for the whole
//! screen, and the server goes on naming the program's own window under it, or the screen where another program's or
//! none is: so no question is asked on the way, and a window that closes takes nothing with it. What is seen under the
//! pointer is a window that the pointer goes through: a picture of its own, or a window of the application that is moved
//! along with what is attached to it. Only where there is something to give does another program under the pointer hear
//! of it (`gives.rs`).
use super::{
    Native, Own, State,
    canvas::send,
    gives::{Gives, Heard},
    place,
};
use crate::{
    CarryEnd, Cursor, Render,
    host::{Host, port},
    input::{Point, PointerKind},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::{Connection as _, RequestConnection as _},
    properties::WmHints,
    protocol::{
        Event,
        shape::{self, ConnectionExt as _, SK, SO},
        xinput::{ButtonPressEvent, ConnectionExt as _, GrabOwner, PointerEventFlags, XIEventMask},
        xproto::{
            self, AtomEnum, ClipOrdering, ConfigureWindowAux, ConnectionExt as _, CreateGCAux,
            CreateWindowAux, GrabMode, GrabStatus, PropMode, Rectangle, StackMode, WindowClass,
        },
    },
    wrapper::ConnectionExt as _,
    xcb_ffi::XCBConnection,
};

/// The keyboard's symbol for Escape.
const ESCAPE: u32 = 0xff1b;
/// How long a program may take to say whether it has what was let go over it. One that hangs has not.
const ANSWERS: Duration = Duration::from_millis(500);
/// How long the pointer has not moved when it is looked for whether it was let go, and how far apart the steps of that
/// are: see [`State::rest_drag`].
const RESTS: Duration = Duration::from_millis(20);
/// A place in no window, for a shape that has nothing of one: Mutter takes an empty one for none at all, and then it is
/// the whole window.
const NOWHERE: Rectangle = Rectangle {
    x: -4096,
    y: -4096,
    width: 1,
    height: 1,
};

/// What is down while something is carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holds {
    Button(u32),
    /// A contact. What it does is said to the window it went down on, wherever it is.
    Contact(u32),
}

/// Where something was let go.
enum LetGo {
    /// Somewhere nobody told.
    Unheard,
    /// Over a window of the program, at this place in it.
    Over((usize, Point)),
    /// Over none. Unless it `was_seen` what is there, that is looked for now.
    Outside { was_seen: bool },
}

/// What is done about a pointer at rest: see [`State::rest_drag`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rest {
    /// What is under it takes the pointer.
    Hears,
    /// It moves aside, by as little as there is.
    Moves,
    /// It is back in its place.
    Stands,
}

/// What the application carries over its windows.
pub(super) struct Drag {
    /// The pointer that has it, as the server counts them.
    device: u16,
    holds: Holds,
    icon: Icon,
    /// The window that stands under the pointer in place of the picture, by the host's key, and the point of its content
    /// that is held, in logical units. It may not be open yet.
    window: Option<(u32, (i32, i32))>,
    /// Which window was last asked to stand where.
    asked: Option<(u32, (i32, i32))>,
    /// Where the content of windows was that were open before they stood under the pointer.
    stood: Vec<(u32, (i32, i32))>,
    /// The window it began in, where nothing more is heard of the pointer once that one is gone.
    from: Option<Arc<Native>>,
    /// What other programs are given, if it is anything to them.
    gives: Option<Gives>,
    /// Where the pointer is on the screen, when it came there as the server counts time, and whether that is over no
    /// window of the program.
    at: (i32, i32),
    time: u32,
    outside: bool,
    /// The server is inside another system that carries it on for other programs, and may not hear that the button came
    /// up.
    nested: bool,
    /// When the pointer has been where it is for a while, if that matters, and which step is due then.
    rests: Option<(Instant, Rest)>,
    /// The pointer is over what is under it, and not over what lies beneath that; and that is a pixel aside.
    hears: bool,
    aside: bool,
    /// It is over for the host. The pointer stays taken until what is down comes up, or that would be told to a window
    /// that was never told of the press.
    over: bool,
}

/// Something that was let go over another program, which has yet to say whether it takes it.
pub(super) struct Offered {
    gives: Gives,
    at: (i32, i32),
    /// Until when it is waited for.
    until: Instant,
}

impl Drag {
    /// Whether what is down comes up with this.
    fn is_let_go(&self, event: &Event) -> bool {
        !self.over
            && match (event, self.holds) {
                (Event::XinputButtonRelease(event), Holds::Button(it)) => event.detail == it,
                (Event::XinputTouchEnd(event), Holds::Contact(it)) => event.detail == it,
                _ => false,
            }
    }

    /// Whether nothing more is said of what is down: of a contact, once the window it went down on is gone.
    fn is_unheard(&self) -> bool {
        self.from.is_none() && matches!(self.holds, Holds::Contact(_))
    }

    /// When something is to be done about what is carried, if nothing is heard of it until then.
    fn until(&self) -> Option<Instant> {
        if self.is_unheard() {
            return Some(Instant::now());
        }
        self.rests.filter(|_| !self.over).map(|(when, _)| when)
    }

    /// When something is to be done about a pointer that stays where it is, and what.
    fn looks_after_rest(&self) -> Option<(Instant, Rest)> {
        (self.nested && self.outside).then(|| (Instant::now() + RESTS, Rest::Hears))
    }
}

impl LetGo {
    /// Over this window of the program, or over none.
    fn of(over: Option<(usize, Point)>) -> Self {
        over.map_or(Self::Outside { was_seen: false }, Self::Over)
    }
}

/// The window under the pointer.
struct Icon {
    window: u32,
    depth: u8,
    /// The point of it that is under the pointer, in physical pixels.
    grip: (i32, i32),
    /// What it shows: the server's picture, what draws into it, and its size.
    picture: Option<(u32, u32, (u32, u32))>,
    /// Where it was last put, while it is shown.
    stands: Option<(i32, i32)>,
    /// The pointer is over it.
    hears: bool,
}

impl Icon {
    /// One that is held `grip` from its corner, in logical units.
    fn new(state: &mut State, grip: (i32, i32), scale: f64) -> Result<Self, String> {
        use super::failed;
        let clear = state.clear()?;
        let (conn, root) = (&*state.conn, &state.root);
        let (depth, visual) = clear.map_or((root.root_depth, root.root_visual), |(visual, _)| {
            (32, visual)
        });
        let window = conn.generate_id().map_err(failed)?;
        let mut made = CreateWindowAux::new()
            .override_redirect(1)
            .save_under(1)
            .border_pixel(0);
        if let Some((_, colours)) = clear {
            made = made.colormap(colours);
        }
        conn.create_window(
            depth,
            window,
            root.root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            visual,
            &made,
        )
        .map_err(failed)?;
        conn.change_property32(
            PropMode::REPLACE,
            window,
            state.atoms._NET_WM_WINDOW_TYPE,
            AtomEnum::ATOM,
            &[state.atoms._NET_WM_WINDOW_TYPE_DND],
        )
        .map_err(failed)?;
        let physical = |length: i32| (f64::from(length) * scale).round() as i32;
        hear(conn, window, false).map_err(failed)?;
        Ok(Self {
            window,
            depth,
            grip: (physical(grip.0), physical(grip.1)),
            picture: None,
            stands: None,
            hears: false,
        })
    }

    /// Shows `pixels` from now on. The server keeps them behind the window and paints them itself.
    fn paint(
        &mut self,
        conn: &XCBConnection,
        size: (u32, u32),
        pixels: &[u32],
    ) -> Result<(), x11rb::errors::ReplyOrIdError> {
        let known = self.picture.filter(|(.., kept)| *kept == size);
        let (pixmap, context, _) = match known {
            Some(known) => known,
            None => {
                self.forget(conn)?;
                let pixmap = conn.generate_id()?;
                conn.create_pixmap(
                    self.depth,
                    pixmap,
                    self.window,
                    size.0 as u16,
                    size.1 as u16,
                )?;
                let context = conn.generate_id()?;
                conn.create_gc(context, pixmap, &CreateGCAux::new())?;
                *self.picture.insert((pixmap, context, size))
            }
        };
        send(conn, (pixmap, context, self.depth), size.0, 0, pixels)?;
        let shows = xproto::ChangeWindowAttributesAux::new().background_pixmap(pixmap);
        conn.change_window_attributes(self.window, &shows)?;
        if known.is_none() {
            conn.configure_window(
                self.window,
                &ConfigureWindowAux::new().width(size.0).height(size.1),
            )?;
        }
        conn.clear_area(false, self.window, 0, 0, 0, 0)?;
        Ok(())
    }

    /// Has it under the pointer at `at`, once it has something to show.
    fn follow(
        &mut self,
        conn: &XCBConnection,
        at: (i32, i32),
    ) -> Result<(), x11rb::errors::ConnectionError> {
        let corner = (at.0 - self.grip.0, at.1 - self.grip.1);
        if self.picture.is_none() || self.stands == Some(corner) {
            return Ok(());
        }
        // A window manager may have raised another window since.
        let there = ConfigureWindowAux::new()
            .x(corner.0)
            .y(corner.1)
            .stack_mode(StackMode::ABOVE);
        conn.configure_window(self.window, &there)?;
        if self.stands.replace(corner).is_none() {
            conn.map_window(self.window)?;
        }
        Ok(())
    }

    /// Another thing is under the pointer.
    fn hide(&mut self, conn: &XCBConnection) {
        if self.stands.take().is_some() {
            let _ = conn.unmap_window(self.window);
        }
    }

    fn forget(&mut self, conn: &XCBConnection) -> Result<(), x11rb::errors::ConnectionError> {
        if let Some((pixmap, context, _)) = self.picture.take() {
            conn.free_gc(context)?;
            conn.free_pixmap(pixmap)?;
        }
        Ok(())
    }

    fn close(mut self, conn: &XCBConnection) {
        let _ = self.forget(conn);
        let _ = conn.destroy_window(self.window);
    }
}

/// Whether the pointer is over a window from now on, or over what lies beneath it.
fn hear(
    conn: &XCBConnection,
    window: u32,
    hears: bool,
) -> Result<(), x11rb::errors::ConnectionError> {
    if hears {
        conn.shape_mask(SO::SET, SK::INPUT, window, 0, 0, NONE)?;
    } else {
        let order = ClipOrdering::UNSORTED;
        conn.shape_rectangles(SO::SET, SK::INPUT, order, window, 0, 0, &[NOWHERE])?;
    }
    Ok(())
}

/// A window the pointer goes through while something is carried. What a window manager put around another is not the
/// program's, and it may say itself what of that the pointer is over, at any time: then it is told again, and that is what
/// comes back at the end.
pub(super) struct Deaf {
    window: u32,
    /// What of it the pointer was over; `None` is all.
    before: Option<Vec<Rectangle>>,
    /// How often it is told again until it is moved the next time. Metacity says it with every move; one that answers to
    /// every word is let have its way.
    left: u8,
}

impl Deaf {
    const AGAIN: u8 = 4;

    fn new(conn: &XCBConnection, window: u32) -> Self {
        let before = Self::asked(conn, window);
        let _ = conn.shape_select_input(window, true);
        let _ = hear(conn, window, false);
        Self {
            window,
            before,
            left: Self::AGAIN,
        }
    }

    /// What of a window the pointer is over, unless that is all of it.
    fn asked(conn: &XCBConnection, window: u32) -> Option<Vec<Rectangle>> {
        let (heard, size) = (
            conn.shape_get_rectangles(window, SK::INPUT).ok()?,
            conn.get_geometry(window).ok()?,
        );
        let (heard, size) = (heard.reply().ok()?.rectangles, size.reply().ok()?);
        let whole = |one: &Rectangle| {
            (one.x, one.y, one.width, one.height) == (0, 0, size.width, size.height)
        };
        (!matches!(&heard[..], [one] if whole(one))).then_some(heard)
    }

    fn end(self, conn: &XCBConnection) -> Result<(), x11rb::errors::ConnectionError> {
        conn.shape_select_input(self.window, false)?;
        let Some(before) = self.before else {
            return hear(conn, self.window, true);
        };
        let (kind, order) = (SK::INPUT, ClipOrdering::UNSORTED);
        conn.shape_rectangles(SO::SET, kind, order, self.window, 0, 0, &before)?;
        Ok(())
    }
}

/// Whether a window would have the keyboard. What is dragged out of the X server inside it Mutter has over the topmost
/// window there that would, whatever the pointer goes through: one that is carried has to say that it would not, or none
/// of Mutter's own programs is ever told.
pub(super) fn take_keyboard(
    conn: &XCBConnection,
    window: u32,
    takes: bool,
) -> Result<(), x11rb::errors::ConnectionError> {
    let mut hints = WmHints::new();
    hints.input = Some(takes);
    hints.set(conn, window)?;
    Ok(())
}

impl State {
    /// Takes the pointer that is down in the window at `at` for something that is carried. Returns whether it could.
    pub(super) fn begin_drag(&mut self, at: usize, held: port::Held) -> bool {
        if let Some(last) = self.drag.take() {
            self.end_drag(last);
        }
        let (device, pointer, scale, time) = (self.device, self.pointer, self.scale, self.time);
        let own = &mut self.windows[at];
        let holds = match held.pointer {
            PointerKind::Touch(id) => {
                let id = id as u32;
                // What it does from now on is not told to the window: it lifts from none.
                own.touches.retain(|touch| *touch != id);
                own.first.take_if(|first| *first == id);
                Holds::Contact(id)
            }
            _ => match self.pressed {
                Some(button) => Holds::Button(button),
                None => return false,
            },
        };
        let icon = match Icon::new(self, held.grip, scale) {
            Ok(icon) => icon,
            Err(error) => {
                log::warn!("what is carried is not shown: {error}");
                return false;
            }
        };
        let button = matches!(holds, Holds::Button(_));
        // A system that has the server inside it tells it of the pointer for the window that this went down in.
        let nested = button && self.is_nested();
        let from = (nested || !button).then(|| self.windows[at].window.clone());
        let mut drag = Drag {
            device,
            holds,
            icon,
            window: None,
            asked: None,
            stood: Vec::new(),
            from,
            gives: held.gives.and_then(|gives| Gives::new(self, gives)),
            at: pointer,
            time,
            outside: false,
            nested: false,
            rests: None,
            hears: false,
            aside: false,
            over: false,
        };
        if button && !self.take_pointer(device) {
            drag.icon.close(&self.conn);
            return false;
        }
        if let Some(gives) = &mut drag.gives {
            drag.nested = nested;
            if !drag.nested || self.is_here(device) {
                gives.offer(time);
            }
        }
        self.mouse = None;
        self.drag = Some(drag);
        true
    }

    /// Whether the server is inside another system.
    fn is_nested(&self) -> bool {
        matches!(self.conn.extension_information("XWAYLAND"), Ok(Some(_)))
    }

    /// Whether the pointer is over a window of the program now. It may have left them since it was last heard of.
    fn is_here(&self, device: u16) -> bool {
        let asked = self.conn.xinput_xi_query_pointer(self.root.root, device);
        let now = asked.ok().and_then(|asked| asked.reply().ok());
        now.is_some_and(|now| self.found(now.root_x, now.root_y).is_some())
    }

    /// Takes the pointer for the whole screen, and the keyboard with it: Escape has to be heard here whichever program
    /// has the keyboard. Without the pointer nothing can be carried.
    fn take_pointer(&mut self, device: u16) -> bool {
        let mask = XIEventMask::MOTION | XIEventMask::BUTTON_PRESS | XIEventMask::BUTTON_RELEASE;
        let (cursor, root) = (self.shape(Cursor::Grabbing), self.root.root);
        let (now, conn) = (GrabMode::ASYNC, &*self.conn);
        let pointer = conn.xinput_xi_grab_device(
            root,
            CURRENT_TIME,
            cursor,
            device,
            now,
            now,
            GrabOwner::OWNER,
            &[mask.into()],
        );
        let keyboard = conn.grab_keyboard(true, root, CURRENT_TIME, now, now);
        let taken = |status| status == GrabStatus::SUCCESS;
        let pointer = pointer
            .ok()
            .and_then(|asked| asked.reply().ok())
            .is_some_and(|reply| taken(reply.status));
        let _ = keyboard.map(|asked| asked.reply());
        if !pointer {
            let _ = conn.ungrab_keyboard(CURRENT_TIME);
        }
        pointer
    }

    /// Lets go of the pointer. The server says then which window it is over.
    fn end_drag(&mut self, drag: Drag) {
        self.settle_hearing();
        if matches!(drag.holds, Holds::Button(_)) {
            let _ = self.conn.xinput_xi_ungrab_device(CURRENT_TIME, drag.device);
            let _ = self.conn.ungrab_keyboard(CURRENT_TIME);
        }
        drag.icon.close(&self.conn);
        (self.mouse, self.grip) = (None, None);
    }

    /// Shows `pixels` under the pointer from now on, unless a window stands there.
    pub(super) fn paint_drag(&mut self, size: (u32, u32), pixels: &[u32]) {
        if let Some(drag) = &mut self.drag
            && let Err(error) = drag.icon.paint(&self.conn, size, pixels)
        {
            log::warn!("what is carried is not shown: {error}");
        }
    }

    /// The window the host has stand under the pointer from now on, or none: then there is the picture.
    pub(super) fn lead(&mut self, held: Option<(u32, (i32, i32))>) {
        let open = held.and_then(|(key, _)| self.keyed(key));
        let stands = open.map(|at| self.windows[at].origin);
        let Some(drag) = self.drag.as_mut().filter(|drag| !drag.over) else {
            return;
        };
        drag.window = held;
        if let (Some((key, _)), Some(corner), Some(at)) = (held, stands, open)
            && drag.stood.iter().all(|(known, _)| *known != key)
        {
            drag.stood.push((key, corner));
            let above = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
            let _ = (self.conn).configure_window(self.windows[at].window.id(), &above);
        }
    }

    /// The window that stands under the pointer, and where the corner of its content is to be for that.
    pub(super) fn led(&self) -> Option<(u32, (i32, i32))> {
        let drag = self.drag.as_ref().filter(|drag| !drag.over)?;
        let (key, grip) = drag.window?;
        let pixels = |length: i32| (f64::from(length) * self.scale).round() as i32;
        let aside = i32::from(drag.aside);
        let (x, y) = (drag.at.0 - pixels(grip.0), drag.at.1 - pixels(grip.1));
        Some((key, (x + aside, y)))
    }

    /// Whether the window at `at` is the one that stands under the pointer, or belongs to that.
    fn is_led(&self, at: usize) -> bool {
        let drag = self.drag.as_ref().filter(|drag| !drag.over);
        let led = drag.and_then(|drag| drag.window).map(|(key, _)| key);
        led == Some(self.windows[self.seat(at)].window.key)
    }

    /// The pointer goes through the picture, or through the window that is carried and what is attached to it, so that the
    /// server names what lies beneath, and is over every other window.
    pub(super) fn settle_hearing(&mut self) {
        let hears = self.drag.as_ref().is_none_or(|drag| drag.hears);
        let offered = |drag: &Drag| drag.nested && drag.outside;
        let offered = self.drag.as_ref().is_some_and(offered);
        if let Some(drag) = &mut self.drag
            && std::mem::replace(&mut drag.icon.hears, hears) != hears
        {
            let _ = hear(&self.conn, drag.icon.window, hears);
        }
        for at in 0..self.windows.len() {
            let led = self.is_led(at);
            // The server asks the outermost window first, and that is only what a window manager put around this one, perhaps
            // while it is carried. Said to this one too, some window managers would answer to that with what they make of it.
            if led && !hears {
                let top = self.top(at);
                if !self.windows[at].deaf.iter().any(|one| one.window == top) {
                    let deaf = Deaf::new(&self.conn, top);
                    self.windows[at].deaf.push(deaf);
                }
            } else {
                for deaf in std::mem::take(&mut self.windows[at].deaf) {
                    let _ = deaf.end(&self.conn);
                }
            }
            let own = &mut self.windows[at];
            // One that appears is given the keyboard first. And Mutter has to find a window of this program first: what it
            // finds is told nothing if it was also the last that something was over, though that was another time.
            let aloof = offered && led && own.shown && own.attached.is_none();
            if std::mem::replace(&mut own.aloof, aloof) != aloof {
                let _ = take_keyboard(&self.conn, own.window.id(), !aloof);
            }
        }
    }

    /// What the pointer is over of a window changed that it is to go through: a window manager drew what it put around it.
    pub(super) fn reshaped(&mut self, event: &shape::NotifyEvent) {
        let nowhere = (NOWHERE.x, NOWHERE.y);
        let ours = (event.extents_x, event.extents_y) == nowhere;
        let mut deaf = self.windows.iter_mut().flat_map(|own| &mut own.deaf);
        let Some(deaf) = deaf.find(|one| one.window == event.affected_window) else {
            return;
        };
        if ours || event.shape_kind != SK::INPUT || deaf.left == 0 {
            return;
        }
        // The second of two changes in a row is heard of once the first was answered. It is as this program said then, and
        // that is not what is to come back.
        let before = Deaf::asked(&self.conn, deaf.window);
        if matches!(before.as_deref(), Some([one]) if (one.x, one.y) == nowhere) {
            return;
        }
        deaf.left -= 1;
        deaf.before = before;
        let _ = hear(&self.conn, deaf.window, false);
    }

    /// Has what is carried under the pointer: the window that stands for it, once that is open, or the picture.
    pub(super) fn place_drag(&mut self) {
        let led = self.led();
        let Some(drag) = self.drag.as_mut().filter(|drag| !drag.over) else {
            return;
        };
        let Some(there) = led else {
            let at = (drag.at.0 + i32::from(drag.aside), drag.at.1);
            let _ = drag.icon.follow(&self.conn, at);
            self.settle_hearing();
            let _ = self.conn.flush();
            return;
        };
        drag.icon.hide(&self.conn);
        let asked = drag.asked.replace(there);
        self.settle_hearing();
        if asked != Some(there) {
            for deaf in self.windows.iter_mut().flat_map(|own| &mut own.deaf) {
                deaf.left = Deaf::AGAIN;
            }
            match self.keyed(there.0) {
                Some(at) => self.move_to(at, there.1),
                None => self.unasked(),
            }
        }
        let _ = self.conn.flush();
    }

    /// The window under the pointer opened, or is not open: where it stands was not asked of it.
    pub(super) fn unasked(&mut self) {
        if let Some(drag) = &mut self.drag {
            drag.asked = None;
        }
    }

    /// The host lets go of the window at `at`. If the carrying began in that one and hears of the pointer through it, it
    /// stays for the server, and nobody sees it. Where it could not be hidden it goes, and nothing is heard until a button
    /// that is down comes up; of a contact nothing more is.
    pub(super) fn keep_for_drag(&mut self, at: usize) {
        let from = self.drag.as_ref().and_then(|drag| drag.from.as_ref());
        let gone = &self.windows[at];
        if !from.is_some_and(|from| Arc::ptr_eq(from, &gone.window)) {
            return;
        }
        let (managed, window) = (gone.managed, gone.window.clone());
        // A system that has the server inside it, and is not asked where windows are, goes on showing it.
        if managed && self.is_nested() && !self.manager().places {
            if let Some(drag) = &mut self.drag {
                drag.from = None;
            }
            return;
        }
        if !managed {
            let (width, height) = window.shared().size;
            let away = ConfigureWindowAux::new()
                .x(-(width as i32))
                .y(-(height as i32));
            let _ = self.conn.configure_window(window.id(), &away);
            return;
        }
        // A server shows what the shape of a window has of it. A compositor may go on showing what it had of it, as Mutter
        // does with one that is drawn no more, but looks at how opaque it is.
        let top = self.top(at);
        let (kind, order) = (SK::BOUNDING, ClipOrdering::UNSORTED);
        let conn = &*self.conn;
        let _ = conn.shape_rectangles(SO::SET, kind, order, top, 0, 0, &[NOWHERE]);
        let opacity = self.atoms._NET_WM_WINDOW_OPACITY;
        let (replace, number) = (PropMode::REPLACE, AtomEnum::CARDINAL);
        let _ = conn.change_property32(replace, window.id(), opacity, number, &[0]);
    }

    /// The person thought better of it: windows that stood somewhere before they were carried go back there. One that is
    /// not open now may be opened again at once, and opens there.
    fn put_back(&mut self, stood: Vec<(u32, (i32, i32))>) {
        for (key, corner) in &stood {
            if let Some(at) = self.keyed(*key) {
                self.move_to(at, *corner);
            }
        }
        self.returns = stood;
    }

    /// Tells the program under the pointer where that is, once for all the server said together, and looks after a pointer
    /// at rest.
    pub(super) fn follow_drag<T: Render>(&mut self, host: &mut Host<T>) {
        if (self.offered.as_ref()).is_some_and(|offered| offered.until <= Instant::now()) {
            self.settle_offered(host);
        }
        if self.drag.as_ref().is_some_and(Drag::is_unheard) {
            return self.finish_drag(host, LetGo::Unheard);
        }
        let Some(drag) = self.drag.as_mut().filter(|drag| !drag.over) else {
            return;
        };
        let looks = drag.outside && !drag.hears;
        if let Some(gives) = drag.gives.as_mut().filter(|_| looks) {
            gives.follow(drag.at, drag.time);
        }
        let rests = drag.rests.take_if(|(when, _)| *when <= Instant::now());
        if let Some((_, step)) = rests {
            self.rest_drag(host, step);
        }
        let _ = self.conn.flush();
    }

    /// The pointer rests outside of the program's windows, on a server inside another system.
    ///
    /// Where nothing takes what is carried, Mutter ends the drag it has for this one before it passes on that the button
    /// came up, and has nobody to pass that on to then. The server makes up for it with the next of its windows that the
    /// pointer comes over: so what is under it already lets it come over itself. As long as the button is down nothing
    /// comes of that. What is under a pointer at rest Mutter looks at again when a window moves, so that goes a pixel
    /// aside, and back.
    ///
    /// What takes it is told in time that it was let go, and would be told that the pointer left it.
    fn rest_drag<T: Render>(&mut self, host: &mut Host<T>, step: Rest) {
        let Some(drag) = &self.drag else { return };
        let at = drag.at;
        if step == Rest::Hears && drag.gives.as_ref().is_some_and(Gives::may_be_taken) {
            return;
        }
        if step == Rest::Hears
            && let Some(over) = self.found(at.0 << 16, at.1 << 16)
        {
            return self.drag_over(host, Some(over));
        }
        let Some(drag) = &mut self.drag else { return };
        let next = match step {
            Rest::Hears => {
                drag.hears = true;
                Rest::Moves
            }
            Rest::Moves => {
                drag.aside = true;
                Rest::Stands
            }
            Rest::Stands => {
                drag.aside = false;
                return;
            }
        };
        drag.rests = Some((Instant::now() + RESTS, next));
    }

    /// When something is to be done about what is carried, if nothing is heard of it until then.
    pub(super) fn carry_deadline(&self) -> Option<Instant> {
        let drag = self.drag.as_ref().and_then(Drag::until);
        let offered = self.offered.as_ref().map(|offered| offered.until);
        drag.into_iter().chain(offered).min()
    }

    /// What other programs say of what is carried, or was given, to the window that stands for it. Returns whether the
    /// event is that.
    pub(super) fn gave<T: Render>(&mut self, host: &mut Host<T>, event: &Event) -> bool {
        let window = match event {
            Event::ClientMessage(event) => event.window,
            Event::SelectionRequest(event) => event.owner,
            Event::SelectionClear(event) => event.owner,
            _ => return false,
        };
        if let Some(drag) = &mut self.drag
            && let Some(gives) = drag.gives.as_mut().filter(|gives| gives.is(window))
        {
            gives.hear(event);
            gives.tell();
            if !gives.may_be_taken() && !drag.hears && drag.rests.is_none() {
                drag.rests = drag.looks_after_rest();
            }
        } else if let Some(offered) = &mut self.offered
            && offered.gives.is(window)
        {
            offered.gives.hear(event);
            self.settle_offered(host);
        } else if let Some(given) = &mut self.given
            && given.is(window)
        {
            if given.hear(event) == Heard::Finished {
                self.given = None;
            }
        } else {
            return false;
        }
        true
    }

    /// Ends for the host what was let go over another program, once that said whether it takes it, or for too long
    /// nothing.
    fn settle_offered<T: Render>(&mut self, host: &mut Host<T>) {
        let Some(mut offered) = self.offered.take() else {
            return;
        };
        let end = match offered.gives.let_go() {
            None if Instant::now() < offered.until => {
                self.offered = Some(offered);
                return;
            }
            Some(true) => {
                self.given = Some(offered.gives);
                CarryEnd::Given
            }
            _ => {
                offered.gives.leave();
                CarryEnd::Left {
                    position: Some(offered.at),
                }
            }
        };
        host.carry_end(end);
        self.turned(host);
    }

    /// The person goes on with something else. A program that has not said by now whether it takes what was let go over it
    /// does not: what comes next may be carried too, and its end is not to be heard before this one.
    pub(super) fn done_waiting<T: Render>(&mut self, host: &mut Host<T>) {
        if let Some(offered) = &mut self.offered {
            offered.until = Instant::now();
            self.settle_offered(host);
        }
    }

    /// What the server says while something is carried. Returns whether it is about that and about nothing else.
    pub(super) fn dragged<T: Render>(
        &mut self,
        host: &mut Host<T>,
        event: &Event,
    ) -> Result<bool, String> {
        if self.drag.as_ref().is_some_and(|drag| drag.is_let_go(event)) {
            // A window that comes out from where it stood in this very turn opens while it is known where it is held.
            host.sync_windows(Some(self))?;
            self.carry_out(host);
        }
        let Some(drag) = &mut self.drag else {
            return Ok(false);
        };
        match (event, drag.holds) {
            (Event::XinputMotion(event), Holds::Button(button)) => {
                (drag.hears, drag.aside) = (false, false);
                drag.at = (event.root_x >> 16, event.root_y >> 16);
                drag.time = event.time;
                // A server inside another system does not always hear that a button came up.
                let word = event.button_mask.get(button as usize / 32);
                if word.is_some_and(|word| word >> (button % 32) & 1 == 0) {
                    self.finish_drag(host, LetGo::Unheard);
                } else {
                    let over = self.under(event);
                    self.drag_over(host, over);
                }
            }
            (Event::XinputButtonRelease(event), Holds::Button(button)) => {
                if event.detail == button
                    && !event.flags.contains(PointerEventFlags::POINTER_EMULATED)
                {
                    let at = (event.root_x >> 16, event.root_y >> 16);
                    self.pressed = None;
                    // It is told of late when the pointer had to come over a window for it, and was let go where it was
                    // last heard of. What was found there then counts: the system has put away what stood for its own
                    // windows. If the pointer went on in between, nothing took it.
                    if drag.nested && drag.outside && (drag.hears || drag.at != at) {
                        if let Some(gives) = drag.gives.as_mut().filter(|_| drag.at != at) {
                            gives.leave();
                        }
                        self.finish_drag(host, LetGo::Outside { was_seen: true });
                        return Ok(true);
                    }
                    drag.at = at;
                    drag.time = event.time;
                    let over = self.under(event);
                    self.finish_drag(host, LetGo::of(over));
                }
            }
            (Event::XinputTouchUpdate(event), Holds::Contact(id)) if event.detail == id => {
                drag.at = (event.root_x >> 16, event.root_y >> 16);
                drag.time = event.time;
                let over = self.found(event.root_x, event.root_y);
                self.drag_over(host, over);
            }
            (Event::XinputTouchEnd(event), Holds::Contact(id)) if event.detail == id => {
                drag.at = (event.root_x >> 16, event.root_y >> 16);
                drag.time = event.time;
                let over = self.found(event.root_x, event.root_y);
                self.finish_drag(host, LetGo::of(over));
            }
            // The pointer is the carrying's: nothing is pressed with another button of it, and it comes over no window.
            (
                Event::XinputButtonPress(_) | Event::XinputEnter(_) | Event::XinputLeave(_),
                Holds::Button(_),
            ) => {}
            (Event::KeyPress(event), _) => {
                let key = u32::from(event.detail).checked_sub(8);
                if key.is_none_or(|key| self.keyboard.symbol(key) != ESCAPE) {
                    return Ok(false);
                }
                if let Some(drag) = self.drag.as_mut().filter(|drag| !drag.over) {
                    drag.over = true;
                    if let Some(mut gives) = drag.gives.take() {
                        gives.leave();
                    }
                    drag.icon.hide(&self.conn);
                    let stood = std::mem::take(&mut drag.stood);
                    self.settle_hearing();
                    self.put_back(stood);
                    host.carry_end(CarryEnd::Cancelled);
                    self.turned(host);
                }
            }
            (Event::KeyRelease(event), _) => {
                let key = u32::from(event.detail).checked_sub(8);
                return Ok(key.is_some_and(|key| self.keyboard.symbol(key) == ESCAPE));
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The window of the program the server names under the pointer, and where in it. What is carried is none: that heard
    /// it only for something to be said at all, and hears it no more.
    fn under(&mut self, event: &ButtonPressEvent) -> Option<(usize, Point)> {
        self.settle_hearing();
        let at = self.at(event.event)?;
        if self.is_led(at) {
            return self.found(event.root_x, event.root_y);
        }
        Some((at, place(event.event_x, event.event_y)))
    }

    /// The window of the program under a contact, which the server has to be asked for: what it says of a contact is
    /// said to the window it went down on.
    fn found(&self, x: i32, y: i32) -> Option<(usize, Point)> {
        let root = self.root.root;
        let (x, y) = place(x, y);
        let mut over = root;
        // A window manager puts a window into one of its own, and that seldom into another.
        for _ in 0..4 {
            let asked = self
                .conn
                .translate_coordinates(root, over, x as i16, y as i16);
            let on = asked.ok()?.reply().ok()?;
            if on.child == NONE {
                return None;
            }
            if let Some(at) = self.at(on.child) {
                let origin = self.windows[at].origin;
                return Some((at, (x - origin.0 as f32, y - origin.1 as f32)));
            }
            over = on.child;
        }
        None
    }

    fn drag_over<T: Render>(&mut self, host: &mut Host<T>, over: Option<(usize, Point)>) {
        let Some(drag) = self.drag.as_mut().filter(|drag| !drag.over) else {
            return;
        };
        drag.outside = over.is_none();
        drag.rests = drag.looks_after_rest();
        if let Some(gives) = drag.gives.as_mut().filter(|_| !drag.outside) {
            gives.leave();
            gives.offer(drag.time);
        }
        match over.and_then(|over| self.brought(host, over)) {
            Some(point) => {
                host.carry_over(None, point);
            }
            None => host.carry_away(),
        }
        self.turned(host);
    }

    /// What was carried is let go.
    fn finish_drag<T: Render>(&mut self, host: &mut Host<T>, place: LetGo) {
        // It stays where it is let go.
        self.place_drag();
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        let (at, ended, mut gives) = (drag.at, drag.over, drag.gives.take());
        let stood = std::mem::take(&mut drag.stood);
        // What is there is looked for as long as the pointer goes through what is carried.
        match (&place, &mut gives) {
            (LetGo::Outside { was_seen: true }, Some(gives)) => gives.check(),
            (LetGo::Outside { .. }, Some(gives)) => gives.follow(at, drag.time),
            (_, Some(gives)) => gives.leave(),
            _ => {}
        }
        self.end_drag(drag);
        if ended {
            return;
        }
        if matches!(place, LetGo::Unheard) {
            self.put_back(stood);
        }
        if let (LetGo::Outside { .. }, Some(gives)) = (&place, gives) {
            let until = Instant::now() + ANSWERS;
            self.offered = Some(Offered { gives, at, until });
            return self.settle_offered(host);
        }
        let end = match place {
            LetGo::Unheard => CarryEnd::Cancelled,
            LetGo::Over(over)
                if self
                    .brought(host, over)
                    .is_some_and(|point| host.carry_drop(None, point)) =>
            {
                CarryEnd::Taken
            }
            LetGo::Over(_) | LetGo::Outside { .. } => CarryEnd::Left { position: Some(at) },
        };
        host.carry_end(end);
        self.turned(host);
    }

    /// Has the window at `at` at hand, and returns the place in its scene. `None` for a window that is said nothing.
    fn brought<T: Render>(
        &self,
        host: &mut Host<T>,
        (at, (x, y)): (usize, Point),
    ) -> Option<Point> {
        let own: &Own = &self.windows[at];
        if !host.turn_to(own.window.key) {
            return None;
        }
        let unit = host.pointer_scale()?;
        Some((x / unit, y / unit))
    }

    /// The end of the host's turn.
    fn turned<T: Render>(&mut self, host: &mut Host<T>) {
        host.after_event();
        self.carry_out(host);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held_by(holds: Holds) -> Drag {
        Drag {
            device: 2,
            holds,
            icon: Icon {
                window: NONE,
                depth: 32,
                grip: (0, 0),
                picture: None,
                stands: None,
                hears: false,
            },
            window: None,
            asked: None,
            stood: Vec::new(),
            from: None,
            gives: None,
            at: (0, 0),
            time: 0,
            outside: true,
            nested: true,
            rests: None,
            hears: false,
            aside: false,
            over: false,
        }
    }

    #[test]
    fn what_the_person_gave_up_wakes_nobody_until_it_is_let_go() {
        let mut drag = held_by(Holds::Button(1));
        assert_eq!(drag.until(), None);
        drag.rests = drag.looks_after_rest();
        assert!(drag.until().is_some());
        drag.over = true;
        assert_eq!(drag.until(), None);
    }

    #[test]
    fn a_contact_is_not_waited_for_once_its_window_is_gone() {
        // Of a button the server tells whoever has the pointer.
        assert_eq!(held_by(Holds::Button(1)).until(), None);
        let until = held_by(Holds::Contact(7)).until();
        assert!(until.is_some_and(|until| until <= Instant::now()));
    }
}
