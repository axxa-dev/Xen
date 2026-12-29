//! The steps that make a picture, byte for byte. What writes a step stands beside what reads it.
//!
//! A step is a byte that says which it is, and what it needs. Rectangles are left, top, width and height; radii go
//! round from the top left; a colour is `0x00RRGGBB`.
//!
//! | Step | What follows |
//! |---|---|
//! | [`KEEP`] | From which piece of the picture it is a difference from, how many |
//! | [`KEEP_REGIONS`] | The same for described regions |
//! | [`MASK`] | The pixels of a letter or a drawing: coverage or colours, width, height, and they. The first since the last whole picture is number 0, the next 1 |
//! | [`RUN`] | The letters of a text, each a mask and its place in pixels. Numbered the same way. A drawing is one letter |
//! | [`REGION`] | A described region: role, bounds, value, how many regions before it the one around it is, blocked, name |
//! | [`NOTHING`] | A piece that draws nothing |
//! | the others | A piece that is drawn |
//!
//! A piece has the same bytes in every message that has it, so what is the same is found by its bytes. What it speaks
//! of is named: a face by its place among those both sides have, pixels by the first eight bytes of their digest, a mask
//! and a run by their number.
//!
//! A text is one that its face draws itself, with letters like those of others: `picture/own.rs` says which are. The
//! borrower refuses every other one, and the lender sends a run in its place.
use super::{
    Error,
    bytes::{Bytes, Put},
    keys,
};
use crate::{
    limits::{Bound, Limits},
    picture::{Behind, Masks},
};
use xen::{
    Blur, Glyphs, GradientGeometry, GradientStop, Mask, Painting, Picture, Primitive, Radii, Rect,
    Region, Resource, Role, Sampling, Shadow, Surface, Transform, Value,
};

pub(crate) const KEEP: u8 = 1;
pub(crate) const KEEP_REGIONS: u8 = 2;
pub(crate) const REGION: u8 = 3;
pub(crate) const MASK: u8 = 4;
pub(crate) const RUN: u8 = 5;
pub(crate) const NOTHING: u8 = 16;
const QUAD: u8 = 17;
const TEXT: u8 = 18;
const GLYPHS: u8 = 19;
const IMAGE: u8 = 20;
const GRADIENT: u8 = 21;
const SHADOW: u8 = 22;
const GOO: u8 = 23;
const BACKDROP: u8 = 24;
const TRANSFORM: u8 = 25;
const LAYER: u8 = 26;
const ROUNDED: u8 = 27;
const END: u8 = 28;

/// Bytes of one letter of a run: which mask, and how many pixels to the right and down.
const LETTER: usize = 6;

/// A face both sides have.
#[derive(Clone)]
pub(crate) enum Shared {
    /// The one the engine was built with.
    Unnamed {
        /// Its bold cut.
        bold: bool,
    },
    /// One the application has.
    Named(Resource),
}

/// Pixels that crossed, as the borrower's renderer keeps them.
pub(crate) enum Pixels {
    /// In one texture with the glyphs.
    Shared(Picture),
    /// In a texture of their own.
    Alone(Surface),
}

/// A text as the masks of its letters.
pub(crate) struct Run {
    pub glyphs: Glyphs,
    /// All of them together, wherever the run is painted.
    pub masks: Masks,
}
impl Run {
    /// What a run of so many letters counts against [`Limits::runs`].
    pub fn weight(letters: usize) -> usize {
        letters + 4
    }
}

/// How many masks can be spoken of: a letter has two bytes to say which it is.
pub(crate) const MASKS: usize = 1 << 16;

/// What the pieces of a picture speak of.
pub(crate) struct Known<'a, 'p> {
    pub faces: &'a [Shared],
    pub picture: &'a dyn Fn(u64) -> Option<&'p Pixels>,
    pub runs: &'a [Run],
}

pub(crate) fn put_keep(step: u8, from: usize, count: usize, out: &mut Vec<u8>) {
    out.u8(step);
    out.count(from);
    out.count(count);
}

