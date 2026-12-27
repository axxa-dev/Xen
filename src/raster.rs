use crate::damage::{Damage, Regions};
use crate::{Primitive, Rect, Scene, Surface};
use ab_glyph_rasterizer::{Point, Rasterizer, point};
use read_fonts::model::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::{AtomicUsize, Ordering},
};
use xen_draw::render::{self as typeface, Face, Fallbacks, Simple, Slant};

mod blur;
pub(crate) mod glyphs;
mod goo;
mod lines;
mod paint;
mod sampling;

// The atlas is a linear stream of tightly packed masks. A glyph can cross any
// number of texture rows; no per-glyph padding, sampler or allocator is needed.
pub(crate) const ATLAS_WIDTH: usize = 2048;

#[derive(Default, Copy, Clone, PartialEq, Eq)]
pub(crate) struct AtlasCursor {
    generation: usize,
    // Only the append-only glyph/image prefix counts against the cache budget.
    used: usize,
    // Frame that last rewrote the transient suffix (also unique across rasters).
    transient: usize,
}

#[derive(Copy, Clone, Default)]
struct Glyph {
    offset: u32,
    width: u32,
    height: u32,
    left: i32,
    top: i32,
    /// It has colours of its own: four bytes a pixel instead of one.
    picture: bool,
    /// Its colours include the ink of the text.
    inked: bool,
}

impl Glyph {
    /// Add its mask with the pen at `x`, `y`. Rounding up from the half at every sign keeps a text that starts
    /// in another whole pixel on the same pixels of its own.
    fn place(&self, x: f32, y: f32, placed: &mut Vec<lines::Placed>) {
        if self.width != 0 && self.height != 0 {
            placed.push(lines::Placed {
                left: (x + 0.5).floor() + self.left as f32,
                top: (y + 0.5).floor() + self.top as f32,
                width: self.width,
                height: self.height,
                offset: self.offset,
                picture: self.picture,
            });
        }
    }
}

/// Face, weight, resolved outline style, glyph and physical size.
type GlyphKey = (usize, u16, Slant, u16, u32);

#[derive(Default)]
pub(crate) struct Atlas {
    glyphs: HashMap<GlyphKey, Glyph, lines::Fast>,
    /// Glyphs drawn partly in the ink of the text, by that ink.
    inked: HashMap<(GlyphKey, u32), Glyph, lines::Fast>,
    images: HashMap<usize, u32, lines::Fast>,
    /// Drawn vector shapes by identity and pixel size: byte offset of the coverage mask.
    shapes: HashMap<(usize, u32, u32), Option<u32>>,
    pixels: Vec<u8>,
    cursor: AtlasCursor,
    /// How much may be kept before what nothing uses any more is given up: twice what was in use when it last was.
    budget: usize,
    /// Bytes the texture of the presenter has room for, if it draws from one.
    room: Option<usize>,
    /// How many masks the frame lacks because there was no room for them, and the bytes of the smallest.
    lacking: (usize, usize),
    /// The letters among them: a text has the same one many times, and it is looked up here from then on.
    refused: HashSet<GlyphKey, lines::Fast>,
    /// Coloured letters that were painted.
    #[cfg(test)]
    painted: usize,
}

const RGBA: u32 = 1 << 31;
// A live surface: `color` is its place in `Raster::surfaces`, the offset its version.
const SURFACE: u32 = 1 << 30;
// Nondrawing boundaries carry the group's bounds and veil. Offset zero opens;
// one closes a plain layer; larger offsets also identify its rounded mask.
const LAYER: u32 = 1 << 29;
fn reserve(pixels: &mut Vec<u8>, cursor: &mut AtlasCursor, len: usize) -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let offset = cursor.used;
    if len != 0 {
        if offset == 0 {
            cursor.generation = NEXT.fetch_add(1, Ordering::Relaxed);
        }
        cursor.used += len;
        // A still-live mask may follow these bytes at its previous address.
        // Only the final packing pass may truncate the transient suffix.
        if cursor.used > pixels.len() {
            pixels.resize(cursor.used.next_multiple_of(ATLAS_WIDTH), 0);
        }
    }
    offset
}
fn append(pixels: &mut Vec<u8>, cursor: &mut AtlasCursor, data: &[u8]) -> u32 {
    let offset = reserve(pixels, cursor, data.len());
    pixels[offset..cursor.used].copy_from_slice(data);
    offset as u32
}
// Feed the same area-coverage rasterizer as before, but stream the unhinted
// path directly into it. Only a cache miss reaches this sink.
struct Pen {
    raster: Rasterizer,
    scale: f32,
    slope: f32,
    origin: Point,
    first: Point,
    last: Point,
}
impl Pen {
    fn map(&self, x: f32, y: f32) -> Point {
        point((x + self.slope * y) * self.scale, -y * self.scale) - self.origin
    }
}
impl PathSink for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.first = self.map(x, y);
        self.last = self.first;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let end = self.map(x, y);
        self.raster.draw_line(self.last, end);
        self.last = end;
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let end = self.map(x, y);
        self.raster.draw_quad(self.last, self.map(x1, y1), end);
        self.last = end;
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let end = self.map(x, y);
        self.raster
            .draw_cubic(self.last, self.map(x1, y1), self.map(x2, y2), end);
        self.last = end;
    }
    fn close(&mut self) {
        self.raster.draw_line(self.last, self.first);
        self.last = self.first;
    }
}
impl Atlas {
    /// An empty one for the same presenter.
    fn begin_anew(&mut self) {
        *self = Self {
            room: self.room,
            ..Self::default()
        };
    }

    /// Whether a mask of so many bytes fits behind what is kept. One that does not is left out of the frame, which is
    /// drawn without it: what somebody else sends to be shown must not cost the window its renderer.
    fn has_room(&mut self, len: usize) -> bool {
        self.has_room_behind(self.cursor.used, len)
    }
    fn has_room_behind(&mut self, end: usize, len: usize) -> bool {
        let fits = self.room.is_none_or(|room| len <= room.saturating_sub(end));
        if !fits {
            let (count, least) = self.lacking;
            self.lacking = (count + 1, if count == 0 { len } else { least.min(len) });
        }
        fits
    }

    /// Where the pixels of a picture or a mask are, which are put here the first time they are asked for. `None` if
    /// there is no room for them.
    fn image(&mut self, id: usize, bytes: &[u8]) -> Option<u32> {
        if let Some(offset) = self.images.get(&id) {
            return Some(*offset);
        }
        let offset = self
            .has_room(bytes.len())
            .then(|| append(&mut self.pixels, &mut self.cursor, bytes))?;
        self.images.insert(id, offset);
        Some(offset)
    }

    /// The glyph at `px` physical pixels, drawn the first time it is asked for: in its colours if the face has any for
    /// it, else its outline. One there is no room for is empty, and asked for again by the next frame.
    fn glyph(&mut self, face: &Face, index: u16, px: f32, ink: u32) -> Glyph {
        let key = (face.data.id(), face.weight, face.slant, index, px.to_bits());
        if let Some(glyph) = self.glyphs.get(&key)
            && !glyph.inked
        {
            return *glyph;
        }
        if let Some(glyph) = self.inked.get(&(key, ink)) {
            return *glyph;
        }
        let (lacking, _) = self.lacking;
        if lacking > 0 && self.refused.contains(&key) {
            self.lacking.0 += 1;
            return Glyph::default();
        }
        let glyph = self
            .picture(face, index, px, ink)
            .unwrap_or_else(|| self.outline(face, index, px));
        if self.lacking.0 != lacking {
            self.refused.insert(key);
            return glyph;
        }
        self.glyphs.insert(key, glyph);
        if glyph.inked {
            self.inked.insert((key, ink), glyph);
        }
        glyph
    }
    #[cold]
    fn picture(&mut self, face: &Face, index: u16, px: f32, ink: u32) -> Option<Glyph> {
        // To paint it takes far longer than to know how large it is.
        let (width, height) = face.picture_size(index, px)?;
        if !self.has_room((width * height * 4) as usize) {
            return Some(Glyph::default());
        }
        #[cfg(test)]
        {
            self.painted += 1;
        }
        let picture = face.picture(index, px, ink)?;
        Some(Glyph {
            offset: append(&mut self.pixels, &mut self.cursor, &picture.rgba),
            width: picture.width,
            height: picture.height,
            left: picture.left,
            top: picture.top,
            picture: true,
            inked: picture.inked,
        })
    }
    fn outline(&mut self, face: &Face, index: u16, px: f32) -> Glyph {
        let empty = Glyph::default();
        let Some(bounds) = face.mask(index, px) else {
            return empty;
        };
        let Some(outline) = face.data.font.outline_glyphs().get(index.into()) else {
            return empty;
        };
        let typeface::Mask {
            left,
            top,
            width,
            height,
            scale,
        } = bounds;
        if !self.has_room((width * height) as usize) {
            return empty;
        }
        let mut pen = Pen {
            raster: Rasterizer::new(width as usize, height as usize),
            scale,
            slope: face.slant.slope(),
            origin: point(left as f32, top as f32),
            first: point(0., 0.),
            last: point(0., 0.),
        };
        if outline
            .draw(&DrawOptions::new(), DrawMemory::Scratch, &mut pen)
            .is_err()
        {
            return empty;
        }
        let offset = reserve(
            &mut self.pixels,
            &mut self.cursor,
            (width * height) as usize,
        );
        let mask = &mut self.pixels[offset..self.cursor.used];
        pen.raster
            .for_each_pixel(|i, coverage| mask[i] = (coverage * 255.).round() as u8);
        Glyph {
            offset: offset as u32,
            width,
            height,
            left,
            top,
            ..empty
        }
    }
    #[cfg(any(test, feature = "_gpu"))]
    pub(crate) fn rows(&self) -> u32 {
        (self.pixels.len() / ATLAS_WIDTH) as u32
    }

    #[cfg(not(target_os = "android"))]
    fn still(&self) -> Self {
        Self {
            pixels: self.pixels.clone(),
            cursor: self.cursor,
            ..Self::default()
        }
    }

    // Each GPU tracks its own cursor. Recreating a surface or switching rasters
    // must not assume a previous texture still contains the cached glyphs.
    pub(crate) fn changes(&self, uploaded: &mut AtlasCursor) -> Option<(u32, &[u8])> {
        if *uploaded == self.cursor {
            return None;
        }
        // A changed suffix can start in the last (partial) permanent row.
        // A skipped frame may also have appended permanent bytes since then.
        let first = if uploaded.generation == self.cursor.generation {
            uploaded.used / ATLAS_WIDTH
        } else {
            0
        };
        *uploaded = self.cursor;
        let pixels = &self.pixels[first * ATLAS_WIDTH..];
        (!pixels.is_empty()).then_some((first as u32, pixels))
    }
}

// The vertex format in gpu.rs consumes this exact layout. Bounds are clipped,
// but corner distances and glyph coordinates always use the original rect.
#[repr(C)]
#[derive(Copy, Clone, Default, PartialEq)]
#[cfg_attr(feature = "_gpu", derive(bytemuck::Pod, bytemuck::Zeroable))]
pub(crate) struct Instance {
    bounds: [f32; 4],
    rect: [f32; 4],
    color: u32,
    radius: f32,
    mask: [u32; 2], // byte offset and stride; zero stride means a solid quad
}

/// Work performed by one [`Raster::prepare`] call, not cumulative totals.
#[derive(Clone, Copy, Debug, Default)]
pub struct PrepareStats {
    /// Text runs for which preparation rebuilt the drawing instructions. One that is given as [`Glyphs`](crate::Glyphs)
    /// counts as a text run here and below.
    pub labels_built: usize,
    /// Text runs whose existing instructions could be reused.
    pub labels_reused: usize,
    /// Rebuilt text runs whose glyphs were already laid out: only their place, colour or clip was new.
    pub labels_placed: usize,
    /// New glyph cache entries added during preparation, not the number of characters drawn.
    pub glyphs_rasterized: usize,
    /// Merged coverage masks computed this frame, excluding reused masks.
    pub goos_rasterized: usize,
    /// Visible gradient rectangles prepared for all presenters.
    pub gradients: usize,
    /// Visible outer and inset shadows prepared for all presenters.
    pub shadows: usize,
    /// Visible groups using a rounded clip.
    pub rounded_clips: usize,
    /// Nonidentity mappings entered during preparation, including nested groups.
    pub transform_maps: usize,
    /// Visible backdrop reads in paint order.
    pub backdrop_blurs: usize,
    /// Sum of full one-dimensional Gaussian kernel widths, before symmetry packing.
    pub blur_taps: usize,
    /// Effect parameter bytes to upload after the previous frame.
    pub paint_bytes: usize,
    /// Atlas bytes to upload on a device that has the preceding frame.
    pub atlas_bytes: usize,
    /// Changed instance bytes, including small coalesced gaps.
    pub instance_bytes: usize,
}

/// Whether something had much more room at its place in the paint order than what stands there now needs. The room is
/// given back then: a frame may have very many places, and a large piece another one of them each time.
fn outgrown(room: usize, needs: usize) -> bool {
    room > needs.saturating_mul(2).max(256)
}

#[derive(PartialEq, Default)]
struct TextKey {
    x: f32,
    y: f32,
    px: f32,
    bold: bool,
    face: usize,
    ligatures: bool,
    weight: u16,
    slant: f32,
    color: u32,
    clip: [f32; 4],
}

#[derive(Default)]
struct TextRun {
    key: TextKey,
    text: String,
    /// The identity of the masks it is made of, if it is no text. Its key has a size of zero then, which no text has.
    masks: usize,
    start: usize,
    end: usize,
}

/// Prepares a scene for rendering and retains its atlas and text runs between frames.
/// Keep this value across frames to reuse work; it does not retain the application model.
#[derive(Default)]
pub struct Raster {
    pub(crate) instances: Vec<Instance>,
    pub(crate) atlas: Atlas,
    pub(crate) paints: paint::PaintTable,
    /// Live surfaces of this frame in paint order, each with the instance that draws it.
    pub(crate) surfaces: Vec<(usize, Surface)>,
    /// The atlas what is kept here points into. The windows of a run have one atlas in turn (D-0050), and another
    /// raster may have begun it anew.
    generation: usize,
    reductions: sampling::Cache,
    runs: Vec<TextRun>,
    lines: lines::Lines,
    goos: goo::Cache,
    fallbacks: Vec<usize>,
    font_provider: Option<usize>,
    used: usize,
    dirty: Vec<std::ops::Range<usize>>,
    previous_frame: usize,
    pub(crate) frame: usize,
    stats: PrepareStats,
    pub(crate) damage: Regions,
    /// Corner radii of the window's outline in physical pixels, when the frame asked for a cut.
    pub(crate) outline: Option<[f32; 4]>,
    /// The colour of every pixel no instance covers, `0x00RRGGBB`.
    pub(crate) backdrop: u32,
    /// Pass boundaries in paint order. Each refers to a nondrawing instance.
    pub(crate) layers: Vec<(usize, Boundary)>,
    kernel: Vec<f32>,
    open: Vec<OpenLayer>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Boundary {
    Start,
    End,
    Blur,
}

struct OpenLayer {
    slot: usize,
    before: Option<Instance>,
    mark: usize,
    mask: u32,
    changed: bool,
}

// Match the scene's point operation order. Folding translation into the
// local origin can move an edge across a half pixel before snapping.
#[derive(Default, Copy, Clone, PartialEq)]
struct Projection {
    map: crate::Transform,
    device: f32,
    /// The whole physical pixel of the scene that is the first one of the surface. It is taken off before
    /// rounding, which rounds away from zero: a surface left of the scene's corner or above it is measured from
    /// its own, and moving one by whole pixels changes none of them.
    origin: (f32, f32),
}
impl Projection {
    fn density(self) -> f32 {
        self.device * self.map.scale
    }
}
fn edges(rect: Rect, projection: Projection) -> [f32; 4] {
    let rect = projection.map.rect(rect);
    let (left, top) = projection.origin;
    let across = |v: f32| (v * projection.device - left).round();
    let down = |v: f32| (v * projection.device - top).round();
    [
        across(rect.x),
        down(rect.y),
        across(rect.x + rect.w),
        down(rect.y + rect.h),
    ]
}

/// Neighbouring glyphs that differ from the last frame: the first slot, and the pixels they left and took.
#[derive(Default)]
struct Stretch {
    from: Option<usize>,
    old: [f32; 4],
    new: [f32; 4],
}

impl Raster {
    /// Start with an empty atlas and no prepared drawing instructions.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of prepared instance slots, including any empty slots retained for reuse.
    pub fn instance_count(&self) -> usize {
        self.instances.len()
    }

