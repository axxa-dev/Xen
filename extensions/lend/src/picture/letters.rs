//! Texts as the masks of their letters, for a borrower that does not have their face, and drawings as their masks.
//!
//! The engine lays a text out as it does at home and gives its glyphs (D-0054). It puts each of them on whole pixels, so
//! a letter has the same mask wherever it comes again, and a text that moves has the same letters at the same distance.
//! Both cross once and are numbered after that, until the next whole picture.
//!
//! A drawing is kept as a mask at home too. The borrower gets that and not its lines: what a stranger draws can take a
//! rasterizer minutes, and a mask takes what it is large.
use super::{
    own::identity,
    sum::{Keyed, mixed},
    tally,
};
use crate::{
    limits::{Bound, Limits},
    wire::{
        Error,
        paint::{self, Run},
    },
};
use std::{
    collections::HashMap,
    hash::{BuildHasher, Hash, Hasher},
};
use xen::{FontProvider, Glyphs, Mask, Primitive, Raster, Rect, Resource, Scene, Shape, coverage};

/// Letters of the texts that are kept, for each of two generations: several screens of small text.
const KEPT: usize = 1 << 16;
/// Pixels of a drawing that count as much as one of these: a generation has room for a large screen full of them.
const PIXELS: usize = 1 << 8;
/// Masks that are kept. When there are more, every text is laid out anew.
const MASKS: usize = 1 << 16;
/// And their bytes, three times what a picture of the largest screen may bring. Each letter has another mask at another
/// scale, and a borrower can name a new one with every picture it asks for.
const BYTES: usize = 1 << 26;
/// A text of so many bytes and no more pixels is laid out whole, seen or not: then it is the same run wherever it is.
const SHORT: (usize, f32) = (256, 1e6);
/// How many pixels apart the lines are a longer text is cut at. What is seen of it is laid out to the next of them, so
/// that one that moves behind its clip is mostly the one it was.
const GRID: f32 = 512.;

/// A text as it is drawn, in the borrower's pixels.
pub(super) struct Text<'a> {
    pub text: &'a str,
    pub typeface: Option<&'a Resource>,
    pub bold: bool,
    pub ligatures: bool,
    pub weight: u16,
    pub slant: f32,
    pub ink: u32,
    pub px: f32,
    /// Where it begins.
    pub at: (f32, f32),
}

/// What the letters of a text depend on besides what it says and the whole pixel it begins in.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct Style {
    /// Its face, or a run of the application's own; the engine counts the identities of both together.
    face: usize,
    ligatures: bool,
    weight: u16,
    slant: u32,
    px: u32,
    fraction: [u32; 2],
    /// What of it is laid out, see [`window`].
    window: [i32; 4],
    /// Its ink, if a letter has colours of its own: some of them may follow it.
    ink: Option<u32>,
    /// Width and height of a drawing, whose identity is in the place of the face. Nothing for a text.
    size: (u32, u32),
}

/// A mask or a run as the borrower knows it: by a number, from one whole picture to the next.
#[derive(Clone, Copy, Default)]
struct Known {
    since: u32,
    number: u32,
}

#[derive(Clone, Copy)]
struct Letter {
    /// The place of its mask in [`Masks`].
    mask: u32,
    /// Where it is, from the first.
    x: i16,
    y: i16,
}

/// A text that was laid out, or a drawing.
#[derive(Default)]
struct Drawn {
    style: Style,
    text: Box<str>,
    letters: Box<[Letter]>,
    /// The mask of a drawing. It is not among the others: hardly another one is like it, and a chart that moves has a
    /// new one each time.
    drawing: Option<Pixels>,
    /// Where the first of them is, from the whole pixel the text begins in.
    from: (i32, i32),
    /// All of them together, from the first.
    all: tally::Masks,
    known: Known,
}

/// Texts by a number made of what they say and how.
#[derive(Default)]
struct Kept {
    places: HashMap<u64, u32, Keyed>,
    texts: Vec<Drawn>,
    held: usize,
}
impl Kept {
    fn clear(&mut self) {
        self.places.clear();
        self.texts.clear();
        self.held = 0;
    }
}

