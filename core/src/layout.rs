use crate::{Rect, Scene};

impl Rect {
    /// Place a child relative to this origin. Placement does not clip the
    /// child; an offset can be negative, for instance during scrolling.
    pub fn at(self, x: f32, y: f32, width: f32, height: f32) -> Self {
        Self::new(self.x + x, self.y + y, width.max(0.), height.max(0.))
    }

    /// A full-width horizontal strip at a local vertical offset.
    pub fn band(self, y: f32, height: f32) -> Self {
        self.at(0., y, self.w, height)
    }

    /// Inset both sides of each axis by the requested logical distance, clamped
    /// to between zero and half the available extent.
    pub fn inset(self, horizontal: f32, vertical: f32) -> Self {
        let x = horizontal.max(0.).min(self.w.max(0.) / 2.);
        let y = vertical.max(0.).min(self.h.max(0.) / 2.);
        Self::new(
            self.x + x,
            self.y + y,
            (self.w - 2. * x).max(0.),
            (self.h - 2. * y).max(0.),
        )
    }

    /// Largest centered rectangle with this width-to-height ratio. An invalid
    /// ratio yields an empty rectangle at the center, never a live hit region.
    pub fn fit_aspect(self, ratio: f32) -> Self {
        let (w, h) = if ratio.is_finite() && ratio > 0. {
            (self.w.min(self.h * ratio), self.h.min(self.w / ratio))
        } else {
            (0., 0.)
        };
        self.at((self.w - w) * 0.5, (self.h - h) * 0.5, w, h)
    }

    /// Divide into `N` equal columns from left to right. Clamp the logical gap
    /// to a nonnegative distance that fits between the columns.
    pub fn columns<const N: usize>(self, gap: f32) -> [Self; N] {
        let (size, step) = partition(self.w, gap, N);
        std::array::from_fn(|i| Self::new(self.x + step * i as f32, self.y, size, self.h))
    }

    /// Divide into `N` equal rows from top to bottom. Clamp the logical gap
    /// to a nonnegative distance that fits between the rows.
    pub fn rows<const N: usize>(self, gap: f32) -> [Self; N] {
        let (size, step) = partition(self.h, gap, N);
        std::array::from_fn(|i| Self::new(self.x, self.y + step * i as f32, self.w, size))
    }
}

fn partition(extent: f32, gap: f32, n: usize) -> (f32, f32) {
    let gaps = n.saturating_sub(1) as f32;
    let gap = gap.max(0.).min(extent.max(0.) / gaps.max(1.));
    let size = (extent - gap * gaps).max(0.) / n.max(1) as f32;
    (size, size + gap)
}

/// A horizontal cursor for already measured items. Wraps whole items and
/// advances by the tallest item in each row. No measurement or paint is retained.
#[derive(Clone, Copy, Debug)]
pub struct RowFlow {
    left: f32,
    width: f32,
    used: f32,
    top: f32,
    height: f32,
    column_gap: f32,
    row_gap: f32,
    occupied: bool,
}

impl RowFlow {
    /// Start an empty row at a scene origin, with explicit gaps between items and rows.
    pub fn new(origin: (f32, f32), width: f32, column_gap: f32, row_gap: f32) -> Self {
        Self {
            left: origin.0,
            top: origin.1,
            width: width.max(0.),
            used: 0.,
            column_gap: column_gap.max(0.),
            row_gap: row_gap.max(0.),
            height: 0.,
            occupied: false,
        }
    }

    /// The entire line width, e.g. for measuring a label that needs to wrap.
    pub fn width(&self) -> f32 {
        self.width
    }

    /// Place one item. A width larger than a full line is capped at that width;
    /// pass the height already measured at the capped width.
    pub fn place(&mut self, width: f32, height: f32) -> Rect {
        let width = width.max(0.).min(self.width);
        let height = height.max(0.);
        if self.occupied {
            self.used += self.column_gap;
            if self.used + width > self.width {
                self.top += self.height + self.row_gap;
                self.height = 0.;
                self.used = 0.;
            }
        }
        let rect = Rect::new(self.left + self.used, self.top, width, height);
        self.occupied = true;
        self.used += width;
        self.height = self.height.max(height);
        rect
    }

    /// Bottom of all placed items, or the starting y before the first item. No trailing gap.
    pub fn bottom(&self) -> f32 {
        self.top + self.height
    }
}

