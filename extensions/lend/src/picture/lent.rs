//! The lender's side: what the borrower has, and what brings it to what the view is now.
use super::{
    faces::Faces,
    images::{First, Images, Source},
    letters::{Crossed, Crossing, Letters, Text},
    own::Own,
    scales::pixels,
    sum::{Keyed, mixed, sum},
    tally::{Behind, Masks, Tally, mend},
};
use crate::{
    Digest,
    limits::{Bound, Limits},
    wire::{
        self, Error, ToBorrower,
        paint::{self, Shared},
    },
};
use std::hash::BuildHasher;
use xen::{
    Cursor, FontProvider, Glyphs, OutletView, Painting, Primitive, Rect, Resource, Shape, Transform,
};

/// What is told of a frame of the view besides its paint.
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    /// The picture the borrower [has](wire::ToLender::Want).
    pub have: u32,
    /// The number of the last [`Did`](wire::ToLender::Did) the frame took account of, zero for none.
    pub answered: u32,
    /// Where text is written, in system logical units.
    pub caret: Option<Rect>,
    /// The shape of the pointer over the view.
    pub cursor: Cursor,
    /// What the texts of the frame fall back to, [`Scene::fallback_fonts`](xen::Scene::fallback_fonts).
    pub fallbacks: &'a [Resource],
    /// And after them, [`Scene::font_provider`](xen::Scene::font_provider).
    pub provider: Option<&'a FontProvider>,
}

