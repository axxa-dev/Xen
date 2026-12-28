//! The borrower's side: the last whole picture, and what the next one is made with.
use super::{
    faces::Faces,
    images::{self, SMALL},
    own::Own,
    scales::Scales,
    sum::{Keyed, mixed, sum},
    tally::{self, Behind, Tally, sound},
};
use crate::{
    Digest,
    limits::{Bound, Limits},
    wire::{
        self, Error, ToBorrower,
        bytes::Bytes,
        paint::{self, Known, Pixels, Run, Shared},
    },
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use xen::{Cursor, Mask, OutletView, Painting, Picture, Primitive, Rect, Surface};

/// A picture of a view as the borrower shows it: always a whole one.
#[derive(Clone)]
pub struct Shown {
    /// The paint, for [`Scene::paste`](xen::Scene::paste). Keep a clone of it for as long as a frame needs it, and no
    /// longer: the pictures after it are made in the memory nobody holds any more.
    pub painting: Arc<Painting>,
    /// The number of the picture.
    pub number: u32,
    /// The number of the last [`Did`](wire::ToLender::Did) it took account of, zero for none.
    pub answered: u32,
    /// Where text is written, in system logical units from the corner of the view.
    pub caret: Option<Rect>,
    /// The shape of the pointer over the view.
    pub cursor: Cursor,
    /// The borrower's physical pixels to a system logical unit it was made for.
    pub scale: f32,
    /// Bytes of the masks that crossed for it and for those before it, since the last whole one.
    pub(super) masks: usize,
}

impl Shown {
    /// Whether it may be drawn in a view that is seen like this, by the borrower's own `limits`. What goes by pixels was
    /// counted at the scale it was made for. A view grows or goes to another screen, and a lender that means no good
    /// never sends the picture for that: ask this where the scale is another, and show nothing if it may not.
    pub fn fits(&self, limits: &Limits, view: OutletView) -> bool {
        view.scale == self.scale || tally::fits(&self.painting, limits, view, self.masks)
    }
}

/// What became of a message that was given to [`Borrowed::take`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// There is another picture to show.
    New,
    /// It belongs to the pictures and changes nothing that is seen.
    Held,
    /// It is about something else, and nothing was done with it.
    Other,
}

/// Makes the pictures of one view from what one lender sends. Keep it as long as the loan.
///
/// A picture is taken whole or not at all. Whatever a message says, the picture that is there stays until another one
/// is complete, was found sound to its last number and is the one the lender says it is.
pub struct Borrowed {
    limits: Limits,
    faces: Vec<Shared>,
    own: Own,
    scales: Scales,
    shown: Shown,
    now: Whole,
    sum: u64,
    /// Pictures that were shown before, whose memory the next one is made in. The application may still hold one.
    spare: Vec<Whole>,
    images: HashMap<u64, Image, Keyed>,
    /// Pixels of all of them, and of those that share a texture.
    pixels: usize,
    shared: usize,
    /// The pictures the paint that is shown has, once it was asked for them.
    in_use: Option<HashSet<usize>>,
    defined: Defined,
}

/// What the pictures since the last whole one brought and later ones speak of, each by its place here.
#[derive(Default)]
struct Defined {
    masks: Vec<Mask>,
    /// Bytes of all of them.
    bytes: usize,
    runs: Vec<Run>,
    /// What all of them count against [`Limits::runs`].
    letters: usize,
}
impl Defined {
    /// How much there is.
    fn mark(&self) -> [usize; 4] {
        [self.masks.len(), self.bytes, self.runs.len(), self.letters]
    }
    /// Takes away what came since there was so much.
    fn back(&mut self, [masks, bytes, runs, letters]: [usize; 4]) {
        self.masks.truncate(masks);
        self.runs.truncate(runs);
        (self.bytes, self.letters) = (bytes, letters);
    }
}

struct Image {
    digest: Digest,
    pixels: Pixels,
    /// How many.
    count: usize,
}

/// A paint, and what is known of its pieces and regions.
#[derive(Default)]
struct Whole {
    painting: Arc<Painting>,
    pieces: Vec<Piece>,
    regions: Vec<u64>,
}
/// What is known of a primitive.
#[derive(Clone, Copy)]
struct Piece {
    /// The number of its bytes.
    hash: u64,
    behind: Behind,
}

impl Borrowed {
    /// A view of which nothing came yet. `both` are the faces the lender said both have; an error says that `faces`
    /// has not all of them, so it did not tell the truth.
    pub fn new(limits: Limits, faces: &Faces, both: &[Digest]) -> Result<Self, Error> {
        let own = Own::new(faces, both)?;
        let faces = faces.shared(both)?;
        let now = Whole::default();
        Ok(Self {
            limits: limits.countable(),
            faces,
            own,
            scales: Scales::default(),
            shown: Shown {
                painting: now.painting.clone(),
                number: 0,
                answered: 0,
                caret: None,
                cursor: Cursor::Default,
                scale: 1.,
                masks: 0,
            },
            now,
            sum: 0,
            spare: Vec::new(),
            images: HashMap::default(),
            pixels: 0,
            shared: 0,
            in_use: None,
            defined: Defined::default(),
        })
    }

    /// Notes that the lender is told that the view is seen like this, with a [`Look`](wire::ToLender::Look), before it
    /// can make a picture for it. Until it was told of any, the scale is one and the view has no size.
    ///
    /// A picture is taken if it is for the scale the lender was told last when the one before it came, or for one it
    /// was told since. Masks, and everything else that goes by pixels, are counted at that one, and for the largest
    /// place the view had there: a picture that says it is larger gets no more for it.
    pub fn look(&mut self, view: OutletView) {
        self.scales.tell(view);
    }

    /// The same for all of them at once, for whoever notes them elsewhere.
    pub(crate) fn expects(&mut self, scales: &Scales) {
        self.scales.follow(scales);
    }

    /// The picture there is. Before the first its number is zero and its paint is empty.
    pub fn shown(&self) -> &Shown {
        &self.shown
    }

    /// Takes what the lender sent, if it is about the pictures. Give it every message, in the order they came.
    ///
    /// After an error the picture that was there is there as it was. [`Error::Base`] says that the message is a
    /// difference from another picture: ask for the whole one, with a `have` of zero. Every other error is about a
    /// message no lender sends, and ends the loan.
    pub fn take(&mut self, message: &ToBorrower<'_>) -> Result<Taken, Error> {
        match message {
            ToBorrower::Picture(picture) => self.picture(picture).map(|()| Taken::New),
            ToBorrower::Same {
                number,
                answered,
                sum,
            } => self.same(*number, *answered, *sum).map(|()| Taken::Held),
            ToBorrower::Image {
                digest,
                width,
                height,
                multiplied,
                pixels,
            } => {
                let taken = self.image(*digest, (*width, *height), pixels, *multiplied);
                taken.map(|()| Taken::Held)
            }
            ToBorrower::Forget(digest) => self.forget(*digest).map(|()| Taken::Held),
            _ => Ok(Taken::Other),
        }
    }

