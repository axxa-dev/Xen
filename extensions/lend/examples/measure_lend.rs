//! What a lent view costs on its way, without a window and without a channel:
//! `cargo run --release -p xen-lend --example measure_lend -- [scale]`.
//!
//! The view is a page of 62 lines in 500 coloured runs. Each row is the median and the worst of 1,000 rounds, in
//! microseconds, of writing a picture, of reading, checking and making it, and of pasting it into a frame of the
//! borrower and preparing that for the renderer.
//!
//! With `most` instead of a scale it is what a stranger can ask for: the dearest pictures a borrower takes, each of one
//! kind of paint in a large view and in a small one, what it costs to make one and to draw it without a graphics card,
//! and how many times what the tally allows that is. Then what a borrower holds that was sent as much as may be of
//! everything. With `honest` it is what views ask for that an application lends: a terminal, photographs, a dashboard.
//! Both take font files to do the same with, as some faces have letters that take far longer than others.
use std::{
    hint::black_box,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use xen::{
    Align, Blur, Cursor, Element, Fill, FontProvider, Glyphs, Gradient, GradientGeometry,
    GradientStop, Mask, OutletView, Outline, Painting, Picture, Primitive, Radii, Raster, Rect,
    Region, Resource, Role, Sampling, Scene, Segment, Shadow, Shape, Stroke, Typeface, Value,
};
use xen_lend::{
    Limits,
    picture::{Borrowed, Faces, Frame, Lent, Next},
    wire::ToBorrower,
};

const LINES: usize = 62;
const RUNS: usize = 500;
const SAMPLES: usize = 1000;
const INKS: [u32; 7] = [
    0xf2f2f0, 0x7aa2f7, 0x9ece6a, 0xe0af68, 0xf7768e, 0xbb9af7, 0x7dcfff,
];

/// An invented listing: line `n` of it is always the same.
struct Listing {
    lines: Vec<Vec<(u32, String)>>,
}
impl Listing {
    fn new(count: usize) -> Self {
        let mut seed = 7u32;
        let mut next = move |limit: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed % limit
        };
        let line = |at: usize| {
            let runs = RUNS / LINES + usize::from(at % LINES < RUNS % LINES);
            let run = |_| {
                let ink = INKS[next(7) as usize];
                let letters = (0..24).map(|_| char::from(b'a' + next(26) as u8));
                (ink, letters.collect())
            };
            (0..runs).map(run).collect()
        };
        Self {
            lines: (0..count).map(line).collect(),
        }
    }
}

/// The place of a page.
const PAGE: Rect = Rect::new(0., 0., 1200., 992.);

struct Page<'a> {
    listing: &'a Listing,
    face: Option<&'a Typeface>,
}
impl Page<'_> {
    fn paint(&self, s: &mut Scene<u8>, first: usize, changed: Option<(usize, usize)>) {
        let view = PAGE;
        s.reset(view);
        s.quad(view, 0., 0x0b0b0c);
        s.clip(view, |s| {
            for line in 0..LINES {
                let mut x = 6.;
                for (run, (ink, text)) in self.listing.lines[first + line].iter().enumerate() {
                    let y = line as f32 * 16.;
                    let edited = changed.is_some_and(|(at, _)| at == line);
                    let step = changed.map_or(0, |(_, step)| step);
                    let text = if edited {
                        let from = (step + run) % 20;
                        format!("{}{}", &text[from..], &text[..from])
                    } else {
                        text.clone()
                    };
                    match self.face {
                        Some(face) => {
                            face.paint(s, Rect::new(x, y, 1200., 16.), 12., *ink, &text);
                        }
                        None => s.label(x, y, 12., false, *ink, &text),
                    }
                    x += 146.;
                }
            }
        });
    }
}

fn row(name: &str, mut times: [Vec<f64>; 3], bytes: usize) {
    let mut show = |at: usize| {
        times[at].sort_by(f64::total_cmp);
        let of = |part: f64| times[at][((times[at].len() - 1) as f64 * part) as usize];
        format!("{:8.1} {:8.1}", of(0.5), of(1.))
    };
    println!("{name:<24} {} {} {} {bytes:>9}", show(0), show(1), show(2));
}

const FRAME: Frame<'static> = Frame {
    have: 0,
    answered: 0,
    caret: None,
    cursor: Cursor::Default,
    fallbacks: &[],
    provider: None,
};

/// How the views are seen of whoever asks for as much as there is: a large one, and one smaller than the least that is
/// told apart, both on a coarse and on a fine screen.
const VIEWS: [(Rect, f32); 4] = [
    (Rect::new(0., 0., 1920., 1200.), 1.),
    (Rect::new(0., 0., 1920., 1200.), 2.),
    (Rect::new(0., 0., 200., 200.), 1.),
    (Rect::new(0., 0., 200., 200.), 2.),
];
/// The one of [`fullest`].
const FULL: Rect = Rect::new(0., 0., 2048., 2048.);

/// How a view is seen that has this place.
fn seen(place: Rect, scale: f32) -> OutletView {
    let size = (place.w, place.h);
    OutletView::new(size, scale)
}

/// Milliseconds a picture of a view may take to be drawn: 0.4 ns for each time one of its pixels may be painted over.
fn allowed(view: Rect, scale: f32) -> f64 {
    let pixels = f64::from(view.w * scale) * f64::from(view.h * scale);
    pixels.clamp(512. * 512., 3840. * 2160.) * Limits::default().cover as f64 * 0.4e-6
}

/// The texts there are to write.
const WORDS: &str = "the quick brown fox jumps over the lazy dog. ";

