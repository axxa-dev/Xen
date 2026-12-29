//! What a window asks of whoever shows it, wherever that is (D-0059): the desktop, the application for a window that
//! belongs to another, the other side of an outlet. And whose clipboard a paste in it is about.
use super::Host;
use crate::{Render, WindowCommand, clipboard, window::Stand};

/// Who used a window last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Who {
    /// Whoever is at this desktop.
    Here,
    /// Somebody at the outlet that shows the window called so.
    There(u32),
}

impl<T: Render> Host<T> {
    /// Does what the application asked of the window at hand, or has it done by whoever shows the window.
    pub(super) fn command(&mut self, command: WindowCommand) {
        match command {
            WindowCommand::Close => {
                self.own.closing = true;
                return;
            }
            WindowCommand::Paste | WindowCommand::PastePrimary => return self.paste(command),
            // To the system it may have had the keyboard all along, while one that belongs to it was typed in.
            WindowCommand::Focus => self.take_keyboard(),
            WindowCommand::Leave if self.leave_keyboard() => return,
            _ => {}
        }
        if self.own.has_parent() {
            return self.command_held(command);
        }
        if let Some(outlet) = &self.own.outlet {
            return outlet.ask(command, self.own.key);
        }
        let Some((win, _)) = &self.own.active else {
            return;
        };
        match command {
            WindowCommand::Minimize => win.minimize(),
            WindowCommand::ToggleMaximize => win.set_maximized(!win.is_maximized()),
            WindowCommand::Maximize(maximized) => win.set_maximized(maximized),
            WindowCommand::Fullscreen(fullscreen) => win.set_fullscreen(fullscreen),
            WindowCommand::Visible(visible) => win.set_visible(visible),
            WindowCommand::Focus => self.come_forward(),
            WindowCommand::Attention => win.request_attention(),
            WindowCommand::Size(width, height) => win.request_size(width, height),
            WindowCommand::Position(x, y) => win.set_position(x, y),
            WindowCommand::Level(level) => win.set_level(level),
            // The pointer that would take it along is not at the place it stands in.
            WindowCommand::Drag | WindowCommand::Resize(_) if self.own.hand.mirrored => {}
            WindowCommand::Drag => win.drag(),
            WindowCommand::Resize(edge) => win.drag_resize(edge),
            WindowCommand::Close
            | WindowCommand::Leave
            | WindowCommand::Paste
            | WindowCommand::PastePrimary => {}
        }
    }

    /// The same of a window that belongs to another.
    fn command_held(&mut self, command: WindowCommand) {
        match command {
            WindowCommand::Focus => {
                let seat = self.seat(self.own.key);
                match self.find(seat) {
                    // It comes to the front of the desktop as one that stands alone does.
                    Some(one) if one.is_on_desktop() && !one.keyboard.here => {
                        self.within(seat, Self::come_forward);
                    }
                    _ => self.focus_seat(seat),
                }
            }
            // Whoever does not look at it sees the window it belongs to, at best.
            WindowCommand::Attention => {
                let first = self.first(self.own.key);
                if first != self.own.key {
                    self.within(first, |host| host.command(command));
                }
            }
            WindowCommand::Drag => self.hold(None),
            WindowCommand::Resize(edge) => self.hold(Some(edge)),
            other => {
                self.ask(other);
            }
        }
    }

    /// The window that the one called `key` belongs to in the end: that one itself, if it has no parent.
    fn first(&self, key: u32) -> u32 {
        let line = self.line(key, |one| one.has_parent());
        line.last().map_or(key, |one| one.key)
    }

    /// Asks for the keyboard for a window that the system gives it to, or that has one at its outlet.
    pub(super) fn focus_window(&self, key: u32) {
        let Some(one) = self.find(key) else { return };
        if let Some(outlet) = &one.outlet {
            outlet.ask(WindowCommand::Focus, key);
        } else if let Some((win, _)) = &one.active {
            win.focus(None);
        }
    }

    // ---- The clipboard

    /// Whoever has the pointers and the keyboard of the window called `key`, which is the system's or an outlet's.
    pub(super) fn who_is_at(&self, key: u32) -> Who {
        let outlet = |one: &super::Own<T::Action>| matches!(one.stand, Stand::Outlet);
        match self.find(key) {
            Some(one) if outlet(one) => Who::There(key),
            _ => Who::Here,
        }
    }

    /// Has the text on the clipboard of whoever used the window at hand last put into it. If they are at an outlet that
    /// is gone, so is their clipboard: nobody else's is read for it.
    fn paste(&mut self, command: WindowCommand) {
        let here = self.own.key;
        let who = self.own.by;
        match who.unwrap_or_else(|| self.who_is_at(self.first(here))) {
            Who::There(key) => {
                if let Some(outlet) = self.find(key).and_then(|one| one.outlet.as_ref()) {
                    outlet.ask(command, here);
                }
            }
            Who::Here => {
                let text = clipboard::of_this_desktop(|| match command {
                    WindowCommand::PastePrimary => clipboard::read_primary(),
                    _ => clipboard::read(),
                });
                self.put_in(&text.unwrap_or_default());
            }
        }
    }
}
