//! Reduce before clipping, once for all presenters. A reduced image is already
//! premultiplied and follows the live surface path, never the append-only atlas.
use super::{Instance, RGBA, Raster, SURFACE, paint};
use crate::{Picture, Sampling, Surface};
use std::collections::{HashMap, VecDeque};

pub(super) enum Source<'a> {
    Picture(&'a Picture),
    Surface(&'a Surface),
}

// Resource IDs and surface versions share one sequence of immutable pixel identities.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    pixels: usize,
    width: u32,
    height: u32,
}
impl Key {
    fn charge(self) -> usize {
        let bytes = (self.width * self.height * 4) as usize;
        bytes.saturating_add(size_of::<(Key, Key, Surface)>())
    }
}

#[derive(Default)]
pub(super) struct Cache {
    entries: HashMap<Key, Surface>,
    order: VecDeque<Key>,
    bytes: usize,
    limit: usize,
}
impl Cache {
    pub(super) fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        self.trim(limit);
    }

    fn trim(&mut self, keep: usize) {
        while self.bytes > keep {
            let oldest = self.order.pop_front().unwrap();
            self.entries.remove(&oldest);
            self.bytes -= oldest.charge();
        }
    }

    fn reduce(&mut self, source: Source, from: (u32, u32), to: (u32, u32)) -> Option<Surface> {
        let pixels = match source {
            Source::Picture(image) => image.resource().id(),
            Source::Surface(surface) => surface.version(),
        };
        let (width, height) = to;
        let key = Key {
            pixels,
            width,
            height,
        };
        if let Some(hit) = self.entries.get(&key) {
            return Some(hit.clone());
        }
        let data = match source {
            Source::Picture(image) => area(image.resource().bytes(), from, to, true),
            Source::Surface(surface) => {
                let pixels = surface.bytes();
                if pixels.is_empty() {
                    return None;
                }
                area(pixels, from, to, false)
            }
        };
        let reduced = Surface::new(width, height, data)?;
        let charge = key.charge();
        if charge <= self.limit {
            self.trim(self.limit - charge);
            self.entries.insert(key, reduced.clone());
            self.order.push_back(key);
            self.bytes += charge;
        }
        Some(reduced)
    }
}

impl Raster {
    pub(super) fn prepare_image(
        &mut self,
        source: Source,
        rect: [f32; 4],
        clip: [f32; 4],
        surfaces: &mut usize,
    ) {
        let Some(bounds) = paint::clipped(rect, clip) else {
            return;
        };
        let (size, sampling) = match source {
            Source::Picture(image) => (image.size(), image.sampling),
            Source::Surface(surface) => (surface.size(), surface.sampling),
        };
        let (w, h) = size;
        let to = (
            w.min((rect[2] - rect[0]) as u32),
            h.min((rect[3] - rect[1]) as u32),
        );
        let surface = if sampling == Sampling::Area && to != size {
            let Some(reduced) = self.reductions.reduce(source, size, to) else {
                return;
            };
            reduced
        } else {
            match source {
                Source::Surface(surface) => surface.clone(),
                Source::Picture(image) => {
                    let asset = image.resource();
                    let Some(offset) = self.atlas.image(asset.id(), asset.bytes()) else {
                        return;
                    };
                    self.emit(Instance {
                        bounds,
                        rect,
                        color: 0,
                        radius: h as f32,
                        mask: [offset, RGBA | w],
                    });
                    return;
                }
            }
        };
        let slot = self.used;
        self.emit(Instance {
            bounds,
            rect,
            color: *surfaces as u32,
            radius: 0.,
            mask: [surface.version() as u32, SURFACE],
        });
        // The vertex stores only the low word. Compare the full pixel identity, too: a
        // long-lived process can replace a surface with the same low word and new bytes.
        if let Some(old) = self.surfaces.get_mut(*surfaces) {
            if old.1.version() != surface.version() {
                self.damage.include(bounds);
            }
            *old = (slot, surface);
        } else {
            self.surfaces.push((slot, surface));
        }
        *surfaces += 1;
    }
}

