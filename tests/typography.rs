use xen::{Align, Element, Label, Primitive, Raster, Rect, Scene, TextSize, Typeface};

fn reset(scene: &mut Scene<()>, view: Rect) {
    scene.reset(view);
    #[cfg(not(feature = "bundled-font"))]
    Typeface::new(ttf_noto_sans::REGULAR)
        .unwrap()
        .fallback(scene);
}

#[test]
fn typeface_measures_the_widest_independently_shaped_line() {
    let face = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
    assert!(face.width("AV", 28.) < face.width("A", 28.) + face.width("V", 28.));
    let text = "AV\r\noffice\ni";
    let widest = text.lines().map(|s| face.width(s, 28.)).fold(0., f32::max);
    let block = face.measure(text, 28.);
    assert_eq!(face.width(text, 28.), widest);
    assert_eq!(block.width, widest);
    assert_eq!(block.height, 3. * face.measure("i", 28.).height);
    assert_eq!(face.label(text, 28., 0).bold().measure(), block);
    assert_eq!(face.measure("", 28.), TextSize::default());
}

#[test]
fn face_labels_align_each_shaped_line_and_preserve_the_face() {
    let face = Typeface::new(ttf_noto_sans::BOLD).unwrap().ligatures(false);
    let view = Rect::new(8., 4., 240., 96.);
    let text = "AVATAR\nfi";
    let step = face.measure("fi", 24.).height;
    let mut scene = Scene::<()>::default();
    for (align, fraction) in [(Align::Center, 0.5), (Align::End, 1.)] {
        scene.reset(view);
        face.label(text, 24., 0xffffff)
            .bold()
            .align(align)
            .paint(&mut scene, view);
        assert_eq!(scene.primitives.len(), 2);
        for (i, line) in text.lines().enumerate() {
            let Primitive::Text {
                x,
                y,
                typeface: Some(_),
                bold: false,
                ligatures: false,
                ref range,
                ..
            } = scene.primitives[i]
            else {
                panic!("expected a shaped line");
            };
            assert_eq!(&scene.text[range.clone()], line);
            let expected = view.x + (view.w - face.width(line, 24.)) * fraction;
            assert!((x - expected).abs() < 0.001);
            assert!((y - (view.y + view.h * 0.5 + (i as f32 - 1.) * step)).abs() < 0.001);
        }
    }
}

#[test]
fn fitting_uses_the_whole_block_and_not_the_visible_intersection() {
    let label = Label::new("AV ȘȚ\nA", 24., 0xffffff)
        .bold()
        .align(Align::End);
    let mut scene = Scene::<()>::default();
    reset(&mut scene, Rect::new(0., 0., 160., 100.));
    let width = label.measure_in(&scene).width * 0.75 + 1.;
    let area = Rect::new(15., 8., width, 76.);
    let clip = area.at(width - 13., 0., 13., area.h);
    let mut raster = Raster::new();
    let mut render = |text: Label<'_>, region: Rect| {
        reset(&mut scene, Rect::new(0., 0., 160., 100.));
        scene.clip(region, |s| text.paint(s, area));
        raster.prepare(&scene, 2.);
        let mut pixels = vec![0; 320 * 200];
        raster.software(&mut pixels, 320, 200);
        pixels
    };
    let reference = Label::new("AV ȘȚ\nA", 18., 0xffffff)
        .bold()
        .align(Align::End);
    let fitted = label.shrink_to_fit(10.);
    let cropped = render(fitted, clip);
    assert!(cropped.contains(&0xffffff));
    assert_eq!(cropped, render(reference, clip));
    assert_eq!(render(fitted, area), render(reference, area));
    assert_eq!(fitted.measure().width, label.measure().width);
}

#[test]
fn fitting_respects_the_floor_without_enlarging_short_labels() {
    let mut scene = Scene::<()>::default();
    for (width, floor, expected) in [(12., 15., 15.), (200., 10., 20.), (12., 40., 20.)] {
        let area = Rect::new(7., 8., width, 32.);
        reset(&mut scene, area);
        Label::new("Minimum", 20., 0xffffff)
            .align(Align::Center)
            .shrink_to_fit(floor)
            .paint(&mut scene, area);
        let [xen::Primitive::Text { size, x, clip, .. }] = scene.primitives.as_slice() else {
            panic!("expected one line");
        };
        let extent = Label::new("Minimum", expected, 0).measure_in(&scene).width;
        assert_eq!(*size, expected);
        assert_eq!(*clip, area);
        assert!((*x + extent / 2. - (area.x + width / 2.)).abs() < 0.001);
    }
}