/// Has the last step, a `KEEP`, keep one more.
pub(crate) fn keep_more(at: usize, count: usize, out: &mut [u8]) {
    if let Some(to) = out.get_mut(at + 5..at + 9) {
        to.copy_from_slice(&u32::try_from(count).unwrap_or(u32::MAX).to_le_bytes());
    }
}

/// Reads what follows the byte of a `KEEP`: the places to keep of `all` there are.
pub(crate) fn keep(bytes: &mut Bytes<'_>, all: usize) -> Result<std::ops::Range<usize>, Error> {
    let (from, count) = (bytes.u32()? as usize, bytes.u32()? as usize);
    if count == 0 {
        return Err(Error::Number);
    }
    let to = from.checked_add(count).filter(|to| *to <= all);
    Ok(from..to.ok_or(Error::Missing)?)
}

/// Writes a piece. `link` is what stands for the part that does not cross with it: the place of the face of a text,
/// the name of the pixels of an image, the number of a run.
pub(crate) fn put_piece(one: &Primitive, painting: &Painting, link: u64, out: &mut Vec<u8>) {
    match one {
        // Paint without any strength is what stands for a piece that cannot be drawn. A drawing crosses as a run with its
        // mask.
        Primitive::Quad { opacity: 0., .. } | Primitive::Shape { .. } => out.u8(NOTHING),
        Primitive::Quad {
            rect,
            radii,
            color,
            opacity,
            clip,
        } => {
            out.u8(QUAD);
            out.rect(*rect);
            out.four(radii.0);
            out.u32(*color);
            out.f32(*opacity);
            out.rect(*clip);
        }
        Primitive::Text {
            x,
            y,
            size,
            bold,
            typeface: _,
            ligatures,
            weight,
            slant,
            range,
            color,
            clip,
        } => {
            let text = painting.text.get(range.clone()).unwrap_or_default();
            out.u8(TEXT);
            out.u16(link as u16);
            out.u8(u8::from(*bold) | u8::from(*ligatures) << 1);
            out.u16(*weight);
            out.four([*x, *y, *size, *slant]);
            out.u32(*color);
            out.rect(*clip);
            out.block(text.as_bytes());
        }
        Primitive::Image { rect, clip, .. } | Primitive::Surface { rect, clip, .. } => {
            let sampling = match one {
                Primitive::Image { image, .. } => image.sampling,
                Primitive::Surface { surface, .. } => surface.sampling,
                _ => Sampling::default(),
            };
            out.u8(IMAGE);
            out.u64(link);
            out.u8(match sampling {
                Sampling::Nearest => 2,
                _ => 1,
            });
            out.rect(*rect);
            out.rect(*clip);
        }
        Primitive::Glyphs {
            x, y, color, clip, ..
        } => put_glyphs(link as u32, (*x, *y), *color, *clip, out),
        Primitive::Gradient {
            rect,
            radii,
            geometry,
            stops,
            opacity,
            clip,
        } => {
            out.u8(GRADIENT);
            out.rect(*rect);
            out.four(radii.0);
            out.f32(*opacity);
            out.rect(*clip);
            match geometry {
                GradientGeometry::Linear { start, end } => {
                    out.u8(1);
                    out.pair(*start);
                    out.pair(*end);
                }
                GradientGeometry::Radial { center, radius } => {
                    out.u8(2);
                    out.pair(*center);
                    out.f32(*radius);
                }
            }
            let stops = painting.gradient_stops.get(stops.clone());
            let stops = stops.unwrap_or_default();
            out.count(stops.len());
            for stop in stops {
                out.f32(stop.position);
                out.u32(stop.color);
                out.f32(stop.opacity);
            }
        }
        Primitive::Shadow {
            rect,
            radii,
            shadow,
            clip,
        } => {
            out.u8(SHADOW);
            out.rect(*rect);
            out.four(radii.0);
            out.pair(shadow.offset);
            out.pair((shadow.blur, shadow.spread));
            out.u32(shadow.color);
            out.f32(shadow.opacity);
            out.flag(shadow.inset);
            out.rect(*clip);
        }
        Primitive::Goo {
            rect,
            range,
            soft,
            halo,
            color,
            clip,
        } => {
            out.u8(GOO);
            out.rect(*rect);
            out.pair((*soft, *halo));
            out.u32(*color);
            out.rect(*clip);
            let bodies = painting.goo_shapes.get(range.clone()).unwrap_or_default();
            out.count(bodies.len());
            for (body, radius) in bodies {
                out.rect(*body);
                out.f32(*radius);
            }
        }
        Primitive::BackdropBlur { bounds, blur } => {
            out.u8(BACKDROP);
            out.rect(*bounds);
            out.f32(blur.sigma);
            out.u8(blur.downsample as u8);
        }
        Primitive::Transform(map) => {
            out.u8(TRANSFORM);
            out.f32(map.scale);
            out.pair(map.translation);
        }
        Primitive::LayerStart => out.u8(LAYER),
        Primitive::RoundedStart { rect, radii } => {
            out.u8(ROUNDED);
            out.rect(*rect);
            out.four(radii.0);
        }
        Primitive::LayerEnd { opacity } => {
            out.u8(END);
            out.f32(*opacity);
        }
    }
}