    fn image(
        &mut self,
        digest: Digest,
        (width, height): (u32, u32),
        pixels: &[u8],
        multiplied: bool,
    ) -> Result<(), Error> {
        if self.images.contains_key(&digest.short()) {
            return Err(Error::Turn);
        }
        let count = pixels.len() / 4;
        if self.images.len() >= self.limits.images {
            return Err(Error::TooMuch(Bound::Images));
        }
        if count > self.limits.picture {
            return Err(Error::TooMuch(Bound::Picture));
        }
        if self.pixels + count > self.limits.pictures {
            return Err(Error::TooMuch(Bound::Pictures));
        }
        // One that is multiplied has a texture of its own, as at home, and so have a large one whose colours need not be
        // multiplied for that and every one there is no room for in the texture the others share.
        let alone = count as u64 > SMALL && images::opaque(pixels);
        let pixels = if multiplied {
            Surface::new(width, height, pixels.to_vec()).map(Pixels::Alone)
        } else if alone || self.shared + count > self.limits.shared {
            Surface::new(width, height, images::multiplied(pixels)).map(Pixels::Alone)
        } else {
            Picture::rgba(width, height, pixels).map(Pixels::Shared)
        };
        let pixels = pixels.ok_or(Error::Number)?;
        self.pixels += count;
        if let Pixels::Shared(_) = pixels {
            self.shared += count;
        }
        let image = Image {
            digest,
            pixels,
            count,
        };
        self.images.insert(digest.short(), image);
        Ok(())
    }

    /// Lets go of pixels. Those of a picture that is shown cannot be taken back: they would be there and not be
    /// counted.
    fn forget(&mut self, digest: Digest) -> Result<(), Error> {
        let known = self.images.get(&digest.short());
        let image = known
            .filter(|image| image.digest == digest)
            .ok_or(Error::Missing)?;
        let painting = &self.now.painting;
        let in_use = self.in_use.get_or_insert_with(|| {
            let images = painting.primitives.iter().filter_map(|one| match one {
                Primitive::Image { image, .. } => Some(image.resource().id()),
                Primitive::Surface { surface, .. } => Some(surface.id()),
                _ => None,
            });
            images.collect()
        });
        let (id, shared) = match &image.pixels {
            Pixels::Shared(picture) => (picture.resource().id(), image.count),
            Pixels::Alone(surface) => (surface.id(), 0),
        };
        if in_use.contains(&id) {
            return Err(Error::Turn);
        }
        self.pixels -= image.count;
        self.shared -= shared;
        self.images.remove(&digest.short());
        // What was shown before may have it still.
        for spare in &mut self.spare {
            if let Some(painting) = Arc::get_mut(&mut spare.painting) {
                painting.primitives.clear();
            }
        }
        Ok(())
    }

    /// Checks that the picture there is, is the one the lender has.
    fn same(&mut self, number: u32, answered: u32, sum: u64) -> Result<(), Error> {
        if number != self.shown.number {
            return Err(Error::Base);
        }
        if sum != self.sum {
            return Err(Error::Sum);
        }
        self.shown.answered = answered;
        Ok(())
    }

    /// Makes the next picture, or leaves everything as it is.
    fn picture(&mut self, picture: &wire::Picture<'_>) -> Result<(), Error> {
        // Whoever shows it keeps what it finds out about it by its number.
        if picture.number == self.shown.number {
            return Err(Error::Turn);
        }
        if picture.base != 0 && picture.base != self.shown.number {
            return Err(Error::Base);
        }
        let at = (self.spare.iter_mut())
            .position(|spare| Arc::get_mut(&mut spare.painting).is_some())
            .map(|at| self.spare.swap_remove(at));
        let mut next = at.unwrap_or_default();
        // A whole picture begins with nothing. What there was is kept until it is made.
        let old = (picture.base == 0).then(|| std::mem::take(&mut self.defined));
        let mark = self.defined.mark();
        let told = (picture.count, picture.sum);
        let made = self.make(picture, &mut next);
        match made.and_then(|made| (made == told).then_some(()).ok_or(Error::Sum)) {
            Ok(()) => {
                std::mem::swap(&mut self.now, &mut next);
                self.shown = Shown {
                    painting: self.now.painting.clone(),
                    number: picture.number,
                    answered: picture.answered,
                    caret: picture.caret,
                    cursor: picture.cursor,
                    scale: picture.scale,
                    masks: self.defined.bytes,
                };
                self.sum = picture.sum;
                self.scales.made();
                self.in_use = None;
            }
            Err(error) => {
                self.undo(old, mark);
                self.put_by(next);
                return Err(error);
            }
        }
        self.put_by(next);
        Ok(())
    }

    /// Takes back what a picture brought that is not taken.
    fn undo(&mut self, old: Option<Defined>, mark: [usize; 4]) {
        match old {
            Some(old) => self.defined = old,
            None => self.defined.back(mark),
        }
    }

    /// Two are enough: one is shown while the next is made.
    fn put_by(&mut self, whole: Whole) {
        self.spare.push(whole);
        if self.spare.len() > 2 {
            self.spare.remove(0);
        }
    }

    /// Makes a picture in `next`, and says how many pieces and regions it has and what they sum up to.
    fn make(&mut self, picture: &wire::Picture<'_>, next: &mut Whole) -> Result<(u32, u64), Error> {
        let place = self.scales.largest(picture.scale).ok_or(Error::Number)?;
        let Self {
            limits,
            faces,
            own,
            now,
            images,
            defined,
            ..
        } = self;
        let limits = &*limits;
        let nothing = Whole::default();
        let base = if picture.base == 0 { &nothing } else { &*now };
        next.pieces.clear();
        next.regions.clear();
        let Some(painting) = Arc::get_mut(&mut next.painting) else {
            return Err(Error::Missing);
        };
        painting.primitives.clear();
        painting.text.clear();
        painting.goo_shapes.clear();
        painting.gradient_stops.clear();
        painting.size = picture.size;
        painting.zoom = picture.zoom;

        let mut tally = Tally::new(limits, picture.size, picture.zoom, picture.scale, place);
        tally.hold(defined.bytes)?;
        let picture_of = |name: u64| images.get(&name).map(|image| &image.pixels);
        // The regions of the paint before this one are written over, for the memory of their names.
        let mut regions = 0;
        let mut brought = Vec::new();
        // The places of the texts that the picture before did not have.
        let mut texts = Vec::new();
        let mut bytes = Bytes(picture.operations);
        while !bytes.is_empty() {
            let from = bytes.0;
            // The number of the bytes of the step, once it is read.
            let number = |rest: Bytes<'_>| mixed(&from[..from.len() - rest.0.len()]);
            match bytes.u8()? {
                paint::KEEP => {
                    let places = paint::keep(&mut bytes, base.pieces.len())?;
                    keep(base, places, &mut next.pieces, painting, &mut tally, limits)?;
                }
                paint::KEEP_REGIONS => {
                    let places = paint::keep(&mut bytes, base.regions.len())?;
                    if regions + places.len() > limits.regions {
                        return Err(Error::TooMuch(Bound::Regions));
                    }
                    next.regions
                        .extend_from_slice(&base.regions[places.clone()]);
                    for old in places {
                        let one = &base.painting.regions[old];
                        let parent = paint::around(paint::back(one, old), regions)?;
                        let told = xen::Region {
                            parent,
                            name: String::new(),
                            ..*one
                        };
                        put_region(painting, regions, told, &one.name);
                        regions += 1;
                    }
                }
                paint::MASK => {
                    let mask = paint::mask(&mut bytes, defined.masks.len(), tally.room() as usize)?;
                    defined.bytes += mask.resource().bytes().len();
                    tally.hold(defined.bytes)?;
                    defined.masks.push(mask);
                    brought.push(number(bytes));
                }
                paint::RUN => {
                    let left = limits.runs.saturating_sub(defined.letters);
                    let run = paint::run(&mut bytes, &defined.masks, left)?;
                    defined.letters += Run::weight(run.glyphs.masks().len());
                    defined.runs.push(run);
                    brought.push(number(bytes));
                }
                paint::REGION => {
                    if regions >= limits.regions {
                        return Err(Error::TooMuch(Bound::Regions));
                    }
                    let (one, name) = paint::region(&mut bytes, regions, limits)?;
                    put_region(painting, regions, one, name);
                    next.regions.push(number(bytes));
                    regions += 1;
                }
                step => {
                    let known = Known {
                        faces,
                        picture: &picture_of,
                        runs: &defined.runs,
                    };
                    let (one, behind) = paint::piece(step, &mut bytes, &known, limits, painting)?;
                    if !sound(&one, painting, limits) {
                        return Err(Error::Number);
                    }
                    if let Primitive::Text { .. } = one {
                        texts.push(painting.primitives.len());
                    }
                    tally.step(&one)?;
                    tally.weigh(&one, behind, painting)?;
                    painting.primitives.push(one);
                    next.pieces.push(Piece {
                        hash: number(bytes),
                        behind,
                    });
                }
            }
        }
        painting.regions.truncate(regions);
        tally.end()?;
        if !own.draws_all(&painting.text) {
            for at in texts {
                if let Some(Primitive::Text {
                    typeface,
                    bold,
                    range,
                    ..
                }) = painting.primitives.get(at)
                {
                    // The lender asks the same, and sends the masks of what it is not so for.
                    let text = painting.text.get(range.clone()).unwrap_or_default();
                    if !own.draws(text, typeface.as_ref(), *bold) {
                        return Err(Error::Missing);
                    }
                }
            }
        }
        let count = next.pieces.len() + next.regions.len();
        let pieces = next.pieces.iter().map(|piece| piece.hash);
        Ok((count as u32, sum(pieces, &next.regions, &brought)))
    }
}