/// The message that says what the view is now, as it is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next<'a> {
    /// A [`Picture`](wire::Picture), which the borrower has from now on.
    Picture(&'a [u8]),
    /// [`Same`](ToBorrower::Same): it has this picture already. If nothing was answered with it either, it need not
    /// be sent.
    Same(&'a [u8]),
}

/// Writes pictures of one view for one borrower. Keep it as long as the loan: it knows what the borrower has.
///
/// The paint is taken as the engine kept it, and what crosses of it can be read and drawn without trust in who sent
/// it: no font, no compressed picture, nothing that is not a number, a text or pixels.
pub struct Lent {
    limits: Limits,
    /// The number of each face both have, by the engine's identity for its file, and those of the unnamed one.
    named: Vec<(usize, u16)>,
    unnamed: [Option<u16>; 2],
    /// How the borrower said that the view is seen: its scale, and the pixels of the place it has.
    scale: f32,
    place: f64,
    /// The number of the last picture, and whether a difference from it can be made.
    number: u32,
    current: bool,
    /// The paint of that picture, and what is known of it.
    last: Painting,
    head: Head,
    list: List,
    /// The room of the list before, for the next.
    spare: List,
    images: Images,
    own: Own,
    letters: Letters,
    /// The numbers of the bytes of the masks and runs this message brings.
    brought: Vec<u64>,
    table: Table,
    out: Vec<u8>,
    /// Something was left out before, and the log says so.
    told: bool,
}

/// What a picture says besides its pieces.
#[derive(Clone, Copy, PartialEq)]
struct Head {
    view: View,
    caret: Option<Rect>,
    cursor: Cursor,
    sum: u64,
}
/// What the pixels of the letters are made for.
#[derive(Clone, Copy, PartialEq)]
struct View {
    size: (f32, f32),
    zoom: f32,
    scale: f32,
}

/// What is known of the pieces and the described regions of a picture.
#[derive(Default)]
struct List {
    pieces: Vec<Made>,
    /// The names of the pixels the pieces speak of, one piece after the other.
    names: Vec<u64>,
    regions: Vec<u64>,
}
impl List {
    fn clear(&mut self) {
        self.pieces.clear();
        self.names.clear();
        self.regions.clear();
    }
}
/// What became of a primitive.
#[derive(Clone, Copy)]
struct Made {
    /// The number of its bytes.
    hash: u64,
    /// Where its names end.
    names: u32,
    kind: Kind,
    behind: Behind,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// It crossed as itself, whatever is around it.
    Itself,
    /// It draws nothing where it stands.
    Nothing,
    /// It is right where it stands and at this scale: a blur, a picture made smaller.
    Placed,
    /// A text or a drawing that crossed as masks, for one scale and one place.
    Letters,
    /// It may be another one next time: a face is still looked for, or there was no room for a picture.
    Unsettled,
}

impl Lent {
    /// A view of which the borrower has nothing yet. It sends nothing that breaks one of `limits`: give the
    /// [smaller](Limits::smaller) of what both sides allow. `both` are the faces the two agreed on, see
    /// [`Faces::both`].
    ///
    /// An error says that `faces` has not all of them.
    pub fn new(limits: Limits, faces: &Faces, both: &[Digest]) -> Result<Self, Error> {
        let (mut named, mut unnamed) = (Vec::new(), [None; 2]);
        for (number, face) in faces.shared(both)?.into_iter().enumerate() {
            let number = u16::try_from(number).map_err(|_| Error::TooMuch(Bound::Faces))?;
            match face {
                Shared::Named(face) => named.push((face.id(), number)),
                Shared::Unnamed { bold } => unnamed[usize::from(bold)] = Some(number),
            }
        }
        let view = View {
            size: (0., 0.),
            zoom: 1.,
            scale: 1.,
        };
        Ok(Self {
            limits: limits.countable(),
            named,
            unnamed,
            scale: 1.,
            place: 0.,
            number: 0,
            current: false,
            last: Painting::default(),
            head: Head {
                view,
                caret: None,
                cursor: Cursor::Default,
                sum: 0,
            },
            list: List::default(),
            spare: List::default(),
            images: Images::default(),
            own: Own::new(faces, both)?,
            letters: Letters::default(),
            brought: Vec::new(),
            table: Table::default(),
            out: Vec::new(),
            told: false,
        })
    }

    /// How the view is seen, as the borrower said with [`Look`](wire::ToLender::Look). Letters that cross as pixels are
    /// made for its scale, and a picture may have as much as there is room for in its size. Until it is told, the scale
    /// is one and the view has no size.
    pub fn look(&mut self, view: OutletView) {
        if (1. / wire::ZOOM..=wire::ZOOM).contains(&view.scale) {
            (self.scale, self.place) = (view.scale, pixels(view));
        }
    }

    /// The number of the last picture, zero before the first.
    pub fn number(&self) -> u32 {
        self.number
    }

    /// What the last picture sums up to, as [`Same`](ToBorrower::Same) says it.
    pub fn sum(&self) -> u64 {
        self.head.sum
    }

    /// Writes what the view is now, as a difference from what the borrower has if that is the last picture, else
    /// whole.
    ///
    /// `painting` is the paint of the frame. It is exchanged for an older one, whose memory the next
    /// [`Painting::take`] uses again. `first` is given each message that has to go before the one returned, in parts
    /// to be sent as one: pixels the borrower lacks, and pixels it can forget.
    ///
    /// After an error the borrower has what it had, and the next picture is a whole one. The view asks for more than
    /// the limits allow, or its size is none. Pictures and letters there is no room for are no error: they are left
    /// out.
    pub fn next(
        &mut self,
        painting: &mut Painting,
        frame: &Frame<'_>,
        first: &mut dyn FnMut(&[&[u8]]),
    ) -> Result<Next<'_>, Error> {
        mend(painting, &self.limits, painting.zoom * self.scale);
        let steady = self.letters.fonts(frame.fallbacks, frame.provider);
        // Numbers count upwards. After the last one there is, a whole picture is number one again.
        let ended = self.number == u32::MAX;
        let whole = !self.current || frame.have != self.number || ended;
        if ended {
            self.number = 0;
        }
        let mut wrote = self.write(painting, frame, steady, whole, first);
        // The masks and runs that were spoken of so far are given up with a whole picture. And what was shown before is
        // not kept in it, so each piece can be left out.
        if let Err(Error::TooMuch(Bound::Masks | Bound::Runs | Bound::Pictures | Bound::Cover)) =
            wrote
            && !whole
        {
            wrote = self.write(painting, frame, false, true, first);
        }
        self.current = wrote.is_ok();
        Ok(match wrote? {
            Some(head) => {
                self.number += 1;
                self.head = head;
                std::mem::swap(&mut self.last, painting);
                std::mem::swap(&mut self.list, &mut self.spare);
                Next::Picture(&self.out)
            }
            None => Next::Same(&self.out),
        })
    }

    /// Writes a message into `out`: a picture, whose pieces are then in `spare`, or that nothing changed.
    fn write(
        &mut self,
        painting: &Painting,
        frame: &Frame<'_>,
        steady: bool,
        whole: bool,
        first: &mut First<'_>,
    ) -> Result<Option<Head>, Error> {
        if whole {
            self.last.primitives.clear();
            self.last.regions.clear();
            // The names stay: the borrower shows the last picture until it has this one, and nothing that is in it can
            // be taken back before.
            self.list.pieces.clear();
            self.list.regions.clear();
            self.letters.clear();
        }
        let view = View {
            size: painting.size,
            zoom: painting.zoom,
            scale: self.scale,
        };
        let steady = steady && view == self.head.view;
        let Self {
            limits,
            last,
            list,
            spare,
            out,
            table,
            ..
        } = self;
        let (was, now) = (&last.primitives[..], &painting.primitives[..]);
        let same = |at: usize, old: usize| {
            let fits = match list.pieces[old].kind {
                Kind::Itself => true,
                Kind::Nothing | Kind::Placed | Kind::Letters => steady,
                Kind::Unsettled => false,
            };
            fits && equal(&now[at], painting, &was[old], last)
        };
        let most = was.len().min(now.len());
        let head = (0..most).find(|i| !same(*i, *i)).unwrap_or(most);
        let same_region = |at: usize, old: usize| {
            let (a, b) = (&painting.regions[at], &last.regions[old]);
            a.role == b.role
                && a.bounds == b.bounds
                && a.value == b.value
                && a.blocked == b.blocked
                && a.name == b.name
                && paint::back(a, at) == paint::back(b, old)
        };
        // More regions than may cross end where the bound is. Those that contain others stand before them.
        let regions = painting.regions.len().min(limits.regions);
        let most_regions = regions.min(list.regions.len());
        let same_regions = (0..most_regions)
            .find(|i| !same_region(*i, *i))
            .unwrap_or(most_regions);
        let caret = frame.caret.filter(|caret| {
            let at = |v: f32| v.abs() <= limits.far;
            at(caret.x)
                && at(caret.y)
                && at(caret.w)
                && at(caret.h)
                && caret.w >= 0.
                && caret.h >= 0.
        });
        let told = Head {
            view,
            caret,
            cursor: frame.cursor,
            sum: self.head.sum,
        };
        out.clear();
        let unchanged = (was.len(), now.len()) == (head, head)
            && (list.regions.len(), regions) == (same_regions, same_regions);
        if !whole && unchanged && told == self.head {
            let same = ToBorrower::Same {
                number: self.number,
                answered: frame.answered,
                sum: self.head.sum,
            };
            same.write(limits, out)?;
            return Ok(None);
        }

        let number = self.number + 1;
        let steps = wire::Picture {
            number,
            base: if whole { 0 } else { self.number },
            answered: frame.answered,
            size: painting.size,
            zoom: painting.zoom,
            scale: self.scale,
            caret,
            cursor: frame.cursor,
            operations: &[],
            count: 0,
            sum: 0,
        }
        .begin(out);

        // The ends that are the same. What depends on what is around it is, only if that is too.
        let most = most - head;
        let mut tail = (0..most)
            .find(|i| !same(now.len() - 1 - i, was.len() - 1 - i))
            .unwrap_or(most);
        let (from, old) = (now.len() - tail, was.len() - tail);
        if mapping(now, from) != mapping(was, old) {
            let ends = now[from..]
                .iter()
                .position(|one| matches!(one, Primitive::Transform(_)))
                .unwrap_or(tail);
            let last = (0..ends).rfind(|i| list.pieces[old + i].kind != Kind::Itself);
            tail -= last.map_or(0, |i| i + 1);
        }
        let (from, old_end) = (now.len() - tail, was.len() - tail);
        table.fill(&list.pieces, head..old_end);

        spare.clear();
        self.images.begin();
        self.brought.clear();
        let mut tally =
            Tally::new(limits, painting.size, painting.zoom, self.scale, self.place).careful();
        tally.hold(self.letters.bytes())?;
        let mut maker = Maker {
            limits,
            named: &self.named,
            unnamed: self.unnamed,
            device: self.scale * painting.zoom,
            images: &mut self.images,
            own: &mut self.own,
            letters: &mut self.letters,
            brought: &mut self.brought,
            told: &mut self.told,
            whole,
            before: &list.names,
            first,
        };
        // The pieces being kept in a row: where the step stands, from which piece on, and how many.
        let mut run: Option<(usize, usize, usize)> = None;
        if head > 0 {
            paint::put_keep(paint::KEEP, 0, head, out);
        }
        for (at, one) in now.iter().enumerate() {
            let stands = tally.step(one);
            if let Err(Error::TooMuch(bound)) = stands {
                return Err(Error::TooMuch(bound));
            }
            let stands = stands.is_ok();
            let kept = if at < head {
                Some(at)
            } else if at >= from {
                if at == from {
                    paint::put_keep(paint::KEEP, old_end, tail, out);
                }
                Some(at - from + old_end)
            } else {
                None
            };
            let made = if let Some(old) = kept {
                let start = old.checked_sub(1).map_or(0, |i| list.pieces[i].names);
                let names = &list.names[start as usize..list.pieces[old].names as usize];
                names.iter().for_each(|name| maker.images.keep(*name));
                spare.names.extend_from_slice(names);
                Made {
                    names: spare.names.len() as u32,
                    ..list.pieces[old]
                }
            } else {
                let (start, mut made) =
                    maker.piece(one, painting, stands, &tally, &mut spare.names, out)?;
                tally.hold(maker.letters.bytes())?;
                made.hash = mixed(&out[start..]);
                made.names = spare.names.len() as u32;
                let fits = |old: usize| {
                    list.pieces[old].hash == made.hash && equal(one, painting, &was[old], last)
                };
                let next = run
                    .map(|(_, first, count)| first + count)
                    .filter(|old| *old < old_end && fits(*old));
                // A step to keep one piece is longer than a small piece.
                let found = next.or_else(|| {
                    let worth = out.len() - start > 9;
                    table.find(made.hash).filter(|old| worth && fits(*old))
                });
                match (found, &mut run) {
                    (Some(old), Some((step, _, count))) if next == Some(old) => {
                        out.truncate(start);
                        *count += 1;
                        paint::keep_more(*step, *count, out);
                    }
                    (Some(old), run) => {
                        out.truncate(start);
                        *run = Some((out.len(), old, 1));
                        paint::put_keep(paint::KEEP, old, 1, out);
                    }
                    (None, run) => *run = None,
                }
                made
            };
            let crossed = match (made.kind, made.behind) {
                (Kind::Itself | Kind::Placed, _) | (_, Behind::Masks(_)) => one,
                _ => &paint::NOTHING_PAINTED,
            };
            tally.weigh(crossed, made.behind, painting)?;
            spare.pieces.push(made);
        }

        if same_regions > 0 {
            paint::put_keep(paint::KEEP_REGIONS, 0, same_regions, out);
            spare
                .regions
                .extend_from_slice(&list.regions[..same_regions]);
        }
        let old = list.regions.len();
        let most = most_regions - same_regions;
        let tail = (0..most)
            .find(|i| !same_region(regions - 1 - i, old - 1 - i))
            .unwrap_or(most);
        for at in same_regions..regions - tail {
            let start = out.len();
            paint::put_region(&painting.regions[at], at, limits.label, out);
            spare.regions.push(mixed(&out[start..]));
        }
        if tail > 0 {
            paint::put_keep(paint::KEEP_REGIONS, old - tail, tail, out);
            spare.regions.extend_from_slice(&list.regions[old - tail..]);
        }

        let pieces = spare.pieces.iter().map(|made| made.hash);
        let sum = sum(pieces, &spare.regions, &self.brought);
        let count = spare.pieces.len() + spare.regions.len();
        wire::Picture::finish(out, steps, count as u32, sum);
        if out.len() > limits.message {
            return Err(Error::TooMuch(Bound::Message));
        }
        // The head is read again as the borrower will read it.
        ToBorrower::read(out, limits)?;
        Ok(Some(Head { sum, ..told }))
    }
}