/// Logical commands. An explicit binding shadows automatic list navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Navigate back, including Escape and platform Back commands.
    Back,
    /// Activate the focused control before consulting an explicit Enter binding.
    Enter,
    /// Activate the focused control before consulting an explicit Space binding.
    Space,
    /// Move up one line in the selected scroll region unless explicitly bound.
    Up,
    /// Move down one line in the selected scroll region unless explicitly bound.
    Down,
    /// Move a focused horizontal scroll control back one line unless explicitly bound.
    Left,
    /// Move a focused horizontal scroll control forward one line unless explicitly bound.
    Right,
    /// Move toward the start by one viewport unless explicitly bound.
    PageUp,
    /// Move toward the end by one viewport unless explicitly bound.
    PageDown,
    /// Go to the start of the scroll region unless explicitly bound.
    Home,
    /// Go to the end of the scroll region unless explicitly bound.
    End,
    /// Advance focus in control order, wrapping to the first, unless explicitly bound.
    Tab,
    /// Shift+Tab traverses controls in reverse with wraparound unless explicitly bound.
    BackTab,
}

/// Direction in which a scroll region measures pointer travel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollAxis {
    /// Measure up/down motion. The default for [`Scene::on_scroll`].
    #[default]
    Vertical,
    /// Measure left/right motion and prefer horizontal wheel deltas.
    Horizontal,
}

