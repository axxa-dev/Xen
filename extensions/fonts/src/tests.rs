use super::*;
use ttf_noto_sans::{BOLD, REGULAR};
use xen::{FontProvider, Raster, Rect, Resource, Scene};

fn ready(result: Poll<Option<Typeface>>) -> Typeface {
    let Poll::Ready(Some(face)) = result else {
        panic!("expected a resolved face")
    };
    face
}

fn pair() -> Fonts {
    let mut fonts = Fonts::default();
    // Deliberately register the bolder face first.
    fonts.add_font(BOLD).unwrap();
    fonts.add_font(REGULAR).unwrap();
    fonts
}

fn pixels(face: &Typeface) -> Vec<u32> {
    let mut scene = Scene::<()>::default();
    let view = Rect::new(0., 0., 180., 50.);
    scene.reset(view);
    face.paint(&mut scene, view, 28., 0xffffff, "Family");
    let mut raster = Raster::new();
    let mut image = vec![0; 180 * 50];
    raster.prepare(&scene, 1.);
    raster.software(&mut image, 180, 50);
    image
}

#[test]
fn family_style_and_shared_fallback_are_selected_by_behavior() {
    let mut fonts = pair();
    assert!(fonts.add_font(&b"invalid"[..]).is_err());
    let missing = Family::Name("Absent");
    assert!(fonts.query(&[missing], 400, false).is_none());
    let family = Family::Name("Noto Sans");
    let regular = fonts.query(&[missing, family], 400, false).unwrap();
    let bold = fonts.query(&[family], 700, false).unwrap();
    let italic = fonts.query(&[family], 400, true).unwrap();
    assert_eq!(pixels(&regular), pixels(&Typeface::new(REGULAR).unwrap()));
    assert_eq!(pixels(&bold), pixels(&Typeface::new(BOLD).unwrap()));
    assert_eq!(pixels(&italic), pixels(&regular.clone().italic(true)));
    assert_ne!(pixels(&italic), pixels(&regular));
    let regular: Resource = regular.into();
    for (generic, name) in [
        (Family::Monospace, "monospace"),
        (Family::Serif, "serif"),
        (Family::SansSerif, "sans-serif"),
        (Family::Cursive, "cursive"),
        (Family::Fantasy, "fantasy"),
    ] {
        fonts.alias(name, "Noto Sans");
        let same: Resource = fonts.query(&[generic], 400, false).unwrap().into();
        assert_eq!(same.id(), regular.id());
    }
    let provider = FontProvider::new(fonts.into_fallback());
    assert_eq!(provider.resolve('Ж').unwrap().id(), regular.id());
    assert!(provider.resolve('漢').is_none());
}

#[test]
fn application_order_and_veto_apply_before_loading() {
    let mut fonts = pair();
    fonts.set_rank(|face| Some(-i32::from(face.weight.0)));
    let named = [Family::Name("Noto Sans")];
    let preferred = fonts.query(&named, 400, false).unwrap();
    assert_eq!(pixels(&preferred), pixels(&Typeface::new(BOLD).unwrap()));
    let lookup = fonts.into_fallback();
    assert_eq!(pixels(&ready(lookup('A'))), pixels(&preferred));
    let mut fonts = pair();
    fonts.set_rank(|_| None);
    assert!(fonts.query(&named, 400, false).is_none());
    assert!(matches!(fonts.into_fallback()('A'), Poll::Ready(None)));
}

#[test]
fn localized_rank_metadata_selects_the_same_design_on_both_paths() {
    let mut fonts = pair();
    fonts.set_rank(|face: &FaceInfo| {
        (face.weight == Weight::BOLD
            && face.style == Style::Normal
            && face.stretch == Stretch::Normal
            && matches!(face.source, Source::Binary(_))
            && face
                .families
                .iter()
                .any(|(name, tag)| name == "Noto Sans" && *tag == "en-US"))
        .then_some(0)
    });
    let named = fonts
        .query(&[Family::Name("Noto Sans")], 400, false)
        .unwrap();
    let expected = pixels(&Typeface::new(BOLD).unwrap());
    assert_eq!(pixels(&named), expected);
    assert_eq!(pixels(&ready(fonts.into_fallback()('Ж'))), expected);
}

