use crate::Theme;
use xen::{Description, Element, Key, Rect, Role, Scene, element};

/// A modal panel that removes earlier interactions without dimming the scene.
/// Paint it last over the whole view; the application owns whether it stays open.
#[must_use]
pub struct Dialog<'a, E> {
    panel: Rect,
    content: E,
    theme: &'a Theme,
    name: Option<&'a str>,
}

impl<'a, E> Dialog<'a, E> {
    /// Clip `content` to `panel` in scene coordinates without binding a dismissal action.
    pub fn new(panel: Rect, content: E, theme: &'a Theme) -> Self {
        Self {
            panel,
            content,
            theme,
            name: None,
        }
    }

    /// Supply the dialog's title instead of collecting the entire panel's text as its name.
    pub fn named(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }

    /// Bind [`Key::Back`] and presses inside the paint bounds but outside the panel to `action`.
    /// Both send [`xen::Event::Press`]; the application decides whether to dismiss the dialog.
    pub fn on_dismiss<A: Copy>(self, action: A) -> impl Element<A>
    where
        E: Element<A>,
    {
        element(move |s, bounds| self.paint_modal(s, bounds, Some(action)))
    }

    fn paint_modal<A: Copy>(self, s: &mut Scene<A>, bounds: Rect, dismiss: Option<A>)
    where
        E: Element<A>,
    {
        s.modal(|s| {
            if let Some(action) = dismiss {
                s.hit(bounds, action);
                s.on_key(Key::Back, action);
                s.inert(self.panel, |_| {});
            }
            let mut dialog = Description::new(Role::Dialog, self.panel);
            if let Some(name) = self.name {
                dialog = dialog.name(name);
            }
            s.describe(dialog, |s| {
                let t = self.theme;
                t.panel(s, self.panel, t.radius, t.surface, Some(t.border));
                s.clip(self.panel, |s| self.content.paint(s, self.panel));
            });
        });
    }
}

impl<A: Copy, E: Element<A>> Element<A> for Dialog<'_, E> {
    fn paint(self, scene: &mut Scene<A>, bounds: Rect) {
        self.paint_modal(scene, bounds, None);
    }
}
