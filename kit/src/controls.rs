use crate::Theme;
use std::ops::RangeInclusive;
use xen::{Align, Description, DragPhase, Element, Event, Rect, Role, Scene, Value, element};

/// A press target displaying a Boolean owned by the application.
/// Read [`Switch::toggled`] at input time to obtain the next value.
#[must_use]
pub struct Switch<'a, A> {
    id: A,
    on: bool,
    theme: &'a Theme,
    name: &'a str,
}

impl<'a, A> Switch<'a, A> {
    /// Show the current `on` value and route pointer and keyboard activation to `id`.
    pub fn new(id: A, on: bool, theme: &'a Theme) -> Self {
        Self {
            id,
            on,
            theme,
            name: "",
        }
    }

    /// Supply the switch's descriptive name; the switch paints no text of its own.
    pub fn named(mut self, name: &'a str) -> Self {
        self.name = name;
        self
    }
}

impl Switch<'_, ()> {
    /// Return the opposite of `on` for [`Event::Press`] on this switch, or `None` otherwise.
    pub fn toggled(event: &Event, on: bool) -> Option<bool> {
        matches!(event, Event::Press).then_some(!on)
    }
}

impl<A: Copy + Eq> Element<A> for Switch<'_, A> {
    fn paint(self, s: &mut Scene<A>, bounds: Rect) {
        let description = Description::new(Role::Switch, bounds)
            .target(self.id)
            .value(Value::On(self.on))
            .name(self.name);
        s.describe(description, |s| {
            let t = self.theme;
            t.control(
                s,
                bounds,
                bounds.h * 0.5,
                self.id,
                self.on.then_some(t.accent),
            );
            let track = bounds.inset(t.stroke * 2., t.stroke * 2.);
            let size = track.h.min(track.w);
            let (x, color) = if self.on {
                (track.w - size, t.on_accent)
            } else {
                (0., t.text)
            };
            s.quad(
                track.at(x, (track.h - size) * 0.5, size, size),
                size * 0.5,
                color,
            );
        });
    }
}

/// A horizontal drag target displaying the application's value within a range.
/// Use [`Slider::changed`] to read the value at input time.
#[must_use]
pub struct Slider<'a, A> {
    id: A,
    value: f32,
    range: RangeInclusive<f32>,
    theme: &'a Theme,
    name: &'a str,
}

impl<'a, A> Slider<'a, A> {
    /// Route drags to `id` and draw `value` between the left and right endpoints of `range`.
    pub fn new(id: A, value: f32, range: RangeInclusive<f32>, theme: &'a Theme) -> Self {
        Self {
            id,
            value,
            range,
            theme,
            name: "",
        }
    }

    /// Supply the slider's descriptive name; the slider paints no text of its own.
    pub fn named(mut self, name: &'a str) -> Self {
        self.name = name;
        self
    }
}

impl Slider<'_, ()> {
    /// Map a drag in the captured bounds to `range`, clamping at the endpoints.
    /// Accept [`DragPhase::Start`] to capture the pointer; cancellation and non-drags return `None`.
    pub fn changed(event: &Event, range: RangeInclusive<f32>) -> Option<f32> {
        let Event::Drag(drag) = event else {
            return None;
        };
        if drag.phase == DragPhase::Cancel || drag.bounds.w <= 0. {
            return None;
        }
        let t = ((drag.point.0 - drag.bounds.x) / drag.bounds.w).clamp(0., 1.);
        let (left, right) = range.into_inner();
        let value = left * (1. - t) + right * t;
        value.is_finite().then_some(value)
    }
}

impl<A: Copy> Element<A> for Slider<'_, A> {
    fn paint(self, s: &mut Scene<A>, bounds: Rect) {
        let (left, right) = self.range.into_inner();
        let fraction = if left == right {
            0.
        } else {
            ((self.value - left) / (right - left)).clamp(0., 1.)
        };
        let description = Description::new(Role::Slider, bounds)
            .target(self.id)
            .value(Value::Number {
                value: self.value,
                min: left.min(right),
                max: left.max(right),
            })
            .name(self.name);
        s.describe(description, |s| {
            s.quad(bounds, self.theme.radius, self.theme.control);
            s.quad(
                bounds.at(0., 0., bounds.w * fraction, bounds.h),
                self.theme.radius,
                self.theme.accent,
            );
            s.hit(bounds, self.id);
        });
    }
}

/// Equal-width tabs with a selection owned by the application.
/// Bind each tab to its own press identity with [`Tabs::on_select`].
#[must_use]
pub struct Tabs<'a> {
    labels: &'a [&'a str],
    selected: usize,
    theme: &'a Theme,
}

impl<'a> Tabs<'a> {
    /// Use `labels` as both captions and names, highlighting the zero-based `selected` index.
    pub fn new(labels: &'a [&'a str], selected: usize, theme: &'a Theme) -> Self {
        Self {
            labels,
            selected,
            theme,
        }
    }

    /// Bind an [`Event::Press`] target exactly once per visible tab, in ascending index order.
    /// The mapper runs during painting, not when the tab is pressed.
    pub fn on_select<A: Copy + Eq>(self, mut action: impl FnMut(usize) -> A) -> impl Element<A> {
        element(move |s, bounds| {
            let t = self.theme;
            let width = bounds.w / self.labels.len().max(1) as f32;
            for (i, label) in self.labels.iter().enumerate() {
                let tab = bounds.at(i as f32 * width, 0., width, bounds.h);
                s.clip(tab, |s| {
                    let selected = i == self.selected;
                    let id = action(i);
                    let description = Description::new(Role::Tab, tab)
                        .target(id)
                        .value(Value::Selected(selected))
                        .name(label);
                    s.describe(description, |s| {
                        t.control(s, tab, t.radius, id, selected.then_some(t.selected));
                        let color = if selected { t.on_selected } else { t.text };
                        t.strong_label(label, color)
                            .align(Align::Center)
                            .paint(s, tab);
                    });
                });
            }
        })
    }
}
