//! Filter the union into a device mask. The source and threshold are never
//! point-sampled on a coarse grid: only the smooth Gaussian fields are.
use super::{Key, Rect};

#[derive(Default)]
pub(super) struct Scratch {
    shapes: Vec<RectRadius>,
    spans: Vec<(f32, f32)>,
    edges: Vec<f32>,
    kernel: Vec<f32>,
    steps: Vec<f32>,
    weights: Vec<[f32; 8]>,
    horizontal: Vec<f32>,
    field: Vec<f32>,
    line: Vec<f32>,
    sums: Vec<f32>,
    glow: Vec<f32>,
}

struct RectRadius {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    radius: f32,
}

// Three samples before the first pixel and four after the last give the
// eight-point interpolator its full stencil even on the first and last cell.
#[derive(Copy, Clone)]
struct Grid {
    step: usize,
    width: usize,
    height: usize,
}

impl Scratch {
    pub(super) fn render(&mut self, key: Key, shapes: &[(Rect, f32)], mask: &mut Vec<u8>) {
        let [left, top, right, bottom] = key.rect;
        let (w, h) = ((right - left) as usize, (bottom - top) as usize);
        let sigma = key.soft * key.scale;
        let step = ((sigma / 2.25) as usize).max(1);
        let grid = Grid {
            step,
            width: w.div_ceil(step) + 7,
            height: h.div_ceil(step) + 7,
        };
        let mut extent = [w, h, 0, 0];
        self.shapes.clear();
        for &(r, radius) in shapes {
            let shape = RectRadius {
                left: r.x * key.scale - left,
                right: (r.x + r.w) * key.scale - left,
                top: r.y * key.scale - top,
                bottom: (r.y + r.h) * key.scale - top,
                radius: radius * key.scale,
            };
            if shape.left >= w as f32
                || shape.top >= h as f32
                || shape.right <= 0.
                || shape.bottom <= 0.
            {
                continue;
            }
            extent[0] = extent[0].min(shape.left as usize);
            extent[1] = extent[1].min(shape.top as usize);
            extent[2] = extent[2].max(shape.right.ceil() as usize).min(w);
            extent[3] = extent[3].max(shape.bottom.ceil() as usize).min(h);
            self.shapes.push(shape);
        }
        mask.clear();
        mask.resize(w * h, 0);
        if self.shapes.is_empty() {
            return;
        }
        gaussian(&mut self.kernel, sigma);
        self.sample_grid(grid, w, extent);
        self.threshold(grid, mask, w, extent, sigma);
        if key.halo > 0. {
            // Linear deposition and reconstruction each introduce variance
            // (step² - 1)/6 in device pixels. Remove it from the second blur.
            let variance = (1.1 * sigma).powi(2) - ((step * step - 1) as f32) / 3.;
            gaussian(&mut self.kernel, variance.max(0.).sqrt() / step as f32);
            blur_grid(
                &self.kernel,
                &self.glow,
                &mut self.horizontal,
                &mut self.field,
                grid.width,
            );
            self.add_glow(grid, mask, w, key.halo);
        }
    }

    fn sample_grid(&mut self, grid: Grid, w: usize, [x0, y0, x1, y1]: [usize; 4]) {
        let Grid {
            step,
            width,
            height,
        } = grid;
        let r = self.kernel.len() / 2;
        let pad = (r.div_ceil(step) + 1).max(3);
        let len = 2 * pad + 1;
        // A span enters or leaves the union at an edge. Convolve these signed
        // changes with the Gaussian integrated between neighboring samples,
        // then prefix-sum once per row. This is the discrete pixel convolution
        // at the grid points without expanding every span to opaque pixels.
        self.steps.clear();
        self.steps.resize(step * len, 0.);
        for (phase, table) in self.steps.chunks_exact_mut(len).enumerate() {
            for (i, &weight) in self.kernel.iter().enumerate() {
                let offset = pad * step + phase + i - r;
                table[offset.div_ceil(step)] += weight;
            }
        }
        self.edges.resize(w + 1, 0.);
        self.sums.resize(width + len, 0.);
        self.horizontal.resize((y1 - y0) * width, 0.);
        for (y, row) in self.horizontal.chunks_exact_mut(width).enumerate() {
            self.edges[x0..=x1].fill(0.);
            union_row(
                &self.shapes,
                &mut self.spans,
                &mut self.edges,
                (y + y0) as f32,
            );
            self.sums.fill(0.);
            for (dx, &delta) in self.edges[x0..=x1].iter().enumerate() {
                if delta != 0. {
                    let x = dx + x0;
                    let start = x % step * len;
                    add(
                        &mut self.sums[x / step..][..len],
                        &self.steps[start..start + len],
                        delta,
                    );
                }
            }
            let mut sum = self.sums[..pad - 3].iter().sum::<f32>();
            for (out, x) in row.iter_mut().zip(&self.sums[pad - 3..]) {
                sum += x;
                *out = sum;
            }
        }
        self.field.clear();
        self.field.resize(height * width, 0.);
        for (y, dst) in self.field.chunks_exact_mut(width).enumerate() {
            let end = y * step + r;
            let start = (3 * step + y0).max(end.saturating_sub(2 * r));
            for i in start..(3 * step + y1).min(end + 1) {
                let src = (i - 3 * step - y0) * width;
                add(
                    dst,
                    &self.horizontal[src..src + width],
                    self.kernel[end - i],
                );
            }
        }
    }