    /// Counters for the latest preparation, all zero before the first call.
    pub fn stats(&self) -> PrepareStats {
        self.stats
    }
    /// The latest frame as a device reads it, for another thread. Nothing can be prepared from it.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn still(&self) -> Self {
        Self {
            instances: self.instances.clone(),
            atlas: self.atlas.still(),
            paints: self.paints.clone(),
            surfaces: self.surfaces.clone(),
            frame: self.frame,
            stats: self.stats,
            outline: self.outline,
            backdrop: self.backdrop,
            layers: self.layers.clone(),
            ..Self::default()
        }
    }
    #[cfg(feature = "_gpu")]
    pub(crate) fn solid_only(&self) -> bool {
        !self.instances.is_empty()
            && self.runs.is_empty()
            && self
                .instances
                .iter()
                .all(|i| i.radius == 0. && i.mask[1] == 0 && i.color >> 24 == 0)
    }

    // Each device owns its last uploaded frame. A skipped frame, new buffer
    // or another Raster cannot consume deltas from an unrelated base.
    #[cfg(any(test, feature = "_gpu"))]
    pub(crate) fn visit_uploads(&self, base: usize, mut write: impl FnMut(std::ops::Range<usize>)) {
        if self.instances.is_empty() || base == self.frame {
            return;
        }
        if base == 0 || base != self.previous_frame {
            write(0..self.instances.len());
            return;
        }
        for range in &self.dirty {
            write(range.clone());
        }
    }

    fn emit(&mut self, instance: Instance) {
        let index = self.used;
        self.used += 1;
        if let Some(old) = self.instances.get_mut(index) {
            if old.color == instance.color && *old == instance {
                return;
            }
            if old.bounds != instance.bounds {
                self.damage.include(old.bounds);
            }
            *old = instance;
        } else {
            self.instances.push(instance);
        }
        self.damage.include(instance.bounds);
        Self::mark_upload(&mut self.dirty, index..index + 1);
    }

    /// Put `instance` in a slot that was passed over when it was reached, `before` being what the last frame
    /// had there: the start of a layer, known only once the layer is closed.
    fn place(&mut self, slot: usize, before: Option<Instance>, instance: Instance) {
        if before.is_some_and(|old| old == instance) {
            return;
        }
        if let Some(old) = before {
            self.damage.include(old.bounds);
        }
        self.instances[slot] = instance;
        self.damage.include(instance.bounds);
        Self::mark_upload(&mut self.dirty, slot..slot + 1);
    }

