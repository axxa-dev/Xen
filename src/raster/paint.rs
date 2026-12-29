//! Analytic rectangle paints. One table of 16-byte records, read directly here
//! and with textureLoad in shader.wgsl. All coordinates below are physical.
use super::{Instance, Raster, Rect, blend, edges, mix, rounded};
use crate::{Gradient, GradientGeometry, Radii, Shadow};

// The high bits of an instance's stride identify non-atlas operations.
pub(super) const RAMP: u32 = 1 << 28;
pub(super) const SHADOW: u32 = 1 << 27;
const RADIAL: u32 = 1 << 26;
const COUNT: u32 = RADIAL - 1;

type Record = [u32; 4];
type BoxEdges = [f32; 4];

/// Reuse storage between frames; equal records need neither damage nor an upload.
#[derive(Clone, Default)]
pub(crate) struct PaintTable {
    pub(crate) data: Vec<Record>,
    pub(crate) version: usize,
    pub(super) used: usize,
}

impl PaintTable {
    pub(super) fn put(&mut self, value: Record) -> bool {
        let at = self.used;
        self.used += 1;
        if let Some(old) = self.data.get_mut(at) {
            if *old == value {
                return false;
            }
            *old = value;
        } else {
            self.data.push(value);
        }
        true
    }
    // Offsets: 0 opens, 1 closes without a mask, 2+n closes with record n.
    pub(super) fn round_clip(
        &mut self,
        rect: Rect,
        radii: Radii,
        projection: super::Projection,
        parent: u32,
    ) -> (u32, bool) {
        let id = self.used as u32 + 2;
        let rect = edges(rect, projection);
        let scale = projection.density();
        let changed = self.put(rect.map(f32::to_bits))
            | self.put(scaled_radii(radii, scale, rect).map(f32::to_bits))
            | self.put([parent, 0, 0, 0]);
        (id, changed)
    }
    fn clip_coverage(&self, id: usize, x: f32, y: f32) -> f32 {
        let d = &self.data[id - 2..];
        coverage(
            distance(d[0].map(f32::from_bits), d[1].map(f32::from_bits), x, y),
            0.,
        )
    }
    pub(super) fn close_row(
        &self,
        id: usize,
        origin: (usize, usize),
        shown: u8,
        row: &mut [u32],
        under: &[u32],
    ) {
        let (left, y) = origin;
        let y = y as f32 + 0.5;
        let inside = if id > 1 && shown == 255 {
            let d = &self.data[id - 2..];
            interior(d[0].map(f32::from_bits), d[1].map(f32::from_bits), y)
        } else {
            0..0
        };
        let end = left + row.len();
        for column in (left..end.min(inside.start)).chain(left.max(inside.end)..end) {
            let i = column - left;
            let mut alpha = shown;
            if id > 1 {
                let x = column as f32 + 0.5;
                let mut c = self.clip_coverage(id, x, y);
                if c > 0. && c < 1. {
                    let mut parent = self.data[id][0] as usize;
                    let mut due = 1f32;
                    while parent > 1 {
                        due = due.min(self.clip_coverage(parent, x, y));
                        parent = self.data[parent][0] as usize;
                    }
                    c = if due > 0. { c.min(due) / due } else { 0. };
                }
                alpha = rounded(c * shown as f32) as u8;
            }
            let painted = std::mem::replace(&mut row[i], under[i]);
            blend(&mut row[i], painted, alpha);
        }
    }
}

pub(super) fn scaled_radii(radii: Radii, scale: f32, rect: BoxEdges) -> [f32; 4] {
    let [l, t, r, b] = rect;
    let max = (r - l).min(b - t) * 0.5;
    radii.0.map(|radius| {
        let physical = (radius * scale).min(max);
        if physical > 0.5 { physical } else { 0. }
    })
}
pub(super) fn clipped([l, t, r, b]: BoxEdges, [x0, y0, x1, y1]: BoxEdges) -> Option<BoxEdges> {
    let bounds = [l.max(x0).max(0.), t.max(y0).max(0.), r.min(x1), b.min(y1)];
    (bounds[0] < bounds[2] && bounds[1] < bounds[3]).then_some(bounds)
}

impl Raster {
    // The effect can change without changing any vertex bytes, for instance
    // when an application edits a stop in the middle of a stationary ramp.
    fn emit_paint(&mut self, instance: Instance, changed: bool) {
        if changed {
            self.paints.version = self.frame;
            self.damage.include(instance.bounds);
        }
        self.emit(instance);
    }

