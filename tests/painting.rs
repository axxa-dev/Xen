//! The paint of a scene as a value (D-0052): pasted into another scene it is what it was, and nothing else changes.
use xen::*;

const SIDE: u32 = 160;

fn drawn(scene: &Scene<u8>, scale: f32) -> Vec<u32> {
    let side = (SIDE as f32 * scale).round() as u32;
    let mut raster = Raster::new();
    raster.prepare(scene, scale);
    let mut pixels = vec![0; (side * side) as usize];
    raster.software(&mut pixels, side, side);
    pixels
}

fn scene(size: (f32, f32), paint: impl FnOnce(&mut Scene<u8>, Rect)) -> Scene<u8> {
    let mut scene = Scene::default();
    let bounds = Rect::new(0., 0., size.0, size.1);
    scene.reset(bounds);
    paint(&mut scene, bounds);
    scene
}

fn kept(scene: &Scene<u8>) -> Painting {
    let mut painting = Painting::default();
    painting.take(scene);
    painting
}

/// Numbers that look like any others and are the same in every run.
struct Dice(u32);
impl Dice {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 % limit
    }
    fn part(&mut self, of: f32) -> f32 {
        self.below(4001) as f32 / 4000. * of
    }
    fn rect(&mut self, side: f32) -> Rect {
        Rect::new(
            self.part(side) - 8.,
            self.part(side) - 8.,
            4. + self.part(side * 0.7),
            4. + self.part(side * 0.7),
        )
    }
}

/// One call to a scene, or a group of them.
enum Call {
    Quad(Rect, f32, u32, f32),
    Label(Rect, f32, bool, u32),
    Ramp(Rect, f32, [GradientStop; 2]),
    Shadow(Rect, f32, Shadow),
    Goo(u32, f32, f32, [(Rect, f32); 2]),
    Picture(Rect, Picture),
    Shape(Rect, u32, Shape),
    Clip(Rect, Vec<Call>),
    Round(Rect, f32, Vec<Call>),
    Fade(f32, Vec<Call>),
    Map(Transform, Vec<Call>),
}

/// Every kind of paint, in groups of every kind, anywhere: also over the edges.
fn anything(dice: &mut Dice, side: f32, depth: u32) -> Vec<Call> {
    let one = |dice: &mut Dice| {
        let (rect, ink) = (dice.rect(side), dice.below(0x100_0000));
        let radius = dice.part(14.);
        let kind = dice.below(if depth > 3 { 8 } else { 12 });
        let within = |dice: &mut Dice| anything(dice, side, depth + 1);
        match kind {
            0 => Call::Quad(rect, radius, ink, 1.),
            1 => Call::Quad(rect, radius, ink, dice.part(1.)),
            2 => Call::Label(rect, 8. + radius, dice.below(2) == 0, ink),
            3 => {
                let last = GradientStop::new(1., dice.below(0x100_0000), 0.3);
                Call::Ramp(rect, radius, [GradientStop::new(0., ink, 1.), last])
            }
            4 => {
                let shadow = Shadow {
                    offset: (dice.part(4.), dice.part(4.)),
                    blur: dice.part(6.),
                    spread: dice.part(3.),
                    color: ink,
                    opacity: dice.part(1.),
                    inset: dice.below(2) == 0,
                };
                Call::Shadow(rect, radius, shadow)
            }
            5 => {
                let shapes = [(rect, radius), (dice.rect(side), radius)];
                Call::Goo(ink, dice.part(3.), dice.part(1.), shapes)
            }
            6 => {
                let pixels: Vec<u8> = (0..8 * 8 * 4).map(|_| dice.below(256) as u8).collect();
                Call::Picture(rect, Picture::rgba(8, 8, pixels).unwrap())
            }
            7 => {
                let outline = Outline::new().circle(12., 12., 9.);
                let shape = Shape::builder(Rect::new(0., 0., 24., 24.));
                Call::Shape(rect, ink, shape.fill(&outline, Fill::NonZero).build())
            }
            8 => Call::Clip(rect, within(dice)),
            9 => Call::Round(rect, radius, within(dice)),
            10 => Call::Fade(dice.part(1.), within(dice)),
            _ => {
                let map = Transform {
                    scale: 0.6 + dice.part(0.8),
                    translation: (dice.part(20.), dice.part(20.)),
                };
                Call::Map(map, within(dice))
            }
        }
    };
    (0..3 + dice.below(5)).map(|_| one(dice)).collect()
}

