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
    /// Left arrow, with no automatic scroll action.
    Left,
    /// Right arrow, with no automatic scroll action.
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

/// Positive distances advance towards the end of the document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scroll {
    /// A signed, possibly fractional number of line or row heights.
    Lines(f32),
    /// A signed distance in logical scene pixels.
    Pixels(f32),
    /// A signed, possibly fractional number of viewport heights.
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
        let visible = self.clip.intersect(area);
        if visible.w > 0. && visible.h > 0. {
            self.scrolls.push((visible, Some(action)));
        }
    }
    /// Find the last scroll registration covering this logical point. A shield or miss returns `None`.
    pub fn scroll_target(&self, x: f32, y: f32) -> Option<A> {
        self.scrolls
            .iter()
            .rev()
            .find(|(r, _)| r.contains(x, y))
            .and_then(|(_, action)| *action)
    }
    // Cover one strip at a time with later shields. Each strip ends at the
    // first bottom edge of the shields used to span the region's width.
    fn scroll_visible(&self, index: usize) -> bool {
        let area = self.scrolls[index].0;
        let above = &self.scrolls[index + 1..];
        let mut y = area.y;
        while y < area.y + area.h {
            let mut x = area.x;
            let mut bottom = area.y + area.h;
            while x < area.x + area.w {
                let Some((r, _)) = above
                    .iter()
                    .rev()
                    .find(|(r, a)| a.is_none() && r.contains(x, y))
                else {
                    return true;
                };
                x = r.x + r.w;
                bottom = bottom.min(r.y + r.h);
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
            .any(|(i, (_, a))| *a == Some(action) && self.scroll_visible(i))
    }
    /// Return the identity of the sole scroll registration not fully shielded.
    /// Multiple registrations count separately even when their identities match.
    pub fn only_scroll_target(&self) -> Option<A> {
        let mut targets = self
            .scrolls
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(i, (_, a))| a.filter(|_| self.scroll_visible(i)));
        let first = targets.next()?;
        targets.next().is_none().then_some(first)
    }
}

/// Model-owned scroll position for uniform rows. Use f64 until positions become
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
        if !next.is_finite() {
            return false;
        }
        let next = next.clamp(0., self.end);
        let changed = next != self.offset;
        self.offset = next;
        changed
    }

    fn fit(&mut self, view: Rect, extent: f64, step: f32) -> bool {
        if !step.is_finite()
            || step <= 0.
            || !view.h.is_finite()
            || view.h <= 0.
            || !extent.is_finite()
        {
            return false;
        }
        if self.step > 0. && self.step != f64::from(step) {
            self.offset = self.offset / self.step * f64::from(step);
        }
        self.step = step.into();
        self.height = view.h.into();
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
        if !self.fit(view, height.into(), line) || height <= 0. {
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
        if !self.fit(view, count as f64 * f64::from(step), step) {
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
