//! Discovery records only names and style. Coverage and owned file data belong
//! to the lazy walk and the selected faces, not to the catalog.
use read_fonts::{
    FileRef, FontRead, FontRef, TTCHeader, TableProvider, TopLevelTable,
    tables::{
        name::{Name, language_id_to_bcp47},
        os2::{Os2, SelectionFlags},
        post::Post,
    },
    types::{NameId, Tag},
};
use std::{
    collections::HashSet,
    fmt, fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
};

/// A named family or one of the CSS generic families.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family<'a> {
    /// A family name, not a PostScript face name.
    Name(&'a str),
    /// Serif text.
    Serif,
    /// Sans-serif text.
    SansSerif,
    /// Handwriting.
    Cursive,
    /// Decorative display faces.
    Fantasy,
    /// Fixed-pitch text.
    Monospace,
}
impl<'a> Family<'a> {
    pub(super) fn default_name(self) -> &'a str {
        match self {
            Self::Name(name) => name,
            Self::Serif => "Times New Roman",
            Self::SansSerif => "Arial",
            Self::Cursive => "Comic Sans MS",
            Self::Fantasy if cfg!(target_vendor = "apple") => "Papyrus",
            Self::Fantasy => "Impact",
            Self::Monospace => "Courier New",
        }
    }
}

/// OpenType weight class, normally 1–1000.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Weight(pub u16);
impl Weight {
    /// Thin (100).
    pub const THIN: Self = Self(100);
    /// Extra light (200).
    pub const EXTRA_LIGHT: Self = Self(200);
    /// Light (300).
    pub const LIGHT: Self = Self(300);
    /// Regular (400).
    pub const NORMAL: Self = Self(400);
    /// Medium (500).
    pub const MEDIUM: Self = Self(500);
    /// Semibold (600).
    pub const SEMIBOLD: Self = Self(600);
    /// Bold (700).
    pub const BOLD: Self = Self(700);
    /// Extra bold (800).
    pub const EXTRA_BOLD: Self = Self(800);
    /// Black (900).
    pub const BLACK: Self = Self(900);
}
impl Default for Weight {
    fn default() -> Self {
        Self::NORMAL
    }
}

/// Style recorded in the source font, before synthesis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Style {
    /// Upright.
    #[default]
    Normal,
    /// Italic.
    Italic,
    /// Oblique.
    Oblique,
}

/// OpenType width class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u16)]
pub enum Stretch {
    /// 50%.
    UltraCondensed = 1,
    /// 62.5%.
    ExtraCondensed,
    /// 75%.
    Condensed,
    /// 87.5%.
    SemiCondensed,
    /// 100%.
    #[default]
    Normal,
    /// 112.5%.
    SemiExpanded,
    /// 125%.
    Expanded,
    /// 150%.
    ExtraExpanded,
    /// 200%.
    UltraExpanded,
}
impl Stretch {
    /// Numeric width class in the OS/2 table.
    pub const fn to_number(self) -> u16 {
        self as u16
    }
    fn from_class(class: u16) -> Self {
        match class {
            1 => Self::UltraCondensed,
            2 => Self::ExtraCondensed,
            3 => Self::Condensed,
            4 => Self::SemiCondensed,
            6 => Self::SemiExpanded,
            7 => Self::Expanded,
            8 => Self::ExtraExpanded,
            9 => Self::UltraExpanded,
            _ => Self::Normal,
        }
    }
}

/// Opaque, stable face identifier within one collection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ID(pub(super) usize);
impl fmt::Display for ID {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Where a face came from. File bytes are not retained during discovery.
#[derive(Clone)]
pub enum Source {
    /// Bytes shared by all members of an application-supplied font.
    Binary(Arc<dyn AsRef<[u8]> + Send + Sync>),
    /// File under a system or application font directory.
    File(PathBuf),
}
impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => f.debug_tuple("File").field(path).finish(),
            Self::Binary(data) => f
                .debug_tuple("Binary")
                .field(&data.as_ref().as_ref().len())
                .finish(),
        }
    }
}

