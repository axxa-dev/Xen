//! Something the application carries from one window to another on X11 (D-0051), or to another program (D-0055).
//!
//! The program follows the pointer itself, and other programs hear nothing of it. It takes the pointer for the whole
//! screen, and the server goes on naming the program's own window under it, or the screen where another program's or
//! none is: so no question is asked on the way, and a window that closes takes nothing with it. What is seen under the
//! pointer is a window that the pointer goes through. Only where there is something to give does another program under
//! the pointer hear of it (`gives.rs`).
use super::{
    Own, State,
    gives::{Gives, Heard},
    place,
};
use crate::{
    CarryEnd, Cursor, Render,
    host::{Host, port},
    input::{Point, PointerKind},
};
use std::time::{Duration, Instant};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::{Connection as _, RequestConnection as _},
    protocol::{
        Event,
        shape::{ConnectionExt as _, SK, SO},
        xinput::{ConnectionExt as _, GrabOwner, PointerEventFlags, XIEventMask},
        xproto::{
            self, AtomEnum, ClipOrdering, ConfigureWindowAux, ConnectionExt as _, CreateGCAux,
            CreateWindowAux, GrabMode, GrabStatus, ImageFormat, PropMode, Rectangle, StackMode,
            WindowClass,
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

/// What is down while something is carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holds {
    Button(u32),
    /// A contact, and the key of the window it went down on: what it does is said to that one, wherever it is.
    Contact(u32, u32),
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
    /// The picture takes the pointer.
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
    /// Where it was last put.
    stands: Option<(i32, i32)>,
    /// The pointer is over it, and not over what is under it.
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
        let mut icon = Self {
            window,
            depth,
            grip: (physical(grip.0), physical(grip.1)),
            picture: None,
            stands: None,
            hears: true,
        };
        icon.hear(conn, false).map_err(failed)?;
        Ok(icon)
    }

    /// Whether the pointer is over it from now on, or over what is under it.
    fn hear(
        &mut self,
        conn: &XCBConnection,
        hears: bool,
    ) -> Result<(), x11rb::errors::ConnectionError> {
        if std::mem::replace(&mut self.hears, hears) == hears {
            return Ok(());
        }
        // The server keeps to the size of the window.
        let all = [Rectangle {
            x: 0,
            y: 0,
            width: u16::MAX,
            height: u16::MAX,
        }];
        conn.shape_rectangles(
            SO::SET,
            SK::INPUT,
            ClipOrdering::UNSORTED,
            self.window,
            0,
            0,
            if hears { &all } else { &[] },
        )?;
        Ok(())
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
        // As many rows at a time as one request may carry.
        let row = size.0 as usize;
        let rows = (conn.maximum_request_bytes().saturating_sub(64) / (row * 4)).max(1);
        for (at, part) in pixels.chunks(row * rows).enumerate() {
            conn.put_image(
                ImageFormat::Z_PIXMAP,
                pixmap,
                context,
                size.0 as u16,
                (part.len() / row) as u16,
                0,
                (at * rows) as i16,
                0,
                self.depth,
                bytemuck::cast_slice(part),
            )?;
        }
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

impl State {
    /// Takes the pointer that is down in the window at `at` for something that is carried. Returns whether it could.
    pub(super) fn begin_drag(&mut self, at: usize, held: port::Held) -> bool {
        if let Some(last) = self.drag.take() {
            self.end_drag(last);
        }
        let own = &mut self.windows[at];
        let (device, pointer, scale, time) = {
            let shared = own.window.shared();
            (shared.device, shared.pointer, shared.scale, shared.time)
        };
        let holds = match held.pointer {
            PointerKind::Touch(id) => {
                let id = id as u32;
                // What it does from now on is not told to the window: it lifts from none.
                own.touches.retain(|touch| *touch != id);
                own.first.take_if(|first| *first == id);
                Holds::Contact(id, own.window.key)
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
        let mut drag = Drag {
            device,
            holds,
            icon,
            gives: held.gives.and_then(|gives| Gives::new(self, gives)),
            at: pointer,
            time,
            outside: false,
            nested: false,
            rests: None,
            over: false,
        };
        if matches!(holds, Holds::Button(_)) && !self.take_pointer(device) {
            drag.icon.close(&self.conn);
            return false;
        }
        if let Some(gives) = &mut drag.gives {
            drag.nested = matches!(holds, Holds::Button(_)) && self.is_nested();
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
        if matches!(drag.holds, Holds::Button(_)) {
            let _ = self.conn.xinput_xi_ungrab_device(CURRENT_TIME, drag.device);
            let _ = self.conn.ungrab_keyboard(CURRENT_TIME);
        }
        drag.icon.close(&self.conn);
        self.mouse = None;
    }

    /// Shows `pixels` under the pointer from now on.
    pub(super) fn paint_drag(&mut self, size: (u32, u32), pixels: &[u32]) {
        if let Some(drag) = &mut self.drag {
            let shown = drag
                .icon
                .paint(&self.conn, size, pixels)
                .and_then(|()| Ok(drag.icon.follow(&self.conn, drag.at)?));
            if let Err(error) = shown {
                log::warn!("what is carried is not shown: {error}");
            }
        }
    }

    /// Moves what is under the pointer after it, and tells the program there, once for all the server said together.
    pub(super) fn follow_drag<T: Render>(&mut self, host: &mut Host<T>) {
        if (self.offered.as_ref()).is_some_and(|offered| offered.until <= Instant::now()) {
            self.settle_offered(host);
        }
        let Some(drag) = &mut self.drag else { return };
        if let Holds::Contact(_, window) = drag.holds
            && self.windows.iter().all(|own| own.window.key != window)
        {
            // Of a contact nothing more is said once its window is gone.
            self.finish_drag(host, LetGo::Unheard);
        } else if !drag.over {
            let _ = drag.icon.follow(&self.conn, drag.at);
            let looks = drag.outside && !drag.icon.hears;
            if let Some(gives) = drag.gives.as_mut().filter(|_| looks) {
                gives.follow(drag.at, drag.time);
            }
            let rests = drag.rests.take_if(|(when, _)| *when <= Instant::now());
            if let Some((_, step)) = rests {
                self.rest_drag(host, step);
            }
            let _ = self.conn.flush();
        }
    }

    /// The pointer rests outside of the program's windows, on a server inside another system.
    ///
    /// Where nothing takes what is carried, Mutter ends the drag it has for this one before it passes on that the button
    /// came up, and has nobody to pass that on to then. The server makes up for it with the next of its windows that the
    /// pointer comes over: so the picture, which is there already, lets it come over itself. As long as the button is
    /// down nothing comes of that. What is under a pointer at rest Mutter looks at again when a window moves, so the
    /// picture goes a pixel aside, and back.
    fn rest_drag<T: Render>(&mut self, host: &mut Host<T>, step: Rest) {
        let Some(at) = self.drag.as_ref().map(|drag| drag.at) else {
            return;
        };
        if step == Rest::Hears
            && let Some(over) = self.found(at.0 << 16, at.1 << 16)
        {
            return self.drag_over(host, Some(over));
        }
        let Some(drag) = &mut self.drag else { return };
        let next = match step {
            Rest::Hears => {
                let _ = drag.icon.hear(&self.conn, true);
                Rest::Moves
            }
            Rest::Moves => {
                let _ = drag.icon.follow(&self.conn, (at.0 + 1, at.1));
                Rest::Stands
            }
            // It follows the pointer in every turn, and has done so in this one.
            Rest::Stands => return,
        };
        drag.rests = Some((Instant::now() + RESTS, next));
    }

    /// When something is to be done about what is carried, if nothing is heard of it until then.
    pub(super) fn carry_deadline(&self) -> Option<Instant> {
        let rests = self.drag.as_ref().and_then(|drag| drag.rests);
        let rests = rests.map(|(when, _)| when);
        let offered = self.offered.as_ref().map(|offered| offered.until);
        rests.into_iter().chain(offered).min()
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
        let drag = self.drag.as_mut().and_then(|drag| drag.gives.as_mut());
        if let Some(gives) = drag.filter(|gives| gives.is(window)) {
            gives.hear(event);
            gives.tell();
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
    pub(super) fn dragged<T: Render>(&mut self, host: &mut Host<T>, event: &Event) -> bool {
        let Some(drag) = &mut self.drag else {
            return false;
        };
        match (event, drag.holds) {
            (Event::XinputMotion(event), Holds::Button(button)) => {
                let _ = drag.icon.hear(&self.conn, false);
                drag.at = (event.root_x >> 16, event.root_y >> 16);
                drag.time = event.time;
                // A server inside another system does not always hear that a button came up.
                let word = event.button_mask.get(button as usize / 32);
                if word.is_some_and(|word| word >> (button % 32) & 1 == 0) {
                    self.finish_drag(host, LetGo::Unheard);
                } else {
                    let over = self.under(event.event, event.event_x, event.event_y);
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
                    if drag.nested && drag.outside && (drag.icon.hears || drag.at != at) {
                        if let Some(gives) = drag.gives.as_mut().filter(|_| drag.at != at) {
                            gives.leave();
                        }
                        self.finish_drag(host, LetGo::Outside { was_seen: true });
                        return true;
                    }
                    drag.at = at;
                    drag.time = event.time;
                    let over = self.under(event.event, event.event_x, event.event_y);
                    self.finish_drag(host, LetGo::of(over));
                }
            }
            (Event::XinputTouchUpdate(event), Holds::Contact(id, _)) if event.detail == id => {
                drag.at = (event.root_x >> 16, event.root_y >> 16);
                drag.time = event.time;
                let over = self.found(event.root_x, event.root_y);
                self.drag_over(host, over);
            }
            (Event::XinputTouchEnd(event), Holds::Contact(id, _)) if event.detail == id => {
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
                    return false;
                }
                if let Some(drag) = self.drag.as_mut().filter(|drag| !drag.over) {
                    drag.over = true;
                    if let Some(mut gives) = drag.gives.take() {
                        gives.leave();
                    }
                    let _ = self.conn.unmap_window(drag.icon.window);
                    host.carry_end(CarryEnd::Cancelled);
                    self.turned(host);
                }
            }
            (Event::KeyRelease(event), _) => {
                let key = u32::from(event.detail).checked_sub(8);
                return key.is_some_and(|key| self.keyboard.symbol(key) == ESCAPE);
            }
            _ => return false,
        }
        true
    }

    /// The window of the program the server names under the pointer, and where in it.
    fn under(&self, window: u32, x: i32, y: i32) -> Option<(usize, Point)> {
        Some((self.at(window)?, place(x, y)))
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
        drag.rests = (drag.nested && drag.outside).then(|| (Instant::now() + RESTS, Rest::Hears));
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
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        let (at, time, ended, gives) = (drag.at, drag.time, drag.over, drag.gives.take());
        self.end_drag(drag);
        if ended {
            return;
        }
        if let Some(mut gives) = gives {
            if let LetGo::Outside { was_seen } = place {
                if was_seen {
                    gives.check();
                } else {
                    gives.follow(at, time);
                }
                let until = Instant::now() + ANSWERS;
                self.offered = Some(Offered { gives, at, until });
                return self.settle_offered(host);
            }
            gives.leave();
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