/// Pieces of one kind: those of the one with this number.
type Pieces<'a> = Box<dyn Fn(usize) -> Vec<Primitive> + 'a>;
/// What somebody sends who asks for as many of them as there may be: what it is called, the text and the stops the pieces
/// speak of, and the pieces.
type Kind<'a> = (String, &'a str, &'a [GradientStop], Pieces<'a>);

/// The messages of a picture, and `None` if there cannot be one.
fn messages(
    painting: &mut Painting,
    scale: f32,
    faces: &Faces,
    limits: &Limits,
) -> Option<Vec<Vec<u8>>> {
    let mut lent = Lent::new(limits.clone(), faces, &faces.digests()).unwrap();
    lent.look(seen(
        Rect::new(0., 0., painting.size.0, painting.size.1),
        scale,
    ));
    let mut all: Vec<Vec<u8>> = Vec::new();
    let next = lent.next(painting, &FRAME, &mut |parts| all.push(parts.concat()));
    let last = match next {
        Ok(Next::Picture(message) | Next::Same(message)) => message.to_vec(),
        Err(_) => return None,
    };
    all.push(last);
    Some(all)
}

/// A borrower that was sent them, and how long it took it to make the picture. `None` if it does not take it.
fn taken(
    all: &[Vec<u8>],
    view: Rect,
    scale: f32,
    faces: &Faces,
    limits: &Limits,
) -> Option<(Borrowed, Duration)> {
    let mut borrowed = Borrowed::new(limits.clone(), faces, &faces.digests()).unwrap();
    borrowed.look(seen(view, scale));
    let start = Instant::now();
    for message in all {
        borrowed
            .take(&ToBorrower::read(message, limits).ok()?)
            .ok()?;
    }
    Some((borrowed, start.elapsed()))
}

/// How long it takes to paste a picture into a frame and to prepare that, and to draw it without a graphics card. It is
/// the least of three times, each on a thread of its own: the engine keeps what it knows of a text there.
fn drawn(painting: &Painting, view: Rect, scale: f32) -> [Duration; 2] {
    let once = || drawn_once(painting, view, scale);
    let times = (0..3).map(|_| thread::scope(|s| s.spawn(once).join().unwrap()));
    times
        .min_by_key(|[prepared, painted]| *prepared + *painted)
        .unwrap()
}

fn drawn_once(painting: &Painting, view: Rect, scale: f32) -> [Duration; 2] {
    let (mut scene, mut raster) = (Scene::<u8>::default(), Raster::new());
    let (w, h) = ((view.w * scale) as u32, (view.h * scale) as u32);
    let mut pixels = vec![0; (w * h) as usize];
    let start = Instant::now();
    scene.reset(view);
    scene.paste(painting, view);
    raster.prepare(&scene, scale);
    let prepared = start.elapsed();
    raster.software(&mut pixels, w, h);
    black_box(&pixels);
    [prepared, start.elapsed() - prepared]
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1e3
}

/// As many of a kind as a borrower takes, what they cost it, and how many times what is allowed that is.
fn dearest(
    (name, text, stops, pieces): &Kind<'_>,
    (view, scale): (Rect, f32),
    faces: &Faces,
) -> f64 {
    let limits = Limits::default();
    // Whoever means harm keeps to no limit of its own.
    let without = Limits {
        cover: usize::MAX,
        masks: usize::MAX,
        ..Limits::default()
    };
    let taken = |count: usize| {
        let mut painting = Painting {
            size: (view.w, view.h),
            zoom: 1.,
            primitives: (0..count).flat_map(pieces).collect(),
            text: (*text).into(),
            goo_shapes: vec![(view, 9.)],
            gradient_stops: stops.to_vec(),
            ..Painting::default()
        };
        let all = messages(&mut painting, scale, faces, &without)?;
        taken(&all, view, scale, faces, &limits)
    };
    let (mut fits, mut not) = (0, limits.pieces + 1);
    while fits + 1 < not {
        let count = if fits == 0 {
            1
        } else {
            (fits * 2).min((fits + not) / 2)
        };
        match taken(count) {
            Some(_) => fits = count,
            None => not = count,
        }
    }
    let Some((borrowed, made)) = taken(fits) else {
        println!("{name:<38} {:>7}", "none");
        return 0.;
    };
    let [prepared, painted] = drawn(&borrowed.shown().painting, view, scale);
    let times = ms(prepared + painted) / allowed(view, scale);
    println!(
        "{name:<38} {fits:>7} {:9.2} {:9.2} {:9.2} {times:7.2}",
        ms(made),
        ms(prepared),
        ms(painted)
    );
    times
}

/// A face, and the letters of it that take longest: those with the most lines, and the largest one.
struct Letters {
    name: String,
    face: Resource,
    dense: String,
    large: String,
}