    /// Commit the group's true extent after all its content has been prepared.
    fn close_layer(&mut self, layer: OpenLayer, shown: u32) {
        let OpenLayer {
            slot,
            before,
            mark,
            mask,
            changed,
        } = layer;
        let bounds = self.instances[slot + 1..self.used]
            .iter()
            .map(|item| item.bounds)
            .filter(|[left, top, right, bottom]| left < right && top < bottom)
            .reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            });
        match bounds.filter(|_| shown < 255 || mask > 1) {
            Some(bounds) => {
                self.stats.rounded_clips += usize::from(mask > 1);
                if changed {
                    self.damage.include(bounds);
                }
                let start = Instance {
                    bounds,
                    rect: bounds,
                    color: (255 - shown) << 24,
                    radius: 0.,
                    mask: [0, LAYER],
                };
                self.place(slot, before, start);
                self.layers.push((self.used, Boundary::End));
                self.emit(Instance {
                    mask: [mask, LAYER],
                    ..start
                });
            }
            None => {
                self.place(slot, before, Instance::default());
                self.layers.remove(mark);
            }
        }
    }

    fn mark_upload(dirty: &mut Vec<std::ops::Range<usize>>, slots: std::ops::Range<usize>) {
        // Bound driver calls even if alternate glyphs change independently.
        // A mask relocation can arrive out of order after the last emit.
        let coalesce = dirty.len() >= 8;
        if let Some(last) = dirty.last_mut()
            && (coalesce || (slots.start <= last.end + 4 && slots.end + 4 >= last.start))
        {
            last.start = last.start.min(slots.start);
            last.end = last.end.max(slots.end);
        } else {
            dirty.push(slots);
        }
    }

    /// Emit laid-out glyphs, telling the damage and the upload once for each stretch of changed ones.
    fn emit_glyphs(
        &mut self,
        glyphs: &[lines::Placed],
        (left, top): (f32, f32),
        clip: [f32; 4],
        color: u32,
    ) {
        let color = color & 0x00ff_ffff;
        let mut stretch = Stretch::default();
        for glyph in glyphs {
            let (x, y) = (left + glyph.left, top + glyph.top);
            let rect = [x, y, x + glyph.width as f32, y + glyph.height as f32];
            let Some(bounds) = paint::clipped(rect, clip) else {
                continue;
            };
            // An image keeps its height where a rounded rectangle has its radius.
            let instance = if glyph.picture {
                Instance {
                    bounds,
                    rect,
                    color: 0,
                    radius: glyph.height as f32,
                    mask: [glyph.offset, RGBA | glyph.width],
                }
            } else {
                Instance {
                    bounds,
                    rect,
                    color,
                    radius: 0.,
                    mask: [glyph.offset, glyph.width],
                }
            };
            let slot = self.used;
            self.used += 1;
            if let Some(old) = self.instances.get_mut(slot) {
                if *old == instance {
                    self.settle(&mut stretch, slot);
                    continue;
                }
                if old.bounds != bounds {
                    self.damage.grow(&mut stretch.old, old.bounds);
                }
                *old = instance;
            } else {
                self.instances.push(instance);
            }
            self.damage.grow(&mut stretch.new, bounds);
            stretch.from.get_or_insert(slot);
        }
        self.settle(&mut stretch, self.used);
    }

    /// Ends run `index` of the frame, which is this text and whose glyphs begin at the slot `start`.
    fn end_run(&mut self, index: usize, start: usize, key: TextKey, text: &str) -> &mut TextRun {
        // Keep the following labels at their original offsets on a
        // small deletion. Zero-area triangles clear the old slots in
        // the GPU buffer without drawing or keeping atlas references.
        let slack = (self.used - start).div_ceil(8).min(8);
        if let Some(run) = self.runs.get(index)
            && run.start == start
            && run.key == key
            && run.end > self.used
            && run.end - self.used <= slack
        {
            let end = run.end;
            while self.used < end {
                self.emit(Instance::default());
            }
        }
        if index == self.runs.len() {
            self.runs.push(TextRun::default());
        }
        let run = &mut self.runs[index];
        run.start = start;
        run.end = self.used;
        run.key = key;
        if outgrown(run.text.capacity(), text.len()) {
            run.text = String::new();
        }
        run.text.clear();
        run.text.push_str(text);
        run
    }

    fn settle(&mut self, stretch: &mut Stretch, end: usize) {
        let Stretch { from, old, new } = std::mem::take(stretch);
        if let Some(from) = from {
            self.damage.include(old);
            self.damage.include(new);
            Self::mark_upload(&mut self.dirty, from..end);
        }
    }

    fn push(&mut self, rect: [f32; 4], clip: [f32; 4], color: u32, radius: f32, mask: [u32; 2]) {
        self.push_veiled(rect, clip, color & 0x00ff_ffff, radius, mask);
    }

    // The byte above the colour is how much of what is under the instance stays
    // visible, so zero is an opaque instance and an empty slot stays all zero.
    fn push_veiled(
        &mut self,
        rect: [f32; 4],
        clip: [f32; 4],
        color: u32,
        radius: f32,
        mask: [u32; 2],
    ) {
        if let Some(bounds) = paint::clipped(rect, clip) {
            self.emit(Instance {
                bounds,
                rect,
                color,
                radius,
                mask,
            });
        }
    }

    /// Prepare the scene in paint order, replacing the previous frame. Pass physical
    /// pixels per logical scene pixel, including system scale and application zoom.
    /// A nonpositive or non-finite scale clears the prepared instances.
    pub fn prepare<A>(&mut self, scene: &Scene<A>, scale: f32) {
        self.atlas.room = None;
        self.prepare_at(scene, scale, (0, 0));
    }

    /// Prepares `scene` for a presenter whose texture has room for so many rows of the atlas.
    ///
    /// The atlas keeps what earlier frames drew, up to twice what one of them needed, and ever new pictures can fill
    /// the texture before that. A frame that lacks something for want of room is prepared once more, with nothing in
    /// the atlas but what it uses itself, if that makes room for any of it. What does not fit then is left out.
    pub(crate) fn prepare_within<A>(&mut self, scene: &Scene<A>, scale: f32, rows: u32) {
        self.atlas.room = Some((rows as usize).saturating_mul(ATLAS_WIDTH));
        self.prepare_at(scene, scale, (0, 0));
        let (lacking, least) = self.atlas.lacking;
        if lacking > 0 && self.idle() >= least {
            self.atlas.begin_anew();
            self.prepare_at(scene, scale, (0, 0));
        }
    }

    /// Bytes the atlas keeps that the prepared frame does not draw from.
    fn idle(&self) -> usize {
        const OTHERS: u32 = SURFACE | LAYER | paint::RAMP | paint::SHADOW;
        let kept = self.atlas.cursor.used;
        let mask = |item: &Instance| {
            let [offset, stride] = item.mask;
            let [_, top, _, bottom] = item.rect;
            // An image keeps its height where a rounded rectangle has its radius.
            let (height, bytes) = match stride & RGBA {
                0 => (bottom - top, 1),
                _ => (item.radius, 4),
            };
            let len = (stride & !RGBA) as usize * height as usize * bytes;
            let drawn = stride & OTHERS == 0 && len > 0 && (offset as usize) < kept;
            drawn.then_some((offset, len))
        };
        let mut drawn: Vec<_> = self.instances.iter().filter_map(mask).collect();
        drawn.sort_unstable();
        drawn.dedup();
        kept.saturating_sub(drawn.into_iter().map(|(_, len)| len).sum())
    }

    /// Prepares `scene` for a surface whose first pixel is the scene's physical pixel `origin`.
    pub(crate) fn prepare_at<A>(&mut self, scene: &Scene<A>, scale: f32, origin: (i32, i32)) {
        static FRAME: AtomicUsize = AtomicUsize::new(1);
        self.previous_frame = self.frame;
        self.frame = FRAME.fetch_add(1, Ordering::Relaxed);
        self.used = 0;
        self.paints.used = 0;
        self.atlas.lacking = (0, 0);
        self.atlas.refused.clear();
        self.stats = PrepareStats::default();
        self.damage = Regions::default();
        self.dirty.clear();
        let mut surfaces = 0;
        self.reductions.set_limit(scene.sampling_cache_bytes);
        self.layers.clear();
        if !scale.is_finite() || scale <= 0.0 {
            self.damage = Regions::FULL;
            self.instances.clear();
            self.surfaces.clear();
            self.paints.data.clear();
            self.runs.clear();
            self.lines.clear();
            self.pack_goos(0);
            return;
        }
        // Reclaim stale sizes between frames, never while an instance points
        // into the atlas. Leave room for scenes with a large live working set.
        if self.atlas.cursor.used > self.atlas.budget.max(2 * 1024 * 1024) {
            self.atlas.begin_anew();
        }
        let anew = self.generation != 0 && self.generation != self.atlas.cursor.generation;
        let outline = scene.window_outline_radii();
        let outline = outline.map(|radii| radii.0.map(|radius| radius * scale));
        // The corners are no primitive: a changed outline repaints the frame so that no stale cut is presented.
        let backdrop = scene.window_backdrop_color();
        let outline_changed = std::mem::replace(&mut self.outline, outline) != outline;
        let backdrop_changed = std::mem::replace(&mut self.backdrop, backdrop) != backdrop;
        if anew || outline_changed || backdrop_changed {
            self.damage = Regions::FULL;
        }
        if anew {
            self.runs.clear();
            self.lines.clear();
        }
        // Runs bake fallback glyphs in; a different list or provider invalidates them.
        let provider = scene.font_provider.as_ref();
        let provider_id = provider.map(crate::FontProvider::id);
        let fallbacks = scene.fallback_fonts.iter().map(|face| face.id());
        if self.font_provider != provider_id
            || !self.fallbacks.iter().copied().eq(fallbacks.clone())
        {
            self.font_provider = provider_id;
            self.fallbacks.clear();
            self.fallbacks.extend(fallbacks);
            self.runs.clear();
            self.lines.clear();
        }
        let fonts = Fallbacks::new(&scene.fallback_fonts, provider);
        let old_glyphs = self.atlas.glyphs.len();
        let mut old_atlas = self.atlas.cursor;
        let mut label = 0;
        let mut goo = 0;
        // The layers still open: the slot kept for the start, what it held, and its place in `layers`.
        let mut open = std::mem::take(&mut self.open);
        let mut projection = Projection {
            map: crate::Transform::default(),
            device: scale,
            origin: (origin.0 as f32, origin.1 as f32),
        };
        for primitive in &scene.primitives {
            let scale = projection.density();
            match *primitive {
                Primitive::BackdropBlur { bounds, blur } => {
                    self.prepare_blur(bounds, blur, projection)
                }
                Primitive::Transform(map) => {
                    if map.inverse().is_some() {
                        projection.map = map;
                        self.stats.transform_maps +=
                            usize::from(map != crate::Transform::default());
                    }
                }
                Primitive::LayerStart | Primitive::RoundedStart { .. } => {
                    let slot = self.used;
                    let before = self.instances.get(slot).copied();
                    if before.is_none() {
                        self.instances.push(Instance::default());
                    }
                    self.used += 1;
                    let (mask, changed) =
                        if let Primitive::RoundedStart { rect, radii } = *primitive {
                            let parent = open
                                .iter()
                                .rev()
                                .map(|l| l.mask)
                                .find(|m| *m > 1)
                                .unwrap_or(1);
                            self.paints.round_clip(rect, radii, projection, parent)
                        } else {
                            (1, false)
                        };
                    if changed {
                        self.paints.version = self.frame;
                    }
                    open.push(OpenLayer {
                        slot,
                        before,
                        mark: self.layers.len(),
                        mask,
                        changed,
                    });
                    self.layers.push((slot, Boundary::Start));
                }
                Primitive::LayerEnd { opacity } => {
                    if let Some(layer) = open.pop() {
                        self.close_layer(layer, (opacity.clamp(0., 1.) * 255.).round() as u32);
                    }
                }
                Primitive::Goo {
                    rect,
                    clip,
                    color,
                    soft,
                    halo,
                    ref range,
                } => {
                    if let Some(shapes) = scene.goo_shapes.get(range.clone())
                        && let Some(key) = goo::Key::new(rect, clip, soft, halo, projection)
                        && !shapes.is_empty()
                    {
                        self.prepare_goo(goo, key, shapes, clip, color);
                        goo += 1;
                    }
                }
                Primitive::Image {
                    rect,
                    clip,
                    ref image,
                } => self.prepare_image(
                    sampling::Source::Picture(image),
                    edges(rect, projection),
                    edges(clip, projection),
                    &mut surfaces,
                ),
                Primitive::Surface {
                    rect,
                    clip,
                    ref surface,
                } => self.prepare_image(
                    sampling::Source::Surface(surface),
                    edges(rect, projection),
                    edges(clip, projection),
                    &mut surfaces,
                ),
                Primitive::Shape {
                    rect,
                    clip,
                    ref shape,
                    color,
                } => {
                    // Whole pixels: the mask is drawn once for this size and placed without resampling.
                    let [x0, y0, x1, y1] = edges(rect, projection);
                    let (x, y) = (x0.round(), y0.round());
                    let (w, h) = ((x1 - x0).round() as u32, (y1 - y0).round() as u32);
                    if !typeface::mask_fits(w, h) {
                        continue;
                    }
                    let atlas = &mut self.atlas;
                    let key = (shape.id(), w, h);
                    let offset = match atlas.shapes.get(&key).copied() {
                        Some(offset) => offset,
                        None if !atlas.has_room((w * h) as usize) => continue,
                        None => {
                            let offset = xen_draw::coverage(shape, w, h)
                                .map(|mask| append(&mut atlas.pixels, &mut atlas.cursor, &mask));
                            atlas.shapes.insert(key, offset);
                            offset
                        }
                    };
                    if let Some(offset) = offset {
                        self.push(
                            [x, y, x + w as f32, y + h as f32],
                            edges(clip, projection),
                            color,
                            0.,
                            [offset, w],
                        );
                    }
                }
                Primitive::Gradient {
                    rect,
                    clip,
                    radii,
                    geometry,
                    ref stops,
                    opacity,
                } => {
                    if let Some(stops) = scene.gradient_stops.get(stops.clone()) {
                        self.prepare_gradient(
                            rect,
                            clip,
                            radii,
                            crate::Gradient { geometry, stops },
                            opacity,
                            projection,
                        );
                    }
                }
                Primitive::Shadow {
                    rect,
                    clip,
                    radii,
                    shadow,
                } => {
                    self.prepare_shadow(rect, clip, radii, shadow, projection);
                }
                Primitive::Quad {
                    rect,
                    radii,
                    color,
                    opacity,
                    clip,
                } => {
                    let rect = edges(rect, projection);
                    let [l, t, r, b] = rect;
                    let scaled = paint::scaled_radii(radii, scale, rect);
                    let shown = (opacity.clamp(0., 1.) * 255.).round() as u32;
                    if shown == 0 {
                        continue;
                    }
                    let color = (color & 0x00ff_ffff) | ((255 - shown) << 24);
                    let [x0, y0, x1, y1] = edges(clip, projection);
                    if scaled == [scaled[0]; 4] {
                        self.push_veiled(rect, [x0, y0, x1, y1], color, scaled[0], [0; 2]);
                    } else {
                        // Split only after rounding. Keep the original rectangle for the
                        // coverage calculation on software and both GPU backends.
                        let x = ((l + r) * 0.5).round();
                        let y = ((t + b) * 0.5).round();
                        let clips = [
                            [x0, y0, x1.min(x), y1.min(y)],
                            [x0.max(x), y0, x1, y1.min(y)],
                            [x0.max(x), y0.max(y), x1, y1],
                            [x0, y0.max(y), x1.min(x), y1],
                        ];
                        for (clip, radius) in clips.into_iter().zip(scaled) {
                            self.push_veiled(rect, clip, color, radius, [0; 2]);
                        }
                    }
                }
                Primitive::Text {
                    x,
                    y,
                    size,
                    bold,
                    ref typeface,
                    ligatures,
                    weight,
                    slant,
                    ref range,
                    color,
                    clip,
                } => {
                    let Some(text) = scene.text.get(range.clone()) else {
                        continue;
                    };
                    let px = size * scale;
                    if !px.is_finite() || px <= 0.0 || px > 4096.0 {
                        continue;
                    }
                    // Raw primitives need the same canonical angle as Typeface;
                    // NaN must not defeat equality in a previously prepared run.
                    let slant = if typeface.is_some() {
                        Slant::angle(slant)
                    } else {
                        0.
                    };
                    let clip = edges(clip, projection);
                    let (x, y) = projection.map.point((x, y));
                    let (left, top) = projection.origin;
                    let (x, y) = (x * projection.device - left, y * projection.device - top);
                    let key = TextKey {
                        face: typeface.as_ref().map_or(bold as usize, |f| f.id()),
                        ligatures,
                        weight,
                        slant,
                        x,
                        y,
                        px,
                        bold,
                        color,
                        clip,
                    };
                    let index = label;
                    label += 1;
                    if let Some(run) = self.runs.get(index)
                        && run.start == self.used
                        && run.key == key
                        && run.text == text
                    {
                        self.used = run.end;
                        self.stats.labels_reused += 1;
                        continue;
                    }
                    self.stats.labels_built += 1;
                    let start = self.used;
                    let (lacking, _) = self.atlas.lacking;
                    let mut pending = false;
                    // Laid out from the whole pixel it starts in, a text that moves by whole pixels is the same.
                    let (left, top) = (x.floor(), y.floor());
                    let style = lines::Style {
                        face: key.face,
                        bold,
                        ligatures,
                        weight,
                        slant: slant.to_bits(),
                        px: px.to_bits(),
                        fraction: [(x - left).to_bits(), (y - top).to_bits()],
                    };
                    let live = self.instances.len();
                    let line_key = lines::Lines::key(&style, text);
                    let laid = self.lines.find(line_key, &style, text, live);
                    if let Some(laid) = &laid {
                        self.stats.labels_placed += 1;
                        self.emit_glyphs(&laid.glyphs, (left, top), clip, color);
                    } else {
                        let mut placed = std::mem::take(&mut self.lines.scratch);
                        placed.clear();
                        // A text cut at the clip is laid out in part, for this clip only.
                        let mut whole = true;
                        if let Some(face) = typeface {
                            let Some(font) = Face::open(face, weight, slant) else {
                                self.lines.scratch = placed;
                                label -= 1;
                                continue;
                            };
                            let styled = (slant != 0.)
                                .then(|| Fallbacks::styled(&scene.fallback_fonts, provider, slant));
                            let selected = styled.as_ref().unwrap_or(&fonts);
                            let resolved = font.slant;
                            let factor = px / font.metrics.units;
                            let step = font.metrics.line * factor;
                            let mut baseline = y - top + font.metrics.ascent * factor;
                            for line in text.lines() {
                                let mut pen = x - left;
                                typeface::shape(
                                    &font.data,
                                    weight,
                                    resolved,
                                    line,
                                    px,
                                    ligatures,
                                    Some(selected),
                                    |drawn| {
                                        let face = drawn.other.unwrap_or(&font);
                                        let glyph = self.atlas.glyph(face, drawn.index, px, color);
                                        // Colours that follow the ink are no part of a layout.
                                        whole &= !glyph.inked;
                                        glyph.place(
                                            pen + drawn.dx,
                                            baseline + drawn.dy,
                                            &mut placed,
                                        );
                                        pen += drawn.advance;
                                    },
                                );
                                baseline += step;
                            }
                            pending = selected.pending.replace(false);
                        } else if let Some(font) = Simple::new(bold, px, &fonts) {
                            let (ascent, step) = font.metrics();
                            let mut baseline = y - top + ascent;
                            for line in text.lines() {
                                let mut keep = true;
                                let ended = font.walk(
                                    line,
                                    &fonts,
                                    x - left,
                                    clip[2] - left + px * 2.0,
                                    |font, pen, drawn| {
                                        let face = drawn.other.unwrap_or(font.font);
                                        let glyph = self.atlas.glyph(face, drawn.index, px, color);
                                        keep &= !glyph.inked;
                                        glyph.place(
                                            pen + drawn.dx,
                                            baseline + drawn.dy,
                                            &mut placed,
                                        );
                                    },
                                );
                                whole &= ended && keep;
                                baseline += step;
                            }
                            pending = fonts.pending.replace(false);
                        } else {
                            #[cfg(not(feature = "bundled-font"))]
                            typeface::missing_font();
                        }
                        // A letter there was no room for is asked for again, as one that is looked for still is.
                        pending |= self.atlas.lacking.0 != lacking;
                        self.emit_glyphs(&placed, (left, top), clip, color);
                        self.lines.scratch = placed;
                        if whole && !pending {
                            self.lines.keep(line_key, style, text, live);
                        }
                    }
                    // A provisional missing glyph must not become the next frame's answer.
                    self.end_run(index, start, key, if pending { "" } else { text });
                }
                Primitive::Glyphs {
                    x,
                    y,
                    ref glyphs,
                    color,
                    clip,
                } => {
                    let clip = edges(clip, projection);
                    let (x, y) = projection.map.point((x, y));
                    let (left, top) = projection.origin;
                    let (x, y) = (x * projection.device - left, y * projection.device - top);
                    // As a text puts its letters on whole pixels.
                    let at = ((x + 0.5).floor(), (y + 0.5).floor());
                    if !at.0.is_nan() && !at.1.is_nan() {
                        self.prepare_glyphs(label, glyphs, at, clip, color);
                        label += 1;
                    }
                }
            }
        }
        // A start without an end is no layer: only a scene built by hand has one.
        while let Some(layer) = open.pop() {
            self.close_layer(layer, 255);
        }
        self.open = open;
        self.runs.truncate(label);
        self.surfaces.truncate(surfaces);
        self.paints.data.truncate(self.paints.used);
        if self.paints.version == self.frame {
            self.stats.paint_bytes = std::mem::size_of_val(self.paints.data.as_slice());
        }
        self.pack_goos(goo);
        for removed in &self.instances[self.used..] {
            self.damage.include(removed.bounds);
        }
        self.instances.truncate(self.used);
        self.damage = self.replay_regions(self.damage, u32::MAX, u32::MAX);
        self.stats.glyphs_rasterized = self.atlas.glyphs.len() - old_glyphs;
        self.stats.atlas_bytes = self
            .atlas
            .changes(&mut old_atlas)
            .map_or(0, |(_, pixels)| pixels.len());
        self.stats.instance_bytes = self
            .dirty
            .iter()
            .map(|range| range.len() * size_of::<Instance>())
            .sum();
        // Every raster that draws into an atlas begun anew adds what it has in use.
        if anew {
            let in_use = self.atlas.cursor.used.saturating_mul(2);
            self.atlas.budget = self.atlas.budget.max(in_use);
        }
        self.generation = self.atlas.cursor.generation;
    }

    /// Draw into a row-major 0x00RRGGBB window buffer.
    /// Use physical pixel dimensions and a slice of at least `width * height` entries
    /// for a nonempty image; a shorter buffer panics. The first pixel is at the top left.
    pub fn software(&self, pixels: &mut [u32], width: u32, height: u32) {
        self.software_region(pixels, width, height, Damage([0, 0, width, height]));
    }

    pub(crate) fn software_regions(
        &self,
        pixels: &mut [u32],
        width: u32,
        height: u32,
        regions: Regions,
    ) {
        for region in regions.0 {
            self.software_region(pixels, width, height, region);
        }
    }

    /// Make the rasterized regions of a window buffer whose top byte is alpha presentable: opaque everywhere,
    /// and outside the outline the frame asked for, clear. Pixels are premultiplied `0xAARRGGBB`.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn cut(&self, pixels: &mut [u32], width: u32, height: u32, regions: Regions) {
        let radii = self.outline.unwrap_or_default();
        for region in regions.0 {
            cut_corners(pixels, width, height, region, radii);
        }
    }

    fn software_region(&self, pixels: &mut [u32], width: u32, height: u32, region: Damage) {
        let [x, y, right_edge, bottom_edge] = region.0.map(|v| v as usize);
        if x >= right_edge || y >= bottom_edge {
            return;
        }
        let (w, h) = (width as usize, height as usize);
        assert!(pixels.len() / w >= h, "window buffer is too small");
        let pixels = &mut pixels[..w * h];
        let covered = self.instances.first().is_some_and(|item| {
            let [l, t, r, b] = item.bounds;
            item.mask[1] == 0
                && item.radius == 0.0
                && item.color >> 24 == 0
                && l == 0.0
                && t == 0.0
                && r >= width as f32
                && b >= height as f32
        });
        if !covered {
            for row in y..bottom_edge {
                pixels[row * w + x..row * w + right_edge].fill(self.backdrop);
            }
        }
        // What was under each open layer, kept while the layer is painted over it: the pixels of its part of
        // this region, and where they start in `under`.
        let mut under = UNDER.take();
        let mut open = OPEN.take();
        for (slot, item) in self.instances.iter().enumerate() {
            let [left, top, right, bottom] = item.bounds.map(|v| v as usize);
            // Of what lies outside of the region nothing is left, not even rows: one of them would begin behind the
            // end of the buffer.
            let left = left.clamp(x, right_edge);
            let top = top.clamp(y, bottom_edge);
            let right = right.min(right_edge).max(left);
            let bottom = if left < right {
                bottom.min(bottom_edge).max(top)
            } else {
                top
            };
            let [offset, stride] = item.mask.map(|v| v as usize);
            if stride & LAYER as usize != 0 {
                if offset == 0 {
                    open.push(([left, top, right, bottom], under.len()));
                    for row in top..bottom {
                        under.extend_from_slice(&pixels[row * w + left..row * w + right]);
                    }
                } else if let Some(([left, top, right, bottom], start)) = open.pop() {
                    // Painted at full strength over what was there, the layer is now mixed with it.
                    let shown = 255 - (item.color >> 24) as u8;
                    for row in top..bottom {
                        let begin = start + (row - top) * (right - left);
                        self.paints.close_row(
                            offset,
                            (left, row),
                            shown,
                            &mut pixels[row * w + left..row * w + right],
                            &under[begin..begin + right - left],
                        );
                    }
                    under.truncate(start);
                }
                continue;
            }
            if left >= right || top >= bottom {
                continue;
            }
            if item.mask[1] == blur::BLUR {
                self.software_blur(slot, pixels, width, height);
            } else if stride & SURFACE as usize != 0 {
                if let Some((_, surface)) = self.surfaces.get(item.color as usize) {
                    composite(
                        pixels,
                        w,
                        item.rect,
                        [left, top, right, bottom],
                        surface.size(),
                        surface.bytes(),
                        over,
                    );
                }
            } else if stride & RGBA as usize != 0 {
                composite(
                    pixels,
                    w,
                    item.rect,
                    [left, top, right, bottom],
                    (item.mask[1] & !RGBA, item.radius as u32),
                    &self.atlas.pixels[offset..],
                    |dst, p| blend(dst, u32::from_be_bytes([0, p[0], p[1], p[2]]), p[3]),
                );
            } else if item.mask[1] & (paint::RAMP | paint::SHADOW) != 0 {
                self.paints
                    .software(item, pixels, w, [left, top, right, bottom]);
            } else if stride != 0 {
                let mut src = offset
                    + (top as f32 - item.rect[1]) as usize * stride
                    + (left as f32 - item.rect[0]) as usize;
                for y in top..bottom {
                    let row = &mut pixels[y * w + left..y * w + right];
                    let mask = &self.atlas.pixels[src..src + row.len()];
                    for (dst, &alpha) in row.iter_mut().zip(mask) {
                        blend(dst, item.color, alpha);
                    }
                    src += stride;
                }
            } else if item.radius == 0.0 && item.color >> 24 == 0 {
                // Most of a page is this: a whole rectangle in one colour, with nothing to work out for a row.
                for y in top..bottom {
                    pixels[y * w + left..y * w + right].fill(item.color);
                }
            } else {
                for y in top..bottom {
                    let row = &mut pixels[y * w + left..y * w + right];
                    item.paint_row(row, left, y);
                }
            }
        }
        under.clear();
        UNDER.set(under);
        OPEN.set(open);
    }
}