#[test]
fn measured_label_alignment_agrees_with_painted_pixels() {
    let mut scene = Scene::<()>::default();
    let mut raster = Raster::new();
    let view = Rect::new(0., 0., 240., 96.);
    for scale in [1., 1.5, 2.] {
        let w = (view.w * scale) as usize;
        let h = (view.h * scale) as usize;
        let mut pixels = vec![0; w * h];
        let mut edges = Vec::new();
        for align in [Align::Start, Align::Center, Align::End] {
            reset(&mut scene, view);
            let label = Label::new("AV Și", 24., 0xffffff).bold().align(align);
            let measured = label.measure_in(&scene);
            #[cfg(feature = "bundled-font")]
            assert_eq!(measured, label.measure());
            let area = view.inset(12., 8.);
            label.paint(&mut scene, area);
            raster.prepare(&scene, scale);
            raster.software(&mut pixels, w as u32, h as u32);
            let ink = || {
                pixels
                    .iter()
                    .enumerate()
                    .filter(|(_, color)| **color != 0)
                    .map(|(i, _)| (i % w) as f32 / scale)
            };
            let left = ink().reduce(f32::min).unwrap();
            let right = ink().reduce(f32::max).unwrap();
            assert!((right - left - measured.width).abs() < 4.);
            assert!(left >= 12. && right < 228.);
            edges.push((left, right));
        }
        assert!((edges[0].0 - 12.).abs() < 2.);
        assert!((edges[1].0 + edges[1].1 - 240.).abs() < 4.);
        assert!((edges[2].1 - 228.).abs() < 4.);
    }
}

#[test]
fn multiline_metrics_and_overflow_match_the_font_and_clip() {
    let mut scene = Scene::<()>::default();
    reset(&mut scene, Rect::new(0., 0., 85., 60.));
    let line = Label::new("Afișare", 17., 0xffffff).measure_in(&scene);
    let block = Label::new("Afișare\ni", 17., 0xffffff).measure_in(&scene);
    assert_eq!(block.height, 2. * line.height);
    assert_eq!(block.width, line.width);
    Label::new("MMMMMMMM", 24., 0xffffff).paint(&mut scene, Rect::new(12., 10., 32., 36.));
    let mut raster = Raster::new();
    raster.prepare(&scene, 1.);
    let mut pixels = [0; 85 * 60];
    raster.software(&mut pixels, 85, 60);
    assert!(pixels.contains(&0xffffff));
    assert!(pixels.iter().enumerate().all(|(i,c)|*c==0 ||((12..44).contains(&(i%85))&&(10..46).contains(&(i/85)))));
}

/// Noto Sans with lines declared up to its capitals and no higher, as faces of titles are: marks stand above the line.
fn low() -> Typeface {
    let mut bytes = ttf_noto_sans::REGULAR.to_vec();
    let table = |tag: &[u8; 4]| {
        let record = bytes[12..].chunks(16).find(|one| one[..4] == *tag);
        u32::from_be_bytes(record.unwrap()[8..12].try_into().unwrap()) as usize
    };
    let (head, ascenders) = (table(b"head"), [table(b"hhea") + 4, table(b"OS/2") + 68]);
    let units = u16::from_be_bytes([bytes[head + 18], bytes[head + 19]]);
    for at in ascenders {
        bytes[at..at + 2].copy_from_slice(&(units / 4 * 3).to_be_bytes());
    }
    Typeface::new(bytes).unwrap()
}

/// What `paint` leaves on a view of 160 by 200, and the first and the last row with ink.
fn inked(paint: impl FnOnce(&mut Scene<()>)) -> (Vec<u32>, usize, usize) {
    let mut scene = Scene::<()>::default();
    reset(&mut scene, Rect::new(0., 0., 160., 200.));
    paint(&mut scene);
    let mut raster = Raster::new();
    raster.prepare(&scene, 1.);
    let mut pixels = vec![0; 160 * 200];
    raster.software(&mut pixels, 160, 200);
    let first = pixels.iter().position(|one| *one != 0).unwrap() / 160;
    let last = pixels.iter().rposition(|one| *one != 0).unwrap() / 160;
    (pixels, first, last)
}

#[test]
fn a_line_that_stands_in_its_rectangle_keeps_the_marks_above_it() {
    let face = low();
    let text = "\u{ce}n \u{15e}\u{1ea4}";
    let label = face.label(text, 40., 0xffffff);
    let line = label.measure().height;
    let r = Rect::new(20., 80., 130., line);
    let around = r.at(0., -60., r.w, r.h + 120.);
    let (whole, first, last) = inked(|s| label.paint(s, around));
    assert!(
        first < 78 && last > 110,
        "the marks reach over the line: {first}..={last}"
    );
    assert!(inked(|s| label.paint(s, r)).0 == whole);
    assert!(inked(|s| face.paint(s, r, 40., 0xffffff, text)).0 == whole);
    // A rectangle whose height was rounded still holds the line.
    let rounded = Rect { h: line - 0.4, ..r };
    assert!(inked(|s| face.paint(s, rounded, 40., 0xffffff, text)).0 == whole);
    assert!(inked(|s| label.paint(s, rounded)).1 < 78);
    // Whoever wants it cut at the rectangle says so.
    let (_, first, last) = inked(|s| label.clipped().paint(s, r));
    assert!(first >= 80 && last < 80 + line.ceil() as usize);
}

