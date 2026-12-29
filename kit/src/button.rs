use crate::{HoldState, Theme};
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
    locked: bool,
    held: Option<&'a mut HoldState>,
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
            locked: false,
            held: None,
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
    /// When locked, paint as a disabled button that still hears: it can be pointed at, reached with the Tab key and
    /// pressed. The application knows that it is locked, and says why instead of acting:
    /// [`TooltipState::tell`](crate::TooltipState::tell).
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }
    /// Has the press last: the button is tinted and its lower edge drawn in the accent as far as it was held, also a
    /// primary one, and [`HoldState::read`] says when it is done. While it is disabled or locked nothing of it is held.
    /// Another look is [`Button::bare`] and what the application makes of [`HoldState::progress`].
    pub fn held(mut self, state: &'a mut HoldState) -> Self {
        self.held = Some(state);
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
        let is_held = self.held.is_some();
        let progress = self.held.map_or(0., |state| {
            if !self.enabled || self.locked {
                state.reset();
            }
            state.frame(scene, self.action);
            state.progress(scene.now())
        });
        scene.clip(bounds, |s| {
            let mut description = Description::new(Role::Button, bounds)
                .target(self.action)
                .blocked(self.locked);
            if let Some(name) = self.name {
                description = description.name(name);
            }
            let paint = |s: &mut Scene<A>| {
                let t = self.theme;
                let accent = (self.primary && !is_held).then_some(t.accent);
                if self.enabled && (self.bare || self.locked) {
                    s.control(bounds, self.action);
                } else if self.enabled {
                    t.control(s, bounds, t.radius, self.action, accent);
                }
                if !self.bare && (self.locked || !self.enabled) {
                    s.quad(bounds, t.radius, t.disabled);
                } else if !self.bare && progress > 0. {
                    // The label stays as readable as it was: a tint behind it, and the accent itself along the edge.
                    s.clip(bounds.at(0., 0., bounds.w * progress, bounds.h), |s| {
                        s.opacity(0.2, |s| s.quad(bounds, t.radius, t.accent));
                        let edge = (2. * t.stroke).min(bounds.h);
                        s.clip(bounds.band(bounds.h - edge, edge), |s| {
                            s.quad(bounds, t.radius, t.accent);
                        });
                    });
                }
                self.child.paint(s, bounds);
                let covered = self.bare || self.locked || progress > 0.;
                if covered && self.enabled && s.feedback.focused == Some(self.action) {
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