struct Pixels {
    size: (u32, u32),
    coloured: bool,
    bytes: Box<[u8]>,
}

/// Every mask there is, and what the borrower calls it.
#[derive(Default)]
struct Masks {
    all: Vec<Pixels>,
    known: Vec<Known>,
    /// Their places by a number made of their pixels.
    places: HashMap<u64, u32, Keyed>,
    /// How many crossed since the last whole picture, and their bytes.
    crossed: usize,
    bytes: usize,
    /// Bytes of all that are kept.
    held: usize,
}
impl Masks {
    fn clear(&mut self) {
        self.held = 0;
        self.all.clear();
        self.known.clear();
        self.places.clear();
    }

    /// The place of the mask with these pixels: of the one there is, if there is one.
    fn place(&mut self, size: (u32, u32), coloured: bool, bytes: &[u8]) -> u32 {
        let mut hasher = self.places.hasher().build_hasher();
        hasher.write_u32(size.0 << 1 | u32::from(coloured));
        hasher.write(bytes);
        let mut name = hasher.finish();
        while let Some(place) = self.places.get(&name) {
            let one = &self.all[*place as usize];
            if one.size == size && one.coloured == coloured && *one.bytes == *bytes {
                return *place;
            }
            name = name.wrapping_add(1);
        }
        let place = self.all.len() as u32;
        self.held += bytes.len();
        self.places.insert(name, place);
        self.all.push(Pixels {
            size,
            coloured,
            bytes: bytes.into(),
        });
        self.known.push(Known::default());
        place
    }

    /// Writes the mask at `place`, if the borrower lacks it.
    #[inline]
    fn cross(&mut self, place: u32, since: u32, to: &mut Crossing<'_>) -> Result<(), Error> {
        let known = &mut self.known[place as usize];
        if known.since == since {
            return Ok(());
        }
        let number = self.crossed as u32;
        put(
            &self.all[place as usize],
            &mut self.crossed,
            &mut self.bytes,
            to,
        )?;
        *known = Known { since, number };
        Ok(())
    }
}

/// Writes a mask and counts it, if there is room for one more.
fn put(
    one: &Pixels,
    crossed: &mut usize,
    bytes: &mut usize,
    to: &mut Crossing<'_>,
) -> Result<(), Error> {
    let len = one.bytes.len();
    if *crossed >= paint::MASKS || len > to.room {
        return Err(Error::TooMuch(Bound::Masks));
    }
    to.room -= len;
    *bytes += len;
    *crossed += 1;
    let start = to.out.len();
    paint::put_mask(one.size, one.coloured, &one.bytes, to.out);
    to.brought.push(mixed(&to.out[start..]));
    Ok(())
}

/// Where the masks and the runs go that the borrower lacks.
pub(super) struct Crossing<'a> {
    pub limits: &'a Limits,
    /// Bytes of masks there may be more.
    pub room: usize,
    pub out: &'a mut Vec<u8>,
    /// The numbers of the bytes of what was written.
    pub brought: &'a mut Vec<u64>,
}

/// A run as a piece speaks of it.
#[derive(Clone, Copy)]
pub(super) struct Crossed {
    pub run: u32,
    /// Where its first letter is, from the whole pixel the text begins in.
    pub from: (i32, i32),
    /// All of them together, from there.
    pub all: tally::Masks,
}

/// A frame with nothing but one text in it, and what lays it out.
#[derive(Default)]
struct Sheet {
    raster: Raster,
    scene: Scene<()>,
}
impl Sheet {
    /// Lays the text out with its first line at `x` and `y`.
    fn lay(&mut self, text: &Text<'_>, (x, y): (f32, f32), clip: Rect) {
        self.scene.primitives.clear();
        self.scene.text.clear();
        self.scene.text.push_str(text.text);
        self.scene.primitives.push(Primitive::Text {
            x,
            y,
            size: text.px,
            bold: text.bold,
            typeface: text.typeface.cloned(),
            ligatures: text.ligatures,
            weight: text.weight,
            slant: text.slant,
            range: 0..text.text.len(),
            color: text.ink,
            clip,
        });
        self.raster.prepare(&self.scene, 1.);
    }
}

