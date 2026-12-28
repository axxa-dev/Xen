#![forbid(unsafe_code)]
#![warn(missing_docs)]

//! Inline terminal input, independent of the VT parser and transport. One instance
//! belongs to one session. Never feed an uncommitted draft into the remote screen.
//! Under D-0010 (Keys, input identity and painted editors), this component uses
//! XEN’s public editor and placement APIs; the engine knows nothing about terminals.
//! The application owns the session, paints the remote grid and sends accepted bytes.
use std::any::Any;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use xen::{Editor, InputKind, Placement, Rect, Scene, Typeface};

/// Snapshot of the remote terminal geometry for laying out the local draft.
#[derive(Clone, Copy)]
pub struct Grid {
    /// Visible grid bounds in logical scene pixels, measured from the top left.
    pub viewport: Rect,
    /// Positive cell `(width, height)` in logical pixels.
    pub cell: (f32, f32),
    /// Grid dimensions as `(rows, columns)`, not pixel counts.
    pub size: (u16, u16),
    /// Zero-based `(row, column)` of the remote cursor relative to the grid origin.
    pub cursor: (u16, u16),
}
#[derive(Clone, Copy)]
struct Slot {
    byte: usize,
    row: usize,
    col: usize,
    width: usize,
}
#[derive(Default)]
struct Layout {
    slots: Vec<Slot>,
    caret: Rect,
    origin: Rect,
    cell: (f32, f32),
    offset: usize,
}
impl Layout {
    fn bounds(&self, slot: Slot) -> Rect {
        let (w, h) = self.cell;
        self.origin.at(
            slot.col as f32 * w,
            (slot.row as f32 - self.offset as f32) * h,
            slot.width.max(1) as f32 * w,
            h,
        )
    }
    fn index(&self, byte: usize) -> usize {
        self.slots
            .partition_point(|s| s.byte <= byte)
            .saturating_sub(1)
    }
    fn reflow(&mut self, grid: Grid, text: &str, cursor: usize) {
        self.origin = grid.viewport;
        self.cell = grid.cell;
        let rows = usize::from(grid.size.0.max(1));
        let cols = usize::from(grid.size.1.max(1));
        let mut row = usize::from(grid.cursor.0);
        let mut col = usize::from(grid.cursor.1);
        self.slots.clear();
        for (byte, g) in text.grapheme_indices(true) {
            let newline = matches!(g, "\n" | "\r" | "\r\n");
            let width = if newline {
                0
            } else if g == "\t" {
                (8 - col % 8).min(cols)
            } else {
                g.width().clamp(1, cols)
            };
            if col + width > cols {
                row += 1;
                col = 0;
            }
            self.slots.push(Slot {
                byte,
                row,
                col,
                width,
            });
            if newline {
                row += 1;
                col = 0;
            } else {
                col += width;
            }
        }
        if col >= cols {
            row += 1;
            col = 0;
        }
        self.slots.push(Slot {
            byte: text.len(),
            row,
            col,
            width: 1,
        });
        let focus = self.slots[self.index(cursor)];
        self.offset = (row + 1).saturating_sub(rows).min(focus.row);
        self.caret = self.bounds(focus);
        self.caret.w = 2.;
    }
}
impl Placement for Layout {
    fn caret(&self) -> Rect {
        self.caret
    }
    fn contains(&self, x: f32, y: f32) -> bool {
        self.origin.contains(x, y) && self.slots.iter().any(|&s| self.bounds(s).contains(x, y))
    }
    fn nearest(&self, x: f32, y: f32) -> usize {
        let Some(last) = self.slots.last() else {
            return 0;
        };
        let row =
            (self.offset as f32 + ((y - self.origin.y) / self.cell.1).floor()).max(0.) as usize;
        let first = self.slots.partition_point(|s| s.row < row);
        let mut byte = last.byte;
        for s in &self.slots[first..] {
            if s.row > row {
                break;
            }
            byte = s.byte;
            if x < self.origin.x + (s.col as f32 + s.width as f32 * 0.5) * self.cell.0 {
                break;
            }
        }
        byte
    }
}