fn paint(s: &mut Scene<u8>, calls: &[Call]) {
    for call in calls {
        match call {
            Call::Quad(rect, radius, ink, opacity) => s.veil(*rect, *radius, *ink, *opacity),
            Call::Label(rect, size, bold, ink) => {
                s.label(rect.x, rect.y, *size, *bold, *ink, "Paint, kept");
            }
            Call::Ramp(rect, radius, stops) => {
                let ramp = Gradient::linear((0., 0.), (rect.w, rect.h), stops);
                s.quad(*rect, *radius, ramp);
            }
            Call::Shadow(rect, radius, shadow) => s.shadow(*rect, *radius, *shadow),
            Call::Goo(ink, soft, halo, shapes) => s.goo(*ink, *soft, *halo, *shapes),
            Call::Picture(rect, picture) => picture.paint(s, *rect),
            Call::Shape(rect, ink, shape) => shape.ink(*ink).paint(s, *rect),
            Call::Clip(rect, within) => s.clip(*rect, |s| paint(s, within)),
            Call::Round(rect, radius, within) => {
                s.clip_rounded(*rect, *radius, |s| paint(s, within));
            }
            Call::Fade(opacity, within) => s.opacity(*opacity, |s| paint(s, within)),
            Call::Map(map, within) => s.transform(*map, |s| paint(s, within)),
        }
    }
}

#[test]
fn whatever_it_is_it_paints_the_same_where_it_is_pasted() {
    let side = SIDE as f32;
    for seed in 1..=60 {
        let calls = anything(&mut Dice(seed * 7919), side, 0);
        let original = scene((side, side), |s, _| paint(s, &calls));
        let painting = kept(&original);
        let pasted = scene((side, side), |s, bounds| s.paste(&painting, bounds));
        for scale in [1., 1.5] {
            assert!(
                drawn(&original, scale) == drawn(&pasted, scale),
                "scene {seed} at {scale}"
            );
        }
    }
}

#[test]
fn it_stands_where_it_is_put_and_paints_nothing_beside_its_area() {
    let (side, part) = (SIDE as f32, SIDE as f32 / 2.);
    for seed in 1..=60 {
        let mut dice = Dice(seed * 104_729);
        let calls = anything(&mut dice, side, 0);
        // As large as the scene it goes into, of which only a part is given to it.
        let painting = kept(&scene((side, side), |s, _| paint(s, &calls)));
        let (x, y) = (dice.below(60) as f32, dice.below(60) as f32);
        let area = Rect::new(x, y, part, part);
        let around = |inside: &dyn Fn(&mut Scene<u8>)| {
            scene((side, side), |s, bounds| {
                s.quad(bounds, 0., 0x204060);
                inside(s);
                // What follows is not in its groups.
                s.quad(Rect::new(4., 4., 9., 9.), 3., 0xf0f0f0);
            })
        };
        let map = Transform {
            scale: 1.,
            translation: (x, y),
        };
        let direct = around(&|s| s.clip(area, |s| s.transform(map, |s| paint(s, &calls))));
        let pasted = around(&|s| s.paste(&painting, area));
        assert!(drawn(&direct, 1.) == drawn(&pasted, 1.), "scene {seed}");
    }
}

#[test]
fn it_keeps_its_size_and_is_cut_and_never_stretched() {
    let painting = kept(&scene((40., 40.), |s, r| s.quad(r, 0., 0xff0000)));
    for (area, w, h) in [
        (Rect::new(10., 10., 100., 100.), 40, 40),
        (Rect::new(10., 10., 24., 100.), 24, 40),
    ] {
        let pasted = scene((SIDE as f32, SIDE as f32), |s, _| s.paste(&painting, area));
        let pixels = drawn(&pasted, 1.);
        let red = |x: u32, y: u32| pixels[(y * SIDE + x) as usize] & 0xff_ffff == 0xff0000;
        let across = (0..SIDE).filter(|x| red(*x, 12)).count();
        let down = (0..SIDE).filter(|y| red(12, *y)).count();
        assert_eq!((across, down), (w, h), "{area:?}");
    }
    // Composed at another zoom it is as large as it was: 80 units of the system.
    let zoomed = Painting {
        zoom: 2.,
        ..painting
    };
    let area = Rect::new(0., 0., 160., 160.);
    let pasted = scene((SIDE as f32, SIDE as f32), |s, _| s.paste(&zoomed, area));
    let pixels = drawn(&pasted, 1.);
    assert_eq!(pixels[(79 * SIDE + 79) as usize] & 0xff_ffff, 0xff0000);
    assert_eq!(pixels[(80 * SIDE + 80) as usize] & 0xff_ffff, 0);
}