    pub(super) fn prepare_gradient(
        &mut self,
        rect: Rect,
        clip: Rect,
        radii: Radii,
        gradient: Gradient<'_>,
        opacity: f32,
        projection: super::Projection,
    ) {
        let Gradient { geometry, stops } = gradient;
        let scale = projection.density();
        let rect = edges(rect, projection);
        let Some(bounds) = clipped(rect, edges(clip, projection)) else {
            return;
        };
        let shown = (opacity.clamp(0., 1.) * 255.).round() as u32;
        if shown == 0 || stops.is_empty() || stops.len() > COUNT as usize {
            return;
        }
        let (kind, projection) = match geometry {
            GradientGeometry::Linear {
                start: (x, y),
                end: (u, v),
            } => {
                let (dx, dy) = ((u - x) * scale, (v - y) * scale);
                let squared = dx * dx + dy * dy;
                (0, [x * scale, y * scale, dx / squared, dy / squared])
            }
            GradientGeometry::Radial {
                center: (x, y),
                radius,
            } => (RADIAL, [x * scale, y * scale, 1. / (radius * scale), 0.]),
        };
        if !projection.into_iter().all(f32::is_finite) {
            return;
        }
        let offset = self.paints.used as u32;
        let mut changed = self
            .paints
            .put(scaled_radii(radii, scale, rect).map(f32::to_bits));
        changed |= self.paints.put(projection.map(f32::to_bits));
        for stop in stops {
            changed |= self.paints.put([
                stop.position.to_bits(),
                stop.color,
                stop.opacity.to_bits(),
                0,
            ]);
        }
        self.stats.gradients += 1;
        self.emit_paint(
            Instance {
                bounds,
                rect,
                color: (255 - shown) << 24,
                radius: 0.,
                mask: [offset, RAMP | kind | stops.len() as u32],
            },
            changed,
        );
    }

    pub(super) fn prepare_shadow(
        &mut self,
        rect: Rect,
        clip: Rect,
        radii: Radii,
        shadow: Shadow,
        projection: super::Projection,
    ) {
        let scale = projection.density();
        let rect = edges(rect, projection);
        let [l, t, r, b] = rect;
        let shown = (shadow.opacity.clamp(0., 1.) * 255.).round() as u32;
        if shown == 0 || l >= r || t >= b {
            return;
        }
        let blur = (shadow.blur * scale).max(0.);
        let spread = if shadow.inset {
            -shadow.spread
        } else {
            shadow.spread
        } * scale;
        let (dx, dy) = (shadow.offset.0 * scale, shadow.offset.1 * scale);
        let cast = [
            l + dx - spread,
            t + dy - spread,
            r + dx + spread,
            b + dy + spread,
        ];
        if !cast.into_iter().all(f32::is_finite) || !blur.is_finite() {
            return;
        }
        let limit = (cast[2] - cast[0]).min(cast[3] - cast[1]) * 0.5;
        if limit <= 0. && !shadow.inset {
            return;
        }
        let extent = if shadow.inset {
            rect
        } else {
            [
                (cast[0] - blur).floor(),
                (cast[1] - blur).floor(),
                (cast[2] + blur).ceil(),
                (cast[3] + blur).ceil(),
            ]
        };
        let clip = edges(clip, projection);
        if clipped(extent, clip).is_none() {
            return;
        }
        let corners = scaled_radii(radii, scale, rect);
        let expanded = corners.map(|v| (v + spread).max(0.).min(limit.max(0.)));
        let offset = self.paints.used as u32;
        let mut changed = self.paints.put(corners.map(f32::to_bits));
        changed |= self.paints.put(cast.map(f32::to_bits));
        changed |= self.paints.put(expanded.map(f32::to_bits));
        self.stats.shadows += 1;
        let item = Instance {
            bounds: extent,
            rect,
            color: (shadow.color & 0xffffff) | ((255 - shown) << 24),
            radius: blur,
            mask: [offset, SHADOW | u32::from(shadow.inset)],
        };
        // The hole of an inset one can be a whole window, and there is nothing to paint in it: what is around it goes in
        // parts, from the top down.
        let hole = Some(middle(cast, expanded, blur)).filter(|_| shadow.inset);
        let hole = hole.and_then(|hole| clipped(hole, extent));
        let hole = hole.filter(|[l, t, r, b]| (r - l) * (b - t) >= WORTH);
        let [l, t, r, b] = extent;
        let [left, top, right, bottom] = hole.unwrap_or([r, b, r, b]);
        for part in [
            [l, t, r, top],
            [l, top, left, bottom],
            [right, top, r, bottom],
            [l, bottom, r, b],
        ] {
            if let Some(bounds) = clipped(part, clip) {
                self.emit_paint(Instance { bounds, ..item }, changed);
            }
        }
    }
}

