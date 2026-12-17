//! Analytic rectangle paints. One table of 16-byte records, read directly here
//! and with textureLoad in shader.wgsl. All coordinates below are physical.
use super::{Instance, Raster, Rect, blend, edges};
use crate::{Gradient, GradientGeometry, Radii, Shadow};

// The high bits of an instance's stride identify non-atlas operations.
pub(super) const RAMP: u32 = 1 << 28;
pub(super) const SHADOW: u32 = 1 << 27;
const RADIAL: u32 = 1 << 26;
const COUNT: u32 = RADIAL - 1;

type Record = [u32; 4];
type BoxEdges = [f32; 4];

/// Reuse storage between frames; equal records need neither damage nor an upload.
#[derive(Default)]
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
                alpha = (c * shown as f32).round() as u8;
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
        let Some(bounds) = clipped(extent, edges(clip, projection)) else {
            return;
        };
        let corners = scaled_radii(radii, scale, rect);
        let expanded = corners.map(|v| (v + spread).max(0.).min(limit.max(0.)));
        let offset = self.paints.used as u32;
        let mut changed = self.paints.put(corners.map(f32::to_bits));
        changed |= self.paints.put(cast.map(f32::to_bits));
        changed |= self.paints.put(expanded.map(f32::to_bits));
        self.stats.shadows += 1;
        self.emit_paint(
            Instance {
                bounds,
                rect,
                color: (shadow.color & 0xffffff) | ((255 - shown) << 24),
                radius: blur,
                mask: [offset, SHADOW | u32::from(shadow.inset)],
            },
            changed,
        );
    }
}

// Every pixel in this interval is fully inside the original rounded box.
// An outer shadow can skip it entirely, and a fill need not measure its distance.
fn interior([l, t, r, b]: BoxEdges, [tl, tr, br, bl]: [f32; 4], y: f32) -> std::ops::Range<usize> {
    if y < t || y >= b {
        return 0..0;
    }
    let (a, z) = if y - t <= b - y { (tl, tr) } else { (bl, br) };
    let edge = (y - t).min(b - y);
    let start = if edge < a { (l + a).ceil() } else { l } as usize;
    let end = if edge < z { (r - z).floor() } else { r } as usize;
    start..end.max(start)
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

#[inline]
fn sample(stops: &[Record], t: f32, noise: f32) -> (u32, f32) {
    let hi = stops.partition_point(|stop| f32::from_bits(stop[0]) <= t);
    let a = stops[hi.saturating_sub(1)];
    let b = stops[hi.min(stops.len() - 1)];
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
                let skip = if hole {
                    0..0
                } else {
                    interior(item.rect, radii, y)
                };
                let line = &mut pixels[row * width..(row + 1) * width];
                for column in (left..right.min(skip.start)).chain(left.max(skip.end)..right) {
                    let dst = &mut line[column];
                    let x = column as f32 + 0.5;
                    let body = coverage(distance(item.rect, radii, x, y), 0.);
                    if (hole && body == 0.) || (!hole && body == 1.) {
                        continue;
                    }
                    let soft = if empty {
                        0.
                    } else {
                        coverage(distance(cast, expanded, x, y), item.radius)
                    };
                    let alpha = if hole { body - soft } else { soft - body };
                    blend(dst, item.color, (shown * alpha.max(0.)).round() as u8);
                }
            }
        } else {
            let [sx, sy, ux, uy] = data[1].map(f32::from_bits);
            let stops = &data[2..2 + (flags & COUNT) as usize];
            for row in top..bottom {
                let y = row as f32 + 0.5;
                let py = y - item.rect[1];
                let dy = py - sy;
                let inside = interior(item.rect, radii, y);
                for (i, dst) in pixels[row * width + left..row * width + right]
                    .iter_mut()
                    .enumerate()
                {
                    let x = (left + i) as f32 + 0.5;
                    let px = x - item.rect[0];
                    let dx = px - sx;
                    let t = if flags & RADIAL != 0 {
                        (dx * dx + dy * dy).sqrt() * ux
                    } else {
                        dx * ux + dy * uy
                    };
                    let noise = threshold(px as u32, py as u32);
                    let (rgb, alpha) = sample(stops, t, noise);
                    let cover = if inside.contains(&(left + i)) {
                        1.
                    } else {
                        coverage(distance(item.rect, radii, x, y), 0.)
                    };
                    blend(dst, rgb, (shown * alpha * cover + noise) as u8);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GradientStop, Scene, damage::Damage};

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
