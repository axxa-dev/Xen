//! Colour glyphs in labels, in fields and in the raster (D-0048).
use std::time::Duration;
use xen::{Editor, Element, Headless, InputKind, Raster, Rect, Render, Scene, Typeface};

const PICTURES: &[u8] = include_bytes!("../draw/tests/fonts/pictures.ttf");
const FAMILY: &str = "👨\u{200d}👩\u{200d}👧";

struct Page {
    text: String,
    ink: u32,
    named: Option<Typeface>,
    pictures: Typeface,
    editor: Option<Editor>,
}
impl Render for Page {
    type Action = u8;
    fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
        self.pictures.fallback(s);
        s.quad(bounds, 0., 0x101010);
        if let Some(editor) = &mut self.editor {
            s.control(bounds, 1);
            editor.paint(s, bounds, 20., 0xffffff, 0x101010, 0x3366aa);
        } else if let Some(face) = &self.named {
            face.label(&self.text, 20., self.ink)
                .paint(s, Rect::new(10., 10., 200., 40.));
        } else {
            s.label(10., 10., 20., false, self.ink, &self.text);
        }
        None
    }
    fn editor(&mut self) -> Option<(u8, &mut Editor)> {
        self.editor.as_mut().map(|editor| (1, editor))
    }
}
fn page(text: &str, named: bool) -> Headless<Page> {
    let plain = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
    Headless::new(
        Page {
            text: text.into(),
            ink: 0xffffff,
            named: named.then_some(plain),
            pictures: Typeface::embedded(PICTURES).unwrap(),
            editor: None,
        },
        240,
        60,
    )
}
/// How many pixels have each of the colours.
fn count(host: &mut Headless<Page>, colors: [u32; 3]) -> [usize; 3] {
    colors.map(|color| {
        host.pixels()
            .iter()
            .filter(|p| **p & 0xffffff == color)
            .count()
    })
}

#[test]
fn a_picture_keeps_its_colours_in_any_ink() {
    for named in [false, true] {
        for ink in [0xffffff, 0x00ff00] {
            let mut host = page(FAMILY, named);
            host.app_mut().ink = ink;
            host.frame();
            // The family is one yellow square of an em.
            assert_eq!(
                count(&mut host, [0xffff00, ink, 0x0000ff]),
                [400, 0, 0],
                "{named} {ink:x}"
            );
        }
    }
}

#[test]
fn a_picture_scales_is_cut_and_fades_like_the_rest() {
    let face = Typeface::embedded(PICTURES).unwrap();
    let mut raster = Raster::new();
    let mut scene = Scene::<()>::default();
    let view = Rect::new(0., 0., 100., 60.);
    scene.reset(view);
    face.fallback(&mut scene);
    scene.quad(view, 0., 0);
    scene.clip(Rect::new(0., 0., 20., 60.), |s| {
        s.label(10., 10., 20., false, 0xffffff, "😀")
    });
    raster.prepare(&scene, 2.);
    let mut pixels = vec![0; 200 * 120];
    raster.software(&mut pixels, 200, 120);
    assert_eq!(pixels.iter().filter(|p| **p == 0xff0000).count(), 20 * 40);
}

#[test]
fn a_picture_is_drawn_once_and_a_layout_with_one_is_kept() {
    let mut raster = Raster::new();
    let mut scene = Scene::<()>::default();
    let view = Rect::new(0., 0., 200., 60.);
    let face = Typeface::embedded(PICTURES).unwrap();
    let mut frame = |x: f32, ink: u32, text: &str| {
        scene.reset(view);
        face.fallback(&mut scene);
        scene.label(x, 10., 20., false, ink, text);
        raster.prepare(&scene, 1.);
        let stats = raster.stats();
        (stats.labels_placed, stats.glyphs_rasterized)
    };
    assert_eq!(frame(4., 0xffffff, "😀"), (0, 1));
    assert_eq!(frame(9., 0xffffff, "😀"), (1, 0));
    assert_eq!(frame(9., 0x00ff00, "😀"), (1, 0));
    // A picture partly in the ink is another one for another ink.
    frame(9., 0xffffff, "\u{1f58b}\u{fe0f}");
    assert_eq!(frame(9., 0x00ff00, "\u{1f58b}\u{fe0f}").0, 0);
}

#[test]
fn a_field_steps_over_whole_pictures() {
    let mut host = page("", false);
    host.app_mut().editor = Some(Editor::new(InputKind::Text, format!("a{FAMILY}")));
    host.frame();
    assert_eq!(count(&mut host, [0xffff00, 0, 0])[0], 400);
    let end = host.app_mut().editor.as_ref().unwrap().text().len();
    host.key(xen::Keystroke::new(xen::KeyValue::Named(
        xen::NamedKey::ArrowLeft,
    )));
    assert_eq!(host.app_mut().editor.as_ref().unwrap().selection(), (1, 1));
    host.key(xen::Keystroke::new(xen::KeyValue::Named(
        xen::NamedKey::ArrowRight,
    )));
    assert_eq!(
        host.app_mut().editor.as_ref().unwrap().selection(),
        (end, end)
    );
}

/// The mark is the bundled face's; without one, and with no face registered, there is nothing to draw with.
#[cfg(feature = "bundled-font")]
#[test]
fn a_page_without_any_other_face_still_has_a_mark_for_it() {
    let mut raster = Raster::new();
    let mut scene = Scene::<()>::default();
    scene.reset(Rect::new(0., 0., 100., 40.));
    scene.label(4., 4., 20., false, 0xffffff, "😀");
    raster.prepare(&scene, 1.);
    assert!(raster.instance_count() > 0);
}
