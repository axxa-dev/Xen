use crate::Theme;
use xen::{Description, Editor, Element, Event, Input, InputKind, Rect, Role, Scene};

/// A text field backed by an application-owned [`Editor`].
/// Every paint sets [`Editor::typeface`] from [`Theme::regular`], even when inactive, so caret
/// measurement and pointer placement use the same face between frames.
#[must_use]
pub struct TextField<'a, A> {
    id: A,
    editor: &'a mut Editor,
    theme: &'a Theme,
    placeholder: &'a str,
    name: Option<&'a str>,
    focused: bool,
}

impl<'a, A> TextField<'a, A> {
    /// Borrow the editor for this frame; an [`Event::Press`] on `id` requests activation.
    /// The application chooses when to activate the editor and receives its input on the same `id`.
    pub fn new(id: A, editor: &'a mut Editor, theme: &'a Theme) -> Self {
        Self {
            id,
            editor,
            theme,
            placeholder: "",
            name: None,
            focused: false,
        }
    }
    /// Show `text` when inactive and empty, and use it as the field's default name.
    pub fn placeholder(mut self, text: &'a str) -> Self {
        self.placeholder = text;
        self
    }
    /// Override the placeholder as the field name. The editor's value is never used.
    pub fn named(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }
    /// Paint the active editor while exposing it and its identity through [`xen::Render::editor`].
    /// Keyboard focus alone shows an outline without activating editing.
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }
}

impl TextField<'_, ()> {
    /// Borrow the editor's already updated text on [`Input::Type`], or return `None` otherwise.
    pub fn changed<'a>(event: &Event, editor: &'a Editor) -> Option<&'a str> {
        matches!(event, Event::Input(Input::Type)).then(|| editor.text())
    }
    /// Borrow the editor's current text on [`Input::Submit`] without clearing or deactivating it.
    pub fn submitted<'a>(event: &Event, editor: &'a Editor) -> Option<&'a str> {
        matches!(event, Event::Input(Input::Submit)).then(|| editor.text())
    }
}

impl<A: Copy + Eq> Element<A> for TextField<'_, A> {
    fn paint(self, s: &mut Scene<A>, bounds: Rect) {
        let description = Description::new(Role::TextField, bounds)
            .target(self.id)
            .name(self.name.unwrap_or(self.placeholder));
        s.describe(description, |s| {
            let t = self.theme;
            let focused = self.focused || s.feedback.focused == Some(self.id);
            let outline = if focused { t.focus } else { t.border };
            t.panel(s, bounds, t.radius, t.control, Some(outline));
            s.control(bounds, self.id);
            let inner = bounds.inset(t.radius + t.stroke, t.stroke);
            let editor = self.editor;
            editor.typeface.clone_from(&t.regular);
            if self.focused {
                editor.paint(
                    s,
                    inner,
                    t.text_size * s.text_scale,
                    t.text,
                    t.control,
                    t.selection,
                );
            } else if editor.text().is_empty() {
                t.label(self.placeholder, t.muted).paint(s, inner);
            } else {
                // Never expose the contents or length of an inactive password.
                let text = if editor.kind == InputKind::Password {
                    "••••••"
                } else {
                    editor.text()
                };
                t.label(text, t.text).paint(s, inner);
            }
        });
    }
}
