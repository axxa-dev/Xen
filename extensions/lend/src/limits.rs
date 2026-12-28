//! What may cross, at most.

/// Every bound of a loan, in one place.
///
/// What breaks one is refused before memory is asked for it. Each side says its own in its first message, and the other
/// sends nothing that breaks one of them: what there is no room for is cut or left out, and where it cannot be the loan
/// ends, with the reason. So two applications that do not allow the same go on with the smaller of both.
///
/// Any number is a bound, also none at all: of what there may be none there is none.
#[derive(Clone, Debug, PartialEq)]
pub struct Limits {
    /// Bytes of one message. The longest is a picture of a large view that brings all the [`masks`](Self::masks) it may
    /// have.
    pub message: usize,
    /// Font faces one side names, and those both have. Applications bring a handful; a font picker lends none.
    pub faces: usize,
    /// Bytes of the name of a view and of a title: what still fits beside a view.
    pub name: usize,
    /// Bytes of the name of a described region: a paragraph, which is as much as is read aloud at once.
    pub label: usize,
    /// Bytes of one path, as many as Linux opens.
    pub path: usize,
    /// Paths of one question: what a person picks by hand.
    pub files: usize,
    /// Bytes of a short text: what a view is about, what a key types, what an input method composes.
    pub text: usize,
    /// Bytes put in or copied out at once: a long file. A person who has more passes the file.
    pub paste: usize,
    /// Pieces of a picture, each something that is painted: a page has some hundred, and one takes about a hundred
    /// bytes.
    pub pieces: usize,
    /// Bytes of all texts of a picture, and letters of those that cross as masks. What is painted is what is seen, and
    /// nobody sees a million letters.
    pub letters: usize,
    /// Groups inside each other. Each one open takes a buffer of the size of the window, in graphics memory where
    /// there is a card, so this is the dearest number here.
    pub groups: usize,
    /// Stops of all gradients of a picture.
    pub stops: usize,
    /// Rounded rectangles of all merged bodies of a picture. Each pixel row of a body asks all of its own.
    pub bodies: usize,
    /// Letters of the texts painted with [masks](Self::masks) that can be spoken of at one time, each text counted as four
    /// more. When there are more, a whole picture begins anew with those it has. A letter takes sixteen bytes.
    pub runs: usize,
    /// Described regions of a picture.
    pub regions: usize,
    /// Pixels of one picture: 2,048 by 2,048. A larger one is made smaller by the lender.
    pub picture: usize,
    /// Pixels of all pictures the lender has not taken back, four bytes each. A view may show half of it at once, a
    /// screen of 3,840 by 2,160 full of them; the lender leaves out what is beyond that. The other half is what the
    /// borrower shows until the next picture is there.
    pub pictures: usize,
    /// How many pictures these may be. Each may have a texture of its own.
    pub images: usize,
    /// Pixels of those the borrower's renderer is to keep in one texture with the glyphs and the pictures of the
    /// application itself: small ones, as long as there is room. What that texture does not hold is left out, in the
    /// view or beside it. Most graphics cards let it have 32 MiB and the weakest 16. With the [`masks`](Self::masks) a
    /// view of 1,920 by 1,200 may ask for 10 of them and one of 3,840 by 2,160 for 22. The rest is the borrower's own.
    pub shared: usize,
    /// Units along one side of a view, and pixels along one side of a picture: more than any screen has. No more than
    /// the default is counted with: that far a letter of a run can be from the first.
    pub side: f32,
    /// Pixels of a view: its width times its height, at its scale. The lender composes as much as is asked for, and a
    /// view may make rows and columns for all of it. Two screens of 7,680 by 4,320 fit.
    pub area: f64,
    /// How far from the corner of the view anything may lie or reach. The background of a list of ten million rows
    /// does; and it leaves room to square the number and to scale it without leaving what can be counted. A larger one
    /// than the default leaves none, and is taken for the default.
    pub far: f32,
    /// How many times a group may be enlarged, or made smaller. It is no more than the default for the same reason.
    pub stretch: f32,
    /// Bytes of masks a borrower keeps for a picture, besides two for each pixel of its view. A mask has one for each
    /// pixel of a letter or a drawing, and four if it has colours. Some cross: those of the drawings and of the texts in
    /// a face the borrower lacks, and it keeps them until a whole picture begins anew. The others it makes for the
    /// picture: each letter once in a size of its face, and merged bodies. A window full of text in one size needs a
    /// fiftieth. A lender leaves out what there is no room for.
    pub masks: usize,
    /// How long a picture may take to be drawn, in times the pixels of the view are painted over with a plain colour. Each
    /// side reckons that for itself, for the renderer that takes longest. A lender leaves out what takes long, a blur or a
    /// shadow, once half of it is gone, and letters once a tenth of it is left.
    pub cover: usize,
    /// Views one side offers. A menu shows them, and a person reads it.
    pub offers: usize,
}