#[test]
fn one_that_is_broken_neither_panics_nor_reaches_what_is_around_it() {
    let sound = kept(&scene((40., 40.), |s, r| {
        s.quad(r, 0., 0x00ff00);
        s.label(2., 2., 12., false, 0xffffff, "é");
        s.goo(0x0000ff, 1., 0., [(Rect::new(4., 20., 9., 9.), 2.)]);
    }));
    let mut broken = sound.clone();
    broken
        .primitives
        .insert(0, Primitive::LayerEnd { opacity: 0.5 });
    broken.primitives.push(Primitive::LayerStart);
    broken.primitives.push(Primitive::Transform(Transform {
        scale: 0.,
        translation: (f32::NAN, 0.),
    }));
    for one in &mut broken.primitives {
        match one {
            // In the middle of a letter, and past the end.
            Primitive::Text { range, .. } => *range = 1..9,
            Primitive::Goo { range, .. } => *range = 0..7,
            _ => {}
        }
    }
    let around = |painting: Option<&Painting>| {
        scene((SIDE as f32, SIDE as f32), |s, r| {
            s.quad(r, 0., 0x203040);
            if let Some(painting) = painting {
                s.paste(painting, Rect::new(60., 60., 40., 40.));
            }
            s.label(4., 4., 14., false, 0xffffff, "After");
            s.quad(Rect::new(100., 4., 20., 20.), 0., 0xffff00);
        })
    };
    let (with, without) = (drawn(&around(Some(&broken)), 1.), drawn(&around(None), 1.));
    for y in 0..SIDE {
        for x in 0..SIDE {
            if (60..100).contains(&x) && (60..100).contains(&y) {
                continue;
            }
            let at = (y * SIDE + x) as usize;
            assert_eq!(with[at], without[at], "{x},{y}");
        }
    }
}

#[test]
fn what_comes_from_far_away_paints_nothing_beside_its_area() {
    let (side, area) = (SIDE as f32, Rect::new(60., 40., 50., 60.));
    let around = |painting: Option<&Painting>| {
        scene((side, side), |s, r| {
            s.quad(r, 0., 0x203040);
            if let Some(painting) = painting {
                s.paste(painting, area);
            }
        })
    };
    // As large as its area, whatever its units are, with one piece that covers all of it and more.
    let one = |zoom: f32, map: Transform, place: Rect| Painting {
        size: (area.w / zoom, area.h / zoom),
        zoom,
        primitives: vec![
            Primitive::Transform(map),
            Primitive::Quad {
                rect: place,
                radii: Radii([0.; 4]),
                color: 0xff0000,
                opacity: 1.,
                clip: place,
            },
        ],
        ..Painting::default()
    };
    // How many pixels of the area are painted. Of what is beside it none may be, up to the pixel at its edge.
    let painted = |painting: &Painting, scale: f32, what: &str| {
        let (with, without) = (
            drawn(&around(Some(painting)), scale),
            drawn(&around(None), scale),
        );
        let long = (side * scale).round() as usize;
        let (left, right) = (area.x * scale - 1., (area.x + area.w) * scale + 1.);
        let (top, bottom) = (area.y * scale - 1., (area.y + area.h) * scale + 1.);
        let mut inside = 0;
        for (at, (now, before)) in with.iter().zip(&without).enumerate() {
            let (x, y) = ((at % long) as f32, (at / long) as f32);
            let within = x >= left && x < right && y >= top && y < bottom;
            assert!(within || now == before, "{x},{y} at {scale}: {what}");
            inside += usize::from(now != before);
        }
        inside as f32 / (area.w * area.h * scale * scale)
    };
    let mut dice = Dice(40_503);
    for power in 0..=31 {
        for zoom in [1., 16., 0.37] {
            for scale in [0.25, 1., 7.] {
                let mut far = || {
                    let sign = if dice.below(2) == 0 { 1. } else { -1. };
                    sign * (1. + dice.part(1.)) * 2f32.powi(power)
                };
                let translation = (far(), far());
                let map = Transform { scale, translation };
                let place = Rect::new(
                    -translation.0 / scale - 1e3,
                    -translation.1 / scale - 1e3,
                    1e6,
                    1e6,
                );
                let what = format!("{map:?} in units of {zoom}");
                for scale in [1., 1.25, 2.] {
                    let share = painted(&one(zoom, map, place), scale, &what);
                    // What is no farther away than a very long page is all there.
                    assert!(power > 16 || share > 0.95, "{share} is there: {what}");
                }
            }
        }
    }
    // Two mappings that can each be undone, and not together: nothing is painted with the one before.
    let speck = Transform {
        scale: 1e-30,
        translation: (0., 0.),
    };
    let huge = Rect::new(0., 0., 1e32, 1e32);
    assert_eq!(painted(&one(1e-30, speck, huge), 1., "a speck"), 0.);
}

