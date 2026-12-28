use crate::{Input, Label, Rect, Scene};
use std::{
    ops::Range,
    sync::atomic::{AtomicU64, Ordering},
};
use unicode_segmentation::UnicodeSegmentation;

/// Editing behavior and platform keyboard hints. The application remains
/// responsible for validating the resulting text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum InputKind {
    /// Ordinary single-line text. A hardware Enter requests submission.
    Text = 1,
    /// Preserve line breaks on paste and insert a newline on Enter without Control or Meta. The keyboard of a phone
    /// has its key for a new line.
    Multiline,
    /// Mask the displayed value and suppress hardware copy and cut shortcuts.
    /// The editor still stores and returns the original text. The system is told that it is a password, of which no
    /// input method is to suggest or remember anything.
    Password,
    /// Single-line input requesting a search action on Android.
    Search,
    /// Request a URI keyboard layout on Android.
    Address,
    /// Request an email address keyboard layout on Android.
    Email,
    /// Request numeric input on Android, without validating programmatic edits.
    Number,
    /// Request a telephone keypad on Android.
    Phone,
    /// Retain multiline text. Shift+Enter inserts a break; Enter submits, and the keyboard of a phone has its key for
    /// that. The application paints it, as one it [lays out](Placement).
    Draft = 9,
    /// Accumulate committed text only until the consumer calls [`Editor::drain`]: the way in for what is typed, and no
    /// field. What is pasted is not typed, and goes to [`Render::pasted`](crate::Render::pasted).
    Direct = 10,
}

/// A consumer's text layout, in the same logical coordinates as the scene.
///
/// An editor that has one, of whatever [kind](InputKind), is painted by the application: text, selection and caret,
/// and [`Editor::paint`] is not used. The platform gives composition and committed text for it, shows no field of its
/// own and receives no pointer input. The kind says what Enter does and which keyboard there is, and nothing about who
/// paints.
pub trait Placement: std::any::Any {
    /// Rectangle where the platform anchors its input UI.
    fn caret(&self) -> Rect;
    /// Whether a press belongs to this editor.
    fn contains(&self, x: f32, y: f32) -> bool;
    /// UTF-8 byte offset of the grapheme boundary nearest this point.
    fn nearest(&self, x: f32, y: f32) -> usize;
}