thread_local! {
    /// The pixels under the layers being rasterized, kept between frames so that a fading layer allocates once.
    // Clippy from 1.99 reports these `const` initializers again on targets without native thread-local storage.
    #[allow(clippy::missing_const_for_thread_local)]
    static UNDER: std::cell::Cell<Vec<u32>> = const { std::cell::Cell::new(Vec::new()) };
    // Clippy from 1.99 reports these `const` initializers again on targets without native thread-local storage.
    #[allow(clippy::missing_const_for_thread_local)]
    static OPEN: std::cell::Cell<Vec<([usize;4],usize)>> = const { std::cell::Cell::new(Vec::new()) };
}

impl Instance {
    fn paint_row(&self, row: &mut [u32], left: usize, y: usize) {
        let r = self.radius;
        let [x0, y0, x1, y1] = self.rect;
        let y = y as f32 + 0.5;
        let dy = (y0 + r - y).max(y - (y1 - r));
        let color = self.color & 0x00ff_ffff;
        // What a veiled instance lets through is taken off every pixel it covers.
        let shown = (255 - (self.color >> 24)) as f32;
        let fill = |span: &mut [u32]| {
            if shown == 255. {
                span.fill(color);
            } else {
                span.iter_mut()
                    .for_each(|dst| blend(dst, color, shown as u8));
            }
        };
        if r == 0.0 || dy <= 0.0 {
            return fill(row);
        }
        // Only the two corner spans need coverage calculations.
        let right = left + row.len();
        let begin = ((x0 + r) as usize).clamp(left, right) - left;
        let end = ((x1 - r).ceil() as usize).clamp(left + begin, right) - left;
        fill(&mut row[begin..end]);
        for i in (0..begin).chain(end..row.len()) {
            let x = (left + i) as f32 + 0.5;
            let dx = (x0 + r - x).max(x - (x1 - r)).max(0.0);
            let coverage = (r + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0., 1.);
            blend(&mut row[i], color, rounded(coverage * shown) as u8);
        }
    }
}

// Nearest source pixel under the centre of a destination pixel.
fn sample(v: usize, min: f32, max: f32, n: usize) -> usize {
    (((v as f32 + 0.5 - min) / (max - min) * n as f32) as usize).min(n - 1)
}

// Nearest reconstruction is shared by pictures and live surfaces. In particular,
// a natural-size picture walks a contiguous row, with no per-pixel projection.
fn composite(
    pixels: &mut [u32],
    width: usize,
    rect: [f32; 4],
    area: [usize; 4],
    (w, h): (u32, u32),
    bytes: &[u8],
    put: impl Fn(&mut u32, &[u8]),
) {
    let (w, h) = (w as usize, h as usize);
    if bytes.is_empty() {
        return;
    }
    let [x0, y0, x1, y1] = rect;
    let [left, top, right, bottom] = area;
    let unscaled = x1 - x0 == w as f32 && y1 - y0 == h as f32;
    // The source pixel under the centre of destination pixel `i` of `across` is
    // `(2i + 1) * n / (2 * across)`, kept exact by carrying its remainder along the row.
    // A clipped image can start many pixels offscreen, even on a 32-bit host.
    let across = u64::from(((x1 - x0) as u32).max(1)) * 2;
    let first = (2 * u64::from((left as f32 - x0) as u32) + 1) * w as u64;
    let (whole, part) = (2 * w as u64 / across, 2 * w as u64 % across);
    // Every row reads the same columns of the source, so a scaled picture works them out once.
    let mut columns = COLUMNS.take();
    columns.clear();
    if !unscaled {
        let (mut index, mut rest) = (first / across, first % across);
        columns.extend((left..right).map(|_| {
            let column = (index as usize).min(w - 1) as u32;
            index += whole;
            rest += part;
            if rest >= across {
                index += 1;
                rest -= across;
            }
            column
        }));
    }
    // A run of pixels with nothing to mix is copied without looking at what is under it: both ways of putting
    // a pixel agree on an opaque one. Most of a picture is such runs, and all of an opaque frame.
    const RUN: usize = 16;
    let opaque = |texels: &[[u8; 4]]| texels.iter().fold(255, |all, texel| all & texel[3]) == 255;
    for y in top..bottom {
        let source = &bytes[sample(y, y0, y1, h) * w * 4..][..w * 4];
        let (texels, _) = source.as_chunks::<4>();
        let row = &mut pixels[y * width + left..y * width + right];
        if unscaled {
            let texels = &texels[(left as f32 - x0) as usize..];
            let shown = row.len().min(texels.len());
            // Runs of one known length, so that copying one is laid out flat.
            let (runs, last) = row[..shown].as_chunks_mut::<RUN>();
            let (sources, rest) = texels[..shown].as_chunks::<RUN>();
            for (dst, src) in runs.iter_mut().zip(sources) {
                if opaque(src) {
                    for (dst, &[r, g, b, _]) in dst.iter_mut().zip(src) {
                        *dst = u32::from_be_bytes([0, r, g, b]);
                    }
                } else {
                    for (dst, src) in dst.iter_mut().zip(src) {
                        put(dst, src);
                    }
                }
            }
            for (dst, src) in last.iter_mut().zip(rest) {
                put(dst, src);
            }
        } else if opaque(texels) {
            for (dst, &column) in row.iter_mut().zip(&columns) {
                let [r, g, b, _] = texels[column as usize];
                *dst = u32::from_be_bytes([0, r, g, b]);
            }
        } else {
            for (dst, &column) in row.iter_mut().zip(&columns) {
                put(dst, &texels[column as usize]);
            }
        }
    }
    COLUMNS.set(columns);
}

thread_local! {
    /// The source column under each pixel of a scaled row, kept between frames so that a scaled picture
    /// allocates once.
    // Clippy from 1.99 reports these `const` initializers again on targets without native thread-local storage.
    #[allow(clippy::missing_const_for_thread_local)]
    static COLUMNS: std::cell::Cell<Vec<u32>> = const { std::cell::Cell::new(Vec::new()) };
}

fn over(dst: &mut u32, src: &[u8]) {
    let color = u32::from_be_bytes([0, src[0], src[1], src[2]]);
    match src[3] {
        255 => *dst = color,
        0 if color == 0 => (),
        alpha => {
            let rest = 255 - u32::from(alpha);
            // Two channels at a time, as in `mix`. A sum past 255 carries into the bit above its channel.
            let pair = |s: u32, d: u32| {
                let sum = s + over_255(d * rest + HALVES);
                (sum | (((sum >> 8) & 0x0001_0001) * 255)) & PAIR
            };
            *dst =
                pair(color & PAIR, *dst & PAIR) | pair((color >> 8) & 255, (*dst >> 8) & 255) << 8;
        }
    }
}

/// Red and blue, each with room for a product of two bytes above it.
const PAIR: u32 = 0x00ff_00ff;
/// Half of 255 in both, rounded down.
const HALVES: u32 = 0x007f_007f;

/// Divides both halves of a word by 255, exactly for all that a product of two bytes and `HALVES` can be.
#[inline]
fn over_255(pair: u32) -> u32 {
    ((pair + 0x0001_0001 + ((pair >> 8) & PAIR)) >> 8) & PAIR
}

/// `alpha` of 255 parts of `src` and the rest of `dst`, each channel rounded to the nearest. No top byte.
#[inline]
fn mix(dst: u32, src: u32, alpha: u32) -> u32 {
    let pair = |s: u32, d: u32| over_255(s * alpha + d * (255 - alpha) + HALVES);
    pair(src & PAIR, dst & PAIR) | pair((src >> 8) & 255, (dst >> 8) & 255) << 8
}

/// `v.round()` for `v` from 0 to 255, without a call for each pixel.
#[inline]
fn rounded(v: f32) -> u32 {
    let whole = v as i32;
    (whole + i32::from(v - whole as f32 >= 0.5)) as u32
}

fn blend(dst: &mut u32, src: u32, alpha: u8) {
    match alpha {
        0 => (),
        255 => *dst = src,
        alpha => *dst = mix(*dst, src, u32::from(alpha)),
    }
}

/// Makes `region` of a `width` by `height` buffer opaque, and clear outside corners of these physical radii (top left,
/// top right, bottom right, bottom left). Pixels are premultiplied `0xAARRGGBB`.
#[cfg(not(target_os = "android"))]
pub(crate) fn cut_corners(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    region: Damage,
    radii: [f32; 4],
) {
    let [left, top, right, bottom] = region.clipped(width, height).0;
    for y in top..bottom {
        let row = (y * width) as usize;
        for pixel in &mut pixels[row + left as usize..row + right as usize] {
            *pixel |= 0xff00_0000;
        }
    }
    let most = width.min(height) as f32 * 0.5;
    for (corner, radius) in radii.into_iter().enumerate() {
        let radius = radius.min(most);
        let reach = radius.ceil() as u32;
        // Only the square a corner's arc lies in has anything to clear. Two that meet share no pixel.
        let (at_right, at_bottom) = (corner == 1 || corner == 2, corner >= 2);
        let span = |far: bool, extent: u32, from: u32, to: u32| {
            if far {
                from.max(extent - reach).max(extent.div_ceil(2))..to
            } else {
                from..to.min(reach)
            }
        };
        let beyond = |far: bool, extent: u32, at: u32| {
            if far {
                (at as f32 + 0.5) - (extent as f32 - radius)
            } else {
                radius - (at as f32 + 0.5)
            }
        };
        for y in span(at_bottom, height, top, bottom) {
            let dy = beyond(at_bottom, height, y);
            for x in span(at_right, width, left, right) {
                let cover = outline_cover(radius, beyond(at_right, width, x), dy);
                if cover < 1. {
                    let pixel = &mut pixels[(y * width + x) as usize];
                    let a = (cover * 255.).round() as u32;
                    let scale = |channel: u32| (channel * a + 127) / 255;
                    *pixel = a << 24
                        | scale(*pixel >> 16 & 255) << 16
                        | scale(*pixel >> 8 & 255) << 8
                        | scale(*pixel & 255);
                }
            }
        }
    }
}

/// How much of a pixel lies inside a corner of the window's outline, for a pixel centre `dx` and `dy` beyond the
/// centre of the corner's arc: the measure the GPU presenters use (`outline.wgsl`).
#[cfg(not(target_os = "android"))]
fn outline_cover(radius: f32, dx: f32, dy: f32) -> f32 {
    (radius + 0.5 - dx.max(0.).hypot(dy.max(0.))).clamp(0., 1.)
}

#[cfg(test)]
mod tests {
    #[test]
    fn transformed_content_damages_old_and_new_destinations_only() {
        let view = Rect::new(0., 0., 100., 60.);
        let mut s = Scene::<()>::default();
        let mut raster = Raster::new();
        let mut retained = [0; 6000];
        for (i, k) in [1., 0.5, 0.5, 0.].into_iter().enumerate() {
            s.reset(view);
            s.scale_about((60., 30.), k, |s| {
                s.quad(view.at(10., 10., 20., 20.), 0., 0xffffff)
            });
            raster.prepare(&s, 1.);
            if i == 1 {
                assert_eq!(
                    raster.damage.bounds(),
                    crate::damage::Damage([10, 10, 45, 30])
                );
            }
            if i == 2 {
                assert_eq!(raster.damage.bounds(), crate::damage::Damage::default());
            }
            raster.software_regions(&mut retained, 100, 60, raster.damage);
            let mut reference = [0; 6000];
            raster.software(&mut reference, 100, 60);
            assert_eq!(retained, reference);
        }
    }
    #[test]
    fn changing_only_the_clip_radii_damages_the_saved_layer() {
        let view = Rect::new(0., 0., 80., 64.);
        let mut scene = Scene::<()>::default();
        let mut raster = Raster::new();
        let mut retained = [0; 80 * 64];
        for (i, radius) in [5., 5., 20.].into_iter().enumerate() {
            scene.reset(view);
            scene.clip_rounded(view.at(8., 8., 52., 48.), radius, |s| {
                s.quad(view, 0., 0xffffff)
            });
            raster.prepare(&scene, 1.);
            if i == 1 {
                assert_eq!(raster.damage.bounds(), crate::damage::Damage::default());
                assert_eq!(raster.stats().paint_bytes, 0);
            }
            if i == 2 {
                assert_eq!(
                    raster.damage.bounds(),
                    crate::damage::Damage([8, 8, 60, 56])
                );
                assert_eq!(raster.stats().instance_bytes, 0);
            }
            raster.software_regions(&mut retained, 80, 64, raster.damage);
            let mut reference = [0; 80 * 64];
            raster.software(&mut reference, 80, 64);
            assert_eq!(retained, reference);
        }
    }
    #[test]
    fn a_layer_fades_as_a_whole_and_leaves_what_is_under_it() {
        let (mut raster, mut scene) = (Raster::new(), Scene::<()>::default());
        let view = Rect::new(0., 0., 16., 8.);
        let mut frame = |raster: &mut Raster, opacity: f32, nested: f32| {
            scene.reset(view);
            scene.quad(view, 0., 0x000000);
            scene.quad(Rect::new(0., 0., 4., 8.), 0., 0x0000ff);
            scene.opacity(opacity, |s| {
                // A panel with a mark on it: inside the layer the mark hides the panel completely.
                s.quad(Rect::new(2., 0., 8., 8.), 0., 0xff0000);
                s.opacity(nested, |s| s.quad(Rect::new(6., 0., 2., 8.), 0., 0x00ff00));
            });
            scene.quad(Rect::new(12., 0., 4., 8.), 0., 0xffffff);
            raster.prepare(&scene, 1.);
            let mut pixels = [0; 16 * 8];
            raster.software(&mut pixels, 16, 8);
            [1, 3, 5, 7, 11, 13].map(|x| pixels[4 * 16 + x])
        };
        // Whole: the layer is plain painting, and the frame carries no layer.
        assert_eq!(
            frame(&mut raster, 1., 1.),
            [0x0000ff, 0xff0000, 0xff0000, 0x00ff00, 0x000000, 0xffffff]
        );
        assert!(raster.layers.is_empty());
        // Half: over blue and over black the panel is half itself, and the mark is half itself over black,
        // with none of the panel under it showing through. What comes after the layer is untouched.
        assert_eq!(
            frame(&mut raster, 0.5, 1.),
            [0x0000ff, 0x80007f, 0x800000, 0x008000, 0x000000, 0xffffff]
        );
        assert_eq!(raster.layers.len(), 2);
        // A layer inside a layer is mixed with the panel first, then both fade together.
        assert_eq!(frame(&mut raster, 0.5, 0.5)[3], 0x404000);
        assert_eq!(raster.layers.len(), 4);
        // Nothing of it shows: the frame is as if the layer had not been painted.
        assert_eq!(
            frame(&mut raster, 0., 1.),
            [0x0000ff, 0x0000ff, 0x000000, 0x000000, 0x000000, 0xffffff]
        );
        assert!(raster.layers.is_empty());
    }

