use crate::{
    Theme,
    motion::{Binding, Marked, Marker},
};
use xen::{Description, Element, Event, ListState, Rect, Role, Scene, ScrollAxis, Value, element};

/// Application-owned horizontal position and last selection geometry.
#[derive(Debug, Default)]
pub struct StripState {
    range: ListState,
    shown: Option<Selection>,
}

#[derive(Debug, PartialEq)]
struct Selection {
    index: usize,
    start: f32,
    end: f32,
    viewport: f32,
}

impl StripState {
    /// Fitted offset and limit for an application-painted indicator.
    pub fn range(&self) -> &ListState {
        &self.range
    }

    /// Move to a measured offset, clamped to the last fitted range. Like
    /// manual scrolling, this does not change the selection or re-reveal it.
    pub fn scroll_to(&mut self, offset: f32) -> bool {
        self.range.scroll_to(offset)
    }
}

/// A visible item in a [`Strip`]. Its contents own any activation targets.
#[derive(Clone, Copy, Debug)]
pub struct StripItem {
    /// Index in the supplied widths, including preceding offscreen items.
    pub index: usize,
    /// Original bounds before clipping to the strip and its ancestors.
    pub bounds: Rect,
    /// Whether this item is the application's selection.
    pub selected: bool,
}

/// A clipped horizontal viewport over controls with measured widths.
/// No implicit item press, fill or indicator is added.
#[must_use]
pub struct Strip<'a, A> {
    id: A,
    state: &'a mut StripState,
    widths: &'a [f32],
    gap: f32,
    line_step: f32,
    selected: Option<usize>,
    name: Option<&'a str>,
}

impl<'a, A: Copy> Strip<'a, A> {
    /// Supply the scroll identity, position, item widths, gap and wheel step.
    /// The line step must be positive and finite. Negative widths and gaps become zero.
    pub fn new(
        id: A,
        state: &'a mut StripState,
        widths: &'a [f32],
        gap: f32,
        line_step: f32,
    ) -> Self {
        Self {
            id,
            state,
            widths,
            gap: gap.max(0.),
            line_step,
            selected: None,
            name: None,
        }
    }

    /// Reveal this index when it or its measured position or viewport changes.
    /// A subsequent manual scroll may move it offscreen.
    pub fn selected(mut self, selected: Option<usize>) -> Self {
        self.selected = selected;
        self
    }

    /// An accessible name independent of the visible item labels.
    pub fn named(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }
    /// Draw a selection rail at the bottom of the viewport, above child content.
    pub fn marker(self, marker: &'a mut Marker, theme: &'a Theme) -> Marked<'a, A, Self> {
        Marked::new(self, marker, theme)
    }

    /// Paint only visible items, once each in order. Supply the item controls
    /// and their stable identities here. A child accepting a drag takes priority.
    pub fn item(self, paint: impl FnMut(&mut Scene<A>, StripItem)) -> impl Element<A> {
        element(move |s, r| self.compose(s, r, paint, None))
    }
    fn compose(
        self,
        s: &mut Scene<A>,
        view: Rect,
        mut paint: impl FnMut(&mut Scene<A>, StripItem),
        binding: Option<Binding<'_, A>>,
    ) {
        let visible = s.visible(view);
        if visible.w <= 0. || visible.h <= 0. {
            return;
        }
        // Both passes must accumulate gaps and fractional widths in the
        // same order so a revealed edge is the edge that gets painted.
        let items = self
            .widths
            .iter()
            .enumerate()
            .scan(0., |x, (index, &width)| {
                let start = *x;
                let width = width.max(0.);
                *x = start + width + self.gap;
                Some((index, start, width))
            });
        let mut extent = 0.;
        let mut selected = None;
        for (index, start, width) in items.clone() {
            extent = start + width;
            if self.selected == Some(index) {
                selected = Some(Selection {
                    index,
                    start,
                    end: extent,
                    viewport: view.w,
                });
            }
        }
        let range = &mut self.state.range;
        if !range.fit(view.w, extent, self.line_step) {
            return;
        }
        if selected != self.state.shown {
            if let Some(item) = &selected {
                range.reveal(item.start..item.end);
            }
            self.state.shown = selected;
        }
        let mut description = Description::new(Role::List, view);
        if let Some(name) = self.name {
            description = description.name(name);
        }
        if range.limit() > 0. {
            s.on_scroll_axis(view, self.id, ScrollAxis::Horizontal);
            description = description.target(self.id);
        }
        s.describe(description, |s| {
            s.clip(view, |s| {
                for (index, start, width) in items.clone() {
                    let bounds = view.at(start - range.offset(), 0., width, view.h);
                    if bounds.x >= visible.x + visible.w {
                        break;
                    }
                    if bounds.w <= 0. || bounds.x + bounds.w <= visible.x {
                        continue;
                    }
                    let selected = self.selected == Some(index);
                    let mut item = Description::new(Role::ListItem, bounds);
                    if self.selected.is_some() {
                        item = item.value(Value::Selected(selected));
                    }
                    s.clip(bounds, |s| {
                        s.describe(item, |s| {
                            paint(
                                s,
                                StripItem {
                                    index,
                                    bounds,
                                    selected,
                                },
                            )
                        })
                    });
                }
                if let Some(b) = binding {
                    let height = b.thickness.min(view.h);
                    let current = self.state.shown.as_ref();
                    b.rail(s, view, self.selected, |i| {
                        let (start, width) =
                            if let Some(item) = current.filter(|item| item.index == i) {
                                (item.start, item.end - item.start)
                            } else {
                                let (_, start, width) = items.clone().nth(i)?;
                                (start, width)
                            };
                        (width > 0.).then(|| {
                            view.at(start - range.offset(), view.h - height, width, height)
                        })
                    });
                }
            })
        });
    }
}

impl<'a, A: Copy> Marked<'a, A, Strip<'a, A>> {
    /// Set the bottom rail thickness, in logical units. Defaults to the theme stroke.
    pub fn thickness(mut self, value: f32) -> Self {
        self.binding.thickness = value.max(0.);
        self
    }
    /// Paint children without changing their targets, then the selection rail.
    pub fn item(self, paint: impl FnMut(&mut Scene<A>, StripItem)) -> impl Element<A> {
        element(move |s, r| self.control.compose(s, r, paint, Some(self.binding)))
    }
}

impl Strip<'_, ()> {
    /// Apply a scroll or a release-only swipe addressed to the strip.
    pub fn scrolled(event: &Event, state: &mut StripState) -> bool {
        crate::horizontal_scroll(event).is_some_and(|by| state.range.scroll(by))
    }
}
