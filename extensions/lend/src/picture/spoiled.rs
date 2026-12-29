//! What anybody could send, and what has to be true whatever it was.
//!
//! A case is a loan as the borrower sees it, written down: the messages it was sent. [`Player`] gives them to all that
//! reads what another application says, and panics if anything there does not hold what it promises. [`spoil`] makes
//! another case of one.
//!
//! The test goes through the loans in `tests/loans` and through spoiled ones. A few of these each time, and as many as
//! are asked for with
//! `XEN_LEND_CASES=20000000 cargo test --release -p xen-lend --lib whatever_is_sent -- --nocapture`.
//! `fuzz/` is for a fuzzer that sees which way a case takes.
//!
//! The first byte of a case says how it is gone through. Its parts follow, each a byte for what it is, a length in two
//! bytes and as many bytes. Any bytes are a case.
use super::{
    Borrowed, Faces, Frame, Lent, Next, Taken,
    tally::{self, sound},
};
use crate::{
    Digest, Limits,
    limits::Bound,
    wire::{
        self, Error, Picture, ToBorrower, ToLender,
        bytes::{Bytes, Put},
    },
};
use std::{
    borrow::Cow,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use xen::{
    Cursor, FontProvider, OutletView, Painting, Primitive, Raster, Rect, Scene, Transform, Typeface,
};

/// A message, sent as it is.
#[cfg(test)]
const MESSAGE: u8 = 0;
/// A picture up to its steps, which follow as parts of their own. The numbers it says about itself are made true, as
/// anybody can who means harm.
const PICTURE: u8 = 1;
/// A step of the picture before it.
const STEP: u8 = 2;

/// Physical pixels to a unit, as screens have them.
const SCALES: [f32; 4] = [1., 1.25, 1.5, 2.];

/// The scale of the borrower in the case that begins with this byte, once it changed so often.
fn scale(first: u8, turn: u8) -> f32 {
    SCALES[usize::from(first.wrapping_add(turn) & 3)]
}

/// How a view with so many units along each side is seen at this scale.
fn seen(side: f32, scale: f32) -> OutletView {
    let size = (side, side);
    OutletView::new(size, scale)
}

/// System units between the view and the ends of the frame it is shown in, across and down: whole pixels at every
/// scale. A view at the corner of a frame that has nothing else hides what it paints beside itself.
const BESIDE: (f32, f32) = (24., 12.);
/// What is painted there.
const GROUND: u32 = 0x35_7bc1;

type Part<'a> = (u8, Cow<'a, [u8]>);

fn parts(case: &[u8]) -> (u8, Vec<Part<'_>>) {
    let mut bytes = Bytes(case);
    let first = bytes.u8().unwrap_or(0);
    let mut parts = Vec::new();
    while let Ok(kind) = bytes.u8() {
        let len = usize::from(bytes.u16().unwrap_or(0)).min(bytes.0.len());
        let part = bytes.slice(len).unwrap_or_default();
        parts.push((kind % 3, Cow::Borrowed(part)));
    }
    (first, parts)
}

