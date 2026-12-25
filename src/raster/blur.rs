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
        let Grids {
            a,
            b,
            sums,
            line,
            columns,
            mixed,
        } = &mut grids;
        a.resize(w * h, 0);
        b.resize(w * h, 0);
        // Finish the snapshot before replacing any destination pixel.
        reduce(pixels, (stride, height as usize), (x, y), d, a, w, sums);
        let radius = r as usize;
        convolve(a, b, kernel, radius, w, Along::Rows, sums, line);
        convolve(b, a, kernel, radius, w, Along::Columns, sums, line);
        let [l, t, right, bottom] = patch.dst.map(|v| v as usize);
        if d == 1 {
            for row in t..bottom {
                let start = (row - y) * w + l - x;
                pixels[row * stride + l..row * stride + right]
                    .copy_from_slice(&a[start..start + right - l]);
            }
        } else {
            let from = Enlarge {
                grid: a,
                size: (w, h),
                origin: (x, y),
                d,
                fade: fade as u8,
            };
            from.onto(pixels, stride, [l, t, right, bottom], columns, mixed);
        }
        GRIDS.set(grids);
    }
}

/// What a blur works in, kept between frames so that a blurred frame allocates nothing once it has run.
#[derive(Default)]
struct Grids {
    /// The reduced snapshot, and after both passes the blurred grid.
    a: Vec<u32>,
    /// The grid between the two passes.
    b: Vec<u32>,
    /// One row of sums, a plane for each channel.
    sums: Vec<u32>,
    /// One row with its two ends repeated as far as the kernel reaches.
    line: Vec<u32>,
    /// For each destination column: the two grid columns it lies between, and how far along.
    columns: Vec<(usize, usize, u32)>,
    /// Two rows of the grid mixed along their length to the destination's width, three planes each.
    mixed: Vec<u32>,
}
thread_local! {
    // Clippy from 1.99 reports these `const` initializers again on targets without native thread-local storage.
    #[allow(clippy::missing_const_for_thread_local)]
    static GRIDS: std::cell::Cell<Grids> = const {
        std::cell::Cell::new(Grids {
            a: Vec::new(),
            b: Vec::new(),
            sums: Vec::new(),
            line: Vec::new(),
            columns: Vec::new(),
            mixed: Vec::new(),
        })
    };
}

/// A blurred grid of one sample for every `d` by `d` pixels, to be shown at the size of the frame.
struct Enlarge<'a> {
    grid: &'a [u32],
    size: (usize, usize),
    /// Where the grid starts in the frame.
    origin: (usize, usize),
    d: usize,
    /// How much of what is under the blur it replaces.
    fade: u8,
}
impl Enlarge<'_> {
    /// Each pixel of the rectangle becomes the mean of the four samples around it, weighted by how near each
    /// is, and is mixed with what was there by `fade`.
    fn onto(
        &self,
        pixels: &mut [u32],
        stride: usize,
        [l, t, right, bottom]: [usize; 4],
        columns: &mut Vec<(usize, usize, u32)>,
        mixed: &mut Vec<u32>,
    ) {
        let (w, h) = self.size;
        let (x, y) = self.origin;
        let d = self.d;
        // The two samples a pixel lies between, and how far along, in halves of a pixel.
        let sample = |position: usize, n: usize| {
            let p = (2 * position + 1).saturating_sub(d);
            let i = p / (2 * d);
            (i, (i + 1).min(n - 1), (p % (2 * d)) as u32)
        };
        let unit = 2 * d as u32;
        // `unit` is a power of two, so the mean of the four samples is a shift, not a division.
        let shift = 2 * unit.trailing_zeros();
        let half = (1 << shift) >> 1;
        let n = right - l;
        columns.clear();
        columns.extend((l..right).map(|column| sample(column - x, w)));
        // A row of the grid mixed along its length serves every row of pixels between it and the next. It is
        // kept in the half of `mixed` its parity names until another row of that parity is needed; the two
        // rows a pixel lies between are neighbours, so they never want the same half.
        mixed.clear();
        mixed.resize(6 * n, 0);
        let mut held = [usize::MAX; 2];
        for row in t..bottom {
            let (top, lower, fy) = sample(row - y, h);
            for index in [top, lower] {
                if held[index % 2] == index {
                    continue;
                }
                held[index % 2] = index;
                let source = &self.grid[index * w..][..w];
                let (blue, rest) = mixed[index % 2 * 3 * n..][..3 * n].split_at_mut(n);
                let (green, red) = rest.split_at_mut(n);
                for (((b, g), r), &(left, right, fx)) in
                    blue.iter_mut().zip(green).zip(red).zip(columns.iter())
                {
                    let (p, q) = (source[left], source[right]);
                    let mix = |at: u32| ((p >> at) & 255) * (unit - fx) + ((q >> at) & 255) * fx;
                    (*b, *g, *r) = (mix(0), mix(8), mix(16));
                }
            }
            let (even, odd) = mixed.split_at(3 * n);
            let side = |index: usize| if index.is_multiple_of(2) { even } else { odd };
            let dst = &mut pixels[row * stride + l..row * stride + right];
            let planes = side(top).chunks_exact(n).zip(side(lower).chunks_exact(n));
            let mut planes = planes.map(|(above, below)| above.iter().zip(below));
            let (Some(blue), Some(green), Some(red)) =
                (planes.next(), planes.next(), planes.next())
            else {
                return;
            };
            let mix =
                |(&above, &below): (&u32, &u32)| (above * (unit - fy) + below * fy + half) >> shift;
            let values = blue
                .zip(green)
                .zip(red)
                .map(|((b, g), r)| mix(b) | (mix(g) << 8) | (mix(r) << 16));
            if self.fade == 255 {
                for (pixel, value) in dst.iter_mut().zip(values) {
                    *pixel = value;
                }
            } else {
                for (pixel, value) in dst.iter_mut().zip(values) {
                    blend(pixel, value, self.fade);
                }
            }
        }
    }
}