/// Finds them among those that cross as text where both have the face.
fn letters(name: String, face: &Typeface, faces: &Faces) -> Letters {
    let asked = Arc::new(AtomicBool::new(false));
    let ask = asked.clone();
    let others = FontProvider::with_capacity(0, move |_| {
        ask.store(true, Ordering::Relaxed);
        None::<Typeface>
    });
    let letter = |ch: char| {
        asked.store(false, Ordering::Relaxed);
        let outline = face.outline(&ch.to_string(), 1., Align::Start, &[], Some(&others));
        let (mut lines, mut ends) = (0, [f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
        for line in outline.segments() {
            let (takes, (x, y)) = match *line {
                Segment::Move(x, y) | Segment::Line(x, y) | Segment::Quad(_, _, x, y) => {
                    (1, (x, y))
                }
                Segment::Cubic(.., x, y) => (5, (x, y)),
                Segment::Close => continue,
            };
            lines += takes;
            ends = [
                ends[0].min(x),
                ends[1].min(y),
                ends[2].max(x),
                ends[3].max(y),
            ];
        }
        let place = (ends[2] - ends[0]) * (ends[3] - ends[1]);
        let own = lines > 0 && !asked.load(Ordering::Relaxed);
        own.then_some((lines, place, ch))
    };
    let mut all: Vec<_> = (0x21..0x3_0000)
        .chain(0xf_0000..0xf_2000)
        .filter_map(char::from_u32)
        .filter_map(letter)
        .collect();
    let resource = Resource::from(face.clone());
    let crosses = |ch: &char| {
        let text = ch.to_string();
        let mut painting = Painting {
            size: (99., 99.),
            zoom: 1.,
            primitives: vec![write(
                Some(&resource),
                9.,
                (0, 0.),
                0..text.len(),
                Rect::new(0., 0., 99., 99.),
            )],
            text: text.clone(),
            ..Painting::default()
        };
        let view = Rect::new(0., 0., 99., 99.);
        let all = messages(&mut painting, 1., faces, &Limits::default());
        let taken = all.and_then(|all| taken(&all, view, 1., faces, &Limits::default()));
        taken.is_some_and(|(borrowed, _)| borrowed.shown().painting.text == text)
    };
    all.sort_by_key(|(lines, ..)| std::cmp::Reverse(*lines));
    let dense = all
        .iter()
        .map(|one| one.2)
        .filter(crosses)
        .take(100)
        .collect();
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    let large = all
        .iter()
        .map(|one| one.2)
        .filter(crosses)
        .take(1)
        .collect();
    Letters {
        name,
        face: resource,
        dense,
        large,
    }
}

fn write(
    face: Option<&Resource>,
    size: f32,
    (weight, slant): (u16, f32),
    range: Range<usize>,
    clip: Rect,
) -> Primitive {
    Primitive::Text {
        x: 0.,
        y: 0.,
        size,
        bold: false,
        typeface: face.cloned(),
        ligatures: true,
        weight,
        slant,
        range,
        color: 0xffffff,
        clip,
    }
}

/// The dearest pictures a borrower takes. `files` are font files both sides have, besides the one that is built in.
fn most(files: &[String]) {
    let mut faces = Faces::new();
    let mut named = vec![(
        "named".to_owned(),
        Typeface::new(ttf_noto_sans::REGULAR).unwrap(),
    )];
    for file in files {
        let face = Typeface::new(std::fs::read(file).unwrap()).unwrap();
        named.push((file.rsplit('/').next().unwrap_or_default().to_owned(), face));
    }
    named.iter().for_each(|(_, face)| faces.add(face));
    let named: Vec<_> = named
        .into_iter()
        .map(|(name, face)| letters(name, &face, &faces))
        .collect();
    let many = WORDS.repeat(20_000);
    let joined = format!("a{}", "\u{200d}".repeat(300_000));
    let marked = "e\u{301}\u{302}".repeat(200_000);
    let digit = |at: usize| char::from(b'A' + (at % 57) as u8);
    let short: String = (0..1 << 17)
        .flat_map(|at| [digit(at), digit(at / 57), digit(at / 3249)])
        .collect();
    let two = [
        GradientStop::new(0., 0xff0000, 0.5),
        GradientStop::new(1., 0x0000ff, 0.5),
    ];
    let stops = |count: usize| -> Vec<_> {
        let stop = |at: usize| {
            GradientStop::new(
                at as f32 / (count - 1) as f32,
                (at as u32 * 7919) & 0xff_ffff,
                0.5,
            )
        };
        (0..count).map(stop).collect()
    };
    let (thousand, thousands) = (stops(1024), stops(4096));
    for place in VIEWS {
        let (view, scale) = place;
        println!(
            "-- {} by {} at {scale}, where {:.0} ms are allowed: how many there may be, milliseconds to make, prepare \
             and draw a picture of them, and how many times what is allowed the last two are",
            view.w,
            view.h,
            allowed(view, scale)
        );
        let mut all = paints(view, scale, &two);
        all.extend(ramps(view, &two, &thousand, &thousands));
        all.extend(texts(view, None, "", [&many, &short, &joined, &marked]));
        for one in &named {
            all.push(scripts(view, one));
            all.extend(texts(
                view,
                Some(&one.face),
                &one.name,
                [&many, &short, &joined, &marked],
            ));
            all.extend(signs(view, one));
        }
        let worst = all.iter().map(|kind| dearest(kind, place, &faces));
        println!(
            "the dearest takes {:.2} times what is allowed",
            worst.fold(0., f64::max)
        );
    }
}

/// Texts of plain letters, and of some that belong together.
fn texts<'a>(
    view: Rect,
    face: Option<&'a Resource>,
    name: &str,
    [many, short, joined, marked]: [&'a str; 4],
) -> Vec<Kind<'a>> {
    // As many as fill it.
    let page = (view.w * view.h / 177.) as usize;
    let kind =
        |what: &str, text: &'a str, piece: Box<dyn Fn(usize) -> Primitive + 'a>| -> Kind<'a> {
            let name = [name, what].join(" ");
            (
                name.trim().to_owned(),
                text,
                &[],
                Box::new(move |at| vec![piece(at)]),
            )
        };
    let size = move |at: usize, from: f32| from + at as f32 * 0.001;
    vec![
        kind(
            "900,000 letters",
            many,
            Box::new(move |_| write(face, 1., (400, 0.), 0..many.len(), view)),
        ),
        kind(
            "texts of three letters",
            short,
            Box::new(move |at| write(face, 1., (400, 0.), at * 3..at * 3 + 3, view)),
        ),
        kind(
            "a text over all of it",
            many,
            Box::new(move |at| write(face, size(at, 13.), (400, 0.), 0..page, view)),
        ),
        kind(
            "a letter, each of a new size",
            many,
            Box::new(move |at| write(face, size(at, 6.), (400, 0.), 0..1, view)),
        ),
        kind(
            "slanted ones of a new size",
            many,
            Box::new(move |at| write(face, size(at, 60.), (400, 80.), 0..1, view)),
        ),
        kind(
            "a letter in a new weight",
            many,
            Box::new(move |at| {
                write(
                    face,
                    8.,
                    (1 + (at % 1000) as u16, (at / 1000) as f32 * 0.1),
                    0..1,
                    view,
                )
            }),
        ),
        kind(
            "one letter of 300,000 joiners",
            joined,
            Box::new(move |_| write(face, 1., (400, 0.), 0..joined.len(), view)),
        ),
        kind(
            "200,000 letters with two marks",
            marked,
            Box::new(move |_| write(face, 1., (400, 0.), 0..marked.len(), view)),
        ),
    ]
}