fn case(first: u8, parts: &[Part<'_>]) -> Vec<u8> {
    let mut out = vec![first];
    for (kind, bytes) in parts {
        let len = bytes.len().min(u16::MAX.into());
        out.u8(*kind);
        out.u16(len as u16);
        out.bytes(&bytes[..len]);
    }
    out
}

/// Limits a small case can reach.
fn few() -> Limits {
    Limits {
        message: 1 << 14,
        faces: 4,
        name: 16,
        label: 16,
        path: 32,
        files: 3,
        text: 32,
        paste: 64,
        pieces: 48,
        letters: 160,
        groups: 4,
        stops: 12,
        bodies: 8,
        runs: 64,
        regions: 10,
        picture: 256,
        pictures: 1024,
        images: 6,
        shared: 400,
        side: 512.,
        area: 1e6,
        far: 1e5,
        stretch: 100.,
        masks: 1 << 16,
        cover: 24,
        offers: 3,
    }
}

/// Goes through cases, and keeps from one to the next what takes time to make.
pub struct Player {
    faces: Faces,
    both: Vec<Digest>,
    scene: Scene<u8>,
    raster: Raster,
    /// What the renderer asks for a letter that the face of a text lacks, and whether it did.
    others: FontProvider,
    asked: Arc<AtomicBool>,
    /// What became of the messages of all cases, and how often.
    pub seen: Vec<(Result<Taken, Error>, u64)>,
}

impl Player {
    /// One for two applications that both have this face, besides the one the engine was built with.
    pub fn new(face: &Typeface) -> Self {
        let mut faces = Faces::new();
        faces.add(face);
        let asked = Arc::new(AtomicBool::new(false));
        let ask = asked.clone();
        Self {
            both: faces.both(&faces.digests()),
            faces,
            scene: Scene::default(),
            raster: Raster::new(),
            others: FontProvider::with_capacity(0, move |_| {
                ask.store(true, Ordering::Relaxed);
                None::<Typeface>
            }),
            asked,
            seen: Vec::new(),
        }
    }

    /// Goes through a case, and panics if anything that reads it does not hold what it promises.
    pub fn play(&mut self, case: &[u8]) {
        let few_things = case.first().is_none_or(|first| first & 4 == 0);
        let limits = if few_things { few() } else { Limits::default() };
        self.play_within(case, &limits);
    }

    fn play_within(&mut self, case: &[u8], limits: &Limits) {
        let (first, parts) = parts(case);
        let scale = scale(first, 0);
        // What the application that shows it enlarges its window by.
        let zoom = [1., 2., 1.25, 0.5][usize::from(first >> 6)];
        // Units along each side of the place there is for the view. Most of the time goes into drawing, so it is
        // small as a rule.
        let side = [96., 40., 24., 8.][usize::from(first >> 6)];
        let borrowed = |limits| Borrowed::new(limits, &self.faces, &self.both).unwrap();
        let mut loan = borrowed(limits.clone());
        // An application can lend what it borrowed.
        let mut on = (first & 8 != 0).then(|| {
            let limits = Limits::default();
            let mut lent = Lent::new(limits.clone(), &self.faces, &self.both).unwrap();
            let mut next = borrowed(limits);
            lent.look(seen(side, scale));
            next.look(seen(side, scale));
            (lent, next)
        });
        // And it can hold a picture for longer than a frame.
        let mut held = Vec::new();
        let (mut message, mut mended) = (Vec::new(), Vec::new());
        let mut parts = parts.into_iter().peekable();
        while let Some((kind, bytes)) = parts.next() {
            // The view is on one screen after the other while pictures of it are on their way: the next is for any.
            for scale in SCALES {
                loan.look(seen(side, scale));
            }
            message.clear();
            let mut fate = None;
            if kind == PICTURE {
                message.u8(wire::PICTURE);
                message.bytes(&bytes);
                message.u32(0);
                let steps = message.len();
                while let Some((_, step)) = parts.next_if(|(kind, _)| *kind == STEP) {
                    message.bytes(&step);
                }
                Picture::finish(&mut message, steps, 0, 0);
                if let Ok(ToBorrower::Picture(picture)) = ToBorrower::read(&message, limits) {
                    fate = Some(mend(&mut loan, picture, limits, &mut mended));
                    std::mem::swap(&mut message, &mut mended);
                }
            } else {
                message.bytes(&bytes);
            }
            let sent = send(&mut loan, &message, limits);
            assert!(fate.is_none_or(|fate| fate == sent), "{fate:?}, {sent:?}");
            self.count(sent);
            if sent != Ok(Taken::New) {
                continue;
            }
            let shown = loan.shown();
            let painting = shown.painting.clone();
            judge(&painting, limits);
            assert!(
                tally::fits(&painting, limits, seen(side, shown.scale), shown.masks),
                "it asks for more than it did"
            );
            if !shown.fits(limits, seen(side, scale)) {
                continue;
            }
            let home = self.draw(&painting, side, (scale, zoom));
            if let Some((lent, borrowed)) = &mut on
                && lend_on(lent, borrowed, &painting, first & 16 == 0)
            {
                let crossed = borrowed.shown().painting.clone();
                let there = self.draw(&crossed, side, (scale, zoom));
                // A picture that is shown smaller than it is, is made smaller on its way. And what takes long may be left
                // out. A run begins at a whole pixel once it crossed: for one that began between two, the place of the
                // view decides which of them it was before.
                let device = painting.zoom * scale;
                let between = |v: f32| {
                    let at = f64::from(v) * f64::from(device);
                    (at - at.floor() - 0.5).abs() < 1e-3 + at.abs() * 1e-6
                };
                let mut map = Transform::default();
                let differs = |(one, there): (&Primitive, &Primitive)| {
                    let nothing =
                        |one: &Primitive| matches!(one, Primitive::Quad { opacity: 0., .. });
                    let other = match one {
                        Primitive::Image { .. } | Primitive::Surface { .. } => true,
                        Primitive::Glyphs { x, y, .. } => {
                            let (x, y) = map.point((*x, *y));
                            between(x) || between(y)
                        }
                        Primitive::Transform(next) => {
                            map = *next;
                            false
                        }
                        _ => false,
                    };
                    other || nothing(there) && !nothing(one)
                };
                let mut pieces = painting.primitives.iter().zip(&crossed.primitives);
                let exact = !pieces.any(differs);
                let apart = home.iter().zip(&there).filter(|(a, b)| a != b).count();
                assert!(
                    !exact || apart == 0,
                    "{apart} pixels are others once it was lent on"
                );
            }
            if first & 32 != 0 {
                held.push(painting);
                if held.len() > 3 {
                    held.clear();
                }
            }
        }
    }

    /// Shows the picture in the middle of a frame, and gives the pixels of its place. None of the others may be another
    /// one than without it.
    fn draw(&mut self, painting: &Painting, side: f32, (scale, zoom): (f32, f32)) -> Vec<u32> {
        let (left, top) = BESIDE;
        let size = (side + 2. * left, side + 2. * top);
        let frame = Rect::new(0., 0., size.0 / zoom, size.1 / zoom);
        self.scene.reset(frame);
        self.scene.font_provider = Some(self.others.clone());
        self.scene.ui_scale = zoom;
        self.scene.quad(frame, 0., GROUND);
        let [x, y, across] = [left, top, side].map(|v| v / zoom);
        self.scene.paste(painting, Rect::new(x, y, across, across));
        // A screen reader makes a tree of these.
        for (at, region) in self.scene.described().iter().enumerate() {
            assert!(region.parent.is_none_or(|parent| parent < at));
        }
        let [width, height, left, top, side] =
            [size.0, size.1, left, top, side].map(|v| (v * scale) as usize);
        let mut pixels = vec![0; width * height];
        self.raster.prepare(&self.scene, scale * zoom);
        self.raster
            .software(&mut pixels, width as u32, height as u32);
        // It would be a face of the borrower's that nobody spoke of, and nothing of it was counted.
        assert!(
            !self.asked.load(Ordering::Relaxed),
            "a letter was looked for in another face than its own"
        );
        let mut view = Vec::with_capacity(side * side);
        for (y, row) in pixels.chunks_exact(width).enumerate() {
            let inside = if (top..top + side).contains(&y) {
                left..left + side
            } else {
                0..0
            };
            view.extend_from_slice(&row[inside.clone()]);
            let mut beside = row[..inside.start].iter().chain(&row[inside.end..]);
            assert!(
                beside.all(|pixel| *pixel == GROUND),
                "row {y} beside the view"
            );
        }
        view
    }

    fn count(&mut self, fate: Result<Taken, Error>) {
        let fate = fate.map_err(|error| match error {
            Error::Unknown(_) => Error::Unknown(0),
            other => other,
        });
        match self.seen.iter_mut().find(|(seen, _)| *seen == fate) {
            Some((_, count)) => *count += 1,
            None => self.seen.push((fate, 1)),
        }
    }
}

/// Writes the picture with the numbers it has to have, and says what has to become of it.
fn mend(
    loan: &mut Borrowed,
    mut picture: Picture<'_>,
    limits: &Limits,
    out: &mut Vec<u8>,
) -> Result<Taken, Error> {
    // After the last number there is, only a whole one can follow.
    let last = loan.shown().number;
    picture.base = if picture.base == 0 || last == u32::MAX {
        0
    } else {
        last
    };
    picture.number = picture.number.max(picture.base + 1);
    if picture.number == last {
        picture.number = last % u32::MAX + 1;
    }
    if !loan.takes(picture.scale) {
        picture.scale = SCALES[0];
    }
    let told = loan.told(&picture);
    (picture.count, picture.sum) = told.unwrap_or_default();
    out.clear();
    ToBorrower::Picture(picture).write(limits, out).unwrap();
    told.map(|_| Taken::New)
}

/// Gives a message to both readers, and to the borrower what its reader made of it.
fn send(loan: &mut Borrowed, message: &[u8], limits: &Limits) -> Result<Taken, Error> {
    let mut again = Vec::new();
    let to_lender = ToLender::read(message, limits);
    if let Ok(read) = &to_lender {
        read.write(limits, &mut again).unwrap();
        assert_eq!(ToLender::read(&again, limits).as_ref(), Ok(read));
    }
    let to_borrower = ToBorrower::read(message, limits);
    if let Ok(read) = &to_borrower {
        assert!(to_lender.is_err(), "it can go both ways");
        again.clear();
        read.write(limits, &mut again).unwrap();
        assert_eq!(ToBorrower::read(&again, limits).as_ref(), Ok(read));
    }
    let before = loan.state();
    let shown = loan.shown().painting.clone();
    let sent = to_borrower.and_then(|message| loan.take(&message));
    let after = loan.state();
    if matches!(sent, Ok(Taken::Other) | Err(_)) {
        assert_eq!(before, after, "{sent:?} and something is other than before");
    }
    let same = std::sync::Arc::ptr_eq(&shown, &loan.shown().painting);
    assert_eq!(same, sent != Ok(Taken::New));
    sent
}

/// What was taken can be drawn, and is not more than is allowed.
fn judge(painting: &Painting, limits: &Limits) {
    let mut open = 0usize;
    for (at, one) in painting.primitives.iter().enumerate() {
        assert!(sound(one, painting, limits), "piece {at} is not sound");
        match one {
            Primitive::LayerStart | Primitive::RoundedStart { .. } => open += 1,
            Primitive::LayerEnd { .. } => open = open.checked_sub(1).unwrap(),
            _ => {}
        }
        assert!(open <= limits.groups);
    }
    assert_eq!(open, 0);
    assert!(painting.primitives.len() <= limits.pieces);
    assert!(painting.text.len() <= limits.letters);
    assert!(painting.goo_shapes.len() <= limits.bodies);
    assert!(painting.gradient_stops.len() <= limits.stops);
    assert!(painting.regions.len() <= limits.regions);
    for (at, region) in painting.regions.iter().enumerate() {
        assert!(region.parent.is_none_or(|parent| parent < at));
        assert!(region.name.len() <= limits.label);
    }
}

/// What was taken from one application can be lent to the next, and is. Not if it takes longer to draw than a lender
/// lets its own take, or more masks for a finer screen.
fn lend_on(lent: &mut Lent, borrowed: &mut Borrowed, painting: &Painting, has: bool) -> bool {
    let limits = Limits::default();
    let frame = Frame {
        have: if has { borrowed.shown().number } else { 0 },
        answered: 0,
        caret: None,
        cursor: Cursor::Default,
        fallbacks: &[],
        provider: None,
    };
    let mut before = Vec::new();
    let next = lent.next(&mut painting.clone(), &frame, &mut |parts| {
        before.push(parts.concat());
    });
    let (Next::Picture(message) | Next::Same(message)) = match next {
        Err(Error::TooMuch(Bound::Cover | Bound::Masks)) => return false,
        next => next.unwrap(),
    };
    for message in &before {
        let message = ToBorrower::read(message, &limits).unwrap();
        assert_eq!(borrowed.take(&message), Ok(Taken::Held));
    }
    let message = ToBorrower::read(message, &limits).unwrap();
    borrowed.take(&message).unwrap();
    true
}

/// Numbers that look like any others and are the same each time.
pub struct Dice(pub u64);
impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ mixed >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ mixed >> 31
    }
    pub(super) fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }
    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
}