/// The pixels of a source that pixel `at` of the result covers in one direction, in which `from` of them become `to`, and
/// how much of each. The grids are scaled to whole numbers: a source pixel is as long as `to`, one of the result as `from`.
fn covered(at: usize, from: usize, to: usize) -> impl Iterator<Item = (usize, usize)> {
    let (start, end) = (at * from, (at + 1) * from);
    (start / to..end.div_ceil(to))
        .map(move |one| (one, end.min((one + 1) * to) - start.max(one * to)))
}

fn opaque(row: &[u8]) -> bool {
    let whole =
        |all, pixel: &[u8]| all & u32::from_ne_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]);
    row.chunks_exact(4).fold(u32::MAX, whole).to_ne_bytes()[3] == 255
}

/// What [`exact`] says, to the last bit. A row of the result is added up over the rows it covers first, in every column of
/// the source at once, and then over the columns: sums of whole numbers are the same in any order.
fn area(src: &[u8], from: (u32, u32), to: (u32, u32), straight: bool) -> Vec<u8> {
    let (sw, sh) = (from.0 as usize, from.1 as usize);
    let (dw, dh) = (to.0 as usize, to.1 as usize);
    // So many rows of a colour times its alpha are as much as 32 bits hold.
    if sh > usize::from(u16::MAX) {
        return exact(src, from, to, straight);
    }
    let length = u32::from(dh as u16);
    let row = |y: usize| &src[y * sw * 4..][..sw * 4];
    let mut columns = vec![0u32; sw * 4];
    // Rows that lie in a pixel of the result whole are added without a weight.
    let mut whole = vec![0u16; sw * 4];
    let flush = |columns: &mut [u32], whole: &mut [u16]| {
        for (sum, whole) in columns.iter_mut().zip(whole) {
            *sum += length * u32::from(std::mem::take(whole));
        }
    };
    let mut weights = Vec::with_capacity(sw + dw);
    let spans: Vec<_> = (0..dw)
        .map(|x| {
            let start = weights.len();
            weights.extend(covered(x, sw, dw).map(|(_, weight)| weight as f64));
            (x * sw / dw * 4, start..weights.len())
        })
        .collect();
    let mut sums = vec![0f64; dw * 4];
    let mut out = vec![0; dw * dh * 4];
    for (y, out) in out.chunks_exact_mut(dw * 4).enumerate() {
        columns.fill(0);
        let thin = straight && !covered(y, sh, dh).all(|(y, _)| opaque(row(y)));
        if thin {
            for (y, weight) in covered(y, sh, dh) {
                for (sum, pixel) in columns.chunks_exact_mut(4).zip(row(y).chunks_exact(4)) {
                    let ink = weight as u32 * u32::from(pixel[3]);
                    for (sum, value) in sum.iter_mut().zip([pixel[0], pixel[1], pixel[2], 255]) {
                        *sum += ink * u32::from(value);
                    }
                }
            }
        } else {
            let mut held = 0;
            for (y, weight) in covered(y, sh, dh) {
                if weight == dh {
                    for (sum, value) in whole.iter_mut().zip(row(y)) {
                        *sum += u16::from(*value);
                    }
                    held += 1;
                    // As many as fit if every value is the largest.
                    if held % 257 == 0 {
                        flush(&mut columns, &mut whole);
                    }
                } else {
                    let weight = u32::from(weight as u16);
                    for (sum, value) in columns.iter_mut().zip(row(y)) {
                        *sum += weight * u32::from(*value);
                    }
                }
            }
            if held > 0 {
                flush(&mut columns, &mut whole);
            }
        }
        for (sums, (first, span)) in sums.chunks_exact_mut(4).zip(&spans) {
            let mut sum = [0f64; 4];
            let columns = columns[*first..].chunks_exact(4);
            for (column, weight) in columns.zip(&weights[span.clone()]) {
                for (sum, value) in sum.iter_mut().zip(column) {
                    *sum += weight * f64::from(*value);
                }
            }
            sums.copy_from_slice(&sum);
        }
        // Rounded to the nearest. A sum is a whole number of 46 bits, which this keeps, and the quotient of what is half a
        // one above it lies on the right side of every whole number.
        let total = (sw * sh) as u64 * if thin { 255 } else { 1 };
        let (half, share) = ((total / 2) as f64 + 0.5, 1. / total as f64);
        for (value, sum) in out.iter_mut().zip(&sums) {
            *value = ((sum + half) * share) as u8;
        }
    }
    out
}

