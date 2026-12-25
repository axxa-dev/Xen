//! What a frame costs that shows a page of 12,000 letters as texts, as the masks of their glyphs, and as a picture for
//! each glyph: cargo run --release --example measure_glyphs [-- SCALE].
//!
//! Microseconds to compose it and to prepare it for any presenter, median of 301 frames: the first one of a raster,
//! one like the one before, one that scrolled by a line, and one with another line in it.
use std::{collections::HashMap, hint::black_box, time::Instant};
use xen::{Element, Glyphs, Mask, Picture, Raster, Rect, Sampling, Scene, Typeface};

const LINES: usize = 60;
const RUNS: usize = 8;
const LETTERS: usize = 25;
const SAMPLES: usize = 301;
const STEP: f32 = 16.;
const VIEW: Rect = Rect::new(0., 0., 1600., LINES as f32 * STEP);
const INKS: [u32; 4] = [0xf2f2f0, 0x7aa2f7, 0x9ece6a, 0xe0af68];

type Run = (Glyphs, Vec<(Picture, (i32, i32))>);

struct Page {
    face: Typeface,
    lines: Vec<[String; RUNS]>,
    /// The same as masks and as pictures, each run from its own corner.
    made: Vec<[Run; RUNS]>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Texts,
    Masks,
    Pictures,
}

impl Page {
    fn new(count: usize, scale: f32) -> Result<Self, String> {
        let face = Typeface::new(ttf_noto_sans::REGULAR)?;
        let mut seed = 7_u32;
        let mut letter = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            char::from(b'!' + (seed >> 16) as u8 % 94)
        };
        let mut run = |_| (0..LETTERS).map(|_| letter()).collect::<String>();
        let lines: Vec<_> = (0..count).map(|_| std::array::from_fn(&mut run)).collect();
        let (mut raster, mut scene) = (Raster::new(), Scene::<()>::default());
        let mut known = HashMap::new();
        let mut set = |text: &String| {
            scene.reset(VIEW);
            face.paint(&mut scene, VIEW, 13., 0xffffff, text);
            raster.prepare(&scene, scale);
            let all = raster.glyphs().map(|glyph| {
                let (width, height) = glyph.size;
                let key = (width, glyph.pixels.to_vec());
                let (mask, picture) = known.entry(key).or_insert_with(|| {
                    let mask = Mask::coverage(width, height, glyph.pixels);
                    let ink = |cover: &u8| [255, 255, 255, *cover];
                    let pixels: Vec<u8> = glyph.pixels.iter().flat_map(ink).collect();
                    let picture = Picture::rgba(width, height, pixels);
                    let picture = picture.expect("it has pixels").sampling(Sampling::Nearest);
                    (mask.expect("it has pixels"), picture)
                });
                ((mask.clone(), glyph.at), (picture.clone(), glyph.at))
            });
            let (masks, pictures): (Vec<_>, Vec<_>) = all.unzip();
            (Glyphs::new(masks), pictures)
        };
        let made = lines.iter().map(|line| line.each_ref().map(&mut set));
        let made = made.collect();
        Ok(Self { face, lines, made })
    }

    /// The page from line `first` on, and line 40 of it as line `other` is.
    fn paint(&self, s: &mut Scene<()>, kind: Kind, first: usize, other: Option<usize>, scale: f32) {
        s.reset(VIEW);
        s.quad(VIEW, 0., 0x1a1b26);
        for row in 0..LINES {
            let line = other.filter(|_| row == 40).unwrap_or(first + row);
            for at in 0..RUNS {
                let (x, y) = (at as f32 * 200., row as f32 * STEP);
                let ink = INKS[(line + at) % INKS.len()];
                let (glyphs, pictures) = &self.made[line][at];
                match kind {
                    Kind::Texts => {
                        let area = Rect::new(x, y, 200., STEP);
                        self.face.paint(s, area, 13., ink, &self.lines[line][at])
                    }
                    Kind::Masks => s.glyphs(x, y, glyphs, ink),
                    Kind::Pictures => {
                        for (picture, (left, top)) in pictures {
                            let (w, h) = picture.size();
                            let [l, t, w, h] = [*left as f32, *top as f32, w as f32, h as f32];
                            let [l, t, w, h] = [l, t, w, h].map(|v| v / scale);
                            picture.paint(s, Rect::new(x + l, y + t, w, h));
                        }
                    }
                }
            }
        }
    }
}

fn main() -> Result<(), String> {
    let scale = std::env::args().nth(1).map_or(Ok(1.), |v| v.parse());
    let scale: f32 = scale.map_err(|error| format!("a scale is a number: {error}"))?;
    let page = Page::new(LINES + SAMPLES + 30, scale)?;
    println!("scale {scale}, {} letters", LINES * RUNS * LETTERS);
    println!("           first    stays scrolled one line  atlas bytes of the first");
    for (name, kind) in [
        ("texts", Kind::Texts),
        ("masks", Kind::Masks),
        ("pictures", Kind::Pictures),
    ] {
        let mut row = format!("{name:9}");
        let mut atlas = 0;
        for frame in 0..4 {
            let (mut raster, mut scene) = (Raster::new(), Scene::default());
            let mut times = Vec::with_capacity(SAMPLES);
            for step in 0..SAMPLES + 30 {
                if frame == 0 {
                    raster = Raster::new();
                }
                let first = if frame == 2 { step } else { 0 };
                let other = (frame == 3).then_some(LINES + step);
                let start = Instant::now();
                page.paint(&mut scene, kind, first, other, scale);
                raster.prepare(&scene, scale);
                let took = start.elapsed();
                black_box(&raster);
                if frame == 0 {
                    atlas = raster.stats().atlas_bytes;
                }
                if step >= 30 {
                    times.push(took.as_secs_f64() * 1e6);
                }
            }
            times.sort_by(f64::total_cmp);
            row += &format!(" {:8.1}", times[SAMPLES / 2]);
        }
        println!("{row}  {atlas}");
    }
    Ok(())
}
