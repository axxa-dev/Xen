//! Laid-out text, kept by what it says and how it looks instead of by its place in the scene (D-0045).
use std::{
    collections::HashMap,
    hash::{BuildHasher, Hasher, RandomState},
    sync::{Arc, LazyLock},
};

/// What the masks and the places of the glyphs depend on, apart from the text. The colour, the clip and the whole
/// pixel the text starts at are not part of it: they are applied when the glyphs are emitted.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Style {
    pub face: usize,
    pub bold: bool,
    pub ligatures: bool,
    pub weight: u16,
    pub slant: u32,
    pub px: u32,
    /// How far into its first pixel the text starts, across and down.
    pub fraction: [u32; 2],
}
impl Style {
    /// Of the run of masks with this identity, which no face has: they look as they are, and always start on a whole
    /// pixel.
    pub fn masks(id: usize) -> Self {
        Self {
            face: id,
            bold: false,
            ligatures: false,
            weight: 0,
            slant: 0,
            px: 0,
            fraction: [0; 2],
        }
    }
}

/// One visible glyph: its pixels from the first pixel of the text, and its mask in the atlas.
#[derive(Clone, Copy)]
pub(super) struct Placed {
    pub left: f32,
    pub top: f32,
    pub width: u32,
    pub height: u32,
    pub offset: u32,
    /// It has colours of its own: the mask is an image.
    pub picture: bool,
}

pub(super) struct Laid {
    style: Style,
    text: Box<str>,
    pub glyphs: Box<[Placed]>,
}

/// The least a generation holds, in glyphs: a page of text that comes and goes in a small window.
const LEAST: usize = 1 << 13;

/// Two generations bound the memory without a clock, as for shaped lines: what is found in the older one moves to
/// the newer, and when the newer one is full the older is dropped. The bound follows what is on screen.
#[derive(Default)]
pub(super) struct Lines {
    now: HashMap<u64, Arc<Laid>, Keyed>,
    before: HashMap<u64, Arc<Laid>, Keyed>,
    glyphs: usize,
    /// Reused while a text is laid out.
    pub scratch: Vec<Placed>,
}

impl Lines {
    pub fn key(style: &Style, text: &str) -> u64 {
        let mut hasher = Fast.build_hasher();
        std::hash::Hash::hash(style, &mut hasher);
        hasher.write(text.as_bytes());
        hasher.finish()
    }

    /// The text laid out before, or nothing. Two texts with one key are told apart by comparing them.
    pub fn find(&mut self, key: u64, style: &Style, text: &str, live: usize) -> Option<Arc<Laid>> {
        let same = |laid: &&Arc<Laid>| laid.style == *style && *laid.text == *text;
        if let Some(laid) = self.now.get(&key).filter(same) {
            return Some(laid.clone());
        }
        let laid = self.before.get(&key).filter(same)?.clone();
        self.before.remove(&key);
        self.put(key, laid.clone(), live);
        Some(laid)
    }

    /// Keep what `scratch` holds as the layout of `text`; `live` is the number of glyphs on screen.
    pub fn keep(&mut self, key: u64, style: Style, text: &str, live: usize) {
        let glyphs = self.scratch.as_slice().into();
        self.put(
            key,
            Arc::new(Laid {
                style,
                text: text.into(),
                glyphs,
            }),
            live,
        );
    }

    fn put(&mut self, key: u64, laid: Arc<Laid>, live: usize) {
        // An entry costs its glyphs and its text; an empty one still costs one.
        let cost = laid.glyphs.len() + laid.text.len() / 16 + 1;
        let limit = live.saturating_mul(2).max(LEAST);
        if cost > limit {
            return;
        }
        if self.glyphs + cost > limit {
            // The older map keeps its room, so a steady stream of new text allocates no tables.
            std::mem::swap(&mut self.now, &mut self.before);
            self.now.clear();
            self.glyphs = 0;
        }
        self.glyphs += cost;
        self.now.insert(key, laid);
    }

    /// The masks moved or the fallbacks changed: nothing laid out before may be used.
    pub fn clear(&mut self) {
        self.now.clear();
        self.before.clear();
        self.glyphs = 0;
    }

    #[cfg(test)]
    pub fn kept(&self) -> usize {
        self.now.len() + self.before.len()
    }
}

/// Passes a key that is already a hash.
#[derive(Clone, Copy, Default)]
pub(super) struct Keyed;
impl BuildHasher for Keyed {
    type Hasher = Key;
    fn build_hasher(&self) -> Key {
        Key(0)
    }
}
pub(super) struct Key(u64);
impl Hasher for Key {
    fn write(&mut self, _: &[u8]) {
        unreachable!("only whole keys are hashed");
    }
    fn write_u64(&mut self, key: u64) {
        self.0 = key;
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

/// A short hash for keys looked up once per glyph or per text and frame, seeded once per process so that text
/// from outside cannot be written to collide.
#[derive(Clone, Copy, Default)]
pub(super) struct Fast;
impl BuildHasher for Fast {
    type Hasher = Fold;
    fn build_hasher(&self) -> Fold {
        static SEED: LazyLock<[u64; 2]> =
            LazyLock::new(|| [1u8, 2].map(|part| RandomState::new().hash_one(part) | 1));
        let [state, factor] = *SEED;
        Fold { state, factor }
    }
}
pub(super) struct Fold {
    state: u64,
    factor: u64,
}
impl Fold {
    fn add(&mut self, word: u64) {
        let wide = u128::from(self.state ^ word) * u128::from(self.factor);
        self.state = (wide as u64 ^ (wide >> 64) as u64).wrapping_add(self.factor.rotate_left(23));
    }
}
impl Hasher for Fold {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.add(u64::from_le_bytes(*word));
        }
        let mut last = [0; 8];
        last[..rest.len()].copy_from_slice(rest);
        self.add(u64::from_le_bytes(last));
        self.add(bytes.len() as u64);
    }
    fn write_u8(&mut self, value: u8) {
        self.add(value.into());
    }
    fn write_u16(&mut self, value: u16) {
        self.add(value.into());
    }
    fn write_u32(&mut self, value: u32) {
        self.add(value.into());
    }
    fn write_u64(&mut self, value: u64) {
        self.add(value);
    }
    fn write_usize(&mut self, value: usize) {
        self.add(value as u64);
    }
    fn finish(&self) -> u64 {
        let wide = u128::from(self.state) * u128::from(self.factor);
        wide as u64 ^ (wide >> 64) as u64
    }
}
