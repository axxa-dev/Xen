//! Ordered backdrop reads. The same half-kernel records drive the CPU and blur.wgsl.
use super::{Boundary, Instance, Raster, blend, edges, paint};
use crate::{Blur, Rect, damage::Regions};

// A real ramp and shadow cannot share a stride.
pub(super) const BLUR: u32 = paint::RAMP | paint::SHADOW;
// Even the white endpoint plus half a rounding unit fits a u32.
const ONE: u32 = 1 << 24;

pub(super) fn gaussian(kernel: &mut Vec<f32>, sigma: f32) {
    kernel.clear();
    if sigma == 0. {
        kernel.push(1.);
        return;
    }
    let r = (5. * sigma).ceil() as usize;
    kernel.extend((0..=2 * r).map(|i| (-0.5 * (i.abs_diff(r) as f32 / sigma).powi(2)).exp()));
    let sum = kernel.iter().sum::<f32>();
    for value in kernel {
        *value /= sum;
    }
}

/// The grid starts on a multiple of the requested step, even for a cropped draw.
pub(crate) struct Patch {
    pub src: [u32; 4],
    pub dst: [u32; 4],
    pub grid: [u32; 2],
}
impl Raster {
    pub(crate) fn patch(&self, slot: usize, w: u32, h: u32) -> Option<Patch> {
        let item = self.instances[slot];
        let clip = |b: [f32; 4]| {
            let [x, y, r, d] = b.map(|p| p as u32);
            [x.min(w), y.min(h), r.min(w), d.min(h)]
        };
        let dst = clip(item.bounds);
        if dst[0] >= dst[2] || dst[1] >= dst[3] {
            return None;
        }
        let src = clip(item.rect);
        let d = self.paints.data[item.mask[0] as usize][0];
        let grid = [(src[2] - src[0]).div_ceil(d), (src[3] - src[1]).div_ceil(d)];
        Some(Patch { src, dst, grid })
    }

    pub(super) fn prepare_blur(&mut self, rect: Rect, blur: Blur, projection: super::Projection) {
        let d = blur.downsample;
        if !matches!(d, 1 | 2 | 4) {
            return;
        }
        let step = d as f32;
        let sigma = blur.sigma * projection.density() / step;
        let r = (5. * sigma).ceil();
        if !(1.0..=u16::MAX as f32).contains(&r) {
            return;
        }
        let [x, y, right, bottom] = edges(rect, projection);
        let (x, y) = (x.max(0.), y.max(0.));
        if x >= right || y >= bottom || !right.is_finite() || !bottom.is_finite() {
            return;
        }
        // Include the adjacent reconstruction samples and their complete kernels.
        let halo = r + if d == 1 { 0. } else { 1. };
        let low = |p: f32| ((p / step).floor() - halo).max(0.) * step;
        let high = |p: f32| ((p / step).ceil() + halo) * step;
        let footprint = [low(x), low(y), high(right), high(bottom)];
        let fade = if d == 1 {
            255
        } else {
            (sigma.powi(2).min(1.) * 255.).round() as u32
        };
        if fade == 0 {
            return;
        }
        let offset = self.paints.used as u32;
        let mut changed = self.paints.put([d, r as u32, fade, 0]);
        gaussian(&mut self.kernel, sigma);
        // Quantize the cumulative distribution, not each tap. The centre
        // takes the remainder so a constant colour is always preserved.
        let radius = r as usize;
        let norm = f64::from(ONE) / self.kernel.iter().map(|&v| f64::from(v)).sum::<f64>();
        let mut sum = 0.;
        let mut prior = 0;
        let mut packed = [0; 4];
        for (i, &v) in self.kernel[..=radius].iter().enumerate() {
            packed[i % 4] = if i == radius {
                ONE - 2 * prior
            } else {
                sum += f64::from(v) * norm;
                let cumulative = sum.round() as u32;
                let next = cumulative - prior;
                prior = cumulative;
                next
            };
            if i % 4 == 3 || i == radius {
                changed |= self.paints.put(packed);
                packed = [0; 4];
            }
        }
        let bounds = [x, y, right, bottom];
        if changed {
            self.paints.version = self.frame;
            self.damage.include(bounds);
        }
        self.stats.backdrop_blurs += 1;
        self.stats.blur_taps += radius * 2 + 1;
        self.layers.push((self.used, Boundary::Blur));
        self.emit(Instance {
            bounds,
            rect: footprint,
            color: 0,
            radius: 0.,
            mask: [offset, BLUR],
        });
    }

