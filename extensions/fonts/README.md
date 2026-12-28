# xen-fonts

Application-owned font discovery, queries and outline fallback for XEN. Depend on this package only where needed. It does not enable the engine’s default features or register a global font. It depends on `xen-scene` and `xen-draw` alone, so a process without a window finds the system’s faces the same way an application does.

```rust
use xen::{FontProvider, Scene};
use xen_fonts::{Family, Fonts};

let mut fonts = Fonts::system();
let mono = fonts.query(&[Family::Monospace], 400, false);
let fallback = FontProvider::new(fonts.into_fallback());

// Store both values in your model. In Render::render, before measurement:
let mut scene = Scene::<()>::default();
if let Some(face) = &mono { face.fallback(&mut scene); }
fallback.install(&mut scene);
```

Use `Fonts::default()` for an empty database. `add_dir` scans an additional tree; `add_font` accepts bytes, including shared `Arc<[u8]>`. Try named families in order with `Family::Name` or use `Serif`, `SansSerif`, `Monospace`, `Cursive` and `Fantasy`. `alias("monospace", name)` overrides a generic. A missing family may return `None`. `set_rank(|face| ...)` prefers smaller integers and excludes `None` for both queries and fallback. Equal ranks prefer normal stretch, matching style and nearest weight, then discovery order. Fallback uses upright 400 and follows Android’s configured order first.

**Discovery and cost.** The catalog reads OpenType metadata with read-fonts and keeps no file bytes after discovery. Of a collection it reads the directories of the members, wherever they are in the file, and no glyphs: those of the CJK collections of Android 16 are at the end, 30 MB from the start. Linux asks the dynamically loaded Fontconfig library for file paths and generic substitutions, falling back to conventional directories if unavailable. macOS and Windows scan system and user directories. On Android we scan `/system/fonts` and `/product/fonts` and read `/system/etc/font_fallback.xml` (or `fonts.xml`) and `/product/etc/fonts_customization.xml` when available. Named families, family lists, file indices, weight/style, aliases and the first family followed by unnamed fallbacks are supported. These XML files vary by release and vendor. This is not a system text service: it does not track downloaded updates, follow locale-specific substitutions, or apply arbitrary XML variation axes.

**Lazy coverage.** `into_fallback` moves the collection into a callback; it neither opens files nor inspects faces. Linux generic-family substitutions run only for the requested generics. The first uncovered scalar triggers metadata ranking. Linux can use Fontconfig charset matches to skip impossible candidates without changing rank; memory faces and unrecognized files keep their places. Disable this with `set_charset_filter(false)` on Linux. Without this facility the ranked walk runs directly. Each reached face’s coverage is retained as a sparse bitset: 36 bytes per occupied 256-scalar page, e.g. 2952 bytes for the 82 pages of U+4E00–U+9FFF alone. Selected CFF faces check actual outlines on demand rather than decoding the entire font.

Each lookup inspects at most **two previously unknown faces** by default. Configure `set_inspection_limit(NonZeroUsize)` before conversion. `Poll::Pending` stops the walk without reporting a permanent miss: the installed provider keeps measurement and paint in agreement and Xen schedules a retry on another frame. Both `Ready(Some(face))` and `Ready(None)` are final. The separate `FontProvider::with_capacity(n, lookup)` FIFO retains 4096 scalar answers by default. Clearing or evicting an answer does not discard the collection’s coverage.

An inspection can temporarily read a file; a selected file’s owned bytes are loaded synchronously once and shared by collection members. `set_file_limit` defaults to 64 MiB per file for inspection and loading, not initial metadata discovery or memory sources. The limit on inspections is not a bound on elapsed time. A failed read is retained as a miss. Rebuild the collection and provider when installed files change. Use only in-memory inputs if no frame may ever open a file.

**Metadata.** Use `xen_fonts::{FaceInfo, Family, Style, Weight}`, not identically named fontdb types. The rank hook still sees source, collection member, families, PostScript name, style, weight, stretch and fixed pitch. A localized family pairs a name with a BCP 47 language tag (`und` if unknown). IDs belong to one snapshot.

**Rendering limits.** `.ttc` and `.otc` use zero-based member indices. Named queries apply the requested `wght` and Xen’s normal italic policy; there is no general axis or named-instance selector. Fallback substitutes whole grapheme clusters, not whole script runs; faces with colours come first for characters that are pictures by default and last for others. For joining scripts choose a suitable named primary face. Colour layers (`COLR`) and images (`sbix`, `CBDT`) are drawn in their own colours. With no suitable substitute the primary missing glyph remains, sometimes empty.

## License

Apache-2.0. See `LICENSE-APACHE` and `NOTICE`.
