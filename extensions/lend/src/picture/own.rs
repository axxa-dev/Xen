//! Which texts cross as texts.
//!
//! Whoever has the face of a text draws it from what it says, in any size it is asked for. So no letter of it may need
//! another face, which the other side may not have, or have and nobody counted. And none may be much larger or have many
//! more lines than the [tally](super::tally) takes a new letter for: some faces have a whole sentence in one letter, ten
//! times as wide as others, and some have drawings of three thousand lines.
//!
//! Every other text crosses as the masks of its letters, and they count for what they are.
use super::faces::{Faces, Kind};
use crate::{Digest, wire::Error};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU8, Ordering},
};
use xen::{Align, FontProvider, Label, Outline, Resource, Scene, Segment, Typeface};

/// The most lines a letter is drawn with: of the scripts with thousands of letters nearly each has fewer. And a plain
/// one, which counts for less.
const LINES: usize = 500;
const PLAIN_LINES: usize = 200;
/// How many of them a curve with two control points takes as long as. One with a single point takes as long as a line.
const CUBIC: usize = 5;
/// The largest place of a letter, in squares of its size.
const PLACE: f32 = 1.5;
/// How many letters the face the engine was built with is asked for: it has a few dozen beyond these. Each of them stands
/// in what that face is known by, and the others cross as masks.
const UNNAMED: usize = 0x3000;

/// The faces both have, and which letters each of them draws itself, as far as that was asked. Both sides ask it, and
/// both come to the same.
pub(super) struct Own {
    faces: Vec<Face>,
    /// The place of the one that was asked last. Most texts of a view have the same.
    last: usize,
    asks: Asks,
}

struct Face {
    id: usize,
    kind: Kind,
    /// Whether it [draws every plain letter](is_plain).
    plain: bool,
    letters: Letters,
}

impl Own {
    pub fn new(faces: &Faces, both: &[Digest]) -> Result<Self, Error> {
        let face = |(kind, plain): (Kind, bool)| Face {
            id: kind.id(),
            kind,
            plain,
            letters: Letters::default(),
        };
        Ok(Self {
            faces: faces.of_both(both)?.into_iter().map(face).collect(),
            last: 0,
            asks: Asks::default(),
        })
    }

    /// Whether that is so of all of this in every face there is, as of nearly every page: it has nothing but plain
    /// letters. It takes far less than to ask for each text of it.
    pub fn draws_all(&self, text: &str) -> bool {
        self.faces.iter().all(|face| face.plain) && has_plain_letters(text)
    }

    /// Whether whoever has the face draws the text as it is drawn here, and with letters that are like others.
    pub fn draws(&mut self, text: &str, typeface: Option<&Resource>, bold: bool) -> bool {
        let id = identity(typeface, bold);
        if self.faces.get(self.last).is_none_or(|face| face.id != id) {
            let Some(at) = self.faces.iter().position(|face| face.id == id) else {
                return false;
            };
            self.last = at;
        }
        let (face, asks) = (&mut self.faces[self.last], &self.asks);
        if face.plain && has_plain_letters(text) {
            return true;
        }
        let mut each = true;
        for ch in text.chars() {
            let takes = face.letters.find(ch).unwrap_or_else(|| {
                let takes = asks.takes(&face.kind, ch);
                face.letters.keep(ch, takes);
                takes
            });
            if !takes {
                return false;
            }
            each &= stands_alone(ch);
        }
        // The others may join their neighbours, or change how they are shown.
        each || asks.nobody(&face.kind, text)
    }
}

/// Whether a text has only letters from the space to the tilde, in any number of lines. All of it is gone through, so that
/// the compiler takes many at a time.
fn has_plain_letters(text: &str) -> bool {
    let plain = |all: bool, byte: u8| all & matches!(byte, b' '..=b'~' | b'\n');
    text.bytes().fold(true, plain)
}

/// Whether a face draws every letter from the space to the tilde itself, and each of them is like others.
pub(super) fn is_plain(kind: &Kind) -> bool {
    let asks = Asks::default();
    (' '..='~').all(|ch| asks.takes(kind, ch))
}