/// The mean of every `d` by `d` block of the frame from `origin`, into a grid `w` wide. A block that reaches past
/// the frame repeats its last row and column.
fn reduce(
    pixels: &[u32],
    (stride, height): (usize, usize),
    (x, y): (usize, usize),
    d: usize,
    grid: &mut [u32],
    w: usize,
    sums: &mut Vec<u32>,
) {
    if d == 1 {
        for (j, line) in grid.chunks_exact_mut(w).enumerate() {
            let at = (y + j) * stride + x;
            line.copy_from_slice(&pixels[at..at + w]);
        }
        return;
    }
    let shift = 2 * d.trailing_zeros();
    // The blocks that lie wholly inside the frame are read as runs; only the last column can reach past it.
    let whole = ((stride - x) / d).min(w);
    sums.clear();
    sums.resize(3 * w, 0);
    for (j, line) in grid.chunks_exact_mut(w).enumerate() {
        sums.fill(0);
        for dy in 0..d {
            let row = (y + j * d + dy).min(height - 1) * stride;
            let source = &pixels[row..row + stride];
            // A block's width known where it is summed lets the compiler lay the sum out flat.
            match d {
                2 => blocks::<2>(sums, &source[x..]),
                _ => blocks::<4>(sums, &source[x..]),
            }
            for (i, sum) in sums.chunks_exact_mut(3).enumerate().skip(whole) {
                for dx in 0..d {
                    let pixel = source[(x + i * d + dx).min(stride - 1)];
                    sum[0] += pixel & 255;
                    sum[1] += (pixel >> 8) & 255;
                    sum[2] += (pixel >> 16) & 255;
                }
            }
        }
        for (out, sum) in line.iter_mut().zip(sums.chunks_exact(3)) {
            // Rounded to nearest; the block holds a power of two of pixels, so the mean is a shift.
            let mean = |sum: u32| (sum + ((1 << shift) >> 1)) >> shift;
            *out = mean(sum[0]) | (mean(sum[1]) << 8) | (mean(sum[2]) << 16);
        }
    }
}

/// Adds each run of `D` pixels to the three sums of its block, for as many whole blocks as both hold.
fn blocks<const D: usize>(sums: &mut [u32], source: &[u32]) {
    for (sum, block) in sums.chunks_exact_mut(3).zip(source.as_chunks::<D>().0) {
        for &pixel in block {
            sum[0] += pixel & 255;
            sum[1] += (pixel >> 8) & 255;
            sum[2] += (pixel >> 16) & 255;
        }
    }
}

#[derive(Clone, Copy)]
enum Along {
    Rows,
    Columns,
}