// Package two existing test faces into a collection. SFNT offsets are absolute
// from the start of the collection, not from an individual directory.
fn collection() -> Arc<[u8]> {
    let mut bytes = b"ttcf\x00\x01\x00\x00\x00\x00\x00\x02".to_vec();
    bytes.resize(20, 0);
    for (i, face) in [REGULAR, BOLD].into_iter().enumerate() {
        let start = bytes.len() as u32;
        bytes[12 + i * 4..16 + i * 4].copy_from_slice(&start.to_be_bytes());
        bytes.extend_from_slice(face);
        let count = u16::from_be_bytes([face[4], face[5]]) as usize;
        for entry in 0..count {
            let pos = 20 + 16 * entry;
            let offset = u32::from_be_bytes(face[pos..pos + 4].try_into().unwrap());
            let slot = pos + start as usize;
            bytes[slot..slot + 4].copy_from_slice(&(offset + start).to_be_bytes());
        }
        bytes.resize(bytes.len().next_multiple_of(4), 0);
    }
    bytes.into()
}

#[test]
fn nonzero_collection_members_keep_their_own_shape_and_mask() {
    let bytes = collection();
    let mut fonts = Fonts::default();
    assert_eq!(fonts.add_font(bytes.clone()).unwrap(), 2);
    let named = [Family::Name("Noto Sans")];
    let regular = fonts.query(&named, 400, false).unwrap();
    let bold = fonts.query(&named, 700, false).unwrap();
    let reference = Typeface::new(BOLD).unwrap().weight(700);
    assert_eq!(bold.width("Family", 28.), reference.width("Family", 28.));
    assert_eq!(pixels(&bold), pixels(&reference));
    assert_ne!(pixels(&regular), pixels(&bold));
    let chosen: Resource = bold.into();
    assert_eq!(chosen.index(), 1);
    assert_eq!(chosen.bytes().as_ptr(), bytes.as_ptr());
    fonts.set_rank(|f| (f.index == 1).then_some(0));
    let supplied: Resource = ready(fonts.into_fallback()('Я')).into();
    assert_eq!(supplied.id(), chosen.id());
}

/// A file in memory, and how much of it was read.
struct Counted(std::io::Cursor<Vec<u8>>, usize);

impl std::io::Read for Counted {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let count = self.0.read(into)?;
        self.1 += count;
        Ok(count)
    }
}

impl std::io::Seek for Counted {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.0.seek(to)
    }
}

#[test]
fn members_far_into_a_collection_are_found_without_reading_all_of_it() {
    let discovered = |bytes: Vec<u8>| {
        let mut file = Counted(std::io::Cursor::new(bytes), 0);
        let mut faces = Vec::new();
        catalog::discover(&mut faces, &mut file, Source::File("pair.ttc".into()));
        assert!(file.1 < 32 << 10, "{} bytes were read", file.1);
        let found = faces.iter().map(|face| (face.index, face.weight));
        found.collect::<Vec<_>>()
    };
    // As long as if it had many more glyphs. The second member starts beyond what is read of every file.
    let mut bytes = collection().to_vec();
    bytes.resize(bytes.len() + (1 << 20), 0);
    let second = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    assert!(second > 4096);
    assert_eq!(
        discovered(bytes.clone()),
        [(0, Weight::NORMAL), (1, Weight::BOLD)]
    );
    // One that starts beyond the end costs the other nothing, which keeps its number.
    bytes[12..16].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(discovered(bytes), [(1, Weight::BOLD)]);
}

#[test]
fn empty_and_system_collections_need_no_particular_installed_font() {
    assert!(matches!(
        Fonts::default().into_fallback()('x'),
        Poll::Ready(None)
    ));
    let mut fonts = Fonts::system();
    if let Some(mono) = fonts.query(&[Family::Monospace], 400, false) {
        let face: Resource = mono.into();
        let data = read_fonts::FontRef::from_index(face.bytes(), face.index()).unwrap();
        use read_fonts::TableProvider;
        let cmap = data.cmap().unwrap();
        if let (Some(w), Some(i)) = (cmap.map_codepoint('W'), cmap.map_codepoint('i')) {
            let metrics = data.hmtx().unwrap();
            assert_eq!(metrics.advance(w), metrics.advance(i));
        }
    }
}