/// The mapping in force at the piece at `at`.
fn mapping(pieces: &[Primitive], at: usize) -> Transform {
    let before = pieces[..at].iter().rev();
    let mut maps = before.filter_map(|one| match one {
        Primitive::Transform(map) => Some(*map),
        _ => None,
    });
    maps.next().unwrap_or_default()
}

/// Makes the bytes of pieces.
struct Maker<'a, 'f> {
    limits: &'a Limits,
    named: &'a [(usize, u16)],
    unnamed: [Option<u16>; 2],
    /// Physical pixels to a unit of the view.
    device: f32,
    images: &'a mut Images,
    own: &'a mut Own,
    letters: &'a mut Letters,
    brought: &'a mut Vec<u64>,
    told: &'a mut bool,
    whole: bool,
    /// The names in the picture the borrower has.
    before: &'a [u64],
    first: &'a mut First<'f>,
}

impl Maker<'_, '_> {
    /// Writes the piece that stands for a primitive, and before it what it speaks of and the borrower lacks. Returns
    /// where the piece itself begins.
    fn piece(
        &mut self,
        one: &Primitive,
        painting: &Painting,
        stands: bool,
        tally: &Tally<'_>,
        names: &mut Vec<u64>,
        out: &mut Vec<u8>,
    ) -> Result<(usize, Made), Error> {
        let start = out.len();
        let mut made = Made {
            hash: 0,
            names: 0,
            kind: Kind::Itself,
            behind: Behind::Nothing,
        };
        let link = match one {
            Primitive::Text {
                typeface,
                bold,
                range,
                ..
            } => {
                let text = painting.text.get(range.clone()).unwrap_or_default();
                let face = match typeface {
                    Some(face) => {
                        let mut named = self.named.iter();
                        named.find(|(id, _)| *id == face.id()).map(|one| one.1)
                    }
                    None => self.unnamed[usize::from(*bold)],
                };
                match face {
                    Some(face) if self.own.draws(text, typeface.as_ref(), *bold) => self
                        .fits(one, painting, tally, &mut made)
                        .then(|| face.into()),
                    _ => return self.text(one, text, tally, made, out),
                }
            }
            Primitive::Glyphs {
                x,
                y,
                glyphs,
                color,
                clip,
            } => return self.given(glyphs, ((*x, *y), *color, *clip), tally, made, out),
            Primitive::Image { rect, .. } | Primitive::Surface { rect, .. } => {
                let source = match one {
                    Primitive::Surface { surface, .. } => Source::Surface(surface),
                    Primitive::Image { image, .. } => Source::Picture(image),
                    _ => return Err(Error::Missing),
                };
                let [l, t, r, b] = self.edges(tally.map(), *rect);
                let shown = ((r - l) as u32, (b - t) as u32);
                let in_use = [self.before, names];
                let named = self
                    .images
                    .of(source, shown, self.limits, in_use, self.first);
                let named = match named {
                    // There may be next time.
                    Err(Error::TooMuch(Bound::Pictures)) => {
                        made.kind = Kind::Unsettled;
                        None
                    }
                    named => named?,
                };
                named.and_then(|crossed| {
                    made.behind = Behind::Pixels(crossed.size.0, crossed.size.1);
                    if !self.fits(one, painting, tally, &mut made) {
                        return None;
                    }
                    names.push(crossed.name);
                    if !crossed.itself {
                        made.kind = Kind::Placed;
                    }
                    Some(crossed.name)
                })
            }
            Primitive::Shape {
                rect,
                clip,
                shape,
                color,
            } => return self.drawing(shape, (*rect, *clip, *color), tally, made, out),
            Primitive::BackdropBlur { .. } | Primitive::Goo { .. } => {
                made.kind = Kind::Placed;
                (stands && self.fits(one, painting, tally, &mut made)).then_some(0)
            }
            Primitive::Gradient { .. } | Primitive::Shadow { .. } => {
                self.fits(one, painting, tally, &mut made).then_some(0)
            }
            Primitive::Quad { opacity: 0., .. } => None,
            _ => Some(0),
        };
        match link {
            Some(link) => paint::put_piece(one, painting, link, out),
            None => {
                wire::bytes::Put::u8(out, paint::NOTHING);
                if made.kind != Kind::Unsettled {
                    made.kind = Kind::Nothing;
                }
            }
        }
        Ok((start, made))
    }