/// One pass of the half kernel over a grid `w` wide, along its rows or along its columns. An edge repeats as far
/// as the kernel reaches past it, and each sum is rounded once.
///
/// A distance of the kernel is the outer loop and a row of the grid the inner one: every inner loop walks
/// adjacent pixels with one weight, which a compiler turns into vector code, and a column is never walked
/// through memory a row apart.
#[allow(clippy::too_many_arguments)]
fn convolve(
    src: &[u32],
    dst: &mut [u32],
    kernel: &[[u32; 4]],
    radius: usize,
    w: usize,
    along: Along,
    sums: &mut Vec<u32>,
    line: &mut Vec<u32>,
) {
    let weight = |distance: usize| {
        let i = radius - distance;
        kernel[i / 4][i % 4]
    };
    let h = src.len() / w;
    sums.clear();
    sums.resize(3 * w, 0);
    let (blue, rest) = sums.split_at_mut(w);
    let (green, red) = rest.split_at_mut(w);
    for (j, out) in dst.chunks_exact_mut(w).enumerate() {
        let row = |j: usize| &src[j * w..(j + 1) * w];
        let centre = weight(0);
        match along {
            Along::Rows => {
                let source = row(j);
                line.clear();
                line.resize(radius, source[0]);
                line.extend_from_slice(source);
                line.resize(w + 2 * radius, source[w - 1]);
                first(blue, green, red, &line[radius..radius + w], centre);
                for distance in 1..=radius {
                    let weight = weight(distance);
                    // The far end of a wide kernel rounds to nothing; what it would add is nothing too.
                    if weight != 0 {
                        let before = &line[radius - distance..][..w];
                        let after = &line[radius + distance..][..w];
                        pair(blue, green, red, before, after, weight);
                    }
                }
            }
            Along::Columns => {
                first(blue, green, red, row(j), centre);
                for distance in 1..=radius {
                    let weight = weight(distance);
                    if weight != 0 {
                        let above = row(j.saturating_sub(distance));
                        let below = row((j + distance).min(h - 1));
                        pair(blue, green, red, above, below, weight);
                    }
                }
            }
        }
        let round = |sum: u32| (sum + ONE / 2) >> ONE.trailing_zeros();
        for (((out, &b), &g), &r) in out.iter_mut().zip(&*blue).zip(&*green).zip(&*red) {
            *out = round(b) | (round(g) << 8) | (round(r) << 16);
        }
    }
}

/// The sums start as the centre of the kernel.
fn first(blue: &mut [u32], green: &mut [u32], red: &mut [u32], at: &[u32], weight: u32) {
    for (((b, g), r), &p) in blue.iter_mut().zip(green).zip(red).zip(at) {
        *b = (p & 255) * weight;
        *g = ((p >> 8) & 255) * weight;
        *r = ((p >> 16) & 255) * weight;
    }
}

/// The two pixels at one distance on either side share a weight, so they are added before it is applied. Twice a
/// weight is at most the whole, so the product stays within the sum it is part of.
fn pair(
    blue: &mut [u32],
    green: &mut [u32],
    red: &mut [u32],
    before: &[u32],
    after: &[u32],
    weight: u32,
) {
    for ((((b, g), r), &p), &q) in blue.iter_mut().zip(green).zip(red).zip(before).zip(after) {
        *b += ((p & 255) + (q & 255)) * weight;
        *g += (((p >> 8) & 255) + ((q >> 8) & 255)) * weight;
        *r += (((p >> 16) & 255) + ((q >> 16) & 255)) * weight;
    }
}

#[cfg(test)]
mod tests {
    use super::{Along, BLUR, Enlarge, ONE, convolve, reduce};
    use crate::{
        Blur, Raster, Rect, Scene,
        damage::{History, Regions},
    };

    fn noise(len: usize, seed: &mut u32) -> Vec<u32> {
        (0..len)
            .map(|_| {
                *seed ^= *seed << 13;
                *seed ^= *seed >> 17;
                *seed ^= *seed << 5;
                *seed & 0xffffff
            })
            .collect()
    }

    /// The half kernel the engine prepared for a blur of `sigma` pixels, and its radius.
    fn kernel(sigma: f32) -> (Vec<[u32; 4]>, usize) {
        let view = Rect::new(0., 0., 8., 8.);
        let mut scene = Scene::<()>::default();
        scene.reset(view);
        scene.backdrop_blur(view, sigma);
        let mut raster = Raster::new();
        raster.prepare(&scene, 1.);
        let item = raster
            .instances
            .iter()
            .find(|item| item.mask[1] == BLUR)
            .unwrap();
        let at = item.mask[0] as usize;
        (
            raster.paints.data[at + 1..].to_vec(),
            raster.paints.data[at][1] as usize,
        )
    }