#[test]
fn platform_families_use_configured_collection_indices_and_one_file_read() {
    let dir = std::env::temp_dir().join(format!("xen-fonts-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("pair.ttc");
    std::fs::write(&path, collection()).unwrap();
    // Excluding an oversized file must not shadow a permitted in-memory face.
    let mut limited = Fonts::default();
    limited.set_file_limit(32);
    limited.set_inspection_limit(NonZeroUsize::new(3).unwrap());
    limited.add_dir(&dir);
    assert!(
        limited
            .query(&[Family::Name("Noto Sans")], 400, false)
            .is_none()
    );
    limited.add_font(BOLD).unwrap();
    let permitted = ready(limited.into_fallback()('Ж'));
    assert_eq!(pixels(&permitted), pixels(&Typeface::new(BOLD).unwrap()));
    let mut fonts = Fonts::default();
    assert_eq!(fonts.add_dir(&dir), 2);
    assert!(!android::configure(&mut fonts, &dir, "<invalid"));
    let xml = r#"<familyset>
        <family-list name="monospace"><family>
            <font index="1" weight="700"> pair.ttc <axis tag="wght" stylevalue="700"/></font>
        </family></family-list>
        <family name="reading"><font index="0">pair.ttc</font><font index="1" weight="700">pair.ttc</font></family>
        <alias name="heavy" to="reading" weight="700"/>
        <family><font>pair.ttc</font></family>
    </familyset>"#;
    assert!(android::configure(&mut fonts, &dir, xml));
    // Both snapshots were discovered before the file became unavailable.
    // Constructing the lookup must neither read the file nor cache an error.
    let mut unqueried = Fonts::default();
    unqueried.add_dir(&dir);
    let mut lazy = Fonts::default();
    lazy.add_dir(&dir);
    let hidden = dir.join("hidden");
    std::fs::rename(&path, &hidden).unwrap();
    let usable = lazy.into_fallback();
    std::fs::rename(&hidden, &path).unwrap();
    assert_eq!(
        pixels(&ready(usable('Ж'))),
        pixels(&Typeface::new(REGULAR).unwrap())
    );
    let cold = unqueried.into_fallback();
    let bold: Resource = fonts
        .query(&[Family::Monospace], 400, false)
        .unwrap()
        .into();
    assert_eq!(bold.index(), 1);
    let alias: Resource = fonts
        .query(&[Family::Name("heavy")], 400, false)
        .unwrap()
        .into();
    assert_eq!(alias.id(), bold.id());
    let regular: Resource = fonts
        .query(&[Family::Name("reading")], 400, false)
        .unwrap()
        .into();
    assert_eq!(regular.index(), 0);
    assert_eq!(regular.bytes().as_ptr(), bold.bytes().as_ptr());
    let product = r#"<fonts-modification>
        <family customizationType="new-named-family" name="monospace">
            <font>pair.ttc</font>
        </family>
    </fonts-modification>"#;
    assert!(android::configure(&mut fonts, &dir, product));
    let override_face: Resource = fonts
        .query(&[Family::Monospace], 400, false)
        .unwrap()
        .into();
    assert_eq!(override_face.id(), regular.id());
    let lookup = fonts.into_fallback();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
    assert!(
        matches!(cold('Ж'), Poll::Ready(None)),
        "provider creation must not retain an owned font file"
    );
    let first: Resource = ready(lookup('Ж')).into();
    assert_eq!(
        first.id(),
        bold.id(),
        "the platform's first fallback takes precedence"
    );
}

#[test]
fn a_lazy_walk_inspects_each_face_at_most_once_and_resumes_after_the_ceiling() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let mut fonts = pair();
    let ranks = Arc::new(AtomicUsize::new(0));
    let count = ranks.clone();
    fonts.set_rank(move |face| {
        count.fetch_add(1, Ordering::Relaxed);
        Some(-i32::from(face.weight.0))
    });
    fonts.set_inspection_limit(NonZeroUsize::new(1).unwrap());
    let before = coverage::inspections();
    let lookup = fonts.into_fallback();
    assert_eq!(ranks.load(Ordering::Relaxed), 0);
    assert_eq!(coverage::inspections(), before);
    assert_eq!(
        pixels(&ready(lookup('Ж'))),
        pixels(&Typeface::new(BOLD).unwrap())
    );
    assert_eq!(coverage::inspections(), before + 1);
    assert!(matches!(lookup('漢'), Poll::Ready(None)));
    assert_eq!(coverage::inspections(), before + 2);
    assert!(matches!(lookup('文'), Poll::Ready(None)));
    assert_eq!(coverage::inspections(), before + 2);
    let mut other = pair();
    other.set_inspection_limit(NonZeroUsize::new(1).unwrap());
    let provider = FontProvider::new(other.into_fallback());
    assert!(provider.poll('漢').is_pending());
    assert!(matches!(provider.poll('漢'), Poll::Ready(None)));
    assert!(matches!(provider.poll('漢'), Poll::Ready(None)));
    assert_eq!(coverage::inspections(), before + 4);
}

#[cfg(not(target_os = "android"))]
#[test]
fn a_cold_file_can_replace_a_provisional_run_without_any_input() {
    use xen::{Headless, Render};
    struct Sample {
        primary: Typeface,
        provider: FontProvider,
    }
    impl Render for Sample {
        type Action = ();
        fn render(&mut self, scene: &mut Scene<()>, view: Rect) -> Option<std::time::Duration> {
            self.provider.install(scene);
            scene.quad(view, 0., 0x16202e);
            self.primary.paint(scene, view, 36., 0xffffff, "Ж");
            None
        }
    }
    // Keep an otherwise valid face's missing glyph, but hide its Unicode map.
    let mut blank = REGULAR.to_vec();
    let record = blank[12..]
        .as_chunks_mut::<16>()
        .0
        .iter_mut()
        .find(|r| &r[..4] == b"cmap")
        .unwrap();
    record[..4].copy_from_slice(b"xxxx");
    let primary = Typeface::new(blank.clone()).unwrap();
    let dir = std::env::temp_dir().join(format!("xen-cold-font-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("face.ttf");
    std::fs::write(&path, REGULAR).unwrap();
    let mut fonts = Fonts::default();
    fonts.add_font(blank).unwrap();
    fonts.add_dir(&dir);
    fonts.set_inspection_limit(NonZeroUsize::new(1).unwrap());
    let provider = FontProvider::new(fonts.into_fallback());
    let mut host = Headless::new(Sample { primary, provider }, 120, 52);
    host.frame();
    let provisional = host.pixels().to_vec();
    assert!(host.needs_frame());
    host.frame();
    let resolved = host.pixels().to_vec();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
    assert!(!host.needs_frame());
    assert_ne!(provisional, resolved);
    host.app_mut().primary = Typeface::new(REGULAR).unwrap();
    host.frame();
    assert_eq!(host.pixels(), resolved);
}

#[test]
fn a_picture_comes_from_a_face_with_colours_and_a_letter_from_one_of_text() {
    const PICTURES: &[u8] = include_bytes!("../../../draw/tests/fonts/pictures.ttf");
    const IMAGES: &[u8] = include_bytes!("../../../draw/tests/fonts/strikes-cbdt.ttf");
    // The digit is ink in both faces; the grin is in colours in one and missing in the other.
    for (first, second) in [(PICTURES, REGULAR), (REGULAR, PICTURES), (REGULAR, IMAGES)] {
        let mut fonts = Fonts::default();
        fonts.add_font(first).unwrap();
        fonts.add_font(second).unwrap();
        let coloured: Vec<_> = fonts.faces.iter().map(|face| face.colours).collect();
        assert_eq!(coloured, [first != REGULAR, second != REGULAR]);
        let lookup = fonts.into_fallback();
        let face = |ch| Resource::from(ready(lookup(ch))).bytes().len();
        assert_ne!(face('😀'), REGULAR.len());
        assert_eq!(face('1'), REGULAR.len());
    }
}