    /// Whether there is time and room for a piece. One for which there is none is left out, and may be there next time.
    fn fits(
        &mut self,
        one: &Primitive,
        painting: &Painting,
        tally: &Tally<'_>,
        made: &mut Made,
    ) -> bool {
        let fits = !tally.leaves_out(one, made.behind, painting);
        if !fits {
            (made.kind, made.behind) = (Kind::Unsettled, Behind::Nothing);
            self.tell();
        }
        fits
    }

    /// Something was left out. That is said once, and not for each of the pictures after it.
    fn tell(&mut self) {
        if !std::mem::replace(self.told, true) {
            log::warn!(
                "a view that is lent asks for more than may cross, and is shown without some of it"
            );
        }
    }

    /// Writes a text as a run of masks.
    fn text(
        &mut self,
        one: &Primitive,
        content: &str,
        tally: &Tally<'_>,
        made: Made,
        out: &mut Vec<u8>,
    ) -> Result<(usize, Made), Error> {
        let Primitive::Text {
            x,
            y,
            size,
            bold,
            typeface,
            ligatures,
            weight,
            slant,
            range: _,
            color,
            clip,
        } = one
        else {
            return Err(Error::Missing);
        };
        let map = tally.map();
        let (x, y) = map.point((*x, *y));
        // In the order the engine multiplies them, so that nothing is rounded otherwise.
        let text = Text {
            text: content,
            typeface: typeface.as_ref(),
            bold: *bold,
            ligatures: *ligatures,
            weight: *weight,
            slant: *slant,
            ink: *color,
            px: size * (self.device * map.scale),
            at: (x * self.device, y * self.device),
        };
        let seen = self.edges(map, clip.intersect(tally.view()));
        let to = &mut Crossing {
            limits: self.limits,
            room: tally.room() as usize,
            out,
            brought: self.brought,
        };
        let crossed = self.letters.text(&text, seen, to);
        let (crossed, settled) = self.room(crossed)?.unwrap_or((None, false));
        let from = (text.at.0.floor(), text.at.1.floor());
        let made = Made {
            kind: if settled {
                Kind::Letters
            } else {
                Kind::Unsettled
            },
            ..made
        };
        Ok(self.run(crossed, from, map, (*color, *clip), made, out))
    }

