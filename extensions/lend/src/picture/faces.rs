//! Which faces an application can draw text in, and how two applications find out that they have the same.
use super::own;
use crate::{Digest, wire::Error, wire::paint::Shared};
use xen::{Label, Resource, Typeface};

/// Letters whose widths, one after the other and beside each other, tell what the engine makes of a face: pairs that
/// are moved together, ligatures, marks, signs.
const SAMPLES: [&str; 4] = [
    "AVAToWaYLTPA Rave Type fi ffl kyrie eleison.",
    "abcdefghijklmnopqrstuvwxyz ABCDEFGHIJKLMNOPQRSTUVWXYZ",
    "0123456789 +-*/=<>()[]{}#%&@!?.,:;'\"|~^_ -> => != === <!--",
    "ăâîșț éèüñç ßØÅ ΑΩλπ Жяй – — … „”“«» €£ ←→ ─│┌",
];
/// Large enough that no width is lost in rounding.
const SIZE: f32 = 100.;

/// The font faces an application can draw a lent view with, and the digests they are known by.
///
/// A font file never crosses. A text crosses as text where both applications have its face, and as pixels where they
/// do not. The digest is made of the file and of the widths the engine gives to a few lines of text, so two versions
/// of the engine that would set the same file differently do not take it for the same. That of the face the engine was
/// built with is made of the widths and of the letters it has.
#[derive(Clone, Default)]
pub struct Faces(Vec<Face>);

#[derive(Clone)]
struct Face {
    digest: Digest,
    kind: Kind,
    /// Whether it [draws every plain letter](own::is_plain).
    plain: bool,
}
impl Face {
    fn new(digest: Digest, kind: Kind) -> Self {
        Self {
            digest,
            plain: own::is_plain(&kind),
            kind,
        }
    }
}
#[derive(Clone)]
pub(super) enum Kind {
    /// A cut of the one the engine was built with.
    Unnamed { bold: bool },
    /// One of the application's, without a weight or a lean.
    Named(Typeface),
}
impl Kind {
    /// The engine's identity of it.
    pub fn id(&self) -> usize {
        match self {
            Self::Unnamed { bold } => own::identity(None, *bold),
            Self::Named(face) => own::identity(Some(&face.clone().into()), false),
        }
    }
}

impl Faces {
    /// The face the engine was built with, regular and bold, if it was built with one. Every text without a face of
    /// its own is drawn in it.
    pub fn new() -> Self {
        let cut = |bold: bool| {
            let measured = SAMPLES.map(|text| {
                let label = Label::new(text, SIZE, 0);
                let size = if bold { label.bold() } else { label }.measure();
                [size.width, size.height]
            });
            // No width at all: there is no such face.
            if measured[0][0] <= 0. {
                return None;
            }
            let digest = unnamed(bold, measured, &own::lacking(bold));
            Some(Face::new(digest, Kind::Unnamed { bold }))
        };
        Self([false, true].into_iter().filter_map(cut).collect())
    }

    /// Adds a face the application has. Reads all of its file, so do it when lending is turned on and not for a frame.
    /// Weight, slant and ligatures belong to a text, not to the face.
    ///
    /// One that has letters in colours of their own is left out: they are pictures, and cross as the pixels they are.
    pub fn add(&mut self, face: &Typeface) {
        let resource = Resource::from(face.clone());
        if has_colours(&resource) {
            return;
        }
        let plain = face.clone().weight(0).slant(0.).ligatures(true);
        let measured = SAMPLES.map(|text| {
            let size = plain.measure(text, SIZE);
            [size.width, size.height]
        });
        let digest = Digest::of(&[
            b"xen face",
            &resource.index().to_le_bytes(),
            resource.bytes(),
            &widths(measured),
        ]);
        if self.0.iter().all(|known| known.digest != digest) {
            self.0.push(Face::new(digest, Kind::Named(plain)));
        }
    }

    /// The digests to tell the other side.
    pub fn digests(&self) -> Vec<Digest> {
        self.0.iter().map(|face| face.digest).collect()
    }

    /// Those of `theirs` that are here too. This list is what the two agree on: the texts of a picture name their face
    /// by its place in it.
    pub fn both(&self, theirs: &[Digest]) -> Vec<Digest> {
        let mut both = Vec::new();
        for digest in theirs {
            if self.find(digest).is_some() && !both.contains(digest) {
                both.push(*digest);
            }
        }
        both
    }