pub(super) struct Letters {
    /// With the fonts of the application's frame.
    sheet: Sheet,
    fallbacks: Vec<Resource>,
    provider: Option<FontProvider>,
    masks: Masks,
    /// What the names of the texts are made with.
    secret: Keyed,
    /// What is found in the older generation moves to the newer. When that is full, the older is given up.
    now: Kept,
    before: Kept,
    /// Which whole picture the borrower's numbers count from, and what came with it and after it.
    since: u32,
    runs: u32,
    weight: usize,
}

impl Default for Letters {
    fn default() -> Self {
        Self {
            sheet: Sheet::default(),
            fallbacks: Vec::new(),
            provider: None,
            masks: Masks::default(),
            secret: Keyed::default(),
            now: Kept::default(),
            before: Kept::default(),
            since: 1,
            runs: 0,
            weight: 0,
        }
    }
}

impl Letters {
    /// The next picture is a whole one: the borrower begins to count anew.
    pub fn clear(&mut self) {
        // Zero is what was never sent.
        self.since = self.since.wrapping_add(1).max(1);
        (self.masks.crossed, self.masks.bytes) = (0, 0);
        (self.runs, self.weight) = (0, 0);
    }

    /// Bytes of the masks that crossed since the last whole picture.
    pub fn bytes(&self) -> usize {
        self.masks.bytes
    }

    /// What the texts of the frame fall back to, where their own face lacks a letter. Returns whether that is what it
    /// was, so that a text that did not change looks as it did.
    pub fn fonts(&mut self, fallbacks: &[Resource], provider: Option<&FontProvider>) -> bool {
        let same = self.provider.as_ref().map(FontProvider::id) == provider.map(FontProvider::id)
            && self.fallbacks.len() == fallbacks.len()
            && (self.fallbacks.iter().zip(fallbacks)).all(|(a, b)| a.id() == b.id());
        if !same {
            self.fallbacks = fallbacks.to_vec();
            self.provider = provider.cloned();
            self.begin();
            self.now.clear();
            self.before.clear();
        }
        same
    }

    /// An empty frame with the fonts of the application's.
    fn begin(&mut self) {
        let scene = &mut self.sheet.scene;
        scene.reset(Rect::default());
        scene.fallback_fonts.extend_from_slice(&self.fallbacks);
        if let Some(provider) = &self.provider {
            provider.install(scene);
        }
    }

    /// The run of a text, written first if the borrower lacks it, and whether that is how it will stay: a face may still
    /// be looked for. `seen` is what is seen of it: left, top, right and bottom in the pixels it begins in. `None` if
    /// that is nothing.
    pub fn text(
        &mut self,
        text: &Text<'_>,
        seen: [f32; 4],
        to: &mut Crossing<'_>,
    ) -> Result<(Option<Crossed>, bool), Error> {
        if unseen(seen) {
            return Ok((None, true));
        }
        let (at, settled) = self.draw(text, seen);
        Ok((self.cross(at, to)?, settled))
    }

    /// The run an application painted itself, from the whole pixel `at`.
    pub fn given(
        &mut self,
        glyphs: &Glyphs,
        at: (f32, f32),
        seen: [f32; 4],
        to: &mut Crossing<'_>,
    ) -> Result<Option<Crossed>, Error> {
        if unseen(seen) {
            return Ok(None);
        }
        let style = Style {
            face: glyphs.id(),
            window: window([
                seen[0] - at.0,
                seen[1] - at.1,
                seen[2] - at.0,
                seen[3] - at.1,
            ]),
            ..Style::default()
        };
        let name = self.name(&style, "");
        let place = if let Some(place) = self.find(name, &style, "") {
            place
        } else {
            self.make_room();
            let [left, top, right, bottom] = style.window;
            let mut drawn = Drawn {
                style,
                ..Drawn::default()
            };
            let mut letters = Vec::new();
            for (mask, (x, y)) in glyphs.masks() {
                let (width, height) = mask.size();
                let inside = *x < right
                    && *y < bottom
                    && x.saturating_add(width as i32) > left
                    && y.saturating_add(height as i32) > top;
                if inside {
                    let bytes = mask.resource().bytes();
                    let place = self.masks.place(mask.size(), mask.coloured(), bytes);
                    drawn.put(&mut letters, place, mask.size(), (*x, *y));
                }
            }
            drawn.letters = letters.into();
            self.keep(Some(name), drawn)
        };
        self.cross(place, to)
    }

