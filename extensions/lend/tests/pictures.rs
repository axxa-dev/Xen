//! What the borrower draws is what the view is at home, picture after picture, whatever the paint.
mod common;
use common::{Call, Dice, SIDE, View, anything, drawn, kept, named, paint, scene};
use std::{collections::VecDeque, ops::RangeInclusive, sync::Arc};
use xen::*;
use xen_lend::{
    Digest, Limits,
    picture::{Borrowed, Faces, Frame, Lent, Next, Taken},
    wire::{Error, ToBorrower, ToLender},
};

/// The face of the engine and one of the application's.
fn faces() -> Faces {
    let mut faces = Faces::new();
    faces.add(named());
    faces
}

/// Both sides of a loan, and the messages between them.
struct Loan {
    lent: Lent,
    borrowed: Borrowed,
    limits: Limits,
    /// Physical pixels to a unit where the view is seen.
    scale: f32,
    /// Bytes of the last picture, and of the pixels that went before it.
    picture: usize,
    pixels: usize,
    images: usize,
    forgotten: usize,
    /// The borrower asks for a whole picture and not for a difference.
    asks_for_all: bool,
}

const FRAME: Frame<'static> = Frame {
    have: 0,
    answered: 0,
    caret: None,
    cursor: Cursor::Default,
    fallbacks: &[],
    provider: None,
};

impl Loan {
    fn new(shared: bool, limits: Limits) -> Self {
        Self::between(shared, limits.clone(), limits)
    }

    /// One in which the lender keeps to these limits, and the borrower to those.
    fn between(shared: bool, lender: Limits, limits: Limits) -> Self {
        let (all, none) = (faces(), Faces::default());
        let theirs = if shared { all.digests() } else { Vec::new() };
        let both = all.both(&theirs);
        assert_eq!(!both.is_empty(), shared);
        let borrower = if shared { &all } else { &none };
        Self {
            lent: Lent::new(lender, &all, &both).unwrap(),
            borrowed: Borrowed::new(limits.clone(), borrower, &both).unwrap(),
            limits,
            scale: 1.,
            picture: 0,
            pixels: 0,
            images: 0,
            forgotten: 0,
            asks_for_all: false,
        }
    }

    /// The view is seen at this scale from now on.
    fn scale(&mut self, scale: f32) {
        self.scale = scale;
    }

    /// Takes the paint over in a place that is as large, of which both sides know.
    fn cross(&mut self, painting: &Painting, frame: Frame<'_>) -> Result<bool, Error> {
        let (width, height) = painting.size;
        let view = OutletView {
            size: (width * painting.zoom, height * painting.zoom),
            scale: self.scale,
        };
        self.borrowed.look(view);
        self.lent.look(view);
        self.cross_as_told(painting, frame)
    }

    /// Takes the paint over, by the bytes of the messages alone, and says whether there was anything new. An error is
    /// the lender's own: whatever it sends has to be taken.
    fn cross_as_told(&mut self, painting: &Painting, frame: Frame<'_>) -> Result<bool, Error> {
        let Self {
            lent,
            borrowed,
            limits,
            pixels,
            images,
            forgotten,
            ..
        } = self;
        (*pixels, *images, *forgotten) = (0, 0, 0);
        let frame = Frame {
            have: if self.asks_for_all {
                0
            } else {
                borrowed.shown().number
            },
            ..frame
        };
        let mut taken = Ok(());
        let mut painting = painting.clone();
        let next = lent.next(&mut painting, &frame, &mut |parts| {
            let message = parts.concat();
            let read = ToBorrower::read(&message, limits).unwrap();
            match read {
                ToBorrower::Image { pixels: bytes, .. } => {
                    *pixels += bytes.len();
                    *images += 1;
                }
                ToBorrower::Forget(_) => *forgotten += 1,
                ref other => panic!("{other:?} before a picture"),
            }
            if taken.is_ok() {
                taken = borrowed
                    .take(&read)
                    .map(|taken| assert_eq!(taken, Taken::Held));
            }
        })?;
        let (Next::Picture(message) | Next::Same(message)) = next;
        self.picture = message.len();
        let new = matches!(next, Next::Picture(_));
        let read = ToBorrower::read(message, limits);
        let taken = taken.and_then(|()| borrowed.take(&read?));
        assert_eq!(taken.map(|taken| taken == Taken::New), Ok(new));
        Ok(new)
    }

    fn pasted(&self) -> Scene<u8> {
        let painting = self.borrowed.shown().painting.clone();
        scene((SIDE as f32, SIDE as f32), |s, r| s.paste(&painting, r))
    }
}

/// Physical pixels to a unit, as screens have them.
const SCALES: [f32; 4] = [1., 1.25, 1.5, 2.];

/// For scenes made of anything at all: a dozen merged bodies as large as a small view take longer than one should.
fn roomy() -> Limits {
    Limits {
        cover: 1 << 12,
        ..Limits::default()
    }
}

/// The pixels of a view that is shown from this corner of a larger window, whose application enlarges it by `zoom`. None
/// of the others may be another one than without the view.
fn shown_at(painting: &Painting, (x, y): (f32, f32), scale: f32, zoom: f32) -> Vec<u32> {
    let size = (420., 330.);
    let draw = |view: Option<&Painting>| {
        let mut s = Scene::<u8>::default();
        s.reset(Rect::new(0., 0., size.0 / zoom, size.1 / zoom));
        s.ui_scale = zoom;
        for row in 0..20 {
            let at = row as f32 * 17. / zoom;
            s.quad(
                Rect::new(0., at, 420. / zoom, 9. / zoom),
                0.,
                0x40_2010 + row * 9,
            );
            s.label(
                3. / zoom,
                at,
                11. / zoom,
                false,
                0xffcc88,
                "what is around it, and under it",
            );
        }
        if let Some(view) = view {
            let side = SIDE as f32 / zoom;
            s.paste(view, Rect::new(x / zoom, y / zoom, side, side));
        }
        let (w, h) = ((size.0 * scale) as u32, (size.1 * scale) as u32);
        let mut raster = Raster::new();
        raster.prepare(&s, scale * zoom);
        let mut pixels = vec![0; (w * h) as usize];
        raster.software(&mut pixels, w, h);
        (pixels, w as usize)
    };
    let ((with, width), (without, _)) = (draw(Some(painting)), draw(None));
    let [left, top, side] = [x, y, SIDE as f32].map(|v| (v * scale) as usize);
    let mut view = Vec::new();
    for (at, (row, bare)) in with.chunks(width).zip(without.chunks(width)).enumerate() {
        if (top..top + side).contains(&at) {
            view.extend_from_slice(&row[left..left + side]);
            assert!(row[..left] == bare[..left], "row {at} left of the view");
            assert!(
                row[left + side..] == bare[left + side..],
                "row {at} right of it"
            );
        } else {
            assert!(row == bare, "row {at} above the view or under it");
        }
    }
    view
}

/// How far two pictures are from each other: how many pixels differ, and by how much at most.
fn apart(a: &[u32], b: &[u32]) -> (usize, u32) {
    let channel = |p: u32, at: u32| p >> at & 255;
    let one = |(a, b): (&u32, &u32)| {
        [0, 8, 16]
            .map(|at| channel(*a, at).abs_diff(channel(*b, at)))
            .into_iter()
            .max()
            .unwrap()
    };
    let all = a.iter().zip(b).map(one);
    all.fold((0, 0), |(n, most), d| (n + usize::from(d > 0), most.max(d)))
}

#[test]
fn every_picture_of_a_changing_view_is_the_one_at_home() {
    for seed in 1..=16 {
        let mut dice = Dice(seed * 7919);
        let mut loan = Loan::new(true, roomy());
        let mut calls = anything(&mut dice, SIDE as f32, 0);
        for step in 0..9 {
            if step % 3 == 0 {
                common::put_run(&mut dice, &mut calls, SIDE as f32);
            }
            let original = scene((SIDE as f32, SIDE as f32), |s, _| paint(s, &calls));
            let painting = kept(&original);
            let scale = SCALES[step / 2 % 4];
            loan.scale(scale);
            loan.cross(&painting, FRAME).unwrap();
            assert!(
                drawn(&original, scale) == drawn(&loan.pasted(), scale),
                "scene {seed}, step {step}, at {scale}"
            );
            common::change(&mut dice, &mut calls, SIDE as f32);
        }
    }
}

#[test]
fn the_difference_between_any_two_scenes_makes_the_second_of_the_first() {
    for seed in 1..=24 {
        let mut dice = Dice(seed * 15_485_863);
        // One borrower in three has no face at all, and gets every letter as pixels.
        let mut loan = Loan::new(seed % 3 > 0, roomy());
        let scale = SCALES[seed as usize % 4];
        loan.scale(scale);
        let mut any = || {
            let mut calls = anything(&mut dice, SIDE as f32, 0);
            common::put_run(&mut dice, &mut calls, SIDE as f32);
            scene((SIDE as f32, SIDE as f32), |s, _| paint(s, &calls))
        };
        let (one, other) = (any(), any());
        for (step, original) in [&one, &other, &one].into_iter().enumerate() {
            loan.cross(&kept(original), FRAME).unwrap();
            assert!(
                drawn(original, scale) == drawn(&loan.pasted(), scale),
                "scenes {seed}, step {step}, at {scale}"
            );
        }
    }
}

#[test]
fn a_view_is_what_it_would_be_at_home_wherever_it_is_shown_and_changes_nothing_beside_it() {
    for seed in 1..=24 {
        let mut dice = Dice(seed * 32_452_843);
        let mut loan = Loan::new(seed % 3 > 0, roomy());
        let (scale, zoom) = (SCALES[seed as usize % 4], [1., 2., 0.5][seed as usize % 3]);
        loan.scale(scale);
        let mut calls = anything(&mut dice, SIDE as f32, 0);
        common::put_run(&mut dice, &mut calls, SIDE as f32);
        let original = kept(&scene((SIDE as f32, SIDE as f32), |s, _| paint(s, &calls)));
        loan.cross(&original, FRAME).unwrap();
        let shown = |painting| shown_at(painting, (124., 84.), scale, zoom);
        assert!(
            shown(&original) == shown(&loan.borrowed.shown().painting),
            "scene {seed} at {scale} and {zoom}"
        );
    }
}