/// How many pixels there have to be in a hole for what is around it to go in parts. One part more costs as much as some
/// hundred of them.
const WORTH: f32 = 4096.;

/// How deep in a hole there is nothing of its edge any more.
fn depth(blur: f32) -> f32 {
    blur.max(0.5)
}

/// The middle of the hole of an inset shadow, where nothing of the shadow is: the box between its corners, or if that is
/// larger, the one that reaches into each of them as far as the middle of its arc.
fn middle([l, t, r, b]: BoxEdges, [tl, tr, br, bl]: [f32; 4], blur: f32) -> BoxEdges {
    let deep = depth(blur);
    let arc = |one: f32, other: f32| {
        deep + (one.max(other) - deep).max(0.) * (1. - std::f32::consts::FRAC_1_SQRT_2)
    };
    let between = [
        (l + deep).ceil(),
        (t + deep.max(tl).max(tr)).ceil(),
        (r - deep).floor(),
        (b - deep.max(bl).max(br)).floor(),
    ];
    let within = [
        (l + arc(tl, bl)).ceil(),
        (t + arc(tl, tr)).ceil(),
        (r - arc(tr, br)).floor(),
        (b - arc(bl, br)).floor(),
    ];
    let area = |[l, t, r, b]: BoxEdges| (r - l).max(0.) * (b - t).max(0.);
    if area(within) > area(between) {
        within
    } else {
        between
    }
}

/// Where in a row an inset shadow has nothing: as deep in its hole there is a rounded box again.
fn hollow([l, t, r, b]: BoxEdges, radii: [f32; 4], blur: f32, y: f32) -> std::ops::Range<usize> {
    let deep = depth(blur);
    let inner = [(l + deep).ceil(), t + deep, (r - deep).floor(), b - deep];
    interior(inner, radii.map(|radius| (radius - deep).max(0.)), y)
}

// Every pixel in this interval is fully inside the original rounded box.
// An outer shadow can skip it entirely, and a fill need not measure its distance.
fn interior(rect: BoxEdges, radii: [f32; 4], y: f32) -> std::ops::Range<usize> {
    let (start, end) = across(rect, radii, y, -0.5);
    let start = start.ceil() as usize;
    start..(end.floor() as usize).max(start)
}

/// Every pixel outside of this interval is wholly outside the rounded box.
fn exterior(rect: BoxEdges, radii: [f32; 4], y: f32) -> std::ops::Range<usize> {
    let (start, end) = across(rect, radii, y, 0.5);
    start.floor() as usize..end.ceil() as usize
}

/// From where to where a row is in a rounded box whose arcs, and nothing else of it, are `more` further out. Rows above
/// and below the box have nothing.
#[inline]
fn across([l, t, r, b]: BoxEdges, [tl, tr, br, bl]: [f32; 4], y: f32, more: f32) -> (f32, f32) {
    if y < t || y >= b {
        return (0., 0.);
    }
    let (a, z) = if y - t <= b - y { (tl, tr) } else { (bl, br) };
    let edge = (y - t).min(b - y);
    let arc = |radius: f32| {
        let (up, long) = (radius - edge, radius + more);
        if up <= 0. {
            0.
        } else {
            radius - (long * long - up * up).max(0.).sqrt()
        }
    };
    (l + arc(a), r - arc(z))
}

// Signed distance to a rounded box. Each radius fits its own quadrant.
#[inline]
fn distance([l, t, r, b]: BoxEdges, radii: [f32; 4], x: f32, y: f32) -> f32 {
    let right = x - l > r - x;
    let bottom = y - t > b - y;
    let radius = radii[if bottom {
        3 - usize::from(right)
    } else {
        usize::from(right)
    }];
    let dx = (l - x).max(x - r) + radius;
    let dy = (t - y).max(y - b) + radius;
    if dx <= 0. || dy <= 0. {
        dx.max(dy) - radius
    } else {
        (dx * dx + dy * dy).sqrt() - radius
    }
}

