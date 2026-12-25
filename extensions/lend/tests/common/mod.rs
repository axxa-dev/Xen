//! Scenes of every kind of paint, and what is compared of them.
#![allow(dead_code)]
use xen::*;

pub const SIDE: u32 = 160;

/// The face of an application.
pub fn named() -> &'static Typeface {
    static FACE: std::sync::LazyLock<Typeface> =
        std::sync::LazyLock::new(|| Typeface::new(ttf_noto_sans::REGULAR).unwrap());
    &FACE
}

pub fn drawn(scene: &Scene<u8>, scale: f32) -> Vec<u32> {
    let side = (SIDE as f32 * scale).round() as u32;
    let mut raster = Raster::new();
    raster.prepare(scene, scale);
    let mut pixels = vec![0; (side * side) as usize];
    raster.software(&mut pixels, side, side);
    pixels
}

pub fn scene(size: (f32, f32), paint: impl FnOnce(&mut Scene<u8>, Rect)) -> Scene<u8> {
    let mut scene = Scene::default();
    let bounds = Rect::new(0., 0., size.0, size.1);
    scene.reset(bounds);
    paint(&mut scene, bounds);
    scene
}

pub fn kept(scene: &Scene<u8>) -> Painting {
    let mut painting = Painting::default();
    painting.take(scene);
    painting
}

/// The limits there are, by the numbers a Hello has for them.
pub const LIMITS: std::ops::RangeInclusive<u8> = 1..=25;

/// A borrower's Hello that says this of the limits with these numbers.
pub fn hello(limits: impl ExactSizeIterator<Item = u8>, most: u64) -> Vec<u8> {
    let mut hello = vec![1, 1, 0, 1, 0, 0, 0, 0, 0, limits.len() as u8];
    for number in limits {
        hello.push(number);
        hello.extend_from_slice(&most.to_le_bytes());
    }
    hello.extend_from_slice(&[0, 0]);
    hello
}

/// Numbers that look like any others and are the same in every run.
pub struct Dice(pub u32);
impl Dice {
    pub fn below(&mut self, limit: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 % limit
    }
    pub fn part(&mut self, of: f32) -> f32 {
        self.below(4001) as f32 / 4000. * of
    }
    pub fn rect(&mut self, side: f32) -> Rect {
        Rect::new(
            self.part(side) - 8.,
            self.part(side) - 8.,
            4. + self.part(side * 0.7),
            4. + self.part(side * 0.7),
        )
    }
}

/// The message with something else in it: a bit, a byte, one more, or its end cut off.
pub fn spoiled(dice: &mut Dice, message: &[u8]) -> Vec<u8> {
    let mut broken = message.to_vec();
    for _ in 0..1 + dice.below(3) {
        let at = dice.below(broken.len() as u32) as usize;
        match dice.below(4) {
            0 => broken[at] ^= 1 << dice.below(8),
            1 => broken[at] = dice.below(256) as u8,
            2 => broken.truncate(at.max(1)),
            _ => broken.insert(at, dice.below(256) as u8),
        }
    }
    broken
}

/// One call to a scene, or a group of them.
#[derive(Clone)]
pub enum Call {
    Quad(Rect, f32, u32, f32),
    Label(Rect, f32, bool, u32, u32),
    Named(Rect, f32, u32, u32),
    Ramp(Rect, f32, bool, [GradientStop; 2]),
    Shadow(Rect, f32, Shadow),
    Goo(u32, f32, f32, [(Rect, f32); 2]),
    Picture(Rect, Picture),
    Shape(Rect, u32, Shape),
    Blur(Rect, f32, u32),
    Clip(Rect, Vec<Call>),
    Round(Rect, f32, Vec<Call>),
    Fade(f32, Vec<Call>),
    Map(Transform, Vec<Call>),
    Told(Rect, u32, Vec<Call>),
    Run((f32, f32), u32, Glyphs),
}

const WORDS: [&str; 6] = ["Paint, kept", "é ă ß", "two\nlines", "fi ffl", "0", "a  b"];