/// Asks the engine about letters. Nothing is drawn for it.
struct Asks {
    /// A frame without any other face, and whether one was asked for in it.
    alone: Scene<()>,
    asked: Arc<AtomicBool>,
}
impl Default for Asks {
    fn default() -> Self {
        let asked = Arc::new(AtomicBool::new(false));
        let ask = asked.clone();
        let mut alone = Scene::default();
        alone.font_provider = Some(FontProvider::with_capacity(0, move |_| {
            ask.store(true, Ordering::Relaxed);
            None::<Typeface>
        }));
        Self { alone, asked }
    }
}
impl Asks {
    /// Whether the face draws this letter itself, if that can be told of one alone, and whether it is like others.
    fn takes(&self, kind: &Kind, ch: char) -> bool {
        let mut utf8 = [0; 4];
        let text = &*ch.encode_utf8(&mut utf8);
        let Kind::Named(face) = kind else {
            // There is one such face, and it has no letters unlike others.
            return (ch as usize) < UNNAMED && (!stands_alone(ch) || self.nobody(kind, text));
        };
        self.asked.store(false, Ordering::Relaxed);
        // The engine looks for another face as it does to draw the letter.
        let others = self.alone.font_provider.as_ref();
        let letter = face.outline(text, 1., Align::Start, &[], others);
        let own = !stands_alone(ch) || !self.asked.load(Ordering::Relaxed);
        let most = if ch.is_ascii() { PLAIN_LINES } else { LINES };
        own && is_like_others(&letter, most)
    }

    /// Whether the face draws all of the text itself.
    fn nobody(&self, kind: &Kind, text: &str) -> bool {
        self.asked.store(false, Ordering::Relaxed);
        let label = match kind {
            Kind::Unnamed { bold: true } => Label::new(text, 8., 0).bold(),
            Kind::Unnamed { bold: false } => Label::new(text, 8., 0),
            Kind::Named(face) => face.label(text, 8., 0),
        };
        // It looks for the same letters to measure it as to draw it.
        label.measure_in(&self.alone);
        !self.asked.load(Ordering::Relaxed)
    }
}

/// Which letters the face the engine was built with does not draw itself: a bit for each of those it is asked for. An
/// engine of another day may have been built with a face that has more of them, and as wide ones.
pub(super) fn lacking(bold: bool) -> Vec<u8> {
    let lacks: Arc<Vec<AtomicU8>> = Arc::new((0..UNNAMED / 8).map(|_| AtomicU8::new(0)).collect());
    let notes = lacks.clone();
    let mut alone = Scene::<()>::default();
    alone.font_provider = Some(FontProvider::with_capacity(0, move |ch| {
        if let Some(some) = notes.get(ch as usize / 8) {
            some.fetch_or(1 << (ch as usize % 8), Ordering::Relaxed);
        }
        None::<Typeface>
    }));
    // Each begins a line, where it joins nothing before it. No letter joins the control character after it, which is
    // there because the engine asks nobody about a line of the first 128 characters.
    let lines = (0..UNNAMED as u32).filter_map(char::from_u32);
    let text: String = lines.flat_map(|ch| [ch, '\u{85}', '\n']).collect();
    let label = Label::new(&text, 8., 0);
    if bold { label.bold() } else { label }.measure_in(&alone);
    lacks
        .iter()
        .map(|some| some.load(Ordering::Relaxed))
        .collect()
}

/// The identity of the face of a text; the engine counts those of files from two.
pub(super) fn identity(typeface: Option<&Resource>, bold: bool) -> usize {
    typeface.map_or(bold.into(), Resource::id)
}

/// Whether a letter of size one has no more lines than this, and no larger place than others.
fn is_like_others(letter: &Outline, most: usize) -> bool {
    let mut lines = 0;
    let mut ends = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    let mut put = |takes: usize, points: &[(f32, f32)]| {
        lines += takes;
        for (x, y) in points {
            let [l, t, r, b] = ends;
            ends = [l.min(*x), t.min(*y), r.max(*x), b.max(*y)];
        }
    };
    for line in letter.segments() {
        match *line {
            Segment::Move(x, y) | Segment::Line(x, y) => put(1, &[(x, y)]),
            Segment::Quad(a, b, x, y) => put(1, &[(a, b), (x, y)]),
            Segment::Cubic(a, b, c, d, x, y) => put(CUBIC, &[(a, b), (c, d), (x, y)]),
            Segment::Close => {}
        }
    }
    let [l, t, r, b] = ends;
    // What has no line has no place either.
    lines <= most && (lines == 0 || (r - l) * (b - t) <= PLACE)
}