    /// Writes a run the application painted itself. It is made for the pixels of a window and never scaled, there as
    /// here.
    fn given(
        &mut self,
        glyphs: &Glyphs,
        (point, color, clip): ((f32, f32), u32, Rect),
        tally: &Tally<'_>,
        made: Made,
        out: &mut Vec<u8>,
    ) -> Result<(usize, Made), Error> {
        let map = tally.map();
        let (x, y) = map.point(point);
        let whole = |v: f32| (v * self.device + 0.5).floor();
        let from = (whole(x), whole(y));
        let seen = self.edges(map, clip.intersect(tally.view()));
        let to = &mut Crossing {
            limits: self.limits,
            room: tally.room() as usize,
            out,
            brought: self.brought,
        };
        let crossed = self.letters.given(glyphs, from, seen, to);
        self.placed(crossed, from, map, (color, clip), made, out)
    }

    /// Writes a drawing as a run of one letter, its mask. It is made for the pixels the engine would make it for.
    fn drawing(
        &mut self,
        shape: &Shape,
        (rect, clip, color): (Rect, Rect, u32),
        tally: &Tally<'_>,
        made: Made,
        out: &mut Vec<u8>,
    ) -> Result<(usize, Made), Error> {
        let map = tally.map();
        let [left, top, right, bottom] = self.edges(map, rect);
        let size = ((right - left) as u32, (bottom - top) as u32);
        let seen = self.edges(map, clip.intersect(tally.view()));
        let to = &mut Crossing {
            limits: self.limits,
            room: tally.room() as usize,
            out,
            brought: self.brought,
        };
        let crossed = self.letters.drawing(shape, size, (left, top), seen, to);
        self.placed(crossed, (left, top), map, (color, clip), made, out)
    }