pub fn one(dice: &mut Dice, side: f32, depth: u32) -> Call {
    let (rect, ink) = (dice.rect(side), dice.below(0x100_0000));
    let radius = dice.part(14.);
    let kind = dice.below(if depth > 3 { 10 } else { 15 });
    let within = |dice: &mut Dice| anything(dice, side, depth + 1);
    match kind {
        0 => Call::Quad(rect, radius, ink, 1.),
        1 => Call::Quad(rect, radius, ink, dice.part(1.)),
        2 => Call::Label(rect, 8. + radius, dice.below(2) == 0, ink, dice.below(6)),
        3 => {
            let last = GradientStop::new(1., dice.below(0x100_0000), 0.3);
            let first = GradientStop::new(0., ink, 1.);
            Call::Ramp(rect, radius, dice.below(2) == 0, [first, last])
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
            let shape = match dice.below(3) {
                0 => shape.fill(&outline, Fill::NonZero),
                1 => shape.stroke(&outline, Stroke::new(1. + dice.part(3.))),
                _ => shape
                    .stroke(&outline.clone().line_to(3., 20.), Stroke::round(2.))
                    .fill(&outline.quad_to(1., 2., 20., 3.).close(), Fill::EvenOdd),
            };
            Call::Shape(rect, ink, shape.build())
        }
        8 => Call::Named(rect, 8. + radius, ink, dice.below(6)),
        9 => {
            // One that stays inside of the view, wherever it is drawn: others are left out on the way.
            let sigma = 0.5 + dice.part(2.);
            let at = side * 0.4 + dice.part(10.);
            Call::Blur(Rect::new(at, at, 20., 10.), sigma, 1 << dice.below(3))
        }
        10 => Call::Clip(rect, within(dice)),
        11 => Call::Round(rect, radius, within(dice)),
        12 => Call::Fade(dice.part(1.), within(dice)),
        13 => Call::Told(rect, ink, within(dice)),
        _ => {
            let map = Transform {
                scale: 0.6 + dice.part(0.8),
                translation: (dice.part(20.), dice.part(20.)),
            };
            Call::Map(map, within(dice))
        }
    }
}

/// Letters of an application's own, some of them with colours, over and beside each other.
pub fn run(dice: &mut Dice) -> Glyphs {
    let masks: Vec<_> = (0..1 + dice.below(5))
        .map(|_| {
            let (w, h, coloured) = (1 + dice.below(12), 1 + dice.below(12), dice.below(4) == 0);
            let len = w * h * if coloured { 4 } else { 1 };
            let pixels: Vec<u8> = (0..len).map(|_| dice.below(256) as u8).collect();
            let made = if coloured {
                Mask::rgba(w, h, pixels)
            } else {
                Mask::coverage(w, h, pixels)
            };
            made.unwrap()
        })
        .collect();
    let mut at = || dice.below(120) as i32 - 30;
    let places: Vec<_> = (0..12).map(|_| (at(), at())).collect();
    let letters = places.into_iter().enumerate();
    Glyphs::new(letters.map(|(i, at)| (masks[i % masks.len()].clone(), at)))
}

/// Puts a run somewhere among the calls, or into a group of them.
pub fn put_run(dice: &mut Dice, calls: &mut Vec<Call>, side: f32) {
    let group = calls.iter_mut().find_map(|call| match call {
        Call::Clip(_, within)
        | Call::Round(_, _, within)
        | Call::Fade(_, within)
        | Call::Map(_, within) => Some(within),
        _ => None,
    });
    if let Some(within) = group
        && dice.below(3) > 0
    {
        return put_run(dice, within, side);
    }
    let call = Call::Run((dice.part(side), dice.part(side)), 0x40a0ff, run(dice));
    calls.insert(dice.below(calls.len() as u32 + 1) as usize, call);
}

/// Every kind of paint, in groups of every kind, anywhere: also over the edges.
pub fn anything(dice: &mut Dice, side: f32, depth: u32) -> Vec<Call> {
    (0..3 + dice.below(5))
        .map(|_| one(dice, side, depth))
        .collect()
}