/// Another case made of `from`: parts of it taken away, repeated, exchanged, cut or lengthened, others of `other`
/// put between them, and numbers in them made huge, odd or slightly wrong.
pub fn spoil(from: &[u8], other: &[u8], dice: &mut Dice) -> Vec<u8> {
    let ((mut first, mut all), (_, others)) = (parts(from), parts(other));
    for _ in 0..1 + dice.below(4) {
        let (at, to) = (dice.below(all.len()), dice.below(all.len() + 1));
        match dice.below(14) {
            0 => first = dice.next() as u8,
            1 if !all.is_empty() => drop(all.remove(at)),
            2 if !all.is_empty() => all.insert(to, all[at].clone()),
            3 if to < all.len() => all.swap(at, to),
            4 | 5 if !others.is_empty() => {
                let from = dice.below(others.len());
                let some = (from + 1 + dice.below(4)).min(others.len());
                all.splice(to..to, others[from..some].iter().cloned());
            }
            _ if !all.is_empty() => bend(all[at].1.to_mut(), dice),
            _ => {}
        }
    }
    case(first, &all)
}

/// Does something to the bytes of a part.
fn bend(bytes: &mut Vec<u8>, dice: &mut Dice) {
    const HUGE: [u32; 16] = [
        0,
        1,
        2,
        3,
        0x7f,
        0xff,
        0x100,
        0xffff,
        0x1_0000,
        0x3fff_ffff,
        0x4000_0000,
        0x4000_0001,
        0x7fff_ffff,
        0x8000_0000,
        0xffff_fffe,
        0xffff_ffff,
    ];
    const ODD: [f32; 24] = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MAX,
        f32::MIN,
        f32::MIN_POSITIVE,
        1e-45,
        -0.,
        0.,
        0.5,
        1.,
        -1.,
        1e-4,
        1e-2,
        1e2,
        1e4,
        1e5,
        1e9,
        -1e9,
        1.001e9,
        4096.,
        16.,
        512.,
        89.999,
    ];
    /// Letters that change what the others need, or that a face does not have.
    const LETTERS: [&str; 16] = [
        "\t",
        "\r",
        "\u{1}",
        "\u{301}",
        "\u{200d}",
        "\u{fe0e}",
        "\u{fe0f}",
        "\u{20e3}",
        "\u{600}",
        "\u{fb01}",
        "\u{2764}",
        "\u{6f22}",
        "\u{1f600}",
        "\u{1f3fd}",
        "\u{1f1f7}",
        "\u{e0067}",
    ];
    let at = dice.below(bytes.len() + 1);
    let some = 1 + dice.below(8);
    let mut put = |new: &[u8]| {
        let there = bytes.iter_mut().skip(at);
        there.zip(new).for_each(|(old, new)| *old = *new);
    };
    match dice.below(11) {
        0 => bytes.truncate(at),
        1 => drop(bytes.splice(at..at, (0..some).map(|_| dice.next() as u8))),
        2 => drop(bytes.drain(at..(at + some).min(bytes.len()))),
        3 => put(&dice.one(&HUGE).to_le_bytes()),
        4 | 5 => put(&dice.one(&ODD).to_le_bytes()),
        6 => put(&[dice.next() as u8]),
        10 => put(dice.one(&LETTERS).as_bytes()),
        7 => {
            // A number near the one that is there.
            if let Some(old) = bytes.get(at..at + 4) {
                let old = f32::from_le_bytes([old[0], old[1], old[2], old[3]]);
                let new = old * dice.one(&[-1., 0.5, 2., 1.001, 100.]);
                bytes[at..at + 4].copy_from_slice(&new.to_le_bytes());
            }
        }
        8 if at < bytes.len() => {
            let by = dice.one(&[1, 2, 255, 254, 16, 128]);
            bytes[at] = bytes[at].wrapping_add(by);
        }
        _ if at < bytes.len() => bytes[at] ^= 1 << dice.below(8),
        _ => {}
    }
}