/// What a face can be opened for besides a weight and a lean: letters of several scripts, digits alone, and all of them
/// without ligatures. The engine finds out for each how its letters go together.
fn scripts<'a>(view: Rect, one: &'a Letters) -> Kind<'a> {
    const LINES: &str = "a1αж";
    let pieces = move |at: usize| {
        let style = (1 + (at % 1000) as u16, (at / 1000) as f32 * 0.1);
        let line = |range: Range<usize>| {
            [true, false].map(|joined| {
                let mut text = write(Some(&one.face), 8., style, range.clone(), view);
                if let Primitive::Text { ligatures, .. } = &mut text {
                    *ligatures = joined;
                }
                text
            })
        };
        [0..1, 1..2, 2..4, 4..6]
            .into_iter()
            .flat_map(line)
            .collect()
    };
    let name = format!("{} four scripts in a new weight", one.name);
    (name, LINES, &[], Box::new(pieces))
}

/// The letters of a face that take longest.
fn signs<'a>(view: Rect, one: &'a Letters) -> Vec<Kind<'a>> {
    let kind = |what: &str, text: &'a str, from: f32, count: usize| -> Kind<'a> {
        let end = text
            .char_indices()
            .nth(count)
            .map_or(text.len(), |(at, _)| at);
        let piece = move |at: usize| {
            vec![write(
                Some(&one.face),
                from + at as f32 * 0.001,
                (0, 0.),
                0..end,
                view,
            )]
        };
        ([&one.name, what].join(" "), text, &[], Box::new(piece))
    };
    vec![
        kind("its densest letter", &one.dense, 8., 1),
        kind("its 100 densest", &one.dense, 8., 100),
        kind("its largest letter", &one.large, 64., 1),
    ]
}

/// Gradients of few and of many stops.
fn ramps<'a>(
    view: Rect,
    two: &'a [GradientStop],
    thousand: &'a [GradientStop],
    thousands: &'a [GradientStop],
) -> Vec<Kind<'a>> {
    let Rect { w, h, .. } = view;
    let piece = move |rect: Rect, radius: f32, around: bool, count: usize| Primitive::Gradient {
        rect,
        radii: Radii([radius; 4]),
        geometry: if around {
            GradientGeometry::Radial {
                center: (w / 2., -1.),
                radius: w / 2.,
            }
        } else {
            GradientGeometry::Linear {
                start: (0., 0.),
                end: (w, 0.),
            }
        },
        stops: 0..count,
        opacity: 1.,
        clip: view,
    };
    let kind = |name: &str,
                stops: &'a [GradientStop],
                rect: Box<dyn Fn(usize) -> Rect>,
                radius,
                around|
     -> Kind<'a> {
        let count = stops.len();
        (
            name.to_owned(),
            "",
            stops,
            Box::new(move |at| vec![piece(rect(at), radius, around, count)]),
        )
    };
    let all = || Box::new(move |_: usize| view);
    let column = Box::new(move |at: usize| Rect::new((at % w as usize) as f32, 0., 1., h));
    vec![
        kind("gradients over all of it", two, all(), 0., false),
        kind("gradients around a centre", two, all(), 0., true),
        kind("round gradients", two, all(), h / 2., true),
        kind("gradients of a column", two, column, 0., false),
        kind("a gradient of 1,024 stops", thousand, all(), 0., false),
        kind("a gradient of 4,096 stops", thousands, all(), 0., false),
        kind("1,024 stops around a centre", thousand, all(), 0., true),
        kind("4,096 stops around a centre", thousands, all(), 0., true),
    ]
}