// Scale both grids into integer coordinates: a source pixel spans dw by dh,
// an output pixel sw by sh. Their overlap gives exact weights even for odd
// ratios. Input validation bounds sw * sh by u32::MAX / 4, so a weighted
// colour times alpha, summed over an output pixel, fits comfortably in u64.
fn exact(src: &[u8], from: (u32, u32), to: (u32, u32), straight: bool) -> Vec<u8> {
    let (sw, sh) = (u64::from(from.0), u64::from(from.1));
    let (dw, dh) = (u64::from(to.0), u64::from(to.1));
    let mut out = Vec::with_capacity((dw * dh * 4) as usize);
    let total = sw * sh;
    for y in 0..dh {
        let top = y * sh;
        let bottom = top + sh;
        for x in 0..dw {
            let left = x * sw;
            let right = left + sw;
            let mut sum = [0u64; 4];
            for sy in top / dh..bottom.div_ceil(dh) {
                let wy = bottom.min((sy + 1) * dh) - top.max(sy * dh);
                for sx in left / dw..right.div_ceil(dw) {
                    let wx = right.min((sx + 1) * dw) - left.max(sx * dw);
                    let i = ((sy * sw + sx) * 4) as usize;
                    let pixel = &src[i..i + 4];
                    let weight = wx * wy;
                    let alpha = weight * u64::from(pixel[3]);
                    let ink = if straight { alpha } else { weight * 255 };
                    for c in 0..3 {
                        sum[c] += ink * u64::from(pixel[c]);
                    }
                    sum[3] += alpha;
                }
            }
            for color in &sum[..3] {
                out.push(((color + total * 255 / 2) / (total * 255)) as u8);
            }
            out.push(((sum[3] + total / 2) / total) as u8);
        }
    }
    out
}

#[test]
fn a_reduction_in_two_passes_is_the_exact_one() {
    // A noise that has every value, opaque in some rows, clear and thin in others.
    let noise = |w: u32, h: u32, clear: bool| {
        let mut state = 0x2545_f491_u32;
        let pixels = (0..h).flat_map(|y| (0..w).map(move |_| y)).flat_map(|y| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let [r, g, b, a] = state.to_le_bytes();
            [r, g, b, if clear && y % 5 < 2 { a } else { 255 }]
        });
        pixels.collect::<Vec<u8>>()
    };
    let sizes = [
        ((1, 1), (1, 1)),
        ((7, 1), (3, 1)),
        ((1, 9), (1, 4)),
        ((16, 16), (16, 5)),
        ((16, 16), (5, 16)),
        ((61, 47), (60, 46)),
        ((97, 203), (31, 17)),
        ((3, 700), (2, 2)),
        ((64, 64), (8, 8)),
        // More rows than are added without a weight at once, all of them white below, and more than are counted at all.
        ((2, 1030), (1, 1)),
        ((1, 65_535), (1, 1)),
        ((1, 65_536), (1, 3)),
    ];
    for (from, to) in sizes {
        for (straight, clear) in [(true, true), (true, false), (false, true)] {
            let pixels = noise(from.0, from.1, clear);
            let white = vec![255; pixels.len()];
            for source in [&pixels, &white] {
                assert_eq!(
                    area(source, from, to, straight),
                    exact(source, from, to, straight),
                    "{from:?} to {to:?}, straight {straight}, clear {clear}"
                );
            }
        }
    }
}

#[test]
fn a_hit_does_not_promote_a_reduction_or_evict_its_neighbour() {
    let images = [0, 1, 2].map(|v| Picture::rgba(16, 16, vec![v; 16 * 16 * 4]).unwrap());
    let mut cache = Cache::default();
    // Two 8x8 images and their bookkeeping fit. A third, or a 15x15, does not.
    cache.set_limit(760);
    let mut draw = |i: usize, side| {
        cache
            .reduce(Source::Picture(&images[i]), (16, 16), (side, side))
            .unwrap()
            .id()
    };
    let first = draw(0, 8);
    let second = draw(1, 8);
    assert_ne!(draw(0, 15), draw(0, 15));
    assert_eq!(draw(0, 8), first);
    draw(2, 8);
    assert_eq!(draw(1, 8), second);
    assert_ne!(draw(0, 8), first);
}
