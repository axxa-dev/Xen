//! Both font configurations use the same test data, never the installed fonts.
use crate::{
    Align, Element, Event, FontProvider, Headless, Label, Raster, Rect, Render, Scene, Typeface,
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

fn primary() -> Typeface {
    // An empty .notdef and a single rectangle at U+E000.
    Typeface::new(crate::testfont::rectangle(320, 600, 700)).unwrap()
}

fn noto() -> Typeface {
    Typeface::new(ttf_noto_sans::REGULAR).unwrap()
}

#[test]
fn only_the_remaining_holes_reach_the_provider_and_misses_survive_reset() {
    let (main, registered) = (primary(), noto());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let provider = FontProvider::new(move |ch| {
        seen.lock().unwrap().push(ch);
        None::<Typeface>
    });
    let view = Rect::new(0., 0., 240., 60.);
    let mut scene = Scene::<()>::default();
    let mut raster = Raster::new();
    for i in 0..3 {
        scene.reset(view);
        provider.install(&mut scene);
        registered.fallback(&mut scene);
        let covered = main.label("\u{e000}ABC", 26., 0xffffff);
        covered.measure_in(&scene);
        covered.paint(&mut scene, view);
        raster.prepare(&scene, 1.);
        if i == 0 {
            assert!(calls.lock().unwrap().is_empty());
        }
        let text = "ABC漢字字漢";
        let named = main.label(text, 26., 0xffffff);
        named.measure_in(&scene);
        named.paint(&mut scene, view);
        Label::new(text, 26., 0xffffff).measure_in(&scene);
        scene.label(0., 0., 26., false, 0xffffff, text);
        raster.prepare(&scene, 1.);
    }
    assert_eq!(*calls.lock().unwrap(), ['漢', '字']);
}

#[test]
fn positive_and_negative_answers_share_a_bounded_fifo() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let other = noto();
    let provider = FontProvider::with_capacity(2, move |ch| {
        seen.lock().unwrap().push(ch);
        ch.is_ascii().then(|| other.clone())
    });
    let mut scene = Scene::<()>::default();
    provider.install(&mut scene);
    let face = primary();
    for piece in ["A漢", "漢A", "B", "A", "漢"] {
        face.label(piece, 24., 0).measure_in(&scene);
    }
    assert_eq!(*calls.lock().unwrap(), ['A', '漢', 'B', 'A', '漢']);
}

#[test]
fn clones_share_concurrent_misses_unless_retention_is_disabled() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    for (capacity, expected) in [(0, 4), (1, 1)] {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let provider = FontProvider::with_capacity(capacity, move |_| {
            count.fetch_add(1, Ordering::Relaxed);
            None::<Typeface>
        });
        std::thread::scope(|scope| {
            for _ in 0..4 {
                let other = provider.clone();
                scope.spawn(move || assert!(other.resolve('漢').is_none()));
            }
        });
        assert_eq!(calls.load(Ordering::Relaxed), expected);
    }
}

#[test]
fn raw_labels_and_editor_use_the_same_supplied_advance() {
    let fallback = primary();
    let supplied = fallback.clone();
    let provider = FontProvider::new(move |_| Some(supplied.clone()));
    let mut scene = Scene::<()>::default();
    let view = Rect::new(0., 0., 240., 60.);
    scene.reset(view);
    #[cfg(not(feature = "bundled-font"))]
    noto().fallback(&mut scene);
    provider.install(&mut scene);
    let text = "\u{e000}\u{e000}";
    let width = Label::new(text, 40., 0xffffff).measure_in(&scene).width;
    assert!((width - 56.).abs() < 0.001);
    let mut field = crate::Editor::new(crate::InputKind::Text, text);
    field.paint(&mut scene, view, 40., 0xffffff, 0, 0);
    field.place(13., false);
    assert_eq!(field.selection(), (0, 0));
    field.place(15., false);
    assert_eq!(field.selection(), (3, 3));
    let mut raster = Raster::new();
    let mut pixels = vec![0; 240 * 60];
    scene.primitives.clear();
    scene.label(0., 0., 40., false, 0xffffff, text);
    raster.prepare(&scene, 1.);
    raster.software(&mut pixels, 240, 60);
    assert!(
        pixels
            .as_chunks::<240>()
            .0
            .iter()
            .any(|line| line[2] == 0xffffff && line[30] == 0xffffff && line[16] == 0)
    );
}

struct Sample {
    main: Typeface,
    provider: Option<FontProvider>,
    explicit: Option<Typeface>,
    measured: f32,
}
impl Render for Sample {
    type Action = ();
    fn render(&mut self, scene: &mut Scene<()>, view: Rect) -> Option<Duration> {
        scene.quad(view, 0., 0x16202e);
        if let Some(provider) = &self.provider {
            provider.install(scene);
        }
        if let Some(face) = &self.explicit {
            face.fallback(scene);
        }
        let label = self
            .main
            .label("Привет", 42., 0xf1f6fc)
            .align(Align::Center);
        self.measured = label.measure_in(scene).width;
        label.paint(scene, view);
        None
    }
    fn event(&mut self, _: (), _: Event) -> bool {
        false
    }
}