/// The application owns this value. Expose only the active field from Render::editor.
/// Selection and composing ranges in Rust are UTF-8 byte offsets, never Java indices.
pub struct Editor {
    text: String,
    anchor: usize,
    cursor: usize,
    composing: Option<Range<usize>>,
    /// Input behavior and keyboard hint for this field.
    pub kind: InputKind,
    /// Paint a [`Password`](InputKind::Password) readable instead of masked, for as long as this is set: a secret
    /// shown while it is typed, or behind a "show" control. Only the picture changes. The field stays a password
    /// for the keyboard and for cut and copy, which still refuse it. Other kinds ignore it.
    pub reveal: bool,
    /// What a [`Direct`](InputKind::Direct) editor takes is a password, for as long as this is set: in a terminal that
    /// was asked for one, or in a view of another window that has such a field. The system is told so, as of a
    /// [`Password`](InputKind::Password). Other kinds ignore it.
    pub secret: bool,
    /// Give what is selected here to the primary selection where the system has one
    /// ([`clipboard::has_primary`](crate::clipboard::has_primary)), and let the middle button paste it into the
    /// focused field. On unless it is cleared. A password takes text this way but never gives it.
    pub primary: bool,
    generation: u64,
    #[cfg(target_os = "android")]
    owner: u64,
    pub(crate) unclipped: Rect,
    pub(crate) bounds: Rect,
    field_scale: f32,
    rounded: Vec<(Rect, crate::Radii)>,
    placement: Option<Box<dyn Placement>>,
    size: f32,
    /// Face used for text and pointer measurement, or `None` for the frame chain.
    /// A masked password always uses the frame chain.
    pub typeface: Option<crate::Typeface>,
    // Pointer placement and IME geometry also run between frames.
    fallback_fonts: Vec<crate::Resource>,
    font_provider: Option<crate::FontProvider>,
    ink: u32,
    fill: u32,
    scroll: f32,
    pub(crate) dragging: bool,
}
fn generation() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
#[cfg(any(test, target_os = "android"))]
fn byte(text: &str, offset: i32) -> usize {
    let mut left = offset.max(0) as usize;
    for (i, c) in text.char_indices() {
        if left < c.len_utf16() {
            return i;
        }
        left -= c.len_utf16();
    }
    text.len()
}
impl Editor {
    /// Store the initial value unchanged with a collapsed selection at its end
    /// and no active composition.
    pub fn new(kind: InputKind, value: impl Into<String>) -> Self {
        let text = value.into();
        let cursor = text.len();
        Self {
            text,
            anchor: cursor,
            cursor,
            composing: None,
            kind,
            generation: generation(),
            #[cfg(target_os = "android")]
            owner: generation(),
            unclipped: Rect::default(),
            bounds: Rect::default(),
            field_scale: 1.,
            rounded: Vec::new(),
            placement: None,
            size: 16.,
            typeface: None,
            fallback_fonts: Vec::new(),
            font_provider: None,
            ink: 0xffffff,
            fill: 0,
            scroll: 0.,
            dragging: false,
            reveal: false,
            secret: false,
            primary: true,
        }
    }
    /// Borrow the current buffer, including any pending composition and unmasked password text.
    pub fn text(&self) -> &str {
        &self.text
    }
    /// Return `(anchor, cursor)` as UTF-8 byte offsets, preserving selection direction.
    pub fn selection(&self) -> (usize, usize) {
        (self.anchor, self.cursor)
    }
    /// Current preedit range in UTF-8 bytes, or `None` when no composition is active.
    pub fn composing(&self) -> Option<Range<usize>> {
        self.composing.clone()
    }
    /// Set both ends in UTF-8 bytes, clamping each to the buffer and rounding down
    /// to a character boundary. This clears the composing range.
    pub fn select(&mut self, anchor: usize, cursor: usize) {
        self.anchor = self.text.floor_char_boundary(anchor.min(self.text.len()));
        self.cursor = self.text.floor_char_boundary(cursor.min(self.text.len()));
        self.composing = None;
        self.generation = generation();
    }
    /// Replace the whole buffer, clear composition and collapse the selection at the end.
    pub fn set(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.select(self.text.len(), self.text.len());
    }
    fn range(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }
    /// Replace the composing range if present, otherwise the selection. Leave the
    /// caret just after the inserted text and end composition.
    pub fn insert(&mut self, value: &str) {
        let range = self.composing.take().unwrap_or_else(|| self.range());
        self.cursor = range.start + value.len();
        self.anchor = self.cursor;
        self.text.replace_range(range, value);
        self.generation = generation();
    }
    /// The field is left: what was being composed stays as it is, and nobody goes on with it.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn settle(&mut self) {
        self.composing = None;
    }
    #[cfg(any(test, target_os = "android"))]
    fn receive(&mut self, value: String, (a, b): (i32, i32), (from, to): (i32, i32)) {
        self.anchor = byte(&value, a);
        self.cursor = byte(&value, b);
        self.composing = (from >= 0 && to > from).then(|| byte(&value, from)..byte(&value, to));
        self.text = value;
    }
    /// Install the consumer's caret geometry, hit region and point-to-text mapping. The field is the consumer's to paint
    /// from then on, until the [layout is taken away](Self::take_placement).
    pub fn place_with(&mut self, placement: Box<dyn Placement>) {
        self.field_scale = 1.;
        self.rounded.clear();
        self.placement = Some(placement);
    }
    /// Borrow the installed layout, for example to paint it without copying it.
    pub fn placement(&self) -> Option<&dyn Placement> {
        self.placement.as_deref()
    }
    /// Remove the layout. Upcast to `Box<dyn Any>` and downcast to reuse its allocation.
    pub fn take_placement(&mut self) -> Option<Box<dyn Placement>> {
        self.placement.take()
    }
    /// Set a painted editor's caret and hit rectangle when no layout is installed.
    pub fn set_caret(&mut self, caret: Rect) {
        self.field_scale = 1.;
        self.rounded.clear();
        self.unclipped = caret;
        self.bounds = caret;
    }
    /// Where the field was painted last, or the caret of one the application lays out.
    pub(crate) fn place_now(&self) -> Rect {
        self.placement().map_or(self.unclipped, Placement::caret)
    }
    /// End an in-progress pointer selection without changing the selected range.
    pub fn release_pointer(&mut self) {
        self.dragging = false;
    }
    pub(crate) fn contains(&self, (x, y): (f32, f32)) -> bool {
        self.placement().map_or_else(
            || {
                self.bounds.contains(x, y)
                    && self
                        .rounded
                        .iter()
                        .all(|(r, radii)| r.contains_rounded(*radii, x, y))
            },
            |layout| layout.contains(x, y),
        )
    }
    #[cfg(any(test, target_os = "android"))]
    pub(crate) fn native_touch(&self, pos: (f32, f32), has_ime: bool) -> bool {
        has_ime && !self.is_painted_outside() && self.contains(pos)
    }
    /// Whether the application paints this field, and not [`paint`](Self::paint).
    pub(crate) fn is_painted_outside(&self) -> bool {
        self.placement.is_some() || matches!(self.kind, InputKind::Draft | InputKind::Direct)
    }
    /// Vertical scroll needed to keep the original (unclipped) editor in view.
    /// Use the same viewport that clips the scrollable content.
    /// The logical delta is positive below the viewport and negative above it.
    pub fn reveal_y(&self, viewport: Rect) -> f32 {
        let r = self.place_now();
        if r.h <= 0. || viewport.h <= 0. {
            return 0.;
        }
        let last = viewport.y + (viewport.h - r.h).max(0.);
        r.y - r.y.clamp(viewport.y, last)
    }
    #[cfg(target_os = "android")]
    pub(crate) fn poll(&mut self, ime: &xen_android_ime::Ime) -> Option<(Input, bool)> {
        let change = ime.take(self.generation)?;
        self.receive(change.text, change.selection, change.composition);
        let event = if change.submit {
            self.composing = None;
            Input::Submit
        } else {
            Input::Type
        };
        Some((event, change.dismissed))
    }
    /// Take committed text from a direct input stream and reset the selection.
    /// A pending preedit is not a commit. Keep the current native input session.
    pub fn drain(&mut self) -> String {
        if let Some(preedit) = self.composing.take() {
            self.text.replace_range(preedit, "");
        }
        self.anchor = 0;
        self.cursor = 0;
        std::mem::take(&mut self.text)
    }
    #[cfg(target_os = "android")]
    pub(crate) fn sync(&self, ime: &mut xen_android_ime::Ime, scale: f32) -> Result<(), String> {
        let r = self.placement().map_or(self.bounds, Placement::caret);
        if r.w <= 0. || r.h <= 0. {
            // A scroll correction may need another frame. Layout clipping is
            // not a blur: hiding here would expand the viewport and loop.
            if self.unclipped.h > 0. {
                return Ok(());
            }
            return ime.hide().map_err(|e| e.to_string());
        }
        let units = |i| self.text[..i].encode_utf16().count() as i32;
        let geometry = xen_android_ime::Geometry {
            owner: self.owner,
            rect: [r.x, r.y, r.w, r.h].map(|n| (n * scale).round() as i32),
            size: (self.size * self.field_scale * scale).round() as i32,
            ink: self.ink,
            fill: self.fill,
            painted: self.is_painted_outside(),
        };
        ime.show(
            self.generation,
            &self.text,
            (units(self.anchor), units(self.cursor)),
            self.kind as i32,
            geometry,
        )
        .map_err(|e| e.to_string())
    }
    fn masked(&self) -> bool {
        self.kind == InputKind::Password && !self.reveal
    }
    /// Whether what is typed here is a password.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn is_secret(&self) -> bool {
        match self.kind {
            InputKind::Password => true,
            InputKind::Direct => self.secret,
            _ => false,
        }
    }
    fn display(&self) -> std::borrow::Cow<'_, str> {
        if self.masked() {
            "•".repeat(self.text.chars().count()).into()
        } else {
            self.text.as_str().into()
        }
    }
    fn label<'a>(&'a self, text: &'a str) -> Label<'a> {
        if let Some(face) = &self.typeface
            && !self.masked()
        {
            return face.label(text, self.size, self.ink);
        }
        Label::new(text, self.size, self.ink)
    }
    fn width(&self, i: usize) -> f32 {
        let prefix = &self.text[..i];
        if self.masked() {
            return prefix.chars().count() as f32
                * self
                    .label("•")
                    .measure_with(&self.fallback_fonts, self.font_provider.as_ref())
                    .width;
        }
        self.label(prefix)
            .measure_with(&self.fallback_fonts, self.font_provider.as_ref())
            .width
    }
    pub(crate) fn place_at(&mut self, pos: (f32, f32), extend: bool) {
        if let Some(layout) = self.placement() {
            let byte = layout.nearest(pos.0, pos.1);
            self.select(if extend { self.anchor } else { byte }, byte);
        } else {
            self.place(pos.0, extend);
        }
    }
    /// Place the cursor at the nearest grapheme boundary using the ordinary field’s
    /// last painted geometry and a logical scene x coordinate. Set `extend` to keep
    /// the anchor; otherwise collapse the selection.
    pub fn place(&mut self, x: f32, extend: bool) {
        let at = (x - self.unclipped.x) / self.field_scale + self.scroll;
        // Binary search over grapheme boundaries rather than shaping every prefix.
        let boundaries: Vec<_> = self
            .text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain([self.text.len()])
            .collect();
        let right = boundaries
            .partition_point(|&i| self.width(i) < at)
            .min(boundaries.len() - 1);
        let l = boundaries[right.saturating_sub(1)];
        let r = boundaries[right];
        let cursor = if at < (self.width(l) + self.width(r)) * 0.5 {
            l
        } else {
            r
        };
        self.select(if extend { self.anchor } else { cursor }, cursor);
    }
    /// Draw an ordinary field and retain its clipped bounds and font chain for input.
    /// Use logical geometry and font size with opaque `0xRRGGBB` text, background and
    /// selection colors. For consumer-painted kinds, provide caret geometry instead.
    pub fn paint<A: Copy>(
        &mut self,
        s: &mut Scene<A>,
        rect: Rect,
        size: f32,
        ink: u32,
        fill: u32,
        highlight: u32,
    ) {
        let map = s.current_transform();
        self.field_scale = map.scale;
        self.unclipped = map.rect(rect);
        self.bounds = s.visible_bounds(rect);
        self.rounded.clear();
        self.rounded.extend(s.rounded_clips());
        self.size = size;
        self.ink = ink;
        self.fill = fill;
        if !self
            .fallback_fonts
            .iter()
            .map(crate::Resource::id)
            .eq(s.fallback_fonts.iter().map(crate::Resource::id))
        {
            self.fallback_fonts.clone_from(&s.fallback_fonts);
        }
        // Even the same mapping can be installed on a different scene. Its
        // provisional answers must agree with this frame's painted text.
        self.font_provider.clone_from(&s.font_provider);
        // NativeActivity owns the window surface. EditText is the input client,
        // but the visible text, selection, preedit and caret belong to this scene.
        // The caret is seen, and nothing is hidden before the text while there is room after it.
        let (caret, all) = (self.width(self.cursor), self.width(self.text.len()));
        let (least, most) = (caret - rect.w + 3., all - rect.w + 3.);
        self.scroll = self.scroll.min(caret).max(least).min(most).max(0.);
        let x = rect.x - self.scroll;
        let step = self.label("").step(&xen_draw::render::Fallbacks::new(
            &self.fallback_fonts,
            self.font_provider.as_ref(),
        ));
        let y = rect.y + (rect.h - step) * 0.5;
        s.clip(rect, |s| {
            s.quad(rect, 0., fill);
            let segment = |r: Range<usize>| {
                let l = self.width(r.start);
                Rect::new(x + l, y, self.width(r.end) - l, step)
            };
            if self.anchor != self.cursor {
                s.quad(segment(self.range()), 1., highlight);
            }
            if let Some(face) = &self.typeface
                && !self.masked()
            {
                face.paint(
                    s,
                    Rect::new(x, y, rect.w + self.scroll, rect.h),
                    size,
                    ink,
                    &self.text,
                );
            } else {
                s.label(x, y, size, false, ink, &self.display());
            }
            if let Some(range) = self.composing() {
                let mut r = segment(range);
                r.y += r.h - 1.;
                r.h = 1.;
                s.quad(r, 0., ink);
            }
            s.quad(Rect::new(x + caret, y, 1.5, step), 0., ink);
        });
    }
}