#[test]
fn what_a_mapping_brings_from_far_away_is_left_out_and_nothing_else_is() {
    let quad = |rect| Primitive::Quad {
        rect,
        radii: Radii([0.; 4]),
        color: 0xff00ff,
        opacity: 1.,
        clip: rect,
    };
    // Numbers of this size are told apart in steps of 64 units: it would be cut in one place and stand in another.
    let far = 536_870_912.;
    for (x, y) in [(far, far), (0., far), (far, 0.), (far, -far)] {
        let away = vec![
            Primitive::Transform(Transform {
                scale: 1.,
                translation: (x, y),
            }),
            quad(Rect::new(-x, -y, 1e6, 1e6)),
            Primitive::LayerStart,
            quad(Rect::new(-x, -y, 1e6, 1e6)),
            Primitive::LayerEnd { opacity: 0.5 },
            Primitive::Transform(Transform::default()),
        ];
        let mut loan = Loan::new(true, Limits::default());
        loan.cross(&by_hand(away), FRAME).unwrap();
        let there = shown_at(&loan.borrowed.shown().painting, (124., 84.), 1., 1.);
        let without = scene((SIDE as f32, SIDE as f32), |s, r| {
            s.paste(&by_hand(Vec::new()), r);
        });
        assert!(drawn(&without, 1.) == there, "{x} {y}");
    }
}

/// Paint an application can only make by hand, piece after piece: between two quads, on a view of its own.
fn by_hand(one: Vec<Primitive>) -> Painting {
    let all = Rect::new(0., 0., SIDE as f32, SIDE as f32);
    let quad = |rect, color| Primitive::Quad {
        rect,
        radii: Radii([0.; 4]),
        color,
        opacity: 1.,
        clip: all,
    };
    let mut primitives = vec![quad(all, 0x204060)];
    primitives.extend(one);
    primitives.push(quad(Rect::new(100., 100., 20., 20.), 0xffcc00));
    Painting {
        size: (all.w, all.h),
        zoom: 1.,
        primitives,
        text: "é letters".into(),
        goo_shapes: vec![(Rect::new(10., 10., 30., 30.), 4.); 2],
        gradient_stops: vec![
            GradientStop::new(0., 0xff0000, 1.),
            GradientStop::new(1., 0x0000ff, 1.),
        ],
        ..Painting::default()
    }
}

/// Every kind of paint with this number somewhere in it, one place after the other. The piece it is in comes first.
fn with(v: f32) -> Vec<Vec<Primitive>> {
    let some = Rect::new(20., 20., 60., 60.);
    let quad = |rect, radius, opacity, clip| Primitive::Quad {
        rect,
        radii: Radii([radius; 4]),
        color: 0x808080,
        opacity,
        clip,
    };
    let text = |x, size, slant| Primitive::Text {
        x,
        y: 20.,
        size,
        bold: false,
        typeface: None,
        ligatures: true,
        weight: 400,
        slant,
        range: 0..4,
        color: 0xffffff,
        clip: some,
    };
    let ramp = |geometry, radius| Primitive::Gradient {
        rect: some,
        radii: Radii([radius; 4]),
        geometry,
        stops: 0..2,
        opacity: 1.,
        clip: some,
    };
    let line = |x| GradientGeometry::Linear {
        start: (x, 0.),
        end: (60., 60.),
    };
    let ring = |x, radius| GradientGeometry::Radial {
        center: (x, 20.),
        radius,
    };
    let shadow = |radius, x, blur, spread, opacity| Primitive::Shadow {
        rect: some,
        radii: Radii([radius; 4]),
        shadow: Shadow {
            offset: (x, 2.),
            blur,
            spread,
            color: 0,
            opacity,
            inset: false,
        },
        clip: Rect::new(0., 0., 160., 160.),
    };
    let map = |scale, x| {
        let translation = (x, 3.);
        Primitive::Transform(Transform { scale, translation })
    };
    let run = |x| Primitive::Glyphs {
        x,
        y: 30.,
        glyphs: common::run(&mut Dice(5)),
        color: 0xffffff,
        clip: some,
    };
    let plain = quad(some, 0., 1., some);
    let round = |rect, radius| Primitive::RoundedStart {
        rect,
        radii: Radii([radius; 4]),
    };
    let end = |opacity| Primitive::LayerEnd { opacity };
    let wide = Rect::new(20., 20., v, 60.);
    vec![
        vec![quad(wide, 0., 1., some)],
        vec![quad(some, 0., 1., wide)],
        vec![quad(Rect::new(v, 20., 60., 60.), 0., 1., some)],
        vec![quad(Rect::new(-v, -v, 2. * v, 2. * v), 0., 1., some)],
        vec![quad(some, v, 1., some)],
        vec![quad(some, 0., v, some)],
        vec![text(v, 13., 0.)],
        vec![text(20., v, 0.)],
        vec![text(20., 13., v)],
        vec![ramp(line(v), 0.)],
        vec![ramp(ring(v, 40.), 0.)],
        vec![ramp(ring(30., v.abs()), 0.)],
        vec![ramp(line(0.), v)],
        vec![shadow(v, 2., 4., 1., 1.)],
        vec![shadow(4., v, 4., 1., 1.)],
        vec![shadow(4., 2., v, 1., 1.)],
        vec![shadow(4., 2., 4., v, 1.)],
        vec![shadow(4., 2., 4., 1., v)],
        vec![run(v)],
        vec![end(v)],
        vec![round(some, v), plain.clone(), end(1.)],
        vec![round(wide, 4.), plain.clone(), end(1.)],
        vec![map(v.abs(), 3.), plain.clone()],
        vec![map(1.5, v), plain],
    ]
}

/// How paint that was made by hand looks at home, and how it looks to the borrower.
fn looks(one: Vec<Primitive>) -> (Vec<u32>, Vec<u32>) {
    let painting = by_hand(one);
    let home = scene((SIDE as f32, SIDE as f32), |s, r| s.paste(&painting, r));
    let mut loan = Loan::new(true, Limits::default());
    loan.cross(&painting, FRAME).unwrap();
    (drawn(&home, 1.), drawn(&loan.pasted(), 1.))
}

#[test]
fn a_number_out_of_reach_crosses_as_the_one_it_is_drawn_as() {
    // The engine squares some of them, so it cannot count with much larger ones itself.
    for v in [1e15, 2e9, -1., -1e15] {
        for (at, case) in with(v).into_iter().enumerate() {
            let (home, there) = looks(case);
            assert_eq!(apart(&home, &there), (0, 0), "{v}, case {at}");
        }
    }
    // As round as can be is often written like this.
    let some = Rect::new(20., 20., 60., 60.);
    let pill = |radii, color| Primitive::Quad {
        rect: some,
        radii,
        color,
        opacity: 1.,
        clip: some,
    };
    let (home, there) = looks(vec![pill(Radii([f32::INFINITY; 4]), 0xff80_8080)]);
    assert_eq!(home, there);
    let (inner, _) = looks(vec![pill(Radii([30.; 4]), 0x80_8080)]);
    assert_eq!(home, inner);
}

#[test]
fn a_piece_that_cannot_be_drawn_takes_nothing_else_along() {
    let mut cases: Vec<_> = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY]
        .into_iter()
        .flat_map(with)
        .collect();
    let text = |range| Primitive::Text {
        x: 20.,
        y: 20.,
        size: 13.,
        bold: false,
        typeface: None,
        ligatures: true,
        weight: 400,
        slant: 0.,
        range,
        color: 0xffffff,
        clip: Rect::new(20., 20., 60., 60.),
    };
    let blur = |sigma| Primitive::BackdropBlur {
        bounds: Rect::new(20., 20., 60., 60.),
        blur: Blur::new(sigma),
    };
    let goo = |range, soft, halo| Primitive::Goo {
        rect: Rect::new(20., 20., 60., 60.),
        range,
        soft,
        halo,
        color: 0x00ff00,
        clip: Rect::new(20., 20., 60., 60.),
    };
    cases.extend([f32::NAN, f32::INFINITY, 1e5, 1e9, 1e15].map(|v| vec![goo(0..2, v, 0.)]));
    cases.extend([f32::NAN, f32::INFINITY].map(|v| vec![goo(0..2, 1., v)]));
    cases.push(vec![goo(5..9, 1., 0.)]);
    // Ranges past the end and into the middle of a letter, and blurs of everything.
    cases.extend(
        [
            text(0..99),
            text(1..4),
            blur(f32::NAN),
            blur(1e30),
            blur(-1.),
        ]
        .map(|one| vec![one]),
    );
    for (at, case) in cases.into_iter().enumerate() {
        let without = drawn(
            &scene((SIDE as f32, SIDE as f32), |s, r| {
                let rest = match &case[0] {
                    // The group is there, and only its outline is not.
                    Primitive::RoundedStart { .. } => {
                        [&[Primitive::LayerStart], &case[1..]].concat()
                    }
                    _ => case[1..].to_vec(),
                };
                s.paste(&by_hand(rest), r);
            }),
            1.,
        );
        let mut loan = Loan::new(true, Limits::default());
        loan.cross(&by_hand(case.clone()), FRAME).unwrap();
        let there = drawn(&loan.pasted(), 1.);
        // The engine draws some of them, somewhere.
        assert!(there == without || there == looks(case).0, "case {at}");
    }
}

#[test]
fn groups_that_do_not_close_are_closed() {
    let quad = Primitive::Quad {
        rect: Rect::new(20., 20., 60., 60.),
        radii: Radii([0.; 4]),
        color: 0x808080,
        opacity: 1.,
        clip: Rect::new(0., 0., 90., 90.),
    };
    let (start, end) = (Primitive::LayerStart, Primitive::LayerEnd { opacity: 0.5 });
    for case in [
        vec![end.clone(), quad.clone()],
        vec![start.clone(), quad.clone()],
        vec![start, quad, end.clone(), end],
    ] {
        let (home, there) = looks(case);
        assert_eq!(home, there);
    }
}

#[test]
fn it_is_the_same_paint_and_not_only_the_same_pixels() {
    for seed in 1..=40 {
        let mut dice = Dice(seed * 104_729);
        let mut loan = Loan::new(true, roomy());
        let mut calls = anything(&mut dice, SIDE as f32, 0);
        for step in 0..8 {
            let painting = kept(&scene((SIDE as f32, SIDE as f32), |s, _| paint(s, &calls)));
            loan.cross(&painting, FRAME).unwrap();
            let shown = &loan.borrowed.shown().painting;
            assert_eq!(
                View::of(&painting).without_pixels(),
                View::of(shown).without_pixels(),
                "scene {seed}, step {step}"
            );
            common::change(&mut dice, &mut calls, SIDE as f32);
        }
    }
}