#[cfg(test)]
#[path = "../../tests/common/mod.rs"]
mod common;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        env, fs,
        panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
        path::{Path, PathBuf},
        time::{Duration, Instant},
    };

    fn player() -> Player {
        Player::new(common::named())
    }

    fn folder() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/loans")
    }

    /// The cases that are kept, with their names, always in the same order.
    fn kept() -> Vec<(String, Vec<u8>)> {
        let files = fs::read_dir(folder()).unwrap().map(|file| {
            let file = file.unwrap();
            let name = file.file_name().into_string().unwrap();
            (name, fs::read(file.path()).unwrap())
        });
        let mut files: Vec<_> = files.collect();
        files.sort();
        assert!(files.len() > 8);
        files
    }

    /// The steps of a picture: where it may end, one ends.
    fn steps<'a>(loan: &mut Borrowed, picture: &Picture<'a>) -> Vec<&'a [u8]> {
        let (all, mut from) = (picture.operations, 0);
        let mut steps = Vec::new();
        for to in 1..=all.len() {
            let some = Picture {
                operations: &all[..to],
                ..*picture
            };
            if matches!(loan.told(&some), Ok(_) | Err(Error::Groups)) {
                steps.push(&all[from..to]);
                from = to;
            }
        }
        assert_eq!(from, all.len());
        steps
    }

    /// Writes loans of random scenes down, for when more can cross than could:
    /// `cargo test -p xen-lend --lib write_loans_down -- --ignored`. The messages beside them are those of
    /// `tests/messages.rs`, the run between two pixels is what a longer test found, and the letters of other faces are
    /// in texts that have to be refused.
    #[test]
    #[ignore = "it writes files"]
    fn write_loans_down() {
        const SIDE: f32 = 96.;
        let player = player();
        for number in 0..32u8 {
            let mut dice = common::Dice(u32::from(number) * 7919 + 1);
            // All that is drawn of them is looked at.
            let mut first = number & 0b11_1011;
            let mut limits = few();
            if number % 2 == 1 {
                (first, limits) = (first | 4, Limits::default());
            }
            // Some do not both have the face with a name: what is written in it crosses as pixels.
            let both = &player.both[..if number % 4 == 3 { 2 } else { 3 }];
            let mut lent = Lent::new(limits.clone(), &player.faces, both).unwrap();
            let mut loan = Borrowed::new(limits.clone(), &player.faces, both).unwrap();
            let mut calls = common::anything(&mut dice, SIDE, 1);
            let mut all: Vec<Part<'static>> = Vec::new();
            for step in 0..5 {
                // Some are on another screen after two pictures, and again after two more.
                let scale = scale(first, if number % 5 == 2 { step / 2 } else { 0 });
                lent.look(seen(SIDE, scale));
                loan.look(seen(SIDE, scale));
                if step == number % 5 {
                    common::put_run(&mut dice, &mut calls, SIDE);
                }
                let scene = common::scene((SIDE, SIDE), |s, _| common::paint(s, &calls));
                common::change(&mut dice, &mut calls, SIDE);
                let frame = Frame {
                    have: loan.shown().number,
                    answered: step.into(),
                    caret: (step % 2 == 0).then_some(Rect::new(1., 2., 3., 4.)),
                    cursor: Cursor::Text,
                    fallbacks: &[],
                    provider: None,
                };
                let mut before = Vec::new();
                let next = lent.next(&mut common::kept(&scene), &frame, &mut |parts| {
                    before.push(parts.concat());
                });
                for message in before {
                    let read = ToBorrower::read(&message, &limits).unwrap();
                    loan.take(&read).unwrap();
                    all.push((MESSAGE, message.into()));
                }
                // One that is too much for the limits is not sent.
                let Ok(Next::Picture(message) | Next::Same(message)) = next else {
                    continue;
                };
                let read = ToBorrower::read(message, &limits).unwrap();
                match &read {
                    ToBorrower::Picture(picture) if step > 0 => {
                        let end = message.len() - 16 - picture.operations.len();
                        all.push((PICTURE, message[1..end].to_vec().into()));
                        let steps = steps(&mut loan, picture).into_iter();
                        all.extend(steps.map(|step| (STEP, step.to_vec().into())));
                    }
                    _ => all.push((MESSAGE, message.to_vec().into())),
                }
                loan.take(&read).unwrap();
            }
            fs::write(
                folder().join(format!("loan-{number:02}")),
                case(first, &all),
            )
            .unwrap();
        }
    }

    #[test]
    fn a_loan_that_was_written_down_once_is_taken_for_ever() {
        let kept = kept();
        let mut player = player();
        for (name, case) in &kept {
            player.seen.clear();
            player.play(case);
            if name.starts_with("loan") {
                assert!(
                    player.seen.iter().all(|(sent, _)| sent.is_ok()),
                    "{name}: {:?}",
                    player.seen
                );
            }
        }
    }

    #[test]
    fn whoever_allows_next_to_nothing_or_everything_is_shown_no_more_than_that() {
        let kept = kept();
        let mut next = kept.iter().cycle();
        let (mut player, mut dice) = (player(), Dice(7));
        for most in [0, 1, 2, u64::MAX] {
            for number in common::LIMITS {
                let hello = common::hello([number].into_iter(), most);
                let hello = ToLender::read(&hello, &Limits::default());
                let Ok(ToLender::Hello { limits, .. }) = hello else {
                    panic!("limit {number} is {most}: {hello:?}");
                };
                // What was sent to somebody who allows what everybody does, as it was and spoiled.
                for (_, case) in next.by_ref().take(3) {
                    player.play_within(case, &limits);
                    let spoiled = spoil(case, case, &mut dice);
                    player.play_within(&spoiled, &limits);
                }
            }
        }
        let count = |what: Result<Taken, Error>| {
            let mut seen = player.seen.iter();
            seen.find(|(seen, _)| *seen == what).map_or(0, |one| one.1)
        };
        // Some of it is too much for them, and most is not.
        assert!(count(Ok(Taken::New)) > 300, "{:?}", player.seen);
        for bound in [Bound::Pieces, Bound::Letters, Bound::Groups, Bound::Cover] {
            assert!(count(Err(Error::TooMuch(bound))) > 0, "{:?}", player.seen);
        }
    }

    #[test]
    fn whatever_is_sent_is_refused_whole_or_can_be_shown() {
        const JOBS: u64 = 4;
        let asked = env::var("XEN_LEND_CASES").map(|cases| cases.parse().unwrap());
        let each: u64 = asked.unwrap_or(1_000) / JOBS;
        let kept = kept();
        let job = |job: u64| {
            let mut dice = Dice(job << 32);
            let (mut player, mut slowest) = (player(), Duration::ZERO);
            for number in 0..each {
                let mut one = || &kept[dice.below(kept.len())].1;
                let (from, other) = (one(), one());
                let case = spoil(from, other, &mut dice);
                let start = Instant::now();
                let played = catch_unwind(AssertUnwindSafe(|| player.play(&case)));
                slowest = slowest.max(start.elapsed());
                if let Err(panic) = played {
                    let file = env::temp_dir().join(format!("xen-lend-{job}-{number}"));
                    fs::write(&file, &case).unwrap();
                    eprintln!("the case is in {}", file.display());
                    resume_unwind(panic);
                }
            }
            (player.seen, slowest)
        };
        let done: Vec<_> = std::thread::scope(|scope| {
            let jobs = [0, 1, 2, 3].map(|number| scope.spawn(move || job(number)));
            jobs.map(|job| job.join().unwrap()).into()
        });
        let mut all: Vec<(Result<Taken, Error>, u64)> = Vec::new();
        for (sent, count) in done.iter().flat_map(|(seen, _)| seen) {
            match all.iter_mut().find(|(seen, _)| seen == sent) {
                Some((_, all)) => *all += count,
                None => all.push((*sent, *count)),
            }
        }
        all.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        for (sent, count) in &all {
            println!("{count:>12} {sent:?}");
        }
        let slowest = done.iter().map(|(_, slowest)| slowest).max().unwrap();
        println!("{} cases, the slowest took {slowest:?}", each * JOBS);
        // The most this process ever asked for, and the most it ever held.
        let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
        let of_memory = |line: &&str| line.starts_with("VmPeak") || line.starts_with("VmHWM");
        status
            .lines()
            .filter(of_memory)
            .for_each(|line| println!("{line}"));
        let count = |what| {
            all.iter()
                .find(|(sent, _)| *sent == what)
                .map_or(0, |(_, count)| *count)
        };
        // It is no proof if nothing comes through.
        assert!(count(Ok(Taken::New)) > each, "{all:?}");
    }
}