impl Editor {
    #[cfg(not(target_os = "android"))]
    pub(crate) fn caret(&self) -> Rect {
        if let Some(layout) = self.placement() {
            return layout.caret();
        }
        if self.is_painted_outside() || self.bounds.w <= 0. || self.bounds.h <= 0. {
            return self.bounds;
        }
        Rect::new(
            self.unclipped.x + (self.width(self.cursor) - self.scroll) * self.field_scale,
            self.bounds.y,
            2. * self.field_scale,
            self.bounds.h,
        )
    }
    #[cfg(not(target_os = "android"))]
    pub(crate) fn ime(&mut self, event: Composition) {
        use Composition as Ime;
        match event {
            Ime::Preedit(value) => {
                let start = self
                    .composing
                    .as_ref()
                    .map_or_else(|| self.range().start, |r| r.start);
                if !value.is_empty() || self.composing.is_some() {
                    self.insert(&value);
                    self.composing = (!value.is_empty()).then_some(start..self.cursor);
                }
            }
            Ime::Commit(value) => self.insert(&value),
            Ime::DeleteSurrounding {
                before_bytes,
                after_bytes,
            } => {
                let selection = self.range();
                let start = self
                    .text
                    .ceil_char_boundary(selection.start.saturating_sub(before_bytes));
                let end = self.text.floor_char_boundary(
                    selection
                        .end
                        .saturating_add(after_bytes)
                        .min(self.text.len()),
                );
                self.text.replace_range(selection.end..end, "");
                self.text.replace_range(start..selection.start, "");
                let removed = selection.start - start;
                self.select(self.anchor - removed, self.cursor - removed);
            }
            Ime::Disabled => {
                if self.composing.is_some() {
                    self.insert("");
                }
            }
        }
    }
    fn move_to(&mut self, right: bool, extend: bool, word: bool) {
        let i = self.cursor;
        let dest = if !extend && self.anchor != i {
            if right {
                self.range().end
            } else {
                self.range().start
            }
        } else if right && word {
            self.text[i..]
                .unicode_word_indices()
                .next()
                .map_or(self.text.len(), |(p, t)| i + p + t.len())
        } else if word {
            self.text[..i]
                .unicode_word_indices()
                .next_back()
                .map_or(0, |(p, _)| p)
        } else if right {
            i + self.text[i..].graphemes(true).next().map_or(0, str::len)
        } else {
            self.text[..i]
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(p, _)| p)
        };
        self.select(if extend { self.anchor } else { dest }, dest);
    }
    /// Put in text that comes from elsewhere, in place of what is selected.
    pub(crate) fn paste(&mut self, value: &str) {
        if matches!(self.kind, InputKind::Multiline | InputKind::Draft) {
            self.insert(value);
        } else {
            self.insert(&value.replace(['\r', '\n'], " "));
        }
    }
    /// Give a finished selection to the primary selection.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn offer_selection(&self) {
        let range = self.range();
        if self.primary && self.kind != InputKind::Password && !range.is_empty() {
            crate::clipboard::write_primary(&self.text[range]);
        }
    }
    /// Paste the primary selection where the pointer is. Returns whether anything changed: where the text comes later,
    /// it is to come there.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn paste_primary(&mut self, at: (f32, f32)) -> bool {
        use crate::clipboard;
        if !self.primary || !clipboard::has_primary() {
            return false;
        }
        let value = clipboard::read_primary().filter(|text| !text.is_empty());
        if value.is_none() && !clipboard::is_aside() {
            return false;
        }
        self.place_at(at, false);
        if let Some(value) = value {
            self.paste(&value);
        }
        true
    }
    /// Apply a hardware key press. Returns the change or intent, or `None` if
    /// unhandled. Clipboard shortcuts are not handled here on Android.
    pub fn key(&mut self, key: &crate::Keystroke) -> Option<Input> {
        use crate::{KeyValue::*, NamedKey::*};
        let ctrl = key.modifiers.control() || key.modifiers.meta();
        let shift = key.modifiers.shift();
        #[cfg(not(target_os = "android"))]
        let before = self.range();
        match key.key {
            Named(Escape) => return Some(Input::Cancel),
            Named(Enter) if self.kind == InputKind::Draft && shift => self.insert("\n"),
            Named(Enter) if self.kind == InputKind::Multiline && !ctrl => self.insert("\n"),
            Named(Enter) => return (!key.repeat).then_some(Input::Submit),
            Named(ArrowUp) => return Some(Input::Previous),
            Named(ArrowDown) => return Some(Input::Next),
            Named(Tab) if !shift => return Some(Input::Complete),
            Named(ArrowLeft) => self.move_to(false, shift, ctrl),
            Named(ArrowRight) => self.move_to(true, shift, ctrl),
            Named(Home) => self.select(if shift { self.anchor } else { 0 }, 0),
            Named(End) => self.select(
                if shift { self.anchor } else { self.text.len() },
                self.text.len(),
            ),
            Named(Backspace | Delete) => {
                if self.anchor == self.cursor {
                    self.move_to(key.key == Named(Delete), true, ctrl);
                }
                self.insert("");
            }
            Character(c) if ctrl => match c.to_ascii_lowercase().as_str() {
                "a" => self.select(0, self.text.len()),
                #[cfg(not(target_os = "android"))]
                "c" | "x" | "v" => {
                    let range = self.range();
                    if c.eq_ignore_ascii_case("v") {
                        let value = crate::clipboard::read()?;
                        self.paste(&value);
                    } else if self.kind != InputKind::Password
                        && !range.is_empty()
                        && crate::clipboard::write(&self.text[range])
                        && c.eq_ignore_ascii_case("x")
                    {
                        self.insert("");
                    }
                }
                _ => return None,
            },
            _ if !ctrl && !key.modifiers.alt() => {
                let value = key.text?;
                if value.chars().any(char::is_control) {
                    return None;
                }
                self.insert(value);
            }
            _ => return None,
        }
        #[cfg(not(target_os = "android"))]
        if self.range() != before {
            self.offer_selection();
        }
        Some(Input::Type)
    }
}