    /// The run of a drawing that is so large and has its corner at the whole pixel `at`: one letter, its mask as the
    /// engine makes it, and of a large one what is near what is seen. `None` if that is nothing, or if it is larger than
    /// the engine draws any.
    pub fn drawing(
        &mut self,
        shape: &Shape,
        size: (u32, u32),
        at: (f32, f32),
        seen: [f32; 4],
        to: &mut Crossing<'_>,
    ) -> Result<Option<Crossed>, Error> {
        let drawn = |side: u32| (1..=Mask::MAX_SIDE).contains(&side);
        if unseen(seen) || !drawn(size.0) || !drawn(size.1) {
            return Ok(None);
        }
        let [left, top, right, bottom] = window([
            seen[0] - at.0,
            seen[1] - at.1,
            seen[2] - at.0,
            seen[3] - at.1,
        ]);
        let window = [
            left.max(0),
            top.max(0),
            right.min(size.0 as i32),
            bottom.min(size.1 as i32),
        ];
        let [left, top, right, bottom] = window;
        if left >= right || top >= bottom {
            return Ok(None);
        }
        let style = Style {
            face: shape.id(),
            window,
            size,
            ..Style::default()
        };
        let name = self.name(&style, "");
        let place = if let Some(place) = self.find(name, &style, "") {
            place
        } else {
            let mut drawn = Drawn {
                style,
                ..Drawn::default()
            };
            if let Some(mut mask) = coverage(shape, size.0, size.1) {
                let part = ((right - left) as u32, (bottom - top) as u32);
                if part != size {
                    let mut near = Vec::with_capacity(part.0 as usize * part.1 as usize);
                    let rows = mask.chunks_exact(size.0 as usize);
                    for row in rows.skip(top as usize).take(part.1 as usize) {
                        near.extend_from_slice(&row[left as usize..right as usize]);
                    }
                    mask = near;
                }
                drawn.from = (left, top);
                drawn.all.put((0, 0), part);
                drawn.drawing = Some(Pixels {
                    size: part,
                    coloured: false,
                    bytes: mask.into(),
                });
            }
            self.keep(Some(name), drawn)
        };
        self.cross(place, to)
    }

    fn cross(&mut self, at: usize, to: &mut Crossing<'_>) -> Result<Option<Crossed>, Error> {
        let drawn = &mut self.now.texts[at];
        let count = drawn.letters.len() + usize::from(drawn.drawing.is_some());
        if count == 0 {
            return Ok(None);
        }
        if drawn.known.since != self.since {
            let weight = self.weight + Run::weight(count);
            if weight > to.limits.runs {
                return Err(Error::TooMuch(Bound::Runs));
            }
            for letter in &drawn.letters {
                self.masks.cross(letter.mask, self.since, to)?;
            }
            let number = self.masks.crossed as u16;
            if let Some(drawing) = &drawn.drawing {
                put(drawing, &mut self.masks.crossed, &mut self.masks.bytes, to)?;
            }
            self.weight = weight;
            let start = to.out.len();
            if drawn.drawing.is_some() {
                paint::put_run([(number, 0, 0)].into_iter(), to.out);
            } else {
                let known = &self.masks.known;
                let letters = (drawn.letters.iter())
                    .map(|one| (known[one.mask as usize].number as u16, one.x, one.y));
                paint::put_run(letters, to.out);
            }
            to.brought.push(mixed(&to.out[start..]));
            drawn.known = Known {
                since: self.since,
                number: self.runs,
            };
            self.runs += 1;
        }
        Ok(Some(Crossed {
            run: drawn.known.number,
            from: drawn.from,
            all: drawn.all,
        }))
    }