    #[test]
    fn a_run_of_masks_that_stays_costs_nothing_and_one_that_moves_damages_like_a_text() {
        let mask = |side: u32| crate::Mask::coverage(side, side, vec![255; (side * side) as usize]);
        let (small, large) = (mask(4).unwrap(), mask(6).unwrap());
        let run = crate::Glyphs::new([(small.clone(), (0, 0)), (large, (10, 2))]);
        let shorter = crate::Glyphs::new([(small, (0, 0))]);
        let (mut raster, mut scene) = (Raster::new(), Scene::<()>::default());
        let mut frame = |run: &crate::Glyphs, (x, y): (f32, f32), ink: u32| {
            scene.reset(Rect::new(0., 0., 64., 64.));
            scene.glyphs(x, y, run, ink);
            raster.prepare(&scene, 1.);
            let damage = raster.damage.clipped(64, 64).bounds().0;
            let stats = raster.stats();
            (damage, stats.atlas_bytes > 0, stats.instance_bytes > 0)
        };
        const NONE: [u32; 4] = [0; 4];
        let white = 0xffffff;
        assert_eq!(frame(&run, (8., 8.), white), ([8, 8, 24, 16], true, true));
        assert_eq!(frame(&run, (8., 8.), white), (NONE, false, false));
        // It is set down on the pixels it had.
        assert_eq!(frame(&run, (8.4, 7.5), white), (NONE, false, false));
        assert_eq!(frame(&run, (9., 8.), white), ([8, 8, 25, 16], false, true));
        assert_eq!(frame(&run, (9., 8.), 0xff), ([9, 8, 25, 16], false, true));
        assert_eq!(
            frame(&shorter, (9., 8.), 0xff),
            ([19, 10, 25, 16], false, true)
        );
        assert_eq!(frame(&run, (99., 8.), 0xff), ([9, 8, 13, 12], false, false));
    }

    #[test]
    fn masks_nobody_paints_any_more_leave_the_atlas() {
        let (mut raster, mut scene) = (Raster::new(), Scene::<()>::default());
        let mask = |value: u8| {
            let mask = crate::Mask::coverage(256, 256, vec![value; 1 << 16]).unwrap();
            crate::Glyphs::new([(mask, (0, 0))])
        };
        let stays = mask(255);
        let mut most = 0;
        for frame in 0..200 {
            scene.reset(Rect::new(0., 0., 300., 20.));
            scene.glyphs(0., 0., &stays, 0x00ff00);
            scene.glyphs(260., 0., &mask(255 - frame), 0xffffff);
            raster.prepare(&scene, 1.);
            most = most.max(raster.atlas.cursor.used);
            let mut pixels = [0; 300 * 20];
            raster.software(&mut pixels, 300, 20);
            assert_eq!(pixels[4], 0x00ff00);
            assert_eq!(pixels[270] & 255, u32::from(255 - frame));
        }
        assert!(most <= 3 << 20, "{most}");
    }

    #[test]
    fn a_layer_outside_of_the_buffer_is_passed_over() {
        let mut scene = Scene::<()>::default();
        scene.reset(Rect::new(0., 0., 300., 200.));
        scene.quad(Rect::new(10., 10., 20., 20.), 0., 0x00ff00);
        let quad = |s: &mut Scene<()>, x, y| s.quad(Rect::new(x, y, 60., 60.), 0., 0xffffff);
        // To the right of it, below it, and at its last rows and columns.
        for (x, y) in [(120., 40.), (20., 90.), (90., 60.), (200., 150.)] {
            scene.opacity(0.5, |s| quad(s, x, y));
            scene.clip_rounded(Rect::new(x, y, 60., 60.), 9., |s| quad(s, x, y));
        }
        let mut raster = Raster::new();
        raster.prepare(&scene, 1.);
        let (mut whole, mut part) = (vec![0; 300 * 200], vec![0; 100 * 70]);
        raster.software(&mut whole, 300, 200);
        // A window that is smaller than the scene it shows.
        raster.software(&mut part, 100, 70);
        for (y, row) in part.chunks(100).enumerate() {
            assert!(row == &whole[y * 300..][..100], "row {y}");
        }
    }

    #[test]
    fn a_still_layer_damages_nothing_and_a_fading_one_only_its_bounds() {
        let (mut raster, mut scene) = (Raster::new(), Scene::<()>::default());
        let mut frame = |raster: &mut Raster, opacity: f32| {
            scene.reset(Rect::new(0., 0., 64., 64.));
            scene.quad(Rect::new(0., 0., 64., 64.), 0., 0x101010);
            scene.opacity(opacity, |s| {
                s.quad(Rect::new(8., 8., 16., 8.), 0., 0xff0000);
                s.quad(Rect::new(20., 12., 12., 12.), 0., 0x00ff00);
            });
            raster.prepare(&scene, 1.);
            raster.damage.clipped(64, 64).bounds()
        };
        frame(&mut raster, 0.5);
        assert_eq!(frame(&mut raster, 0.5), Damage::default());
        assert_eq!(frame(&mut raster, 0.25), Damage([8, 8, 32, 24]));
        // Painted in regions, a fading layer gives the pixels a whole repaint gives.
        let mut whole = [0; 64 * 64];
        raster.software(&mut whole, 64, 64);
        let mut parts = whole;
        frame(&mut raster, 0.75);
        raster.software_regions(&mut parts, 64, 64, raster.damage);
        raster.software(&mut whole, 64, 64);
        assert!(parts == whole);
    }
    #[test]
    fn what_no_primitive_covers_has_the_backdrop_of_its_frame() {
        let (mut raster, mut scene) = (Raster::new(), Scene::<()>::default());
        let mut frame = |raster: &mut Raster, backdrop: Option<u32>| {
            scene.reset(Rect::new(8., 8., 16., 16.));
            scene.quad(Rect::new(8., 8., 16., 16.), 0., 0xffffff);
            if let Some(color) = backdrop {
                scene.window_backdrop(color);
            }
            raster.prepare(&scene, 1.);
        };
        let mut pixels = [0x55; 32 * 32];
        frame(&mut raster, Some(0x12_3456));
        raster.software(&mut pixels, 32, 32);
        let at = |pixels: &[u32], x: usize, y: usize| pixels[y * 32 + x] & 0xff_ffff;
        assert_eq!(at(&pixels, 0, 0), 0x12_3456);
        assert_eq!(at(&pixels, 31, 31), 0x12_3456);
        assert_eq!(at(&pixels, 16, 16), 0xff_ffff);
        // A frame that asks for none goes back to black, and the change alone repaints the whole window.
        frame(&mut raster, None);
        assert_eq!(raster.damage.clipped(32, 32).bounds().0, [0, 0, 32, 32]);
        raster.software_regions(&mut pixels, 32, 32, raster.damage.clipped(32, 32));
        assert_eq!(at(&pixels, 0, 0), 0);
        assert_eq!(at(&pixels, 16, 16), 0xff_ffff);
    }
    #[test]
    fn a_cut_frame_is_opaque_inside_the_outline_and_clear_outside_it() {
        let (mut raster, mut scene) = (Raster::new(), Scene::<()>::default());
        let frame = |raster: &mut Raster, scene: &mut Scene<()>, radius: Option<f32>| {
            scene.reset(Rect::new(0., 0., 32., 32.));
            scene.quad(Rect::new(0., 0., 32., 32.), 0., 0xffffff);
            if let Some(radius) = radius {
                scene.window_outline(radius);
            }
            raster.prepare(scene, 1.);
        };
        frame(&mut raster, &mut scene, Some(8.));
        let mut pixels = [0; 32 * 32];
        raster.software(&mut pixels, 32, 32);
        raster.cut(&mut pixels, 32, 32, Regions::FULL);
        let at = |pixels: &[u32], x: usize, y: usize| pixels[y * 32 + x];
        // The four outermost pixels are clear, the middle and the straight edges are opaque.
        for (x, y) in [(0, 0), (31, 0), (0, 31), (31, 31)] {
            assert_eq!(at(&pixels, x, y), 0, "{x},{y}");
        }
        for (x, y) in [(16, 16), (16, 0), (0, 16), (31, 16), (16, 31), (8, 8)] {
            assert_eq!(at(&pixels, x, y), 0xffff_ffff, "{x},{y}");
        }
        // Along the arc a pixel is partly covered: premultiplied, so no channel exceeds its alpha, and the cut
        // is the same in all four corners.
        let edge = at(&pixels, 2, 2);
        let alpha = edge >> 24;
        assert!(alpha > 0 && alpha < 255, "{edge:#x}");
        assert_eq!(edge & 0xff, alpha);
        for (x, y) in [(29, 2), (2, 29), (29, 29)] {
            assert_eq!(at(&pixels, x, y), edge, "{x},{y}");
        }
        // Only the regions that were rasterized are touched: a buffer kept from the last frame keeps its cut.
        let mut kept = [0x1234_5678; 32 * 32];
        raster.cut(
            &mut kept,
            32,
            32,
            Regions([Damage([10, 10, 20, 20]), Damage([0; 4])]),
        );
        assert_eq!(at(&kept, 0, 0), 0x1234_5678);
        assert_eq!(at(&kept, 9, 10), 0x1234_5678);
        assert_eq!(at(&kept, 10, 10), 0xff34_5678);
        // An uncut frame is only made opaque.
        frame(&mut raster, &mut scene, None);
        let mut whole = [0; 32 * 32];
        raster.software(&mut whole, 32, 32);
        raster.cut(&mut whole, 32, 32, Regions::FULL);
        assert!(whole.iter().all(|pixel| *pixel == 0xffff_ffff));
    }

