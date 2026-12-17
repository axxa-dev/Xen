#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![doc = include_str!("../README.md")]
use fontdb::{Database, ID, Source};
pub use fontdb::{FaceInfo, Family, Style, Weight};
use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    task::Poll,
};
use xen::Typeface;

#[cfg(any(test, target_os = "android"))]
mod android;
mod coverage;
use coverage::Coverage;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(test)]
mod tests;

type Rank = dyn Fn(&FaceInfo) -> Option<i32> + Send + Sync;
const DEFAULT_FILE_LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy)]
struct Member {
    id: ID,
    weight: u16,
    italic: bool,
}

impl From<&FaceInfo> for Member {
    fn from(face: &FaceInfo) -> Self {
        Self {
            id: face.id,
            weight: face.weight.0,
            italic: face.style != Style::Normal,
        }
    }
}

/// A snapshot of the application's font sources. Default is empty. Construct
/// and configure this outside rendering, then keep the selected faces and
/// the provider rather than rediscovering fonts each frame.
#[derive(Default)]
pub struct Fonts {
    db: Database,
    aliases: HashMap<String, (String, Option<u16>)>,
    named: HashMap<String, Vec<Member>>,
    order: HashMap<ID, usize>,
    rank: Option<Box<Rank>>,
    file_limit: Option<u64>,
    inspection_limit: Option<NonZeroUsize>,
    #[cfg(target_os = "linux")]
    system: bool,
    #[cfg(target_os = "linux")]
    skip_charset_filter: bool,
    files: HashMap<PathBuf, Option<Arc<[u8]>>>,
    loaded: HashMap<ID, Option<Typeface>>,
}

impl Fonts {
    /// Discover system and user fonts with fontdb (including Linux fontconfig).
    /// On Android read the platform family lists and scan the system and product
    /// font directories. Inaccessible directories simply contribute no faces.
    pub fn system() -> Self {
        let mut fonts = Self::default();
        #[cfg(not(target_os = "android"))]
        fonts.db.load_system_fonts();
        #[cfg(target_os = "linux")]
        {
            fonts.system = true;
        }
        #[cfg(target_os = "android")]
        android::discover(&mut fonts);
        fonts
    }

    /// Scan another directory recursively. Returns the number of face records
    /// added. A missing or unreadable directory, like an empty one, adds zero.
    pub fn add_dir(&mut self, path: impl AsRef<Path>) -> usize {
        let before = self.db.len();
        self.db.load_fonts_dir(path);
        self.db.len() - before
    }