/// Writes a run of masks as a piece: which one, the point it is painted from, the ink and the clip.
pub(crate) fn put_glyphs(run: u32, at: (f32, f32), ink: u32, clip: Rect, out: &mut Vec<u8>) {
    out.u8(GLYPHS);
    out.u32(run);
    out.pair(at);
    out.u32(ink);
    out.rect(clip);
}

/// Reads what follows the byte of a piece, and says what stands behind it. The numbers are as they stand there; see
/// [`sound`](crate::picture::sound). A text, stops and bodies go to the end of those of `painting`.
pub(crate) fn piece(
    step: u8,
    bytes: &mut Bytes<'_>,
    known: &Known<'_, '_>,
    limits: &Limits,
    painting: &mut Painting,
) -> Result<(Primitive, Behind), Error> {
    let mut behind = Behind::Nothing;
    let one = match step {
        NOTHING => NOTHING_PAINTED,
        QUAD => Primitive::Quad {
            rect: bytes.rect()?,
            radii: Radii(bytes.four()?),
            color: bytes.u32()?,
            opacity: bytes.f32()?,
            clip: bytes.rect()?,
        },
        TEXT => {
            let face = known.faces.get(usize::from(bytes.u16()?));
            let flags = bytes.u8()?;
            if flags > 3 {
                return Err(Error::Unknown(flags.into()));
            }
            let weight = bytes.u16()?;
            let [x, y, size, slant] = bytes.four()?;
            let color = bytes.u32()?;
            let clip = bytes.rect()?;
            let start = painting.text.len();
            let room = limits.letters.saturating_sub(start);
            let text = bytes.text(room, Bound::Letters)?;
            let (typeface, bold) = match face.ok_or(Error::Missing)? {
                Shared::Unnamed { bold } => (None, *bold),
                Shared::Named(face) => (Some(face.clone()), flags & 1 != 0),
            };
            painting.text.push_str(text);
            Primitive::Text {
                x,
                y,
                size,
                bold,
                typeface,
                ligatures: flags & 2 != 0,
                weight,
                slant,
                range: start..painting.text.len(),
                color,
                clip,
            }
        }
        GLYPHS => {
            let run = known.runs.get(bytes.u32()? as usize);
            let run = run.ok_or(Error::Missing)?;
            let (x, y) = bytes.pair()?;
            behind = Behind::Masks(Masks {
                at: (x, y),
                ..run.masks
            });
            Primitive::Glyphs {
                x,
                y,
                glyphs: run.glyphs.clone(),
                color: bytes.u32()?,
                clip: bytes.rect()?,
            }
        }
        IMAGE => {
            let pixels = (known.picture)(bytes.u64()?).ok_or(Error::Missing)?;
            let sampling = match bytes.u8()? {
                1 => Sampling::Area,
                2 => Sampling::Nearest,
                other => return Err(Error::Unknown(other.into())),
            };
            let (rect, clip) = (bytes.rect()?, bytes.rect()?);
            let (width, height) = match pixels {
                Pixels::Shared(image) => image.size(),
                Pixels::Alone(surface) => surface.size(),
            };
            behind = Behind::Pixels(width, height);
            match pixels {
                Pixels::Shared(image) => Primitive::Image {
                    rect,
                    clip,
                    image: image.clone().sampling(sampling),
                },
                Pixels::Alone(surface) => Primitive::Surface {
                    rect,
                    clip,
                    surface: surface.clone().sampling(sampling),
                },
            }
        }
        GRADIENT => {
            let rect = bytes.rect()?;
            let radii = Radii(bytes.four()?);
            let opacity = bytes.f32()?;
            let clip = bytes.rect()?;
            let geometry = match bytes.u8()? {
                1 => GradientGeometry::Linear {
                    start: bytes.pair()?,
                    end: bytes.pair()?,
                },
                2 => GradientGeometry::Radial {
                    center: bytes.pair()?,
                    radius: bytes.f32()?,
                },
                other => return Err(Error::Unknown(other.into())),
            };
            let start = painting.gradient_stops.len();
            let room = limits.stops.saturating_sub(start);
            for _ in 0..bytes.count(12, room, Bound::Stops)? {
                painting.gradient_stops.push(GradientStop {
                    position: bytes.f32()?,
                    color: bytes.u32()?,
                    opacity: bytes.f32()?,
                });
            }
            Primitive::Gradient {
                rect,
                radii,
                geometry,
                stops: start..painting.gradient_stops.len(),
                opacity,
                clip,
            }
        }
        SHADOW => {
            let rect = bytes.rect()?;
            let radii = Radii(bytes.four()?);
            let offset = bytes.pair()?;
            let (blur, spread) = bytes.pair()?;
            Primitive::Shadow {
                rect,
                radii,
                shadow: Shadow {
                    offset,
                    blur,
                    spread,
                    color: bytes.u32()?,
                    opacity: bytes.f32()?,
                    inset: bytes.flag()?,
                },
                clip: bytes.rect()?,
            }
        }
        GOO => {
            let rect = bytes.rect()?;
            let (soft, halo) = bytes.pair()?;
            let color = bytes.u32()?;
            let clip = bytes.rect()?;
            let start = painting.goo_shapes.len();
            let room = limits.bodies.saturating_sub(start);
            for _ in 0..bytes.count(20, room, Bound::Bodies)? {
                painting.goo_shapes.push((bytes.rect()?, bytes.f32()?));
            }
            Primitive::Goo {
                rect,
                range: start..painting.goo_shapes.len(),
                soft,
                halo,
                color,
                clip,
            }
        }
        BACKDROP => Primitive::BackdropBlur {
            bounds: bytes.rect()?,
            blur: Blur {
                sigma: bytes.f32()?,
                downsample: bytes.u8()?.into(),
            },
        },
        TRANSFORM => Primitive::Transform(Transform {
            scale: bytes.f32()?,
            translation: bytes.pair()?,
        }),
        LAYER => Primitive::LayerStart,
        ROUNDED => Primitive::RoundedStart {
            rect: bytes.rect()?,
            radii: Radii(bytes.four()?),
        },
        END => Primitive::LayerEnd {
            opacity: bytes.f32()?,
        },
        other => return Err(Error::Unknown(other.into())),
    };
    Ok((one, behind))
}