/// What the tests ask besides.
#[cfg(any(test, fuzzing))]
impl Borrowed {
    /// What a picture would have to say of itself, for one that was made up or spoiled.
    pub(crate) fn told(&mut self, picture: &wire::Picture<'_>) -> Result<(u32, u64), Error> {
        let old = (picture.base == 0).then(|| std::mem::take(&mut self.defined));
        let mark = self.defined.mark();
        let made = self.make(picture, &mut Whole::default());
        self.undo(old, mark);
        made
    }

    /// Whether the next picture can be for this scale.
    pub(crate) fn takes(&self, scale: f32) -> bool {
        self.scales.largest(scale).is_some()
    }

    /// What a message that is refused leaves as it is. What is counted here is counted anew first: it has to be as
    /// much as there is.
    pub(crate) fn state(&self) -> impl PartialEq + std::fmt::Debug + use<> {
        let Self {
            defined, images, ..
        } = self;
        let shared = |image: &&Image| matches!(image.pixels, Pixels::Shared(_));
        let pixels = images.values().map(|image| image.count).sum::<usize>();
        let small = images.values().filter(shared);
        let small = small.map(|image| image.count).sum::<usize>();
        assert_eq!((pixels, small), (self.pixels, self.shared));
        let bytes = defined.masks.iter();
        let bytes = bytes.map(|mask| mask.resource().bytes().len()).sum();
        let letters = defined.runs.iter();
        let letters = letters.map(|run| Run::weight(run.glyphs.masks().len()));
        assert_eq!((defined.bytes, defined.letters), (bytes, letters.sum()));
        let limits = &self.limits;
        assert!(
            pixels <= limits.pictures && small <= limits.shared && images.len() <= limits.images
        );
        // Two for each pixel of the largest view there is.
        assert!(defined.bytes <= limits.masks.saturating_add(2 * 3840 * 2160));
        assert!(defined.letters <= limits.runs);
        assert!(self.spare.len() <= 2);
        let shown = &self.shown;
        let picture = (Arc::as_ptr(&shown.painting), self.sum);
        let told = (shown.number, shown.answered, shown.cursor);
        (picture, told, defined.mark(), pixels, small, images.len())
    }
}

/// Puts pieces of the picture there is at the end of the next.
fn keep(
    base: &Whole,
    places: std::ops::Range<usize>,
    pieces: &mut Vec<Piece>,
    painting: &mut Painting,
    tally: &mut Tally<'_>,
    limits: &Limits,
) -> Result<(), Error> {
    let old = &*base.painting;
    let kept = &base.pieces[places.clone()];
    // As many as there may be, whatever is asked for: what is too much is found below.
    let room = kept.len().min(limits.pieces);
    pieces.reserve(room);
    painting.primitives.reserve(room);
    for (piece, one) in kept.iter().zip(&old.primitives[places]) {
        let mut one = one.clone();
        match &mut one {
            Primitive::Text { range, .. } => {
                let text = old.text.get(range.clone()).unwrap_or_default();
                let start = painting.text.len();
                if start + text.len() > limits.letters {
                    return Err(Error::TooMuch(Bound::Letters));
                }
                painting.text.push_str(text);
                *range = start..painting.text.len();
            }
            Primitive::Goo { range, .. } => {
                let bodies = old.goo_shapes.get(range.clone()).unwrap_or_default();
                let start = painting.goo_shapes.len();
                painting.goo_shapes.extend_from_slice(bodies);
                *range = start..painting.goo_shapes.len();
            }
            Primitive::Gradient { stops, .. } => {
                let ramp = old.gradient_stops.get(stops.clone()).unwrap_or_default();
                let start = painting.gradient_stops.len();
                painting.gradient_stops.extend_from_slice(ramp);
                *stops = start..painting.gradient_stops.len();
            }
            _ => {}
        }
        // It was found sound. Whether it may stand here, and what it takes, is another question.
        tally.step(&one)?;
        tally.weigh(&one, piece.behind, painting)?;
        painting.primitives.push(one);
        pieces.push(*piece);
    }
    Ok(())
}

