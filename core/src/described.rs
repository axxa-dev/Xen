use crate::{Primitive, Rect, Scene};
use std::borrow::Cow;

/// The meaning of a described region, independent of how it is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Role {
    /// An action activated by a press.
    Button,
    /// An independently actionable reference to another destination.
    Link,
    /// An on/off control, normally paired with [`Value::On`].
    Switch,
    /// A numeric control with a range, normally paired with [`Value::Number`].
    Slider,
    /// One selectable tab, not the whole tab strip.
    Tab,
    /// An editor. Its painted contents never contribute to a default name.
    TextField,
    /// A collection of items, optionally a scroll target.
    List,
    /// One visible item of a list.
    ListItem,
    /// A dialog panel, distinct from its backdrop.
    Dialog,
    /// A text passage or label.
    Text,
    /// A picture with an application-supplied name.
    Image,
    /// Related regions without a more specific role.
    Group,
}

/// Control state other than interaction feedback. Text field contents are private.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Value {
    /// The region exposes no value.
    #[default]
    None,
    /// Whether a switch is on.
    On(bool),
    /// Whether a tab or list item is selected.
    Selected(bool),
    /// The current numeric value and its inclusive limits.
    Number {
        /// The value supplied by the application.
        value: f32,
        /// Lower limit.
        min: f32,
        /// Upper limit.
        max: f32,
    },
}

/// Metadata for a single call to [`Scene::describe`]. This registers no interactions.
#[derive(Clone, Copy, Debug)]
#[must_use]
pub struct Description<'a, A> {
    role: Role,
    bounds: Rect,
    target: Option<A>,
    value: Value,
    name: Option<&'a str>,
    blocked: bool,
}

impl<'a, A> Description<'a, A> {
    /// Start a region with a role and logical bounds, without an interaction target.
    pub fn new(role: Role, bounds: Rect) -> Self {
        Self {
            role,
            bounds,
            target: None,
            value: Value::None,
            name: None,
            blocked: false,
        }
    }

    /// Associate the region with an existing application identity.
    pub fn target(mut self, action: A) -> Self {
        self.target = Some(action);
        self
    }

    /// Expose the current control state independently of hover, press and focus.
    pub fn value(mut self, value: Value) -> Self {
        self.value = value;
        self
    }

    /// Override the painted text, for example to name an icon-only button.
    pub fn name(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }

    /// What it does is not to be had now, though it hears whoever asks and may say why. Interactions stay as they are:
    /// [`Scene::inert`] takes them away, and says this by itself.
    pub fn blocked(mut self, blocked: bool) -> Self {
        self.blocked = blocked;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Name {
    Painted(usize, usize),
    Explicit(usize, usize),
}

/// A visible region of this frame. Read its name with [`Scene::name`] before reset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Described<A> {
    /// The region's meaning to a reader.
    pub role: Role,
    /// Visible portion of the supplied bounds, in scene coordinates.
    pub bounds: Rect,
    /// The application's identity, if any. Compare it with [`Scene::feedback`].
    pub target: Option<A>,
    /// The control state supplied during composition.
    pub value: Value,
    /// Index of the enclosing region in [`Scene::described`].
    pub parent: Option<usize>,
    /// Inside inert content, behind a later modal layer, or [said to be so](Description::blocked).
    pub blocked: bool,
    pub(super) name: Name,
}

impl<A: Copy> Scene<A> {
    /// Describe a paint scope. Clipping affects the record, never the closure.
    pub fn describe(&mut self, description: Description<'_, A>, paint: impl FnOnce(&mut Self)) {
        let bounds = self.visible_bounds(description.bounds);
        let visible = bounds.w > 0. && bounds.h > 0.;
        let index = self.described.len();
        let parent = self.described_parent;
        let start = self.primitives.len();
        if visible {
            let name = if let Some(name) = description.name {
                // Keep primitive text ranges and the public paint buffer unchanged.
                let offset = self.described_names.len();
                self.described_names.push_str(name);
                Name::Explicit(offset, self.described_names.len())
            } else {
                Name::Painted(start, start)
            };
            self.described.push(Described {
                role: description.role,
                bounds,
                target: description.target,
                value: description.value,
                parent,
                blocked: description.blocked || self.inert_base.is_some(),
                name,
            });
            self.described_parent = Some(index);
        }
        // A nested zero-opacity group can freeze its names before this
        // field closes. Exclude its contents even while it is being painted.
        let field = self.field_contents.len();
        if description.role == Role::TextField {
            self.field_contents.push(start..usize::MAX);
        }
        paint(self);
        let end = self.primitives.len();
        if visible {
            self.described_parent = parent;
            if description.name.is_none() {
                self.described[index].name = Name::Painted(start, end);
            }
        }
        if description.role == Role::TextField {
            if start == end {
                self.field_contents.truncate(field);
            } else {
                self.field_contents[field].end = end;
            }
        }
    }

    /// Freeze only names that would otherwise point into discarded paint.
    pub(super) fn preserve_names(&mut self, first: usize) {
        for region in &mut self.described[first..] {
            let Name::Painted(start, end) = region.name else {
                continue;
            };
            let offset = self.described_names.len();
            for label in labels(
                &self.primitives,
                &self.text,
                &self.field_contents,
                start..end,
            ) {
                if self.described_names.len() > offset {
                    self.described_names.push(' ');
                }
                self.described_names.push_str(label);
            }
            region.name = Name::Explicit(offset, self.described_names.len());
        }
    }

    /// Visible descriptions in paint order, parents before children.
    pub fn described(&self) -> &[Described<A>] {
        &self.described
    }

    /// Return the explicit name or join the painted labels in order, excluding
    /// text field contents. Only joining several labels requires allocation.
    pub fn name(&self, region: &Described<A>) -> Cow<'_, str> {
        let (start, end) = match region.name {
            Name::Explicit(start, end) => {
                return Cow::Borrowed(self.described_names.get(start..end).unwrap_or_default());
            }
            Name::Painted(start, end) => (start, end),
        };
        let mut labels = labels(
            &self.primitives,
            &self.text,
            &self.field_contents,
            start..end,
        );
        let mut name = Cow::Borrowed(labels.next().unwrap_or_default());
        for label in labels {
            let joined = name.to_mut();
            joined.push(' ');
            joined.push_str(label);
        }
        name
    }
}

fn labels<'a>(
    primitives: &'a [Primitive],
    text: &'a str,
    fields: &'a [std::ops::Range<usize>],
    range: std::ops::Range<usize>,
) -> impl Iterator<Item = &'a str> {
    range.filter_map(move |i| {
        let Primitive::Text { range, .. } = primitives.get(i)? else {
            return None;
        };
        if fields.iter().any(|r| r.contains(&i)) {
            return None;
        }
        text.get(range.clone())
    })
}