/// A terminal toolbar action interpreted according to the current input mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Switch between local drafting and direct input, closing the extra key pad.
    Compose,
    /// Toggle the keyboard flag. Turning it off also closes the pad and clears modifiers.
    Keyboard,
    /// Toggle the extra key pad without changing the input mode.
    Pad,
    /// Toggle the Control modifier for subsequent input.
    Control,
    /// Toggle Shift for draft selection or modified direct input.
    Shift,
    /// Leave a draft without clearing it, or send an Escape byte in direct mode.
    Escape,
    /// Insert a tab in the draft or send Tab or Shift+Tab directly.
    Tab,
    /// Move back one draft grapheme or send the left cursor key.
    Left,
    /// Move forward one draft grapheme or send the right cursor key.
    Right,
    /// Move up one visual draft row or send the up cursor key.
    Up,
    /// Move down one visual draft row or send the down cursor key.
    Down,
    /// Delete the selection or previous grapheme, or send DEL in direct mode.
    Backspace,
    /// Clear the local draft, or send Ctrl+L in direct mode.
    Clear,
    /// Submit a draft or send a carriage return directly.
    Enter,
    /// Insert a draft line break or send a carriage return directly.
    Newline,
}

/// Terminal modes supplied by the session when interpreting a toolbar action.
#[derive(Clone, Copy, Default)]
pub struct Modes {
    /// Wrap submitted text in bracketed-paste delimiters. Without this mode,
    /// drafts containing line breaks or tabs cannot be submitted.
    pub bracketed: bool,
    /// Use application cursor sequences for unmodified direct arrow keys.
    pub application_cursor: bool,
}