/// Something is other than before: put in, taken away, exchanged or in another place.
pub fn change(dice: &mut Dice, calls: &mut Vec<Call>, side: f32) {
    let len = calls.len() as u32;
    match dice.below(6) {
        0 => {
            let at = dice.below(len + 1) as usize;
            calls.insert(at, one(dice, side, 1));
        }
        1 if len > 1 => {
            calls.remove(dice.below(len) as usize);
        }
        2 if len > 0 => {
            let at = dice.below(len) as usize;
            calls[at] = one(dice, side, 1);
        }
        3 if len > 1 => {
            let (a, b) = (dice.below(len) as usize, dice.below(len) as usize);
            calls.swap(a, b);
        }
        4 => {
            // Deeper, where there is anything.
            let groups = calls.iter_mut().filter_map(|call| match call {
                Call::Clip(_, within)
                | Call::Round(_, _, within)
                | Call::Fade(_, within)
                | Call::Told(_, _, within)
                | Call::Map(_, within) => Some(within),
                _ => None,
            });
            let mut groups: Vec<_> = groups.collect();
            if !groups.is_empty() {
                let at = dice.below(groups.len() as u32) as usize;
                change(dice, groups[at], side);
            }
        }
        _ => {}
    }
}

pub fn paint(s: &mut Scene<u8>, calls: &[Call]) {
    for call in calls {
        match call {
            Call::Quad(rect, radius, ink, opacity) => s.veil(*rect, *radius, *ink, *opacity),
            Call::Label(rect, size, bold, ink, word) => {
                s.label(rect.x, rect.y, *size, *bold, *ink, WORDS[*word as usize]);
            }
            Call::Named(rect, size, ink, word) => {
                named().paint(s, *rect, *size, *ink, WORDS[*word as usize]);
            }
            Call::Ramp(rect, radius, round, stops) => {
                let ramp = if *round {
                    Gradient::radial((rect.w * 0.4, rect.h * 0.4), rect.w, stops)
                } else {
                    Gradient::linear((0., 0.), (rect.w, rect.h), stops)
                };
                s.quad(*rect, *radius, ramp);
            }
            Call::Shadow(rect, radius, shadow) => s.shadow(*rect, *radius, *shadow),
            Call::Goo(ink, soft, halo, shapes) => s.goo(*ink, *soft, *halo, *shapes),
            Call::Picture(rect, picture) => picture.paint(s, *rect),
            Call::Shape(rect, ink, shape) => shape.ink(*ink).paint(s, *rect),
            Call::Blur(rect, sigma, step) => {
                // Only where all it reads is in the view, as the lender decides it.
                let map = s.current_transform();
                let reach = 5. * sigma * map.scale + 3. * *step as f32;
                let clip = s.visible(*rect);
                let r = map.rect(clip);
                let inside = r.x >= reach
                    && r.y >= reach
                    && r.x + r.w + reach <= SIDE as f32
                    && r.y + r.h + reach <= SIDE as f32;
                if inside {
                    s.backdrop_blur(*rect, Blur::new(*sigma).downsample(*step));
                }
            }
            Call::Clip(rect, within) => s.clip(*rect, |s| paint(s, within)),
            Call::Round(rect, radius, within) => {
                s.clip_rounded(*rect, *radius, |s| paint(s, within));
            }
            Call::Fade(opacity, within) => s.opacity(*opacity, |s| paint(s, within)),
            Call::Told(rect, ink, within) => {
                let named = format!("region {ink}");
                let told = Description::new(Role::Group, *rect).value(Value::On(ink % 2 == 0));
                let told = if ink % 3 == 0 {
                    told.name(&named)
                } else {
                    told
                };
                s.describe(told, |s| paint(s, within));
            }
            Call::Map(map, within) => s.transform(*map, |s| paint(s, within)),
            Call::Run((x, y), ink, run) => s.glyphs(*x, *y, run, *ink),
        }
    }
}