#[test]
fn a_text_in_a_face_the_borrower_lacks_has_the_same_pixels() {
    let face = Typeface::new(ttf_noto_sans::BOLD).unwrap();
    for (scale, map) in [
        (1., 1.),
        (1.5, 1.),
        (2., 1.),
        (1.25, 1.1),
        (3., 0.7),
        (1., 2.3),
    ] {
        let mut loan = Loan::new(false, Limits::default());
        loan.scale(scale);
        for step in 0..3 {
            let original = scene((SIDE as f32, SIDE as f32), |s, r| {
                s.quad(r, 0., 0x204060);
                let map = Transform {
                    scale: map,
                    translation: (3.3 * step as f32, 1.7),
                };
                s.transform(map, |s| {
                    s.label(4., 4., 13., false, 0xf0c010, "Unnamed AVATAR fi 0O");
                    s.label(
                        4.,
                        24.,
                        13.,
                        true,
                        0x000000,
                        "Black on blue\nand below, too",
                    );
                    face.paint(
                        s,
                        Rect::new(4., 60., 90., 20.),
                        14.,
                        0x40ff80,
                        "Cut off here, na",
                    );
                    let leaning = face.clone().slant(12.).weight(300).ligatures(false);
                    leaning.paint(
                        s,
                        Rect::new(10.3, 80.4, 140., 30.),
                        17.,
                        0xffffff,
                        "Leaning",
                    );
                });
            });
            let painting = kept(&original);
            loan.cross(&painting, FRAME).unwrap();
            let texts = &loan.borrowed.shown().painting.text;
            assert!(texts.is_empty(), "no letters cross as text: {texts}");
            let (home, there) = (drawn(&original, scale), drawn(&loan.pasted(), scale));
            assert_eq!(apart(&home, &there), (0, 0), "at {scale}×{map}");
        }
    }
}

/// The runs of masks in the picture the borrower shows.
fn runs(loan: &Loan) -> Vec<Glyphs> {
    let pieces = loan.borrowed.shown().painting.primitives.iter();
    let runs = pieces.filter_map(|one| match one {
        Primitive::Glyphs { glyphs, .. } => Some(glyphs.clone()),
        _ => None,
    });
    runs.collect()
}

#[test]
fn letters_cross_once_and_a_text_that_moves_crosses_as_its_place() {
    let mut loan = Loan::new(false, Limits::default());
    let page = |line: &str, top: f32| {
        scene((SIDE as f32, SIDE as f32), |s, _| {
            for y in 0..5 {
                let ink = 0xffffff - y * 0x20;
                s.label(
                    2.,
                    top + y as f32 * 16.,
                    12.,
                    false,
                    ink,
                    "minimum illumination",
                );
            }
            s.label(2., top + 80., 12., false, 0xffffff, line);
        })
    };
    let mut cross = |line: &str, top: f32| {
        let original = page(line, top);
        loan.cross(&kept(&original), FRAME).unwrap();
        assert!(
            drawn(&original, 1.) == drawn(&loan.pasted(), 1.),
            "{line} at {top}"
        );
        (runs(&loan), loan.picture)
    };
    let (first, whole) = cross("ten", 0.);
    assert_eq!(first.len(), 6);
    assert!(first[..5].iter().all(|run| run.id() == first[0].id()));
    let masks = |runs: &[Glyphs]| {
        let all = runs.iter().flat_map(|run| run.masks());
        let ids: std::collections::HashSet<_> = all.map(|(mask, _)| mask.resource().id()).collect();
        ids
    };
    // m, i, n, u, l, a, t, o and e, each at one place between the pixels.
    assert!(
        masks(&first).len() <= 9 && whole < 1600,
        "{} in {whole}",
        masks(&first).len()
    );
    let (other, bytes) = cross("a ten", 0.);
    assert!(masks(&other).is_subset(&masks(&first)));
    assert!(bytes < 160, "{bytes} for one short text of known letters");
    let (again, bytes) = cross("ten", 0.);
    assert_eq!(again[5].id(), first[5].id(), "it was there before");
    assert!(bytes < 120, "{bytes} for a text that is known");
    let (moved, bytes) = cross("ten", 7.);
    assert!(moved.iter().zip(&first).all(|(a, b)| a.id() == b.id()));
    assert!(bytes < 60 + 6 * 34, "{bytes} for six texts that moved");
}

#[test]
fn a_run_the_application_painted_crosses_for_what_is_seen_of_it() {
    // A page of its own, as high as sixty thousand pixels: more than one step of a letter can say.
    let mask = |side: u32| Mask::coverage(side, side, vec![200; (side * side) as usize]).unwrap();
    let (small, large) = (mask(3), mask(9));
    let rows = (0..4000).map(|row| {
        let mask = if row % 7 == 0 { &large } else { &small };
        (mask.clone(), (row % 40, row * 15))
    });
    let run = Glyphs::new(rows);
    let limits = Limits {
        runs: 1000,
        ..Limits::default()
    };
    let mut loan = Loan::new(true, limits);
    let mut known = Vec::new();
    for top in [0., -5., -300., -31_000.4, -32_900., -59_990., 0., 200.] {
        let original = scene((SIDE as f32, SIDE as f32), |s, _| {
            s.glyphs(20.5, top, &run, 0x80ff00);
            s.glyphs(20.5, 40., &run, 0x0080ff);
        });
        loan.cross(&kept(&original), FRAME).unwrap();
        assert!(
            drawn(&original, 1.) == drawn(&loan.pasted(), 1.),
            "at {top}"
        );
        let shown = runs(&loan);
        assert!(shown.iter().all(|run| run.masks().len() < 100));
        known.push(shown[0].id());
    }
    assert_eq!(known[0], known[1], "five pixels further it is the same run");
    assert_eq!(runs(&loan).len(), 1, "one of them is out of sight");
}

#[test]
fn a_letter_that_follows_the_ink_crosses_for_each_ink() {
    // The pen is drawn partly in the ink of the text, the grin in its own colours alone.
    const PICTURES: &[u8] = include_bytes!("../../../draw/tests/fonts/pictures.ttf");
    let pictures = Typeface::embedded(PICTURES).unwrap();
    let mut loan = Loan::new(false, Limits::default());
    let mut masks = Vec::new();
    for ink in [0xff0000, 0x00ff00, 0xff0000] {
        let original = scene((SIDE as f32, SIDE as f32), |s, view| {
            pictures.paint(s, view, 30., ink, "\u{1f58b}\u{fe0f}\u{1f600}");
        });
        loan.cross(&kept(&original), FRAME).unwrap();
        assert!(
            drawn(&original, 1.) == drawn(&loan.pasted(), 1.),
            "in {ink:x}"
        );
        let runs = runs(&loan);
        let [(pen, _), (grin, _)] = runs[0].masks() else {
            panic!("{} letters", runs[0].masks().len());
        };
        assert!(pen.coloured() && grin.coloured());
        masks.push([pen.resource().id(), grin.resource().id()]);
    }
    assert_ne!(masks[0][0], masks[1][0]);
    assert_eq!(masks[0][1], masks[1][1]);
    assert_eq!(masks[0], masks[2], "both were there before");
}

#[test]
fn more_letters_than_can_be_spoken_of_begin_anew() {
    let runs_out = Limits {
        runs: 60,
        ..Limits::default()
    };
    let fills = Limits {
        masks: 0,
        ..Limits::default()
    };
    for (limits, size) in [(runs_out, 12.), (fills, 300.)] {
        let mut loan = Loan::new(false, limits);
        let mut whole = 0;
        for step in 0..40u8 {
            let word: String = (0..6)
                .map(|i| char::from(b'A' + (step * 5 + i * 3) % 50))
                .collect();
            let original = scene((SIDE as f32, SIDE as f32), |s, _| {
                s.label(2., 2., 12., false, 0xffffff, "stays");
                s.label(2., 30., size, false, 0xffffff, &word);
            });
            let before = runs(&loan).first().map(Glyphs::id);
            loan.cross(&kept(&original), FRAME).unwrap();
            assert!(
                drawn(&original, 1.) == drawn(&loan.pasted(), 1.),
                "step {step}"
            );
            whole += usize::from(runs(&loan).first().map(Glyphs::id) != before);
        }
        assert!((3..30).contains(&whole), "{whole}");
    }
}

#[test]
fn what_a_face_lacks_is_drawn_by_the_lender() {
    // Pictures of a face the borrower has never heard of, in a text whose own face both have.
    const PICTURES: &[u8] = include_bytes!("../../../draw/tests/fonts/pictures.ttf");
    let pictures = Typeface::embedded(PICTURES).unwrap();
    let mut loan = Loan::new(true, Limits::default());
    let mut original = Scene::<u8>::default();
    original.reset(Rect::new(0., 0., SIDE as f32, SIDE as f32));
    pictures.fallback(&mut original);
    original.quad(Rect::new(0., 0., 160., 160.), 0., 0x336699);
    original.label(4., 4., 20., false, 0xffff00, "Grin 😀 and more");
    original.label(4., 40., 20., false, 0xffff00, "Only letters");
    let painting = kept(&original);
    let fallbacks = original.fallback_fonts.clone();
    let frame = Frame {
        fallbacks: &fallbacks,
        ..FRAME
    };
    loan.cross(&painting, frame).unwrap();
    assert_eq!(loan.borrowed.shown().painting.text, "Only letters");
    let (home, there) = (drawn(&original, 1.), drawn(&loan.pasted(), 1.));
    assert_eq!(apart(&home, &there), (0, 0));
}

#[test]
fn a_letter_unlike_others_crosses_as_its_mask() {
    // A face of which all letters are twice as high and as wide as those of others: half as many of its units are as
    // long as a text is large.
    let mut file = ttf_noto_sans::REGULAR.to_vec();
    let entry = file.windows(4).position(|name| name == b"head").unwrap();
    let head = u32::from_be_bytes(file[entry + 8..entry + 12].try_into().unwrap());
    let units = &mut file[head as usize + 18..][..2];
    let half = u16::from_be_bytes([units[0], units[1]]) / 2;
    units.copy_from_slice(&half.to_be_bytes());
    let giant = Typeface::new(file).unwrap();
    let mut all = faces();
    all.add(&giant);
    let (both, limits) = (all.digests(), Limits::default());
    let mut loan = Loan::new(true, limits.clone());
    loan.lent = Lent::new(limits.clone(), &all, &both).unwrap();
    loan.borrowed = Borrowed::new(limits, &all, &both).unwrap();
    for (text, masks) in [("ill, it", 0), ("ill, WE", 1), ("till", 0)] {
        let original = scene((SIDE as f32, SIDE as f32), |s, view| {
            giant.paint(s, view, 30., 0xffffff, text);
        });
        loan.cross(&kept(&original), FRAME).unwrap();
        assert_eq!(runs(&loan).len(), masks, "{text}");
        assert!(drawn(&original, 1.) == drawn(&loan.pasted(), 1.), "{text}");
    }
}

