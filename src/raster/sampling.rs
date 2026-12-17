//! Reduce before clipping, once for all presenters. A reduced image is already
//! premultiplied and follows the live surface path, never the append-only atlas.
use super::{Instance, RGBA, Raster, SURFACE, append, paint};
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
                    let atlas = &mut self.atlas;
                    let offset = *atlas.images.entry(asset.id()).or_insert_with(|| {
                        append(&mut atlas.pixels, &mut atlas.cursor, asset.bytes())
                    });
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

// Scale both grids into integer coordinates: a source pixel spans dw by dh,
// an output pixel sw by sh. Their overlap gives exact weights even for odd
// ratios. Input validation bounds sw * sh by u32::MAX / 4, so a weighted
// colour times alpha, summed over an output pixel, fits comfortably in u64.
fn area(src: &[u8], from: (u32, u32), to: (u32, u32), straight: bool) -> Vec<u8> {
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