/// Everything else a view is painted with.
fn paints(view: Rect, scale: f32, two: &[GradientStop]) -> Vec<Kind<'_>> {
    let Rect { w, h, .. } = view;
    let radii = |radius| Radii([radius; 4]);
    let dot = move |at: usize| {
        let (across, down) = (w as usize - 1, h as usize - 1);
        Rect::new((at % across) as f32, (at / across % down) as f32, 1., 1.)
    };
    let quad = move |rect, radius| Primitive::Quad {
        rect,
        radii: radii(radius),
        color: 0x808080,
        opacity: 0.5,
        clip: view,
    };
    let goo = move |rect, soft| Primitive::Goo {
        rect,
        range: 0..1,
        soft,
        halo: 1.,
        color: 0xff,
        clip: view,
    };
    let blur = |bounds, sigma| Primitive::BackdropBlur {
        bounds,
        blur: Blur::new(sigma),
    };
    let shadow = Primitive::Shadow {
        rect: Rect::new(w * 0.45, h * 0.45, w * 0.05, w * 0.05),
        radii: radii(w * 0.01),
        shadow: Shadow {
            offset: (0., 0.),
            blur: w,
            spread: 0.,
            color: 0,
            opacity: 0.5,
            inset: false,
        },
        clip: view,
    };
    let picture = |w: u32, h: u32, sampling| {
        let pixels: Vec<u8> = (0..w * h * 4).map(|at| (at % 251) as u8).collect();
        Picture::rgba(w, h, pixels).unwrap().sampling(sampling)
    };
    let shown = move |image: &Picture, rect| Primitive::Image {
        rect,
        clip: view,
        image: image.clone(),
    };
    let large = picture(w as u32, h as u32, Sampling::Area);
    let smaller = large.clone();
    let row = picture(32_768, 1, Sampling::Nearest);
    let outline = (0..60).fold(Outline::new(), |all, at| {
        all.line_to((at * 37 % 101) as f32, (at * 91 % 103) as f32)
    });
    let icon = Shape::builder(Rect::new(0., 0., 103., 103.));
    let icon = icon.fill(&outline, Fill::EvenOdd).build();
    let run = move |glyphs: &Glyphs, at: (f32, f32)| Primitive::Glyphs {
        x: at.0,
        y: at.1,
        glyphs: glyphs.clone(),
        color: 0xffffff,
        clip: view,
    };
    let side = w.min(h) as u32;
    let coloured = Mask::rgba(side, side / 2, vec![128; (side * (side / 2) * 4) as usize]).unwrap();
    let coloured = Glyphs::new([(coloured, (0, 0))]);
    let letter = Glyphs::new([(Mask::coverage(1, 1, [255]).unwrap(), (0, 0))]);
    let group = |start: Primitive, inside: Vec<Primitive>, opacity| {
        let end = Primitive::LayerEnd { opacity };
        [vec![start], inside, vec![end]].concat()
    };
    let round = move |rect, radius| Primitive::RoundedStart {
        rect,
        radii: radii(radius),
    };
    let far = Rect::new(w - 1., h - 1., 1., 1.);
    // The softest bodies there may be, and blurs that keep their distance from the edge.
    let softest = w.max(h).max(512. / scale) * 0.099;
    let (some, wide) = (w.min(h) / 75., w.min(h) / 20.);
    let middle = move |at: usize| Rect::new(w / 2. + (at % 9) as f32, h / 2., 1., 1.);
    let much = Rect::new(w * 0.24, h * 0.25, w * 0.52, h * 0.5);
    let kind =
        |name: &str, pieces: Pieces<'static>| -> Kind<'_> { (name.to_owned(), "", two, pieces) };
    vec![
        kind(
            "quads over all of it",
            Box::new(move |_| vec![quad(view, 0.)]),
        ),
        kind(
            "quads of a pixel",
            Box::new(move |at| vec![quad(dot(at), 0.)]),
        ),
        kind(
            "quads of a column",
            Box::new(move |at| vec![quad(Rect::new(dot(at).x, 0., 1., h), 0.)]),
        ),
        kind(
            "discs",
            Box::new(move |_| vec![quad(Rect::new((w - h) / 2., 0., h, h), h / 2.)]),
        ),
        kind(
            "masks with colours",
            Box::new(move |_| vec![run(&coloured, (0., 0.))]),
        ),
        kind(
            "masks of a pixel",
            Box::new(move |at| vec![run(&letter, (dot(at).x, dot(at).y))]),
        ),
        kind(
            "shadows over all of it",
            Box::new(move |_| vec![shadow.clone()]),
        ),
        kind(
            "pictures over all of it",
            Box::new(move |_| vec![shown(&large, view)]),
        ),
        kind(
            "pictures made smaller",
            Box::new(move |at| {
                vec![shown(
                    &smaller,
                    Rect::new(0., 0., w * 0.99 - at as f32 * 0.5, h * 0.99),
                )]
            }),
        ),
        kind(
            "long pictures in a column",
            Box::new(move |at| vec![shown(&row, Rect::new(dot(at).x, 0., 32_769., h))]),
        ),
        kind("merged bodies", Box::new(move |_| vec![goo(view, 2.)])),
        kind("the softest", Box::new(move |_| vec![goo(view, softest)])),
        kind(
            "the softest of a pixel",
            Box::new(move |at| vec![goo(dot(at), softest)]),
        ),
        kind(
            "merged bodies of a line",
            Box::new(move |at| vec![goo(Rect::new(0., (at % h as usize) as f32, w, 1.), 2.)]),
        ),
        kind(
            "blurs of much of it",
            Box::new(move |_| vec![blur(much, some)]),
        ),
        kind(
            "wide blurs of a pixel",
            Box::new(move |at| vec![blur(middle(at), wide)]),
        ),
        kind(
            "blurs of a pixel",
            Box::new(move |at| vec![blur(middle(at), 0.2)]),
        ),
        kind(
            "groups of a pixel",
            Box::new(move |at| group(Primitive::LayerStart, vec![quad(dot(at), 0.)], 0.5)),
        ),
        kind(
            "groups from corner to corner",
            Box::new(move |at| {
                group(
                    Primitive::LayerStart,
                    vec![quad(dot(at), 0.), quad(far, 0.)],
                    0.5,
                )
            }),
        ),
        kind(
            "round groups",
            Box::new(move |at| {
                group(
                    round(view, h / 2.),
                    vec![quad(dot(at), 0.), quad(far, 0.)],
                    1.,
                )
            }),
        ),
        kind(
            "round groups, seen through",
            Box::new(move |at| {
                group(
                    round(view, h / 2.),
                    vec![quad(dot(at), 0.), quad(far, 0.)],
                    0.5,
                )
            }),
        ),
        kind(
            "an icon, each of a new size",
            Box::new(move |at| {
                let (w, h) = (1 + at % 300, 1 + at / 300);
                vec![Primitive::Shape {
                    rect: Rect::new(0., 0., w as f32, h as f32),
                    clip: view,
                    shape: icon.clone(),
                    color: 0,
                }]
            }),
        ),
    ]
}

/// A view an application lends: what it is called, its place, and how it is painted.
type View<'a> = (String, Rect, Box<dyn Fn(&mut Scene<u8>) + 'a>);