/// Paint without any strength: what stands for a piece that cannot be drawn.
pub(crate) const NOTHING_PAINTED: Primitive = Primitive::Quad {
    rect: Rect::new(0., 0., 0., 0.),
    radii: Radii([0.; 4]),
    color: 0,
    opacity: 0.,
    clip: Rect::new(0., 0., 0., 0.),
};

pub(crate) fn put_mask(
    (width, height): (u32, u32),
    coloured: bool,
    pixels: &[u8],
    out: &mut Vec<u8>,
) {
    out.u8(MASK);
    out.u8(if coloured { 2 } else { 1 });
    // No mask has a side that needs more.
    out.u16(width as u16);
    out.u16(height as u16);
    out.bytes(pixels);
}

/// Reads what follows the byte of a `MASK` where there are so many already, and so many bytes left for it.
pub(crate) fn mask(bytes: &mut Bytes<'_>, before: usize, left: usize) -> Result<Mask, Error> {
    let coloured = match bytes.u8()? {
        1 => false,
        2 => true,
        other => return Err(Error::Unknown(other.into())),
    };
    let (width, height) = (u32::from(bytes.u16()?), u32::from(bytes.u16()?));
    let len = u64::from(width) * u64::from(height) * if coloured { 4 } else { 1 };
    if len > left as u64 || before >= MASKS {
        return Err(Error::TooMuch(Bound::Masks));
    }
    let pixels = bytes.slice(len as usize)?;
    let mask = if coloured {
        Mask::rgba(width, height, pixels)
    } else {
        Mask::coverage(width, height, pixels)
    };
    mask.ok_or(Error::Number)
}

