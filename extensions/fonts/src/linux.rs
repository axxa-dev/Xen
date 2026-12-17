//! Native Fontconfig performs desktop substitutions and charset filtering.
//! It does not choose the winner: application rank still has precedence.
use fontconfig::{CharSet, Fontconfig, ObjectSet, Pattern};
use std::{collections::HashMap, ffi::CString, path::PathBuf};

pub(super) fn generic(name: &str) -> Option<String> {
    let fc = Fontconfig::new()?;
    let mut pattern = Pattern::new(&fc).ok()?;
    pattern
        .add_string(c"family", &CString::new(name).ok()?)
        .ok()?;
    let matched = pattern.font_match().ok()?;
    Some(matched.get_string(c"family").ok()?.to_owned())
}

type FileMember = (PathBuf, u32);

// The result of FcFontMatch alone would reorder candidates and may return an
// unrelated default for a missing scalar. FcFontList filters by charset instead.
fn visit(ch: Option<char>, mut visit: impl FnMut(FileMember)) -> Option<()> {
    let fc = Fontconfig::new()?;
    let mut pattern = Pattern::new(&fc).ok()?;
    if let Some(ch) = ch {
        let mut charset = CharSet::new(&fc).ok()?;
        charset.add_char(ch).ok()?;
        pattern.add_charset(charset).ok()?;
    }
    let mut fields = ObjectSet::new(&fc).ok()?;
    fields.add(c"file").ok()?;
    fields.add(c"index").ok()?;
    let fonts = fontconfig::list_fonts(&pattern, Some(&fields)).ok()?;
    for font in fonts.iter() {
        // Fontconfig stores a named variation in the high 16 bits.
        visit((
            PathBuf::from(font.filename().ok()?),
            font.face_index().ok()? as u32 & 0xffff,
        ));
    }
    Some(())
}

pub(super) struct Filter {
    positions: HashMap<FileMember, Option<usize>>,
    other: Vec<usize>,
}
impl Filter {
    pub(super) fn new(db: &fontdb::Database, ordered: &[super::Candidate]) -> Option<Self> {
        let mut positions = HashMap::new();
        visit(None, |key| {
            positions.insert(key, None);
        })?;
        let mut other = Vec::new();
        for (i, candidate) in ordered.iter().enumerate() {
            if let Some((fontdb::Source::File(path), index)) = db.face_source(candidate.id)
                && let Some(slot @ None) = positions.get_mut(&(path, index))
            {
                *slot = Some(i);
            } else {
                // Memory faces, extra directories and anything unknown to
                // Fontconfig must remain in the ordinary ranked walk.
                other.push(i);
            }
        }
        Some(Self { positions, other })
    }

    pub(super) fn matching(&self, ch: char) -> Option<Vec<usize>> {
        let mut matches = self.other.clone();
        visit(Some(ch), |key| {
            if let Some(Some(i)) = self.positions.get(&key) {
                matches.push(*i);
            }
        })?;
        matches.sort_unstable();
        matches.dedup();
        Some(matches)
    }
}
