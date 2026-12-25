//! Curved spatial regions. The linked clips outlive their painting scope until reset.
use crate::{Primitive, Radii, Rect, Scene};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Area {
    pub bounds: Rect,
    pub mask: usize,
    pub scale: f32,
}
impl Area {
    /// Whether nothing of `other` is outside of this one. One that is cut to rounded corners covers only what is cut to
    /// the same.
    pub fn covers(&self, other: &Self) -> bool {
        let (a, b) = (self.bounds, other.bounds);
        (self.mask == 0 || self.mask == other.mask)
            && a.x <= b.x
            && a.y <= b.y
            && a.x + a.w >= b.x + b.w
            && a.y + a.h >= b.y + b.h
    }
}

#[derive(Clone, Copy)]
pub(super) struct Round {
    rect: Rect,
    radii: Radii,
    parent: usize,
}

impl Rect {
    /// Whether a point is inside the rounded rectangle, using the same corner order as a quad.
    pub fn contains_rounded(self, radii: impl Into<Radii>, x: f32, y: f32) -> bool {
        if !self.contains(x, y) {
            return false;
        }
        let [tl, tr, br, bl] = radii.into().clamped(self).0;
        let (left, top) = (x - self.x, y - self.y);
        let (right, bottom) = (self.w - left, self.h - top);
        let radius = match (left < right, top < bottom) {
            (true, true) => tl,
            (false, true) => tr,
            (false, false) => br,
            (true, false) => bl,
        };
        let dx = (radius - left.min(right)).max(0.);
        let dy = (radius - top.min(bottom)).max(0.);
        dx * dx + dy * dy <= radius * radius
    }
}

fn ancestors(nodes: &[Round], mask: usize) -> impl Iterator<Item = Round> + '_ {
    std::iter::successors(mask.checked_sub(1), |&i| nodes[i].parent.checked_sub(1))
        .map(|i| nodes[i])
}

impl Area {
    pub fn contains(self, nodes: &[Round], x: f32, y: f32) -> bool {
        self.bounds.contains(x, y)
            && ancestors(nodes, self.mask).all(|c| c.rect.contains_rounded(c.radii, x, y))
    }
    fn span(self, nodes: &[Round], y: f64, flip: bool) -> (f64, f64) {
        let [mut left, top, mut right, bottom] = sides(self.bounds, flip);
        if y < top || y > bottom {
            return (0., 0.);
        }
        for c in ancestors(nodes, self.mask) {
            let [l, t, r, b] = sides(c.rect, flip);
            let [tl, tr, br, bl] = c.radii.0.map(f64::from);
            let (tr, bl) = if flip { (bl, tr) } else { (tr, bl) };
            let inset = |radius: f64, dy: f64| {
                if dy >= radius {
                    0.
                } else {
                    radius - (dy * (2. * radius - dy)).max(0.).sqrt()
                }
            };
            left = left.max(l + inset(tl, y - t).max(inset(bl, b - y)));
            right = right.min(r - inset(tr, y - t).max(inset(br, b - y)));
        }
        (left, right)
    }
}
fn sides(rect: Rect, flip: bool) -> [f64; 4] {
    let [l, t, r, b] = [rect.x, rect.y, rect.x + rect.w, rect.y + rect.h].map(f64::from);
    if flip { [t, l, b, r] } else { [l, t, r, b] }
}

// Full circles may split a slab more often than their quarter arcs. That is
// harmless: inside each open slab the horizontal boundaries have fixed order.
#[derive(Clone, Copy)]
struct Circle {
    x: f64,
    y: f64,
    r: f64,
}
fn circles(c: Round, flip: bool) -> [Circle; 4] {
    let [l, t, r, b] = sides(c.rect, flip);
    let [tl, tr, br, bl] = c.radii.0.map(f64::from);
    let (tr, bl) = if flip { (bl, tr) } else { (tr, bl) };
    [
        Circle {
            x: l + tl,
            y: t + tl,
            r: tl,
        },
        Circle {
            x: r - tr,
            y: t + tr,
            r: tr,
        },
        Circle {
            x: r - br,
            y: b - br,
            r: br,
        },
        Circle {
            x: l + bl,
            y: b - bl,
            r: bl,
        },
    ]
}

