//! Glyphs as pixels: given out of a prepared text, and set down as they are given (D-0054).
use super::{RGBA, Raster, TextKey, TextRun, lines};
use crate::Glyphs;

/// One glyph of a prepared text: its pixels, and where they are put. [`Raster::glyphs`] gives them out.
///
/// Everything is in physical pixels, from the corner of the scene.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Glyph<'a> {
    /// The left and the top edge of its mask. They are always whole, so equal glyphs have equal pixels wherever they
    /// stand.
    pub at: (i32, i32),
    /// Width and height of its mask.
    pub size: (u32, u32),
    /// Left, top, right and bottom of what the clip of the text leaves of it. Never empty.
    pub seen: [i32; 4],
    /// The mask, row by row from the top and nothing between: one byte of coverage for each pixel, or red, green,
    /// blue and alpha, not multiplied, for a glyph that has colours of its own.
    pub pixels: &'a [u8],
    /// The ink the coverage is drawn in, `0xRRGGBB`. `None` for a glyph that has colours of its own.
    pub ink: Option<u32>,
}

impl Raster {
    /// The glyphs of the texts in the scene that was prepared last, in paint order, and those of the runs that were
    /// given as [masks](crate::Mask). [`software`](Self::software) draws a text by putting each of them over what is
    /// there, so whoever has them can draw it too, without its face: [`Glyphs`] paints them.
    ///
    /// It may be called any number of times after [`prepare`](Self::prepare), and before the first there is nothing
    /// to give. The pixels are the ones of the scale given to it. A glyph that is not seen is left out, and so is
    /// what the scene has besides texts. A glyph inside a layer or a rounded clip is given as it is there, before
    /// the group is put over what is under it.
    pub fn glyphs(&self) -> impl Iterator<Item = Glyph<'_>> {
        let slots = |run: &TextRun| self.instances.get(run.start..run.end);
        let slots = self.runs.iter().filter_map(slots).flatten();
        slots.filter_map(|slot| {
            let [offset, stride] = slot.mask;
            let (coloured, width) = (stride & RGBA != 0, stride & !RGBA);
            let [left, top, _, bottom] = slot.rect;
            let height = if coloured { slot.radius } else { bottom - top } as u32;
            // A slot that was kept free has no pixels.
            let len = (width * height) as usize * if coloured { 4 } else { 1 };
            let pixels = self.atlas.pixels.get(offset as usize..)?.get(..len)?;
            (len > 0).then(|| Glyph {
                at: (left as i32, top as i32),
                size: (width, height),
                seen: slot.bounds.map(|edge| edge as i32),
                pixels,
                ink: (!coloured).then_some(slot.color & 0x00ff_ffff),
            })
        })
    }

    /// Prepares run `index` of the frame from the masks of `run`, set down from the whole pixel `at` of the surface.
    pub(super) fn prepare_glyphs(
        &mut self,
        index: usize,
        run: &Glyphs,
        at: (f32, f32),
        clip: [f32; 4],
        color: u32,
    ) {
        let key = TextKey {
            x: at.0,
            y: at.1,
            color,
            clip,
            ..TextKey::default()
        };
        if let Some(old) = self.runs.get(index)
            && old.start == self.used
            && old.key == key
            && old.masks == run.id()
        {
            self.used = old.end;
            self.stats.labels_reused += 1;
            return;
        }
        self.stats.labels_built += 1;
        let start = self.used;
        let style = lines::Style::masks(run.id());
        let live = self.instances.len();
        let line_key = lines::Lines::key(&style, "");
        if let Some(laid) = self.lines.find(line_key, &style, "", live) {
            self.stats.labels_placed += 1;
            self.emit_glyphs(&laid.glyphs, at, clip, color);
        } else {
            let mut placed = std::mem::take(&mut self.lines.scratch);
            placed.clear();
            let atlas = &mut self.atlas;
            placed.extend(run.masks().iter().filter_map(|(mask, (left, top))| {
                let pixels = mask.resource();
                let offset = atlas.image(pixels.id(), pixels.bytes())?;
                let (width, height) = mask.size();
                Some(lines::Placed {
                    left: *left as f32,
                    top: *top as f32,
                    width,
                    height,
                    offset,
                    picture: mask.coloured(),
                })
            }));
            let whole = placed.len() == run.masks().len();
            self.emit_glyphs(&placed, at, clip, color);
            self.lines.scratch = placed;
            if !whole {
                // The next frame asks for the masks there was no room for.
                self.end_run(index, start, key, "").masks = 0;
                return;
            }
            self.lines.keep(line_key, style, "", live);
        }
        self.end_run(index, start, key, "").masks = run.id();
    }
}