    #[test]
    fn a_pass_is_the_weighted_sum_of_the_neighbours_along_one_axis_with_edges_repeated() {
        let mut seed = 0x9e37_79b9;
        // Narrower and shorter than the kernel reaches, a single pixel, and a grid wider than it reaches.
        for (w, h, sigma) in [
            (37, 23, 1.7),
            (64, 9, 9.),
            (5, 40, 3.2),
            (1, 1, 2.),
            (90, 70, 0.4),
        ] {
            let (kernel, radius) = kernel(sigma);
            let src = noise(w * h, &mut seed);
            for (along, step, len) in [(Along::Rows, 1, w), (Along::Columns, w, h)] {
                let mut dst = vec![0; w * h];
                convolve(
                    &src,
                    &mut dst,
                    &kernel,
                    radius,
                    w,
                    along,
                    &mut Vec::new(),
                    &mut Vec::new(),
                );
                for (index, &out) in dst.iter().enumerate() {
                    let coordinate = (index / step) % len;
                    let start = index - coordinate * step;
                    let mut sum = [0u64; 3];
                    let mut add = |pixel: u32, weight: u32| {
                        for (channel, sum) in sum.iter_mut().enumerate() {
                            *sum += u64::from((pixel >> (8 * channel)) & 255) * u64::from(weight);
                        }
                    };
                    for i in 0..=radius {
                        let weight = kernel[i / 4][i % 4];
                        let delta = radius - i;
                        add(src[start + coordinate.saturating_sub(delta) * step], weight);
                        if delta > 0 {
                            add(
                                src[start + (coordinate + delta).min(len - 1) * step],
                                weight,
                            );
                        }
                    }
                    let [b, g, r] = sum.map(|v| ((v + u64::from(ONE) / 2) / u64::from(ONE)) as u32);
                    assert_eq!(
                        out,
                        b | (g << 8) | (r << 16),
                        "{w}x{h} sigma {sigma} at {index}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_reduced_grid_is_the_mean_of_each_block_and_is_shown_as_the_mean_of_the_four_samples_around()
     {
        let mut seed = 0x1234_5678;
        // A frame the blocks divide, and one where the last block of each row and column reaches past it.
        for (width, height, d) in [
            (40, 24, 2),
            (40, 24, 4),
            (37, 23, 2),
            (37, 23, 4),
            (9, 7, 4),
        ] {
            let frame = noise(width * height, &mut seed);
            for (x, y) in [(0, 0), (d, d)] {
                let (w, h) = ((width - x).div_ceil(d), (height - y).div_ceil(d));
                let mut grid = vec![0; w * h];
                reduce(
                    &frame,
                    (width, height),
                    (x, y),
                    d,
                    &mut grid,
                    w,
                    &mut Vec::new(),
                );
                for (cell, &mean) in grid.iter().enumerate() {
                    let mut sum = [0; 3];
                    for dy in 0..d {
                        for dx in 0..d {
                            let pixel = frame[(y + cell / w * d + dy).min(height - 1) * width
                                + (x + cell % w * d + dx).min(width - 1)];
                            for (channel, sum) in sum.iter_mut().enumerate() {
                                *sum += (pixel >> (8 * channel)) & 255;
                            }
                        }
                    }
                    let unit = (d * d) as u32;
                    let [b, g, r] = sum.map(|v| (v + unit / 2) / unit);
                    assert_eq!(
                        mean,
                        b | (g << 8) | (r << 16),
                        "{width}x{height} /{d} cell {cell}"
                    );
                }
                for fade in [255, 96] {
                    let under = noise(width * height, &mut seed);
                    let mut shown = under.clone();
                    let rect = [x + 1, y, width, height - 1];
                    Enlarge {
                        grid: &grid,
                        size: (w, h),
                        origin: (x, y),
                        d,
                        fade,
                    }
                    .onto(
                        &mut shown,
                        width,
                        rect,
                        &mut Vec::new(),
                        &mut Vec::new(),
                    );
                    let sample = |position: usize, n: usize| {
                        let p = (2 * position + 1).saturating_sub(d);
                        (
                            p / (2 * d),
                            (p / (2 * d) + 1).min(n - 1),
                            (p % (2 * d)) as u32,
                        )
                    };
                    let unit = 2 * d as u32;
                    for row in 0..height {
                        for column in 0..width {
                            let at = row * width + column;
                            let inside = (rect[0]..rect[2]).contains(&column)
                                && (rect[1]..rect[3]).contains(&row);
                            if !inside {
                                assert_eq!(shown[at], under[at], "outside the rectangle");
                                continue;
                            }
                            let (left, right, fx) = sample(column - x, w);
                            let (top, lower, fy) = sample(row - y, h);
                            let mut sum = [0; 3];
                            for (cell, weight) in [
                                (top * w + left, (unit - fx) * (unit - fy)),
                                (top * w + right, fx * (unit - fy)),
                                (lower * w + left, (unit - fx) * fy),
                                (lower * w + right, fx * fy),
                            ] {
                                for (channel, sum) in sum.iter_mut().enumerate() {
                                    *sum += ((grid[cell] >> (8 * channel)) & 255) * weight;
                                }
                            }
                            let [b, g, r] = sum.map(|v| (v + unit * unit / 2) / (unit * unit));
                            let mut expected = under[at];
                            super::blend(&mut expected, b | (g << 8) | (r << 16), fade);
                            assert_eq!(
                                shown[at], expected,
                                "{width}x{height} /{d} at {column},{row}"
                            );
                        }
                    }
                }
            }
        }
    }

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
