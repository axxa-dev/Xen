//! The pixels the borrower has, and what is made of those it lacks.
use super::sum::Keyed;
use crate::{
    Digest,
    limits::{Bound, Limits},
    wire::{self, Error},
};
use std::collections::{HashMap, HashSet};
use xen::{Sampling, Surface};

/// Is given each message that has to go before the picture, in parts that belong together.
pub(super) type First<'a> = dyn FnMut(&[&[u8]]) + 'a;

/// Pixels up to this many go into the texture the borrower's glyphs are in: an icon, a thumbnail.
pub(super) const SMALL: u64 = 256 * 256;

/// The engine's identity for some pixels, the size they were brought to, and whether by taking single ones.
type Made = (usize, u32, u32, bool);
/// Digests that are kept besides two for each picture the borrower has.
const DIGESTS: usize = 1 << 10;

struct Image {
    digest: Digest,
    pixels: usize,
    /// Which picture spoke of it last, see [`Images::turn`].
    used: u32,
}

/// Pixels as an application has them.
#[derive(Clone, Copy)]
pub(super) enum Source<'a> {
    /// They never change under their identity.
    Picture(&'a xen::Picture),
    /// They are new with every version, and their colours are multiplied by their alpha.
    Surface(&'a Surface),
}

/// Pixels the borrower has.
pub(super) struct Crossed {
    pub name: u64,
    pub size: (u32, u32),
    /// They are the ones of the application, and were not made smaller for the place they are shown in.
    pub itself: bool,
}

/// What the borrower has, by the name the pieces use.
#[derive(Default)]
pub(super) struct Images {
    known: HashMap<u64, Image, Keyed>,
    digests: HashMap<Made, Digest, Keyed>,
    pixels: usize,
    /// Which picture is being written, counted from one, and how many images it speaks of, with how many pixels.
    turn: u32,
    spoken: (usize, usize),
    scratch: Vec<u8>,
}

/// What the pictures speak of that the borrower has and the one it gets.
pub(super) type InUse<'a> = [&'a [u64]; 2];

impl Images {
    /// Begins a picture.
    pub fn begin(&mut self) {
        self.turn = self.turn.wrapping_add(1).max(1);
        self.spoken = (0, 0);
    }

    /// Notes that the picture speaks of an image the borrower has.
    pub fn keep(&mut self, name: u64) {
        let turn = self.turn;
        if let Some(image) = self.known.get_mut(&name)
            && image.used != turn
        {
            image.used = turn;
            self.spoken.0 += 1;
            self.spoken.1 += image.pixels;
        }
    }

    /// Whether the picture may speak of one more. It gets half of what there may be: the other half is what the
    /// borrower shows until it has this one.
    fn fits(&self, pixels: usize, limits: &Limits) -> bool {
        self.spoken.0 < limits.images / 2 && self.spoken.1 + pixels <= limits.pictures / 2
    }

    /// The name of these pixels. If the borrower lacks them they are sent first, and what nothing shows any more is
    /// taken back where there is no room for them.
    pub fn name(
        &mut self,
        mut digest: Digest,
        size: (u32, u32),
        (pixels, multiplied): (&[u8], bool),
        limits: &Limits,
        in_use: InUse<'_>,
        first: &mut First<'_>,
    ) -> Result<u64, Error> {
        let count = size.0 as usize * size.1 as usize;
        let fits = self.fits(count, limits);
        while let Some(known) = self.known.get(&digest.short()) {
            if known.digest == digest {
                if known.used != self.turn && !fits {
                    return Err(Error::TooMuch(Bound::Pictures));
                }
                self.keep(digest.short());
                return Ok(digest.short());
            }
            // Others have the first eight bytes in common with it, which somebody took pains to find.
            digest = Digest::of(&[&digest.0]);
        }
        if !fits {
            return Err(Error::TooMuch(Bound::Pictures));
        }
        self.make_room(count, limits, in_use, first)?;
        first(&[&wire::image_head(digest, size, multiplied), pixels]);
        let image = Image {
            digest,
            pixels: count,
            // It is noted as spoken of below.
            used: 0,
        };
        self.known.insert(digest.short(), image);
        self.pixels += count;
        self.keep(digest.short());
        Ok(digest.short())
    }