    /// The place among the texts of now of one with these letters, laid out if there is none.
    fn draw(&mut self, text: &Text<'_>, seen: [f32; 4]) -> (usize, bool) {
        let from = (text.at.0.floor(), text.at.1.floor());
        let fraction = [text.at.0 - from.0, text.at.1 - from.1];
        // The engine lays nothing out left of the first pixel or above it. Glyphs reach that far back at most.
        let margin = (text.px * 4.).ceil();
        let len = text.text.len();
        let short = len <= SHORT.0 && len as f32 * text.px * text.px <= SHORT.1;
        let window = if short {
            WHOLE
        } else {
            // Where the text does not reach there is nothing to cut, wherever it moves. A guess is enough: one that is
            // wrong lays out more than is seen, or cuts where nothing is.
            let ends = text.text.bytes().filter(|byte| *byte == b'\n').count();
            let (wide, high) = (len as f32 * text.px, (ends + 1) as f32 * text.px * 2.);
            let low = |v: f32| if v <= -margin { f32::NEG_INFINITY } else { v };
            let far = |v: f32, end: f32| if v >= end { f32::INFINITY } else { v };
            window([
                low(seen[0] - from.0),
                low(seen[1] - from.1),
                far(seen[2] - from.0, wide),
                far(seen[3] - from.1, high),
            ])
        };
        let mut style = Style {
            face: identity(text.typeface, text.bold),
            ligatures: text.ligatures,
            weight: text.weight,
            slant: text.slant.to_bits(),
            px: text.px.to_bits(),
            fraction: fraction.map(f32::to_bits),
            window,
            ink: None,
            size: (0, 0),
        };
        let plain = self.name(&style, text.text);
        if let Some(at) = self.find(plain, &style, text.text) {
            return (at, true);
        }
        style.ink = Some(text.ink);
        let inked = self.name(&style, text.text);
        if let Some(at) = self.find(inked, &style, text.text) {
            return (at, true);
        }
        self.make_room();
        let [left, top, right, bottom] = window.map(|v| v as f32);
        let corner = (left.max(-margin), top.max(-margin));
        let across = |from: f32, to: f32| (to - from).clamp(0., 1e6);
        let clip = Rect::new(0., 0., across(corner.0, right), across(corner.1, bottom));
        let at = (fraction[0] - corner.0, fraction[1] - corner.1);
        self.sheet.lay(text, at, clip);
        let mut drawn = Drawn::default();
        let mut letters = Vec::with_capacity(text.text.len());
        let mut coloured = false;
        for glyph in self.sheet.raster.glyphs() {
            coloured |= glyph.ink.is_none();
            let place = self
                .masks
                .place(glyph.size, glyph.ink.is_none(), glyph.pixels);
            let at = (glyph.at.0 + corner.0 as i32, glyph.at.1 + corner.1 as i32);
            drawn.put(&mut letters, place, glyph.size, at);
        }
        drawn.letters = letters.into();
        if self.sheet.scene.fonts_pending() {
            self.begin();
            return (self.keep(None, drawn), false);
        }
        let name = if coloured { inked } else { plain };
        style.ink = style.ink.filter(|_| coloured);
        drawn.style = style;
        drawn.text = text.text.into();
        (self.keep(Some(name), drawn), true)
    }

    fn name(&self, style: &Style, text: &str) -> u64 {
        let mut hasher = self.secret.build_hasher();
        style.hash(&mut hasher);
        hasher.write(text.as_bytes());
        hasher.finish()
    }