    fn find(&self, digest: &Digest) -> Option<&Face> {
        self.0.iter().find(|face| face.digest == *digest)
    }

    /// What the numbers of the agreed faces stand for.
    pub(super) fn shared(&self, both: &[Digest]) -> Result<Vec<Shared>, Error> {
        let one = |(kind, _)| match kind {
            Kind::Named(face) => Shared::Named(face.into()),
            Kind::Unnamed { bold } => Shared::Unnamed { bold },
        };
        Ok(self.of_both(both)?.into_iter().map(one).collect())
    }

    /// The agreed faces, and whether each [draws every plain letter](own::is_plain).
    pub(super) fn of_both(&self, both: &[Digest]) -> Result<Vec<(Kind, bool)>, Error> {
        let one = |digest: &Digest| {
            let face = self.find(digest).ok_or(Error::Missing)?;
            Ok((face.kind.clone(), face.plain))
        };
        both.iter().map(one).collect()
    }
}

/// The digest of the face the engine was built with. Its file is not to be had from the engine, so what it does stands for
/// it: how wide it sets a few lines, and which letters it lacks. The other side may have an engine of another day.
fn unnamed(bold: bool, measured: [[f32; 2]; 4], lacks: &[u8]) -> Digest {
    let parts = [
        &b"xen face, unnamed"[..],
        &[bold.into()],
        &widths(measured),
        lacks,
    ];
    Digest::of(&parts)
}

/// Whether the letters of a face may have colours of their own. Its tables say so.
fn has_colours(face: &Resource) -> bool {
    let bytes = face.bytes();
    let at = |from: usize| bytes.get(from..).and_then(|rest| rest.first_chunk::<4>());
    let number = |from: usize| at(from).map_or(0, |four| u32::from_be_bytes(*four) as usize);
    // A file with several faces says where each begins.
    let start = if at(0) == Some(b"ttcf") {
        number(12 + 4 * face.index() as usize)
    } else {
        0
    };
    let tables = number(start.saturating_add(4)) >> 16;
    (0..tables)
        .map(|table| at(start.saturating_add(12 + table * 16)))
        .any(|name| matches!(name, Some(b"COLR" | b"CBDT" | b"sbix" | b"SVG ")))
}

fn widths(measured: [[f32; 2]; 4]) -> Vec<u8> {
    let all = measured.as_flattened().iter();
    all.flat_map(|v| v.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engines_face_is_another_one_where_it_has_a_letter_more() {
        let faces = Faces::new();
        let measured = SAMPLES.map(|text| {
            let size = Label::new(text, SIZE, 0).measure();
            [size.width, size.height]
        });
        let mut lacks = own::lacking(false);
        assert_eq!(faces.digests()[0], unnamed(false, measured, &lacks));
        // A snowman, which the widths say nothing of.
        assert!(lacks[0x2603 / 8] & 1 << (0x2603 % 8) != 0);
        lacks[0x2603 / 8] ^= 1 << (0x2603 % 8);
        let other = unnamed(false, measured, &lacks);
        assert_eq!(faces.both(&[other]), []);
    }

    #[test]
    fn each_face_of_a_file_with_several_has_colours_or_not() {
        // The least there is of a face with one table, and of a file that says where each of its faces begins.
        let face =
            |table: &[u8; 4]| [&b"\0\x01\0\0\0\x01\0\0\0\0\0\0"[..], table, &[0; 12]].concat();
        let (plain, coloured) = (face(b"glyf"), face(b"COLR"));
        let begins = |at: usize| (24 + at * plain.len()) as u32;
        let head = [b"ttcf\0\x01\0\0\0\0\0\x03".to_vec()];
        let starts = (0..3).map(|at| begins(at).to_be_bytes().to_vec());
        let faces = [plain.clone(), coloured.clone(), plain.clone()];
        let file = head.into_iter().chain(starts).chain(faces);
        let file: Vec<u8> = file.flatten().collect();
        let has = |index| has_colours(&Resource::indexed(file.clone(), index));
        assert_eq!([has(0), has(1), has(2)], [false, true, false]);
        let alone = |file: &[u8]| has_colours(&Resource::new(file));
        assert!(alone(&coloured) && !alone(&plain));
        // What is cut short has none, and nobody reads beyond its end.
        assert!(!alone(&coloured[..15]) && !alone(&file[..20]) && !alone(b""));
    }
}