    /// Includes both affected outputs and the input needed to repaint them.
    /// A two-region merge (including buffer age) can expose another read.
    pub(crate) fn replay_regions(&self, mut regions: Regions, width: u32, height: u32) -> Regions {
        if self.stats.backdrop_blurs == 0 {
            return regions;
        }
        loop {
            let mut expanded = false;
            for &(slot, kind) in &self.layers {
                if kind != Boundary::Blur {
                    continue;
                }
                let Some(patch) = self.patch(slot, width, height) else {
                    continue;
                };
                let [x, y, r, b] = patch.src;
                let mut hit = false;
                let mut covered = false;
                for area in regions.0 {
                    let [l, t, u, v] = area.0;
                    hit |= l < r && t < b && u > x && v > y;
                    covered |= l <= x && t <= y && u >= r && v >= b;
                }
                if hit && !covered {
                    regions.include(patch.src.map(|n| n as f32));
                    expanded = true;
                }
            }
            if !expanded {
                return regions;
            }
        }
    }

    pub(super) fn software_blur(&self, slot: usize, pixels: &mut [u32], width: u32, height: u32) {
        let Some(patch) = self.patch(slot, width, height) else {
            return;
        };
        let offset = self.instances[slot].mask[0] as usize;
        let [d, r, fade, _] = self.paints.data[offset];
        let kernel = &self.paints.data[offset + 1..];
        let [w, h] = patch.grid.map(|v| v as usize);
        let [x, y, _, _] = patch.src.map(|v| v as usize);
        let stride = width as usize;
        let d = d as usize;
        let mut grids = GRIDS.take();
        let (a, b) = (&mut grids.0, &mut grids.1);
        a.resize(w * h, 0);
        b.resize(w * h, 0);
        // Finish the snapshot before replacing any destination pixel.
        for (j, line) in a.chunks_exact_mut(w).enumerate() {
            let row = y + j * d;
            if d == 1 {
                let at = row * stride + x;
                line.copy_from_slice(&pixels[at..at + w]);
                continue;
            }
            for (i, dst) in line.iter_mut().enumerate() {
                let mut sum = Rgb::default();
                for dy in 0..d {
                    for dx in 0..d {
                        sum.add(
                            pixels[(row + dy).min(height as usize - 1) * stride
                                + (x + i * d + dx).min(stride - 1)],
                            1,
                        );
                    }
                }
                *dst = sum.round((d * d) as u32);
            }
        }
        let radius = r as usize;
        convolve(a, b, kernel, radius, 1, w);
        convolve(b, a, kernel, radius, w, h);
        let [l, t, right, bottom] = patch.dst.map(|v| v as usize);
        let sample = |position: usize, n: usize| {
            let p = (2 * position + 1).saturating_sub(d);
            let i = p / (2 * d);
            (i, (i + 1).min(n - 1), (p % (2 * d)) as u32)
        };
        let unit = 2 * d as u32;
        for row in t..bottom {
            let dst = &mut pixels[row * stride + l..row * stride + right];
            if d == 1 {
                let start = (row - y) * w + l - x;
                dst.copy_from_slice(&a[start..start + dst.len()]);
                continue;
            }
            let (top, lower, fy) = sample(row - y, h);
            for (i, pixel) in dst.iter_mut().enumerate() {
                let (left, right, fx) = sample(l + i - x, w);
                let mut sum = Rgb::default();
                sum.add(a[top * w + left], (unit - fx) * (unit - fy));
                sum.add(a[top * w + right], fx * (unit - fy));
                sum.add(a[lower * w + left], (unit - fx) * fy);
                sum.add(a[lower * w + right], fx * fy);
                blend(pixel, sum.round(unit * unit), fade as u8);
            }
        }
        GRIDS.set(grids);
    }
}
thread_local! {
    // Clippy from 1.99 reports these `const` initializers again on targets without native thread-local storage.
    #[allow(clippy::missing_const_for_thread_local)]
    static GRIDS: std::cell::Cell<(Vec<u32>, Vec<u32>)> = const {
        std::cell::Cell::new((Vec::new(),Vec::new()))
    };
}

