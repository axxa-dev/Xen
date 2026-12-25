#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![doc = include_str!("../README.md")]
mod catalog;
pub use catalog::{FaceInfo, Family, ID, Source, Stretch, Style, Weight};
use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    task::Poll,
};
use xen_draw::Typeface;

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
    faces: Vec<FaceInfo>,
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
    /// Discover system and user fonts, including Linux Fontconfig sources.
    /// On Android read the platform family lists and scan the system and product
    /// font directories. Inaccessible directories simply contribute no faces.
    pub fn system() -> Self {
        let mut fonts = Self::default();
        #[cfg(not(target_os = "android"))]
        catalog::system(&mut fonts.faces);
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
        let before = self.faces.len();
        catalog::scan(&mut self.faces, [path.as_ref().to_owned()]);
        self.faces.len() - before
    }

    /// Register the usable members of an in-memory font or collection. Pass an
    /// Arc of bytes to share its allocation with the database and all faces.
    /// Returns an error if no member has both metadata and a readable face.
    pub fn add_font(&mut self, bytes: impl Into<Arc<[u8]>>) -> Result<usize, &'static str> {
        let bytes = bytes.into();
        let before = self.faces.len();
        let source = Source::Binary(Arc::new(bytes.clone()));
        catalog::register(&mut self.faces, &bytes, source, |id, index| {
            let Ok(face) = Typeface::from_index(bytes.clone(), index) else {
                return false;
            };
            self.loaded.insert(id, Some(face));
            true
        });
        let count = self.faces.len() - before;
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
                    .faces
                    .iter()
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
                    family.default_name()
                };
                let mut matches: Vec<Member> = self
                    .faces
                    .iter()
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
                        self.faces
                            .iter()
                            .filter(|face| face.monospaced)
                            .map(Member::from),
                    );
                }
                matches
            };
            let mut eligible: Vec<_> = candidates
                .into_iter()
                .filter_map(|m| {
                    let face = self.faces.get(m.id.0)?;
                    Some((
                        (
                            self.rank(face)?,
                            face.stretch != Stretch::Normal,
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
                let info = self.faces.get(id.0)?;
                let Source::File(path) = &info.source else {
                    return None;
                };
                let limit = self.file_limit.unwrap_or(DEFAULT_FILE_LIMIT);
                let bytes = self
                    .files
                    .entry(path.clone())
                    .or_insert_with_key(|path| read_file(path, limit).map(Arc::from))
                    .as_ref()?;
                Typeface::from_index(bytes.clone(), info.index).ok()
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
    /// faces. Pass it to [xen_scene::FontProvider::new]. A first lookup orders metadata
    /// by rank, Android fallback order, normal stretch, upright style, distance
    /// from regular weight, then discovery order. Faces with colours come before all others for a character that is a
    /// picture by default (an emoji), and after them for any other. Each reached face's coverage is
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

    fn coverage(&mut self, id: ID, ch: char) -> Coverage {
        let Some(face) = self.faces.get(id.0) else {
            return Coverage::default();
        };
        match &face.source {
            Source::Binary(shared) => Coverage::read(shared.as_ref().as_ref(), face.index),
            Source::File(path) => {
                if let Some(previous) = self.files.get(path) {
                    return previous
                        .as_ref()
                        .map_or_else(Coverage::default, |bytes| Coverage::read(bytes, face.index));
                }
                let Some(file) = read_file(path, self.file_limit.unwrap_or(DEFAULT_FILE_LIMIT))
                else {
                    self.files.insert(path.clone(), None);
                    return Coverage::default();
                };
                let coverage = Coverage::read(&file, face.index);
                if coverage.contains(ch) {
                    // The next operation is load(). Keep this exact snapshot,
                    // not a second read of a potentially different collection.
                    self.files.insert(path.clone(), Some(file.into()));
                }
                coverage
            }
        }
    }
}

fn read_file(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len().try_into().ok()?);
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

struct Candidate {
    id: ID,
    colours: bool,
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
            .faces
            .iter()
            .filter_map(|face| {
                let key = (
                    fonts.rank(face)?,
                    fonts.order.get(&face.id).copied().unwrap_or(usize::MAX),
                    face.stretch != Stretch::Normal,
                    face.style != Style::Normal,
                    face.weight.0.abs_diff(400),
                );
                Some((key, face.id, face.colours))
            })
            .collect();
        candidates.sort_by_key(|(key, ..)| *key);
        let ordered: Vec<_> = candidates
            .into_iter()
            .map(|(_, id, colours)| Candidate {
                id,
                colours,
                coverage: None,
            })
            .collect();
        #[cfg(target_os = "linux")]
        let filter = if fonts.system && !fonts.skip_charset_filter {
            linux::Filter::new(&fonts.faces, &ordered)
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
        let every = 0..self.ordered.len();
        #[cfg(target_os = "linux")]
        let mut indices: Vec<usize> = match self.filter.as_ref().and_then(|f| f.matching(ch)) {
            Some(matches) => matches.into_iter().collect(),
            None => every.collect(),
        };
        #[cfg(not(target_os = "linux"))]
        let mut indices: Vec<usize> = every.collect();
        // A character that is a picture by default is taken in colours where any face has it so, and every other
        // one from the faces of text first. Within the two the order stands.
        let picture = xen_draw::render::is_picture(ch);
        indices.sort_by_key(|&i| self.ordered[i].colours != picture);
        self.search(fonts, ch, indices)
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
                candidate.coverage.insert(fonts.coverage(candidate.id, ch))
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