    /// What crosses of the pixels of an application that are shown in so many of the borrower's. `None` if there are none
    /// to show.
    pub fn of(
        &mut self,
        source: Source<'_>,
        shown: (u32, u32),
        limits: &Limits,
        in_use: InUse<'_>,
        first: &mut First<'_>,
    ) -> Result<Option<Crossed>, Error> {
        let (identity, size, sampling, bytes) = match source {
            Source::Picture(image) => {
                let data = image.resource();
                (data.id(), image.size(), image.sampling, data.bytes())
            }
            Source::Surface(surface) => (
                surface.version(),
                surface.size(),
                surface.sampling,
                surface.bytes(),
            ),
        };
        if shown.0 == 0 || shown.1 == 0 || bytes.is_empty() {
            return Ok(None);
        }
        let Some(to) = crossing(size, shown, limits) else {
            return Err(Error::TooMuch(Bound::Pictures));
        };
        let made = (
            identity,
            to.0,
            to.1,
            to != size && sampling == Sampling::Nearest,
        );
        let known = self.digests.get(&made).copied();
        let count = to.0 as usize * to.1 as usize;
        if let Some(digest) = known
            && let Some(image) = self.known.get(&digest.short())
            && image.digest == digest
        {
            if image.used != self.turn && !self.fits(count, limits) {
                return Err(Error::TooMuch(Bound::Pictures));
            }
            self.keep(digest.short());
            return Ok(Some(Crossed {
                name: digest.short(),
                size: to,
                itself: to == size,
            }));
        }
        // Before the pixels are gone through for nothing.
        if !self.fits(count, limits) {
            return Err(Error::TooMuch(Bound::Pictures));
        }
        let mut scratch = std::mem::take(&mut self.scratch);
        let multiplied = matches!(source, Source::Surface(_));
        let (pixels, multiplied) = if to != size {
            let multiplied = smaller(bytes, size, to, sampling, multiplied, &mut scratch);
            (&scratch[..], multiplied)
        } else {
            (bytes, multiplied)
        };
        // Where nothing is seen through, it is the same either way.
        let multiplied = multiplied && !opaque(pixels);
        let digest = known.unwrap_or_else(|| {
            let sides = [to.0.to_le_bytes(), to.1.to_le_bytes()];
            match source {
                Source::Picture(_) => {
                    Digest::of(&[&[multiplied.into()], sides.as_flattened(), pixels])
                }
                // To digest pixels that come once would take longer than to send them. Which version they are says
                // as much.
                Source::Surface(_) => Digest::of(&[
                    b"live",
                    sides.as_flattened(),
                    &(identity as u64).to_le_bytes(),
                ]),
            }
        });
        let name = self.name(digest, to, (pixels, multiplied), limits, in_use, first);
        self.scratch = scratch;
        let name = name?;
        // An application that makes its pictures anew for every frame has another identity for the same pixels each time.
        // Those that are shown on are found again by their digest.
        if self.digests.len() > DIGESTS + 2 * self.known.len() {
            self.digests.clear();
        }
        // Under another digest than its own, a rare name is looked for anew each time.
        if name == digest.short() {
            self.digests.insert(made, digest);
        }
        Ok(Some(Crossed {
            name,
            size: to,
            itself: to == size,
        }))
    }

    /// Takes back pictures until there is room for one of so many pixels: those that were spoken of longest ago, and
    /// none that is shown.
    fn make_room(
        &mut self,
        count: usize,
        limits: &Limits,
        in_use: InUse<'_>,
        first: &mut First<'_>,
    ) -> Result<(), Error> {
        let full = |images: &Self, pixels: usize, most: usize| {
            images.pixels + count > pixels || images.known.len() + 1 > most
        };
        if !full(self, limits.pictures, limits.images) {
            return Ok(());
        }
        let in_use: HashSet<u64> = in_use.into_iter().flatten().copied().collect();
        let mut idle: Vec<(u32, u64)> = self
            .known
            .iter()
            .filter(|(name, _)| !in_use.contains(name))
            .map(|(name, image)| (image.used, *name))
            .collect();
        idle.sort_unstable();
        // A quarter more than is needed, so that this is not done for each of a row of new pictures.
        let (pixels, most) = (limits.pictures / 4 * 3, limits.images / 4 * 3);
        for (_, name) in idle {
            if !full(self, pixels, most) {
                break;
            }
            if let Some(image) = self.known.remove(&name) {
                self.pixels -= image.pixels;
                first(&[&wire::forget(image.digest)]);
            }
        }
        let known = &self.known;
        self.digests
            .retain(|_, digest| known.contains_key(&digest.short()));
        if full(self, limits.pictures, limits.images) {
            return Err(Error::TooMuch(Bound::Pictures));
        }
        Ok(())
    }
}