    /// Writes the piece for a run that is always the same where it stands.
    fn placed(
        &mut self,
        crossed: Result<Option<Crossed>, Error>,
        from: (f32, f32),
        map: Transform,
        paint: (u32, Rect),
        made: Made,
        out: &mut Vec<u8>,
    ) -> Result<(usize, Made), Error> {
        let crossed = self.room(crossed)?;
        let made = Made {
            kind: match crossed {
                Some(_) => Kind::Letters,
                None => Kind::Unsettled,
            },
            ..made
        };
        Ok(self.run(crossed.flatten(), from, map, paint, made, out))
    }

    /// A whole picture brings nothing but what it needs itself. What there is no room for in it is left out, and may find
    /// some next time.
    fn room<T>(&mut self, crossed: Result<T, Error>) -> Result<Option<T>, Error> {
        match crossed {
            Err(Error::TooMuch(Bound::Masks | Bound::Runs)) if self.whole => {
                self.tell();
                Ok(None)
            }
            crossed => crossed.map(Some),
        }
    }

    /// Writes the piece for a run that begins at the physical pixel `from`, and says where it stands.
    fn run(
        &self,
        crossed: Option<Crossed>,
        from: (f32, f32),
        map: Transform,
        (ink, clip): (u32, Rect),
        made: Made,
        out: &mut Vec<u8>,
    ) -> (usize, Made) {
        let start = out.len();
        // A little to the inside of the pixel, so that rounding goes one way where the borrower's place for the view
        // begins between two.
        let inside = |v: f32, first: i32, by: f32| {
            ((v + first as f32 + 1. / 32.) / self.device - by) / map.scale
        };
        let stands = |crossed: &Crossed| {
            (
                inside(from.0, crossed.from.0, map.translation.0),
                inside(from.1, crossed.from.1, map.translation.1),
            )
        };
        // Its first letter may lie further away than anything may, and the point it was painted from did not.
        let far = self.limits.far;
        let near = |(x, y): (f32, f32)| x.abs() <= far && y.abs() <= far;
        let placed = crossed.map(|one| (stands(&one), one));
        let Some((at, crossed)) = placed.filter(|(at, _)| near(*at)) else {
            wire::bytes::Put::u8(out, paint::NOTHING);
            return (start, made);
        };
        paint::put_glyphs(crossed.run, at, ink, clip, out);
        let made = Made {
            behind: Behind::Masks(Masks { at, ..crossed.all }),
            ..made
        };
        (start, made)
    }