/// The IME remains a platform text client; all visible glyphs and the one
/// visible caret are rendered into the same scene as the terminal itself.
pub struct TerminalInput {
    draft: Editor,
    direct: Editor,
    composing: bool,
    keyboard: bool,
    pad: bool,
    control: bool,
    shift: bool,
}
impl Default for TerminalInput {
    fn default() -> Self {
        Self {
            draft: Editor::new(InputKind::Draft, ""),
            direct: Editor::new(InputKind::Direct, ""),
            composing: false,
            keyboard: false,
            pad: false,
            control: false,
            shift: false,
        }
    }
}
impl TerminalInput {
    /// True in local draft mode, independent of whether the IME has a preedit.
    pub fn composing(&self) -> bool {
        self.composing
    }
    /// Switch between draft and direct input without discarding the draft.
    /// Release draft pointer selection and clear Control and Shift.
    pub fn toggle(&mut self) {
        self.composing = !self.composing;
        self.draft.release_pointer();
        self.control = false;
        self.shift = false;
    }
    /// Clear the keyboard, pad and modifier flags and release draft pointer selection.
    /// This changes local state only; the host controls platform keyboard visibility.
    pub fn hide_keyboard(&mut self) {
        self.keyboard = false;
        self.pad = false;
        self.control = false;
        self.shift = false;
        self.draft.release_pointer();
    }
    /// Borrow the draft editor while composing, or the direct stream otherwise.
    /// Expose it with the active session’s identity through `Render::editor`.
    pub fn editor(&mut self) -> &mut Editor {
        if self.composing {
            &mut self.draft
        } else {
            &mut self.direct
        }
    }
    /// Borrow the unsubmitted draft even when direct input is active.
    pub fn text(&self) -> &str {
        self.draft.text()
    }
    /// Return the current mode, visibility or modifier flag for a toggle key.
    /// Momentary keys always return `false`.
    pub fn active(&self, key: Key) -> bool {
        match key {
            Key::Compose => self.composing,
            Key::Keyboard => self.keyboard,
            Key::Pad => self.pad,
            Key::Control => self.control,
            Key::Shift => self.shift,
            _ => false,
        }
    }
    /// Drain committed direct input as bytes, translating cursor sequences for the
    /// requested mode. A nonempty result consumes Control and Shift and applies
    /// the active modifier to the first byte, with ASCII Control taking precedence.
    pub fn take_direct(&mut self, application_cursor: bool) -> Vec<u8> {
        let mut bytes = self.direct.drain().into_bytes();
        if application_cursor {
            for i in 2..bytes.len() {
                if bytes[i - 2..i] == *b"\x1b[" && matches!(bytes[i], b'A'..=b'D' | b'H' | b'F') {
                    bytes[i - 1] = b'O';
                }
            }
        }
        if let Some(first) = bytes.first_mut() {
            if self.control && first.is_ascii() {
                *first &= 31;
            } else if self.shift {
                first.make_ascii_uppercase();
            }
            self.control = false;
            self.shift = false;
        }
        bytes
    }
    /// One-shot modifiers never leak into a new mode. Moving the draft cursor
    /// does not move the PTY cursor; only explicit direct keys reach the PTY.
    /// Call `send` only for outgoing bytes and propagate its error to the caller.
    pub fn press(
        &mut self,
        key: Key,
        modes: Modes,
        send: impl FnOnce(Vec<u8>) -> Result<(), String>,
    ) -> Result<(), String> {
        use Key::*;
        match key {
            Keyboard if self.keyboard => self.hide_keyboard(),
            Keyboard => self.keyboard = true,
            Pad => self.pad = !self.pad,
            Compose => {
                self.toggle();
                self.pad = false;
            }
            Control => self.control = !self.control,
            Shift => self.shift = !self.shift,
            Newline if self.composing => self.draft.insert("\n"),
            Backspace if self.composing => {
                // The last painted layout can be missing or older than an IME edit.
                self.draft.key(&xen::Keystroke::new(xen::KeyValue::Named(
                    xen::NamedKey::Backspace,
                )));
            }
            Clear if self.composing => self.draft.set(""),
            Enter if self.composing => return self.submit(modes.bracketed, send),
            Escape if self.composing => self.toggle(),
            Tab if self.composing => self.draft.insert("\t"),
            Left | Right | Up | Down if self.composing => {
                self.move_by(
                    i32::from(key == Right) - i32::from(key == Left),
                    i32::from(key == Down) - i32::from(key == Up),
                    self.shift,
                );
            }
            _ => {
                let bytes = match key {
                    Enter | Newline => vec![13],
                    Backspace => vec![127],
                    Clear => vec![12],
                    Escape => vec![27],
                    Tab if self.shift => b"\x1b[Z".to_vec(),
                    Tab => vec![9],
                    Left | Right | Up | Down => {
                        let last = match key {
                            Left => 'D',
                            Right => 'C',
                            Up => 'A',
                            _ => 'B',
                        };
                        let modifier = 1 + u8::from(self.shift) + 4 * u8::from(self.control);
                        if modifier != 1 {
                            format!("\x1b[1;{modifier}{last}").into_bytes()
                        } else {
                            vec![
                                27,
                                if modes.application_cursor { b'O' } else { b'[' },
                                last as u8,
                            ]
                        }
                    }
                    _ => unreachable!(),
                };
                send(bytes)?;
                self.control = false;
                self.shift = false;
            }
        }
        Ok(())
    }
    /// A rejected send must leave the entire draft, including the selection, intact.
    /// A nonempty active draft is sent as UTF-8 followed by carriage return and cleared
    /// on success; an empty or inactive draft is a no-op. Drafts over 1 MiB, disallowed
    /// controls, or tabs and line breaks without bracketed paste return an error.
    pub fn submit(
        &mut self,
        bracketed: bool,
        send: impl FnOnce(Vec<u8>) -> Result<(), String>,
    ) -> Result<(), String> {
        let text = self.draft.text();
        if !self.composing || text.is_empty() {
            return Ok(());
        }
        // A toolbar Send is an explicit commit of the current native snapshot,
        // even while the IME is still offering suggestions for the last word.
        if text.len() > 1024 * 1024 {
            return Err("Draft exceeds 1 MiB".into());
        }
        if text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
        {
            return Err("Remove control characters before sending".into());
        }
        if !bracketed && text.contains(['\n', '\r', '\t']) {
            return Err("This shell does not support safe multiline paste".into());
        }
        let mut bytes = Vec::with_capacity(text.len() + 13);
        if bracketed {
            bytes.extend_from_slice(b"\x1b[200~");
        }
        bytes.extend_from_slice(text.as_bytes());
        if bracketed {
            bytes.extend_from_slice(b"\x1b[201~");
        }
        bytes.push(b'\r');
        send(bytes)?;
        self.draft.set("");
        Ok(())
    }
    fn layout(&self) -> Option<&Layout> {
        let placement: &dyn Any = self.draft.placement()?;
        placement.downcast_ref()
    }
    /// Call before painting the remote grid. Shift its origin up by this many
    /// rows, without scrolling or resizing the parser to accommodate the draft.
    /// Direct mode updates the caret and returns zero.
    pub fn prepare(&mut self, grid: Grid) -> usize {
        let Some(layout) = self.reflow(grid) else {
            return 0;
        };
        let offset = layout.offset;
        self.draft.place_with(layout);
        offset
    }
    fn reflow(&mut self, grid: Grid) -> Option<Box<Layout>> {
        let (w, h) = grid.cell;
        self.direct.set_caret(grid.viewport.at(
            f32::from(grid.cursor.1.min(grid.size.1.saturating_sub(1))) * w,
            f32::from(grid.cursor.0) * h,
            2.,
            h,
        ));
        if !self.composing {
            return None;
        }
        let mut layout = self
            .draft
            .take_placement()
            .and_then(|placement| {
                let placement: Box<dyn Any> = placement;
                placement.downcast::<Layout>().ok()
            })
            .unwrap_or_default();
        layout.reflow(grid, self.draft.text(), self.draft.selection().1);
        Some(layout)
    }
    /// App-owned mobile composer, laid out independently from the remote VT
    /// cursor. Remote output and scrollback never move the insertion point.
    /// Return the area reserved above the keyboard for the visible draft.
    /// Pass logical cell `(width, height)`; inactive or invalid layouts return an empty rectangle.
    pub fn prepare_local(&mut self, viewport: Rect, cell: (f32, f32)) -> Rect {
        let (w, h) = cell;
        if !self.composing || w <= 0. || h <= 0. || viewport.w <= 0. || viewport.h <= 0. {
            return Rect::default();
        }
        let lines = ((viewport.h * 0.45 / h) as u16).clamp(1, 5);
        let cols = ((viewport.w / w) as u16).max(1);
        let mut layout = self
            .reflow(Grid {
                viewport,
                cell,
                size: (lines, cols),
                cursor: (0, 0),
            })
            .expect("local composer not in compose mode");
        let cursor = self.draft.selection().1;
        let used = layout
            .slots
            .last()
            .map_or(1, |s| s.row + 1)
            .min(usize::from(lines));
        let height = (h * used as f32).min(viewport.h);
        layout.origin = viewport.band(viewport.h - height, height);
        layout.caret = layout.bounds(layout.slots[layout.index(cursor)]);
        layout.caret.w = 2.;
        let origin = layout.origin;
        self.draft.place_with(layout);
        origin
    }
    /// Move within the draft using its visual rows and extended graphemes.
    /// A nonzero `dy` takes precedence over `dx`; `extend` keeps the selection anchor.
    /// Without a prepared layout this has no effect.
    pub fn move_by(&mut self, dx: i32, dy: i32, extend: bool) {
        let Some(g) = self.layout() else { return };
        let (anchor, cursor) = self.draft.selection();
        let dest = if dy != 0 {
            g.nearest(g.caret.x, g.caret.y + (dy as f32 + 0.5) * g.cell.1)
        } else {
            let i = g
                .index(cursor)
                .saturating_add_signed(dx as isize)
                .min(g.slots.len() - 1);
            g.slots[i].byte
        };
        self.draft.select(if extend { anchor } else { dest }, dest);
    }
    /// Paint only the local layer. The caller suppresses the remote caret while composing.
    /// Prepare the layout after edits and before painting. `px` is the logical font size.
    pub fn paint<A: Copy>(&self, s: &mut Scene<A>, font: &Typeface, px: f32, colors: Colors) {
        let Some(g) = self.layout() else { return };
        if !self.composing {
            return;
        }
        let (a, b) = self.draft.selection();
        let selection = a.min(b)..a.max(b);
        let preedit = self.draft.composing();
        let text = self.draft.text();
        s.clip(g.origin, |s| {
            let first = g.slots.partition_point(|slot| slot.row < g.offset);
            for pair in g.slots[first..].windows(2) {
                let slot = pair[0];
                let r = g.bounds(slot);
                if r.y >= g.origin.y + g.origin.h {
                    break;
                }
                let Some(glyph) = text.get(slot.byte..pair[1].byte) else {
                    continue;
                };
                let fill = if selection.contains(&slot.byte) {
                    colors.selection
                } else {
                    colors.background
                };
                s.quad(r, 0., fill);
                if !glyph.chars().any(char::is_control) {
                    font.paint(s, r, px, colors.foreground, glyph);
                }
                if preedit.as_ref().is_some_and(|p| p.contains(&slot.byte)) {
                    s.quad(r.band(r.h - 2., 1.), 0., colors.caret);
                }
            }
            s.quad(g.caret, 0., colors.caret);
        });
    }
}
/// Opaque `0xRRGGBB` colors for the local draft layer.
#[derive(Clone, Copy)]
pub struct Colors {
    /// Ink for visible draft glyphs.
    pub foreground: u32,
    /// Fill behind unselected draft cells.
    pub background: u32,
    /// Fill behind selected draft cells, replacing the background.
    pub selection: u32,
    /// Ink for the insertion caret and preedit underline.
    pub caret: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn grid(cols: u16, cursor: (u16, u16)) -> Grid {
        Grid {
            viewport: Rect::new(0., 0., cols as f32 * 10., 60.),
            cell: (10., 20.),
            size: (3, cols),
            cursor,
        }
    }
    #[test]
    fn erase_uses_current_graphemes_even_before_repaint_and_never_echoes_a_draft() {
        let mut input = TerminalInput::default();
        let mut sent = Vec::new();
        let mut send = |bytes| {
            sent.push(bytes);
            Ok(())
        };
        input.toggle();
        input.editor().insert("ab界e\u{301}");
        input
            .press(Key::Backspace, Modes::default(), &mut send)
            .unwrap();
        assert_eq!(input.text(), "ab界");
        input.prepare(grid(5, (0, 0)));
        input.editor().insert("👩‍💻");
        input
            .press(Key::Backspace, Modes::default(), &mut send)
            .unwrap();
        assert_eq!(input.text(), "ab界");
        input.editor().select(1, 5);
        input
            .press(Key::Backspace, Modes::default(), &mut send)
            .unwrap();
        assert_eq!(input.text(), "a");
        input
            .press(Key::Clear, Modes::default(), &mut send)
            .unwrap();
        assert_eq!(input.editor().selection(), (0, 0));
        input.toggle();
        input
            .press(Key::Backspace, Modes::default(), &mut send)
            .unwrap();
        input.press(Key::Clear, Modes::default(), send).unwrap();
        assert_eq!(sent, [vec![127], vec![12]]);
    }