/// Puts a region where one of an older picture was, whose name has room for the new one.
fn put_region(painting: &mut Painting, at: usize, one: xen::Region, name: &str) {
    let mut room = match painting.regions.get_mut(at) {
        Some(old) => std::mem::take(&mut old.name),
        None => String::new(),
    };
    room.clear();
    room.push_str(name);
    let one = xen::Region { name: room, ..one };
    match painting.regions.get_mut(at) {
        Some(old) => *old = one,
        None => painting.regions.push(one),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::bytes::Put;
    use xen::{Radii, Region, Role, Transform, Typeface, Value};

    const SEEN: Rect = Rect::new(0., 0., 10., 10.);

    /// The steps of a picture, one after the other.
    #[derive(Clone, Default)]
    struct Steps(Vec<u8>);
    impl Steps {
        fn new() -> Self {
            Self::default()
        }
        fn piece(mut self, one: &Primitive) -> Self {
            paint::put_piece(one, &Painting::default(), 0, &mut self.0);
            self
        }
        fn quads(self, count: usize) -> Self {
            (0..count).fold(self, |all, at| all.piece(&quad(at as f32)))
        }
        fn text(self, text: &str, face: u64) -> Self {
            self.written(text, face, (1., 0.))
        }
        fn written(mut self, text: &str, face: u64, (size, slant): (f32, f32)) -> Self {
            let one = Primitive::Text {
                x: 0.,
                y: 0.,
                size,
                bold: false,
                typeface: None,
                ligatures: true,
                weight: 0,
                slant,
                range: 0..text.len(),
                color: 0,
                clip: SEEN,
            };
            let painting = Painting {
                text: text.into(),
                ..Painting::default()
            };
            paint::put_piece(&one, &painting, face, &mut self.0);
            self
        }
        fn image(self, digest: Digest) -> Self {
            self.image_in(digest, SEEN)
        }
        /// The picture in this place, and nothing of it seen but what is at the corner of the view.
        fn image_in(mut self, digest: Digest, rect: Rect) -> Self {
            let one = Primitive::Image {
                rect,
                clip: SEEN,
                image: Picture::rgba(1, 1, [0; 4]).unwrap(),
            };
            paint::put_piece(&one, &Painting::default(), digest.short(), &mut self.0);
            self
        }
        fn keep(mut self, from: usize, count: usize) -> Self {
            paint::put_keep(paint::KEEP, from, count, &mut self.0);
            self
        }
        fn mask(mut self, width: u32, height: u32) -> Self {
            let pixels = vec![255; (width * height) as usize];
            paint::put_mask((width, height), false, &pixels, &mut self.0);
            self
        }
        /// A run of so many letters, all with this mask.
        fn run(mut self, mask: u16, letters: usize) -> Self {
            paint::put_run((0..letters).map(|_| (mask, 0, 0)), &mut self.0);
            self
        }
        fn glyphs(mut self, run: u32) -> Self {
            paint::put_glyphs(run, (0., 0.), 0, SEEN, &mut self.0);
            self
        }
        fn region(mut self, name: &str) -> Self {
            let one = Region {
                role: Role::Group,
                bounds: SEEN,
                value: Value::None,
                parent: None,
                blocked: false,
                name: name.into(),
            };
            paint::put_region(&one, 0, usize::MAX, &mut self.0);
            self
        }
    }

    fn quad(at: f32) -> Primitive {
        Primitive::Quad {
            rect: Rect::new(at, 0., 1., 1.),
            radii: Radii([0.; 4]),
            color: 1,
            opacity: 1.,
            clip: SEEN,
        }
    }

    struct Side {
        borrowed: Borrowed,
    }
    impl Side {
        fn new(limits: Limits) -> Self {
            Self::with(limits, &Faces::default())
        }
        /// One whose lender has the same faces.
        fn with(limits: Limits, faces: &Faces) -> Self {
            Self {
                borrowed: Borrowed::new(limits, faces, &faces.digests()).unwrap(),
            }
        }
        fn picture<'a>(&self, whole: bool, steps: &'a Steps) -> wire::Picture<'a> {
            let number = self.borrowed.shown().number;
            wire::Picture {
                number: number + 1,
                base: if whole { 0 } else { number },
                answered: 0,
                size: (10., 10.),
                zoom: 1.,
                scale: 1.,
                caret: None,
                cursor: Cursor::Default,
                operations: &steps.0,
                count: 0,
                sum: 0,
            }
        }
        /// Gives the borrower a picture of these steps that says the truth about itself.
        fn take(&mut self, whole: bool, steps: &Steps) -> Result<Taken, Error> {
            let mut picture = self.picture(whole, steps);
            (picture.count, picture.sum) = self.borrowed.told(&picture)?;
            self.borrowed.take(&ToBorrower::Picture(picture))
        }
        /// Gives it one that is refused, and looks whether everything is as it was.
        fn refuses(&mut self, whole: bool, steps: &Steps, error: Error) {
            let before = self.borrowed.shown().clone();
            let marks = self.borrowed.defined.mark();
            let picture = self.picture(whole, steps);
            let message = ToBorrower::Picture(picture);
            assert_eq!(self.borrowed.take(&message), Err(error));
            let after = self.borrowed.shown();
            assert!(Arc::ptr_eq(&before.painting, &after.painting), "{error:?}");
            assert_eq!(before.number, after.number);
            assert_eq!(marks, self.borrowed.defined.mark(), "{error:?}");
        }
        fn image(&mut self, digest: Digest, side: u32) -> Result<Taken, Error> {
            self.borrowed.take(&ToBorrower::Image {
                digest,
                width: side,
                height: 1,
                multiplied: false,
                pixels: &vec![7; side as usize * 4],
            })
        }
    }

    fn named(name: u8) -> Digest {
        Digest([name; 32])
    }

    fn seen(side: f32, scale: f32) -> OutletView {
        let size = (side, side);
        OutletView::new(size, scale)
    }

    #[test]
    fn a_picture_has_as_much_as_is_allowed_and_no_more() {
        let limits = Limits {
            pieces: 5,
            letters: 4,
            groups: 2,
            stops: 3,
            bodies: 3,
            masks: 0,
            runs: 14,
            regions: 2,
            label: 3,
            ..Limits::default()
        };
        let group = |depth: usize| {
            let all = (0..depth).fold(Steps::new(), |all, _| all.piece(&Primitive::LayerStart));
            (0..depth).fold(all, |all, _| {
                all.piece(&Primitive::LayerEnd { opacity: 1. })
            })
        };
        let ramp = |stops: usize| {
            let one = Primitive::Gradient {
                rect: SEEN,
                radii: Radii([0.; 4]),
                geometry: xen::GradientGeometry::Radial {
                    center: (0., 0.),
                    radius: 1.,
                },
                stops: 0..stops,
                opacity: 1.,
                clip: SEEN,
            };
            let painting = Painting {
                gradient_stops: vec![xen::GradientStop::new(0., 0, 1.); stops],
                ..Painting::default()
            };
            let mut all = Steps::new();
            paint::put_piece(&one, &painting, 0, &mut all.0);
            all
        };
        let goo = |bodies: usize| {
            let one = Primitive::Goo {
                rect: SEEN,
                range: 0..bodies,
                soft: 0.,
                halo: 0.,
                color: 0,
                clip: SEEN,
            };
            let painting = Painting {
                goo_shapes: vec![(SEEN, 0.); bodies],
                ..Painting::default()
            };
            let mut all = Steps::new();
            paint::put_piece(&one, &painting, 0, &mut all.0);
            all
        };
        let regions = |names: &[&str]| {
            names
                .iter()
                .fold(Steps::new(), |all, name| all.region(name))
        };
        let masked = |letters: usize| Steps::new().mask(3, 1).run(0, letters);
        for (fits, much, bound) in [
            (Steps::new().quads(5), Steps::new().quads(6), Bound::Pieces),
            (group(2), group(3), Bound::Groups),
            (ramp(3), ramp(4), Bound::Stops),
            (goo(3), goo(4), Bound::Bodies),
            // Two bytes for each pixel of the smallest view that is told apart.
            (
                Steps::new().mask(1024, 512),
                Steps::new().mask(1024, 513),
                Bound::Masks,
            ),
            (
                Steps::new().mask(1024, 256).mask(1024, 256),
                Steps::new().mask(1024, 256).mask(1024, 257),
                Bound::Masks,
            ),
            // Four for the run and one for each letter.
            (masked(10), masked(11), Bound::Runs),
            (masked(3).run(0, 3), masked(3).run(0, 4), Bound::Runs),
            // The same run once more has as many letters again.
            (
                masked(2).glyphs(0).glyphs(0),
                masked(2).glyphs(0).glyphs(0).glyphs(0),
                Bound::Letters,
            ),
            (regions(&["abc", ""]), regions(&["abcd"]), Bound::Label),
            (regions(&["", ""]), regions(&["", "", ""]), Bound::Regions),
        ] {
            let mut side = Side::new(limits.clone());
            assert_eq!(side.take(true, &fits), Ok(Taken::New), "{bound:?}");
            side.refuses(true, &much, Error::TooMuch(bound));
            // And so it is with a difference.
            assert_eq!(side.take(true, &Steps::new()), Ok(Taken::New));
            side.refuses(false, &much, Error::TooMuch(bound));
            assert_eq!(side.take(false, &fits), Ok(Taken::New), "{bound:?}");
        }
    }

    #[test]
    fn what_later_pictures_bring_counts_until_the_next_whole_one() {
        let limits = Limits {
            masks: 0,
            runs: 20,
            ..Limits::default()
        };
        let mut side = Side::new(limits);
        let brings = Steps::new().mask(1024, 200).run(0, 3);
        assert_eq!(side.take(true, &brings), Ok(Taken::New));
        assert_eq!(side.take(false, &brings), Ok(Taken::New));
        side.refuses(
            false,
            &Steps::new().mask(1024, 113),
            Error::TooMuch(Bound::Masks),
        );
        side.refuses(false, &Steps::new().run(0, 3), Error::TooMuch(Bound::Runs));
        // The numbers of both are there, and the next is not.
        side.refuses(false, &Steps::new().glyphs(2), Error::Missing);
        assert_eq!(
            side.take(false, &Steps::new().glyphs(0).glyphs(1)),
            Ok(Taken::New)
        );
        assert_eq!(side.take(true, &brings), Ok(Taken::New));
        side.refuses(false, &Steps::new().glyphs(1), Error::Missing);
        // One that is refused after it brought something is as if it never was.
        side.refuses(false, &brings.clone().glyphs(1).glyphs(2), Error::Missing);
        side.refuses(false, &Steps::new().glyphs(1), Error::Missing);
    }

    #[test]
    fn a_view_is_not_painted_over_without_end() {
        let limits = Limits {
            cover: 4,
            ..Limits::default()
        };
        // The least a view is counted as.
        let all = Rect::new(0., 0., 512., 512.);
        let fill = Primitive::Quad {
            rect: all,
            radii: Radii([0.; 4]),
            color: 0,
            opacity: 1.,
            clip: all,
        };
        let mut side = Side::new(limits);
        let fills = |side: &mut Side, count: usize| {
            let steps = (0..count).fold(Steps::new(), |all, _| all.piece(&fill));
            let mut picture = side.picture(true, &steps);
            picture.size = (512., 512.);
            side.borrowed.told(&picture).map(|_| ())
        };
        assert_eq!(fills(&mut side, 3), Ok(()));
        assert_eq!(fills(&mut side, 4), Err(Error::TooMuch(Bound::Cover)));
    }

    #[test]
    fn the_masks_that_crossed_and_those_the_borrower_makes_have_one_room() {
        let mut side = Side::new(Limits {
            masks: 0,
            ..Limits::default()
        });
        let place = Rect::new(0., 0., 511., 511.);
        let merged = Primitive::Goo {
            rect: place,
            range: 0..1,
            soft: 0.,
            halo: 0.,
            color: 0,
            clip: place,
        };
        let painting = Painting {
            goo_shapes: vec![(SEEN, 0.)],
            ..Painting::default()
        };
        let mut told = |mut steps: Steps, bodies: usize| {
            for _ in 0..bodies {
                paint::put_piece(&merged, &painting, 0, &mut steps.0);
            }
            let mut picture = side.picture(true, &steps);
            picture.size = (512., 512.);
            side.borrowed.told(&picture).map(|_| ())
        };
        // A quarter of a million pixels each, and there may be twice as many.
        let much = Err(Error::TooMuch(Bound::Masks));
        assert_eq!(told(Steps::new(), 2), Ok(()));
        assert_eq!(told(Steps::new(), 3), much);
        assert_eq!(told(Steps::new().mask(1024, 256), 1), Ok(()));
        assert_eq!(told(Steps::new().mask(1024, 256), 2), much);
        assert_eq!(told(Steps::new().mask(1024, 257), 1), much);
    }

    #[test]
    fn a_picture_counts_at_the_scale_it_names_if_the_lender_was_told_of_that() {
        let mut side = Side::new(Limits {
            masks: 0,
            ..Limits::default()
        });
        // More than there is room for in this view at one pixel to a unit, and less than at two.
        let steps = Steps::new().mask(1000, 1000);
        let mut take = |told: &[f32], scale| {
            for scale in told {
                side.borrowed.look(seen(600., *scale));
            }
            let mut picture = side.picture(true, &steps);
            (picture.size, picture.scale) = ((600., 600.), scale);
            (picture.count, picture.sum) = side.borrowed.told(&picture).unwrap_or_default();
            side.borrowed.take(&ToBorrower::Picture(picture))
        };
        let much = Err(Error::TooMuch(Bound::Masks));
        let untold = Err(Error::Number);
        assert_eq!(take(&[], 1.), much);
        assert_eq!(take(&[], 2.), untold);
        // It goes to a finer screen while a picture for the one before is on its way.
        assert_eq!(take(&[1., 2.], 1.), much);
        assert_eq!(take(&[], 2.), Ok(Taken::New));
        // It goes back and forth. What is on its way is still what fits the finer one.
        assert_eq!(take(&[1., 1.5, 1.], 2.), Ok(Taken::New));
        // Whatever comes after that was asked for when it was on the coarse one again.
        assert_eq!(take(&[], 2.), untold);
        assert_eq!(take(&[], 1.5), untold);
        assert_eq!(take(&[], 1.), much);
    }

    #[test]
    fn a_picture_counts_for_no_more_than_the_place_it_was_asked_for() {
        let limits = Limits {
            masks: 0,
            ..Limits::default()
        };
        // Two bytes for each pixel of a place of 600 by 600, and one more.
        let (fits, much) = (
            Steps::new().mask(1000, 720),
            Steps::new().mask(1000, 720).mask(1, 1),
        );
        let much_is = Err(Error::TooMuch(Bound::Masks));
        for says in [600., 600.4, 3840.] {
            let mut side = Side::new(limits.clone());
            let mut take = |told: &[OutletView], scale, steps: &Steps| {
                told.iter().for_each(|view| side.borrowed.look(*view));
                let mut picture = side.picture(true, steps);
                (picture.size, picture.scale) = ((says / scale, says / scale), scale);
                (picture.count, picture.sum) = side.borrowed.told(&picture).unwrap_or_default();
                side.borrowed.take(&ToBorrower::Picture(picture))
            };
            // Nobody was told of any place.
            assert_eq!(take(&[], 1., &fits), much_is, "{says}");
            let place = seen(600., 1.);
            assert_eq!(take(&[place], 1., &much), much_is, "{says}");
            assert_eq!(take(&[], 1., &fits), Ok(Taken::New), "{says}");
            // The place is a small one by now, and what is on its way is for the last or for the one before.
            assert_eq!(take(&[seen(10., 1.)], 1., &fits), Ok(Taken::New));
            assert_eq!(take(&[], 1., &fits), much_is, "{says}");
            // At a scale it was not as large at there is no room either.
            let places = [seen(300., 2.), seen(599., 1.)];
            assert_eq!(take(&places, 1., &fits), much_is, "{says}");
            assert_eq!(take(&[], 2., &fits), Ok(Taken::New), "{says}");
        }
    }

    #[test]
    fn a_picture_has_another_number_than_the_one_there_is() {
        let mut side = Side::new(Limits::default());
        let mut take = |number, base, count| {
            let steps = Steps::new().quads(count);
            let mut picture = Side::new(Limits::default()).picture(true, &steps);
            (picture.number, picture.base) = (number, base);
            (picture.count, picture.sum) = side.borrowed.told(&picture).unwrap();
            side.borrowed.take(&ToBorrower::Picture(picture))
        };
        assert_eq!(take(7, 0, 1), Ok(Taken::New));
        for (base, count) in [(0, 1), (0, 2), (6, 2)] {
            assert_eq!(take(7, base, count), Err(Error::Turn));
        }
        // After the last number there is, it begins anew.
        assert_eq!(take(u32::MAX, 7, 1), Ok(Taken::New));
        assert_eq!(take(1, 0, 1), Ok(Taken::New));
        assert_eq!(take(1, 0, 1), Err(Error::Turn));
    }

    #[test]
    fn the_masks_that_crossed_take_their_room_at_another_scale_too() {
        let faces = Faces::new();
        if faces.digests().is_empty() {
            return;
        }
        let limits = Limits {
            masks: 0,
            ..Limits::default()
        };
        let fits = |crossed: u32, scale| {
            let mut side = Side::with(limits.clone(), &faces);
            side.borrowed.look(seen(600., 1.));
            // A letter of 400 by 400, which has four times as many pixels at two to a unit.
            let steps = Steps::new().mask(1000, crossed);
            let steps = steps.written("a", 0, (400., 0.));
            let mut picture = side.picture(true, &steps);
            picture.size = (600., 600.);
            (picture.count, picture.sum) = side.borrowed.told(&picture).unwrap();
            let taken = side.borrowed.take(&ToBorrower::Picture(picture));
            assert_eq!(taken, Ok(Taken::New));
            side.borrowed.shown().fits(&limits, seen(600., scale))
        };
        // There are 720,000 bytes at one pixel to a unit, and four times as many at two.
        assert!(fits(1, 1.) && fits(560, 1.));
        assert!(fits(1, 2.) && fits(560, 2.));
        // At half of one there is the least there is, and both are more than that together.
        assert!(fits(480, 0.5) && !fits(500, 0.5));
    }

    #[test]
    fn what_a_picture_speaks_of_has_to_be_there() {
        let mut side = Side::new(Limits::default());
        for steps in [
            Steps::new().text("a", 0),
            Steps::new().image(named(1)),
            Steps::new().glyphs(0),
            Steps::new().run(0, 1),
            Steps::new().mask(1, 1).run(1, 1),
            Steps::new().keep(0, 1),
        ] {
            side.refuses(true, &steps, Error::Missing);
        }
        assert_eq!(side.take(true, &Steps::new().quads(3)), Ok(Taken::New));
        for (from, count) in [(0, 4), (3, 1), (usize::MAX, 1), (1, usize::MAX)] {
            side.refuses(false, &Steps::new().keep(from, count), Error::Missing);
        }
        side.refuses(false, &Steps::new().keep(0, 0), Error::Number);
        // An empty run is none.
        side.refuses(false, &Steps::new().mask(1, 1).run(0, 0), Error::Missing);
        side.refuses(false, &Steps::new().mask(0, 1), Error::Number);
        side.refuses(false, &Steps::new().mask(4097, 1), Error::Number);
        // A whole picture keeps nothing.
        side.refuses(true, &Steps::new().keep(0, 1), Error::Missing);
        assert_eq!(side.take(false, &Steps::new().keep(1, 2)), Ok(Taken::New));
        assert_eq!(side.borrowed.shown().painting.primitives.len(), 2);
    }

    #[test]
    fn numbers_that_cannot_be_drawn_are_refused() {
        let mut side = Side::new(Limits::default());
        let mut paint = Vec::new();
        for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 2e9] {
            paint.push(quad(v));
            paint.push(Primitive::Transform(Transform {
                scale: 1.,
                translation: (v, 0.),
            }));
            paint.push(Primitive::Transform(Transform {
                scale: v,
                translation: (0., 0.),
            }));
        }
        for opacity in [-0.1, 1.1, f32::NAN] {
            paint.push(Primitive::LayerEnd { opacity });
        }
        paint.push(Primitive::Transform(Transform {
            scale: 0.,
            translation: (0., 0.),
        }));
        for (rect, radius, color) in [
            (Rect::new(0., 0., -1., 1.), 0., 0),
            (SEEN, -1., 0),
            (SEEN, 0., 0x100_0000),
        ] {
            paint.push(Primitive::Quad {
                rect,
                radii: Radii([radius; 4]),
                color,
                opacity: 1.,
                clip: SEEN,
            });
        }
        for one in &paint {
            side.refuses(true, &Steps::new().piece(one), Error::Number);
        }
        // Where a run stands is asked too.
        let mut steps = Steps::new().mask(1, 1).run(0, 1);
        paint::put_glyphs(0, (f32::NAN, 0.), 0, SEEN, &mut steps.0);
        side.refuses(true, &steps, Error::Number);
    }

    #[test]
    fn groups_close_and_blurs_stay_inside() {
        let mut side = Side::new(Limits::default());
        let (open, close) = (Primitive::LayerStart, Primitive::LayerEnd { opacity: 1. });
        side.refuses(true, &Steps::new().piece(&open), Error::Groups);
        side.refuses(
            true,
            &Steps::new().piece(&close).piece(&open),
            Error::Groups,
        );
        let blur = |sigma| Primitive::BackdropBlur {
            bounds: Rect::new(4., 4., 2., 2.),
            blur: xen::Blur::new(sigma),
        };
        assert_eq!(
            side.take(true, &Steps::new().piece(&blur(0.2))),
            Ok(Taken::New)
        );
        side.refuses(true, &Steps::new().piece(&blur(1.)), Error::Reach);
    }

    #[test]
    fn a_body_softer_than_the_view_is_large_is_refused() {
        let goo = |soft| {
            let one = Primitive::Goo {
                rect: SEEN,
                range: 0..1,
                soft,
                halo: 0.,
                color: 0,
                clip: SEEN,
            };
            let painting = Painting {
                goo_shapes: vec![(SEEN, 0.)],
                ..Painting::default()
            };
            let mut all = Steps::new();
            paint::put_piece(&one, &painting, 0, &mut all.0);
            all
        };
        let mut side = Side::new(Limits::default());
        assert_eq!(side.take(true, &goo(51.)), Ok(Taken::New));
        // The engine asks for forty bytes for each unit of these, and works through them.
        for soft in [52., 1e5, 1e7, 1e9] {
            side.refuses(true, &goo(soft), Error::Reach);
        }
        let mut larger = Steps::new().piece(&Primitive::Transform(Transform {
            scale: 100.,
            translation: (0., 0.),
        }));
        larger.0.extend(goo(1.).0);
        side.refuses(true, &larger, Error::Reach);
    }

    /// Whether a picture of so many pieces, each with this number, is one a view of 512 by 512 may have.
    fn told(count: usize, piece: impl Fn(Steps, usize) -> Steps) -> Result<(), Error> {
        let mut side = Side::new(Limits::default());
        for (name, across, down) in [(1, 512, 512), (2, 8192, 1)] {
            side.borrowed
                .take(&ToBorrower::Image {
                    digest: named(name),
                    width: across,
                    height: down,
                    multiplied: false,
                    pixels: &vec![7; (across * down * 4) as usize],
                })
                .unwrap();
        }
        let steps = (0..count).fold(Steps::new(), piece);
        let mut picture = side.picture(true, &steps);
        picture.size = (512., 512.);
        side.borrowed.told(&picture).map(|_| ())
    }

    #[test]
    fn a_mapping_that_puts_things_beside_their_place_is_refused() {
        // A number of this size is told from the next in steps of sixty-four units.
        let far = 536_870_912.;
        for (translation, taken) in [
            ((far, far), Err(Error::Reach)),
            ((0., -far), Err(Error::Reach)),
            ((4_194_305., 0.), Err(Error::Reach)),
            ((4_194_304., -4_194_304.), Ok(())),
        ] {
            let map = Primitive::Transform(Transform {
                scale: 1.,
                translation,
            });
            assert_eq!(told(1, |all, _| all.piece(&map)), taken, "{translation:?}");
        }
    }

    #[test]
    fn a_picture_that_is_shown_smaller_counts_by_all_of_its_pixels() {
        // Each is worked out from a quarter of a million pixels, and a hundred of them are seen.
        let smaller = |all: Steps, at: usize| {
            let side = 100. + at as f32;
            all.image_in(named(1), Rect::new(0., 0., side, side))
        };
        assert_eq!(told(3, smaller), Ok(()));
        assert_eq!(told(6, smaller), Err(Error::TooMuch(Bound::Cover)));
        // As large as it is or larger, there is nothing to work out.
        let larger = |all: Steps, at: usize| {
            let side = 513. + at as f32;
            all.image_in(named(1), Rect::new(0., 0., side, side))
        };
        assert_eq!(told(300, larger), Ok(()));
        // One that is stretched is gone through for every row that is seen.
        let stretched = |all: Steps, _| all.image_in(named(2), Rect::new(0., 0., 8193., 90.));
        assert_eq!(told(1200, stretched), Err(Error::TooMuch(Bound::Cover)));
    }

    #[test]
    fn what_is_left_of_pictures_that_are_shown_smaller_is_bounded() {
        let mut side = Side::new(Limits {
            pictures: 30_000,
            cover: 1 << 20,
            ..Limits::default()
        });
        assert_eq!(side.image(named(1), 20_000), Ok(Taken::Held));
        let shown = |count: usize| {
            (0..count).fold(Steps::new(), |all, at| {
                all.image_in(named(1), Rect::new(0., 0., 14_000. + at as f32, 1.))
            })
        };
        assert_eq!(side.take(true, &shown(2)), Ok(Taken::New));
        side.refuses(true, &shown(3), Error::TooMuch(Bound::Pictures));
    }

    #[test]
    fn a_slanted_letter_counts_for_the_whole_width_it_takes() {
        let faces = Faces::new();
        if faces.digests().is_empty() {
            // The engine was built without a face of its own.
            return;
        }
        let limits = Limits {
            masks: 0,
            ..Limits::default()
        };
        let mut side = Side::with(limits, &faces);
        let letter = |slant| Steps::new().written("a", 0, (400., slant));
        assert_eq!(side.take(true, &letter(0.)), Ok(Taken::New));
        assert_eq!(side.take(true, &letter(40.)), Ok(Taken::New));
        side.refuses(true, &letter(80.), Error::TooMuch(Bound::Masks));
    }

    #[test]
    fn a_letter_has_one_mask_however_often_it_is_written() {
        let faces = Faces::new();
        if faces.digests().is_empty() {
            return;
        }
        let limits = Limits {
            masks: 0,
            ..Limits::default()
        };
        let mut side = Side::with(limits, &faces);
        let mut page = |text: &str, times: usize, sizes: f32| {
            let steps = (0..times).fold(Steps::new(), |all, at| {
                all.written(text, 0, (150. + at as f32 * sizes, 0.))
            });
            let picture = side.picture(true, &steps);
            side.borrowed.told(&picture).map(|_| ())
        };
        let much = Err(Error::TooMuch(Bound::Masks));
        // Ten different letters have a mask each, and no more are made of them in twenty texts.
        assert_eq!(page("éèêëēĕėęěɛ", 20, 0.), Ok(()));
        assert_eq!(page("éèêëēĕėęěɛ", 20, 0.01), much);
        // Of plain ones each may be another, until there are as many as a face has.
        assert_eq!(page("abcdefghij", 2, 0.), Ok(()));
        assert_eq!(page("abcdefghij", 3, 0.), much);
    }

    #[test]
    fn a_blur_and_a_group_count_for_what_a_card_does_for_the_smallest() {
        let blur = Primitive::BackdropBlur {
            bounds: Rect::new(250., 250., 1., 1.),
            blur: xen::Blur::new(0.2),
        };
        let blurs = |all: Steps, _| all.piece(&blur);
        assert_eq!(told(600, blurs), Ok(()));
        assert_eq!(told(700, blurs), Err(Error::TooMuch(Bound::Cover)));
        let groups = |all: Steps, at: usize| {
            all.piece(&Primitive::LayerStart)
                .piece(&quad((at % 9) as f32))
                .piece(&Primitive::LayerEnd { opacity: 0.5 })
        };
        assert_eq!(told(2000, groups), Ok(()));
        assert_eq!(told(2700, groups), Err(Error::TooMuch(Bound::Cover)));
    }

    #[test]
    fn a_group_counts_for_all_that_lies_between_the_ends_of_what_is_in_it() {
        let view = Rect::new(0., 0., 512., 512.);
        let group = |start: &Primitive, clips: [Rect; 2], opacity| {
            let mut all = Steps::new().piece(start);
            for clip in clips {
                all = all.piece(&Primitive::Quad {
                    rect: view,
                    radii: Radii([0.; 4]),
                    color: 0,
                    opacity: 1.,
                    clip,
                });
            }
            all.piece(&Primitive::LayerEnd { opacity }).0
        };
        let groups = |count: usize, start: &Primitive, clips, opacity| {
            let one = group(start, clips, opacity);
            told(count, |mut all, _| {
                all.0.extend_from_slice(&one);
                all
            })
        };
        let much = Err(Error::TooMuch(Bound::Cover));
        let round = Primitive::RoundedStart {
            rect: Rect::new(40., 40., 20., 20.),
            radii: Radii([10.; 4]),
        };
        let inside = Rect::new(40., 40., 20., 20.);
        assert_eq!(groups(1500, &round, [inside; 2], 1.), Ok(()));
        // The engine puts all of the view together for each of these.
        assert_eq!(groups(40, &round, [inside, view], 1.), much);
        let corners = [Rect::new(0., 0., 1., 1.), Rect::new(511., 511., 1., 1.)];
        assert_eq!(groups(40, &Primitive::LayerStart, corners, 0.5), much);
        // One that hides nothing is none.
        assert_eq!(groups(40, &Primitive::LayerStart, corners, 1.), Ok(()));
        // What is in a group is in the one around it too.
        let inner = group(&Primitive::LayerStart, corners, 1.);
        let nested = |mut all: Steps, _| {
            all = all.piece(&Primitive::LayerStart);
            all.0.extend_from_slice(&inner);
            all.piece(&Primitive::LayerEnd { opacity: 0.5 })
        };
        assert_eq!(told(40, nested), much);
    }

    #[test]
    fn a_picture_is_made_from_the_one_that_is_shown_and_is_what_it_says() {
        let mut side = Side::new(Limits::default());
        let steps = Steps::new().quads(2).region("a");
        // Nothing was shown yet, so there is nothing it could differ from.
        assert_eq!(side.take(true, &steps), Ok(Taken::New));
        assert_eq!(side.take(false, &Steps::new().keep(0, 2)), Ok(Taken::New));
        let keep = Steps::new().keep(0, 1);
        let mut picture = side.picture(false, &keep);
        (picture.count, picture.sum) = side.borrowed.told(&picture).unwrap();
        let late = wire::Picture { base: 1, ..picture };
        let takes = |side: &mut Side, picture| side.borrowed.take(&ToBorrower::Picture(picture));
        assert_eq!(takes(&mut side, late), Err(Error::Base));
        let sum = picture.sum;
        for (count, sum) in [(picture.count + 1, sum), (picture.count, sum ^ 1)] {
            let wrong = wire::Picture {
                count,
                sum,
                ..picture
            };
            assert_eq!(takes(&mut side, wrong), Err(Error::Sum));
        }
        assert_eq!(takes(&mut side, picture), Ok(Taken::New));

        let same = |number, sum| ToBorrower::Same {
            number,
            answered: 9,
            sum,
        };
        assert_eq!(side.borrowed.take(&same(2, sum)), Err(Error::Base));
        assert_eq!(side.borrowed.take(&same(3, sum ^ 1)), Err(Error::Sum));
        assert_eq!(side.borrowed.shown().answered, 0);
        assert_eq!(side.borrowed.take(&same(3, sum)), Ok(Taken::Held));
        assert_eq!(side.borrowed.shown().answered, 9);
        // What is not about pictures is somebody else's.
        assert_eq!(
            side.borrowed.take(&ToBorrower::Covered(true)),
            Ok(Taken::Other)
        );
    }

    #[test]
    fn pixels_are_sent_once_counted_and_given_back_when_nothing_shows_them() {
        let limits = Limits {
            picture: 8,
            pictures: 20,
            images: 4,
            ..Limits::default()
        };
        let mut side = Side::new(limits);
        assert_eq!(side.image(named(1), 9), Err(Error::TooMuch(Bound::Picture)));
        assert_eq!(side.image(named(1), 8), Ok(Taken::Held));
        assert_eq!(side.image(named(1), 8), Err(Error::Turn), "it was sent");
        assert_eq!(side.image(named(2), 8), Ok(Taken::Held));
        assert_eq!(
            side.image(named(3), 5),
            Err(Error::TooMuch(Bound::Pictures))
        );
        assert_eq!(side.image(named(3), 1), Ok(Taken::Held));
        assert_eq!(side.image(named(4), 1), Ok(Taken::Held));
        assert_eq!(side.image(named(5), 1), Err(Error::TooMuch(Bound::Images)));

        let forget = |name| ToBorrower::Forget(named(name));
        assert_eq!(
            side.take(true, &Steps::new().image(named(1))),
            Ok(Taken::New)
        );
        assert_eq!(
            side.borrowed.take(&forget(1)),
            Err(Error::Turn),
            "it is shown"
        );
        assert_eq!(side.borrowed.take(&forget(2)), Ok(Taken::Held));
        assert_eq!(side.borrowed.take(&forget(2)), Err(Error::Missing));
        // The first eight bytes are the same, and it is another.
        let mut other = named(3);
        other.0[31] = 0;
        assert_eq!(
            side.borrowed.take(&ToBorrower::Forget(other)),
            Err(Error::Missing)
        );
        side.refuses(false, &Steps::new().image(named(2)), Error::Missing);
        assert_eq!(side.take(true, &Steps::new()), Ok(Taken::New));
        assert_eq!(side.borrowed.take(&forget(1)), Ok(Taken::Held));
        assert_eq!((side.borrowed.pixels, side.borrowed.shared), (2, 2));
        assert_eq!(side.image(named(6), 8), Ok(Taken::Held));
    }

    #[test]
    fn a_text_is_refused_if_its_face_does_not_draw_every_letter_of_it() {
        let mut faces = Faces::new();
        faces.add(&Typeface::embedded(ttf_noto_sans::REGULAR).unwrap());
        let mut side = Side::with(Limits::default(), &faces);
        for face in 0..faces.digests().len() as u64 {
            for text in ["", "plain", "Ωж é", "e\u{301}"] {
                let taken = side.take(true, &Steps::new().text(text, face));
                assert_eq!(taken, Ok(Taken::New), "{text}");
            }
            // The borrower would draw these in another face it has, and nobody counted that.
            for text in ["😀", "plain 漢", "❤\u{fe0f}", "a\u{20e3}"] {
                side.refuses(true, &Steps::new().text(text, face), Error::Missing);
                side.refuses(
                    false,
                    &Steps::new().keep(0, 1).text(text, face),
                    Error::Missing,
                );
            }
        }
    }

    #[test]
    fn letters_of_one_side_are_the_letters_of_the_other() {
        let faces = Faces::new();
        if faces.digests().is_empty() {
            // The engine was built without a face of its own.
            return;
        }
        let limits = Limits {
            letters: 4,
            ..Limits::default()
        };
        let mut side = Side::with(limits, &faces);
        assert_eq!(
            side.take(true, &Steps::new().text("éa", 0).text("b", 1)),
            Ok(Taken::New)
        );
        assert_eq!(side.borrowed.shown().painting.text, "éab");
        side.refuses(
            true,
            &Steps::new().text("éa", 0).text("bc", 1),
            Error::TooMuch(Bound::Letters),
        );
        let mut broken = Steps::new().text("é", 0);
        let last = broken.0.len() - 1;
        broken.0[last] = b'a';
        side.refuses(true, &broken, Error::Text);
        let mut cut = Steps::new().text("é", 0);
        cut.0.u8(paint::KEEP);
        side.refuses(true, &cut, Error::Short);
    }
}