/// All a painting says, without the identities of what it shares with others.
#[derive(Debug, PartialEq)]
pub struct View {
    size: (f32, f32),
    zoom: f32,
    pieces: Vec<String>,
    regions: Vec<Region>,
}
impl View {
    pub fn of(painting: &Painting) -> Self {
        // What is behind the line is made for the place it is shown in, and may be other pixels than at home.
        let picture = |rect: &Rect, clip: &Rect, sampling, size: (u32, u32), pixels: &[u8]| {
            let all = pixels.iter().enumerate();
            let sum: u64 = all.map(|(i, b)| i as u64 * u64::from(*b)).sum();
            format!("picture {rect:?} {clip:?} {sampling:?} | {size:?} {sum}")
        };
        let piece = |one: &Primitive| match one {
            Primitive::Quad {
                rect,
                radii,
                color,
                opacity,
                clip,
            } => format!("quad {rect:?} {radii:?} {color:x} {opacity} {clip:?}"),
            Primitive::Text {
                x,
                y,
                size,
                bold,
                typeface,
                ligatures,
                weight,
                slant,
                range,
                color,
                clip,
            } => {
                let (face, text) = (
                    typeface.as_ref().map(Resource::id),
                    &painting.text[range.clone()],
                );
                format!(
                    "text {x} {y} {size} {bold} {face:?} {ligatures} {weight} {slant} {text:?} {color:x} {clip:?}"
                )
            }
            Primitive::Glyphs {
                x,
                y,
                glyphs,
                color,
                clip,
            } => {
                let letter = |(mask, at): &(Mask, (i32, i32))| {
                    (
                        *at,
                        mask.size(),
                        mask.coloured(),
                        mask.resource().bytes().to_vec(),
                    )
                };
                let letters: Vec<_> = glyphs.masks().iter().map(letter).collect();
                format!("glyphs {x} {y} {color:x} {clip:?} {letters:?}")
            }
            Primitive::Image { rect, clip, image } => {
                let pixels = image.resource().bytes();
                picture(rect, clip, image.sampling, image.size(), pixels)
            }
            Primitive::Surface {
                rect,
                clip,
                surface,
            } => {
                let (size, pixels) = (surface.size(), surface.bytes());
                picture(rect, clip, surface.sampling, size, pixels)
            }
            Primitive::Shape {
                rect,
                clip,
                shape,
                color,
            } => {
                let (bounds, parts) = (shape.bounds(), shape.parts());
                format!("shape {rect:?} {clip:?} {color:x} {bounds:?} {parts:?}")
            }
            Primitive::Gradient {
                rect,
                radii,
                geometry,
                stops,
                opacity,
                clip,
            } => {
                let stops = &painting.gradient_stops[stops.clone()];
                format!("gradient {rect:?} {radii:?} {geometry:?} {stops:?} {opacity} {clip:?}")
            }
            Primitive::Shadow {
                rect,
                radii,
                shadow,
                clip,
            } => format!("shadow {rect:?} {radii:?} {shadow:?} {clip:?}"),
            Primitive::Goo {
                rect,
                range,
                soft,
                halo,
                color,
                clip,
            } => {
                let bodies = &painting.goo_shapes[range.clone()];
                format!("goo {rect:?} {bodies:?} {soft} {halo} {color:x} {clip:?}")
            }
            Primitive::BackdropBlur { bounds, blur } => format!("blur {bounds:?} {blur:?}"),
            Primitive::Transform(map) => format!("map {map:?}"),
            Primitive::LayerStart => "layer".into(),
            Primitive::RoundedStart { rect, radii } => format!("round {rect:?} {radii:?}"),
            Primitive::LayerEnd { opacity } => format!("end {opacity}"),
        };
        Self {
            size: painting.size,
            zoom: painting.zoom,
            // What stands for a piece that is not painted is no paint.
            pieces: (painting.primitives.iter())
                .filter(|one| !matches!(one, Primitive::Quad { opacity: 0., .. }))
                .map(piece)
                .collect(),
            regions: painting.regions.clone(),
        }
    }

    /// The same without what crosses as pixels: those of its pictures are as small as they are shown, and a drawing is a
    /// mask, if anything of it is seen.
    pub fn without_pixels(mut self) -> Self {
        let drawn = |piece: &String| piece.starts_with("shape ") || piece.starts_with("glyphs ");
        self.pieces.retain(|piece| !drawn(piece));
        for piece in &mut self.pieces {
            let end = piece.find(" | ").unwrap_or(piece.len());
            piece.truncate(end);
        }
        self
    }
}