// Find the next endpoint, extremum or crossing without allocating a list of events.
fn next_cut(
    nodes: &[Round],
    areas: impl Iterator<Item = Area> + Clone,
    flip: bool,
    from: f64,
    to: f64,
) -> f64 {
    let mut next = to;
    let mut visit = |y| {
        if y > from && y < next {
            next = y
        }
    };
    let arcs = || {
        areas
            .clone()
            .flat_map(|a| ancestors(nodes, a.mask))
            .flat_map(|c| circles(c, flip))
            .filter(|c| c.r > 0.)
    };
    for a in areas.clone() {
        let [l, t, r, b] = sides(a.bounds, flip);
        visit(t);
        visit(b);
        for c in arcs() {
            for x in [l, r] {
                let q = c.r * c.r - (x - c.x).powi(2);
                if q >= 0. {
                    let d = q.sqrt();
                    visit(c.y - d);
                    visit(c.y + d);
                }
            }
        }
    }
    for a in arcs() {
        visit(a.y);
        visit(a.y - a.r);
        visit(a.y + a.r);
        for b in arcs() {
            let (x, y) = (b.x - a.x, b.y - a.y);
            let d = x * x + y * y;
            if d == 0. || d > (a.r + b.r).powi(2) || d < (a.r - b.r).powi(2) {
                continue;
            }
            let t = (a.r * a.r - b.r * b.r + d) / (2. * d);
            let middle = a.y + t * y;
            let h = x * (a.r * a.r / d - t * t).max(0.).sqrt();
            visit(middle - h);
            visit(middle + h);
        }
    }
    next
}

impl<A: Copy> Scene<A> {
    /// Clip all paint and spatial registrations to the original rounded box.
    /// Empty intersections skip the closure. Nested clips intersect; a zero
    /// radius uses the rectangular path without a layer.
    pub fn clip_rounded(
        &mut self,
        bounds: Rect,
        radii: impl Into<Radii>,
        paint: impl FnOnce(&mut Self),
    ) {
        let radii = radii.into().clamped(bounds);
        if radii.0 == [0.; 4] {
            return self.clip(bounds, paint);
        }
        let parent = self.mask;
        self.rounds.push(Round {
            rect: self.transform.rect(bounds),
            radii: Radii(radii.0.map(|r| r * self.transform.scale)),
            parent,
        });
        self.mask = self.rounds.len();
        self.clip(bounds, |s| {
            let start = s.primitives.len();
            s.primitives.push(Primitive::RoundedStart {
                rect: bounds,
                radii,
            });
            paint(s);
            if s.primitives.len() == start + 1 {
                s.primitives.pop();
            } else {
                s.primitives.push(Primitive::LayerEnd { opacity: 1. });
            }
        });
        self.mask = parent;
    }
    /// Active rounded ancestors, innermost first, in scene coordinates.
    pub fn rounded_clips(&self) -> impl Iterator<Item = (Rect, Radii)> + '_ {
        ancestors(&self.rounds, self.mask).map(|c| (c.rect, c.radii))
    }
    /// The visible part of a local rectangle in root scene coordinates,
    /// accounting for transforms and cut corners. Empty when entirely outside.
    pub fn visible_bounds(&self, rect: Rect) -> Rect {
        self.area(rect).map_or(Rect::default(), |r| r.bounds)
    }
    pub(super) fn area(&self, rect: Rect) -> Option<Area> {
        let bounds = self.transform.rect(self.clip.intersect(rect));
        if bounds.w <= 0. || bounds.h <= 0. {
            return None;
        }
        let mut a = Area {
            bounds,
            mask: self.mask,
            scale: self.transform.scale,
        };
        if self.mask == 0 {
            return Some(a);
        }
        let c = self.rounds[self.mask - 1];
        // A single convex box has its widest slice nearest its centre.
        let projection = |flip| {
            let [_, t, _, b] = sides(bounds, flip);
            if c.parent == 0 {
                let [_, y, _, end] = sides(c.rect, flip);
                return a.span(&self.rounds, ((y + end) * 0.5).clamp(t, b), flip);
            }
            let [_, t, _, b] = sides(bounds, !flip);
            let (mut low, mut high, mut y) = (b, t, t);
            while y < b {
                let next = next_cut(&self.rounds, std::iter::once(a), !flip, y, b);
                let (l, r) = a.span(&self.rounds, (y + next) * 0.5, !flip);
                if r > l {
                    low = low.min(y);
                    high = high.max(next);
                }
                y = next;
            }
            (low, high)
        };
        let (l, r) = projection(false);
        let (t, b) = projection(true);
        if r <= l || b <= t {
            return None;
        }
        a.bounds = Rect::new(l as f32, t as f32, (r - l) as f32, (b - t) as f32);
        Some(a)
    }
    pub(super) fn curved_scroll_visible(
        &self,
        area: Area,
        shields: impl Iterator<Item = Area> + Clone,
    ) -> bool {
        let all = std::iter::once(area).chain(shields.clone());
        let [_, mut y, _, b] = sides(area.bounds, false);
        while y < b {
            let bottom = next_cut(&self.rounds, all.clone(), false, y, b);
            let mid = (y + bottom) * 0.5;
            let (mut x, right) = area.span(&self.rounds, mid, false);
            while x < right {
                let Some(end) = shields.clone().find_map(|s| {
                    let (l, r) = s.span(&self.rounds, mid, false);
                    (l <= x && r > x).then_some(r)
                }) else {
                    return true;
                };
                x = end;
            }
            y = bottom;
        }
        false
    }
}