#[test]
fn a_face_whose_letters_have_colours_is_not_shared() {
    let mut all = faces();
    let before = all.digests();
    for file in [
        &include_bytes!("../../../draw/tests/fonts/pictures.ttf")[..],
        include_bytes!("../../../draw/tests/fonts/strikes-cbdt.ttf"),
        include_bytes!("../../../draw/tests/fonts/strikes-sbix.ttf"),
    ] {
        all.add(&Typeface::embedded(file).unwrap());
        assert_eq!(all.digests(), before);
    }
}

#[test]
fn a_surface_crosses_as_what_it_shows_now() {
    let mut loan = Loan::new(true, Limits::default());
    let pixels = |shade: u8, alpha: u8| -> Vec<u8> {
        let one = |i: u32| {
            let c = |v: u32| (v * u32::from(alpha) / 255) as u8;
            [c(i % 200), c(u32::from(shade)), c(90), alpha]
        };
        (0..20 * 10).flat_map(one).collect()
    };
    let mut surface = Surface::new(20, 10, pixels(1, 255)).unwrap();
    for (shade, alpha) in [(1, 255), (200, 255), (200, 120), (200, 0)] {
        assert!(surface.replace(20, 10, pixels(shade, alpha)));
        let original = scene((SIDE as f32, SIDE as f32), |s, r| {
            s.quad(r, 0., 0x808080);
            surface.paint(s, Rect::new(10., 10., 20., 10.));
            (&surface.clone().sampling(Sampling::Nearest)).paint(s, Rect::new(10., 50., 70., 35.));
        });
        assert!(loan.cross(&kept(&original), FRAME).unwrap());
        assert_eq!(loan.images, 1, "once for both places");
        assert!(drawn(&original, 1.) == drawn(&loan.pasted(), 1.), "{alpha}");
    }
}

#[test]
fn a_large_picture_shown_small_crosses_small_and_looks_the_same() {
    let mut loan = Loan::new(true, Limits::default());
    let (w, h) = (1200u32, 900u32);
    let photo: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            [
                (i % w / 5) as u8,
                (i / w / 4) as u8,
                (i * 7 % 251) as u8,
                255,
            ]
        })
        .collect();
    let photo = Picture::rgba(w, h, photo).unwrap();
    for sampling in [Sampling::Area, Sampling::Nearest] {
        let photo = photo.clone().sampling(sampling);
        let original = scene((SIDE as f32, SIDE as f32), |s, _| {
            photo.paint(s, Rect::new(20., 20., 120., 90.));
        });
        loan.cross(&kept(&original), FRAME).unwrap();
        assert_eq!(loan.pixels, 120 * 90 * 4);
        assert!(
            drawn(&original, 1.) == drawn(&loan.pasted(), 1.),
            "{sampling:?}"
        );
    }
    // For another scale it is another picture.
    loan.scale(2.);
    let original = scene((SIDE as f32, SIDE as f32), |s, _| {
        photo.paint(s, Rect::new(20., 20., 120., 90.));
    });
    loan.cross(&kept(&original), FRAME).unwrap();
    assert_eq!(loan.pixels, 240 * 180 * 4);
    assert!(drawn(&original, 2.) == drawn(&loan.pasted(), 2.));
}

#[test]
fn a_blur_that_reads_outside_of_the_view_is_left_out() {
    let mut loan = Loan::new(true, Limits::default());
    let blurs = |loan: &Loan| {
        let shown = loan.borrowed.shown().painting.clone();
        let blurs = |one: &&Primitive| matches!(one, Primitive::BackdropBlur { .. });
        shown.primitives.iter().filter(blurs).count()
    };
    let view = |bounds: Rect, sigma: f32, map: f32| {
        kept(&scene((SIDE as f32, SIDE as f32), |s, r| {
            s.quad(r, 0., 0x336699);
            s.scale_about((0., 0.), map, |s| s.backdrop_blur(bounds, sigma));
        }))
    };
    let middle = Rect::new(60., 60., 40., 40.);
    for (bounds, sigma, map, stays) in [
        (middle, 4., 1., 1),
        (middle, 14., 1., 0),
        (Rect::new(10., 60., 40., 40.), 4., 1., 0),
        (Rect::new(60., 60., 90., 40.), 4., 1., 0),
        (middle, 4., 0.4, 1),
        (middle, 4., 1.5, 0),
        (middle, 4., 1., 1),
    ] {
        loan.cross(&view(bounds, sigma, map), FRAME).unwrap();
        assert_eq!(blurs(&loan), stays, "{bounds:?} {sigma} {map}");
    }
}

#[test]
fn a_loan_does_not_end_for_a_view_that_takes_long() {
    // Of these a few are a dozen merged bodies as large as the view, blurs and shadows over each other.
    let mut left_out = 0;
    for seed in 1..=200_u32 {
        let mut dice = Dice(seed.wrapping_mul(32_452_843) | 1);
        let mut loan = Loan::new(true, Limits::default());
        loan.scale(2.);
        let mut calls = anything(&mut dice, SIDE as f32, 0);
        for step in 0..3 {
            let original = kept(&scene((SIDE as f32, SIDE as f32), |s, _| paint(s, &calls)));
            loan.cross(&original, FRAME)
                .unwrap_or_else(|error| panic!("scene {seed}, step {step}: {error:?}"));
            let there = loan.borrowed.shown().painting.primitives.iter();
            let nothing = |one: &&Primitive| matches!(one, Primitive::Quad { opacity: 0., .. });
            left_out += there.filter(nothing).count();
            common::change(&mut dice, &mut calls, SIDE as f32);
        }
    }
    assert!(left_out > 0, "none of them takes long");
}

#[test]
fn blurs_beyond_half_of_the_time_are_left_out_and_the_loan_goes_on() {
    let mut loan = Loan::new(true, Limits::default());
    // The first few of them take as long as a picture this small may take for its blurs.
    let page = |blurs: usize, shade: u32| {
        kept(&scene((SIDE as f32, SIDE as f32), |s, r| {
            s.quad(r, 0., 0x336699 + shade);
            for _ in 0..blurs {
                s.backdrop_blur(Rect::new(70., 70., 20., 20.), 0.5);
            }
            s.label(10., 10., 13., false, 0xffffff, "it is still there");
        }))
    };
    let mut shown = |painting: &Painting| {
        loan.cross(painting, FRAME).unwrap();
        let shown = loan.borrowed.shown().painting.clone();
        let blurs = |one: &&Primitive| matches!(one, Primitive::BackdropBlur { .. });
        assert_eq!(shown.text, "it is still there");
        shown.primitives.iter().filter(blurs).count()
    };
    assert_eq!(shown(&page(10, 0)), 10);
    let most = shown(&page(1000, 0));
    assert!((100..400).contains(&most), "{most}");
    // The same page again, and one with less in it: what was left out is there once there is time for it.
    assert_eq!(shown(&page(1000, 1)), most);
    assert_eq!(shown(&page(20, 1)), 20);
}

#[test]
fn a_view_full_of_dimmed_buttons_can_be_lent() {
    let icon = Outline::new().circle(12., 12., 9.);
    let icon = Shape::builder(Rect::new(0., 0., 24., 24.)).fill(&icon, Fill::NonZero);
    let icon = icon.build();
    let original = scene((SIDE as f32, SIDE as f32), |s, _| {
        for at in 0..400 {
            let place = Rect::new((at % 20) as f32 * 8., (at / 20) as f32 * 8., 7., 7.);
            s.opacity(0.4, |s| {
                s.quad(place, 2., 0x8080ff);
                icon.ink(0xffffff).paint(s, place);
            });
        }
    });
    let mut loan = Loan::new(true, Limits::default());
    loan.cross(&kept(&original), FRAME).unwrap();
    assert!(drawn(&original, 1.) == drawn(&loan.pasted(), 1.));
}

#[test]
fn one_changed_line_costs_that_line() {
    let mut loan = Loan::new(true, Limits::default());
    let page = |changed: usize, text: &str| {
        kept(&scene((800., 1000.), |s, r| {
            s.quad(r, 0., 0x101010);
            for line in 0..60 {
                let y = line as f32 * 16.;
                for run in 0..8 {
                    let text = if line == changed && run == 3 {
                        text
                    } else {
                        "a run of text"
                    };
                    s.label(run as f32 * 90., y, 12., false, 0xc0c0c0 + run, text);
                }
            }
        }))
    };
    assert!(loan.cross(&page(5, "x"), FRAME).unwrap());
    let whole = loan.picture;
    assert!(!loan.cross(&page(5, "x"), FRAME).unwrap(), "nothing is new");
    assert!(loan.cross(&page(5, "other letters"), FRAME).unwrap());
    assert!(loan.picture < 200, "{} of {whole}", loan.picture);
    assert!(loan.cross(&page(9, "other letters"), FRAME).unwrap());
    assert!(loan.picture < 300, "{} of {whole}", loan.picture);
}

#[test]
fn pieces_that_moved_in_the_order_are_kept() {
    let mut loan = Loan::new(true, Limits::default());
    let page = |first: usize| {
        kept(&scene((800., 1000.), |s, _| {
            for block in 0..10 {
                let block = (block + first) % 10;
                for line in 0..6 {
                    let y = (block * 100 + line * 16) as f32;
                    s.label(
                        8.,
                        y,
                        12.,
                        false,
                        0xffffff,
                        &format!("block {block} line {line}"),
                    );
                }
            }
        }))
    };
    loan.cross(&page(0), FRAME).unwrap();
    let whole = loan.picture;
    loan.cross(&page(7), FRAME).unwrap();
    assert!(loan.picture < 100, "{} of {whole}", loan.picture);
}