    fn find(&mut self, name: u64, style: &Style, text: &str) -> Option<usize> {
        let same = |drawn: &Drawn| drawn.style == *style && *drawn.text == *text;
        if let Some(at) = self.now.places.get(&name) {
            let at = *at as usize;
            return same(&self.now.texts[at]).then_some(at);
        }
        let at = *self.before.places.get(&name)? as usize;
        let drawn = &mut self.before.texts[at];
        if !same(drawn) {
            return None;
        }
        let drawn = std::mem::take(drawn);
        self.before.places.remove(&name);
        Some(self.keep(Some(name), drawn))
    }

    /// Keeps a text and says where. One without a name is not found again.
    fn keep(&mut self, name: Option<u64>, drawn: Drawn) -> usize {
        let pixels = drawn.drawing.as_ref().map_or(0, |one| one.bytes.len());
        let cost = drawn.letters.len() + drawn.text.len() / 16 + pixels / PIXELS + 1;
        if self.now.held + cost > KEPT {
            std::mem::swap(&mut self.now, &mut self.before);
            self.now.clear();
        }
        self.now.held += cost;
        let at = self.now.texts.len();
        self.now.texts.push(drawn);
        if let Some(name) = name {
            self.now.places.insert(name, at as u32);
        }
        at
    }

    /// Begins anew when there are too many masks: which of them are in use nobody counts.
    fn make_room(&mut self) {
        if self.masks.all.len() > MASKS || self.masks.held > BYTES {
            self.masks.clear();
            self.now.clear();
            self.before.clear();
        }
    }
}

impl Drawn {
    /// Puts a letter at the end. No view is so large that one that is further from the first is seen with it.
    fn put(&mut self, letters: &mut Vec<Letter>, mask: u32, size: (u32, u32), at: (i32, i32)) {
        if letters.is_empty() {
            self.from = at;
        }
        let (x, y) = (at.0.checked_sub(self.from.0), at.1.checked_sub(self.from.1));
        let near = |v: Option<i32>| v.and_then(|v| i16::try_from(v).ok());
        if let (Some(x), Some(y)) = (near(x), near(y)) {
            letters.push(Letter { mask, x, y });
            self.all.put((x.into(), y.into()), size);
        }
    }
}

/// All of a text: what [`window`] says of one that ends nowhere.
const WHOLE: [i32; 4] = [i32::MIN, i32::MIN, i32::MAX, i32::MAX];

fn unseen([left, top, right, bottom]: [f32; 4]) -> bool {
    left >= right || top >= bottom
}

/// What of a text is laid out, if so much of it is seen from the pixel it begins in: to the next lines of the grid.
/// What has no end stays without.
fn window([left, top, right, bottom]: [f32; 4]) -> [i32; 4] {
    // What is beyond every number is the last there is.
    let low = |v: f32| ((v / GRID).floor() * GRID) as i32;
    let high = |v: f32| ((v / GRID).ceil() * GRID) as i32;
    [low(left), low(top), high(right), high(bottom)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_that_are_others_each_time_are_not_all_kept() {
        const SIDE: u32 = 1024;
        let limits = Limits::default();
        let mut letters = Letters::default();
        for turn in 0..80 {
            let mut pixels = vec![7; (SIDE * SIDE) as usize];
            pixels[0] = turn;
            let mask = Mask::coverage(SIDE, SIDE, pixels).unwrap();
            let (mut out, mut brought) = (Vec::new(), Vec::new());
            let to = &mut Crossing {
                limits: &limits,
                room: usize::MAX,
                out: &mut out,
                brought: &mut brought,
            };
            let seen = [0., 0., SIDE as f32, SIDE as f32];
            let run = letters.given(&Glyphs::new([(mask, (0, 0))]), (0., 0.), seen, to);
            assert!(run.unwrap().is_some());
            // What was given up is not taken for one that the borrower has.
            assert!(
                out.len() > (SIDE * SIDE) as usize,
                "mask {turn} was not sent"
            );
            let kept = letters.masks.all.iter().map(|one| one.bytes.len());
            let kept: usize = kept.sum();
            assert!(kept <= BYTES + (SIDE * SIDE) as usize, "{kept} bytes");
        }
    }
}
