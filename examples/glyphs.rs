//! One page twice, on a requested presenter: glyphs software|gl|vulkan|metal. On the left are its texts, on the right
//! the masks of their glyphs, set down without a face: the two halves are the same pixels. A press moves both and gives
//! them other inks.
#[cfg(not(target_os = "android"))]
use std::collections::HashMap;
#[cfg(not(target_os = "android"))]
use xen::*;

#[cfg(not(target_os = "android"))]
const HALF: Rect = Rect::new(0., 0., 240., 300.);

#[cfg(not(target_os = "android"))]
struct Page {
    face: Typeface,
    colours: Typeface,
    step: u32,
    /// Where a text is laid out for its glyphs.
    sheet: Scene<()>,
    raster: Raster,
    /// One mask for all glyphs with the same pixels: what is kept is uploaded once.
    masks: HashMap<(bool, u32, Vec<u8>), Mask>,
}

/// A text in the group that all are in.
#[cfg(not(target_os = "android"))]
struct Line {
    area: Rect,
    size: f32,
    slant: f32,
    ink: u32,
    text: &'static str,
}

#[cfg(not(target_os = "android"))]
impl Page {
    /// The group, the texts on the page and one in a layer that lets the page through.
    fn texts(&self) -> (Transform, Vec<Line>, Line) {
        let by = self.step as f32;
        let map = Transform {
            scale: 1. + by * 0.05,
            translation: (by * 0.3, by * 0.7),
        };
        // A step turns red, green and blue around.
        let turn = |ink: u32, _| ink << 8 & 0xffff00 | ink >> 16;
        let ink = |ink| (0..self.step % 3).fold(ink, turn);
        let mut lines = Vec::new();
        let mut top = 8.;
        for (size, colour) in [
            (11., 0xe9f2ff),
            (13., 0xffb94a),
            (17.5, 0x57e6bd),
            (26., 0xff60a0),
        ] {
            lines.push(Line {
                area: HALF.at(8., top, 212., size * 1.6),
                size,
                slant: 0.,
                ink: ink(colour),
                text: "Glyphs 😀 in any ink",
            });
            lines.push(Line {
                area: HALF.at(8.4, top + size * 1.6, 9.3 * size, size * 1.1),
                size,
                slant: 12.,
                ink: ink(colour),
                text: "leaning, and cut at two sides",
            });
            top += size * 3. + 4.;
        }
        let through = Line {
            area: HALF.at(14., 200., 190., 60.),
            size: 34.,
            slant: 0.,
            ink: ink(0x7aa2f7),
            text: "Let through",
        };
        (map, lines, through)
    }

    fn paint(&self, s: &mut Scene<()>, map: Transform, line: &Line) {
        let face = self.face.clone().slant(line.slant);
        self.colours.fallback(s);
        s.transform(map, |s| {
            face.paint(s, line.area, line.size, line.ink, line.text)
        });
    }

    /// The glyphs of a text as masks, from the corner of the page.
    fn run(&mut self, scale: f32, map: Transform, line: &Line) -> Glyphs {
        let mut sheet = std::mem::take(&mut self.sheet);
        sheet.reset(HALF);
        self.paint(&mut sheet, map, line);
        self.raster.prepare(&sheet, scale);
        self.sheet = sheet;
        Glyphs::new(self.raster.glyphs().map(|glyph| {
            let (width, height) = glyph.size;
            let coloured = glyph.ink.is_none();
            let key = (coloured, width, glyph.pixels.to_vec());
            let mask = self.masks.entry(key).or_insert_with(|| {
                let made = if coloured {
                    Mask::rgba(width, height, glyph.pixels)
                } else {
                    Mask::coverage(width, height, glyph.pixels)
                };
                made.expect("a glyph has pixels")
            });
            (mask.clone(), glyph.at)
        }))
    }

    /// The text on the left, and its masks on the right.
    fn both(&mut self, s: &mut Scene<()>, map: Transform, line: &Line) {
        s.clip(HALF, |s| self.paint(s, map, line));
        let run = self.run(s.system_scale * s.ui_scale, map, line);
        let beside = |area: Rect| Rect::new(area.x + HALF.w, area.y, area.w, area.h);
        s.clip(beside(HALF), |s| {
            s.clip(beside(map.rect(line.area)), |s| {
                s.glyphs(HALF.w, 0., &run, line.ink)
            })
        });
    }
}

#[cfg(not(target_os = "android"))]
impl Render for Page {
    type Action = ();
    fn event(&mut self, (): (), event: Event) -> bool {
        let pressed = matches!(event, Event::Press);
        self.step += u32::from(pressed);
        pressed
    }
    fn render(&mut self, s: &mut Scene<()>, view: Rect) -> Option<std::time::Duration> {
        s.quad(view, 0., 0x192331);
        s.hit(view, ());
        let (map, lines, through) = self.texts();
        for line in &lines {
            self.both(s, map, line);
        }
        s.opacity(0.6, |s| self.both(s, map, &through));
        // Tells a program that looks at the window which step it sees.
        let marker = [0x57e6bd, 0xffb94a, 0xff60a0][self.step as usize % 3];
        s.quad(Rect::new(0., 296., 480., 4.), 0., marker);
        None
    }
}

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    let backend = std::env::args()
        .nth(1)
        .as_deref()
        .map(Backend::from_name)
        .transpose()?;
    run_with_options(
        WindowOptions::new("Glyphs")
            .size(480., 300.)
            .min_size(None)
            .resizable(false)
            .decorations(false)
            .renderer(backend.map(Renderer::Exact).unwrap_or_default()),
        Page {
            face: Typeface::new(ttf_noto_sans::REGULAR)?,
            colours: Typeface::embedded(include_bytes!("../draw/tests/fonts/pictures.ttf"))?,
            step: 0,
            sheet: Scene::default(),
            raster: Raster::new(),
            masks: HashMap::new(),
        },
    )
}
#[cfg(target_os = "android")]
fn main() {}