    /// Register the usable members of an in-memory font or collection. Pass an
    /// Arc of bytes to share its allocation with the database and all faces.
    /// Returns an error if no member has both metadata and a readable face.
    pub fn add_font(&mut self, bytes: impl Into<Arc<[u8]>>) -> Result<usize, &'static str> {
        let bytes = bytes.into();
        let mut count = 0;
        for id in self
            .db
            .load_font_source(Source::Binary(Arc::new(bytes.clone())))
        {
            let index = self.db.face(id).expect("newly registered face").index;
            if let Ok(face) = Typeface::from_index(bytes.clone(), index) {
                self.loaded.insert(id, Some(face));
                count += 1;
            } else {
                self.db.remove_face(id);
            }
        }
        if count == 0 {
            Err("no usable OpenType face")
        } else {
            Ok(count)
        }
    }

    /// Map a name (including a CSS generic such as “monospace”) to a family.
    /// A mapping replaces the platform choice; aliases do not recursively expand.
    pub fn alias(&mut self, name: &str, family: &str) {
        self.aliases
            .insert(name.to_owned(), (family.to_owned(), None));
    }

    /// Override candidate preference within each requested family and for
    /// fallback. Lower ranks win; None excludes a face. Ties use the default
    /// order. The hook runs on queries and once at the first fallback lookup.
    pub fn set_rank(&mut self, rank: impl Fn(&FaceInfo) -> Option<i32> + Send + Sync + 'static) {
        self.rank = Some(Box::new(rank));
    }

    /// Bound each future file read in bytes (default 64 MiB). Configure before
    /// querying. This does not limit in-memory sources or metadata discovery.
    pub fn set_file_limit(&mut self, bytes: u64) {
        self.file_limit = Some(bytes);
    }

    fn rank(&self, face: &FaceInfo) -> Option<i32> {
        self.rank.as_ref().map_or(Some(0), |rank| rank(face))
    }

    /// Try families in order, then rank, normal stretch, style and nearest weight (1–1000).
    /// A variable face also receives the requested weight. If no italic design
    /// is available, Xen applies its usual italic variation or outline shear.
    /// No match or no readable member returns None.
    pub fn query(
        &mut self,
        families: &[Family<'_>],
        weight: u16,
        italic: bool,
    ) -> Option<Typeface> {
        for &family in families {
            let key = match family {
                Family::Name(name) => name,
                Family::Monospace => "monospace",
                Family::Serif => "serif",
                Family::SansSerif => "sans-serif",
                Family::Cursive => "cursive",
                Family::Fantasy => "fantasy",
            };
            // Only pay for the requested generic, never for a named query or
            // for constructing a fallback provider.
            #[cfg(target_os = "linux")]
            if self.system
                && !matches!(family, Family::Name(_))
                && !self.aliases.contains_key(key)
                && let Some(name) = linux::generic(key)
                && self
                    .db
                    .faces()
                    .any(|f| f.families.iter().any(|(s, _)| s == &name))
            {
                self.alias(key, &name);
            }
            let alias = self.aliases.get(key);
            let weight = alias.and_then(|(_, w)| *w).unwrap_or(weight).clamp(1, 1000);
            let name = alias.map_or(key, |(name, _)| name.as_str());
            let candidates = if let Some(configured) = self.named.get(name) {
                configured.clone()
            } else {
                let requested = if alias.is_some() {
                    name
                } else {
                    self.db.family_name(&family)
                };
                let mut matches: Vec<Member> = self
                    .db
                    .faces()
                    .filter(|face| {
                        face.families
                            .iter()
                            .any(|(n, _)| n.eq_ignore_ascii_case(requested))
                    })
                    .map(Member::from)
                    .collect();
                // A configured generic can name an uninstalled family. Do not
                // silently substitute a proportional face for a fixed pitch one.
                if matches.is_empty() && alias.is_none() && family == Family::Monospace {
                    matches.extend(
                        self.db
                            .faces()
                            .filter(|face| face.monospaced)
                            .map(Member::from),
                    );
                }
                matches
            };
            let mut eligible: Vec<_> = candidates
                .into_iter()
                .filter_map(|m| {
                    let face = self.db.face(m.id)?;
                    Some((
                        (
                            self.rank(face)?,
                            face.stretch != fontdb::Stretch::Normal,
                            m.italic != italic,
                            m.weight.abs_diff(weight),
                        ),
                        m.id,
                    ))
                })
                .collect();
            eligible.sort_by_key(|(key, _)| *key);
            for (_, id) in eligible {
                if let Some(face) = self.load(id) {
                    return Some(face.weight(weight).italic(italic));
                }
            }
        }
        None
    }

    fn load(&mut self, id: ID) -> Option<Typeface> {
        self.loaded
            .entry(id)
            .or_insert_with(|| {
                // In-memory faces were installed directly by add_font. Collection
                // members from disk have separate identities but share one read.
                let (Source::File(path), index) = self.db.face_source(id)? else {
                    return None;
                };
                let limit = self.file_limit.unwrap_or(DEFAULT_FILE_LIMIT);
                let bytes = self
                    .files
                    .entry(path)
                    .or_insert_with_key(|path| {
                        let file = File::open(path).ok()?;
                        let meta = file.metadata().ok()?;
                        if !meta.is_file() || meta.len() > limit {
                            return None;
                        }
                        let mut bytes = Vec::with_capacity(meta.len().try_into().ok()?);
                        file.take(limit.saturating_add(1))
                            .read_to_end(&mut bytes)
                            .ok()?;
                        (bytes.len() as u64 <= limit).then(|| Arc::from(bytes))
                    })
                    .as_ref()?;
                Typeface::from_index(bytes.clone(), index).ok()
            })
            .clone()
    }

    /// Choose the maximum number of previously uninspected faces per lookup.
    /// Two by default. A positive limit ensures even a full miss makes progress.
    pub fn set_inspection_limit(&mut self, faces: NonZeroUsize) {
        self.inspection_limit = Some(faces);
    }

    /// Use native Fontconfig charset filtering for a system collection (on by
    /// default). Disable to walk all sources directly, e.g. with stale system caches.
    #[cfg(target_os = "linux")]
    pub fn set_charset_filter(&mut self, enabled: bool) {
        self.skip_charset_filter = !enabled;
    }

    /// Return a lookup immediately, without opening files, ranking or inspecting
    /// faces. Pass it to [xen::FontProvider::new]. A first lookup orders metadata
    /// by rank, Android fallback order, normal stretch, upright style, distance
    /// from regular weight, then discovery order. Each reached face's coverage is
    /// inspected only once. Pending means retry next frame, never a permanent miss.
    pub fn into_fallback(self) -> impl Fn(char) -> Poll<Option<Typeface>> + Send + Sync + 'static {
        let walk = Mutex::new((self, None));
        move |ch| {
            let mut state = walk.lock().unwrap_or_else(|e| e.into_inner());
            let (fonts, order) = &mut *state;
            order
                .get_or_insert_with(|| Walk::new(fonts))
                .lookup(fonts, ch)
        }
    }

    fn coverage(&self, id: ID) -> Coverage {
        let Some(face) = self.db.face(id) else {
            return Coverage::default();
        };
        if let Source::File(path) = &face.source {
            if let Some(previous) = self.files.get(path) {
                return previous
                    .as_ref()
                    .map_or_else(Coverage::default, |bytes| Coverage::read(bytes, face.index));
            }
            let limit = self.file_limit.unwrap_or(DEFAULT_FILE_LIMIT);
            if !path
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= limit)
            {
                return Coverage::default();
            }
        }
        self.db
            .with_face_data(id, Coverage::read)
            .unwrap_or_default()
    }
}