#[test]
fn nothing_in_it_can_be_pressed_and_what_it_described_can_be_read() {
    let original = scene((100., 100.), |s, r| {
        s.describe(Description::new(Role::List, r).name("Lines"), |s| {
            let button = Rect::new(10., 10., 40., 20.);
            s.describe(Description::new(Role::Button, button).target(7), |s| {
                s.control(button, 7);
                s.label(12., 12., 12., false, 0xffffff, "Run");
            });
            let away = Rect::new(10., 80., 40., 15.);
            s.describe(Description::new(Role::Button, away), |s| {
                s.label(12., 82., 12., false, 0xffffff, "Below");
            });
        });
    });
    let painting = kept(&original);
    let pasted = scene((SIDE as f32, SIDE as f32), |s, r| {
        s.control(r, 1);
        s.describe(Description::new(Role::Group, r).name("Another"), |s| {
            s.paste(&painting, Rect::new(50., 50., 60., 60.));
        });
    });
    assert_eq!(
        pasted.target(65., 65.),
        Some(1),
        "what lies under it is reached through it"
    );
    let read: Vec<_> = pasted
        .described()
        .iter()
        .map(|one| {
            (
                pasted.name(one).into_owned(),
                one.bounds,
                one.parent,
                one.target,
            )
        })
        .collect();
    assert_eq!(
        read,
        [
            ("Another".into(), Rect::new(0., 0., 160., 160.), None, None),
            ("Lines".into(), Rect::new(50., 50., 60., 60.), Some(0), None),
            ("Run".into(), Rect::new(60., 60., 40., 20.), Some(1), None),
        ]
    );
}

#[test]
fn what_could_be_pressed_in_an_earlier_frame_can_be_looked_up_again() {
    let paint = |x: f32| {
        scene((100., 100.), |s, _| {
            s.clip_rounded(Rect::new(x, 0., 40., 40.), 20., |s| {
                s.control(Rect::new(x, 0., 40., 40.), 5);
                s.on_wheel(Rect::new(x, 0., 40., 40.), 6);
            });
        })
    };
    let (mut before, mut now) = (paint(0.), paint(50.));
    let mut earlier = Interactions::default();
    before.exchange_interactions(&mut earlier);
    assert_eq!(
        (now.target(20., 20.), now.target(70., 20.)),
        (None, Some(5))
    );
    now.exchange_interactions(&mut earlier);
    assert_eq!(
        (now.target(20., 20.), now.target(70., 20.)),
        (Some(5), None)
    );
    assert_eq!(
        now.target(1., 1.),
        None,
        "outside of the curve, as it was then"
    );
    now.exchange_interactions(&mut earlier);
    assert_eq!(
        (now.target(20., 20.), now.target(70., 20.)),
        (None, Some(5))
    );
}

/// An outlet is given a frame to read, and hears of a press in it when another one is composed already.
#[test]
fn whoever_only_reads_a_frame_keeps_what_could_be_pressed_in_it() {
    let frame = scene((100., 100.), |s, _| {
        s.control(Rect::new(0., 0., 40., 40.), 5);
        s.window(8, Rect::new(50., 0., 40., 40.));
    });
    let mut kept = Interactions::default();
    kept.take(&frame);
    assert_eq!(frame.target(20., 20.), Some(5), "the frame has it still");
    assert!(kept.offer(5) && kept.has_window(8));

    let mut later = scene((100., 100.), |_, _| ());
    later.exchange_interactions(&mut kept);
    assert_eq!(later.target(20., 20.), Some(5));

    kept.take(&frame);
    kept.take(&scene((100., 100.), |_, _| ()));
    assert!(!kept.offer(5) && !kept.has_window(8), "nothing stays of it");
}

#[test]
fn what_lies_under_a_shield_is_offered_to_nobody() {
    let area = Rect::new(10., 10., 40., 40.);
    let offers = |paint: &dyn Fn(&mut Scene<u8>)| {
        let mut scene = scene((100., 100.), |s, _| {
            s.control(area, 5);
            s.on_wheel(area, 6);
            s.on_scroll(area, 7);
            paint(s);
        });
        let mut now = Interactions::default();
        scene.exchange_interactions(&mut now);
        [5, 6, 7].map(|action| now.offer(action))
    };
    assert_eq!(offers(&|_| ()), [true; 3]);
    let shield = |s: &mut Scene<u8>, area: Rect| s.inert(area, |s| s.quad(area, 0., 0x0020_2020));
    assert_eq!(offers(&|s| shield(s, area)), [false; 3]);
    assert_eq!(
        offers(&|s| shield(s, Rect::new(0., 0., 100., 100.))),
        [false; 3]
    );
    // One that leaves some of it bare, by its size or by its corners, and one that is under it.
    assert_eq!(
        offers(&|s| shield(s, Rect::new(10., 10., 40., 39.))),
        [true; 3]
    );
    assert_eq!(
        offers(&|s| s.clip_rounded(area, 20., |s| shield(s, area))),
        [true; 3]
    );
    assert_eq!(
        offers(&|s| {
            shield(s, area);
            s.control(area, 5);
        }),
        [true, false, false]
    );
}