/// What views ask for that an application lends: of the 160 times their pixels may be painted over, and what drawing them
/// takes of the time.
fn honest(files: &[String]) {
    let mut faces = Faces::new();
    let named = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
    let mut others = Vec::new();
    for file in files {
        others.push((file, Typeface::new(std::fs::read(file).unwrap()).unwrap()));
    }
    faces.add(&named);
    others.iter().for_each(|(_, face)| faces.add(face));
    println!(
        "-- what views ask for, of 160 times their pixels, and milliseconds to write, make, prepare and draw them"
    );
    let listing = Listing::new(LINES);
    let page = |face| Page {
        listing: &listing,
        face,
    };
    let small = Rect::new(0., 0., 480., 320.);
    let mut views: Vec<View<'_>> = vec![
        (
            "a terminal of 200 by 60".into(),
            PAGE,
            Box::new(|s| page(None).paint(s, 0, None)),
        ),
        (
            "the same in a named face".into(),
            PAGE,
            Box::new(|s| page(Some(&named)).paint(s, 0, None)),
        ),
        (
            "a small one in eight styles".into(),
            small,
            Box::new(|s| styles(s, small, &named)),
        ),
        (
            "photographs".into(),
            PAGE,
            Box::new(|s| photographs(s, PAGE)),
        ),
        ("a dashboard".into(), PAGE, Box::new(|s| dashboard(s, PAGE))),
        (
            "a small dashboard".into(),
            small,
            Box::new(|s| dashboard(s, small)),
        ),
    ];
    for (file, face) in &others {
        let name = file.rsplit('/').next().unwrap_or_default();
        for (size, view) in [(16., PAGE), (12., small)] {
            views.push((
                format!(
                    "{} of {name}",
                    if view == PAGE {
                        "a page"
                    } else {
                        "a small page"
                    }
                ),
                view,
                Box::new(move |s| signs_of(s, view, face, size)),
            ));
        }
    }
    for (name, view, paint) in &views {
        for scale in [1., 2.] {
            let (mut scene, mut painting) = (Scene::<u8>::default(), Painting::default());
            scene.reset(*view);
            paint(&mut scene);
            painting.take(&scene);
            let start = Instant::now();
            let all = messages(&mut painting, scale, &faces, &Limits::default()).unwrap();
            let written = start.elapsed();
            let within = |cover: usize| {
                let limits = Limits {
                    cover,
                    ..Limits::default()
                };
                taken(&all, *view, scale, &faces, &limits)
            };
            let (borrowed, made) = within(160).unwrap();
            let least = (0..160).find(|cover| within(*cover).is_some());
            let [prepared, painted] = drawn(&borrowed.shown().painting, *view, scale);
            println!(
                "{name:<44} at {scale}: {:>4} of 160, {:7.2} {:7.2} {:7.2} {:7.2} of {:.0}, {} left as text",
                least.unwrap_or(160),
                ms(written),
                ms(made),
                ms(prepared),
                ms(painted),
                allowed(*view, scale),
                borrowed.shown().painting.text.len(),
            );
        }
    }
}

/// Text in eight styles that fills a small view.
fn styles(s: &mut Scene<u8>, view: Rect, face: &Typeface) {
    s.quad(view, 0., 0x101012);
    for line in 0..(view.h / 13.) as usize {
        for run in 0..8usize {
            let face = face
                .clone()
                .weight(if run % 2 == 0 { 400 } else { 700 })
                .italic(run % 4 > 1);
            let place = Rect::new(
                4. + run as f32 * view.w / 8.,
                line as f32 * 13.,
                view.w,
                13.,
            );
            let size = if run > 3 { 9. } else { 10. };
            face.paint(
                s,
                place,
                size,
                INKS[run % 7],
                &WORDS[(line + run) % 30..][..10],
            );
        }
    }
}

/// Letters of a face, as many different ones as find a place.
fn signs_of(s: &mut Scene<u8>, view: Rect, face: &Typeface, size: f32) {
    let has = |ch: &char| {
        face.width(&ch.to_string(), size) > 0.
            && !face
                .outline(&ch.to_string(), 1., Align::Start, &[], None)
                .segments()
                .is_empty()
    };
    // Ideographs in the order of how often they come up would repeat; here nearly each is another.
    let letters: Vec<char> = ('\u{4e00}'..'\u{7000}').step_by(3).filter(has).collect();
    s.quad(view, 0., 0xffffff);
    let across = (view.w / size) as usize;
    for line in 0..(view.h / (size * 1.5)) as usize {
        let text: String = (0..across)
            .map(|at| letters[(line * across + at) % letters.len()])
            .collect();
        let place = Rect::new(0., line as f32 * size * 1.5, view.w, size * 1.5);
        face.paint(s, place, size, 0x202020, &text);
    }
}

/// Two dozen photographs with round corners, each with its name below.
fn photographs(s: &mut Scene<u8>, view: Rect) {
    s.quad(view, 0., 0xffffff);
    for at in 0..24u32 {
        let pixels: Vec<u8> = (0..800 * 600u32)
            .flat_map(|i| {
                [
                    (i % 800 / 4) as u8,
                    (i / 800 / 3) as u8,
                    (i * (at + 7) % 251) as u8,
                    255,
                ]
            })
            .collect();
        let picture = Picture::rgba(800, 600, pixels).unwrap();
        let (x, y) = (16. + (at % 6) as f32 * 197., 16. + (at / 6) as f32 * 244.);
        let place = Rect::new(x, y, 181., 200.);
        s.shadow(place, 10., soft(12.));
        s.clip_rounded(place, 10., |s| {
            (&picture).paint(s, Rect::new(x - 43., y, 267., 200.))
        });
        s.label(
            x,
            y + 208.,
            13.,
            false,
            0x303030,
            &format!("IMG_{at:04}.jpeg"),
        );
    }
}