struct Candidate {
    id: ID,
    coverage: Option<Coverage>,
}

struct Walk {
    ordered: Vec<Candidate>,
    #[cfg(target_os = "linux")]
    filter: Option<linux::Filter>,
}

impl Walk {
    fn new(fonts: &Fonts) -> Self {
        let mut candidates: Vec<_> = fonts
            .db
            .faces()
            .filter_map(|face| {
                let key = (
                    fonts.rank(face)?,
                    fonts.order.get(&face.id).copied().unwrap_or(usize::MAX),
                    face.stretch != fontdb::Stretch::Normal,
                    face.style != Style::Normal,
                    face.weight.0.abs_diff(400),
                );
                Some((key, face.id))
            })
            .collect();
        candidates.sort_by_key(|(key, _)| *key);
        let ordered: Vec<_> = candidates
            .into_iter()
            .map(|(_, id)| Candidate { id, coverage: None })
            .collect();
        #[cfg(target_os = "linux")]
        let filter = if fonts.system && !fonts.skip_charset_filter {
            linux::Filter::new(&fonts.db, &ordered)
        } else {
            None
        };
        Self {
            ordered,
            #[cfg(target_os = "linux")]
            filter,
        }
    }

    fn lookup(&mut self, fonts: &mut Fonts, ch: char) -> Poll<Option<Typeface>> {
        #[cfg(target_os = "linux")]
        if let Some(matches) = self.filter.as_ref().and_then(|f| f.matching(ch)) {
            return self.search(fonts, ch, matches);
        }
        self.search(fonts, ch, 0..self.ordered.len())
    }

    fn search(
        &mut self,
        fonts: &mut Fonts,
        ch: char,
        indices: impl IntoIterator<Item = usize>,
    ) -> Poll<Option<Typeface>> {
        let mut left = fonts.inspection_limit.map_or(2, NonZeroUsize::get);
        for i in indices {
            let candidate = &mut self.ordered[i];
            let coverage = if let Some(known) = &candidate.coverage {
                known
            } else {
                if left == 0 {
                    return Poll::Pending;
                }
                left -= 1;
                candidate.coverage.insert(fonts.coverage(candidate.id))
            };
            if coverage.contains(ch)
                && let Some(face) = fonts.load(candidate.id)
                && coverage.has_outline(&face, ch)
            {
                return Poll::Ready(Some(face));
            }
        }
        Poll::Ready(None)
    }
}
