//! Who may come to the front on X11 (D-0061): whoever says when the person did what it follows from, which a window
//! manager compares with what they did last anywhere.
use super::State;
use crate::{Handover, handover::Wish};
use x11rb::{
    CURRENT_TIME,
    protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask, InputFocus, PropMode},
    wrapper::ConnectionExt as _,
};

impl State {
    /// Asks for the window at `at` to have the keyboard, and to come forward, by the leave of another program if there is
    /// one.
    pub(super) fn activate(&mut self, at: usize, by: Option<Handover>) {
        let time = by.as_ref().and_then(Handover::time).unwrap_or(self.time);
        let manager = self.manager();
        let window = &self.windows[at].window;
        if let Some(by) = &by {
            self.came(window.id(), by.as_str());
        }
        if manager.activates {
            // The first number says an application asks.
            window.to_root(self.atoms._NET_ACTIVE_WINDOW, [1, time, 0, 0, 0]);
        } else {
            // Nobody else does it.
            let _ = (self.conn).set_input_focus(InputFocus::POINTER_ROOT, window.id(), time);
        }
    }

    /// Lets another program come forward, by what the person did last in this one.
    pub(super) fn let_forward(&self, wish: Wish) {
        if self.time != CURRENT_TIME {
            let leave = format!("xen-{}_TIME{}", std::process::id(), self.time);
            wish.settle(Handover::from_text(&leave));
        }
    }

    /// Says that `window` is what somebody waited for who started a program or a window by the name `id`: the window
    /// manager on the window, and everybody on the root window, since a launcher shows until then that it waits.
    fn came(&self, window: u32, id: &str) {
        let (conn, atoms) = (&self.conn, &self.atoms);
        let (property, text) = (atoms._NET_STARTUP_ID, atoms.UTF8_STRING);
        let _ = conn.change_property8(PropMode::REPLACE, window, property, text, id.as_bytes());
        for (kind, part) in parts(id, atoms._NET_STARTUP_INFO_BEGIN, atoms._NET_STARTUP_INFO) {
            let message = ClientMessageEvent::new(8, window, kind, part);
            let _ = conn.send_event(false, self.root.root, EventMask::PROPERTY_CHANGE, message);
        }
    }
}

/// The message that `id` is there, in the pieces of twenty bytes a client message carries: one kind for the `first`, and
/// one for every other. The last ends with a zero.
fn parts(id: &str, first: u32, other: u32) -> impl Iterator<Item = (u32, [u8; 20])> {
    let mut text = String::from("remove: ID=\"");
    for letter in id.chars() {
        if matches!(letter, '"' | '\\') {
            text.push('\\');
        }
        text.push(letter);
    }
    text.push_str("\"\0");
    let text = text.into_bytes();
    (0..text.len().div_ceil(20)).map(move |at| {
        let mut part = [0; 20];
        let piece = &text[at * 20..text.len().min(at * 20 + 20)];
        part[..piece.len()].copy_from_slice(piece);
        (if at == 0 { first } else { other }, part)
    })
}

#[cfg(test)]
mod tests {
    use super::parts;

    #[test]
    fn a_name_is_said_in_pieces_that_end_with_a_zero() {
        let said = |id: &str| {
            let parts: Vec<_> = parts(id, 1, 2).collect();
            assert!(parts.iter().skip(1).all(|(kind, _)| *kind == 2));
            assert_eq!(parts[0].0, 1);
            let bytes: Vec<u8> = parts.into_iter().flat_map(|(_, part)| part).collect();
            let end = bytes.iter().position(|byte| *byte == 0);
            String::from_utf8(bytes[..end.expect("an end")].to_vec()).unwrap()
        };
        assert_eq!(said("a"), "remove: ID=\"a\"");
        assert_eq!(said("a \"b\\_TIME1"), "remove: ID=\"a \\\"b\\\\_TIME1\"");
        // One whose text fills its last piece has another for the end.
        assert_eq!(said("1234567").len(), 20);
        assert_eq!(parts("1234567", 1, 2).count(), 2);
    }
}