impl ScrollAxis {
    /// The coordinate along this axis, in the same units as the point.
    pub fn coordinate(self, (x, y): (f32, f32)) -> f32 {
        match self {
            Self::Horizontal => x,
            Self::Vertical => y,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ScrollSource {
    Content,
    Control,
}

pub(super) type ScrollRegion<A> = (crate::clip::Area, Option<(A, ScrollAxis, ScrollSource)>);

/// Positive distances advance towards the end of the document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scroll {
    /// A signed, possibly fractional number of line or row steps.
    Lines(f32),
    /// A signed distance in logical scene pixels.
    Pixels(f32),
    /// A signed, possibly fractional number of viewport lengths along the scroll axis.
    Pages(f32),
    /// Jump to the beginning of the content.
    Home,
    /// Jump to the last position that fills the viewport, or the start for short content.
    End,
}

impl<A: Copy> Scene<A> {
    /// Bind a command to a press for this frame, replacing any earlier binding for lookup.
    /// The binding is independent of the current spatial clip.
    pub fn on_key(&mut self, key: Key, action: A) {
        self.keys.push((key, action));
    }
    /// Return the last explicit binding for `key`, or `None` without considering focus or scrolling.
    pub fn key_target(&self, key: Key) -> Option<A> {
        self.keys.iter().rev().find(|(k, _)| *k == key).map(|p| p.1)
    }
    /// Register the visible part of `area` for scroll and swipe input independently of pointer hits.
    pub fn on_scroll(&mut self, area: Rect, action: A) {
        self.on_scroll_axis(area, action, ScrollAxis::Vertical);
    }
    /// Like [`Self::on_scroll`], choosing the axis of drag and wheel motion.
    pub fn on_scroll_axis(&mut self, area: Rect, action: A, axis: ScrollAxis) {
        if let Some(visible) = self.area(area) {
            self.scrolls
                .push((visible, Some((action, axis, ScrollSource::Content))));
        }
    }
    /// Register a control that takes wheel input and, when focused, scroll
    /// navigation keys on this axis. Like [`Self::control`], it gets an immediate
    /// drag offer. With `touch` false a finger hits the content beneath instead.
    /// This is not a second viewport for panning, inertia or unfocused navigation.
    pub fn scroll_control(&mut self, bounds: Rect, action: A, axis: ScrollAxis, touch: bool) {
        if let Some(area) = self.area(bounds) {
            self.hits.push((
                area,
                crate::Hit::Control(action, crate::DragOffer::Any, touch),
            ));
            self.scrolls
                .push((area, Some((action, axis, ScrollSource::Control))));
        }
    }
    /// Axis for automatic navigation of a focused [`Self::scroll_control`].
    pub fn scroll_control_axis(&self, action: A) -> Option<ScrollAxis>
    where
        A: Eq,
    {
        self.scrolls
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, (_, target))| {
                let (id, axis, ScrollSource::Control) = (*target)? else {
                    return None;
                };
                (action == id && self.scroll_visible(i)).then_some(axis)
            })
    }
    /// Find the last scroll registration covering this logical point. A shield or miss returns `None`.
    pub fn scroll_target(&self, x: f32, y: f32) -> Option<A> {
        self.scroll_target_with_axis(x, y).map(|(id, _)| id)
    }
    /// Topmost scroll registration before travel is known, independent of direction.
    pub fn scroll_target_with_axis(&self, x: f32, y: f32) -> Option<(A, ScrollAxis)> {
        self.scroll_targets_at(x, y).next()
    }
    /// Wheel targets at the point, in reverse paint order up to the first shield.
    pub fn scroll_targets_at(&self, x: f32, y: f32) -> impl Iterator<Item = (A, ScrollAxis)> + '_ {
        self.scroll_regions_at(x, y).map(|(a, axis, _)| (a, axis))
    }
    /// Wheel candidates with their local-to-scene scales, for converting pixel travel.
    pub fn scroll_regions_at(
        &self,
        x: f32,
        y: f32,
    ) -> impl Iterator<Item = (A, ScrollAxis, f32)> + '_ {
        self.scroll_candidates(x, y, true)
    }
    /// Panning candidates at press time, excluding wheel-only controls.
    /// The first registration on each axis is a gesture candidate.
    pub fn scroll_gestures_at(
        &self,
        x: f32,
        y: f32,
    ) -> impl Iterator<Item = (A, ScrollAxis, f32)> + '_ {
        self.scroll_candidates(x, y, false)
    }
    /// What is seen of the panning region of this identity at the point, and its axis. A wheel-only control is none.
    pub fn scroll_region(&self, action: A, x: f32, y: f32) -> Option<(Rect, ScrollAxis)>
    where
        A: Eq,
    {
        self.scrolls_at(x, y).find_map(|(area, id, axis, source)| {
            (id == action && source == ScrollSource::Content).then_some((area.bounds, axis))
        })
    }
    fn scroll_candidates(
        &self,
        x: f32,
        y: f32,
        wheel: bool,
    ) -> impl Iterator<Item = (A, ScrollAxis, f32)> + '_ {
        self.scrolls_at(x, y)
            .filter_map(move |(area, a, axis, source)| {
                (wheel || source == ScrollSource::Content).then_some((a, axis, area.scale))
            })
            .fuse()
    }
    fn scrolls_at(
        &self,
        x: f32,
        y: f32,
    ) -> impl Iterator<Item = (crate::clip::Area, A, ScrollAxis, ScrollSource)> + '_ {
        self.scrolls
            .iter()
            .rev()
            .filter(move |(r, _)| r.contains(&self.rounds, x, y))
            .map_while(|(area, target)| target.map(|(a, axis, source)| (*area, a, axis, source)))
    }
    // Cover one strip at a time with later shields. Each strip ends at the
    // first bottom edge of the shields used to span the region's width.
    fn scroll_visible(&self, index: usize) -> bool {
        let area = self.scrolls[index].0;
        let above = &self.scrolls[index + 1..];
        let shields = above
            .iter()
            .filter_map(|(r, action)| action.is_none().then_some(*r));
        if area.mask != 0 || shields.clone().any(|r| r.mask != 0) {
            return self.curved_scroll_visible(area, shields);
        }
        let area = area.bounds;
        let mut y = area.y;
        while y < area.y + area.h {
            let mut x = area.x;
            let mut bottom = area.y + area.h;
            while x < area.x + area.w {
                let Some((r, _)) = above
                    .iter()
                    .rev()
                    .find(|(r, a)| a.is_none() && r.bounds.contains(x, y))
                else {
                    return true;
                };
                x = r.bounds.x + r.bounds.w;
                bottom = bottom.min(r.bounds.y + r.bounds.h);
            }
            y = bottom;
        }
        false
    }
    /// Whether a visible scroll region still carries this identity.
    pub fn has_scroll_target(&self, action: A) -> bool
    where
        A: Eq,
    {
        self.scrolls
            .iter()
            .enumerate()
            .any(|(i, (_, a))| a.is_some_and(|(id, _, _)| id == action) && self.scroll_visible(i))
    }
    /// Return the identity of the sole content viewport not fully shielded.
    /// Multiple viewports count separately even when their identities match.
    pub fn only_scroll_target(&self) -> Option<A> {
        let mut targets = self
            .scrolls
            .iter()
            .enumerate()
            .filter_map(|(i, (_, a))| match *a {
                Some((id, _, ScrollSource::Content)) if self.scroll_visible(i) => Some(id),
                _ => None,
            });
        let first = targets.next()?;
        targets.next().is_none().then_some(first)
    }
}

/// Model-owned scroll position for measured content or uniform rows. Use f64 until positions become
/// viewport-relative so subpixel input works even near the end of a long list.
#[derive(Debug, Default)]
pub struct ListState {
    offset: f64,
    end: f64,
    step: f64,
    height: f64,
}

