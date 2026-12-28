//! Colour glyphs and clusters from other faces (D-0048). The fonts are made by `tools/test-fonts.py`: every picture is
//! a square of one em, from 0.2 below the baseline to 0.8 above it.
use xen_draw::render::{Face, Fallbacks, Picture};
use xen_draw::{Align, Typeface};
use xen_scene::{FontProvider, Resource};

const PICTURES: &[u8] = include_bytes!("fonts/pictures.ttf");
const CBDT: &[u8] = include_bytes!("fonts/strikes-cbdt.ttf");
const SBIX: &[u8] = include_bytes!("fonts/strikes-sbix.ttf");
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const FAMILY: &str = "👨\u{200d}👩\u{200d}👧";

fn picture(bytes: &'static [u8], ch: char, size: f32) -> Picture {
    let face = Face::open(&Resource::embedded(bytes), 0, 0.).unwrap();
    face.picture(face.index(ch), size, 0x00ff00).unwrap()
}
fn at(p: &Picture, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * p.width + x) * 4) as usize;
    p.rgba[at..at + 4].try_into().unwrap()
}
fn close(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3)
}

#[test]
fn layers_and_gradients_have_the_colours_of_the_face() {
    let grin = picture(PICTURES, '😀', 20.);
    assert_eq!(
        (grin.left, grin.top, grin.width, grin.height),
        (0, -16, 20, 20)
    );
    assert!(grin.rgba.as_chunks().0.iter().all(|p| *p == RED));
    assert!(!grin.inked);

    let heart = picture(PICTURES, '❤', 40.);
    let row: Vec<_> = (0..40).map(|x| at(&heart, x, 20)).collect();
    assert!(row[0][0] > 245 && row[39][2] > 245, "{row:?}");
    assert!(
        row.windows(2)
            .all(|p| p[0][0] >= p[1][0] && p[0][2] <= p[1][2])
    );

    // The first half of a turn, counted against the clock from the right, is the upper one.
    let woman = picture(PICTURES, '👩', 40.);
    assert!(close(at(&woman, 20, 8), RED) && close(at(&woman, 20, 32), BLUE));

    // Drawn everywhere but where the group under it is.
    let girl = picture(PICTURES, '👧', 40.);
    assert_eq!(at(&girl, 8, 20)[3], 0);
    assert_eq!(at(&girl, 32, 20), [0, 255, 0, 255]);
    let tone = picture(PICTURES, '\u{1f3fd}', 20.);
    assert!(close(at(&tone, 10, 10), [255, 255, 255, 128]));
}

#[test]
fn the_size_of_a_picture_is_known_before_it_is_drawn() {
    for bytes in [PICTURES, CBDT, SBIX] {
        let face = Face::open(&Resource::embedded(bytes), 0, 0.).unwrap();
        let mut drawn = 0;
        for index in 0..40 {
            for size in [0., 0.5, 12., 19.7, 300., 5000., f32::NAN] {
                let picture = face.picture(index, size, 0);
                drawn += usize::from(picture.is_some());
                let picture = picture.map(|picture| (picture.width, picture.height));
                assert_eq!(face.picture_size(index, size), picture, "{index} at {size}");
            }
        }
        assert!(drawn > 0);
    }
}

#[test]
fn a_layer_in_the_ink_of_the_text_follows_it() {
    let face = Face::open(&Resource::embedded(PICTURES), 0, 0.).unwrap();
    let pen = face.index('\u{1f58b}');
    for (ink, right) in [(0xffffff, [255; 4]), (0x102030, [16, 32, 48, 255])] {
        let pen = face.picture(pen, 20., ink).unwrap();
        assert!(pen.inked);
        assert_eq!((at(&pen, 2, 10), at(&pen, 17, 10)), (RED, right));
    }
}

#[test]
fn images_of_a_strike_are_placed_and_scaled() {
    for (name, bytes) in [("cbdt", CBDT), ("sbix", SBIX)] {
        for size in [12., 20., 64., 90.] {
            let p = picture(bytes, '😀', size);
            let em = size as i32;
            assert!(
                (p.left, p.width as i32) == (0, em),
                "{name} {size}: {} {}",
                p.left,
                p.width
            );
            assert!((p.top + em * 4 / 5).abs() <= 1, "{name} {size}: {}", p.top);
            let (x, top, bottom) = (p.width / 4, p.height / 4, p.height * 3 / 4);
            assert!(
                close(at(&p, x, top), RED),
                "{name} {size}: {:?}",
                at(&p, x, top)
            );
            assert!(close(at(&p, x, bottom), BLUE), "{name} {size}");
            assert_eq!(at(&p, p.width - 2, top)[3], 0, "{name} {size}");
        }
    }
}