/// Writes the letters of a run: the number of the mask of each, and its place.
pub(crate) fn put_run(letters: impl ExactSizeIterator<Item = (u16, i16, i16)>, out: &mut Vec<u8>) {
    out.u8(RUN);
    out.count(letters.len());
    out.reserve(letters.len() * LETTER);
    for (mask, x, y) in letters {
        let ([a, b], [c, d], [e, f]) = (mask.to_le_bytes(), x.to_le_bytes(), y.to_le_bytes());
        out.bytes(&[a, b, c, d, e, f]);
    }
}

/// Reads what follows the byte of a `RUN`, which may [weigh](Run::weight) so much.
pub(crate) fn run(bytes: &mut Bytes<'_>, masks: &[Mask], left: usize) -> Result<Run, Error> {
    let most = left.checked_sub(Run::weight(0));
    let most = most.ok_or(Error::TooMuch(Bound::Runs))?;
    let count = bytes.count(LETTER, most, Bound::Runs)?;
    let (letters, _) = bytes.slice(count * LETTER)?.as_chunks::<LETTER>();
    let Some(first) = masks.first() else {
        return Err(Error::Missing);
    };
    let (mut missing, mut all) = (letters.is_empty(), Masks::default());
    // Whatever stands there, so many are made: then the memory for them is asked for once.
    let glyphs = Glyphs::new(letters.iter().map(|&[a, b, c, d, e, f]| {
        let mask = masks.get(usize::from(u16::from_le_bytes([a, b])));
        missing |= mask.is_none();
        let mask = mask.unwrap_or(first);
        let place = |of: [u8; 2]| i32::from(i16::from_le_bytes(of));
        let at = (place([c, d]), place([e, f]));
        all.put(at, mask.size());
        (mask.clone(), at)
    }));
    if missing {
        Err(Error::Missing)
    } else {
        Ok(Run { glyphs, masks: all })
    }
}

/// Writes the region at `index`, with a name no longer than `most` bytes.
pub(crate) fn put_region(region: &Region, index: usize, most: usize, out: &mut Vec<u8>) {
    out.u8(REGION);
    out.u8(keys::role(region.role));
    out.rect(region.bounds);
    match region.value {
        Value::None => out.u8(1),
        Value::On(false) => out.u8(2),
        Value::On(true) => out.u8(3),
        Value::Selected(false) => out.u8(4),
        Value::Selected(true) => out.u8(5),
        Value::Number { value, min, max } => {
            out.u8(6);
            out.f32(value);
            out.pair((min, max));
        }
    }
    out.count(back(region, index));
    out.flag(region.blocked);
    let mut end = region.name.len().min(most);
    while !region.name.is_char_boundary(end) {
        end -= 1;
    }
    out.block(&region.name.as_bytes()[..end]);
}

