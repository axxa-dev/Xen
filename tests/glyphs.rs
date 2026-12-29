//! The glyphs a raster gives out are all there is of a text, and set down as masks they are the text again.
use xen::{
    Element, Glyph, Glyphs, Mask, Picture, Primitive, Raster, Rect, Scene, Transform, Typeface,
};

const PICTURES: &[u8] = include_bytes!("../draw/tests/fonts/pictures.ttf");
const VIEW: Rect = Rect::new(0., 0., 260., 150.);

/// A label that falls back to a face with colours, a leaning one, one that is cut and one in a scaled group.
fn texts(scene: &mut Scene<()>, face: &Typeface) {
    Typeface::embedded(PICTURES).unwrap().fallback(scene);
    scene.label(3., 2., 15., true, 0x40c0ff, "Unnamed AV fi 0");
    let whole = Rect::new(3.3, 24.7, 250., 30.);
    face.paint(scene, whole, 18., 0xffe080, "A grin 😀 in it");
    let leaning = face.clone().slant(14.).ligatures(false);
    leaning.paint(
        scene,
        Rect::new(8., 55., 250., 30.),
        21.,
        0xff60a0,
        "Leaning fjord",
    );
    let cut = Rect::new(20.4, 90., 60.2, 11.5);
    face.paint(scene, cut, 19., 0xffffff, "Cut 😀 at two sides");
    let map = Transform {
        scale: 1.3,
        translation: (12.6, 105.2),
    };
    scene.transform(map, |s| {
        face.paint(s, VIEW, 14., 0x80ff80, "In a group\nof two lines")
    });
}

/// `alpha` parts of 255 of one colour over another, each channel rounded to the nearest.
fn over(under: u32, colour: u32, alpha: u8) -> u32 {
    let alpha = u32::from(alpha);
    let channel = |at: u32| {
        let (a, b) = (colour >> at & 255, under >> at & 255);
        ((a * alpha + b * (255 - alpha) + 127) / 255) << at
    };
    channel(16) | channel(8) | channel(0)
}

#[test]
fn put_together_they_are_the_text_to_the_pixel() {
    let face = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
    let mut raster = Raster::new();
    for scale in [1., 1.25, 1.5, 2.] {
        let mut scene = Scene::default();
        scene.reset(VIEW);
        texts(&mut scene, &face);
        raster.prepare(&scene, scale);
        let (width, height) = ((VIEW.w * scale) as usize, (VIEW.h * scale) as usize);
        let mut whole = vec![0; width * height];
        raster.software(&mut whole, width as u32, height as u32);

        let mut parts = vec![0; width * height];
        let (mut masks, mut coloured, mut cut) = (0, 0, 0);
        for glyph in raster.glyphs() {
            let (left, top) = glyph.at;
            let (w, h) = glyph.size;
            let [l, t, r, b] = glyph.seen;
            assert!(l < r && t < b && l >= left && t >= top);
            assert!(r <= left + w as i32 && b <= top + h as i32);
            cut += usize::from([l, t, r, b] != [left, top, left + w as i32, top + h as i32]);
            for y in t..b.min(height as i32) {
                for x in l..r.min(width as i32) {
                    let at = ((y - top) as u32 * w + (x - left) as u32) as usize;
                    let under = &mut parts[y as usize * width + x as usize];
                    *under = match glyph.ink {
                        Some(ink) => over(*under, ink, glyph.pixels[at]),
                        None => {
                            let pixel = &glyph.pixels[at * 4..at * 4 + 4];
                            let colour = u32::from_be_bytes([0, pixel[0], pixel[1], pixel[2]]);
                            over(*under, colour, pixel[3])
                        }
                    };
                }
            }
            match glyph.ink {
                Some(_) => masks += 1,
                None => coloured += 1,
            }
        }
        assert!(parts == whole, "at {scale}");
        assert!(
            masks > 50 && coloured == 2 && cut > 2,
            "{masks} {coloured} {cut}"
        );
    }
}

#[test]
fn they_are_those_of_the_texts_of_the_last_scene_and_nothing_else() {
    let face = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
    let mut raster = Raster::new();
    assert_eq!(raster.glyphs().count(), 0, "nothing was prepared");
    let mut scene = Scene::<()>::default();
    let picture = Picture::rgba(2, 2, vec![200; 16]).unwrap();
    for (text, glyphs) in [("Letters", 7), ("Two w", 4), ("", 0)] {
        scene.reset(VIEW);
        scene.quad(VIEW, 0., 0x123456);
        picture.paint(&mut scene, Rect::new(4., 4., 2., 2.));
        scene.goo(0xffffff, 1., 0., [(Rect::new(50., 50., 20., 20.), 4.)]);
        face.paint(&mut scene, VIEW, 16., 0xabcdef, text);
        // Out of sight.
        scene.clip(Rect::new(0., 100., 9., 9.), |s| s.quad(VIEW, 3., 0xff0000));
        raster.prepare(&scene, 1.);
        assert_eq!(raster.glyphs().count(), glyphs, "{text:?}");
        assert!(raster.glyphs().all(|glyph| glyph.ink == Some(0xabcdef)));
    }
    raster.prepare(&scene, 0.);
    assert_eq!(
        raster.glyphs().count(),
        0,
        "a scale that is none prepares nothing"
    );
}

fn mask(glyph: &Glyph<'_>) -> Mask {
    let (width, height) = glyph.size;
    let mask = match glyph.ink {
        Some(_) => Mask::coverage(width, height, glyph.pixels),
        None => Mask::rgba(width, height, glyph.pixels),
    };
    mask.unwrap()
}