#[test]
fn lines_that_do_not_stand_in_their_rectangle_are_cut_at_the_edge_they_pass() {
    let face = low();
    let label = face.label("\u{ce}g\n\u{ce}g\n\u{ce}g", 40., 0xffffff);
    let line = label.measure().height / 3.;
    let r = Rect::new(20., 60., 130., 2. * line);
    let end = (r.y + r.h).ceil() as usize;
    // Centred: the first line begins above the rectangle, the last ends below it.
    let (_, first, last) = inked(|s| label.paint(s, r));
    assert!(first >= 60 && last < end, "{first}..={last}");
    // From the top: only the third line does not stand in it.
    let (_, first, last) = inked(|s| face.paint(s, r, 40., 0xffffff, "\u{ce}g\n\u{ce}g\n\u{ce}g"));
    assert!(first < 58 && last < end, "{first}..={last}");
    // A rectangle that closes over its line shows what is inside, and closed it shows nothing.
    let closing = Rect { h: 20., ..r };
    let (_, first, last) = inked(|s| face.paint(s, closing, 40., 0xffffff, "\u{ce}g"));
    assert!(first >= 60 && last < 80, "{first}..={last}");
    let mut scene = Scene::<()>::default();
    reset(&mut scene, Rect::new(0., 0., 160., 200.));
    let closed = Rect { h: 0., ..r };
    face.paint(&mut scene, closed, 40., 0xffffff, "\u{ce}g");
    label.paint(&mut scene, closed);
    assert!(scene.primitives.is_empty());
}

#[test]
fn marks_piled_on_a_letter_go_no_further_than_its_size() {
    let face = low();
    let piled = format!("A{}", "\u{302}".repeat(40));
    let label = face.label(&piled, 20., 0xffffff);
    let r = Rect::new(20., 170., 100., label.measure().height);
    let (_, first, _) = inked(|s| label.paint(s, r));
    assert!((150..160).contains(&first), "{first}");
    // Below what is seen, only what reaches into it is drawn.
    let shown = Rect::new(0., 0., 160., 165.);
    let (_, first, last) = inked(|s| s.clip(shown, |s| label.paint(s, r)));
    assert!(
        (150..160).contains(&first) && last < 165,
        "{first}..={last}"
    );
}

/// A variable face: Quicksand, every weight from 300 to 700 on one axis (SIL OFL 1.1, `tests/assets/Quicksand-OFL.txt`).
const VARIABLE: &[u8] = include_bytes!("assets/Quicksand[wght].ttf");

/// How much of the view a white run of `face` covers once drawn, and the weight its primitive carries.
fn drawn(face: &Typeface, text: &str) -> (u64, u16) {
    let view = Rect::new(0., 0., 320., 48.);
    let mut scene = Scene::<()>::default();
    scene.reset(view);
    face.label(text, 32., 0xffffff).paint(&mut scene, view);
    let [Primitive::Text { weight, .. }] = scene.primitives.as_slice() else {
        panic!("expected one shaped run");
    };
    let mut raster = Raster::new();
    raster.prepare(&scene, 1.);
    let mut pixels = vec![0; 320 * 48];
    raster.software(&mut pixels, 320, 48);
    (
        pixels.iter().map(|pixel| u64::from(pixel & 0xff)).sum(),
        *weight,
    )
}

#[test]
fn a_weight_moves_a_variable_face_along_its_axis_and_leaves_a_static_face_alone() {
    let face = Typeface::new(VARIABLE).unwrap();
    let (light, bold) = (face.clone().weight(300), face.clone().weight(700));
    let text = "mmmmmmmm";
    // Measured: heavier letters are wider.
    assert!(bold.width(text, 32.) > light.width(text, 32.) + 1.);
    assert_eq!(
        face.clone().weight(700).weight(0).width(text, 32.),
        face.width(text, 32.)
    );
    // Drawn: the weight travels with the run, and one cache keeps the two weights of the same bytes apart.
    let (light_ink, light_weight) = drawn(&light, text);
    let (bold_ink, bold_weight) = drawn(&bold, text);
    assert_eq!((light_weight, bold_weight), (300, 700));
    assert!(light_ink > 0 && bold_ink * 10 > light_ink * 13);
    // A face with one weight has no axis to move along.
    let fixed = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
    assert_eq!(
        fixed.clone().weight(700).width(text, 32.),
        fixed.width(text, 32.)
    );
    assert_eq!(
        drawn(&fixed.clone().weight(700), text).0,
        drawn(&fixed, text).0
    );
}