/// How many regions before the one at `index` the one around it is; zero for none. It stays the same when others
/// are put before both.
pub(crate) fn back(region: &Region, index: usize) -> usize {
    region
        .parent
        .and_then(|parent| index.checked_sub(parent))
        .unwrap_or(0)
}

/// Finds the region around the one at `index` by the way back to it.
pub(crate) fn around(back: usize, index: usize) -> Result<Option<usize>, Error> {
    match back {
        0 => Ok(None),
        back => index.checked_sub(back).map(Some).ok_or(Error::Missing),
    }
}

/// Reads what follows the byte of a `REGION`: the region without its name, and the name.
pub(crate) fn region<'a>(
    bytes: &mut Bytes<'a>,
    index: usize,
    limits: &Limits,
) -> Result<(Region, &'a str), Error> {
    let number = |v: f32| (v.abs() <= limits.far).then_some(v).ok_or(Error::Number);
    let role = keys::role_of(bytes.u8()?).unwrap_or(Role::Group);
    let bounds = bytes.rect()?;
    for v in [bounds.x, bounds.y, bounds.w, bounds.h] {
        number(v)?;
    }
    if bounds.w < 0. || bounds.h < 0. {
        return Err(Error::Number);
    }
    let value = match bytes.u8()? {
        1 => Value::None,
        2 => Value::On(false),
        3 => Value::On(true),
        4 => Value::Selected(false),
        5 => Value::Selected(true),
        6 => Value::Number {
            value: number(bytes.f32()?)?,
            min: number(bytes.f32()?)?,
            max: number(bytes.f32()?)?,
        },
        other => return Err(Error::Unknown(other.into())),
    };
    let parent = around(bytes.u32()? as usize, index)?;
    let blocked = bytes.flag()?;
    let name = bytes.text(limits.label, Bound::Label)?;
    let region = Region {
        role,
        bounds,
        value,
        parent,
        blocked,
        name: String::new(),
    };
    Ok((region, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes as they are written here: two digits each, and spaces where they help.
    fn bytes(hex: &str) -> Vec<u8> {
        let hex = hex.replace(' ', "");
        let pair = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).unwrap();
        (0..hex.len()).step_by(2).map(pair).collect()
    }

    /// Numbers as the steps have them: 1, 2, 4 and 8, and from nothing 8 by 4.
    const ONE: &str = "0000803f";
    const RECT: &str = "00000000 00000000 00000041 00008040";
    const WIDE: Rect = Rect::new(0., 0., 8., 4.);

    /// One example of every piece, what stands for the part that crosses by itself, and the bytes.
    fn pieces(painting: &mut Painting, run: &Glyphs) -> Vec<(Primitive, u64, String)> {
        painting.text = "né".into();
        painting.goo_shapes = vec![(WIDE, 1.)];
        painting.gradient_stops = vec![
            GradientStop::new(0., 0xff, 1.),
            GradientStop::new(1., 0xff00, 0.),
        ];
        let picture = Picture::rgba(1, 1, [9; 4]).unwrap();
        let radii = Radii([1., 2., 4., 8.]);
        let four = format!("{ONE} 00000040 00008040 00000041");
        let quad = |opacity| Primitive::Quad {
            rect: WIDE,
            radii,
            color: 0x12_3456,
            opacity,
            clip: WIDE,
        };
        let text = |typeface, bold| Primitive::Text {
            x: 1.,
            y: 2.,
            size: 8.,
            bold,
            typeface,
            ligatures: true,
            weight: 700,
            slant: 4.,
            range: 0..3,
            color: 0x12_3456,
            clip: WIDE,
        };
        let image = |sampling| Primitive::Image {
            rect: WIDE,
            clip: WIDE,
            image: picture.clone().sampling(sampling),
        };
        let ramp = |geometry| Primitive::Gradient {
            rect: WIDE,
            radii,
            geometry,
            stops: 0..2,
            opacity: 1.,
            clip: WIDE,
        };
        let stops = format!("02000000 00000000 ff000000 {ONE} {ONE} 00ff0000 00000000");
        let named = Resource::embedded(b"a face");
        vec![
            (
                quad(1.),
                0,
                format!("11 {RECT} {four} 56341200 {ONE} {RECT}"),
            ),
            (
                text(None, true),
                0,
                format!(
                    "12 0000 03 bc02 {ONE} 00000040 00000041 00008040 56341200 {RECT} 03000000 6ec3a9"
                ),
            ),
            (
                text(Some(named), false),
                1,
                format!(
                    "12 0100 02 bc02 {ONE} 00000040 00000041 00008040 56341200 {RECT} 03000000 6ec3a9"
                ),
            ),
            (
                Primitive::Glyphs {
                    x: 1.,
                    y: 2.,
                    glyphs: run.clone(),
                    color: 0x12_3456,
                    clip: WIDE,
                },
                1,
                format!("13 01000000 {ONE} 00000040 56341200 {RECT}"),
            ),
            (
                image(Sampling::Area),
                0x0807_0605_0403_0201,
                format!("14 0102030405060708 01 {RECT} {RECT}"),
            ),
            (
                image(Sampling::Nearest),
                0x0807_0605_0403_0201,
                format!("14 0102030405060708 02 {RECT} {RECT}"),
            ),
            (
                ramp(GradientGeometry::Linear {
                    start: (1., 2.),
                    end: (4., 8.),
                }),
                0,
                format!("15 {RECT} {four} {ONE} {RECT} 01 {four} {stops}"),
            ),
            (
                ramp(GradientGeometry::Radial {
                    center: (1., 2.),
                    radius: 4.,
                }),
                0,
                format!("15 {RECT} {four} {ONE} {RECT} 02 {ONE} 00000040 00008040 {stops}"),
            ),
            (
                Primitive::Shadow {
                    rect: WIDE,
                    radii,
                    shadow: Shadow {
                        offset: (1., 2.),
                        blur: 4.,
                        spread: 8.,
                        color: 0x12_3456,
                        opacity: 1.,
                        inset: true,
                    },
                    clip: WIDE,
                },
                0,
                format!("16 {RECT} {four} {four} 56341200 {ONE} 01 {RECT}"),
            ),
            (
                Primitive::Goo {
                    rect: WIDE,
                    range: 0..1,
                    soft: 2.,
                    halo: 1.,
                    color: 0x12_3456,
                    clip: WIDE,
                },
                0,
                format!("17 {RECT} 00000040 {ONE} 56341200 {RECT} 01000000 {RECT} {ONE}"),
            ),
            (
                Primitive::BackdropBlur {
                    bounds: WIDE,
                    blur: Blur {
                        sigma: 2.,
                        downsample: 4,
                    },
                },
                0,
                format!("18 {RECT} 00000040 04"),
            ),
            (
                Primitive::Transform(Transform {
                    scale: 2.,
                    translation: (4., 8.),
                }),
                0,
                "19 00000040 00008040 00000041".into(),
            ),
            (Primitive::LayerStart, 0, "1a".into()),
            (
                Primitive::RoundedStart { rect: WIDE, radii },
                0,
                format!("1b {RECT} {four}"),
            ),
            (Primitive::LayerEnd { opacity: 1. }, 0, format!("1c {ONE}")),
            (quad(0.), 0, "10".into()),
        ]
    }

    #[test]
    fn every_step_keeps_its_bytes() {
        let limits = Limits::default();
        let mask = Mask::coverage(2, 1, [0, 255]).unwrap();
        let coloured = Mask::rgba(1, 1, [1, 2, 3, 4]).unwrap();
        let run = Glyphs::new([(coloured.clone(), (0, 0)), (mask.clone(), (3, -1))]);
        // Both of them together: three pixels, from the first to the end of the second.
        let masks = Masks {
            letters: 2,
            pixels: 3,
            at: (0., 0.),
            edges: [0, -1, 5, 1],
        };

        let mut painting = Painting::default();
        let pieces = pieces(&mut painting, &run);
        let faces = [
            Shared::Unnamed { bold: true },
            Shared::Named(Resource::embedded(b"a face")),
        ];
        let picture = Pixels::Shared(Picture::rgba(1, 1, [9; 4]).unwrap());
        let of = |name| (name == 0x0807_0605_0403_0201).then_some(&picture);
        let runs = [&run, &run].map(|run| Run {
            glyphs: run.clone(),
            masks,
        });
        let known = Known {
            faces: &faces,
            picture: &of,
            runs: &runs,
        };
        for (one, link, hex) in &pieces {
            let mut out = Vec::new();
            put_piece(one, &painting, *link, &mut out);
            assert_eq!(out, bytes(hex), "{hex}");
            // What is read is written as the same bytes again, and nothing is left.
            let (step, rest) = out.split_first().unwrap();
            let (mut rest, mut read) = (Bytes(rest), Painting::default());
            let (made, behind) = piece(*step, &mut rest, &known, &limits, &mut read).unwrap();
            assert!(rest.is_empty(), "{hex}");
            let expected = match one {
                Primitive::Glyphs { x, y, .. } => Behind::Masks(Masks {
                    at: (*x, *y),
                    ..masks
                }),
                Primitive::Image { .. } => Behind::Pixels(1, 1),
                _ => Behind::Nothing,
            };
            assert_eq!(behind, expected);
            let mut again = Vec::new();
            put_piece(&made, &read, *link, &mut again);
            assert_eq!(again, out, "{hex}");
        }

        let mut out = Vec::new();
        put_keep(KEEP, 1, 2, &mut out);
        put_keep(KEEP_REGIONS, 3, 4, &mut out);
        assert_eq!(out, bytes("01 01000000 02000000 02 03000000 04000000"));
        assert_eq!(keep(&mut Bytes(&out[1..]), 3), Ok(1..3));

        out.clear();
        put_mask(mask.size(), false, mask.resource().bytes(), &mut out);
        put_mask(coloured.size(), true, coloured.resource().bytes(), &mut out);
        assert_eq!(out, bytes("04 01 0200 0100 00ff 04 02 0100 0100 01020304"));
        let read = super::mask(&mut Bytes(&out[1..]), 0, 2).unwrap();
        assert_eq!((read.size(), read.coloured()), ((2, 1), false));

        out.clear();
        put_run([(1, 0, 0), (0, 3, -1)].into_iter(), &mut out);
        assert_eq!(out, bytes("05 02000000 0100 0000 0000 0000 0300 ffff"));
        let read = super::run(&mut Bytes(&out[1..]), &[mask, coloured], 6).unwrap();
        assert_eq!(read.masks, masks);
        let places: Vec<_> = read
            .glyphs
            .masks()
            .iter()
            .map(|one| (one.0.size(), one.1))
            .collect();
        assert_eq!(places, [((1, 1), (0, 0)), ((2, 1), (3, -1))]);

        for (value, hex) in [
            (Value::None, "01".to_owned()),
            (Value::On(false), "02".into()),
            (Value::On(true), "03".into()),
            (Value::Selected(false), "04".into()),
            (Value::Selected(true), "05".into()),
            (
                Value::Number {
                    value: 1.,
                    min: 2.,
                    max: 4.,
                },
                format!("06 {ONE} 00000040 00008040"),
            ),
        ] {
            let region = Region {
                role: Role::Group,
                bounds: WIDE,
                value,
                parent: Some(1),
                blocked: true,
                name: "né".into(),
            };
            out.clear();
            put_region(&region, 3, 3, &mut out);
            let role = keys::role(Role::Group);
            let expected = format!("03 {role:02x} {RECT} {hex} 02000000 01 03000000 6ec3a9");
            assert_eq!(out, bytes(&expected), "{value:?}");
            let (read, name) = super::region(&mut Bytes(&out[1..]), 3, &limits).unwrap();
            assert_eq!(
                (Region {
                    name: name.into(),
                    ..read
                }),
                region
            );
        }
    }
}