/// Metadata available to the application's rank and veto hook.
#[derive(Clone, Debug)]
pub struct FaceInfo {
    /// Identity in this collection.
    pub id: ID,
    /// Storage shared by collection members.
    pub source: Source,
    /// Zero-based collection member.
    pub index: u32,
    /// Family names and BCP 47 language tags ("und" if unknown), US English first.
    pub families: Vec<(String, &'static str)>,
    /// PostScript name.
    pub post_script_name: String,
    /// Native style.
    pub style: Style,
    /// Native weight.
    pub weight: Weight,
    /// Width class.
    pub stretch: Stretch,
    /// Fixed-pitch flag from the post table.
    pub monospaced: bool,
    /// Whether it has glyphs in colours of their own: layers (`COLR`) or images (`sbix`, `CBDT`).
    pub colours: bool,
}

fn coloured(font: &FontRef<'_>) -> bool {
    font.table_directory()
        .table_records()
        .iter()
        .any(|t| [b"COLR", b"sbix", b"CBDT"].contains(&&t.tag().to_be_bytes()))
}

fn describe(
    names: Name<'_>,
    os: Option<Os2<'_>>,
    post: Option<Post<'_>>,
    source: &Source,
    id: ID,
    index: u32,
    colours: bool,
) -> Option<FaceInfo> {
    let strings = names.string_data();
    let named = |key| {
        names.name_record().iter().filter_map(move |record| {
            if record.name_id() != key {
                return None;
            }
            let language =
                language_id_to_bcp47(record.platform_id(), record.language_id()).unwrap_or("und");
            Some((record.string(strings).ok()?.to_string(), language))
        })
    };
    let mut families: Vec<_> = named(NameId::TYPOGRAPHIC_FAMILY_NAME).collect();
    if families.is_empty() {
        families.extend(named(NameId::FAMILY_NAME));
    }
    if families.is_empty() {
        return None;
    }
    if let Some(i) = families.iter().position(|(_, tag)| *tag == "en-US") {
        families.swap(0, i);
    }
    let post_script_name = named(NameId::POSTSCRIPT_NAME).next()?.0;
    let flags = os.as_ref().map(|t| t.fs_selection()).unwrap_or_default();
    let style = if flags.contains(SelectionFlags::ITALIC) {
        Style::Italic
    } else if flags.contains(SelectionFlags::OBLIQUE) {
        Style::Oblique
    } else if post
        .as_ref()
        .is_some_and(|p| p.italic_angle().to_bits() != 0)
    {
        Style::Italic
    } else {
        Style::Normal
    };
    Some(FaceInfo {
        id,
        source: source.clone(),
        index,
        families,
        post_script_name,
        style,
        weight: os
            .as_ref()
            .map(|t| Weight(t.us_weight_class()))
            .unwrap_or_default(),
        stretch: os
            .map(|t| Stretch::from_class(t.us_width_class()))
            .unwrap_or_default(),
        monospaced: post.is_some_and(|p| p.is_fixed_pitch() != 0),
        colours,
    })
}

pub(super) fn register(
    faces: &mut Vec<FaceInfo>,
    bytes: &[u8],
    source: Source,
    mut accept: impl FnMut(ID, u32) -> bool,
) {
    let Ok(file) = FileRef::new(bytes) else {
        return;
    };
    for (index, font) in file.fonts().enumerate() {
        let id = ID(faces.len());
        if let Ok(font) = font
            && let Ok(names) = font.name()
            && let Some(info) = describe(
                names,
                font.os2().ok(),
                font.post().ok(),
                &source,
                id,
                index as u32,
                coloured(&font),
            )
            && accept(id, info.index)
        {
            faces.push(info);
        }
    }
}

// A collection can be hundreds of MiB. Read its directories, the name table
// and the fixed headers used for ranking, not all its glyphs or glyph names.
fn part(file: &mut (impl Read + Seek), start: u32, length: usize) -> Option<Vec<u8>> {
    let mut bytes = vec![0; length];
    file.seek(SeekFrom::Start(u64::from(start))).ok()?;
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

fn table(
    file: &mut (impl Read + Seek),
    font: &FontRef<'_>,
    tag: Tag,
    limit: usize,
) -> Option<Vec<u8>> {
    let record = font
        .table_directory()
        .table_records()
        .iter()
        .find(|t| t.tag() == tag)?;
    part(file, record.offset(), limit.min(record.length() as usize))
}

/// The directory of the member that starts there: 12 bytes, two of which count its tables, and 16 for each table.
fn directory(file: &mut (impl Read + Seek), start: u32) -> Option<Vec<u8>> {
    let count = part(file, start.checked_add(4)?, 2)?;
    let count = u16::from_be_bytes([count[0], count[1]]);
    part(file, start, 12 + 16 * usize::from(count))
}

/// Where the members of a collection start, if this first part of the file says so of all of them. The versions that list
/// more members in a second place are left to `FileRef`.
fn starts(prefix: &[u8]) -> Option<impl Iterator<Item = u32>> {
    let header = TTCHeader::read(prefix.into()).ok()?;
    let starts = header.table_directory_offsets();
    let known = header.ttc_tag() == Tag::new(b"ttcf")
        && header.version().minor == 0
        && starts.len() == header.num_fonts() as usize;
    known.then(|| starts.iter().map(|start| start.get()))
}

fn face(
    file: &mut (impl Read + Seek),
    font: &FontRef<'_>,
    source: &Source,
    id: ID,
    index: usize,
) -> Option<FaceInfo> {
    // Name storage offset, string offset and length are each u16.
    let names = table(file, font, Name::TAG, 3 * u16::MAX as usize)?;
    let names = Name::read(names.as_slice().into()).ok()?;
    let os = table(file, font, Os2::TAG, Os2::MIN_SIZE);
    let post = table(file, font, Post::TAG, Post::MIN_SIZE);
    let os = os.as_deref().and_then(|b| Os2::read(b.into()).ok());
    let post = post.as_deref().and_then(|b| Post::read(b.into()).ok());
    describe(names, os, post, source, id, index as u32, coloured(font))
}

pub(super) fn file(faces: &mut Vec<FaceInfo>, path: PathBuf) {
    if let Ok(mut file) = fs::File::open(&path) {
        discover(faces, &mut file, Source::File(path));
    }
}

pub(super) fn discover(faces: &mut Vec<FaceInfo>, file: &mut (impl Read + Seek), source: Source) {
    let mut prefix = Vec::with_capacity(4096);
    if Read::by_ref(file)
        .take(4096)
        .read_to_end(&mut prefix)
        .is_err()
    {
        return;
    }
    let header = FileRef::new(&prefix);
    let incomplete = match &header {
        Ok(fonts) => fonts.fonts().any(|entry| {
            !entry.is_ok_and(|font| !font.table_directory().table_records().is_empty())
        }),
        Err(_) => prefix.starts_with(b"ttcf"),
    };
    if !incomplete {
        let Ok(header) = header else { return };
        for (index, font) in header.fonts().enumerate() {
            let id = ID(faces.len());
            faces.extend(
                font.ok()
                    .and_then(|font| face(file, &font, &source, id, index)),
            );
        }
    } else if let Some(starts) = starts(&prefix) {
        // The directories of the CJK collections of Android 16 are at their end, 30 MB from here.
        for (index, start) in starts.enumerate() {
            let id = ID(faces.len());
            faces.extend(directory(file, start).and_then(|directory| {
                let font = FontRef::new(&directory).ok()?;
                face(file, &font, &source, id, index)
            }));
        }
    } else if file.read_to_end(&mut prefix).is_ok() {
        register(faces, &prefix, source, |_, _| true);
    }
}

pub(super) fn scan(faces: &mut Vec<FaceInfo>, roots: impl IntoIterator<Item = PathBuf>) {
    let mut pending: Vec<_> = roots.into_iter().collect();
    let mut seen = HashSet::new();
    while let Some(dir) = pending.pop() {
        let Ok(real) = dir.canonicalize() else {
            continue;
        };
        if !seen.insert(real) {
            continue;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if is_font(&path) && path.is_file() {
                file(faces, path);
            }
        }
    }
}
fn is_font(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["ttf", "otf", "ttc", "otc"]
                .iter()
                .any(|suffix| ext.eq_ignore_ascii_case(suffix))
        })
}