fn soft(blur: f32) -> Shadow {
    Shadow {
        offset: (0., 4.),
        blur,
        spread: 0.,
        color: 0,
        opacity: 0.25,
        inset: false,
    }
}

/// Cards with a shadow, a gradient, numbers and a chart each, and a table below them.
fn dashboard(s: &mut Scene<u8>, view: Rect) {
    let stops = [
        GradientStop::new(0., 0x4f7cff, 1.),
        GradientStop::new(0.6, 0x7a5cff, 1.),
        GradientStop::new(1., 0xc44dff, 1.),
    ];
    let fades = [
        GradientStop::new(0., 0x4f7cff, 0.4),
        GradientStop::new(1., 0x4f7cff, 0.),
    ];
    s.quad(view, 0., 0xf3f4f8);
    let (wide, high) = (view.w / 4., view.h / 5.);
    for at in 0..12usize {
        let (x, y) = ((at % 4) as f32 * wide + 8., (at / 4) as f32 * high + 8.);
        let card = Rect::new(x, y, wide - 16., high - 16.);
        s.shadow(card, 12., soft(24.));
        s.quad(card, 12., 0xffffff);
        s.quad(
            Rect::new(x, y, card.w, 24.),
            [12., 12., 0., 0.],
            Gradient::linear((0., 0.), (card.w, 0.), &stops),
        );
        s.label(x + 10., y + 5., 12., true, 0xffffff, "Requests per second");
        s.label(
            x + 10.,
            y + 28.,
            20.,
            true,
            0x1c1e26,
            &format!("{}.{at}k", at * 37 % 91),
        );
        let point = |i: usize| {
            (
                i as f32 * card.w / 40.,
                10. + (i * (at + 3) * 37 % 41) as f32,
            )
        };
        let line = (1..=40).fold(Outline::new().move_to(0., 10.), |all, i| {
            all.line_to(point(i).0, point(i).1)
        });
        let chart = Rect::new(x, y + card.h * 0.5, card.w, card.h * 0.5);
        s.quad(chart, 0., Gradient::linear((0., 0.), (0., chart.h), &fades));
        let shape = Shape::builder(Rect::new(0., 0., card.w, 60.))
            .stroke(&line, Stroke::round(1.5))
            .build();
        s.shape(chart, &shape, 0x4f7cff);
    }
    for row in 0..(view.h * 0.4 / 18.) as usize {
        let y = view.h * 0.6 + row as f32 * 18.;
        s.quad(
            Rect::new(8., y, view.w - 16., 18.),
            0.,
            if row % 2 == 0 { 0xffffff } else { 0xf8f9fc },
        );
        for column in 0..6usize {
            let text = format!(
                "node-{:02}.example {}",
                row * 7 % 40,
                row * column * 911 % 9973
            );
            s.label(
                14. + column as f32 * view.w / 6.,
                y + 2.,
                11.,
                column == 0,
                0x3a3d4a,
                &text,
            );
        }
    }
}

/// For a picture that has as much as may be of everything at once: no other would take so long.
fn as_long_as_it_takes() -> Limits {
    Limits {
        cover: usize::MAX,
        ..Limits::default()
    }
}

/// Memory of this process in MiB, as Linux counts it.
fn memory(what: &str) -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix(what));
    let number = line.and_then(|line| line.split_whitespace().nth(1)?.parse::<f64>().ok());
    number.unwrap_or(f64::NAN) / 1024.
}

/// Writes three pictures that differ in everything, each as full as the limits let it be, and has another process
/// take them: this one holds what the lender needs.
fn fullest() {
    let limits = as_long_as_it_takes();
    let (faces, both) = (Faces::new(), Faces::new().digests());
    let mut lent = Lent::new(limits.clone(), &faces, &both).unwrap();
    let view = FULL;
    lent.look(seen(view, 1.));
    let mut file = Vec::new();
    let mut put = |message: &[u8]| {
        file.extend((message.len() as u32).to_le_bytes());
        file.extend(message);
    };
    for round in 0..3u8 {
        let mut primitives: Vec<_> = (0..2u8)
            .map(|at| Primitive::Image {
                rect: view,
                clip: view,
                image: Picture::rgba(2048, 2048, vec![255 - round * 2 - at; 2048 * 2048 * 4])
                    .unwrap(),
            })
            .collect();
        // The letters find some room beside them.
        for (at, high) in [2048., 2048., 1900.].into_iter().enumerate() {
            let corner = (at + 1) as f32 * 9. + f32::from(round);
            let outline = Outline::new()
                .move_to(corner, 0.)
                .line_to(99., 99.)
                .line_to(0., 99.);
            primitives.push(Primitive::Shape {
                rect: Rect::new(0., 0., 2048., high),
                clip: view,
                shape: Shape::builder(Rect::new(0., 0., 99., 99.))
                    .fill(&outline, Fill::NonZero)
                    .build(),
                color: 0,
            });
        }
        let texts = 0..limits.pieces - primitives.len();
        primitives.extend(texts.map(|at| Primitive::Text {
            x: f32::from(round),
            y: 0.,
            size: 1.,
            bold: false,
            typeface: None,
            ligatures: true,
            weight: 400,
            slant: 0.,
            range: at * 7..at * 7 + 7,
            color: at as u32,
            clip: view,
        }));
        let region = |at: usize| Region {
            role: Role::Group,
            bounds: view,
            value: Value::None,
            parent: None,
            blocked: false,
            name: format!("{round}{at:0>150}"),
        };
        let mut painting = Painting {
            size: (view.w, view.h),
            zoom: 1.,
            primitives,
            text: "letters".repeat(limits.pieces),
            regions: (0..limits.regions).map(region).collect(),
            ..Painting::default()
        };
        let frame = Frame {
            have: lent.number(),
            ..FRAME
        };
        let next = lent.next(&mut painting, &frame, &mut |parts| put(&parts.concat()));
        let (Next::Picture(message) | Next::Same(message)) = next.unwrap();
        put(message);
    }
    let name = std::env::temp_dir().join("xen-lend-fullest");
    std::fs::write(&name, file).unwrap();
    let exe = std::env::current_exe().unwrap();
    let other = std::process::Command::new(exe)
        .arg("hold")
        .arg(&name)
        .status();
    assert!(other.unwrap().success());
    std::fs::remove_file(name).unwrap();
}