    #[test]
    fn a_surface_elsewhere_in_the_scene_shows_the_pixels_the_scene_has_there() {
        // Everything that turns a place into pixels: a quad, unequal corners, a gradient, a shadow, a shape of
        // merged rectangles, a rounded group, text and a picture, at a scale that lands between pixels.
        fn paint(s: &mut Scene<()>, at: Rect) {
            s.quad(at, 0., 0x203040);
            s.quad(at.inset(3., 3.), [0., 6., 2., 9.], 0x88aacc);
            let stops = [
                crate::GradientStop::new(0., 0xff0000, 1.),
                crate::GradientStop::new(1., 0x0000ff, 1.),
            ];
            s.quad(
                Rect::new(at.x + 5., at.y + 5., 20., 9.),
                3.,
                crate::Gradient::linear((0., 0.), (20., 0.), &stops),
            );
            let merged = [
                (Rect::new(at.x + 30., at.y + 4., 10., 8.), 3.),
                (Rect::new(at.x + 38., at.y + 7., 9., 8.), 3.),
            ];
            s.goo(0x00ff88, 1., 0.4, merged);
            s.clip_rounded(Rect::new(at.x + 6., at.y + 18., 24., 14.), 5., |s| {
                s.quad(at, 0., 0xffcc00);
            });
            let picture = crate::Picture::rgba(2, 1, [255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
            (&picture).paint(s, Rect::new(at.x + 34., at.y + 18., 12., 8.));
            s.label(at.x + 6., at.y + 34., 11., false, 0xffffff, "Ag 7");
        }
        for scale in [1., 1.25, 2.] {
            for (x, y) in [(0., 0.), (40., 24.), (-60., -48.)] {
                let at = Rect::new(x, y, 56., 48.);
                let mut scene = Scene::<()>::default();
                let (w, h) = ((56. * scale) as u32, (48. * scale) as u32);
                let draw = |scene: &mut Scene<()>, view: Rect, origin: (i32, i32)| {
                    reset_text(scene, view);
                    paint(scene, view);
                    let mut raster = Raster::new();
                    raster.prepare_at(scene, scale, origin);
                    let mut pixels = vec![0; (w * h) as usize];
                    raster.software(&mut pixels, w, h);
                    pixels
                };
                let here = draw(&mut scene, Rect::new(0., 0., 56., 48.), (0, 0));
                let origin = ((x * scale) as i32, (y * scale) as i32);
                assert!(
                    draw(&mut scene, at, origin) == here,
                    "moved to {x},{y} at {scale}"
                );
            }
        }
    }

    #[test]
    fn corners_are_cut_apart_from_one_another_and_never_twice() {
        let white = |w: usize, h: usize| vec![0xff_ffff_u32; w * h];
        let mut pixels = white(33, 33);
        cut_corners(
            &mut pixels,
            33,
            33,
            Damage([0, 0, 33, 33]),
            [0., 16.5, 0., 4.],
        );
        let alpha = |pixels: &[u32], x: usize, y: usize| pixels[y * 33 + x] >> 24;
        assert_eq!(
            alpha(&pixels, 0, 0),
            255,
            "a corner without a radius is square"
        );
        assert_eq!(alpha(&pixels, 32, 32), 255);
        assert_eq!(alpha(&pixels, 32, 0), 0);
        assert_eq!(alpha(&pixels, 0, 32), 0);
        assert_eq!(alpha(&pixels, 4, 28), 255, "past the arc of the small one");
        // A full circle: the middle row and column belong to two corners and are cut by one of them.
        let mut circle = white(33, 33);
        cut_corners(&mut circle, 33, 33, Damage([0, 0, 33, 33]), [16.5; 4]);
        for i in 0..33 {
            for j in 0..33 {
                assert_eq!(
                    alpha(&circle, i, j),
                    alpha(&circle, 32 - i, 32 - j),
                    "{i},{j}"
                );
            }
        }
        // Cut in two regions, the pixels are the ones a whole cut gives.
        let mut parts = white(33, 33);
        cut_corners(&mut parts, 33, 33, Damage([0, 0, 33, 11]), [16.5; 4]);
        cut_corners(&mut parts, 33, 33, Damage([0, 11, 33, 33]), [16.5; 4]);
        assert!(parts == circle);
    }

    #[test]
    fn a_changed_outline_repaints_the_whole_frame() {
        let (mut raster, mut scene) = (Raster::new(), Scene::<()>::default());
        let mut frame = |radius: Option<f32>| {
            scene.reset(Rect::new(0., 0., 64., 64.));
            scene.quad(Rect::new(0., 0., 64., 64.), 0., 0x202020);
            if let Some(radius) = radius {
                scene.window_outline(radius);
            }
            raster.prepare(&scene, 2.);
            (raster.outline, raster.damage.clipped(128, 128).bounds())
        };
        let full = Damage([0, 0, 128, 128]);
        frame(None);
        // The radius is in scene units and reaches the presenters in physical pixels.
        assert_eq!(frame(Some(6.)), (Some([12.; 4]), full));
        // The same outline again leaves an unchanged frame undamaged; dropping it repaints.
        assert_eq!(frame(Some(6.)).1, Damage::default());
        assert_eq!(frame(None), (None, full));
    }

    use super::*;
    use crate::{Align, Element, Label, Typeface};

    fn reset_text(scene: &mut Scene<()>, view: Rect) {
        scene.reset(view);
        #[cfg(not(feature = "bundled-font"))]
        {
            static FONT: std::sync::OnceLock<Typeface> = std::sync::OnceLock::new();
            FONT.get_or_init(|| Typeface::new(ttf_noto_sans::REGULAR).unwrap())
                .fallback(scene);
        }
    }

    #[test]
    fn empty_damage_preserves_gpu_inputs_and_the_next_upload_survives_skips() {
        let mut scene = Scene::default();
        let mut raster = Raster::new();
        let mut live = crate::Surface::new(1, 1, [255, 0, 0, 255]).unwrap();
        let mut picture = crate::Picture::rgba(1, 1, [0, 0, 255, 255]).unwrap();
        let mut submitted = 0;
        let mut vertices = Vec::new();
        let mut texture = Vec::new();
        let mut uploaded = AtlasCursor::default();
        let mut prior = [0; 96 * 40];
        for step in 0..6 {
            reset_text(&mut scene, Rect::new(0., 0., 96., 40.));
            if step == 1 {
                assert!(live.replace(1, 1, [0, 255, 0, 255]));
            }
            if step == 2 {
                picture = crate::Picture::rgba(1, 1, [255, 255, 0, 255]).unwrap();
            }
            if step >= 5 {
                scene.window_outline(6.);
                scene.window_backdrop(0x123456);
            }
            (&live).paint(&mut scene, Rect::new(4., 4., 20., 24.));
            (&picture).paint(&mut scene, Rect::new(24., 4., 20., 24.));
            scene.backdrop_blur(Rect::new(14., 2., 22., 26.), if step < 3 { 1. } else { 2. });
            scene.label(
                48.,
                5.,
                19.,
                false,
                0xffffff,
                if step < 4 { "A" } else { "B" },
            );
            raster.prepare(&scene, 1.);
            assert!(!raster.damage.is_empty(), "missed edit {step}");
            let mut pixels = [0; 96 * 40];
            raster.software(&mut pixels, 96, 40);
            assert!(pixels != prior, "no visible change at {step}");
            prior = pixels;
            if step == 5 {
                assert_eq!(pixels[0], 0x123456, "backdrop and outline changed together");
            }

            // Use the GPU's upload cursors. No device saw the preceding idle prepare.
            vertices.resize(raster.instances.len(), Instance::default());
            raster.visit_uploads(submitted, |range| {
                vertices[range.clone()].copy_from_slice(&raster.instances[range]);
            });
            if let Some((y, bytes)) = raster.atlas.changes(&mut uploaded) {
                texture.truncate(y as usize * ATLAS_WIDTH);
                texture.extend_from_slice(bytes);
            }
            submitted = raster.frame;
            let layers = raster.layers.clone();
            let paints = raster.paints.data.clone();
            let samples = raster.surfaces[0].1.bytes().to_vec();
            let window = (raster.outline, raster.backdrop);
            raster.prepare(&scene, 1.);
            assert!(raster.damage.is_empty());
            assert!(vertices == raster.instances && layers == raster.layers);
            assert_eq!(texture, raster.atlas.pixels);
            assert_eq!(paints, raster.paints.data);
            assert_eq!(samples, raster.surfaces[0].1.bytes());
            assert_eq!(window, (raster.outline, raster.backdrop));
        }
    }

    #[test]
    fn recycling_a_glyph_atlas_forces_a_transfer_even_if_the_quad_matches() {
        let mut scene = Scene::default();
        let mut raster = Raster::new();
        reset_text(&mut scene, Rect::new(0., 0., 64., 64.));
        scene.label(0., 0., 22., false, 0xffffff, "A");
        raster.prepare(&scene, 1.);
        let mut uploaded = AtlasCursor::default();
        raster.atlas.changes(&mut uploaded).unwrap();
        let vertices = raster.instances.clone();
        // Force normal budget reclamation on the next prepare.
        reserve(
            &mut raster.atlas.pixels,
            &mut raster.atlas.cursor,
            2 * 1024 * 1024,
        );
        raster.prepare(&scene, 1.);
        assert!(vertices == raster.instances);
        assert_eq!(raster.atlas.changes(&mut uploaded).unwrap().0, 0);
        assert_eq!(
            raster.damage.clipped(64, 64).bounds(),
            Damage([0, 0, 64, 64])
        );
        raster.prepare(&scene, 1.);
        assert!(raster.damage.is_empty());
        assert!(raster.atlas.changes(&mut uploaded).is_none());
    }

    #[test]
    fn measurement_skips_the_same_oversized_fallback_as_the_atlas() {
        let primary = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
        let wide = Typeface::new(crate::testfont::rectangle(9000, 500, 9500)).unwrap();
        let narrow = Typeface::new(crate::testfont::rectangle(250, 500, 625)).unwrap();
        let text = "\u{e000}\u{e000}";
        let view = Rect::new(0., 0., 1024., 900.);
        let mut scene = Scene::<()>::default();
        let mut raster = Raster::new();
        // The same mapped outline fits at 32 but exceeds the mask limit at 512.
        for (size, expected) in [(32., &wide), (512., &narrow)] {
            for label in [
                Label::new(text, size, 0xffffff),
                primary.label(text, size, 0xffffff),
            ] {
                scene.reset(view);
                primary.fallback(&mut scene);
                wide.fallback(&mut scene);
                narrow.fallback(&mut scene);
                label.paint(&mut scene, view);
                raster.prepare(&scene, 1.);
                let [a, b] = raster.instances.as_slice() else {
                    panic!("expected two fallback glyphs")
                };
                let advance = expected.width("\u{e000}", size);
                assert_eq!(b.bounds[0] - a.bounds[0], advance.round());
                assert_eq!(label.measure_in(&scene).width, 2. * advance);
            }
        }
    }

    #[test]
    fn shaped_block_metrics_match_direct_and_label_raster_positions() {
        let face = Typeface::new(crate::testfont::rectangle(250, 500, 875)).unwrap();
        let text = "\u{e000}\u{e000}\n\u{e000}";
        let block = face.measure(text, 32.);
        let view = Rect::new(0., 0., 64., 64.);
        let mut scene = Scene::<()>::default();
        let mut raster = Raster::new();
        for direct in [true, false] {
            scene.reset(view);
            if direct {
                face.paint(&mut scene, view, 32., 0xffffff, text);
            } else {
                face.label(text, 32., 0xffffff).paint(&mut scene, view);
            }
            raster.prepare(&scene, 2.);
            let [a, b, c] = raster.instances.as_slice() else {
                panic!("expected three glyphs")
            };
            assert_eq!(b.bounds[0] - a.bounds[0], block.width.round());
            assert_eq!(c.bounds[0], a.bounds[0]);
            assert_eq!(c.bounds[1] - a.bounds[1], block.height);
        }
    }

    #[test]
    fn fallback_advances_drive_frame_and_shaped_layout() {
        let primary = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
        let first = Typeface::new(crate::testfont::rectangle(250, 500, 875)).unwrap();
        let other = Typeface::new(crate::testfont::rectangle(500, 500, 625)).unwrap();
        let view = Rect::new(0., 0., 128., 64.);
        let text = "\u{e000}\u{e000}";
        let mut scene = Scene::<()>::default();
        let mut raster = Raster::new();
        let slanted = primary.clone().italic(true);
        for (label, lean) in [
            (Label::new(text, 32., 0xffffff), false),
            (primary.label(text, 32., 0xffffff), false),
            (slanted.label(text, 32., 0xffffff), true),
        ] {
            scene.reset(view);
            primary.fallback(&mut scene);
            first.fallback(&mut scene);
            other.fallback(&mut scene);
            let measured = label.measure_in(&scene);
            assert_ne!(measured.width, label.measure().width);
            assert_eq!(measured.width, first.width(text, 32.));
            label.align(Align::End).paint(&mut scene, view);
            raster.prepare(&scene, 2.);
            let [a, b] = raster.instances.as_slice() else {
                panic!("expected two glyphs")
            };
            assert_eq!(a.bounds[0], (2. * (view.w - measured.width)).round());
            assert_eq!(b.bounds[0] - a.bounds[0], measured.width.round());
            assert_eq!(a.rect[2] - a.rect[0], if lean { 23. } else { 16. });
            label
                .align(Align::Center)
                .shrink_to_fit(10.)
                .paint(&mut scene, Rect::new(0., 0., 29., 48.));
            let Primitive::Text { size, x, .. } = scene.primitives[1] else {
                panic!()
            };
            assert!((size - 16.).abs() < 0.001 && (x - 0.5).abs() < 0.001);
        }
    }

    #[cfg(not(feature = "bundled-font"))]
    #[test]
    fn frame_text_draws_only_with_registered_faces() {
        let face = Typeface::new(crate::testfont::rectangle(250, 500, 875)).unwrap();
        let view = Rect::new(0., 0., 64., 64.);
        let label = Label::new("\u{e000}\n\u{e000}", 32., 0xffffff).bold();
        let mut scene = Scene::<()>::default();
        let mut raster = Raster::new();
        let mut pixels = [0; 64 * 64];
        for registered in [false, true, false] {
            scene.reset(view);
            if registered {
                face.fallback(&mut scene);
            }
            label.paint(&mut scene, view);
            scene.label(32., 0., 32., false, 0xffffff, "\u{e000}");
            raster.prepare(&scene, 1.);
            raster.software(&mut pixels, 64, 64);
            if registered {
                assert_eq!(label.measure_in(&scene).height, 64.);
                assert_eq!(label.measure_in(&scene).width, face.width("\u{e000}", 32.));
                for (x, y) in [(4, 16), (4, 48), (36, 16)] {
                    assert_eq!(pixels[y * 64 + x], 0xffffff);
                }
            } else {
                assert_eq!(label.measure_in(&scene), crate::TextSize::default());
                assert!(pixels.iter().all(|&pixel| pixel == 0));
            }
        }
    }

    #[test]
    fn scaling_clip_and_paint_order_share_pixel_edges() {
        let mut scene = Scene::<()>::default();
        let rect = Rect::new(0.0, 0.0, 4.0, 2.0);
        scene.reset(rect);
        scene.quad(rect, 0.0, 0x123456);
        scene.clip(Rect::new(1.0, 0.5, 2.0, 1.0), |scene| {
            scene.quad(rect, 0.0, 0xffffff)
        });
        scene.quad(Rect::new(2.0, 1.0, 1.0, 1.0), 0.0, 0xff0000);
        let mut raster = Raster::new();
        raster.prepare(&scene, 2.0);
        let mut pixels = [0; 32];
        raster.software(&mut pixels, 8, 4);
        for y in 0..4 {
            for x in 0..8 {
                let expected = match (x, y) {
                    (4..=5, 2..=3) => 0xff0000,
                    (2..=5, 1) | (2..=3, 2) => 0xffffff,
                    _ => 0x123456,
                };
                assert_eq!(pixels[y * 8 + x], expected);
            }
        }
    }

    #[test]
    fn mixed_corners_keep_the_original_rect_and_share_physical_edges() {
        let mut raster = Raster::new();
        let mut scene = Scene::<()>::default();
        let frame = |raster: &mut Raster, scene: &mut Scene<()>, radius| {
            scene.reset(Rect::new(0., 0., 32., 32.));
            scene.clip(Rect::new(2., 0., 30., 32.), |s| {
                s.veil(
                    Rect::new(0.25, 0.25, 14., 10.),
                    [radius, 0., 20., 2.],
                    0xffffff,
                    0.5,
                );
            });
            raster.prepare(scene, 1.5);
        };
        frame(&mut raster, &mut scene, 4.);
        let mut gpu = [Instance::default(); 4];
        raster.visit_uploads(0, |r| gpu[r.clone()].copy_from_slice(&raster.instances[r]));
        assert_eq!(gpu.map(|i| i.radius), [6., 0., 7.5, 3.]);
        assert!(
            gpu.iter()
                .all(|i| i.rect == [0., 0., 21., 15.] && i.color >> 24 == 127)
        );
        assert_eq!(
            gpu.map(|i| i.bounds),
            [
                [3., 0., 11., 8.],
                [11., 0., 21., 8.],
                [11., 8., 21., 15.],
                [3., 8., 11., 15.]
            ]
        );
        frame(&mut raster, &mut scene, 4.);
        assert_eq!(raster.damage.bounds(), Damage::default());
        frame(&mut raster, &mut scene, 3.);
        assert_eq!(raster.damage.bounds(), Damage([3, 0, 11, 8]));
    }

    #[test]
    fn clipping_does_not_move_rounded_corners() {
        let mut scene = Scene::<()>::default();
        let rect = Rect::new(0.0, 0.0, 8.0, 8.0);
        scene.reset(rect);
        scene.clip(Rect::new(4.0, 0.0, 4.0, 8.0), |s| {
            s.quad(rect, 4.0, 0xff0000)
        });
        let mut raster = Raster::new();
        raster.prepare(&scene, 1.0);
        let mut pixels = [0xffffff; 64];
        raster.software(&mut pixels, 8, 8);
        assert_eq!(pixels[7], 0);
        assert!((1..255).contains(&(pixels[6] >> 16)));
        assert!(pixels[4] > pixels[6]);
        assert_eq!(pixels[4 * 8 + 3], 0);
        assert_eq!(pixels[4 * 8 + 4], 0xff0000);
    }

    #[test]
    fn clipping_reuses_the_original_mask_and_respects_later_quads() {
        let mut scene = Scene::<()>::default();
        let rect = Rect::new(0.0, 0.0, 64.0, 48.0);
        let label = |scene: &mut Scene<()>| scene.label(0.0, 0.0, 32.0, false, 0xffffff, "MÉ");
        reset_text(&mut scene, rect);
        label(&mut scene);
        let mut raster = Raster::new();
        raster.prepare(&scene, 1.0);
        let mut full = [0; 64 * 48];
        raster.software(&mut full, 64, 48);
        assert!(full.contains(&0xffffff));
        let mut cursor = AtlasCursor::default();
        assert_eq!(raster.atlas.changes(&mut cursor).unwrap().0, 0);
        reset_text(&mut scene, rect);
        scene.clip(Rect::new(5.0, 12.0, 35.0, 16.0), label);
        scene.quad(Rect::new(12.0, 10.0, 7.0, 20.0), 0.0, 0xabcdef);
        raster.prepare(&scene, 1.0);
        assert!(raster.atlas.changes(&mut cursor).is_none());
        let mut cropped = [0; 64 * 48];
        raster.software(&mut cropped, 64, 48);
        for i in 0..cropped.len() {
            let expected = match (i % 64, i / 64) {
                (12..=18, 10..=29) => 0xabcdef,
                (5..=39, 12..=27) => full[i],
                _ => 0,
            };
            assert_eq!(cropped[i], expected);
        }
    }

    #[test]
    fn atlas_uploads_only_changed_rows_and_replays_for_new_devices() {
        let mut raster = Raster::new();
        let mut scene = Scene::<()>::default();
        let rect = Rect::new(0.0, 0.0, 256.0, 256.0);
        reset_text(&mut scene, rect);
        scene.label(0.0, 0.0, 128.0, false, 0xffffff, "W");
        raster.prepare(&scene, 1.0);
        let mut cursor = AtlasCursor::default();
        let mut texture = raster.atlas.changes(&mut cursor).unwrap().1.to_vec();
        let old_used = cursor.used;
        reset_text(&mut scene, rect);
        let next = if cfg!(feature = "bundled-font") {
            "W"
        } else {
            "M"
        };
        scene.label(0.0, 0.0, 128.0, true, 0xffffff, next);
        raster.prepare(&scene, 1.0);
        let (row, data) = raster.atlas.changes(&mut cursor).unwrap();
        assert_eq!(row as usize, old_used / ATLAS_WIDTH);
        texture.truncate(row as usize * ATLAS_WIDTH);
        texture.extend_from_slice(data);
        let (from, fresh) = raster.atlas.changes(&mut AtlasCursor::default()).unwrap();
        assert_eq!(from, 0);
        assert_eq!(texture, fresh);
        raster.prepare(&scene, 1.0);
        assert!(raster.atlas.changes(&mut cursor).is_none());
    }
    #[test]
    fn incremental_text_matches_cold_raster_and_gpu_replay() {
        let mut raster = Raster::new();
        let mut scene = Scene::<()>::default();
        let view = Rect::new(0., 0., 240., 140.);
        let mut gpu = Vec::<Instance>::new();
        let mut submitted = 0;
        for frame in 0..12 {
            let scale = if frame == 7 { 1.5 } else { 1. };
            reset_text(&mut scene, view);
            if frame != 9 {
                for row in 0..4 {
                    let value = match (frame, row) {
                        (2, 1) => "edited label",
                        (3, 1) => "A",
                        (4, 1) => "zoom → ceva foarte lung",
                        _ => "sample label",
                    };
                    let width = if frame == 5 { 36. } else { 210. };
                    scene.clip(Rect::new(0., 0., width, 140.), |s| {
                        s.label(3., row as f32 * 24., 14., frame == 6, 0xffeecc, value)
                    });
                }
            }
            scene.quad(Rect::new((frame * 2) as f32, 102., 4., 14.), 0., 0xffffff);
            raster.prepare(&scene, scale);
            if frame == 1 {
                assert_eq!(raster.stats().labels_built, 0);
                assert_eq!(raster.stats().labels_reused, 4);
                assert_eq!(raster.stats().instance_bytes, size_of::<Instance>());
                assert_eq!(raster.stats().atlas_bytes, 0);
            }
            if frame == 2 {
                assert_eq!(raster.stats().labels_built, 1);
            }
            let mut reference = Raster::new();
            reference.prepare(&scene, scale);
            let mut cold = vec![0; 360 * 210];
            let mut actual = cold.clone();
            reference.software(&mut cold, 360, 210);
            raster.software(&mut actual, 360, 210);
            assert!(actual == cold, "pixel mismatch after frame {frame}");
            if frame == 5 {
                continue;
            } // Surface missed a frame.
            if frame == 8 {
                submitted = 0;
                gpu.clear();
            } // Buffer reallocated.
            gpu.resize(raster.instance_count(), Instance::default());
            raster.visit_uploads(submitted, |range| {
                gpu[range.clone()].copy_from_slice(&raster.instances[range])
            });
            submitted = raster.frame;
            assert!(gpu == raster.instances, "incomplete GPU replay at {frame}");
        }
    }
    #[test]
    fn mixing_two_channels_at_once_divides_exactly() {
        for alpha in 0..=255u32 {
            for s in 0..=255 {
                for d in 0..=255 {
                    let one = (s * alpha + d * (255 - alpha) + 127) / 255;
                    // Different neighbours, so that a carry between the channels would show.
                    let two = ((255 - s) * alpha + d * (255 - alpha) + 127) / 255;
                    let mixed = mix(d * 0x0001_0101, (s << 16) | ((255 - s) << 8) | s, alpha);
                    assert_eq!(
                        mixed,
                        (one << 16) | (two << 8) | one,
                        "{s} over {d} at {alpha}"
                    );
                    // Light added to what is under it, held at white.
                    let mut shown = d * 0x0001_0101;
                    over(
                        &mut shown,
                        &[s as u8, (255 - s) as u8, s as u8, alpha as u8],
                    );
                    let sum = |s: u32| match alpha {
                        255 => s,
                        _ => (s + (d * (255 - alpha) + 127) / 255).min(255),
                    };
                    assert_eq!(shown, (sum(s) << 16) | (sum(255 - s) << 8) | sum(s));
                }
            }
        }
        for step in 0..=255 * 64 {
            let v = step as f32 / 64.;
            assert_eq!(rounded(v), v.round() as u32);
            assert_eq!(
                rounded(v.next_down().max(0.)),
                v.next_down().max(0.).round() as u32
            );
        }
    }

    /// Labels come, go, move, change colour and are cut; every frame must be the one a new raster draws, painted
    /// only where the damage says and replayed only from the uploads.
    #[test]
    fn kept_layouts_match_a_cold_raster_through_any_edit() {
        const SIZE: (usize, usize) = (300, 160);
        let named = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut roll = |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as usize % below
        };
        let words = [
            "AVATAR",
            "To",
            "office\nffi",
            "Привет",
            "",
            "→ x",
            "a longer run of words",
            "fi",
        ];
        // word, x, y, named, colour
        let mut labels = vec![(0usize, 4f32, 4f32, true, 0xffffffu32); 4];
        let mut raster = Raster::new();
        let mut scene = Scene::<()>::default();
        let mut pixels = vec![0; SIZE.0 * SIZE.1];
        let mut gpu = Vec::<Instance>::new();
        let (mut base, mut placed) = (0, 0);
        for step in 0..160 {
            let at = roll(labels.len() + 1);
            let place = |n: usize| n as f32 * 0.25 - 6.;
            match roll(6) {
                0 | 1 if labels.len() < 24 => labels.insert(
                    at,
                    (
                        roll(words.len()),
                        place(roll(900)),
                        place(roll(560)),
                        roll(3) != 0,
                        0x98fcca,
                    ),
                ),
                2 if labels.len() > 1 => {
                    labels.remove(at.min(labels.len() - 1));
                }
                3 => labels.iter_mut().for_each(|label| label.2 -= 18.),
                4 => labels.iter_mut().for_each(|label| label.1 += 0.25),
                _ => {
                    let last = labels.len() - 1;
                    labels[at.min(last)].4 = 0x100 << roll(12);
                }
            }
            let scale = if (70..90).contains(&step) { 1.25 } else { 1. };
            let width = if step % 9 == 8 { 70. } else { 300. };
            reset_text(&mut scene, Rect::new(0., 0., 300., 160.));
            scene.clip(Rect::new(0., 0., width, 160.), |s| {
                for &(word, x, y, by_face, color) in &labels {
                    if by_face {
                        named
                            .label(words[word], 14., color)
                            .paint(s, Rect::new(x, y, 400., 60.));
                    } else {
                        s.label(x, y, 14., word % 2 == 0, color, words[word]);
                    }
                }
            });
            raster.prepare(&scene, scale);
            placed += raster.stats().labels_placed;
            let mut cold = Raster::new();
            cold.prepare(&scene, scale);
            let mut fresh = vec![0; pixels.len()];
            cold.software(&mut fresh, SIZE.0 as u32, SIZE.1 as u32);
            let area = raster.damage.clipped(SIZE.0 as u32, SIZE.1 as u32);
            raster.software_regions(&mut pixels, SIZE.0 as u32, SIZE.1 as u32, area);
            assert!(pixels == fresh, "pixels after step {step}");
            gpu.resize(raster.instance_count(), Instance::default());
            raster.visit_uploads(base, |range| {
                gpu[range.clone()].copy_from_slice(&raster.instances[range])
            });
            base = raster.frame;
            assert!(gpu == raster.instances, "uploads after step {step}");
        }
        assert!(placed > 300, "layouts must be found again: {placed}");
    }

    #[test]
    fn a_label_more_does_not_lay_out_the_ones_after_it() {
        let mut raster = Raster::new();
        let mut scene = Scene::<()>::default();
        let mut frame = |rows: std::ops::Range<usize>, extra: bool| {
            reset_text(&mut scene, Rect::new(0., 0., 400., 900.));
            for (at, row) in rows.enumerate() {
                if extra && at == 1 {
                    scene.label(200., 0., 13., false, 0xffffff, "one more");
                }
                scene.label(
                    4.,
                    at as f32 * 18.,
                    13.,
                    false,
                    0xffffff,
                    &format!("row {row}"),
                );
            }
            raster.prepare(&scene, 1.);
            raster.stats()
        };
        assert_eq!(frame(0..40, false).labels_built, 40);
        let stats = frame(0..40, true);
        assert_eq!(
            (stats.labels_reused, stats.labels_built, stats.labels_placed),
            (1, 40, 39)
        );
        // Scrolled by a row: one text is new, the others only moved.
        frame(0..40, false);
        let stats = frame(1..41, false);
        assert_eq!((stats.labels_built, stats.labels_placed), (40, 39));
        assert_eq!(stats.glyphs_rasterized, 0);
    }

    #[test]
    fn text_that_never_returns_does_not_pile_up() {
        let mut raster = Raster::new();
        let mut scene = Scene::<()>::default();
        for turn in 0..400 {
            reset_text(&mut scene, Rect::new(0., 0., 400., 900.));
            for row in 0..40 {
                scene.label(
                    4.,
                    row as f32 * 18.,
                    13.,
                    false,
                    0xffffff,
                    &format!("{turn} of {row} rows"),
                );
            }
            raster.prepare(&scene, 1.);
        }
        // Two generations of at most 8192 glyphs, at ten glyphs or more a text.
        assert!(raster.lines.kept() <= 1640, "{}", raster.lines.kept());
    }

    #[test]
    fn erased_glyphs_clear_pixels_without_moving_an_unchanged_suffix() {
        let mut raster = Raster::new();
        let mut scene = Scene::<()>::default();
        let mut pixels = vec![0; 320 * 140];
        let mut gpu = Vec::<Instance>::new();
        let mut base = 0;
        for (frame, len) in [18, 17, 18, 16, 15, 1, 0, 20, 19, 20]
            .into_iter()
            .enumerate()
        {
            reset_text(&mut scene, Rect::new(0., 0., 320., 140.));
            scene.label(20., 32., 15., false, 0xffffff, &"A".repeat(len));
            scene.quad(Rect::new(4., 72., 240., 42.), 9., 0x625231);
            scene.label(20., 82., 15., true, 0xaaccee, "same row");
            raster.prepare(&scene, 1.);
            let area = raster.damage.clipped(320, 140);
            if matches!(frame, 1 | 2 | 3 | 8 | 9) {
                assert_eq!(raster.stats().labels_reused, 1);
                let [left, top, _, bottom] = area.bounds().0;
                assert!(left > 100 && top >= 32 && bottom < 72);
                assert!(raster.stats().instance_bytes <= 2 * size_of::<Instance>());
            }
            raster.software_regions(&mut pixels, 320, 140, area);
            let mut reference = Raster::new();
            reference.prepare(&scene, 1.);
            let mut fresh = vec![0; pixels.len()];
            reference.software(&mut fresh, 320, 140);
            assert!(pixels == fresh, "pixels after edit {frame}");
            assert!(raster.instance_count() - reference.instance_count() <= len.div_ceil(8).min(8));
            gpu.resize(raster.instance_count(), Instance::default());
            raster.visit_uploads(base, |range| {
                gpu[range.clone()].copy_from_slice(&raster.instances[range])
            });
            assert!(gpu == raster.instances, "uploads after edit {frame}");
            base = raster.frame;
        }
    }

    #[test]
    fn a_changed_fallback_list_rebuilds_cached_runs() {
        let a = crate::Typeface::new(crate::testfont::rectangle(250, 500, 375)).unwrap();
        let b = crate::Typeface::new(crate::testfont::rectangle(625, 750, 875)).unwrap();
        let mut raster = Raster::new();
        let mut scene = Scene::<()>::default();
        let mut frame = |name: &str, faces: &[&crate::Typeface], reused: usize| {
            scene.reset(Rect::new(0., 0., 128., 64.));
            for face in faces {
                face.fallback(&mut scene);
            }
            scene.label(2., 2., 32., false, 0xffffff, "A\u{e000}B");
            raster.prepare(&scene, 1.);
            let mut cold = Raster::new();
            cold.prepare(&scene, 1.);
            let (mut actual, mut fresh) = (vec![0; 128 * 64], vec![0; 128 * 64]);
            raster.software(&mut actual, 128, 64);
            cold.software(&mut fresh, 128, 64);
            assert!(actual == fresh, "{name}: pixels differ from cold raster");

            // Atlas offsets depend on insertion order. Translate the cold glyphs
            // by cache key before comparing every field of the GPU instances.
            for instance in &mut cold.instances {
                let (key, _) = cold
                    .atlas
                    .glyphs
                    .iter()
                    .find(|(_, glyph)| glyph.width != 0 && glyph.offset == instance.mask[0])
                    .unwrap();
                instance.mask[0] = raster.atlas.glyphs[key].offset;
            }
            assert!(
                raster.instances == cold.instances,
                "{name}: instances differ"
            );
            assert_eq!(raster.stats().labels_built, 1 - reused, "{name}");
            assert_eq!(raster.stats().labels_reused, reused, "{name}");
            actual
        };
        let missing = frame("none", &[], 0);
        let only_a = frame("[A]", &[&a], 0);
        frame("[A] unchanged", &[&a], 1);
        let only_b = frame("[B]", &[&b], 0);
        let ab = frame("[A, B]", &[&a, &b], 0);
        let ba = frame("[B, A]", &[&b, &a], 0);
        let removed = frame("none restored", &[], 0);
        assert!(only_a != missing && only_b != missing);
        assert!(only_a != only_b, "the two fallback glyphs must be distinct");
        assert!(ab != ba, "fallback order must change the glyph");
        assert!(ab == only_a && ba == only_b, "first matching face must win");
        assert!(removed == missing);
    }

    #[test]
    fn glyph_replacing_a_goo_at_the_same_atlas_address_repaints_even_with_identical_vertices() {
        let view = Rect::new(0., 0., 32., 32.);
        let mut text = Scene::<()>::default();
        text.reset(view);
        let font = Typeface::new(crate::testfont::rectangle(500, 500, 625)).unwrap();
        font.paint(&mut text, view, 20., 0xffffff, "\u{e000}");
        let mut reference = Raster::new();
        reference.prepare(&text, 1.);
        let [l, t, r, b] = reference.instances[0].rect;
        let mut shape = Scene::<()>::default();
        shape.reset(view);
        shape.goo(0xffffff, 0., 0., [(Rect::new(l, t, r - l, b - t), 5.)]);
        let mut raster = Raster::new();
        raster.prepare(&shape, 1.);
        assert!(raster.instances == reference.instances);
        let mut pixels = [0; 32 * 32];
        raster.software(&mut pixels, 32, 32);
        raster.prepare(&text, 1.);
        raster.software_regions(&mut pixels, 32, 32, raster.damage);
        assert_eq!(pixels[t as usize * 32 + l as usize], 0xffffff);
    }

    #[test]
    fn cached_goo_survives_an_image_insert_and_a_neighbor_shrinking_by_the_same_size() {
        let mut raster = Raster::new();
        let mut scene = Scene::<()>::default();
        let image = crate::Picture::rgba(8, 8, vec![255; 8 * 8 * 4]).unwrap();
        let mut gpu = Vec::new();
        let mut previous = 0;
        for (frame, width) in [72., 64., 56., 56.].into_iter().enumerate() {
            scene.reset(Rect::new(0., 0., 180., 96.));
            // Losing 8 columns of a 32-row mask frees exactly 8 x 8 x 4 bytes.
            scene.goo(0xff0000, 0., 0., [(Rect::new(8., 8., width, 32.), 4.)]);
            scene.goo(0x00ff00, 3., 0.4, [(Rect::new(108., 24., 40., 40.), 14.)]);
            if frame > 0 {
                image.clone().paint(&mut scene, Rect::new(8., 64., 8., 8.));
            }
            raster.prepare(&scene, 1.);
            let mut pixels = vec![0; 180 * 96];
            raster.software(&mut pixels, 180, 96);
            assert_eq!(
                pixels[44 * 180 + 128],
                0x00ff00,
                "lost cached mask in frame {frame}"
            );
            assert_eq!(raster.stats().goos_rasterized, [2, 1, 1, 0][frame]);
            gpu.resize(raster.instance_count(), Instance::default());
            raster.visit_uploads(previous, |r| {
                gpu[r.clone()].copy_from_slice(&raster.instances[r])
            });
            assert!(
                gpu == raster.instances,
                "mask relocation missed in frame {frame}"
            );
            previous = raster.frame;
        }
    }

    #[test]
    fn moving_goo_rewrites_only_the_transient_tail_without_disturbing_text() {
        let mut scene = Scene::default();
        let mut raster = Raster::new();
        let mut uploaded = AtlasCursor::default();
        let mut texture = Vec::new();
        let mut first = AtlasCursor::default();
        let mut rows = 0;
        for frame in 0..200 {
            reset_text(&mut scene, Rect::new(0., 0., 256., 152.));
            let drop = |x| (Rect::new(x, 24., 28., 36.), 14.);
            scene.goo(
                0xff00ff,
                3.,
                0.4,
                [drop(24.), drop(68. + (frame % 58) as f32), drop(188.)],
            );
            scene.label(3., 86., 42., false, 0xffffff, "Stable text");
            raster.prepare(&scene, 1.);
            let stats = raster.stats();
            assert_eq!(stats.goos_rasterized, 1);
            if frame == 0 {
                first = raster.atlas.cursor;
                rows = raster.atlas.rows();
                assert!(first.used > ATLAS_WIDTH);
            } else {
                assert_eq!(raster.atlas.cursor.generation, first.generation);
                assert_eq!(raster.atlas.cursor.used, first.used);
                assert_eq!(raster.atlas.rows(), rows);
                assert_eq!(
                    (
                        stats.labels_built,
                        stats.labels_reused,
                        stats.glyphs_rasterized
                    ),
                    (0, 1, 0)
                );
            }
            if frame == 99 {
                continue; // One skipped presentation must not lose rewritten rows.
            }
            let (y, data) = raster.atlas.changes(&mut uploaded).unwrap();
            if frame > 0 {
                assert_eq!(y as usize, first.used / ATLAS_WIDTH);
            }
            texture.truncate(y as usize * ATLAS_WIDTH);
            texture.extend_from_slice(data);
            assert_eq!(
                texture, raster.atlas.pixels,
                "stale texture at frame {frame}"
            );
        }
        reset_text(&mut scene, Rect::new(0., 0., 256., 152.));
        raster.prepare(&scene, 1.);
        assert_eq!(
            raster.atlas.rows() as usize,
            first.used.div_ceil(ATLAS_WIDTH)
        );
    }

    /// The windows of a run have one atlas in turn (D-0050): what each keeps on the screen, repaired by its own
    /// damage, is what it would show alone, and one texture serves them all.
    #[test]
    fn rasters_that_take_turns_with_one_atlas_draw_what_each_draws_alone() {
        struct Side {
            scene: Scene<()>,
            shared: Raster,
            alone: Raster,
            history: crate::damage::History,
            kept: Vec<u32>,
        }
        const W: u32 = 180;
        const H: u32 = 96;
        let mut atlas = Atlas::default();
        let mut uploaded = AtlasCursor::default();
        let mut texture = Vec::new();
        let mut sides: Vec<_> = (0..3)
            .map(|_| Side {
                scene: Scene::default(),
                shared: Raster::new(),
                alone: Raster::new(),
                history: Default::default(),
                kept: vec![0; (W * H) as usize],
            })
            .collect();
        let words = ["Files", "Terminal 12", "AVATAR", "naïve", "0123456789"];
        let mut state = 0x9e37_79b9_u32;
        let mut random = move |below: u32| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state % below
        };
        let (mut anew, mut reused) = (0, 0);
        for step in 0..900 {
            let side = &mut sides[random(3) as usize];
            // Most frames change something; the others only find that nobody spoiled what they drew.
            if random(4) != 0 {
                reset_text(&mut side.scene, Rect::new(0., 0., W as f32, H as f32));
                for line in 0..random(4) {
                    let word = words[random(words.len() as u32) as usize];
                    let size = 9. + random(9) as f32;
                    let y = 4. + line as f32 * 20.;
                    side.scene
                        .label(random(60) as f32, y, size, false, 0xffffff, word);
                }
                for at in 0..random(3) {
                    let x = 20. + at as f32 * 70. + random(12) as f32;
                    let drop = |x: f32| (Rect::new(x, 60., 24., 26.), 12.);
                    side.scene.goo(
                        0x00ff80,
                        3.,
                        0.4,
                        [drop(x), drop(x + 20. + random(9) as f32)],
                    );
                }
            }
            if random(45) == 0 && atlas.cursor.used != 0 {
                // What nothing uses has piled up: whoever draws next begins anew.
                atlas.cursor.used = atlas.budget.max(2 * 1024 * 1024) + 1;
                anew += 1;
            }
            std::mem::swap(&mut side.shared.atlas, &mut atlas);
            side.shared.prepare(&side.scene, 1.);
            let regions = side.history.advance(side.shared.damage, 1, W, H, 1.);
            let regions = side.shared.replay_regions(regions, W, H);
            side.shared.software_regions(&mut side.kept, W, H, regions);
            reused += usize::from(side.shared.stats().glyphs_rasterized == 0);
            if let Some((y, data)) = side.shared.atlas.changes(&mut uploaded) {
                // A texture keeps the rows nobody needs any more: only what is uploaded is replaced.
                let from = y as usize * ATLAS_WIDTH;
                texture.resize(texture.len().max(from + data.len()), 0);
                texture[from..from + data.len()].copy_from_slice(data);
            }
            let held = &side.shared.atlas.pixels;
            assert!(texture[..held.len()] == held[..], "texture at step {step}");
            std::mem::swap(&mut side.shared.atlas, &mut atlas);

            side.alone.prepare(&side.scene, 1.);
            let mut whole = vec![0; (W * H) as usize];
            side.alone.software(&mut whole, W, H);
            assert!(side.kept == whole, "a window's pixels at step {step}");
        }
        assert!(anew > 5 && reused > 300, "{anew} {reused}");
    }