#[inline]
fn coverage(d: f32, blur: f32) -> f32 {
    if blur <= 0.5 {
        return (0.5 - d).clamp(0., 1.);
    }
    let t = (0.5 - d / (2. * blur)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// The same 8x8 Bayer threshold as in shader.wgsl, anchored to the uncut fill.
#[inline]
fn threshold(x: u32, y: u32) -> f32 {
    let bits = |v: u32| ((v & 1) << 4) | ((v & 2) << 1) | ((v & 4) >> 2);
    ((2 * bits(x ^ y) + bits(y)) as f32 + 0.5) / 64.
}

/// The first stop that stands after `t`.
#[inline]
fn after(stops: &[Record], t: f32) -> usize {
    stops.partition_point(|stop| f32::from_bits(stop[0]) <= t)
}

/// The two stops around a place before stop `hi`; at the ends, the one stop twice.
#[inline]
fn around(stops: &[Record], hi: usize) -> (Record, Record) {
    (stops[hi.saturating_sub(1)], stops[hi.min(stops.len() - 1)])
}

#[inline]
fn sample(stops: &[Record], t: f32, noise: f32) -> (u32, f32) {
    let (a, b) = around(stops, after(stops, t));
    let start = f32::from_bits(a[0]);
    let end = f32::from_bits(b[0]);
    if start == end {
        return (a[1], f32::from_bits(a[2]));
    }
    let f = (t - start) / (end - start);
    let (alpha, weight) = if a[2] == b[2] {
        (f32::from_bits(a[2]), f)
    } else {
        let left = (1. - f) * f32::from_bits(a[2]);
        let right = f * f32::from_bits(b[2]);
        let alpha = left + right;
        if alpha <= 0. {
            return (0, 0.);
        }
        (alpha, right / alpha)
    };
    let channel = |shift: u32| {
        let x = ((a[1] >> shift) & 255) as f32;
        let y = ((b[1] >> shift) & 255) as f32;
        ((x + (y - x) * weight + noise) as u32) << shift
    };
    (channel(16) | channel(8) | channel(0), alpha)
}

impl PaintTable {
    pub(super) fn software(
        &self,
        item: &Instance,
        pixels: &mut [u32],
        width: usize,
        area: [usize; 4],
    ) {
        let [left, top, right, bottom] = area;
        let data = &self.data[item.mask[0] as usize..];
        let radii = data[0].map(f32::from_bits);
        let shown = (255 - (item.color >> 24)) as f32;
        let flags = item.mask[1];
        if flags & SHADOW != 0 {
            let cast = data[1].map(f32::from_bits);
            let expanded = data[2].map(f32::from_bits);
            let hole = flags & 1 != 0;
            let empty = cast[2] <= cast[0] || cast[3] <= cast[1];
            for row in top..bottom {
                let y = row as f32 + 0.5;
                let (skip, seen) = if hole {
                    let seen = exterior(item.rect, radii, y);
                    (hollow(cast, expanded, item.radius, y), seen)
                } else {
                    (interior(item.rect, radii, y), left..right)
                };
                let (left, right) = (left.max(seen.start), right.min(seen.end));
                let line = &mut pixels[row * width..(row + 1) * width];
                let body = Across::new(item.rect, radii, y);
                let soft = Across::new(cast, expanded, y);
                for part in [left..right.min(skip.start), left.max(skip.end)..right] {
                    if part.is_empty() {
                        continue;
                    }
                    let mut column = part.start;
                    for dst in line[part].chunks_mut(LANE) {
                        let n = dst.len();
                        let (mut inner, mut outer) = ([0.; LANE], [0.; LANE]);
                        body.coverage(column, 0., &mut inner[..n]);
                        if !empty {
                            soft.coverage(column, item.radius, &mut outer[..n]);
                        }
                        let (more, less) = if hole {
                            (&inner, &outer)
                        } else {
                            (&outer, &inner)
                        };
                        for ((dst, more), less) in dst.iter_mut().zip(more).zip(less) {
                            let alpha = rounded(shown * high(more - less, 0.));
                            *dst = mix(*dst, item.color & 0x00ff_ffff, alpha);
                        }
                        column += LANE;
                    }
                }
            }
        } else {
            let ramp = Ramp {
                rect: item.rect,
                projection: data[1].map(f32::from_bits),
                radial: flags & RADIAL != 0,
                stops: &data[2..2 + (flags & COUNT) as usize],
                shown,
            };
            for row in top..bottom {
                let line = &mut pixels[row * width..(row + 1) * width];
                let inside = interior(item.rect, radii, row as f32 + 0.5);
                let seen = exterior(item.rect, radii, row as f32 + 0.5);
                let left = seen.start.clamp(left, right);
                let right = seen.end.clamp(left, right);
                let begin = inside.start.clamp(left, right);
                let end = inside.end.clamp(begin, right);
                for column in (left..begin).chain(end..right) {
                    let (x, y) = (column as f32 + 0.5, row as f32 + 0.5);
                    let cover = coverage(distance(item.rect, radii, x, y), 0.);
                    ramp.pixel(&mut line[column], column, row, cover);
                }
                ramp.row(line, begin..end, row);
            }
        }
    }
}

/// Pixels worked out together, one step for all of them after another: the compiler lays such loops side by side.
/// A multiple of the eight columns after which `threshold` repeats.
const LANE: usize = 64;
const STEPS: [f32; LANE] = {
    let mut steps = [0.5; LANE];
    let mut i = 1;
    while i < LANE {
        steps[i] = steps[i - 1] + 1.;
        i += 1;
    }
    steps
};

/// The centres of the pixels from `column` on. Whole numbers and halves this small are exact.
#[inline]
fn centres(column: usize) -> impl Iterator<Item = f32> {
    let from = column as f32;
    STEPS.iter().map(move |step| from + step)
}

// `f32::min` and `f32::max` also choose between a number and a NaN, which costs a step each; there is none here.
#[inline]
fn low(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}
#[inline]
fn high(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// `distance` along one row, with what the row decides taken out of the pixels.
struct Across {
    left: f32,
    right: f32,
    /// How far the row is outside the nearer edge.
    down: f32,
    /// The radii of the two corners the row is nearer to.
    radii: [f32; 2],
}
impl Across {
    fn new([l, t, r, b]: BoxEdges, [tl, tr, br, bl]: [f32; 4], y: f32) -> Self {
        Self {
            left: l,
            right: r,
            down: (t - y).max(y - b),
            radii: if y - t > b - y { [bl, br] } else { [tl, tr] },
        }
    }
    /// The coverage of the pixels from `column` on.
    fn coverage(&self, column: usize, blur: f32, out: &mut [f32]) {
        for (out, x) in out.iter_mut().zip(centres(column)) {
            let (from, to) = (x - self.left, self.right - x);
            let radius = if from > to {
                self.radii[1]
            } else {
                self.radii[0]
            };
            let dx = high(-from, -to) + radius;
            let dy = self.down + radius;
            let corner = (dx * dx + dy * dy).sqrt();
            let side = high(dx, dy);
            *out = if (dx <= 0.) | (dy <= 0.) {
                side
            } else {
                corner
            } - radius;
        }
        if blur <= 0.5 {
            for d in out {
                *d = low(high(0.5 - *d, 0.), 1.);
            }
        } else {
            for d in out {
                let t = low(high(0.5 - *d / (2. * blur), 0.), 1.);
                *d = t * t * (3. - 2. * t);
            }
        }
    }
}

/// A gradient at its physical size.
struct Ramp<'a> {
    rect: BoxEdges,
    projection: [f32; 4],
    radial: bool,
    stops: &'a [Record],
    /// Its opacity, of 255.
    shown: f32,
}
impl Ramp<'_> {
    /// Where the pixel whose centre is at `x` stands between the ends of the gradient.
    #[inline]
    fn at(&self, x: f32, dy: f32) -> f32 {
        let [sx, _, ux, uy] = self.projection;
        let dx = x - self.rect[0] - sx;
        if self.radial {
            (dx * dx + dy * dy).sqrt() * ux
        } else {
            dx * ux + dy * uy
        }
    }
    /// One pixel, `cover` of which is inside.
    fn pixel(&self, dst: &mut u32, column: usize, row: usize, cover: f32) {
        let (x, py) = (column as f32 + 0.5, row as f32 + 0.5 - self.rect[1]);
        let t = self.at(x, py - self.projection[1]);
        let noise = threshold((x - self.rect[0]) as u32, py as u32);
        let (rgb, alpha) = sample(self.stops, t, noise);
        blend(dst, rgb, (self.shown * alpha * cover + noise) as u8);
    }

    /// The pixels of `columns`, all of them inside. Along a row the position only grows or only falls, on each
    /// side of the centre if it has one, so the stops are looked up once for a run of pixels between the same two.
    fn row(&self, line: &mut [u32], columns: std::ops::Range<usize>, row: usize) {
        let dy = row as f32 + 0.5 - self.rect[1] - self.projection[1];
        let turn = if self.radial {
            first(columns.clone(), |c| {
                c as f32 + 0.5 - self.rect[0] >= self.projection[0]
            })
        } else {
            columns.end
        };
        for side in [columns.start..turn, turn..columns.end] {
            let mut from = side.start;
            while from < side.end {
                let next = |c| after(self.stops, self.at(c as f32 + 0.5, dy));
                let hi = next(from);
                let to = if next(side.end - 1) == hi {
                    side.end
                } else {
                    first(from..side.end, |c| next(c) != hi)
                };
                self.run(line, from..to, row, hi);
                from = to;
            }
        }
    }

    /// Pixels between the stop before `hi` and `hi`.
    fn run(&self, line: &mut [u32], columns: std::ops::Range<usize>, row: usize, hi: usize) {
        let (a, b) = around(self.stops, hi);
        let (start, end) = (f32::from_bits(a[0]), f32::from_bits(b[0]));
        let strength = self.shown * f32::from_bits(a[2]);
        // Between stops of different strength the colours are weighted by it.
        if start != end && a[2] != b[2] {
            for column in columns {
                self.pixel(&mut line[column], column, row, 1.);
            }
            return;
        }
        let py = row as f32 + 0.5 - self.rect[1];
        let dy = py - self.projection[1];
        let part = |color: u32, shift: u32| ((color >> shift) & 255) as f32;
        let [red, green, blue] = [16, 8, 0].map(|shift| {
            let from = part(a[1], shift);
            (from, part(b[1], shift) - from)
        });
        let first = (columns.start as f32 + 0.5 - self.rect[0]) as u32;
        let noise: [f32; LANE] =
            std::array::from_fn(|i| threshold(first.wrapping_add(i as u32), py as u32));
        let alphas: [u32; LANE] = std::array::from_fn(|i| ((strength + noise[i]) as u32).min(255));
        let mut column = columns.start;
        let mut colors = [a[1]; LANE];
        for dst in line[columns].chunks_mut(LANE) {
            if start != end {
                let mut far = [0.; LANE];
                for (far, x) in far[..dst.len()].iter_mut().zip(centres(column)) {
                    *far = (self.at(x, dy) - start) / (end - start);
                }
                for ((color, far), noise) in colors[..dst.len()].iter_mut().zip(far).zip(noise) {
                    let channel = |(from, by): (f32, f32)| (from + by * far + noise) as i32 as u32;
                    *color = channel(red) << 16 | channel(green) << 8 | channel(blue);
                }
            }
            if strength >= 255. {
                dst.copy_from_slice(&colors[..dst.len()]);
            } else {
                for ((dst, color), alpha) in dst.iter_mut().zip(colors).zip(alphas) {
                    *dst = mix(*dst, color, alpha);
                }
            }
            column += LANE;
        }
    }
}

/// The first of `columns` for which `is` holds, or their end. Once it holds it goes on holding.
fn first(columns: std::ops::Range<usize>, is: impl Fn(usize) -> bool) -> usize {
    let (mut low, mut high) = (columns.start, columns.end);
    while low < high {
        let middle = low.midpoint(high);
        if is(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GradientStop, Scene, damage::Damage};

    /// A row of a gradient or of a shadow, worked out many pixels at a time, is what each pixel is on its own.
    #[test]
    fn a_row_is_the_same_as_its_pixels_one_by_one() {
        const W: usize = 200;
        let mut state = 0x9e37_79b9u32;
        let mut roll = |below: u32| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 7) % below
        };
        for _ in 0..3000 {
            let rect = [roll(60) as f32 - 20., 0., 120. + roll(90) as f32, 90.];
            let radii = [0; 4].map(|_: i32| roll(45) as f32);
            let mut at = 0.;
            let stops: Vec<Record> = (0..1 + roll(5))
                .map(|_| {
                    at = f32::min(at + roll(50) as f32 / 100., 1.);
                    let opacity = [1., 1., 0.4, 0.][roll(4) as usize];
                    [f32::to_bits(at), roll(1 << 24), f32::to_bits(opacity), 0]
                })
                .collect();
            let radial = roll(2) == 0;
            let place = [roll(200) as f32 - 40., roll(120) as f32 - 20.];
            let along = [
                (1 + roll(90)) as f32 / 9000.,
                roll(90) as f32 / 9000. - 0.005,
            ];
            let ramp = Ramp {
                rect,
                projection: [place[0], place[1], along[0], along[1]],
                radial,
                stops: &stops,
                shown: [255., 255., 90.][roll(3) as usize],
            };
            let row = roll(90) as usize;
            let begin = rect[0].max(0.) as usize + roll(20) as usize;
            let end = (rect[2] as usize).min(W) - roll(20) as usize;
            let mut together = [0x0012_3456; W];
            let mut apart = together;
            ramp.row(&mut together, begin..end, row);
            for (column, dst) in apart.iter_mut().enumerate().take(end).skip(begin) {
                ramp.pixel(dst, column, row, 1.);
            }
            assert!(together == apart, "{stops:?} radial={radial} row {row}");

            let y = row as f32 + 0.5;
            let blur = [0., 0.5, 6., 31.][roll(4) as usize];
            let mut out = [0.; LANE];
            Across::new(rect, radii, y).coverage(begin, blur, &mut out);
            for (i, out) in out.into_iter().enumerate() {
                let x = (begin + i) as f32 + 0.5;
                assert_eq!(out, coverage(distance(rect, radii, x, y), blur));
            }
        }
    }

    /// Only what a curve crosses is measured: deep in a round corner a row is as whole as between two of them, and in
    /// front of it there is nothing.
    #[test]
    fn only_what_the_edge_of_a_round_box_crosses_is_measured() {
        for side in [16., 57., 400.] {
            let half = side / 2.;
            for radii in [[half; 4], [half, 3., side / 4., 0.], [12., half, 1., half]] {
                let [l, r] = [10., 10. + side];
                for row in 10..r as usize {
                    let y = row as f32 + 0.5;
                    let whole = interior([l, l, r, r], radii, y);
                    let some = exterior([l, l, r, r], radii, y);
                    let is = |column: usize| {
                        let d = distance([l, l, r, r], radii, column as f32 + 0.5, y);
                        coverage(d, 0.)
                    };
                    let mut needless = 0;
                    for column in 0..r as usize + 10 {
                        let (in_whole, in_some) = (whole.contains(&column), some.contains(&column));
                        assert!(
                            !in_whole || is(column) == 1.,
                            "{side} {radii:?} {column},{row}"
                        );
                        assert!(
                            in_some || is(column) == 0.,
                            "{side} {radii:?} {column},{row}"
                        );
                        let measured = in_some && !in_whole;
                        needless += usize::from(measured && [0., 1.].contains(&is(column)));
                    }
                    assert!(needless <= 4, "{side} {radii:?}: {needless} in row {row}");
                }
            }
        }
    }

    /// What is left out of an inset shadow, by its parts and in each row, had nothing of it.
    #[test]
    fn an_inset_shadow_is_what_each_of_its_pixels_is_on_its_own() {
        const SIDE: usize = 160;
        let mut state = 0x9e37_79b9u32;
        let mut roll = |below: u32| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            ((state >> 7) % below) as f32
        };
        let (mut parts, mut raster) = ([0; 5], Raster::new());
        for _ in 0..1500 {
            let scale = [1., 1.25, 2.][roll(3) as usize];
            let view = Rect::new(0., 0., SIDE as f32 / scale, SIDE as f32 / scale);
            let mut rect = Rect::new(
                roll(40) - 20.,
                roll(40) - 20.,
                30. + roll(130),
                20. + roll(130),
            );
            if roll(3) == 0. {
                rect = view;
            }
            let mut radii = Radii([0; 4].map(|_| roll(40)));
            if roll(4) == 0. {
                radii = Radii([rect.w.min(rect.h) / 2.; 4]);
            }
            let shadow = Shadow {
                offset: [(0., 0.), (roll(30) - 15., roll(30) - 15.)][roll(2) as usize],
                blur: [0., 0.4, 3., 14.][roll(4) as usize],
                spread: [0., 1., 2.5, 9., -3.][roll(5) as usize],
                color: 0xf0_80_20,
                opacity: [1., 0.4][roll(2) as usize],
                inset: true,
            };
            let clip = [view, Rect::new(roll(60), roll(60), roll(90), roll(90))][roll(2) as usize];
            let mut scene = Scene::<()>::default();
            scene.reset(view);
            scene.quad(view, 0., 0x203040);
            scene.clip(clip, |scene| scene.shadow(rect, radii, shadow));
            raster.prepare(&scene, scale);
            let count = raster.instance_count();
            parts[count - 1] += 1;
            let mut pixels = vec![0; SIDE * SIDE];
            raster.software(&mut pixels, SIDE as u32, SIDE as u32);
            let mut whole = vec![0x20_30_40; SIDE * SIDE];
            if count > 1 {
                let data = &raster.paints.data[..3];
                let [corners, cast, expanded] = [0, 1, 2].map(|at| data[at].map(f32::from_bits));
                let edge = |v: f32| (v * scale).round();
                let bounds = |r: Rect| [edge(r.x), edge(r.y), edge(r.x + r.w), edge(r.y + r.h)];
                let (body, clip, blur) = (bounds(rect), bounds(clip), shadow.blur * scale);
                let shown = (shadow.opacity * 255.).round();
                for (at, dst) in whole.iter_mut().enumerate() {
                    let (x, y) = ((at % SIDE) as f32 + 0.5, (at / SIDE) as f32 + 0.5);
                    let inside = |[l, t, r, b]: BoxEdges| x > l && x < r && y > t && y < b;
                    if inside(clip) && inside(body) {
                        let around = coverage(distance(body, corners, x, y), 0.);
                        let there = cast[0] < cast[2] && cast[1] < cast[3];
                        let hole = coverage(distance(cast, expanded, x, y), blur);
                        let alpha = shown * (around - if there { hole } else { 0. }).max(0.);
                        *dst = mix(*dst, shadow.color, rounded(alpha));
                    }
                }
            }
            assert!(
                pixels == whole,
                "{rect:?} {radii:?} {shadow:?} {clip:?} x{scale}"
            );
        }
        assert!(parts.iter().all(|count| *count > 20), "{parts:?}");
    }

    #[test]
    fn changed_records_repaint_even_when_the_instance_does_not_change() {
        let mut raster = Raster::new();
        let mut scene = Scene::<()>::default();
        let mut pixels = [0; 64 * 64];
        let mut frame = |raster: &mut Raster, color, radius, dx| {
            let view = Rect::new(0., 0., 64., 64.);
            let rect = Rect::new(20., 20., 20., 20.);
            scene.reset(view);
            scene.quad(view, 0., 0x010203);
            let shadow = Shadow {
                offset: (dx, 0.),
                blur: 4.,
                spread: 2.,
                color: 0xff0000,
                opacity: 1.,
                inset: false,
            };
            scene.shadow(rect, radius, shadow);
            let stops = [
                GradientStop::new(0., 0, 1.),
                GradientStop::new(0.5, color, 1.),
                GradientStop::new(1., 0xffffff, 1.),
            ];
            scene.quad(rect, 0., Gradient::linear((0., 0.), (20., 0.), &stops));
            raster.prepare(&scene, 1.);
            raster.damage.bounds()
        };
        frame(&mut raster, 0xff0000, 0., 3.);
        raster.software(&mut pixels, 64, 64);
        assert_eq!(frame(&mut raster, 0xff0000, 0., 3.), Damage::default());
        assert_eq!(raster.stats().paint_bytes, 0);
        assert_eq!(
            frame(&mut raster, 0x00ff00, 0., 3.),
            Damage([20, 20, 40, 40])
        );
        assert_eq!(raster.stats().instance_bytes, 0);
        assert!(raster.stats().paint_bytes > 0);
        raster.software_regions(&mut pixels, 64, 64, raster.damage);
        assert_eq!(
            frame(&mut raster, 0x00ff00, 7., 3.),
            Damage([17, 14, 49, 46])
        );
        raster.software_regions(&mut pixels, 64, 64, raster.damage);
        assert_eq!(
            frame(&mut raster, 0x00ff00, 7., -4.),
            Damage([10, 14, 49, 46])
        );
        raster.software_regions(&mut pixels, 64, 64, raster.damage);
        let mut full = [0; 64 * 64];
        raster.software(&mut full, 64, 64);
        assert!(
            pixels == full,
            "moving the shadow left stale pixels beyond the body"
        );
        assert_eq!(pixels[30 * 64 + 45], 0x010203);
        assert_eq!(raster.stats().gradients, 1);
        assert_eq!(raster.stats().shadows, 1);
    }
}