#[cfg(not(target_os = "android"))]
pub(super) fn system(faces: &mut Vec<FaceInfo>) {
    #[cfg(target_os = "linux")]
    if super::linux::discover(faces) {
        return;
    }
    let mut roots = Vec::<PathBuf>::new();
    #[cfg(target_os = "windows")]
    {
        let win = std::env::var_os("SYSTEMROOT").unwrap_or_else(|| r"C:\Windows".into());
        roots.push(PathBuf::from(win).join("Fonts"));
        if let Some(home) = std::env::var_os("USERPROFILE") {
            for app in ["Local", "Roaming"] {
                roots.push(
                    Path::new(&home)
                        .join("AppData")
                        .join(app)
                        .join("Microsoft/Windows/Fonts"),
                );
            }
        }
    }
    #[cfg(target_vendor = "apple")]
    {
        roots.extend(
            [
                "/Library/Fonts",
                "/System/Library/Fonts",
                "/Network/Library/Fonts",
            ]
            .map(PathBuf::from),
        );
        if let Ok(entries) = fs::read_dir("/System/Library/AssetsV2") {
            roots.extend(
                entries
                    .flatten()
                    .filter(|e| {
                        e.file_name()
                            .to_string_lossy()
                            .starts_with("com_apple_MobileAsset_Font")
                    })
                    .map(|e| e.path()),
            );
        }
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(Path::new(&home).join("Library/Fonts"));
        }
    }
    #[cfg(all(unix, not(target_vendor = "apple")))]
    {
        roots.extend(["/usr/share/fonts", "/usr/local/share/fonts"].map(PathBuf::from));
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(Path::new(&home).join(".fonts"));
            roots.push(Path::new(&home).join(".local/share/fonts"));
        }
        if let Some(data) = std::env::var_os("XDG_DATA_HOME") {
            roots.push(Path::new(&data).join("fonts"));
        }
    }
    scan(faces, roots);
}