    /// A gallery: every other frame shows a picture that was not there before, for much longer than the texture of the
    /// presenter has room for all of them.
    #[test]
    fn ever_new_pictures_never_outgrow_the_texture_of_the_presenter() {
        // Sixteen rows of the atlas each.
        const SIDE: u32 = 90;
        let picture = |seed: u8| {
            let pixels = [seed, 0, 0, 255].repeat((SIDE * SIDE) as usize);
            crate::Picture::rgba(SIDE, SIDE, pixels).unwrap()
        };
        let stays = picture(255);
        let (mut raster, mut scene) = (Raster::new(), Scene::<()>::default());
        let mut show = |raster: &mut Raster, new: &[crate::Picture]| {
            scene.reset(Rect::new(0., 0., 180., 1.));
            stays.paint(&mut scene, Rect::new(0., 0., SIDE as f32, SIDE as f32));
            for picture in new {
                picture.paint(&mut scene, Rect::new(90., 0., SIDE as f32, SIDE as f32));
            }
            raster.prepare_within(&scene, 1., 60);
            let mut pixels = [0; 180];
            raster.software(&mut pixels, 180, 1);
            [pixels[0] >> 16, pixels[179] >> 16]
        };
        let mut begun = 0;
        for seed in 1..200 {
            let new = [picture(seed)];
            let before = raster.atlas.cursor.generation;
            assert_eq!(show(&mut raster, &new), [255, u32::from(seed)]);
            assert!(raster.atlas.rows() <= 60);
            let after = raster.atlas.cursor.generation;
            begun += usize::from(after != before);
            // The same again, as in a window that rests: it fits, and stays where it is.
            assert_eq!(show(&mut raster, &new), [255, u32::from(seed)]);
            assert_eq!(raster.atlas.cursor.generation, after);
            assert_eq!(raster.stats().atlas_bytes, 0);
            assert!(raster.damage.is_empty());
        }
        assert!((60..=100).contains(&begun), "{begun}");
        // Of a frame with more than there is room for the last pictures are left out.
        let many: Vec<_> = (1..6).map(picture).collect();
        assert_eq!(show(&mut raster, &many), [255, 2]);
        assert!(raster.atlas.rows() <= 60);
    }