/// Exchanges every text of the scene for the masks of its glyphs at this scale, in the group and the clip it is in.
fn set_down(scene: &mut Scene<()>, scale: f32) {
    let mut raster = Raster::new();
    let mut map = Transform::default();
    let all = std::mem::take(&mut scene.primitives);
    let made = all.into_iter().map(|one| match one {
        Primitive::Text { color, clip, .. } => {
            scene.primitives = vec![Primitive::Transform(map), one];
            raster.prepare(scene, scale);
            let glyphs = Glyphs::new(raster.glyphs().map(|glyph| (mask(&glyph), glyph.at)));
            // Their places are counted from the corner of the scene.
            let (x, y) = map.inverse().unwrap().point((0., 0.));
            Primitive::Glyphs {
                x,
                y,
                glyphs,
                color,
                clip,
            }
        }
        Primitive::Transform(inner) => {
            map = inner;
            one
        }
        _ => one,
    });
    let made = made.collect();
    scene.primitives = made;
}

fn drawn(raster: &mut Raster, scene: &Scene<()>, scale: f32) -> Vec<u32> {
    raster.prepare(scene, scale);
    let (width, height) = ((VIEW.w * scale) as u32, (VIEW.h * scale) as u32);
    let mut pixels = vec![0; (width * height) as usize];
    raster.software(&mut pixels, width, height);
    pixels
}

#[test]
fn set_down_as_masks_they_are_the_text_to_the_pixel() {
    let face = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
    for scale in [1., 1.25, 1.5, 2.] {
        let mut scene = Scene::default();
        scene.reset(VIEW);
        scene.quad(VIEW, 0., 0x203040);
        texts(&mut scene, &face);
        scene.opacity(0.6, |s| {
            let round = Rect::new(130.3, 40., 90., 50.);
            s.clip_rounded(round, 18., |s| {
                s.quad(round, 0., 0xffffff);
                face.paint(s, round, 40., 0x902020, "Under 😀")
            });
        });
        let text = drawn(&mut Raster::new(), &scene, scale);
        let texts = scene.primitives.len();
        set_down(&mut scene, scale);
        assert_eq!(scene.primitives.len(), texts);
        assert!(!(scene.primitives.iter()).any(|one| matches!(one, Primitive::Text { .. })));
        let mut raster = Raster::new();
        assert!(drawn(&mut raster, &scene, scale) == text, "at {scale}");

        // They come out as they went in, with the ink they were painted in.
        let runs = scene.primitives.iter().filter_map(|one| match one {
            Primitive::Glyphs { glyphs, .. } => Some(glyphs.masks()),
            _ => None,
        });
        let went_in: Vec<_> = runs.flatten().collect();
        assert_eq!(raster.glyphs().count(), went_in.len());
        for (glyph, (mask, at)) in raster.glyphs().zip(went_in) {
            assert_eq!((glyph.at, glyph.size), (*at, mask.size()));
            assert_eq!(glyph.pixels, mask.resource().bytes());
            assert_eq!(glyph.ink.is_none(), mask.coloured());
        }
    }
}

#[test]
fn a_run_between_two_pixels_is_set_down_on_the_nearest_and_never_scaled() {
    let square = Mask::coverage(3, 3, [255, 9, 255, 9, 9, 9, 255, 9, 255]).unwrap();
    let run = Glyphs::new([(square.clone(), (0, 0)), (square, (5, -1))]);
    let mut raster = Raster::new();
    let mut at = |map: Transform, (x, y): (f32, f32), scale: f32| {
        let mut scene = Scene::<()>::default();
        scene.reset(VIEW);
        scene.transform(map, |s| s.glyphs(x, y, &run, 0xffffff));
        raster.prepare(&scene, scale);
        let places: Vec<_> = raster.glyphs().map(|glyph| glyph.at).collect();
        assert!(raster.glyphs().all(|glyph| glyph.size == (3, 3)));
        places
    };
    let still = Transform::default();
    assert_eq!(at(still, (10., 20.), 1.), [(10, 20), (15, 19)]);
    assert_eq!(at(still, (9.5, 20.49), 1.), [(10, 20), (15, 19)]);
    assert_eq!(at(still, (-1.5, 4.), 1.), [(-1, 4), (4, 3)]);
    // The place follows the density and the group. What stands there is as large as it was made.
    assert_eq!(at(still, (10., 20.), 1.5), [(15, 30), (20, 29)]);
    let map = Transform {
        scale: 2.,
        translation: (0.3, 0.6),
    };
    assert_eq!(at(map, (10., 20.), 1.), [(20, 41), (25, 40)]);
}

#[test]
fn a_mask_has_the_bytes_of_its_pixels_and_no_side_without_end() {
    assert!(Mask::coverage(2, 3, [0; 6]).is_some());
    assert!(Mask::rgba(2, 3, [0; 24]).is_some());
    let most = Mask::MAX_SIDE;
    assert!(Mask::coverage(most, 1, vec![0; most as usize]).is_some());
    for (width, height, bytes) in [
        (2, 3, 5),
        (2, 3, 7),
        (0, 3, 0),
        (3, 0, 0),
        (most + 1, 1, most + 1),
    ] {
        assert!(Mask::coverage(width, height, vec![0; bytes as usize]).is_none());
        assert!(Mask::rgba(width, height, vec![0; bytes as usize * 4]).is_none());
    }
    assert!(Mask::coverage(1 << 16, 1 << 16, []).is_none());
}