#[test]
fn a_glyph_without_colours_has_no_picture() {
    let face = Face::open(&Resource::embedded(PICTURES), 0, 0.).unwrap();
    assert!(!face.has_picture(face.index('1')) && face.picture(face.index('1'), 20., 0).is_none());
    let plain = Face::open(&Resource::embedded(ttf_noto_sans::REGULAR), 0, 0.).unwrap();
    assert!(!plain.has_picture(plain.index('A')));
    assert!(
        face.picture(face.index('😀'), 1e6, 0).is_none(),
        "too large to keep"
    );
}

/// The index of each glyph given for `text`, whether it has colours, and how far the pen went.
fn given(
    sources: &[Resource],
    provider: Option<&FontProvider>,
    text: &str,
) -> (Vec<(u16, bool)>, f32) {
    let others = Fallbacks::new(sources, provider);
    let (mut glyphs, mut pen) = (vec![], 0.);
    others.cluster(text, 10., &mut |drawn| {
        let face = drawn.other.expect("a cluster is another face's");
        glyphs.push((drawn.index, face.has_picture(drawn.index)));
        pen += drawn.advance;
    });
    (glyphs, pen)
}

#[test]
fn a_sequence_is_one_glyph() {
    let sources = [
        Resource::embedded(ttf_noto_sans::REGULAR),
        Resource::embedded(PICTURES),
    ];
    for text in ["😀", "👍🏽", "🇷🇴", FAMILY, "1\u{fe0f}\u{20e3}", "❤\u{fe0f}"] {
        let (glyphs, pen) = given(&sources, None, text);
        let coloured = glyphs.iter().filter(|(_, colours)| *colours).count();
        assert_eq!((coloured, pen), (1, 10.), "{text}: {glyphs:?}");
    }
    // Asked for as ink, the digit is the one of the first face.
    let (glyphs, _) = given(&sources, None, "1\u{fe0e}");
    assert!(glyphs.iter().all(|(_, colours)| !colours) && !glyphs.is_empty());
    // A family this face does not know is its members.
    let (glyphs, pen) = given(&sources, None, "👨\u{200d}👨\u{200d}👧");
    assert_eq!(glyphs.iter().filter(|g| g.1).count(), 3);
    assert_eq!(pen, 30.);
    assert_eq!(given(&sources, None, "漢").0, []);
}

#[test]
fn the_face_of_the_system_for_pictures_is_found_for_any_picture() {
    // A provider that has a plain face for everything but the one character every face of pictures has.
    let provider = FontProvider::new(|ch| {
        Some(Resource::embedded(if ch == '\u{1f600}' {
            PICTURES
        } else {
            ttf_noto_sans::REGULAR
        }))
    });
    let (glyphs, _) = given(&[], Some(&provider), "1\u{fe0f}\u{20e3}");
    assert_eq!(glyphs.iter().filter(|g| g.1).count(), 1, "{glyphs:?}");
}

#[test]
fn text_is_measured_and_wrapped_with_whole_pictures() {
    let face = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
    let others = [Resource::embedded(PICTURES)];
    let width = |text: &str| face.label(text, 10., 0).measure_with(&others, None).width;
    let a = width("a");
    for text in [FAMILY, "🇷🇴", "1\u{fe0f}\u{20e3}"] {
        let line = format!("a{text}a");
        assert!(
            (width(&line) - (2. * a + 10.)).abs() < 1e-3,
            "{text}: {}",
            width(&line)
        );
        // A column of nothing breaks between letters as they are read, never inside one.
        assert_eq!(face.wrap(&line, 10., 1.), format!("a\n{text}\na"));
    }
    // Contours have no colours: the outline of the glyph is what there is.
    assert!(
        !face
            .outline("😀", 10., Align::Start, &others, None)
            .segments()
            .is_empty()
    );
}