impl ListState {
    /// Whether a new frame is needed. Edges consume no animation budget.
    pub fn scroll(&mut self, by: Scroll) -> bool {
        let next = match by {
            Scroll::Home => 0.,
            Scroll::End => self.end,
            Scroll::Lines(rows) => self.offset + f64::from(rows) * self.step,
            Scroll::Pages(pages) => self.offset + f64::from(pages) * self.height,
            Scroll::Pixels(px) => self.offset + f64::from(px),
        };
        self.move_to(next)
    }

    fn move_to(&mut self, next: f64) -> bool {
        if !next.is_finite() {
            return false;
        }
        let next = next.clamp(0., self.end);
        let changed = next != self.offset;
        self.offset = next;
        changed
    }

    /// Current distance from the beginning of the content, in logical units.
    pub fn offset(&self) -> f32 {
        self.offset as f32
    }

    /// Last position that fills the viewport, or zero when everything fits.
    pub fn limit(&self) -> f32 {
        self.end as f32
    }

    /// Move to a measured position, clamped to the fitted range. Returns whether it moved.
    pub fn scroll_to(&mut self, offset: f32) -> bool {
        self.move_to(offset.into())
    }

    /// Jump to the first matching content-local anchor. Missing keys leave the position alone.
    pub fn scroll_to_anchor<K: Eq>(&mut self, anchors: &[(K, f32)], key: &K) -> bool {
        anchors
            .iter()
            .find(|(k, _)| k == key)
            .is_some_and(|(_, y)| self.scroll_to(*y))
    }

    /// Scroll the least distance that contains a measured span. Align an oversized
    /// item to the start; ignore empty, inverted and non-finite spans.
    pub fn reveal(&mut self, span: std::ops::Range<f32>) -> bool {
        let (start, end) = (f64::from(span.start), f64::from(span.end));
        if !start.is_finite() || !end.is_finite() || end <= start {
            return false;
        }
        if start < self.offset || end - start >= self.height {
            self.move_to(start)
        } else if end > self.offset + self.height {
            self.move_to(end - self.height)
        } else {
            false
        }
    }

    /// Set the viewport length, measured extent and wheel line step before an
    /// absolute jump. Returns true for valid geometry, clamping the old position.
    /// A zero viewport during surface recreation preserves the previous range.
    pub fn fit(&mut self, viewport: f32, extent: f32, line: f32) -> bool {
        self.fit_range(viewport, extent.into(), line, false)
    }

    fn fit_range(&mut self, viewport: f32, extent: f64, step: f32, uniform: bool) -> bool {
        if !step.is_finite()
            || step <= 0.
            || !viewport.is_finite()
            || viewport <= 0.
            || !extent.is_finite()
            || extent < 0.
        {
            return false;
        }
        if uniform && self.step > 0. && self.step != f64::from(step) {
            self.offset = self.offset / self.step * f64::from(step);
        }
        self.step = step.into();
        self.height = viewport.into();
        self.end = (extent - self.height).max(0.);
        self.offset = self.offset.min(self.end);
        true
    }

    /// Scroll a small page of heterogeneous sections with an independent wheel
    /// line height. Use paint instead for long, uniform collections.
    pub fn content<A: Copy>(
        &mut self,
        scene: &mut Scene<A>,
        view: Rect,
        height: f32,
        line: f32,
        action: A,
        draw: impl FnOnce(&mut Scene<A>, Rect),
    ) {
        if !self.fit(view.h, height, line) || height <= 0. {
            return;
        }
        let body = Rect::new(view.x, view.y - self.offset as f32, view.w, height);
        scene.clip(view, |s| {
            s.on_scroll(view, action);
            s.clip(body, |s| draw(s, body));
        });
    }

    /// The callback receives the original row rectangle, even for partially
    /// visible rows. Its paint and hit targets are clipped to that row.
    /// Call `row` in ascending index order for visible rows of `step` logical pixels each.
    pub fn paint<A: Copy>(
        &mut self,
        scene: &mut Scene<A>,
        view: Rect,
        count: usize,
        step: f32,
        action: A,
        mut row: impl FnMut(&mut Scene<A>, usize, Rect),
    ) {
        if count == 0 {
            *self = Self::default();
            return;
        }
        if !self.fit_range(view.h, count as f64 * f64::from(step), step, true) {
            return;
        }
        scene.clip(view, |scene| {
            scene.on_scroll(view, action);
            let start = self.offset + f64::from(scene.clip.y - view.y);
            let first = (start / self.step).floor() as usize;
            let last = ((start + f64::from(scene.clip.h)) / self.step).ceil() as usize;
            for i in first..last.min(count) {
                let top = view.y + (i as f64 * self.step - self.offset) as f32;
                let bounds = Rect::new(view.x, top, view.w, step);
                scene.clip(bounds, |s| row(s, i, bounds));
            }
        });
    }
}
