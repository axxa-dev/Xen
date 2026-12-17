//! Coverage belongs to a face, not to the scalar being looked up. Only
//! populated 256-codepoint pages are kept: a 4-byte key and 32 bytes of bits.
use std::collections::BTreeMap;
use std::sync::OnceLock;
use ttf_parser::Face;
use xen::{Resource, Typeface};

// CFF has no glyph-header bounds. Decoding every CharString would turn a
// single large CJK face into a frame stall. Keep a safe borrow of the shared
// file only for a selected CFF face, to verify just the requested outlines.
self_cell::self_cell!(
    struct Selected {
        owner: Resource,
        #[covariant]
        dependent: Face,
    }
);

#[derive(Default)]
pub(super) struct Coverage {
    pages: Box<[(u32, [u32; 8])]>,
    cff: Option<OnceLock<Option<Selected>>>,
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
        let Ok(face) = ttf_parser::Face::parse(bytes, member) else {
            return Self::default();
        };
        let tables = face.tables();
        let Some(cmap) = tables.cmap else {
            return Self::default();
        };
        if tables.glyf.is_none() && tables.cff.is_none() && tables.cff2.is_none() {
            return Self::default();
        }
        let mut pages = BTreeMap::<u32, [u32; 8]>::new();
        for table in cmap.subtables.into_iter().filter(|t| t.is_unicode()) {
            table.codepoints(|cp| {
                let Some(ch) = char::from_u32(cp) else { return };
                let bits = &mut pages.entry(cp >> 8).or_default()[((cp >> 5) & 7) as usize];
                let bit = 1 << (cp & 31);
                if *bits & bit == 0
                    && let Some(glyph) = face.glyph_index(ch)
                    && glyph.0 != 0
                    && tables.glyf.as_ref().is_none_or(|glyf| {
                        glyf.bbox(glyph)
                            .is_some_and(|b| b.x_max > b.x_min && b.y_max > b.y_min)
                    })
                {
                    *bits |= bit;
                }
            });
        }
        Self {
            pages: pages
                .into_iter()
                .filter(|(_, bits)| *bits != [0; 8])
                .collect(),
            cff: tables.glyf.is_none().then(OnceLock::new),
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
            Selected::try_new(Resource::from(face.clone()), |r| {
                Face::parse(r.bytes(), r.index())
            })
            .ok()
        });
        selected.as_ref().is_some_and(|selected| {
            let font = selected.borrow_dependent();
            font.glyph_index(ch)
                .and_then(|id| font.glyph_bounding_box(id))
                .is_some_and(|b| b.x_max > b.x_min && b.y_max > b.y_min)
        })
    }
}