/// The size pixels cross at. A picture that is shown in less than half of its pixels crosses as small as it is shown,
/// which is what the engine would make of it first: whoever shows it goes through twice what is seen at most. One no
/// message has room for is halved until it has. `None` if there is no room for a single one of its pixels.
fn crossing(size: (u32, u32), shown: (u32, u32), limits: &Limits) -> Option<(u32, u32)> {
    let area = |(w, h): (u32, u32)| u64::from(w) * u64::from(h);
    let seen = (size.0.min(shown.0), size.1.min(shown.1));
    let mut to = if area(seen) * 2 <= area(size) {
        seen
    } else {
        size
    };
    let side = limits.side as u32;
    let most = limits.message.saturating_sub(wire::IMAGE_HEAD) / 4;
    let most = most.min(limits.picture) as u64;
    let fits = |to: (u32, u32)| area(to) <= most && to.0 <= side && to.1 <= side;
    while !fits(to) {
        if to == (1, 1) {
            return None;
        }
        to = (to.0.div_ceil(2), to.1.div_ceil(2));
    }
    Some(to)
}

pub(super) fn opaque(pixels: &[u8]) -> bool {
    let (pixels, _) = pixels.as_chunks::<4>();
    // In stretches, so that a large picture with a hole at its beginning is not gone through to the end.
    pixels
        .chunks(1024)
        .all(|some| some.iter().fold(255, |all, pixel| all & pixel[3]) == 255)
}

/// Colours multiplied by their alpha.
pub(super) fn multiplied(pixels: &[u8]) -> Vec<u8> {
    let mut out = pixels.to_vec();
    if !opaque(pixels) {
        let (pixels, _) = out.as_chunks_mut::<4>();
        for [colours @ .., alpha] in pixels {
            let whole = u32::from(*alpha);
            for colour in colours {
                *colour = ((u32::from(*colour) * whole + 127) / 255) as u8;
            }
        }
    }
    out
}

