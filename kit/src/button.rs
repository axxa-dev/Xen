use crate::Theme;
use xen::{Description, Element, Rect, Role, Scene};

/// A pointer and keyboard control around an arbitrary child element.
/// Activation sends [`xen::Event::Press`] to the supplied action; child controls take priority.
#[must_use = "paint the button to register its action"]
pub struct Button<'a, A, E> {
    action: A,
    child: E,
    theme: &'a Theme,
    enabled: bool,
    primary: bool,
    bare: bool,
    name: Option<&'a str>,
}

impl<'a, A, E> Button<'a, A, E> {
    /// Create an enabled button whose description takes its name from the text painted by `child`.
    pub fn new(action: A, child: E, theme: &'a Theme) -> Self {
        Self {
            action,
            child,
            theme,
            enabled: true,
            primary: false,
            bare: false,
            name: None,
        }
    }
    /// Supply a name when the child paints an icon instead of a label.
    pub fn named(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }
    /// When disabled, still paint the child but discard its interactions and shield the bounds.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    /// Use the accent fill unless [`Button::bare`] is set; the child supplies its foreground.
    pub fn primary(mut self) -> Self {
        self.primary = true;
        self
    }

    /// Omit the fill in every state, keeping the target, keyboard focus ring and disabled shield.
    /// The child can use the button's action in [`Scene::feedback`] to draw its own response.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }
}

// Four edge quads leave the child's interior untouched, even over a nonuniform background.
pub(crate) fn focus_ring<A: Copy>(s: &mut Scene<A>, r: Rect, theme: &Theme) {
    let stroke = theme.stroke.clamp(0., r.w.min(r.h) * 0.5);
    let side = r.h - 2. * stroke;
    for edge in [
        r.band(0., stroke),
        r.band(r.h - stroke, stroke),
        r.at(0., stroke, stroke, side),
        r.at(r.w - stroke, stroke, stroke, side),
    ] {
        s.quad(edge, 0., theme.focus);
    }
}

impl<A: Copy + Eq, E: Element<A>> Element<A> for Button<'_, A, E> {
    fn paint(self, scene: &mut Scene<A>, bounds: Rect) {
        scene.clip(bounds, |s| {
            let mut description = Description::new(Role::Button, bounds).target(self.action);
            if let Some(name) = self.name {
                description = description.name(name);
            }
            let paint = |s: &mut Scene<A>| {
                let t = self.theme;
                if self.enabled && self.bare {
                    s.control(bounds, self.action);
                } else if self.enabled {
                    t.control(
                        s,
                        bounds,
                        t.radius,
                        self.action,
                        self.primary.then_some(t.accent),
                    );
                } else if !self.bare {
                    s.quad(bounds, t.radius, t.disabled);
                }
                self.child.paint(s, bounds);
                if self.bare && self.enabled && s.feedback.focused == Some(self.action) {
                    focus_ring(s, bounds, t);
                }
            };
            if self.enabled {
                s.describe(description, paint);
            } else {
                s.inert(bounds, |s| s.describe(description, paint));
            }
        });
    }
}