#[test]
fn regions_cross_and_keep_who_encloses_whom() {
    let mut loan = Loan::new(true, Limits::default());
    let page = |items: std::ops::Range<usize>, value: f32| {
        kept(&scene((SIDE as f32, SIDE as f32), |s, r| {
            s.describe(Description::new(Role::List, r).name("Files"), |s| {
                for item in items {
                    let at = Rect::new(4., 4. + item as f32 * 12., 100., 11.);
                    s.describe(Description::new(Role::ListItem, at), |s| {
                        s.label(5., at.y, 9., false, 0xffffff, &format!("file {item}"));
                    });
                }
            });
            let slider = Description::new(Role::Slider, Rect::new(4., 140., 50., 10.));
            let value = Value::Number {
                value,
                min: 0.,
                max: f32::INFINITY,
            };
            s.describe(slider.name("Size").value(value), |_| {});
            let on = Description::new(Role::Switch, Rect::new(60., 140., 50., 10.));
            s.describe(on.name("On").value(Value::On(true)), |_| {});
        }))
    };
    for (items, value) in [(0..3, 1.), (0..5, 1.), (2..5, 2.), (2..5, 2.), (0..0, 2.)] {
        let mut painting = page(items, value);
        loan.cross(&painting, FRAME).unwrap();
        // A number that is none for every reader is no value.
        for region in &mut painting.regions {
            if matches!(region.value, Value::Number { .. }) {
                region.value = Value::None;
            }
        }
        assert_eq!(loan.borrowed.shown().painting.regions, painting.regions);
    }
}

#[test]
fn a_caret_a_shape_of_the_pointer_and_what_was_answered_cross_without_paint() {
    let mut loan = Loan::new(true, Limits::default());
    let painting = kept(&scene((SIDE as f32, SIDE as f32), |s, r| {
        s.quad(r, 0., 0xff)
    }));
    loan.cross(&painting, FRAME).unwrap();
    let before = loan.borrowed.shown().painting.clone();
    let caret = Some(Rect::new(10., 20., 1., 14.));
    let frame = Frame {
        caret,
        cursor: Cursor::Text,
        answered: 7,
        ..FRAME
    };
    assert!(loan.cross(&painting, frame).unwrap());
    let shown = loan.borrowed.shown();
    assert_eq!(
        (shown.caret, shown.cursor, shown.answered),
        (caret, Cursor::Text, 7)
    );
    assert_eq!(View::of(&before), View::of(&shown.painting));
    // Only an answer is new.
    let frame = Frame {
        answered: 9,
        ..frame
    };
    assert!(!loan.cross(&painting, frame).unwrap());
    assert_eq!(loan.borrowed.shown().answered, 9);
    let lost = Frame {
        caret: Some(Rect::new(f32::NAN, 0., 1., 1.)),
        ..frame
    };
    loan.cross(&painting, lost).unwrap();
    assert_eq!(loan.borrowed.shown().caret, None);
}

#[test]
fn a_borrower_that_has_another_picture_gets_the_whole() {
    let mut loan = Loan::new(true, Limits::default());
    let page = |x: f32| {
        kept(&scene((SIDE as f32, SIDE as f32), |s, _| {
            s.quad(Rect::new(x, 2., 20., 20.), 0., 0xff);
            s.quad(Rect::new(50., 50., 20., 20.), 0., 0xff00);
        }))
    };
    loan.cross(&page(1.), FRAME).unwrap();
    loan.cross(&page(2.), FRAME).unwrap();
    // A picture is lost on its way.
    let mut message = Vec::new();
    let have = loan.borrowed.shown().number;
    let mut lost = page(3.);
    let next = loan
        .lent
        .next(&mut lost, &Frame { have, ..FRAME }, &mut |_| {});
    assert!(matches!(next, Ok(Next::Picture(_))));
    // The one after it is a difference from the one that was lost.
    let have = loan.lent.number();
    let frame = Frame { have, ..FRAME };
    if let Next::Picture(bytes) = loan.lent.next(&mut page(4.), &frame, &mut |_| {}).unwrap() {
        message.extend_from_slice(bytes);
    }
    let read = ToBorrower::read(&message, &loan.limits).unwrap();
    let before = loan.borrowed.shown().painting.clone();
    assert_eq!(loan.borrowed.take(&read), Err(Error::Base));
    assert!(Arc::ptr_eq(&before, &loan.borrowed.shown().painting));
    // It says what it has, which is not the last one, and is helped.
    loan.cross(&page(5.), FRAME).unwrap();
    assert_eq!(
        View::of(&page(5.)),
        View::of(&loan.borrowed.shown().painting)
    );
}

#[test]
fn a_picture_that_is_wrong_anywhere_leaves_the_one_there_is() {
    let mut loan = Loan::new(true, Limits::default());
    let mut dice = Dice(4711);
    let mut calls = anything(&mut dice, SIDE as f32, 0);
    let view = |calls: &[Call]| kept(&scene((SIDE as f32, SIDE as f32), |s, _| paint(s, calls)));
    loan.cross(&view(&calls), FRAME).unwrap();
    for _ in 0..40 {
        common::change(&mut dice, &mut calls, SIDE as f32);
        let before = View::of(&loan.borrowed.shown().painting);
        let number = loan.borrowed.shown().number;
        let frame = Frame {
            have: number,
            ..FRAME
        };
        let Loan {
            lent,
            borrowed,
            limits,
            ..
        } = &mut loan;
        let next = lent.next(&mut view(&calls), &frame, &mut |parts| {
            let message = parts.concat();
            let read = ToBorrower::read(&message, limits).unwrap();
            borrowed.take(&read).unwrap();
        });
        let Next::Picture(message) = next.unwrap() else {
            continue;
        };
        let good = ToBorrower::read(message, limits).unwrap();
        for _ in 0..60 {
            let broken = common::spoiled(&mut dice, message);
            let Ok(read) = ToBorrower::read(&broken, limits) else {
                continue;
            };
            // What is not in the sum may be another number and still be one: the size, the caret, the pointer.
            let (ToBorrower::Picture(a), ToBorrower::Picture(b)) = (&read, &good) else {
                continue;
            };
            if (a.operations, a.count, a.sum, a.base) == (b.operations, b.count, b.sum, b.base) {
                continue;
            }
            assert!(borrowed.take(&read).is_err());
            assert_eq!(View::of(&borrowed.shown().painting), before);
            assert_eq!(borrowed.shown().number, number);
        }
        borrowed.take(&good).unwrap();
    }
}

#[test]
fn the_memory_of_older_pictures_is_used_again() {
    let mut loan = Loan::new(true, Limits::default());
    let page = |x: f32| {
        kept(&scene((160., 160.), |s, _| {
            s.quad(Rect::new(x, 2., 20., 20.), 0., 0xff)
        }))
    };
    let mut seen = std::collections::HashSet::new();
    for step in 0..50 {
        loan.cross(&page(step as f32), FRAME).unwrap();
        seen.insert(Arc::as_ptr(&loan.borrowed.shown().painting));
    }
    assert!(seen.len() <= 3, "{} paintings", seen.len());
    // One that is still held is left alone.
    let held = loan.borrowed.shown().painting.clone();
    let was = View::of(&held);
    for step in 0..10 {
        loan.cross(&page(step as f32 + 0.5), FRAME).unwrap();
    }
    assert_eq!(View::of(&held), was);
}

#[test]
fn pictures_nothing_shows_any_more_make_room_for_others() {
    let limits = Limits {
        pictures: 20 * 64,
        images: 100,
        ..Limits::default()
    };
    let mut loan = Loan::new(true, limits);
    let mut dice = Dice(99);
    let mut forgotten = 0;
    for step in 0..60 {
        let count = 1 + step % 4;
        let original = scene((SIDE as f32, SIDE as f32), |s, _| {
            for at in 0..count {
                let pixels: Vec<u8> = (0..8 * 8 * 4).map(|_| dice.below(256) as u8).collect();
                let picture = Picture::rgba(8, 8, pixels).unwrap();
                picture.paint(s, Rect::new(at as f32 * 20., 5., 16., 16.));
            }
        });
        loan.cross(&kept(&original), FRAME).unwrap();
        forgotten += loan.forgotten;
        assert!(drawn(&original, 1.) == drawn(&loan.pasted(), 1.), "{step}");
    }
    assert!(forgotten > 100, "{forgotten}");
    // More at once than half of what there may be: the last is left out, until another one is gone.
    let pictures: Vec<_> = (0..11u8)
        .map(|at| Picture::rgba(8, 8, [at * 20, 9, 99, 255].repeat(64)).unwrap())
        .collect();
    let mut page = |shown: &[Picture]| {
        let original = scene((SIDE as f32, SIDE as f32), |s, _| {
            for (at, picture) in shown.iter().enumerate() {
                picture.paint(s, Rect::new(at as f32 * 10., 5., 8., 8.));
            }
        });
        loan.cross(&kept(&original), FRAME).unwrap();
        let shown = loan.borrowed.shown().painting.primitives.iter();
        let same = drawn(&original, 1.) == drawn(&loan.pasted(), 1.);
        (
            shown
                .filter(|one| matches!(one, Primitive::Image { .. }))
                .count(),
            same,
        )
    };
    assert_eq!(page(&pictures), (10, false));
    assert_eq!(page(&pictures[1..]), (10, true));
}

#[test]
fn a_whole_picture_takes_nothing_back_that_the_borrower_still_shows() {
    let limits = Limits {
        pictures: 20 * 64,
        images: 100,
        ..Limits::default()
    };
    let mut loan = Loan::new(true, limits);
    let page = |shade: u8, count: usize| {
        scene((SIDE as f32, SIDE as f32), |s, _| {
            for at in 0..count {
                let pixels = [shade, at as u8, 99, 255].repeat(64);
                let picture = Picture::rgba(8, 8, pixels).unwrap();
                picture.paint(s, Rect::new(at as f32 * 10., 5., 8., 8.));
            }
        })
    };
    // Some that nothing shows any more, and as many as one picture may have.
    loan.cross(&kept(&page(1, 5)), FRAME).unwrap();
    loan.cross(&kept(&page(2, 10)), FRAME).unwrap();
    // The next one is made of others and whole. To bring them all, room is needed while the last one is still shown.
    loan.asks_for_all = true;
    let other = page(3, 10);
    loan.cross(&kept(&other), FRAME).unwrap();
    assert_eq!(loan.forgotten, 5);
    assert!(drawn(&other, 1.) == drawn(&loan.pasted(), 1.));
}