    /// Masks of every kind, for a presenter whose texture has room for some of them: the frame has those, and no error.
    #[test]
    fn a_mask_the_texture_has_no_room_for_is_left_out() {
        let disc = crate::Outline::new().circle(12., 12., 12.);
        let disc = crate::Shape::builder(Rect::new(0., 0., 24., 24.))
            .fill(&disc, crate::Fill::NonZero)
            .build();
        // The two with colours take thirteen rows of the texture each, and the others three or four.
        let red = [255, 0, 0, 255].repeat(80 * 80);
        let picture = crate::Picture::rgba(80, 80, red.clone()).unwrap();
        let run = crate::Glyphs::new([(crate::Mask::rgba(80, 80, red).unwrap(), (0, 0))]);
        let paint = |s: &mut Scene<()>, kind: usize, r: Rect| match kind {
            0 => disc.ink(0xffffff).paint(s, r),
            1 => picture.paint(s, r),
            2 => s.glyphs(r.x, r.y, &run, 0xffffff),
            3 => s.label(r.x, r.y - 20., 90., true, 0xffffff, "W"),
            _ => s.goo(0xffffff, 1., 0., [(r, 20.)]),
        };
        let place = |at: usize| ((at % 2) * 100, (at / 2) * 100);
        // Which of these are seen.
        let show = |raster: &mut Raster, kinds: &[usize], rows: u32| {
            let mut scene = Scene::<()>::default();
            reset_text(&mut scene, Rect::new(0., 0., 200., 300.));
            for (at, kind) in kinds.iter().enumerate() {
                let (x, y) = place(at);
                paint(&mut scene, *kind, Rect::new(x as f32, y as f32, 80., 80.));
            }
            raster.prepare_within(&scene, 1., rows);
            assert!(raster.atlas.rows() <= rows, "{kinds:?}");
            let mut pixels = vec![0; 200 * 300];
            raster.software(&mut pixels, 200, 300);
            let seen = |at| {
                let (x, y) = place(at);
                let mut rows = pixels.chunks(200).skip(y).take(80);
                rows.any(|row| row[x..x + 80].iter().any(|pixel| *pixel != 0))
            };
            (0..kinds.len()).map(seen).collect::<Vec<_>>()
        };
        for kind in 0..5 {
            assert_eq!(show(&mut Raster::new(), &[kind], 2), [false], "{kind}");
            assert_eq!(show(&mut Raster::new(), &[kind], 60), [true], "{kind}");
        }
        // What is large does not keep out what is small.
        for small in [0, 3, 4] {
            let mut raster = Raster::new();
            assert_eq!(show(&mut raster, &[1, small], 6), [false, true], "{small}");
        }
        let mut raster = Raster::new();
        assert_eq!(show(&mut raster, &[1], 13), [true]);
        // The one before it is not needed any more, and makes room.
        assert_eq!(show(&mut raster, &[2], 13), [true]);
        // Nor is a frame that is too much begun anew: what it has of the masks stays, and nothing would be gained.
        let generation = raster.atlas.cursor.generation;
        assert_eq!(show(&mut raster, &[1, 2, 0], 13), [false, true, false]);
        assert_eq!(show(&mut raster, &[1, 2, 0], 13), [false, true, false]);
        assert_eq!(raster.atlas.cursor.generation, generation);
        assert_eq!(raster.stats().atlas_bytes, 0);
        // And what was left out is there as soon as it fits.
        assert_eq!(show(&mut raster, &[0, 3, 4], 13), [true; 3]);
        assert_eq!(show(&mut raster, &[1, 2, 0], 60), [true; 3]);
    }

    /// To paint one takes thousands of times as long as to know how large it is, and a text may have the same one many
    /// times, in every frame.
    #[test]
    fn a_coloured_letter_there_is_no_room_for_is_not_painted() {
        const PICTURES: &[u8] = include_bytes!("../draw/tests/fonts/pictures.ttf");
        let face = crate::Typeface::embedded(PICTURES).unwrap();
        let mut scene = Scene::<()>::default();
        let view = Rect::new(0., 0., 400., 100.);
        reset_text(&mut scene, view);
        face.label(&"😀".repeat(50), 80., 0xffffff)
            .paint(&mut scene, view);
        let mut raster = Raster::new();
        for _ in 0..3 {
            raster.prepare_within(&scene, 1., 2);
            assert_eq!(raster.atlas.painted, 0);
            assert!(raster.atlas.lacking.0 > 0);
        }
        raster.prepare_within(&scene, 1., 60);
        assert_eq!((raster.atlas.painted, raster.atlas.lacking.0), (1, 0));
    }

    /// There are as many places in the paint order as a frame has pieces, and what is large may stand at another one in
    /// every frame.
    #[test]
    fn what_is_large_is_not_kept_at_every_place_it_stood_at() {
        const PLACES: usize = 40;
        let long = "a".repeat(1 << 16);
        let view = Rect::new(0., 0., 300., 300.);
        let mut raster = Raster::new();
        let mut scene = Scene::<()>::default();
        for place in 0..PLACES {
            reset_text(&mut scene, view);
            for at in 0..place {
                scene.label(0., at as f32, 12., false, 0, "a");
                scene.goo(0, 0., 0., [(Rect::new(0., 0., 2., 2.), 0.)]);
            }
            scene.label(0., 0., 12., false, 0, &long);
            scene.goo(0, 1., 0., [(Rect::new(0., 0., 250., 250.), 20.)]);
            raster.prepare(&scene, 1.);
        }
        let texts: usize = raster.runs.iter().map(|run| run.text.capacity()).sum();
        assert!(texts < 3 * long.len(), "{texts} bytes of text");
        let masks = raster.goos.kept();
        assert!(masks < 3 * 260 * 260, "{masks} bytes of masks");
        reset_text(&mut scene, view);
        raster.prepare(&scene, 1.);
        assert_eq!(raster.goos.kept(), 0, "there are none any more");
    }

    /// Two windows whose glyphs and pictures together outgrow what is kept for one do not begin anew at every frame.
    #[test]
    fn rasters_that_share_a_large_atlas_settle() {
        let picture = |seed: u8| crate::Picture::rgba(700, 700, vec![seed; 700 * 700 * 4]).unwrap();
        let mut scenes = [Scene::<()>::default(), Scene::default(), Scene::default()];
        for (at, scene) in scenes.iter_mut().enumerate() {
            reset_text(scene, Rect::new(0., 0., 700., 700.));
            picture(at as u8 + 1).paint(scene, Rect::new(0., 0., 700., 700.));
        }
        let mut rasters = [Raster::new(), Raster::new(), Raster::new()];
        let mut atlas = Atlas::default();
        let mut generations = Vec::new();
        for _ in 0..8 {
            for (raster, scene) in rasters.iter_mut().zip(&scenes) {
                std::mem::swap(&mut raster.atlas, &mut atlas);
                raster.prepare(scene, 1.);
                std::mem::swap(&mut raster.atlas, &mut atlas);
                generations.push(atlas.cursor.generation);
            }
        }
        let last = generations[generations.len() - 1];
        let settled = generations.iter().filter(|at| **at == last).count();
        assert!(settled >= 15, "{generations:?}");
    }

    #[test]
    fn atlas_reset_never_reuses_old_indices() {
        let mut raster = Raster::new();
        let mut scene = Scene::<()>::default();
        reset_text(&mut scene, Rect::new(0., 0., 256., 100.));
        scene.label(2., 2., 24., false, 0xffffff, "AVATAR");
        raster.prepare(&scene, 1.);
        let old = raster.atlas.cursor;
        raster.atlas.cursor.used = 3 * 1024 * 1024;
        raster.prepare(&scene, 1.);
        assert_ne!(old.generation, raster.atlas.cursor.generation);
        assert_eq!(raster.stats().labels_built, 1);
        assert_eq!(raster.atlas.cursor.used, old.used);
    }
}