fn hold(name: &str) {
    use std::io::Read;
    let (limits, faces) = (as_long_as_it_takes(), Faces::new());
    let mut borrowed = Borrowed::new(limits.clone(), &faces, &faces.digests()).unwrap();
    borrowed.look(seen(FULL, 1.));
    let mut file = std::fs::File::open(name).unwrap();
    let mut message = Vec::with_capacity(limits.message);
    let before = memory("VmRSS");
    let (mut length, mut sent, mut longest) = ([0; 4], 0, 0f64);
    while file.read_exact(&mut length).is_ok() {
        message.resize(u32::from_le_bytes(length) as usize, 0);
        file.read_exact(&mut message).unwrap();
        sent += message.len();
        let start = Instant::now();
        borrowed
            .take(&ToBorrower::read(&message, &limits).unwrap())
            .unwrap();
        longest = longest.max(start.elapsed().as_secs_f64() * 1e3);
    }
    let shown = &borrowed.shown().painting;
    println!(
        "sent {:.0} MiB in all; a picture of {} pieces and {} regions, {longest:.1} ms for the longest message",
        sent as f64 / f64::from(1 << 20),
        shown.primitives.len(),
        shown.regions.len()
    );
    println!(
        "a borrower holds {:.0} MiB more than before, and {:.0} MiB at most on the way, with the message",
        memory("VmRSS") - before,
        memory("VmHWM") - before
    );
}

fn main() {
    let first = std::env::args().nth(1);
    let files: Vec<String> = std::env::args().skip(2).collect();
    match first.as_deref() {
        Some("most") => {
            most(&files);
            return fullest();
        }
        Some("honest") => return honest(&files),
        Some("hold") => return hold(&std::env::args().nth(2).unwrap()),
        _ => {}
    }
    let scale: f32 = first.map_or(1., |v| v.parse().unwrap());
    let listing = Listing::new(LINES * (SAMPLES + 60));
    let named = Typeface::new(ttf_noto_sans::REGULAR).unwrap();
    let mut faces = Faces::new();
    faces.add(&named);
    println!(
        "scale {scale}: written, made, shown (each the median and the worst), bytes of the last"
    );
    for (kind, face, shared) in [
        ("text, the engine's face", None, true),
        ("text, a named face", Some(&named), true),
        ("pixels, a face it lacks", Some(&named), false),
    ] {
        println!("-- {kind}");
        let page = Page {
            listing: &listing,
            face,
        };
        for (name, whole, view) in [
            ("whole", true, 0),
            ("one line changed", false, 1),
            ("nothing changed", false, 2),
            ("a screen of new lines", false, 3),
            ("scrolled by a line", false, 4),
        ] {
            let limits = Limits::default();
            let both = if shared { faces.digests() } else { Vec::new() };
            let mut lent = Lent::new(limits.clone(), &faces, &both).unwrap();
            let mut borrowed = Borrowed::new(limits.clone(), &faces, &both).unwrap();
            lent.look(seen(PAGE, scale));
            borrowed.look(seen(PAGE, scale));
            let mut scene = Scene::<u8>::default();
            let mut painting = Painting::default();
            let mut times = [Vec::new(), Vec::new(), Vec::new()];
            let (mut frame_of, mut raster) = (Scene::<u8>::default(), Raster::new());
            let mut bytes = 0;
            for step in 0..SAMPLES + 30 {
                let first = match view {
                    3 => step * LINES,
                    4 => step,
                    _ => 0,
                };
                let changed = (view == 1).then_some((40, step));
                page.paint(&mut scene, first, changed);
                painting.take(&scene);
                let frame = Frame {
                    have: if whole { 0 } else { borrowed.shown().number },
                    answered: 0,
                    caret: None,
                    cursor: Cursor::Default,
                    fallbacks: &[],
                    provider: None,
                };
                // What the channel does with a message is not counted: here it is copied.
                let mut before: Vec<Vec<u8>> = Vec::new();
                let start = Instant::now();
                let next = lent.next(&mut painting, &frame, &mut |parts| {
                    before.push(parts.concat())
                });
                let (Next::Picture(message) | Next::Same(message)) = next.unwrap();
                let written = start.elapsed();
                bytes = message.len() + before.iter().map(Vec::len).sum::<usize>();
                let start = Instant::now();
                for message in before.iter().map(Vec::as_slice).chain([message]) {
                    let message = ToBorrower::read(message, &limits).unwrap();
                    borrowed.take(&message).unwrap();
                }
                let made = start.elapsed();
                let start = Instant::now();
                let view = Rect::new(0., 0., 1200., 992.);
                frame_of.reset(view);
                frame_of.paste(&borrowed.shown().painting, view);
                raster.prepare(&frame_of, scale);
                let shown = start.elapsed();
                black_box(&raster);
                if step >= 30 {
                    times[0].push(written.as_secs_f64() * 1e6);
                    times[1].push(made.as_secs_f64() * 1e6);
                    times[2].push(shown.as_secs_f64() * 1e6);
                }
            }
            row(name, times, bytes);
        }
    }
}