#[derive(Default)]
struct Rgb([u32; 3]);
impl Rgb {
    #[inline]
    fn add(&mut self, pixel: u32, weight: u32) {
        self.0[0] += (pixel & 255) * weight;
        self.0[1] += ((pixel >> 8) & 255) * weight;
        self.0[2] += ((pixel >> 16) & 255) * weight;
    }
    #[inline]
    fn round(self, unit: u32) -> u32 {
        let [b, g, r] = self.0.map(|v| (v + unit / 2) / unit);
        b | (g << 8) | (r << 16)
    }
}
fn convolve(
    src: &[u32],
    dst: &mut [u32],
    kernel: &[[u32; 4]],
    radius: usize,
    step: usize,
    len: usize,
) {
    for (index, out) in dst.iter_mut().enumerate() {
        let coordinate = (index / step) % len;
        let start = index - coordinate * step;
        let mut sum = Rgb::default();
        for i in 0..=radius {
            let weight = kernel[i / 4][i % 4];
            let delta = radius - i;
            sum.add(src[start + coordinate.saturating_sub(delta) * step], weight);
            if delta > 0 {
                sum.add(
                    src[start + (coordinate + delta).min(len - 1) * step],
                    weight,
                );
            }
        }
        *out = sum.round(ONE);
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        Blur, Raster, Rect, Scene,
        damage::{History, Regions},
    };

    #[test]
    fn a_changing_halo_and_animated_sheet_replay_the_full_prefix_at_any_buffer_age() {
        const W: u32 = 140;
        const H: u32 = 56;
        let view = Rect::new(0., 0., W as f32, H as f32);
        for age in 0..=3u8 {
            let mut s = Scene::<()>::default();
            let mut raster = Raster::new();
            let mut history = History::default();
            let mut buffers = vec![vec![0x77abcd; (W * H) as usize]; usize::from(age.max(1))];
            let mut reference = vec![0; (W * H) as usize];
            for (i, sigma) in [1.25, 1.25, 1.25, 1.25, 1.3, 1.3, 2.1, 0., 0.]
                .into_iter()
                .enumerate()
            {
                s.reset(view);
                s.quad(view, 0., 0x185029);
                // This entire changing stripe is outside both destinations.
                let ink = if i < 3 { 0x404040 } else { 0xffffff };
                s.quad(view.at(33., 0., 2., 56.), 0., ink);
                s.clip_rounded(view.at(35., 4., 39., 46.), 10., |s| {
                    s.opacity(0.7, |s| {
                        s.backdrop_blur(view, Blur::new(sigma).downsample(2))
                    });
                });
                s.backdrop_blur(view.at(70., 12., 16., 30.), 1.8);
                let top = if i == 5 { 0xcc0000 } else { 0x0000cc };
                for x in [1., 94., 130.] {
                    s.quad(view.at(x, 2., 4., 4.), 0., top);
                }
                raster.prepare(&s, 1.);
                if i == 1 || i == 8 {
                    assert_eq!(raster.damage.0, Regions::default().0);
                    assert_eq!(raster.stats().paint_bytes, 0);
                }
                if i == 4 {
                    assert_eq!(raster.stats().instance_bytes, 0);
                    assert!(raster.stats().paint_bytes > 0);
                }
                let update = history.advance(raster.damage, age, W, H, 1.);
                let regions = raster.replay_regions(update, W, H);
                let index = i % buffers.len();
                let buffer = &mut buffers[index];
                raster.software_regions(buffer, W, H, regions);
                raster.software(&mut reference, W, H);
                assert_eq!(
                    buffer.iter().zip(&reference).position(|(a, b)| a != b),
                    None,
                    "age {age} frame {i}"
                );
            }
        }
    }
}