/// Makes pixels smaller as the engine does when it draws them small, and says whether the colours are multiplied by
/// their alpha then. Each new one is the mean of what it covers, weighted to the last part, and that is of multiplied
/// colours; or it is the one under its centre, as it was.
fn smaller(
    pixels: &[u8],
    from: (u32, u32),
    to: (u32, u32),
    sampling: Sampling,
    multiplied: bool,
    out: &mut Vec<u8>,
) -> bool {
    let [sw, sh, dw, dh] = [from.0, from.1, to.0, to.1].map(u64::from);
    out.clear();
    out.reserve((dw * dh * 4) as usize);
    let at = |x: u64, y: u64| {
        let i = ((y * sw + x) * 4) as usize;
        pixels
            .get(i..)
            .and_then(|rest| rest.first_chunk::<4>())
            .copied()
            .unwrap_or_default()
    };
    // The share of a source pixel in a new one, in parts both grids divide evenly, and all of these parts.
    let part =
        |i: u64, start: u64, end: u64, step: u64| end.min((i + 1) * step) - start.max(i * step);
    let whole = sw * sh;
    for y in 0..dh {
        // Where a centre lies on the line between two rows, the engine's rounding says which it is.
        let under = ((y as f32 + 0.5) / dh as f32 * sh as f32) as u64;
        for x in 0..dw {
            if sampling == Sampling::Nearest {
                out.extend_from_slice(&at((2 * x + 1) * sw / (2 * dw), under.min(sh - 1)));
                continue;
            }
            let (left, right) = (x * sw, (x + 1) * sw);
            let (top, bottom) = (y * sh, (y + 1) * sh);
            let mut sum = [0u64; 4];
            for sy in top / dh..bottom.div_ceil(dh) {
                let down = part(sy, top, bottom, dh);
                for sx in left / dw..right.div_ceil(dw) {
                    let [r, g, b, a] = at(sx, sy).map(u64::from);
                    let weight = down * part(sx, left, right, dw);
                    let ink = weight * if multiplied { 255 } else { a };
                    let more = [r * ink, g * ink, b * ink, a * weight];
                    sum.iter_mut()
                        .zip(more)
                        .for_each(|(sum, more)| *sum += more);
                }
            }
            let [r, g, b, a] = sum;
            let of = |c: u64| ((c + whole * 255 / 2) / (whole * 255)) as u8;
            out.extend_from_slice(&[of(r), of(g), of(b), ((a + whole / 2) / whole) as u8]);
        }
    }
    multiplied || sampling != Sampling::Nearest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_crosses_as_large_as_it_is_shown_and_never_larger_than_a_message() {
        let limits = Limits::default();
        let to = |size, shown, limits: &Limits| crossing(size, shown, limits).unwrap();
        assert_eq!(to((64, 64), (16, 16), &limits), (16, 16), "an icon");
        assert_eq!(to((64, 64), (48, 48), &limits), (64, 64));
        assert_eq!(to((4000, 3000), (400, 300), &limits), (400, 300));
        assert_eq!(to((1000, 1000), (900, 900), &limits), (1000, 1000));
        assert_eq!(to((4096, 4096), (4096, 4096), &limits), (2048, 2048));
        // Whatever of the three has no room for it.
        let (message, side) = (wire::IMAGE_HEAD + 4 * 64, 8.);
        for few in [
            Limits {
                picture: 64,
                ..limits.clone()
            },
            Limits {
                message,
                ..limits.clone()
            },
            Limits {
                side,
                ..limits.clone()
            },
        ] {
            assert_eq!(to((16, 16), (16, 16), &few), (8, 8), "{few:?}");
            assert_eq!(to((8, 8), (8, 8), &few), (8, 8), "{few:?}");
        }
        for none in [
            Limits {
                picture: 0,
                ..limits.clone()
            },
            Limits {
                message: wire::IMAGE_HEAD + 3,
                ..limits.clone()
            },
            Limits { side: 0., ..limits },
        ] {
            assert_eq!(crossing((100, 7), (100, 7), &none), None, "{none:?}");
        }
    }

    #[test]
    fn a_picture_that_is_made_anew_for_every_frame_crosses_once_and_is_kept_once() {
        let limits = Limits::default();
        let mut images = Images::default();
        let mut sent = 0;
        let mut shows = |images: &mut Images, picture: &xen::Picture| {
            images.begin();
            let source = Source::Picture(picture);
            let first = &mut |_: &[&[u8]]| sent += 1;
            let crossed = images.of(source, (4, 4), &limits, [&[], &[]], first);
            crossed.unwrap().unwrap().name
        };
        let picture = |shade| xen::Picture::rgba(4, 4, vec![shade; 4 * 4 * 4]).unwrap();
        let stays = picture(9);
        let name = shows(&mut images, &stays);
        for _ in 0..20_000 {
            let again = shows(&mut images, &picture(200));
            assert_ne!(again, name);
            assert_eq!(shows(&mut images, &stays), name);
        }
        assert_eq!(sent, 2);
        let kept = images.digests.len();
        assert!(kept <= DIGESTS + 6, "{kept} digests of two pictures");
    }

    #[test]
    fn smaller_pixels_are_the_mean_of_what_they_cover() {
        let mut out = Vec::new();
        // Black, and white that is hardly there. The colours of the mean are multiplied, whatever they were before.
        let straight = [0, 0, 0, 255, 255, 255, 255, 51];
        let multiplied = [0, 0, 0, 255, 51, 51, 51, 51];
        for (source, before) in [(straight, false), (multiplied, true)] {
            assert!(smaller(
                &source,
                (2, 1),
                (1, 1),
                Sampling::Area,
                before,
                &mut out
            ));
            assert_eq!(out, [26, 26, 26, 153]);
        }
        // One pixel taken out of five is what it was.
        let row: Vec<u8> = (0..5).flat_map(|v| [v, v, v, 255]).collect();
        assert!(!smaller(
            &row,
            (5, 1),
            (3, 1),
            Sampling::Nearest,
            false,
            &mut out
        ));
        assert_eq!([out[0], out[4], out[8]], [0, 2, 4]);
    }
}