    /// The physical pixels of a rectangle, rounded as the engine rounds them.
    fn edges(&self, map: Transform, rect: Rect) -> [f32; 4] {
        let rect = map.rect(rect);
        [rect.x, rect.y, rect.x + rect.w, rect.y + rect.h].map(|v| (v * self.device).round())
    }
}

/// Finds pieces of the last picture by the number of their bytes. What is asked of it grows with their count alone:
/// each of them is put in once, and of several with one number only the first.
#[derive(Default)]
struct Table {
    /// One more than the place of a piece, or zero.
    places: Vec<u32>,
    numbers: Vec<u64>,
    secret: Keyed,
}
impl Table {
    fn fill(&mut self, pieces: &[Made], range: std::ops::Range<usize>) {
        self.places.clear();
        self.numbers.clear();
        if range.is_empty() {
            return;
        }
        let room = (range.len() * 2).next_power_of_two();
        self.places.resize(room, 0);
        self.numbers.resize(room, 0);
        for at in range {
            let number = pieces[at].hash;
            let slot = self.slot(number);
            if self.places[slot] == 0 {
                (self.places[slot], self.numbers[slot]) = (at as u32 + 1, number);
            }
        }
    }
    fn find(&self, number: u64) -> Option<usize> {
        if self.places.is_empty() {
            return None;
        }
        (self.places[self.slot(number)] as usize).checked_sub(1)
    }
    /// The place that has this number, or the empty one it would go to. Half of all are empty.
    fn slot(&self, number: u64) -> usize {
        let last = self.places.len() - 1;
        let mut slot = self.secret.hash_one(number) as usize & last;
        while self.places[slot] != 0 && self.numbers[slot] != number {
            slot = (slot + 1) & last;
        }
        slot
    }
}