    #[test]
    fn app_field_is_anchored_to_the_keyboard_and_handles_grapheme_selection() {
        let mut t = TerminalInput::default();
        let viewport = Rect::new(12., 8., 80., 200.);
        let cell = (10., 20.);
        assert_eq!(t.prepare_local(viewport, cell).h, 0.);
        t.toggle();
        t.editor().insert("ab界cdefg");
        let r = t.prepare_local(viewport, cell);
        assert_eq!((r.y, r.h), (168., 40.));
        let layout = t.layout().unwrap();
        assert_eq!(layout.caret.y, 188.);
        let anchor = layout.nearest(32., 170.);
        let cursor = layout.nearest(52., 170.);
        t.editor().select(anchor, cursor);
        assert_eq!(t.editor().selection(), (2, 5));
        t.editor().insert("X");
        assert_eq!(t.text(), "abXcdefg");
    }
    #[test]
    fn draft_tracks_output_reflow_and_grapheme_selection_without_echo() {
        let mut t = TerminalInput::default();
        t.toggle();
        t.editor().insert("a\u{301}界😀");
        assert_eq!(t.prepare(grid(6, (2, 4))), 1);
        let g = t.layout().unwrap();
        let allocation = std::ptr::from_ref(g);
        assert_eq!((g.caret.x, g.caret.y), (40., 40.));
        assert_eq!(g.nearest(1., 43.), "a\u{301}".len());
        t.move_by(-1, 0, true);
        assert_eq!(t.editor().selection(), (10, 6));
        assert_eq!(t.prepare(grid(12, (0, 1))), 0);
        let g = t.layout().unwrap();
        assert_eq!(std::ptr::from_ref(g), allocation);
        assert_eq!((g.caret.x, g.caret.y), (40., 0.));
        t.editor().insert("!");
        assert_eq!(t.text(), "a\u{301}界!");
    }
    #[test]
    fn one_bracketed_submission_or_an_intact_draft() {
        let mut t = TerminalInput::default();
        t.toggle();
        t.editor().insert("  one\n二  ");
        assert!(t.submit(false, |_| panic!()).is_err());
        assert!(t.submit(true, |_| Err("busy".into())).is_err());
        assert_eq!(t.text(), "  one\n二  ");
        let mut sent = vec![];
        for _ in 0..2 {
            t.submit(true, |b| {
                sent.push(b);
                Ok(())
            })
            .unwrap();
        }
        assert_eq!(sent, ["\x1b[200~  one\n二  \x1b[201~\r".as_bytes()]);
        t.editor().set("\x1b[201~");
        assert!(t.submit(true, |_| panic!()).is_err());
    }
    #[test]
    fn raw_and_composed_keys_never_mix() {
        let mut t = TerminalInput::default();
        let modes = Modes {
            application_cursor: true,
            bracketed: false,
        };
        let mut sent = vec![];
        for k in [
            Key::Up,
            Key::Shift,
            Key::Left,
            Key::Compose,
            Key::Newline,
            Key::Escape,
            Key::Control,
        ] {
            t.press(k, modes, |b| {
                sent.push(b);
                Ok(())
            })
            .unwrap();
        }
        assert_eq!(sent, vec![b"\x1bOA".to_vec(), b"\x1b[1;2D".to_vec()]);
        t.editor().insert("ca");
        assert_eq!(t.take_direct(false), [3, b'a']);
        t.editor().insert("\x1b[A\x1b[C");
        assert_eq!(t.take_direct(false), b"\x1b[A\x1b[C");
        t.editor().insert("\x1b[A\x1b[C");
        assert_eq!(t.take_direct(true), b"\x1bOA\x1bOC");
        assert_eq!(t.text(), "\n");
        assert!(!t.active(Key::Control));
    }
}