    fn threshold(
        &mut self,
        grid: Grid,
        mask: &mut [u8],
        w: usize,
        [x0, y0, x1, y1]: [usize; 4],
        sigma: f32,
    ) {
        let Grid { step, width, .. } = grid;
        let inv = 1. / step as f32;
        self.weights.clear();
        self.weights
            .extend((0..step).map(|p| interpolation(p as f32 * inv)));
        self.line.resize(width, 0.);
        self.glow.clear();
        self.glow.resize(self.field.len(), 0.);
        // Outside one sigma of the source box even a filled half-plane is
        // below the 0.4 cutoff. Skip both empty rows and empty columns.
        let margin = sigma.ceil() as usize + 1;
        let start = x0.saturating_sub(margin) / step;
        let end = (x1 + margin).min(w).div_ceil(step);
        for y in y0.saturating_sub(margin)..(y1 + margin).min(mask.len() / w) {
            let (j, p) = (y / step, y % step);
            let row = if p == 0 {
                &self.field[(j + 3) * width..][..width]
            } else {
                self.line.fill(0.);
                for (line, &weight) in self.field[j * width..]
                    .chunks_exact(width)
                    .zip(&self.weights[p])
                {
                    add(&mut self.line, line, weight);
                }
                &self.line[..]
            };
            let down = p as f32 * inv * inv * inv;
            let up = inv * inv - down;
            let pixels = &mut mask[y * w..][..w];
            for i in start..end {
                let (a, b) = (row[i + 3], row[i + 4]);
                // Bound the deviation from linear interpolation on a cell;
                // only the short transition band needs individual samples.
                if a.max(b) < 0.37 {
                    continue;
                }
                let slice = &mut pixels[i * step..((i + 1) * step).min(w)];
                let (mut sum, mut moment) = (0., 0.);
                if a.min(b) > 0.48 && slice.len() == step {
                    slice.fill(255);
                    sum = step as f32;
                    moment = (sum - 1.) * 0.5;
                } else {
                    for (k, out) in slice.iter_mut().enumerate() {
                        let f = if k == 0 {
                            a
                        } else {
                            row[i..i + 8]
                                .iter()
                                .zip(&self.weights[k])
                                .map(|(x, w)| x * w)
                                .sum()
                        };
                        let alpha = (20. * f - 8.).clamp(0., 1.);
                        *out = (alpha * 255. + 0.5) as u8;
                        sum += alpha;
                        moment += alpha * k as f32 * inv;
                    }
                }
                // Area and first moment of the thresholded pixels in this
                // cell, split bilinearly across the four neighboring samples.
                let index = (j + 3) * width + i + 3;
                self.glow[index] += (sum - moment) * up;
                self.glow[index + 1] += moment * up;
                self.glow[index + width] += (sum - moment) * down;
                self.glow[index + width + 1] += moment * down;
            }
        }
    }

    fn add_glow(&mut self, grid: Grid, mask: &mut [u8], w: usize, opacity: f32) {
        let Grid { step, width, .. } = grid;
        let inv = 1. / step as f32;
        for (y, row) in mask.chunks_exact_mut(w).enumerate() {
            let base = (y / step + 3) * width + 3;
            let v = (y % step) as f32 * inv;
            let (lo, hi) = self.field[base..].split_at(width);
            for ((dst, &a), &b) in self.line.iter_mut().zip(lo).zip(hi) {
                *dst = (a + v * (b - a)) * (opacity * 65536.);
            }
            // Common scale factors have short, fixed interpolation runs.
            match step {
                2 => blend_line(row, &self.line, 2),
                4 => blend_line(row, &self.line, 4),
                6 => blend_line(row, &self.line, 6),
                _ => blend_line(row, &self.line, step),
            }
        }
    }
}