#[test]
fn letters_there_is_no_room_for_are_left_out_and_the_others_are_there() {
    let limits = Limits {
        masks: 0,
        ..Limits::default()
    };
    let mut loan = Loan::new(false, limits);
    let page = |great: bool, ink: u32| {
        scene((SIDE as f32, SIDE as f32), |s, _| {
            s.label(2., 2., 12., false, ink, "small");
            if great {
                // What is seen of it are pixels of one letter.
                s.label(2., 20., 2500., false, ink, "Great");
            }
            s.label(2., 140., 12., false, ink, "small too");
        })
    };
    for (step, great) in [true, true, false, true].into_iter().enumerate() {
        let ink = 0xffffff - step as u32;
        loan.cross(&kept(&page(great, ink)), FRAME).unwrap();
        assert!(
            drawn(&page(false, ink), 1.) == drawn(&loan.pasted(), 1.),
            "{step}"
        );
    }
}

#[test]
fn letters_there_is_no_time_for_are_left_out_and_what_comes_after_them_is_there() {
    // In a view this small the time for letters that are larger than it is gone before the room for their masks is.
    let view = Rect::new(0., 0., SIDE as f32, SIDE as f32);
    let mut most = 0;
    for count in 15..40 {
        let original = kept(&scene((view.w, view.h), |s, _| {
            for at in 0..count {
                s.label(0., 0., 400. + at as f32, false, 0xffffff, "a");
            }
            for shade in 0..60 {
                s.quad(view, 0., shade);
            }
        }));
        let mut loan = Loan::new(true, Limits::default());
        assert_eq!(loan.cross(&original, FRAME), Ok(true), "{count} letters");
        let painting = &loan.borrowed.shown().painting;
        let pieces = painting.primitives.iter();
        let quads = |one: &&Primitive| matches!(one, Primitive::Quad { opacity: 1., .. });
        assert_eq!(pieces.filter(quads).count(), 60, "{count} letters");
        let there = painting.text.len();
        assert!(there >= most && (there == count || there > 20));
        most = there;
    }
    assert!(most < 39, "none was left out");
}

#[test]
fn large_pictures_do_not_share_a_texture_with_the_glyphs() {
    let limits = Limits {
        shared: 80_000,
        ..Limits::default()
    };
    let mut loan = Loan::new(true, limits);
    let picture = |side: u32, alpha: u8| {
        let pixel = |i: u32| [(i % side) as u8, (i / side) as u8, 40, alpha];
        let pixels: Vec<u8> = (0..side * side).flat_map(pixel).collect();
        Picture::rgba(side, side, pixels).unwrap()
    };
    // Alone for its size; with the glyphs; the same, as its colours would have to be multiplied; alone, as there is no
    // room any more.
    let pictures = [
        picture(270, 255),
        picture(90, 255),
        picture(260, 90),
        picture(120, 200),
    ];
    let shown = &pictures;
    let original = |count: usize| {
        scene((SIDE as f32, SIDE as f32), |s, view| {
            s.quad(view, 0., 0x336699);
            for (at, picture) in shown[..count].iter().enumerate() {
                let side = picture.size().0 as f32;
                picture.paint(
                    s,
                    Rect::new(at as f32 * 30. - 4., at as f32 * 25., side, side),
                );
            }
        })
    };
    for count in 1..=4 {
        loan.cross(&kept(&original(count)), FRAME).unwrap();
        let (n, most) = apart(&drawn(&original(count), 1.), &drawn(&loan.pasted(), 1.));
        // Colours that were multiplied by their alpha lost a little.
        let near = if count == 4 { 1 } else { 0 };
        assert!(most <= near, "{n} pixels, {most} apart with {count}");
    }
    let shown = loan.borrowed.shown().painting.primitives.iter();
    let alone: Vec<_> = shown
        .filter_map(|one| match one {
            Primitive::Image { .. } => Some(false),
            Primitive::Surface { .. } => Some(true),
            _ => None,
        })
        .collect();
    assert_eq!(alone, [true, false, false, true]);
}

/// A drawing with curves, lines and a hole, that is wider than high.
fn drawing() -> Shape {
    let ring = Outline::new().circle(20., 12., 9.);
    let line = Outline::new()
        .move_to(1., 22.)
        .cubic_to(10., 0., 20., 30., 39., 3.);
    Shape::builder(Rect::new(0., 0., 40., 24.))
        .fill(&ring, Fill::EvenOdd)
        .stroke(&ring, Stroke::round(2.))
        .stroke(&line, Stroke::new(1.5))
        .build()
}

#[test]
fn a_drawing_has_the_pixels_it_has_at_home_wherever_it_stands() {
    let shape = drawing();
    let place = |x, y, w| Rect::new(x, y, w, w * 0.6);
    let some = |s: &mut Scene<u8>| {
        s.shape(place(3.3, 5.7, 41.2), &shape, 0xffcc00);
        s.shape(place(60.5, 4.5, 7.), &shape, 0x00ccff);
        // Cut by its own clip and by the ends of the view, and much larger than what is seen of it.
        s.clip(Rect::new(20.4, 40.2, 30.3, 9.9), |s| {
            s.shape(place(10., 36., 50.), &shape, 0xff00ff);
        });
        s.shape(place(-30., 120., 90.), &shape, 0x66ff66);
        s.shape(place(-900., -300., 1900.), &shape, 0x203060);
    };
    for scale in [1., 1.25, 1.5, 2., 3.] {
        for map in [1., 0.37, 1.9] {
            let original = scene((SIDE as f32, SIDE as f32), |s, view| {
                s.quad(view, 0., 0x101418);
                some(s);
                s.scale_about((31.7, 80.3), map, |s| {
                    s.opacity(0.6, some);
                    s.clip_rounded(Rect::new(50.5, 60.5, 70., 60.), 17., some);
                });
            });
            let mut loan = Loan::new(true, Limits::default());
            loan.scale(scale);
            loan.cross(&kept(&original), FRAME).unwrap();
            let there = drawn(&loan.pasted(), scale);
            let (n, most) = apart(&drawn(&original, scale), &there);
            assert_eq!((n, most), (0, 0), "at {scale}, enlarged by {map}");
        }
    }
}

#[test]
fn a_drawing_crosses_once_for_each_size_it_is_shown_in() {
    let mut loan = Loan::new(true, Limits::default());
    let shape = drawing();
    let page = |x: f32, w: f32| {
        kept(&scene((SIDE as f32, SIDE as f32), |s, _| {
            for y in 0..5 {
                s.shape(Rect::new(x, y as f32 * 30., w, 24.), &shape, 0xff00ff);
            }
        }))
    };
    loan.cross(&page(1., 40.), FRAME).unwrap();
    assert!(loan.picture > 40 * 24, "{}", loan.picture);
    let first = runs(&loan);
    let ids = |runs: &[Glyphs]| runs.iter().map(Glyphs::id).collect::<Vec<_>>();
    assert!(ids(&first).iter().all(|id| *id == first[0].id()) && first.len() == 5);
    // It moved: its place crosses, and the engine there keeps what it drew.
    loan.cross(&page(2., 40.), FRAME).unwrap();
    assert_eq!(ids(&runs(&loan)), ids(&first));
    assert!(loan.picture < 300, "{}", loan.picture);
    // Another size is another mask, and the first is still there.
    loan.cross(&page(2., 41.), FRAME).unwrap();
    assert!(loan.picture > 41 * 24, "{}", loan.picture);
    loan.cross(&page(2., 40.), FRAME).unwrap();
    assert_eq!(ids(&runs(&loan)), ids(&first));
    assert!(loan.picture < 300, "{}", loan.picture);
}

#[test]
fn drawings_that_are_new_every_time_do_not_pile_up() {
    // Two bytes for each pixel of the view: some of the pictures have no room for three more.
    let mut loan = Loan::new(
        true,
        Limits {
            masks: 0,
            ..Limits::default()
        },
    );
    for step in 0..50 {
        let original = scene((SIDE as f32, SIDE as f32), |s, _| {
            for at in 0..3 {
                let radius = 4. + (step % 7 + at) as f32;
                let outline = Outline::new().circle(12., 12., radius);
                let shape = Shape::builder(Rect::new(0., 0., 24., 24.));
                let shape = shape.fill(&outline, Fill::NonZero).build();
                s.shape(Rect::new(at as f32 * 4., 0., 150., 150.), &shape, 0xffffff);
            }
        });
        loan.cross(&kept(&original), FRAME).unwrap();
        assert!(drawn(&original, 1.) == drawn(&loan.pasted(), 1.), "{step}");
    }
}

#[test]
fn a_large_drawing_is_seen_or_left_out_and_never_ends_a_loan() {
    let shape = drawing();
    let view = Rect::new(0., 0., 1600., 1000.);
    let page = |places: &[Rect]| {
        kept(&scene((view.w, view.h), |s, _| {
            s.quad(view, 0., 0x204060);
            for (at, place) in places.iter().enumerate() {
                s.shape(*place, &shape, 0xffffff - at as u32);
            }
        }))
    };
    let mut loan = Loan::new(true, Limits::default());
    let mut masks = |places: &[Rect]| -> Vec<(u32, u32)> {
        loan.cross(&page(places), FRAME).unwrap();
        runs(&loan)
            .iter()
            .map(|run| run.masks()[0].0.size())
            .collect()
    };
    // There is room for four as large as the view, and for a fifth when one of them is gone.
    let four: Vec<_> = (0..5)
        .map(|at| Rect::new(0., 0., 1600. - at as f32, 1000.))
        .collect();
    assert_eq!(masks(&four).len(), 4);
    assert_eq!(masks(&four[1..]).len(), 4);
    // Of one that is larger what is near what is seen crosses, and the engine draws none that is larger still.
    assert_eq!(
        masks(&[Rect::new(-1000., -1000., 4096., 4096.)]),
        [(2560, 1536)]
    );
    assert_eq!(masks(&[Rect::new(-1000., -1000., 4097., 4096.)]), []);
}

