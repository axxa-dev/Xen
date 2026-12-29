use crate::Theme;
use crate::motion::{Binding, Marked, Marker};
use xen::{Description, Element, Event, ListState, Rect, Role, Scene, Value, element};

/// A visible row passed to the painter supplied to [`List::row`].
#[derive(Clone, Copy, Debug)]
pub struct ListRow<A> {
    /// Zero-based index in the whole list, not just the visible rows.
    pub index: usize,
    /// Full row rectangle in scene coordinates, even when only part is visible.
    pub bounds: Rect,
    /// Whether this index matches [`List::selected`], including for passive rows.
    pub selected: bool,
    /// The press identity resolved by [`List::on_select`], or `None` for a passive row.
    pub action: Option<A>,
}

/// A virtualized list of uniform rows with an independent scroll identity.
/// Rows have no press target or automatic fill unless you call [`List::on_select`].
#[must_use]
pub struct List<'a, A, F = fn(usize) -> A> {
    id: A,
    state: &'a mut ListState,
    count: usize,
    row_height: f32,
    theme: &'a Theme,
    selected: Option<usize>,
    name: Option<&'a str>,
    action: Option<F>,
}

impl<'a, A> List<'a, A> {
    /// Borrow the application's scroll state for `count` rows of `row_height` logical units.
    /// The list receives scroll events on `id`, independently of any row actions.
    pub fn new(
        id: A,
        state: &'a mut ListState,
        count: usize,
        row_height: f32,
        theme: &'a Theme,
    ) -> Self {
        Self {
            id,
            state,
            count,
            row_height,
            theme,
            name: None,
            selected: None,
            action: None,
        }
    }
    /// Bind each visible row to an [`Event::Press`] target during painting.
    /// The mapper runs exactly once per visible row in ascending index order, before its painter.
    pub fn on_select<F: FnMut(usize) -> A>(self, action: F) -> List<'a, A, F> {
        List {
            id: self.id,
            state: self.state,
            count: self.count,
            row_height: self.row_height,
            theme: self.theme,
            selected: self.selected,
            name: self.name,
            action: Some(action),
        }
    }
}

impl<'a, A, F> List<'a, A, F> {
    /// Replace the selected-row fill with a leading rail. Passive content stays passive.
    pub fn marker(self, marker: &'a mut Marker) -> Marked<'a, A, Self>
    where
        A: Copy,
    {
        let theme = self.theme;
        Marked::new(self, marker, theme)
    }
    /// Give the list a stable name independent of the currently visible rows.
    pub fn named(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }

    /// Mark the application's selected index, or `None` for no selection.
    /// Passive rows report this flag to the painter without painting a highlight.
    pub fn selected(mut self, index: Option<usize>) -> Self {
        self.selected = index;
        self
    }
}

impl<A: Copy + Eq, F: FnMut(usize) -> A> List<'_, A, F> {
    /// Paint visible rows in order, clipped to each row and the list viewport.
    /// Nested controls take priority over the optional row target.
    pub fn row(self, paint: impl FnMut(&mut Scene<A>, ListRow<A>)) -> impl Element<A> {
        element(move |s, r| self.compose(s, r, paint, None))
    }
    fn compose(
        mut self,
        s: &mut Scene<A>,
        bounds: Rect,
        mut paint: impl FnMut(&mut Scene<A>, ListRow<A>),
        binding: Option<Binding<'_, A>>,
    ) {
        let t = self.theme;
        let mut description = Description::new(Role::List, bounds).target(self.id);
        if let Some(name) = self.name {
            description = description.name(name);
        }
        let mut first = None;
        s.describe(description, |s| {
            self.state.paint(
                s,
                bounds,
                self.count,
                self.row_height,
                self.id,
                |s, index, bounds| {
                    if first.is_none() {
                        first = Some((index, bounds.y));
                    }
                    let row = ListRow {
                        index,
                        bounds,
                        selected: self.selected == Some(index),
                        action: self.action.as_mut().map(|map| map(index)),
                    };
                    // A passive row is still a list item to a reader; only the
                    // target, its fill and its tab stop depend on `on_select`.
                    let mut item = Description::new(Role::ListItem, bounds);
                    if row.action.is_some() || self.selected.is_some() {
                        item = item.value(Value::Selected(row.selected));
                    }
                    if let Some(id) = row.action {
                        item = item.target(id);
                    }
                    s.describe(item, |s| {
                        if let Some(id) = row.action {
                            t.control(
                                s,
                                bounds,
                                t.radius,
                                id,
                                (row.selected && binding.is_none()).then_some(t.selected),
                            );
                        }
                        paint(s, row);
                    });
                },
            );
        });
        if let Some(b) = binding
            && (first.is_some() || self.count == 0)
        {
            let width = b.thickness.min(bounds.w);
            let selected = self
                .selected
                .filter(|&i| self.action.is_some() && i < self.count);
            b.rail(s, bounds, selected, |i| {
                let (start, y) = first?;
                let delta = (i as f64 - start as f64) * f64::from(self.row_height);
                (i < self.count)
                    .then(|| Rect::new(bounds.x, y + delta as f32, width, self.row_height))
            });
        }
    }
}

impl<'a, A: Copy + Eq, F: FnMut(usize) -> A> Marked<'a, A, List<'a, A, F>> {
    /// Set the leading rail thickness, in logical units. Defaults to the theme stroke.
    pub fn thickness(mut self, value: f32) -> Self {
        self.binding.thickness = value.max(0.);
        self
    }
    /// Paint visible rows once, then the shared rail above their content.
    pub fn row(self, paint: impl FnMut(&mut Scene<A>, ListRow<A>)) -> impl Element<A> {
        element(move |s, r| self.control.compose(s, r, paint, Some(self.binding)))
    }
}
impl<'a, A: Copy> Marked<'a, A, List<'a, A>> {
    /// Make the list selectable with one identity per visible row.
    pub fn on_select<F: FnMut(usize) -> A>(self, action: F) -> Marked<'a, A, List<'a, A, F>> {
        Marked {
            control: self.control.on_select(action),
            binding: self.binding,
        }
    }
}
impl List<'_, ()> {
    /// Apply an [`Event::Scroll`] addressed to the list and return whether the position changed.
    /// Other events and attempts to scroll past an edge return `false`.
    pub fn scrolled(event: &Event, state: &mut ListState) -> bool {
        matches!(event, Event::Scroll(by) if state.scroll(*by))
    }
}