#[test]
fn provider_paints_cyrillic_like_an_explicit_fallback_and_removal_clears_the_run() {
    let mut host = Headless::new(
        Sample {
            main: primary(),
            provider: None,
            explicit: None,
            measured: 0.,
        },
        260,
        72,
    );
    host.frame();
    let blank = host.pixels().to_vec();
    assert!(blank.iter().all(|p| *p == 0x16202e));
    let other = noto();
    let supplied = other.clone();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let calls = seen.clone();
    host.app_mut().provider = Some(FontProvider::new(move |ch| {
        calls.lock().unwrap().push(ch);
        Some(supplied.clone())
    }));
    host.frame();
    let ink = host.pixels().to_vec();
    let width = host.app().measured;
    assert!(ink.contains(&0xf1f6fc));
    host.frame();
    assert_eq!(host.pixels(), ink);
    assert_eq!(*seen.lock().unwrap(), "Привет".chars().collect::<Vec<_>>());
    host.app_mut().provider = None;
    host.frame();
    assert_eq!(host.pixels(), blank);
    host.app_mut().explicit = Some(other);
    host.frame();
    assert_eq!(host.app().measured, width);
    assert_eq!(host.pixels(), ink);
}

#[test]
fn pending_is_frozen_for_one_frame_not_a_cached_miss_or_a_reusable_run() {
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        task::Poll,
    };
    struct Deferred {
        main: Typeface,
        provider: FontProvider,
        measure: bool,
        width: f32,
    }
    impl Render for Deferred {
        type Action = ();
        fn render(&mut self, scene: &mut Scene<()>, view: Rect) -> Option<Duration> {
            self.provider.install(scene);
            scene.quad(view, 0., 0x16202e);
            if self.measure {
                self.width = self
                    .main
                    .label("ЖЯЖЯ", 36., 0xffffff)
                    .measure_in(scene)
                    .width;
            }
            self.main.paint(scene, view, 36., 0xffffff, "ЖЯЖЯ");
            None
        }
    }
    for (capacity, measure) in [(0, true), (2, true), (2, false)] {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let other = noto();
        let provider = FontProvider::with_capacity(capacity, move |_| {
            if count.fetch_add(1, Ordering::Relaxed) < 2 {
                Poll::Pending
            } else {
                Poll::Ready(Some(other.clone()))
            }
        });
        let mut host = Headless::new(
            Deferred {
                main: primary(),
                provider,
                measure,
                width: 0.,
            },
            160,
            56,
        );
        host.frame();
        let before = host.app().width;
        assert!(host.pixels().iter().all(|p| *p == 0x16202e));
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert!(host.scene().fonts_pending());
        assert!(host.needs_frame());
        host.frame();
        assert!(host.pixels().contains(&0xffffff));
        if measure {
            assert_ne!(host.app().width, before);
        }
        assert!(!host.needs_frame());
        if capacity != 0 {
            assert_eq!(calls.load(Ordering::Relaxed), 4);
        }
    }
}

#[test]
fn bundled_grapheme_selection_tracks_the_reference_advance() {
    let text = "Știință, țară, înger, câmp";
    let face = noto();
    assert_eq!(face.clamp(text, 17.5, 75., 2), "Știință,\nțară, în…");
    let mut field = crate::Editor::new(crate::InputKind::Text, text);
    field.typeface = Some(face);
    field.select(0, text.len());
    let mut scene = Scene::<()>::default();
    let rect = Rect::new(0., 0., 800., 80.);
    scene.reset(rect);
    field.paint(&mut scene, rect, 17.5, 0xffffff, 0, 0x444444);
    assert_eq!(field.caret().x, 23541. * (17.5 / 2048.));
    field.place(32., false);
    field.place(77., true);
    assert_eq!(field.selection(), (6, 15));
}

#[test]
fn synthetic_angles_resolve_marks_and_fallbacks_after_line_lookup() {
    let (face, fallback) = (noto(), primary());
    let mut scene = Scene::<()>::default();
    let mut raster = Raster::new();
    let view = Rect::new(0., 0., 160., 80.);
    let mut image = |degrees| {
        scene.reset(view);
        fallback.fallback(&mut scene);
        let styled = face.clone().slant(degrees);
        styled.paint(&mut scene, view, 40., 0xffffff, "x\u{301} \u{e000}");
        raster.prepare(&scene, 1.);
        let mut p = vec![0; 160 * 80];
        raster.software(&mut p, 160, 80);
        p
    };
    let a = image(14.);
    let b = image(-14.);
    assert_ne!(a, b);
    assert_eq!(image(14.), a);
    // A lean replays the kept upright line; without a kept line the pixels are the same.
    Typeface::keep_shaped(0);
    assert_eq!(image(-14.), b);
}

#[test]
fn an_outline_takes_a_missing_character_from_the_fallbacks_at_its_own_advance() {
    // The rectangle face has U+E000 alone, 320 by 600 of 1000 units, drawn from the pen.
    let (boxes, latin) = (primary(), noto());
    let alone = boxes.outline("A\u{e000}", 40., Align::Start, &[], None);
    let helped = boxes.outline(
        "A\u{e000}",
        40.,
        Align::Start,
        &[latin.clone().into()],
        None,
    );
    assert!(helped.segments().len() > alone.segments().len());
    let left = |outline: &crate::Outline| {
        // The rectangle is the last contour of both.
        let start = outline.segments().iter().rev();
        start
            .filter_map(|step| match *step {
                crate::Segment::Move(x, _) | crate::Segment::Line(x, _) => Some(x),
                _ => None,
            })
            .take(4)
            .fold(f32::MAX, f32::min)
    };
    // Without a fallback the missing glyph advances as the face says (700 units of 1000); with one, as the
    // fallback draws it.
    assert_eq!(left(&alone), 28.);
    assert_eq!(left(&helped), latin.width("A", 40.));
}