/// What a platform input method tells the focused editor.
#[cfg(not(target_os = "android"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Composition {
    /// The text being composed, in place of the one before it. Empty text ends the composition.
    Preedit(String),
    /// Text the input method settled on.
    Commit(String),
    /// Text to remove around the selection, counted in bytes on each side.
    #[cfg_attr(
        any(windows, target_os = "macos"),
        allow(
            dead_code,
            reason = "the input methods of Windows and macOS edit only their own composition"
        )
    )]
    DeleteSurrounding {
        before_bytes: usize,
        after_bytes: usize,
    },
    /// The input method left; a composition it had begun is dropped.
    #[cfg_attr(
        any(windows, target_os = "macos"),
        allow(
            dead_code,
            reason = "the input method of Windows and of macOS is part of the system and does not leave"
        )
    )]
    Disabled,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_revealed_password_is_painted_readable_and_still_refuses_copy() {
        let mut editor = Editor::new(InputKind::Password, "s3cret");
        let mut scene = Scene::<()>::default();
        let view = Rect::new(0., 0., 200., 40.);
        let mut painted = |editor: &mut Editor| {
            scene.reset(view);
            editor.paint(&mut scene, view, 16., 0xffffff, 0, 0xff0000);
            scene.text.clone()
        };
        let masked = painted(&mut editor);
        assert!(!masked.contains("s3cret") && masked.contains("••••••"));
        editor.reveal = true;
        let shown = painted(&mut editor);
        assert!(shown.contains("s3cret") && !shown.contains('•'));
        // Revealing changes the picture only: select all, then copy and cut leave the clipboard and the text alone.
        crate::clipboard::in_memory();
        editor.select(0, 6);
        for key in ["c", "x"] {
            editor.key(
                &crate::Keystroke::new(crate::KeyValue::Character(key))
                    .modifiers(crate::Modifiers::CONTROL),
            );
        }
        assert_eq!(crate::clipboard::read(), None);
        assert_eq!(editor.text(), "s3cret");
        // Hidden again as soon as the flag is cleared.
        editor.reveal = false;
        assert!(!painted(&mut editor).contains("s3cret"));
    }
    #[test]
    fn a_field_with_room_again_shows_its_text_from_the_beginning() {
        let mut editor = Editor::new(InputKind::Text, "\u{e000}".repeat(6));
        let mut scene = Scene::<()>::default();
        let face = crate::Typeface::new(crate::testfont::rectangle(250, 500, 875)).unwrap();
        let mut hidden = |editor: &mut Editor, width: f32| {
            let field = Rect::new(0., 0., width, 40.);
            scene.reset(field);
            face.fallback(&mut scene);
            editor.paint(&mut scene, field, 16., 0xffffff, 0, 0xff0000);
            editor.scroll
        };
        let narrow = hidden(&mut editor, 10.);
        let (all, one) = (editor.width(18), editor.width(3));
        let same = |one: f32, other: f32| (one - other).abs() < 0.01;
        assert!(one > 0. && same(narrow, all - 7.), "{narrow} of {all}");
        // It becomes wide, as one that opens.
        assert_eq!(hidden(&mut editor, all + 10.), 0.);
        // What is taken from the end is made up for from the beginning, and the caret stays where it is seen.
        let room = 3. * one;
        let before = hidden(&mut editor, room);
        editor.select(15, 18);
        editor.insert("");
        assert!(same(hidden(&mut editor, room), before - one));
        // Somewhere in the middle, with more on both sides, nothing moves.
        editor.select(9, 9);
        assert!(same(hidden(&mut editor, room), before - one));
    }
    #[test]
    fn popup_editor_projects_caret_and_selects_in_local_units() {
        let mut editor = Editor::new(InputKind::Text, "\u{e000}\u{e000}");
        let mut scene = Scene::<()>::default();
        let r = Rect::new(0., 0., 128., 64.);
        scene.reset(r);
        crate::Typeface::new(crate::testfont::rectangle(250, 500, 875))
            .unwrap()
            .fallback(&mut scene);
        editor.select(3, 3);
        scene.scale_about((64., 32.), 0.5, |s| {
            s.clip_rounded(r, 18., |s| editor.paint(s, r, 32., 0xffffff, 0, 0xff0000))
        });
        assert_eq!(editor.caret(), Rect::new(46., 16., 1., 32.));
        assert!(!editor.contains((32., 16.)));
        assert!(editor.contains((46., 32.)));
        editor.place(56., false);
        assert_eq!(editor.selection(), (6, 6));
    }
    #[test]
    fn caret_and_hit_testing_follow_the_last_painted_font_chain() {
        let mut editor = Editor::new(InputKind::Text, "\u{e000}\u{e000}");
        let mut scene = Scene::<()>::default();
        let view = Rect::new(0., 0., 128., 64.);
        for (advance, width) in [(875, 28.), (375, 12.)] {
            scene.reset(view);
            crate::Typeface::new(crate::testfont::rectangle(250, 500, advance))
                .unwrap()
                .fallback(&mut scene);
            editor.select(3, 3);
            editor.paint(&mut scene, view, 32., 0xffffff, 0, 0xff0000);
            let Some(crate::Primitive::Quad { rect, .. }) = scene.primitives.last() else {
                panic!()
            };
            assert!((rect.x - width).abs() < 0.001);
            editor.place(width * 1.6, false);
            assert_eq!(editor.selection(), (6, 6));
        }
    }

    #[test]
    fn only_a_visible_native_field_receives_the_touch_stream() {
        assert_eq!((InputKind::Draft as i32, InputKind::Direct as i32), (9, 10));
        let mut editor = Editor::new(InputKind::Text, "");
        editor.bounds = Rect::new(10., 20., 60., 30.);
        let inside = (25., 35.);
        for kind in [
            InputKind::Text,
            InputKind::Multiline,
            InputKind::Password,
            InputKind::Search,
            InputKind::Address,
            InputKind::Email,
            InputKind::Number,
            InputKind::Phone,
        ] {
            editor.kind = kind;
            assert!(editor.native_touch(inside, true));
            assert!(!editor.native_touch(inside, false));
            assert!(!editor.native_touch((70., 35.), true));
        }
        for kind in [InputKind::Draft, InputKind::Direct] {
            editor.kind = kind;
            assert!(!editor.native_touch(inside, true));
        }
        // One the application lays out is its own to paint, whatever kind it is, for as long as that is so.
        struct Everywhere;
        impl Placement for Everywhere {
            fn caret(&self) -> Rect {
                Rect::new(10., 20., 2., 30.)
            }
            fn contains(&self, _: f32, _: f32) -> bool {
                true
            }
            fn nearest(&self, _: f32, _: f32) -> usize {
                0
            }
        }
        for kind in [InputKind::Multiline, InputKind::Text, InputKind::Password] {
            editor.kind = kind;
            editor.place_with(Box::new(Everywhere));
            assert!(!editor.native_touch(inside, true));
            editor.take_placement();
            assert!(editor.native_touch(inside, true));
        }
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn draft_line_break_and_submit_are_different_intents() {
        use crate::{KeyValue, Keystroke, Modifiers, NamedKey};
        let mut draft = Editor::new(InputKind::Draft, "first");
        let enter = Keystroke::new(KeyValue::Named(NamedKey::Enter)).text("\r");
        assert_eq!(
            draft.key(&enter.modifiers(Modifiers::SHIFT)),
            Some(Input::Type)
        );
        draft.insert("second");
        assert_eq!(draft.key(&enter), Some(Input::Submit));
        assert_eq!(draft.text(), "first\nsecond");
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn paste_preserves_line_breaks_in_drafts_but_not_single_line_fields() {
        let mut draft = Editor::new(InputKind::Draft, "ab");
        let mut single = Editor::new(InputKind::Text, "ab");
        for editor in [&mut draft, &mut single] {
            editor.select(1, 1);
            editor.paste("x\ny\rz");
        }
        assert_eq!(draft.text(), "ax\ny\rzb");
        assert_eq!(single.text(), "ax y zb");
    }

    #[test]
    fn direct_text_is_drained_once_and_resets_the_selection() {
        let mut direct = Editor::new(InputKind::Direct, "");
        direct.insert("a");
        direct.insert("界");
        direct.select(1, 4);
        assert_eq!(direct.drain(), "a界");
        assert_eq!(direct.text(), "");
        assert_eq!(direct.selection(), (0, 0));
        assert_eq!(direct.drain(), "");
        direct.insert("b");
        assert_eq!(direct.drain(), "b");
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn draining_a_direct_stream_never_commits_preedit() {
        use Composition as Ime;
        let mut direct = Editor::new(InputKind::Direct, "");
        direct.ime(Ime::Commit("a".into()));
        direct.ime(Ime::Preedit("ni".into()));
        assert_eq!(direct.drain(), "a");
        direct.ime(Ime::Commit("你".into()));
        assert_eq!(direct.drain(), "你");
    }

    #[test]
    fn reversed_selection_and_composition_are_utf16_on_android_only() {
        let mut e = Editor::new(InputKind::Text, "");
        e.receive("a😀ț".into(), (4, 1), (1, 3));
        assert_eq!(e.selection(), (7, 1));
        assert_eq!(e.composing(), Some(1..5));
        e.insert("ă");
        assert_eq!(e.text(), "aăț");
        assert_eq!(e.selection(), (3, 3));
        assert_eq!(byte("😀", 1), 0);
        assert_eq!(byte("😀", 5), 4);
    }
    #[cfg(not(target_os = "android"))]
    #[test]
    fn selection_moves_across_whole_graphemes_and_replaces_preedit() {
        use Composition as Ime;
        let mut e = Editor::new(InputKind::Text, "x👩‍💻a\u{301}");
        e.move_to(false, true, false);
        e.move_to(false, true, false);
        assert_eq!(e.range().start, 1);
        e.ime(Ime::Preedit("n".into()));
        e.ime(Ime::Preedit("ni".into()));
        e.ime(Ime::Commit("你".into()));
        assert_eq!(e.text(), "x你");
    }
}
