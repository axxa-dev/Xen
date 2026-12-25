//! Goo preparation. Backends see only an ordinary, tightly packed 8-bit mask.
use super::{ATLAS_WIDTH, Instance, Raster, Rect, edges, outgrown};
use bytemuck::Zeroable;

mod filter;
use filter::Scratch;

#[derive(Default)]
pub(super) struct Cache {
    runs: Vec<Run>,
    active: usize,
    /// What the atlas called these masks when they were last written behind its glyphs.
    packed: usize,
    scratch: Scratch,
}

#[derive(Default)]
struct Run {
    key: Key,
    shapes: Vec<(Rect, f32)>,
    clip: Rect,
    mask: Vec<u8>,
    slot: usize,
    offset: usize,
    changed: bool,
    /// Whether the presenter has room for the mask.
    fits: bool,
}

#[derive(Default, Copy, Clone, PartialEq)]
pub(super) struct Key {
    rect: [f32; 4],
    projection: super::Projection,
    soft: f32,
    halo: f32,
}

impl Key {
    pub(super) fn new(
        rect: Rect,
        clip: Rect,
        soft: f32,
        halo: f32,
        projection: super::Projection,
    ) -> Option<Self> {
        let [l, t, r, b] = edges(clip, projection);
        let rect = projection.map.rect(rect);
        let scale = projection.device;
        let (l, t) = (l.max(0.), t.max(0.));
        let sigma = soft * projection.density();
        // The filter is ten times as long. A body as large as a screen of 3,840 by 2,160 is gone at half of this.
        let filtered = (0. ..=4096.).contains(&sigma);
        if l >= r || t >= b || !filtered || !halo.is_finite() {
            return None;
        }
        // Bound work for a large offscreen shape. Keep enough hidden source for
        // *both* convolutions; clipping the source itself would cut the glow.
        let reach = (5. * sigma).ceil() + if halo > 0. { (5.5 * sigma).ceil() } else { 0. };
        let (left, top) = projection.origin;
        let x0 = ((rect.x * scale).floor() - left).max(l - reach);
        let y0 = ((rect.y * scale).floor() - top).max(t - reach);
        let x1 = (((rect.x + rect.w) * scale).ceil() - left).min(r + reach);
        let y1 = (((rect.y + rect.h) * scale).ceil() - top).min(b + reach);
        let (w, h) = (x1 - x0, y1 - y0);
        if x0.max(l) >= x1.min(r)
            || y0.max(t) >= y1.min(b)
            // The masks share the atlas, and no texture for that has more.
            || !(1.0..(1 << 26) as f32).contains(&(w * h))
            || w >= super::RGBA as f32
        {
            return None;
        }
        Some(Self {
            rect: [x0, y0, x1, y1],
            projection,
            soft,
            halo,
        })
    }
}

#[cfg(test)]
impl Cache {
    /// Bytes of what is kept from frame to frame.
    pub(super) fn kept(&self) -> usize {
        let run =
            |run: &Run| run.mask.capacity() + run.shapes.capacity() * size_of::<(Rect, f32)>();
        self.runs.iter().map(run).sum()
    }
}

impl Raster {
    pub(super) fn prepare_goo(
        &mut self,
        n: usize,
        key: Key,
        shapes: &[(Rect, f32)],
        clip: Rect,
        color: u32,
    ) {
        let cache = &mut self.goos;
        if n == cache.runs.len() {
            cache.runs.push(Run::default());
        }
        let run = &mut cache.runs[n];
        run.changed = n >= cache.active || run.key != key || run.shapes != shapes;
        if run.changed {
            run.key = key;
            if outgrown(run.shapes.capacity(), shapes.len()) {
                run.shapes = Vec::new();
            }
            run.shapes.clear();
            run.shapes.extend_from_slice(shapes);
            let [left, top, right, bottom] = key.rect;
            let needs = (right - left) * (bottom - top);
            if outgrown(run.mask.capacity(), needs as usize) {
                run.mask = Vec::new();
            }
            cache.scratch.render(key, shapes, &mut run.mask);
            self.stats.goos_rasterized += 1;
        }
        // Rewriting the same mask address need not change a single vertex byte.
        let slot = self.used;
        let damage = run.changed || run.clip != clip || run.slot != slot;
        if n < cache.active && run.slot != slot {
            self.damage.include(self.instances[run.slot].bounds);
        }
        run.clip = clip;
        run.slot = slot;
        let width = (key.rect[2] - key.rect[0]) as u32;
        let mask = [run.offset as u32, width];
        self.push(key.rect, edges(clip, key.projection), color, 0., mask);
        if damage {
            self.damage.include(self.instances[slot].bounds);
        }
    }

    // Text and images later in paint order may have grown the permanent prefix.
    // Pack the live masks only after its size is known. A relocated but unchanged
    // mask needs an instance upload, not another rasterization or software paint.
    pub(super) fn pack_goos(&mut self, count: usize) {
        let cache = &mut self.goos;
        if count == 0 && cache.active == 0 {
            return;
        }
        // A newly appended glyph can occupy both the old mask address and
        // its exact vertex slot. Equality in emit then misses the new pixels.
        for old in cache.runs[..cache.active].iter().skip(count) {
            if let Some(item) = self.instances.get(old.slot) {
                self.damage.include(item.bounds);
            }
        }
        let runs = &mut cache.runs[..count];
        let atlas = &mut self.atlas;
        let mut offset = atlas.cursor.used;
        // Those there is no room for behind the permanent masks are left out, as such a mask is.
        let mut end = offset;
        for run in runs.iter_mut() {
            let len = run.mask.len();
            run.fits = atlas.has_room_behind(end, len);
            end += if run.fits { len } else { 0 };
        }
        atlas.pixels.resize(end.next_multiple_of(ATLAS_WIDTH), 0);
        // The atlas may be another raster's in between, which puts its own masks there.
        let kept = atlas.cursor.transient != 0 && atlas.cursor.transient == cache.packed;
        let mut rewritten = count != cache.active || !kept;
        for run in runs {
            if !run.fits {
                run.offset = usize::MAX;
                self.damage.include(self.instances[run.slot].bounds);
                self.instances[run.slot] = Instance::zeroed();
                Self::mark_upload(&mut self.dirty, run.slot..run.slot + 1);
                continue;
            }
            let next = offset + run.mask.len();
            let moved = run.offset != offset;
            if run.changed || moved || !kept {
                atlas.pixels[offset..next].copy_from_slice(&run.mask);
                rewritten = true;
            }
            if moved {
                run.offset = offset;
                self.instances[run.slot].mask[0] = offset as u32;
                if !self.dirty.iter().any(|r| r.contains(&run.slot)) {
                    Self::mark_upload(&mut self.dirty, run.slot..run.slot + 1);
                }
            }
            offset = next;
        }
        if rewritten {
            atlas.cursor.transient = if count == 0 { 0 } else { self.frame };
            cache.packed = atlas.cursor.transient;
        }
        cache.active = count;
        cache.runs.truncate(count);
        if count == 0 {
            cache.scratch = Scratch::default();
        }
    }
}