/// The most of these there is to count with, see [`Limits`].
const SIDE: f32 = 32_768.;
const FAR: f32 = 1e9;
const STRETCH: f32 = 1e4;

impl Default for Limits {
    fn default() -> Self {
        const PICTURE: usize = 2048 * 2048;
        Self {
            message: 1 << 25,
            faces: 256,
            name: 256,
            label: 1024,
            path: 4096,
            files: 256,
            text: 4096,
            paste: 4 << 20,
            pieces: 1 << 17,
            letters: 1 << 20,
            groups: 12,
            stops: 4096,
            bodies: 4096,
            runs: 1 << 18,
            regions: 1 << 14,
            picture: PICTURE,
            pictures: PICTURE * 4,
            images: 1 << 11,
            shared: PICTURE / 8,
            side: SIDE,
            area: 67_108_864.,
            far: FAR,
            stretch: STRETCH,
            masks: 1 << 22,
            cover: 160,
            offers: 64,
        }
    }
}

impl Limits {
    /// The same with numbers there is something to count with, whatever an application set.
    pub(crate) fn countable(self) -> Self {
        // What is no number is none.
        let within = |v: f32, most: f32| v.max(0.).min(most);
        Self {
            side: within(self.side, SIDE),
            area: self.area.max(0.),
            far: within(self.far, FAR),
            stretch: within(self.stretch, STRETCH),
            ..self
        }
    }

    /// Bytes one side may say at once: all new pixels of a picture, which go before it, and the picture or whatever
    /// else is said then.
    pub(crate) fn at_once(&self) -> usize {
        let pixels = (self.pictures / 2).saturating_mul(4);
        pixels.saturating_add(self.message)
    }
}

/// A limit as it crosses: a whole number, and never more than was meant.
trait Whole {
    fn said(self) -> u64;
    fn heard(most: u64) -> Self;
}
impl Whole for usize {
    fn said(self) -> u64 {
        self as u64
    }
    fn heard(most: u64) -> Self {
        Self::try_from(most).unwrap_or(Self::MAX)
    }
}
macro_rules! whole {
    ($($kind:ident)*) => {$(
        impl Whole for $kind {
            fn said(self) -> u64 {
                self as u64
            }
            fn heard(most: u64) -> Self {
                let near = most as Self;
                if near as u64 > most { near.next_down() } else { near }
            }
        }
    )*};
}
whole!(f32 f64);

macro_rules! numbered {
    ($($number:literal $name:ident $first:literal,)*) => {
        impl Limits {
            /// What somebody means who does not name one.
            pub(crate) const FIRST: Self = Self { $($name: $first),* };

            /// The smaller of each: what one side may send that has these to one that has `theirs`.
            pub fn smaller(&self, theirs: &Self) -> Self {
                Self { $($name: self.$name.min(theirs.$name)),* }
            }

            /// Each by its number.
            pub(crate) fn said(&self) -> [(u8, u64); [$($number),*].len()] {
                [$(($number, self.$name.said())),*]
            }

            /// Takes what the other side says of the one with this number. One this version does not have is about
            /// something it does not send.
            pub(crate) fn hear(&mut self, number: u8, most: u64) {
                match number {
                    $($number => self.$name = Whole::heard(most),)*
                    _ => {}
                }
            }
        }
    };
}

// The number of each in a Hello, and what it was when it came into the messages. That is part of the format: it stays
// when `Limits::default` changes, and a test holds it. A new limit takes the next number, and the value that everybody
// kept to who did not know it.
numbered! {
    1 message 33_554_432,
    2 faces 256,
    3 name 256,
    4 label 1_024,
    5 path 4_096,
    6 files 256,
    7 text 4_096,
    8 paste 4_194_304,
    9 pieces 131_072,
    10 letters 1_048_576,
    11 groups 12,
    12 stops 4_096,
    13 bodies 4_096,
    14 runs 262_144,
    15 regions 16_384,
    16 picture 4_194_304,
    17 pictures 16_777_216,
    18 images 2_048,
    19 shared 524_288,
    20 side 32_768.,
    21 area 67_108_864.,
    22 far 1_000_000_000.,
    23 stretch 10_000.,
    24 masks 4_194_304,
    25 cover 160,
    26 offers 64,
}

/// Which of the [`Limits`] a message broke. Each has the name of its field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Bound {
    Message,
    Faces,
    Name,
    Label,
    Path,
    Files,
    Text,
    Paste,
    Pieces,
    Letters,
    Groups,
    Stops,
    Bodies,
    Runs,
    Regions,
    Picture,
    Pictures,
    Images,
    Masks,
    Cover,
    Area,
    Offers,
}