/// A view of this size that has every kind of piece there is. Each step is another frame of it.
fn every_kind(step: u32, size: (f32, f32)) -> Painting {
    let ink = 0xff_ffff - step;
    let pixels = |width: u32, height: u32| -> Vec<u8> {
        let one = |at: u32| [(at % width) as u8, (at / width) as u8, step as u8, 255];
        (0..width * height).flat_map(one).collect()
    };
    let small = Picture::rgba(8, 8, pixels(8, 8)).unwrap();
    let large = Picture::rgba(90, 60, pixels(90, 60)).unwrap();
    let live = Surface::new(20, 10, pixels(20, 10)).unwrap();
    let ramp = [
        GradientStop::new(0., ink, 1.),
        GradientStop::new(1., 0x204060, 0.3),
    ];
    let shadow = Shadow {
        offset: (1., 2.),
        blur: 4.,
        spread: 1.,
        color: 0,
        opacity: 0.5,
        inset: false,
    };
    let painting = kept(&scene(size, |s, view| {
        s.quad(view, 0., 0x204060);
        let across = Gradient::linear((0., 0.), (40., 0.), &ramp);
        s.quad(Rect::new(4., 4., 40., 20.), 6., across);
        let around = Gradient::radial((15., 10.), 15., &ramp);
        s.quad(Rect::new(50., 4., 30., 20.), 0., around);
        s.shadow(Rect::new(90., 8., 20., 12.), 3., shadow);
        let bodies = [120., 132.].map(|x| (Rect::new(x, 6., 14., 14.), 7.));
        s.goo(0x40ff80, 2., 0.5, bodies);
        small.paint(s, Rect::new(4., 30., 16., 16.));
        large.paint(s, Rect::new(24., 30., 30., 20.));
        live.paint(s, Rect::new(60., 30., 20., 10.));
        s.shape(Rect::new(90., 30., 40., 24.), &drawing(), ink);
        s.glyphs(10.5, 60.5, &common::run(&mut Dice(5)), ink);
        s.backdrop_blur(Rect::new(70., 70., 20., 10.), 1.);
        s.label(4., 100., 12., false, ink, "of the engine");
        named().paint(s, Rect::new(4., 118., 90., 16.), 12., ink, "of its own");
        s.clip_rounded(Rect::new(100., 90., 40., 40.), 9., |s| {
            s.quad(Rect::new(90., 80., 60., 60.), 0., 0x804020);
        });
        s.opacity(0.5, |s| {
            s.quad(Rect::new(60., 100., 20., 20.), 2., ink);
            s.quad(Rect::new(70., 110., 20., 20.), 2., 0x80);
        });
        for enlarged in [1.5, 0.3] {
            s.scale_about((80., 80.), enlarged, |s| {
                s.label(70., 60., 9., true, ink, "in another size");
            });
        }
        let button = Rect::new(4., 140., 50., 12.);
        s.describe(Description::new(Role::Button, button).name("Press"), |s| {
            s.quad(button, 2., ink);
        });
    }));
    let kinds = painting.primitives.iter().map(std::mem::discriminant);
    let kinds: std::collections::HashSet<_> = kinds.collect();
    // The engine leaves some out that lie outside of the view.
    assert!(
        size.0 < SIDE as f32 || kinds.len() == 14,
        "as many as it has"
    );
    painting
}

/// What somebody allows who says this of each limit, one at a time, and of all of them, which is number none.
fn each_set_to(most: u64) -> Vec<(u8, Limits)> {
    let said = |numbers: RangeInclusive<u8>| {
        let hello = common::hello(numbers.into_iter(), most);
        match ToLender::read(&hello, &Limits::default()) {
            Ok(ToLender::Hello { limits, .. }) => limits,
            other => panic!("{other:?}"),
        }
    };
    let each = common::LIMITS.map(|number| (number, said(number..=number)));
    each.chain([(0, said(common::LIMITS))]).collect()
}

/// The size a view is composed in that is asked for in this one, where so much is allowed.
fn composed(size: (f32, f32), scale: f32, agreed: &Limits) -> (f32, f32) {
    let mut look = Vec::new();
    let asks = ToLender::Look {
        size,
        scale,
        seen: true,
    };
    asks.write(&Limits::default(), &mut look).unwrap();
    // The one who reads it has these limits, but for the length of the message.
    let reads = Limits {
        message: look.len(),
        ..agreed.clone()
    };
    match ToLender::read(&look, &reads) {
        Ok(ToLender::Look { size, .. }) => size,
        other => panic!("{other:?}"),
    }
}

#[test]
fn whatever_a_limit_is_the_lender_sends_what_is_taken_or_says_that_it_is_too_much() {
    let usual = Limits::default();
    let shown = |loan: &Loan| View::of(&loan.borrowed.shown().painting);
    // What crosses of each frame, at two scales, where the lender keeps to these.
    let crosses = |loan: &mut Loan, agreed: &Limits| -> Vec<Result<bool, Error>> {
        let frames = (0..4).filter_map(|step| {
            let scale = 1. + (step / 2) as f32;
            loan.scale(scale);
            let size = composed((SIDE as f32, SIDE as f32), scale, agreed);
            // Of a view without a pixel there is no frame.
            let crossed =
                (size.0 > 0. && size.1 > 0.).then(|| loan.cross(&every_kind(step, size), FRAME));
            drawn(&loan.pasted(), 1.);
            crossed
        });
        frames.collect()
    };
    let mut between_two = Loan::new(true, usual.clone());
    assert_eq!(crosses(&mut between_two, &usual), [Ok(true); 4]);
    for most in [0, 1, 2, u64::MAX] {
        for (number, odd) in each_set_to(most) {
            assert_ne!(odd, usual, "{number}");
            for (lender, borrower) in [(&usual, &odd), (&odd, &usual), (&odd, &odd)] {
                let agreed = lender.smaller(borrower);
                let what = format!("limit {number} is {most}, agreed on {agreed:?}");
                let mut loan = Loan::between(true, agreed.clone(), borrower.clone());
                let crossed = crosses(&mut loan, &agreed);
                let fine =
                    |one: &Result<bool, Error>| matches!(one, Ok(_) | Err(Error::TooMuch(_)));
                assert!(crossed.iter().all(fine), "{what}: {crossed:?}");
                if most == u64::MAX {
                    // Whoever allows everything is sent what the other side has to send.
                    assert_eq!(crossed, [Ok(true); 4], "{what}");
                    assert_eq!(shown(&loan), shown(&between_two), "{what}");
                }
            }
        }
    }
}

#[test]
fn what_would_be_drawn_in_another_size_or_place_is_left_out() {
    let at = |x: f32, y: f32| move |pixels: &[u32]| pixels[(y as u32 * SIDE + x as u32) as usize];
    let quad = |rect| Primitive::Quad {
        rect,
        radii: Radii([0.; 4]),
        color: 0xff0000,
        opacity: 1.,
        clip: rect,
    };
    let map = |scale, x| {
        let translation = (x, 0.);
        Primitive::Transform(Transform { scale, translation })
    };
    let looks = |limits: Limits, one: Vec<Primitive>| {
        let mut loan = Loan::between(true, limits.clone(), limits);
        loan.cross(&by_hand(one), FRAME).unwrap();
        drawn(&loan.pasted(), 1.)
    };
    let some = Rect::new(10., 10., 20., 20.);
    let red = 0xff0000;
    // Twice as large may be, and three times is not twice; nor is what comes after it left out.
    let stretch = Limits {
        stretch: 2.,
        ..Limits::default()
    };
    let twice = looks(stretch.clone(), vec![map(2., 0.), quad(some)]);
    assert_eq!((at(25., 25.)(&twice), at(55., 55.)(&twice)), (red, red));
    let page = vec![
        map(3., 0.),
        quad(some),
        map(1., 0.),
        quad(Rect::new(120., 10., 9., 9.)),
    ];
    let thrice = looks(stretch, page);
    assert_eq!(at(121., 11.)(&thrice), red);
    let reds = thrice.iter().filter(|pixel| **pixel == red).count();
    assert_eq!(reds, 81, "and nothing of the other");
    // Nothing may lie further away than 50: the ground reaches that far in every direction, and a list moves further.
    let far = Limits {
        far: 50.,
        ..Limits::default()
    };
    let moved = looks(far.clone(), vec![map(1., 70.), quad(some)]);
    assert!(moved.iter().all(|pixel| *pixel != red));
    let near = looks(far, vec![map(1., 40.), quad(some)]);
    assert_eq!(near.iter().filter(|pixel| **pixel == red).count(), 400);
    // A row of a million is cut where nobody sees it, if there is room to: it is as high as the view.
    let row = Rect::new(-1e6, 30., 2e6, 10.);
    for (far, count) in [(1e9, 160 * 10), (1e5, 160 * 10), (300., 0)] {
        let limits = Limits {
            far,
            ..Limits::default()
        };
        let shown = looks(limits, vec![quad(row)]);
        assert_eq!(
            shown.iter().filter(|pixel| **pixel == red).count(),
            count,
            "{far}"
        );
    }
}

#[test]
fn a_picture_may_be_drawn_at_another_scale_if_it_could_have_been_sent_for_that() {
    let limits = Limits::default();
    let fits = |loan: &Loan, scale| {
        let size = (SIDE as f32, SIDE as f32);
        let shown = loan.borrowed.shown();
        shown.fits(&limits, OutletView { size, scale })
    };
    // What a view has goes where the view goes, before the lender hears of it.
    let mut loan = Loan::new(true, limits.clone());
    let page = every_kind(0, (SIDE as f32, SIDE as f32));
    loan.cross(&page, FRAME).unwrap();
    let screens = [0.25, 0.5, 1., 1.25, 2., 4.];
    assert!(screens.iter().all(|scale| fits(&loan, *scale)));
    // A blur as near to the edge as it may be reads beyond it where a pixel is larger.
    let near = Primitive::BackdropBlur {
        bounds: Rect::new(13., 13., SIDE as f32 - 26., SIDE as f32 - 26.),
        blur: Blur::new(2.).downsample(1),
    };
    loan.cross(&by_hand(vec![near]), FRAME).unwrap();
    let mut there = loan.borrowed.shown().painting.primitives.iter();
    assert!(there.any(|one| matches!(one, Primitive::BackdropBlur { .. })));
    assert!(screens.iter().all(|scale| fits(&loan, *scale)));
    // Letters each of its own size, as many as there is room for where the view is small.
    let clip = Rect::new(0., 0., SIDE as f32, SIDE as f32);
    let letter = |at: usize| Primitive::Text {
        x: 0.,
        y: 0.,
        size: 600. + at as f32,
        bold: false,
        typeface: None,
        ligatures: true,
        weight: 400,
        slant: 0.,
        range: 0..1,
        color: 0,
        clip,
    };
    let mut page = by_hand((0..100).map(letter).collect());
    page.text = "a".into();
    loan.scale(0.25);
    loan.cross(&page, FRAME).unwrap();
    let there = loan.borrowed.shown().painting.primitives.iter();
    let letters = there.filter(|one| matches!(one, Primitive::Text { .. }));
    assert_eq!(letters.count(), 100);
    assert!(fits(&loan, 0.25) && fits(&loan, 0.125));
    assert!(!fits(&loan, 1.) && !fits(&loan, 16.));
    // Pictures that are shown as they are, and would all have to be made smaller where the view shrinks.
    let shown = |ink: u8| Primitive::Image {
        rect: clip,
        clip,
        image: Picture::rgba(1280, 1280, vec![ink; 1280 * 1280 * 4]).unwrap(),
    };
    loan.scale(8.);
    loan.cross(&by_hand((1..=2).map(shown).collect()), FRAME)
        .unwrap();
    assert!(fits(&loan, 8.) && !fits(&loan, 4.));
}

