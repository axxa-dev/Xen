//! Coverage belongs to a face, not to the scalar being looked up. Only
//! populated 256-codepoint pages are kept: a 4-byte key and 32 bytes of bits.
use read_fonts::{
    FontRef, TableProvider,
    model::{Blob, Font},
    tables::cmap::CmapIterLimits,
};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};
use xen_draw::Typeface;
use xen_scene::Resource;

// CFF has no glyph-header bounds. Decoding every CharString would turn a
// single large CJK face into a frame stall. Keep a safe borrow of the shared
// file only for a selected CFF face, to verify just the requested outlines.
struct Selected(Resource);
impl AsRef<[u8]> for Selected {
    fn as_ref(&self) -> &[u8] {
        self.0.bytes()
    }
}

#[derive(Default)]
pub(super) struct Coverage {
    pages: Box<[(u32, [u32; 8])]>,
    cff: Option<OnceLock<Option<Font>>>,
}

#[cfg(test)]
thread_local! { static INSPECTIONS:std::cell::Cell<usize>=const {std::cell::Cell::new(0)}; }
#[cfg(test)]
pub(super) fn inspections() -> usize {
    INSPECTIONS.get()
}

impl Coverage {
    pub(super) fn read(bytes: &[u8], member: u32) -> Self {
        #[cfg(test)]
        INSPECTIONS.set(INSPECTIONS.get() + 1);
        let Ok(face) = FontRef::from_index(bytes, member) else {
            return Self::default();
        };
        let (Ok(cmap), Ok(maxp)) = (face.cmap(), face.maxp()) else {
            return Self::default();
        };
        let Some((_, _, table)) = cmap.best_subtable() else {
            return Self::default();
        };
        let glyf = face.glyf().ok().zip(face.loca(None).ok());
        if glyf.is_none() && face.cff().is_err() && face.cff2().is_err() {
            return Self::default();
        }
        let mut pages = BTreeMap::<u32, [u32; 8]>::new();
        let limits = CmapIterLimits {
            max_char: char::MAX as u32,
            glyph_count: u32::from(maxp.num_glyphs()),
        };
        for (cp, glyph) in table.iter_with_limits(limits) {
            if glyph.to_u32() == 0 || char::from_u32(cp).is_none() {
                continue;
            }
            if let Some((glyf, loca)) = &glyf
                && !loca
                    .get(glyph, glyf)
                    .and_then(|entry| entry.into_glyph())
                    .is_some_and(|g| g.x_max() > g.x_min() && g.y_max() > g.y_min())
            {
                continue;
            }
            pages.entry(cp >> 8).or_default()[((cp >> 5) & 7) as usize] |= 1 << (cp & 31);
        }
        Self {
            pages: pages.into_iter().collect(),
            cff: glyf.is_none().then(OnceLock::new),
        }
    }

    pub(super) fn contains(&self, ch: char) -> bool {
        let cp = ch as u32;
        self.pages
            .binary_search_by_key(&(cp >> 8), |(page, _)| *page)
            .is_ok_and(|i| self.pages[i].1[((cp >> 5) & 7) as usize] & (1 << (cp & 31)) != 0)
    }

    pub(super) fn has_outline(&self, face: &Typeface, ch: char) -> bool {
        let Some(cell) = &self.cff else { return true };
        let selected = cell.get_or_init(|| {
            let data = Resource::from(face.clone());
            let index = data.index();
            Font::new(Blob::Shared(Arc::new(Selected(data))), index)
        });
        selected.as_ref().is_some_and(|font| {
            font.charmap()
                .map_unicode(ch)
                .and_then(|id| font.outline_glyphs().get(id)?.extents().ok())
                .is_some_and(|b| b.width > 0. && b.height > 0.)
        })
    }
}