/// Whether two primitives draw the same, given the same around them.
fn equal(a: &Primitive, of_a: &Painting, b: &Primitive, of_b: &Painting) -> bool {
    use Primitive as P;
    match (a, b) {
        (
            P::Text {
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
            },
            P::Text {
                x: x1,
                y: y1,
                size: size1,
                bold: bold1,
                typeface: typeface1,
                ligatures: ligatures1,
                weight: weight1,
                slant: slant1,
                range: range1,
                color: color1,
                clip: clip1,
            },
        ) => {
            (x, y, size, bold, ligatures, weight, slant, color, clip)
                == (
                    x1, y1, size1, bold1, ligatures1, weight1, slant1, color1, clip1,
                )
                && typeface.as_ref().map(Resource::id) == typeface1.as_ref().map(Resource::id)
                && of_a.text.get(range.clone()) == of_b.text.get(range1.clone())
        }
        (
            P::Glyphs {
                x,
                y,
                glyphs,
                color,
                clip,
            },
            P::Glyphs {
                x: x1,
                y: y1,
                glyphs: glyphs1,
                color: color1,
                clip: clip1,
            },
        ) => (x, y, glyphs.id(), color, clip) == (x1, y1, glyphs1.id(), color1, clip1),
        (
            P::Quad {
                rect,
                radii,
                color,
                opacity,
                clip,
            },
            P::Quad {
                rect: rect1,
                radii: radii1,
                color: color1,
                opacity: opacity1,
                clip: clip1,
            },
        ) => (rect, radii, color, opacity, clip) == (rect1, radii1, color1, opacity1, clip1),
        (
            P::Image { rect, clip, image },
            P::Image {
                rect: rect1,
                clip: clip1,
                image: image1,
            },
        ) => {
            (rect, clip, image.sampling) == (rect1, clip1, image1.sampling)
                && image.resource().id() == image1.resource().id()
        }
        (
            P::Surface {
                rect,
                clip,
                surface,
            },
            P::Surface {
                rect: rect1,
                clip: clip1,
                surface: surface1,
            },
        ) => {
            (rect, clip, surface.sampling) == (rect1, clip1, surface1.sampling)
                && surface.version() == surface1.version()
        }
        (
            P::Shape {
                rect,
                clip,
                shape,
                color,
            },
            P::Shape {
                rect: rect1,
                clip: clip1,
                shape: shape1,
                color: color1,
            },
        ) => (rect, clip, shape.id(), color) == (rect1, clip1, shape1.id(), color1),
        (
            P::Gradient {
                rect,
                radii,
                geometry,
                stops,
                opacity,
                clip,
            },
            P::Gradient {
                rect: rect1,
                radii: radii1,
                geometry: geometry1,
                stops: stops1,
                opacity: opacity1,
                clip: clip1,
            },
        ) => {
            (rect, radii, geometry, opacity, clip) == (rect1, radii1, geometry1, opacity1, clip1)
                && of_a.gradient_stops.get(stops.clone()) == of_b.gradient_stops.get(stops1.clone())
        }
        (
            P::Shadow {
                rect,
                radii,
                shadow,
                clip,
            },
            P::Shadow {
                rect: rect1,
                radii: radii1,
                shadow: shadow1,
                clip: clip1,
            },
        ) => (rect, radii, shadow, clip) == (rect1, radii1, shadow1, clip1),
        (
            P::Goo {
                rect,
                range,
                soft,
                halo,
                color,
                clip,
            },
            P::Goo {
                rect: rect1,
                range: range1,
                soft: soft1,
                halo: halo1,
                color: color1,
                clip: clip1,
            },
        ) => {
            (rect, soft, halo, color, clip) == (rect1, soft1, halo1, color1, clip1)
                && of_a.goo_shapes.get(range.clone()) == of_b.goo_shapes.get(range1.clone())
        }
        (
            P::BackdropBlur { bounds, blur },
            P::BackdropBlur {
                bounds: bounds1,
                blur: blur1,
            },
        ) => (bounds, blur) == (bounds1, blur1),
        (P::Transform(map), P::Transform(map1)) => map == map1,
        (P::LayerStart, P::LayerStart) => true,
        (
            P::RoundedStart { rect, radii },
            P::RoundedStart {
                rect: rect1,
                radii: radii1,
            },
        ) => (rect, radii) == (rect1, radii1),
        (P::LayerEnd { opacity }, P::LayerEnd { opacity: opacity1 }) => opacity == opacity1,
        _ => false,
    }
}
