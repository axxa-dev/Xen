use xen::{Raster, Rect, Scene, Typeface};

const VARIABLE: &[u8] = include_bytes!("assets/Quicksand[wght].ttf");

fn draw(raster: &mut Raster, face: &Typeface) -> Vec<u32> {
    let mut scene = Scene::<()>::default();
    let view = Rect::new(0., 0., 240., 96.);
    scene.reset(view);
    face.paint(&mut scene, view, 64., 0xffffff, "HH");
    raster.prepare(&scene, 1.);
    let mut pixels = vec![0; 240 * 96];
    raster.software(&mut pixels, 240, 96);
    pixels
}

#[test]
fn synthetic_slant_changes_ink_not_advances_and_masks_stay_apart() {
    let regular = Typeface::new(VARIABLE).unwrap().weight(600);
    let right = regular.clone().italic(true);
    let left = regular.clone().slant(-12.);
    assert_eq!(right.measure("HH", 64.), regular.measure("HH", 64.));
    let mut raster = Raster::new();
    let upright = draw(&mut raster, &regular);
    let a = draw(&mut raster, &right);
    assert_eq!(raster.stats().glyphs_rasterized, 1);
    let b = draw(&mut raster, &left);
    let edge = |pixels: &[u32]| {
        pixels
            .as_chunks::<240>()
            .0
            .iter()
            .find_map(|r| r.iter().rposition(|v| *v > 0x808080))
            .unwrap()
    };
    assert!(edge(&a) > edge(&upright) && edge(&b) < edge(&upright));
    assert_eq!(draw(&mut raster, &right), a);
    assert_eq!(raster.stats().glyphs_rasterized, 0);
    assert_eq!(draw(&mut raster, &regular.clone().slant(12.)), a);
    assert_eq!(raster.stats().labels_reused, 1);
    assert_eq!(draw(&mut raster, &right.italic(false)), upright);
    assert_eq!(draw(&mut raster, &regular.slant(f32::NAN)), upright);
}

// Give the existing variable fixture a different axis in memory. The same
// normalized coordinates must produce exactly the original outlines/metrics.
fn axis(tag: &[u8; 4], limits: [i32; 3]) -> Typeface {
    let mut data = VARIABLE.to_vec();
    let dir = data[12..]
        .as_chunks::<16>()
        .0
        .iter()
        .find(|entry| &entry[..4] == b"fvar")
        .unwrap();
    let at = u32::from_be_bytes(dir[8..12].try_into().unwrap()) as usize;
    let start = at + u16::from_be_bytes(data[at + 4..at + 6].try_into().unwrap()) as usize;
    data[start..start + 4].copy_from_slice(tag);
    for (out, value) in data[start + 4..start + 16]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(limits)
    {
        out.copy_from_slice(&(value << 16).to_be_bytes());
    }
    Typeface::new(data).unwrap()
}

#[test]
fn native_slant_and_italic_change_shaping_and_outlines_together() {
    let original = Typeface::new(VARIABLE).unwrap();
    let mut raster = Raster::new();
    // The fixture's default is its minimum. Exercise positive native coordinates
    // with a leftward slant, and check that the opposite sign clamps to default.
    for (face, degrees) in [
        (axis(b"slnt", [0, 0, 10]), -12.),
        (axis(b"ital", [0, 0, 1]), 12.),
    ] {
        let plain = face.width("mmmm", 40.);
        let styled = face.clone().slant(degrees);
        if degrees < 0. {
            assert_eq!(face.clone().slant(12.).width("mmmm", 40.), plain);
        }
        let reference = original.clone().weight(700);
        assert_ne!(styled.width("mmmm", 40.), plain);
        assert_eq!(styled.width("mmmm", 40.), reference.width("mmmm", 40.));
        assert_eq!(draw(&mut raster, &styled), draw(&mut raster, &reference));
        assert_eq!(face.width("mmmm", 40.), plain);
    }
}

#[test]
fn invalid_raw_angles_reuse_the_original_run_and_setter_order_is_irrelevant() {
    let face = Typeface::new(VARIABLE).unwrap();
    let mut scene = Scene::<()>::default();
    let mut raster = Raster::new();
    let view = Rect::new(0., 0., 240., 96.);
    scene.reset(view);
    face.paint(&mut scene, view, 64., 0xffffff, "HH");
    raster.prepare(&scene, 1.);
    for angle in [f32::NAN, f32::INFINITY, 90., -90.] {
        let xen::Primitive::Text { slant, .. } = &mut scene.primitives[0] else {
            panic!("expected text")
        };
        *slant = angle;
        raster.prepare(&scene, 1.);
        assert_eq!(raster.stats().labels_reused, 1);
        assert_eq!(raster.stats().glyphs_rasterized, 0);
    }
    let first = face.clone().weight(700).slant(18.);
    let last = face.slant(18.).weight(700);
    assert_eq!(first.measure("HH", 64.), last.measure("HH", 64.));
    assert_eq!(draw(&mut raster, &first), draw(&mut raster, &last));
}
