use crate::{
    Theme,
    button::focus_ring,
    motion::{Binding, Brush, Frame, Marked, Marker, Playback, Slime, Snap, Style},
};
use std::ops::RangeInclusive;
use xen::{Align, Description, DragPhase, Element, Event, Rect, Role, Scene, Value, element};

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

/// Chrome of an equal-cell choice. Independent of its marker's motion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabLook {
    /// A separate surface for each tab.
    #[default]
    Flat,
    /// A single outlined panel with a shared marker.
    Segmented,
}
/// Metrics and accent contrast of the segmented appearance.
#[derive(Clone, Copy)]
pub struct SegmentLook {
    /// Inner padding and additional panel radius.
    pub pad: f32,
    /// Caption size relative to the theme.
    pub scale: f32,
    /// Contrasting caption ink for a given accent.
    pub foreground: fn(u32) -> u32,
}
impl Default for SegmentLook {
    fn default() -> Self {
        Self {
            pad: 4.,
            scale: 15. / 16.,
            foreground: |accent| {
                let luminance = ((accent >> 16) & 255) * 299
                    + ((accent >> 8) & 255) * 587
                    + (accent & 255) * 114;
                if luminance > 160_000 {
                    0x181818
                } else {
                    0xffffff
                }
            },
        }
    }
}
/// An equal-width one-of-N choice, with optional segmented chrome and motion.
#[must_use]
pub struct Tabs<'a> {
    labels: &'a [&'a str],
    selected: usize,
    theme: &'a Theme,
    look: TabLook,
    segments: SegmentLook,
}
impl<'a> Tabs<'a> {
    /// Use the labels as both captions and accessible names.
    pub fn new(labels: &'a [&'a str], selected: usize, theme: &'a Theme) -> Self {
        Self {
            labels,
            selected,
            theme,
            look: TabLook::Flat,
            segments: SegmentLook::default(),
        }
    }
    /// A shared panel with the original dripping marker. An invalid index selects the first cell.
    /// Equivalent to choosing segmented appearance and [Slime] separately.
    pub fn segmented<A: Copy>(
        labels: &'a [&'a str],
        selected: usize,
        marker: &'a mut Marker,
        theme: &'a Theme,
    ) -> Marked<'a, A, Self> {
        Self::new(labels, selected, theme)
            .appearance(TabLook::Segmented)
            .marker(marker)
            .motion(&Slime::DEFAULT)
    }
    /// Choose a shared panel or individual tab surfaces without selecting motion.
    pub fn appearance(mut self, look: TabLook) -> Self {
        self.look = look;
        self
    }
    /// Configure the shared panel's padding, typography and contrast.
    pub fn segment_look(mut self, look: SegmentLook) -> Self {
        self.segments = look;
        self
    }
    /// Borrow a marker before choosing a style and binding actions.
    pub fn marker<A: Copy>(self, marker: &'a mut Marker) -> Marked<'a, A, Self> {
        let theme = self.theme;
        Marked::new(self, marker, theme)
    }
    /// Bind one press identity per visible choice, in ascending order.
    pub fn on_select<A: Copy + Eq>(self, action: impl FnMut(usize) -> A) -> impl Element<A> {
        element(move |s, r| self.compose(s, r, action, None))
    }
    fn compose<A: Copy + Eq>(
        self,
        s: &mut Scene<A>,
        bounds: Rect,
        mut action: impl FnMut(usize) -> A,
        mut binding: Option<Binding<'_, A>>,
    ) {
        let t = self.theme;
        let count = self.labels.len();
        let grouped = self.look == TabLook::Segmented;
        let pad = if grouped { self.segments.pad } else { 0. };
        let lane = bounds.inset(pad, pad);
        if count == 0 || lane.w <= 0. || lane.h <= 0. {
            if let Some(b) = binding {
                b.marker.reset();
            }
            return;
        }
        let selected = if grouped && self.selected >= count {
            0
        } else {
            self.selected
        };
        let width = lane.w / count as f32;
        let place = |i: usize| (i < count).then(|| lane.at(i as f32 * width, 0., width, lane.h));
        let brush = Brush {
            ink: if grouped { t.accent } else { t.selected },
            radius: t.radius,
        };
        let frame = if let Some(b) = binding.as_mut() {
            b.marker
                .slot(
                    s,
                    selected,
                    Playback {
                        view: bounds,
                        fixed: None,
                        brush,
                        style: b.style,
                        reduced: b.reduced,
                    },
                    place,
                )
                .endpoint()
        } else {
            Frame::rest(place(selected).unwrap_or_default(), brush)
        };
        let marked = binding.is_some();
        s.clip(bounds, |s| {
            if grouped {
                t.panel(s, bounds, t.radius + pad, t.control, Some(t.border));
            } else if marked {
                for i in 0..count {
                    s.quad(
                        lane.at(i as f32 * width, 0., width, lane.h),
                        t.radius,
                        t.control,
                    );
                }
            }
            let mut lit = None;
            if (grouped || marked) && selected < count {
                let clip = if grouped {
                    bounds.inset(t.stroke, t.stroke)
                } else {
                    bounds
                };
                let style = binding.as_ref().map_or(&Snap as &dyn Style<A>, |b| b.style);
                s.clip(clip, |s| lit = style.paint(s, frame));
            }
            for (i, &label) in self.labels.iter().enumerate() {
                let tab = lane.at(i as f32 * width, 0., width, lane.h);
                s.clip(tab, |s| {
                    let id = action(i);
                    let selected = i == selected;
                    let description = Description::new(Role::Tab, tab)
                        .target(id)
                        .value(Value::Selected(selected))
                        .name(label);
                    s.describe(description, |s| {
                        let covered =
                            lit.is_some_and(|r| r.contains(tab.x + width / 2., tab.y + tab.h / 2.));
                        if grouped || marked {
                            s.control(tab, id);
                        } else {
                            t.control(s, tab, t.radius, id, selected.then_some(t.selected));
                        }
                        if grouped {
                            let ink = if covered {
                                (self.segments.foreground)(t.accent)
                            } else {
                                t.muted
                            };
                            let size = t.text_size * self.segments.scale;
                            let text = t.label_at(label, size, ink);
                            text.align(Align::Center).paint(s, tab.inset(t.stroke, 0.));
                        } else {
                            // The contrast region can shrink or vanish at the gap.
                            // Do not paint opaque feedback across the marker's path.
                            if marked
                                && !crate::motion::crosses(frame.from, frame.to, tab)
                                && (s.feedback.hovered == Some(id)
                                    || s.feedback.pressed == Some(id))
                            {
                                t.control_surface(s, tab, t.radius, id, None);
                            }
                            let on = if marked { covered } else { selected };
                            t.strong_label(label, if on { t.on_selected } else { t.text })
                                .align(Align::Center)
                                .paint(s, tab);
                        }
                        if (grouped || marked) && s.feedback.focused == Some(id) {
                            focus_ring(s, tab, t);
                        }
                    });
                });
            }
        });
    }
}
impl<'a, A: Copy + Eq> Marked<'a, A, Tabs<'a>> {
    /// Bind exactly one identity per visible choice; only the picture is delayed.
    pub fn on_select(self, action: impl FnMut(usize) -> A) -> impl Element<A> {
        element(move |s, r| self.control.compose(s, r, action, Some(self.binding)))
    }
}