#[test]
fn wrapped_text_stands_in_its_column_and_keeps_every_word() {
    let face = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
    let text = "Pairing trusts the other device until you forget it.\nA file sent by code alone never does.";
    let whole = face.width(text, 16.);

    // Text that fits is the same text, not a copy of it.
    assert!(
        matches!(face.wrap(text, 16., whole), std::borrow::Cow::Borrowed(same) if same == text)
    );

    let column = whole / 3.;
    let wrapped = face.wrap(text, 16., column);
    assert!(wrapped.lines().count() > 2);
    assert!(wrapped.lines().all(|line| face.width(line, 16.) <= column));
    // Only spaces became breaks: the words and the break the text had are all there, in order.
    assert_eq!(wrapped.replace('\n', " "), text.replace('\n', " "));
    assert!(wrapped.contains("it.\nA"));
    assert_eq!(
        face.measure(&wrapped, 16.).height,
        wrapped.lines().count() as f32 * face.measure("i", 16.).height
    );

    // A word wider than the column breaks between its letters and loses none.
    let long = "abcdefghijklmnopqrstuvwxyz";
    let narrow = face.width(long, 16.) / 4.;
    let broken = face.wrap(long, 16., narrow);
    assert!(broken.lines().count() >= 4);
    assert!(broken.lines().all(|line| face.width(line, 16.) <= narrow));
    assert_eq!(broken.replace('\n', ""), long);

    // A column no letter fits in still ends: one letter a line.
    assert_eq!(face.wrap("ab", 16., 0.), "a\nb");

    // Cut after a number of lines: what stands in them is given back as it was wrapped.
    assert_eq!(
        face.clamp(text, 16., column, wrapped.lines().count()),
        wrapped
    );
    assert!(
        matches!(face.clamp(text, 16., whole, 2), std::borrow::Cow::Borrowed(same) if same == text)
    );
    // What does not ends in an ellipsis that still stands in the column, on the last line kept.
    let cut = face.clamp(text, 16., column, 1);
    let shown = cut
        .strip_suffix('\u{2026}')
        .expect("the cut line ends in an ellipsis");
    assert!(
        !shown.is_empty() && text.starts_with(shown) && !shown.ends_with(' '),
        "{cut:?}"
    );
    assert!(face.width(&cut, 16.) <= column);
    let two = face.clamp(long, 16., narrow, 2);
    assert_eq!(two.lines().count(), 2);
    assert_eq!(two.lines().next(), broken.lines().next());
    assert!(two.ends_with('\u{2026}') && two.lines().all(|line| face.width(line, 16.) <= narrow));
    // No lines asked for is one line; a column nothing fits in keeps the ellipsis alone.
    assert_eq!(
        face.clamp(long, 16., narrow, 0),
        face.clamp(long, 16., narrow, 1)
    );
    assert_eq!(face.clamp("ab", 16., 0., 1), "\u{2026}");
}

#[cfg(not(target_os = "android"))]
#[test]
fn height_constrained_measurement_matches_the_advance_actually_painted() {
    struct Sample {
        face: Typeface,
        scale: f32,
        height: f32,
        measured: TextSize,
    }
    impl xen::Render for Sample {
        type Action = ();
        fn render(&mut self, scene: &mut Scene<()>, view: Rect) -> Option<std::time::Duration> {
            scene.text_scale = self.scale;
            let label = self.face.label("Travel", 18., 0xffffff).align(Align::End);
            self.measured = label.measure_at_height(scene, self.height);
            label.paint(scene, view.band(0., self.height));
            None
        }
    }
    let mut h = xen::Headless::new(
        Sample {
            face: Typeface::new(ttf_noto_sans::REGULAR).unwrap(),
            scale: 1.,
            height: 30.,
            measured: TextSize::default(),
        },
        500,
        80,
    );
    for (scale, height) in [(1., 30.), (2., 68.), (2., 20.4)] {
        h.app_mut().scale = scale;
        h.app_mut().height = height;
        h.frame();
        let size = h.app().measured;
        let [Primitive::Text { x, y, .. }] = h.scene().primitives.as_slice() else {
            panic!("one line")
        };
        assert!((x + size.width - 500.).abs() < 0.001);
        assert!((y * 2. + size.height - height).abs() < 0.001);
    }
}