// Composite in 16-bit fixed point, keeping the opaque center untouched.
#[inline(always)]
fn blend_line(row: &mut [u8], line: &[f32], step: usize) {
    let mut a = line[0] as i32;
    let n = row.len() / step;
    let (cells, tail) = row.split_at_mut(n * step);
    let mut blend = |pixels: &mut [u8], next: f32| {
        let b = next as i32;
        if a.max(b) >= 128 {
            let slope = (b - a) / step as i32;
            let mut glow = a;
            for pixel in pixels {
                let body = i32::from(*pixel);
                *pixel = (body + (((255 - body) * glow + 32768) >> 16)) as u8;
                glow += slope;
            }
        }
        a = b;
    };
    for (pixels, next) in cells.chunks_exact_mut(step).zip(&line[1..]) {
        blend(pixels, *next);
    }
    if !tail.is_empty() {
        blend(tail, line[n + 1]);
    }
}

fn interpolation(t: f32) -> [f32; 8] {
    std::array::from_fn(|i| {
        let mut w = 1.;
        for j in 0..8 {
            if i != j {
                w *= (t + 3. - j as f32) / (i as f32 - j as f32);
            }
        }
        w
    })
}

fn gaussian(kernel: &mut Vec<f32>, sigma: f32) {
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

fn add(dst: &mut [f32], src: &[f32], scale: f32) {
    for (out, x) in dst.iter_mut().zip(src) {
        *out += scale * x;
    }
}

fn blur_grid(kernel: &[f32], src: &[f32], tmp: &mut Vec<f32>, dst: &mut [f32], width: usize) {
    let height = src.len() / width;
    let r = kernel.len() / 2;
    tmp.clear();
    tmp.resize(src.len(), 0.);
    for (input, row) in src.chunks_exact(width).zip(tmp.chunks_exact_mut(width)) {
        for (i, &weight) in kernel.iter().enumerate() {
            let offset = i.abs_diff(r);
            if offset >= width {
                continue;
            }
            if i < r {
                add(&mut row[offset..], &input[..width - offset], weight);
            } else {
                add(&mut row[..width - offset], &input[offset..], weight);
            }
        }
    }
    dst.fill(0.);
    for (y, row) in dst.chunks_exact_mut(width).enumerate() {
        for i in y.saturating_sub(r)..(y + r + 1).min(height) {
            add(row, &tmp[i * width..][..width], kernel[y + r - i]);
        }
    }
}

// Integrate merged spans at eight heights per pixel. Split at every shape
// boundary first: even a fractional flat edge gets its exact area rather
// than jumping by 1/8 pixel. Split each horizontal step between pixel centers.
fn union_row(shapes: &[RectRadius], spans: &mut Vec<(f32, f32)>, edges: &mut [f32], top: f32) {
    let right = (edges.len() - 1) as f32;
    let mut start_y = top;
    while start_y < top + 1. {
        let mut end_y = top + 1.;
        for s in shapes {
            if s.top > start_y {
                end_y = end_y.min(s.top);
            }
            if s.bottom > start_y {
                end_y = end_y.min(s.bottom);
            }
        }
        let samples = ((end_y - start_y) * 8.).ceil() as usize;
        let weight = (end_y - start_y) / samples as f32;
        for sub in 0..samples {
            let y = start_y + (sub as f32 + 0.5) * weight;
            spans.clear();
            for s in shapes {
                if y < s.top || y >= s.bottom {
                    continue;
                }
                let dy = (s.top + s.radius - y).max(y - (s.bottom - s.radius));
                let inset = if dy > 0. {
                    s.radius - (s.radius * s.radius - dy * dy).max(0.).sqrt()
                } else {
                    0.
                };
                let (x0, x1) = ((s.left + inset).max(0.), (s.right - inset).min(right));
                if x0 < x1 {
                    spans.push((x0, x1));
                }
            }
            spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut end = 0.0_f32;
            for &(start, stop) in spans.iter() {
                let start = start.max(end);
                if stop <= start {
                    continue;
                }
                for (x, sign) in [(start, weight), (stop, -weight)] {
                    let i = x as usize;
                    let extra = (x - i as f32) * sign;
                    edges[i] += sign - extra;
                    if extra != 0. {
                        edges[i + 1] += extra;
                    }
                }
                end = stop;
            }
        }
        start_y = end_y;
    }
}