/// What was found out about letters: for each 64 of them which were asked for, and which of those are taken. A page has
/// 4,096.
#[derive(Default)]
struct Letters(Vec<Option<Box<Page>>>);
type Page = [[u64; 2]; 64];
impl Letters {
    fn find(&self, ch: char) -> Option<bool> {
        let (page, row, bit) = place(ch);
        let [asked, taken] = self.0.get(page)?.as_ref()?[row];
        (asked & bit != 0).then_some(taken & bit != 0)
    }
    fn keep(&mut self, ch: char, takes: bool) {
        let (page, row, bit) = place(ch);
        if self.0.len() <= page {
            self.0.resize_with(page + 1, || None);
        }
        let [asked, taken] = &mut self.0[page].get_or_insert_with(|| Box::new([[0; 2]; 64]))[row];
        *asked |= bit;
        if takes {
            *taken |= bit;
        }
    }
}
fn place(ch: char) -> (usize, usize, u64) {
    let at = ch as usize;
    (at >> 12, at >> 6 & 63, 1 << (at & 63))
}

/// Whether a letter is drawn the same whatever stands beside it, as far as the choice of a face goes: no mark that
/// joins the one before it, no part of a syllable or of a flag, nothing that says how another is shown. A tab is looked
/// for in other faces only beside letters that are not plain.
fn stands_alone(ch: char) -> bool {
    matches!(ch,
        '\n' | ' '..='~' | '\u{a0}'..='\u{2ff}' | '\u{370}'..='\u{482}' | '\u{48a}'..='\u{52f}'
            | '\u{1e00}'..='\u{1fff}' | '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{205e}' | '\u{20a0}'..='\u{20bf}'
            | '\u{2100}'..='\u{2bff}' | '\u{3000}'..='\u{3029}' | '\u{3030}'..='\u{3098}' | '\u{309b}'..='\u{30ff}'
            | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{ff01}'..='\u{ff9d}' | '\u{ffe0}'..='\u{ffee}')
}

#[cfg(test)]
mod tests {
    use super::super::{spoiled::Dice, sum::mixed};
    use super::*;
    use xen::{Primitive, Raster, Rect};

    fn noto() -> Typeface {
        Typeface::embedded(ttf_noto_sans::REGULAR).unwrap()
    }

    /// Whether the renderer asks for another face to draw this text.
    fn asks_another(text: &str, typeface: Option<&Resource>, bold: bool) -> bool {
        let all = Rect::new(-1e6, -1e6, 1e8, 1e8);
        let Asks { mut alone, asked } = Asks::default();
        let provider = alone.font_provider.take();
        alone.reset(all);
        alone.font_provider = provider;
        alone.text.push_str(text);
        alone.primitives.push(Primitive::Text {
            x: 0.,
            y: 0.,
            size: 4.,
            bold,
            typeface: typeface.cloned(),
            ligatures: true,
            weight: 0,
            slant: 0.,
            range: 0..text.len(),
            color: 0,
            clip: all,
        });
        Raster::new().prepare(&alone, 1.);
        asked.load(Ordering::Relaxed)
    }

    /// A few letters beside each other: some that stand alone, and some that join, change or hide others.
    fn some(dice: &mut Dice) -> String {
        const SOME: [(u32, u32); 18] = [
            (0, 0x7f),
            (0x20, 0x7e),
            (0xa0, 0x24f),
            (0x300, 0x36f),
            (0x370, 0x52f),
            (0x5d0, 0x6ff),
            (0x900, 0x97f),
            (0x1100, 0x11ff),
            (0x1e00, 0x1fff),
            (0x200b, 0x206f),
            (0x20d0, 0x214f),
            (0x2190, 0x27bf),
            (0x4e00, 0x4e20),
            (0xa640, 0xa69f),
            (0xfe00, 0xfe0f),
            (0x1f1e6, 0x1f1ff),
            (0x1f3fb, 0x1f64f),
            (0xe0020, 0xe007f),
        ];
        let of = [dice.below(SOME.len()), dice.below(SOME.len())];
        let letters = (0..1 + dice.below(6)).filter_map(|_| {
            let (first, last) = SOME[of[dice.below(2)]];
            char::from_u32(first + dice.below((last - first) as usize + 1) as u32)
        });
        letters.collect()
    }

    /// The face with this number, as a text names it.
    fn named(own: &Own, at: usize) -> Option<Resource> {
        match &own.faces[at].kind {
            Kind::Named(face) => Some(Resource::from(face.clone())),
            Kind::Unnamed { .. } => None,
        }
    }

    #[test]
    fn a_text_crosses_as_one_if_the_renderer_asks_no_other_face_for_it() {
        let mut faces = Faces::new();
        faces.add(&noto());
        let mut own = Own::new(&faces, &faces.digests()).unwrap();
        let mut dice = Dice(39);
        let mut count = [0; 2];
        // A control character is asked for only beside a letter that is not plain.
        let control = (0..0xa0).filter_map(char::from_u32);
        let control = control.flat_map(|ch| [0, 1, 2].map(|face| (format!("é{ch}"), face)));
        for (text, face) in control.chain((0..6000).map(|turn| (some(&mut dice), turn % 3))) {
            let named = named(&own, face);
            let draws = own.draws(&text, named.as_ref(), face == 1);
            let asks = asks_another(&text, named.as_ref(), face == 1);
            // Of the engine's face only the first letters there are, are asked for.
            let known = named.is_some() || text.chars().all(|ch| (ch as usize) < UNNAMED);
            assert_eq!(draws, known && !asks, "{text:?} in face {face}");
            count[usize::from(draws)] += 1;
        }
        assert!(count.iter().all(|count| *count > 1000), "{count:?}");
    }

    #[test]
    fn all_of_a_text_is_asked_for_however_far_away_its_end_is() {
        let mut faces = Faces::new();
        faces.add(&noto());
        let mut own = Own::new(&faces, &faces.digests()).unwrap();
        for at in 0..own.faces.len() {
            let named = named(&own, at);
            let long = "a".repeat(400_000);
            assert!(own.draws(&long, named.as_ref(), at == 1));
            for end in ["\u{4e00}", "\u{1f600}"] {
                assert!(!own.draws(&(long.clone() + end), named.as_ref(), at == 1));
            }
        }
    }

    #[test]
    fn the_engines_face_is_known_by_every_letter_that_is_left_to_it() {
        let faces = Faces::new();
        let mut own = Own::new(&faces, &faces.digests()).unwrap();
        for bold in [false, true] {
            let lacks = lacking(bold);
            let mut count = 0;
            // The engine asks nobody about a line of the first 128 characters, not even for one that no face has.
            for ch in (0..0x11_0000).filter_map(char::from_u32) {
                let (at, bit) = (ch as usize / 8, 1 << (ch as usize % 8));
                let has = lacks.get(at).is_some_and(|some| some & bit == 0);
                let draws = own.draws(&format!("{ch}é"), None, bold);
                assert_eq!(draws, has, "{ch:?}");
                count += usize::from(draws);
            }
            assert!(count > 2000, "{count}");
        }
    }

    #[test]
    fn what_a_face_is_left_to_draw_stays_what_it_was() {
        // The other side asks the engine it was built with, and has to come to the same. If one of these numbers is
        // another now, and the face is not, `wire.rs` says what that is to those who ask as before.
        let mut faces = Faces::new();
        faces.add(&noto());
        let mut own = Own::new(&faces, &faces.digests()).unwrap();
        let alone = (0..0x3100).chain(0x1_f000..0x1_fb00);
        let alone = alone.filter_map(char::from_u32).map(String::from);
        let mut dice = Dice(43);
        let beside = (0..4000).map(|_| some(&mut dice));
        let texts: Vec<String> = alone.chain(beside).collect();
        let numbers = [0, 1, 2].map(|at| {
            let named = named(&own, at);
            let mut draws = |text: &String| own.draws(text, named.as_ref(), at == 1).into();
            mixed(&texts.iter().map(&mut draws).collect::<Vec<u8>>())
        });
        assert_eq!(
            numbers,
            [
                4177725304579122402,
                4177725304579122402,
                17115286432444027022
            ]
        );
    }

    #[test]
    fn a_letter_is_like_others_by_its_lines_and_by_its_place() {
        let one = |w, h| Outline::new().rect(Rect::new(-0.2, -0.7, w, h), 0.);
        assert!(is_like_others(&Outline::new(), 0));
        assert!(is_like_others(&one(0.6, 0.7), 100) && is_like_others(&one(1.2, 1.2), 100));
        // A dash is wide and a bar is high, and neither has many pixels.
        assert!(is_like_others(&one(3., 0.1), 100) && is_like_others(&one(0.1, 3.), 100));
        assert!(!is_like_others(&one(1.3, 1.2), 100) && !is_like_others(&one(9., 2.), 100));
        // What a curve is drawn with may lie further out than the curve.
        let bent = Outline::new().move_to(0., 0.).quad_to(9., 9., 1., 0.);
        assert!(!is_like_others(&bent, 100));
        let begun = || Outline::new().move_to(0., 0.);
        let lines = (0..19).fold(begun(), |all, _| all.line_to(0.5, 0.5));
        let bows = (0..19).fold(begun(), |all, _| all.quad_to(0., 0.5, 0.5, 0.5));
        let curves = (0..3).fold(begun(), |all, _| all.cubic_to(0., 0., 0.5, 0., 0.5, 0.5));
        for (letter, takes) in [(lines, 20), (bows, 20), (curves, 16)] {
            assert!(is_like_others(&letter, takes) && !is_like_others(&letter, takes - 1));
        }
    }

    #[test]
    fn a_plain_letter_may_have_fewer_lines_than_another() {
        // Medium shade is a chequered place, and every terminal has it.
        let shade = noto().outline("\u{2592}", 1., Align::Start, &[], None);
        assert!(!is_like_others(&shade, PLAIN_LINES) && is_like_others(&shade, LINES));
        assert!(Asks::default().takes(&Kind::Named(noto()), '\u{2592}'));
        let begun = || Outline::new().move_to(0., 0.);
        let lines = |count| (1..count).fold(begun(), |all, _| all.line_to(0.5, 0.5));
        for (most, takes) in [(PLAIN_LINES, 200), (LINES, 500)] {
            assert!(
                is_like_others(&lines(takes), most) && !is_like_others(&lines(takes + 1), most)
            );
        }
    }

    #[test]
    fn a_face_that_lacks_a_plain_letter_is_asked_for_each() {
        // A few pictures and hardly a letter: no such face is shared, and it lacks what others may lack too.
        const PICTURES: &[u8] = include_bytes!("../../../../draw/tests/fonts/pictures.ttf");
        let few = Kind::Named(Typeface::embedded(PICTURES).unwrap());
        assert!(is_plain(&Kind::Named(noto())) && !is_plain(&few));
        let mut own = Own {
            faces: vec![Face {
                id: 0,
                plain: is_plain(&few),
                kind: few,
                letters: Letters::default(),
            }],
            last: 0,
            asks: Asks::default(),
        };
        assert!(own.draws("", None, false) && !own.draws("plain", None, false));
        // Nor is a page taken for plain letters alone, if one of the faces has not all of them.
        assert!(!own.draws_all("plain"));
        let mut faces = Faces::default();
        faces.add(&noto());
        let own = Own::new(&faces, &faces.digests()).unwrap();
        assert!(own.draws_all("plain\n~") && !own.draws_all("plain é") && !own.draws_all("a\tb"));
    }

    #[test]
    fn what_was_found_out_about_a_letter_is_about_no_other() {
        let mut letters = Letters::default();
        let all = [
            '\0',
            '?',
            '@',
            'a',
            '\u{fff}',
            '\u{1000}',
            '\u{1f600}',
            '\u{10ffff}',
        ];
        for (at, ch) in all.into_iter().enumerate() {
            assert_eq!(letters.find(ch), None, "{ch:?}");
            letters.keep(ch, at % 2 == 0);
            for (at, ch) in all[..=at].iter().enumerate() {
                assert_eq!(letters.find(*ch), Some(at % 2 == 0), "{ch:?}");
            }
        }
    }
}