#[test]
fn masks_for_a_fine_screen_are_counted_in_its_pixels() {
    let limits = Limits {
        masks: 0,
        ..Limits::default()
    };
    // Each is as large as the view, and there are two bytes for a pixel.
    let shape = drawing();
    let page = kept(&scene((600., 600.), |s, _| {
        for at in 0..4 {
            s.shape(Rect::new(0., 0., 600. - at as f32, 600.), &shape, 0xffffff);
        }
    }));
    for scale in [1., 1.25, 2.] {
        let mut loan = Loan::new(true, limits.clone());
        loan.scale(scale);
        loan.cross(&page, FRAME).unwrap();
        assert_eq!(runs(&loan).len(), 2, "at {scale}");
    }
}

/// How the host of the lender composes a view that is seen like this, whose application enlarges it by `zoom`: in whole
/// pixels. Two masks as large as the view are as many as it has room for, to the last byte, if there is no room but two
/// bytes for each of its pixels. A third is left out.
fn brimful(view: OutletView, zoom: f32, step: u32) -> Painting {
    let whole = |length: f32| (length * view.scale).round().max(1.) / (view.scale * zoom);
    let size = (whole(view.size.0), whole(view.size.1));
    let mut painting = kept(&scene(size, |s, all| {
        s.quad(all, 0., 0x204060 + step);
        // Each is another drawing, and has a mask of its own.
        for _ in 0..3 {
            s.shape(all, &drawing(), 0xffffff);
        }
    }));
    painting.zoom = zoom;
    painting
}

/// Limits that leave a view two bytes of masks for each of its pixels, and nothing else.
fn tight() -> Limits {
    Limits {
        masks: 0,
        ..Limits::default()
    }
}

#[test]
fn a_view_has_the_same_room_on_both_sides_whatever_its_size_is() {
    let few = Limits {
        area: 400_000.,
        ..tight()
    };
    let sizes = [
        (600., 600.),
        (700.3, 512.7),
        (533.49, 640.51),
        (999.9, 401.),
    ];
    for (lender, size) in [tight(), few]
        .iter()
        .flat_map(|lender| sizes.map(|size| (lender, size)))
    {
        for scale in [1., 1.25, 1.5] {
            for zoom in [1., 1.25] {
                let told = OutletView { size, scale };
                // The borrower says it before it knows what the lender allows, and that one cuts it.
                let heard = OutletView {
                    size: composed(size, scale, lender),
                    scale,
                };
                let mut loan = Loan::between(true, lender.clone(), tight());
                loan.borrowed.look(told);
                loan.lent.look(heard);
                let painting = brimful(heard, zoom, 0);
                let what = format!("{size:?} at {scale}, enlarged by {zoom}, seen as {heard:?}");
                let crossed = loan.cross_as_told(&painting, FRAME);
                assert_eq!(crossed, Ok(true), "{what}");
                assert_eq!(runs(&loan).len(), 2, "{what}");
            }
        }
    }
}

#[test]
fn a_view_nobody_told_the_size_of_is_the_smallest_on_both_sides() {
    let smallest = OutletView {
        size: (512., 512.),
        scale: 1.,
    };
    let mut loan = Loan::new(true, tight());
    let painting = brimful(smallest, 1., 0);
    assert_eq!(loan.cross_as_told(&painting, FRAME), Ok(true));
    assert_eq!(runs(&loan).len(), 2);
    // One that is composed larger all the same has no more room than that.
    let larger = OutletView {
        size: (600., 600.),
        scale: 1.,
    };
    let painting = brimful(larger, 1., 1);
    assert_eq!(loan.cross_as_told(&painting, FRAME), Ok(true));
    assert_eq!(runs(&loan).len(), 1);
}

/// A loan whose messages take their time. The borrower tells how the view is seen, and that it takes a picture; the
/// lender hears of it in order, and its host now and then: at least once after it was asked for a picture, and before
/// it makes one.
struct Slow {
    loan: Loan,
    to_lender: VecDeque<Said>,
    to_borrower: VecDeque<Vec<u8>>,
    /// How the view is seen, and how the lender was told last that it is.
    has: OutletView,
    told: Option<OutletView>,
    /// What the lender heard of that last, and what its host composes for.
    heard: Option<OutletView>,
    composes: Option<OutletView>,
    /// Something was heard that the host did not hear of, and a picture was asked for after that.
    unheard: bool,
    behind: bool,
    wants: Option<u32>,
    step: u32,
}
enum Said {
    Look(OutletView),
    Want(u32),
}

impl Slow {
    /// A frame of the borrower shows the view as it is seen by now.
    fn paints(&mut self) {
        if self.told != Some(self.has) {
            self.told = Some(self.has);
            self.loan.borrowed.look(self.has);
            self.to_lender.push_back(Said::Look(self.has));
        }
    }

    fn lender_hears(&mut self) {
        match self.to_lender.pop_front() {
            Some(Said::Look(view)) => (self.heard, self.unheard) = (Some(view), true),
            Some(Said::Want(have)) => {
                (self.wants, self.behind) = (Some(have), self.unheard);
            }
            None => {}
        }
    }

    fn host_hears(&mut self) {
        (self.composes, self.unheard, self.behind) = (self.heard, false, false);
    }

    fn lender_composes(&mut self) {
        let Some(view) = self.composes else { return };
        let Some(have) = self.wants.take_if(|_| !self.behind) else {
            return;
        };
        self.step += 1;
        let Self {
            loan, to_borrower, ..
        } = self;
        loan.lent.look(view);
        // Some of them bring the same masks as the one before, and some are of an application that enlarges them.
        let zoom = [1., 1.25][self.step as usize / 5 % 2];
        let mut painting = brimful(view, zoom, self.step);
        let frame = Frame { have, ..FRAME };
        let next = loan.lent.next(&mut painting, &frame, &mut |_| {});
        let (Next::Picture(message) | Next::Same(message)) = next.unwrap();
        to_borrower.push_back(message.to_vec());
    }

    fn borrower_hears(&mut self) {
        let Some(message) = self.to_borrower.pop_front() else {
            return;
        };
        let read = ToBorrower::read(&message, &self.loan.limits).unwrap();
        assert_eq!(self.loan.borrowed.take(&read), Ok(Taken::New));
        assert_eq!(
            runs(&self.loan).len(),
            2,
            "two bytes for a pixel are two masks"
        );
        self.paints();
        let have = self.loan.borrowed.shown().number;
        self.to_lender.push_back(Said::Want(have));
    }
}

#[test]
fn a_view_that_is_seen_otherwise_while_pictures_are_on_their_way_is_shown_all_the_same() {
    // Sizes nobody has whole pixels for, one of them with fewer than the others at the same scale.
    const SIZES: [(f32, f32); 4] = [
        (600., 600.),
        (733.3, 517.7),
        (512.5, 640.49),
        (900.1, 800.9),
    ];
    for seed in 1..=12 {
        let mut dice = Dice(seed * 86_028_121);
        let any = |dice: &mut Dice| OutletView {
            size: SIZES[dice.below(4) as usize],
            scale: SCALES[dice.below(4) as usize],
        };
        let mut slow = Slow {
            loan: Loan::new(true, tight()),
            to_lender: VecDeque::new(),
            to_borrower: VecDeque::new(),
            has: any(&mut dice),
            told: None,
            heard: None,
            composes: None,
            unheard: false,
            behind: false,
            wants: None,
            step: 0,
        };
        // It is told how the view is seen before it is asked for a picture.
        slow.paints();
        slow.to_lender.push_back(Said::Want(0));
        for turn in 0..600 {
            // For a while the lender does nothing at all, and the view changes all the time.
            let hangs = (200..300).contains(&turn);
            match dice.below(6) {
                // Up and down, and more than once before anybody hears of it.
                0 => {
                    for _ in 0..=dice.below(4) {
                        slow.has = any(&mut dice);
                        slow.paints();
                    }
                }
                1 | 2 if !hangs => slow.lender_hears(),
                3 if !hangs => slow.host_hears(),
                4 if !hangs => slow.lender_composes(),
                _ => slow.borrower_hears(),
            }
        }
        // Once it stays as it is, what is shown is made for it.
        for _ in 0..4 {
            while !slow.to_lender.is_empty() {
                slow.lender_hears();
            }
            slow.host_hears();
            slow.lender_composes();
            slow.borrower_hears();
        }
        let physical = |length: f32| (length * slow.has.scale).round() as u32;
        let (width, height) = slow.has.size;
        assert_eq!(
            runs(&slow.loan)[0].masks()[0].0.size(),
            (physical(width), physical(height)),
            "seed {seed}, seen as {:?}",
            slow.has
        );
    }
}

#[test]
fn either_side_can_work_on_a_thread_of_its_own() {
    fn moves<T: Send>() {}
    moves::<Lent>();
    moves::<Borrowed>();
}

#[test]
fn faces_are_known_by_what_they_are() {
    use xen_lend::picture::Faces;
    let mut mine = Faces::new();
    assert_eq!(mine.digests().len(), 2, "the engine's, regular and bold");
    let one = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
    mine.add(&one);
    // The same file read by somebody else, and set in another way there.
    let mut theirs = Faces::default();
    theirs.add(
        &Typeface::embedded(ttf_noto_sans::REGULAR)
            .unwrap()
            .weight(700),
    );
    theirs.add(&Typeface::embedded(ttf_noto_sans::BOLD).unwrap());
    let both = mine.both(&theirs.digests());
    assert_eq!(both, theirs.digests()[..1]);
    assert_eq!(theirs.both(&both), both);
    let unknown = [Digest([7; 32])];
    assert_eq!(mine.both(&unknown), []);
    let lie = Borrowed::new(Limits::default(), &mine, &unknown);
    assert_eq!(lie.err(), Some(Error::Missing));
}
