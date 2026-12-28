//! What crosses, byte for byte.
//!
//! A message begins with a byte that says which it is. Numbers are little-endian, a length stands before what it is
//! the length of, and nothing follows the end. The two directions have no byte in common, so a message that went the
//! wrong way is an unknown one.
//!
//! [`ToLender::read`] and [`ToBorrower::read`] take any bytes at all. They look at a length before they look at what
//! it is the length of, ask for no more memory than the [`Limits`] allow, and refuse a value that cannot be used.
//! What is written is read again by the same rules before it is handed out, so neither side can send what the other
//! has to refuse.
//!
//! # Meant to last
//!
//! Two applications are built on different days. Each says in its first message which versions it speaks, and they
//! use the newest both do ([`agree`]). What was sent once keeps its bytes, and tests hold them. For whoever changes
//! something:
//!
//! - A new message, a new kind of piece, a new kind of anything takes the next free number and another [`VERSION`].
//! - So does a rule that is stricter than it was: a number that is refused and was not, a piece that counts for more
//!   than it did in `picture/tally.rs`, or a letter that `picture/own.rs` leaves in a text no more. A lender goes over
//!   its pictures with the rules it was built with, and those it takes for sound have to be.
//! - A limit is no new version, whether it is another number or a new one. Each side says its [`Limits`] in its first
//!   message, and the other keeps to them.
//! - [`Hello`](ToLender::Hello), [`Ask`](ToLender::Ask), [`Look`](ToLender::Look) and [`Want`](ToLender::Want) keep
//!   the bytes of version 1 for good. The borrower says them at once, before it knows anything of the other side.
//!   What is new in a Hello, in either, goes into the block it ends with: an older reader skips that.
//! - Only the lists of the engine's names grow without a word, those of keys, pointer shapes and roles: a number the
//!   reader has no name for is a key without a meaning, the arrow, a group.
//! - The number of what is not said any more stays free. Version 2 has no 6 to the lender: that was a text which came
//!   along with a key before anybody pasted. No released application spoke version 1 with another, so it is not spoken
//!   here.
//! - What the older version does not have is not said to whoever speaks that. Version 3 has
//!   [`Secret`](ToBorrower::Secret), and nothing else is new in it.
pub(crate) mod bytes;
pub(crate) mod keys;
pub(crate) mod paint;

use crate::{
    Digest, Offer,
    limits::{Bound, Limits},
};
use bytes::{Bytes, Put};
use std::{borrow::Cow, fmt, path::Path};
use xen::{
    Act, Around, Cursor, Did, GesturePhase, Modifiers, OwnedKey, Pointer, PointerButton, Rect,
    ResizeEdge, WindowCommand,
};

/// The version of the messages this package writes.
pub const VERSION: u16 = 3;
/// The oldest version it still speaks.
pub const OLDEST: u16 = 2;
/// The version from which on a field that takes a password is said to be one.
pub(crate) const SECRETS: u16 = 3;

/// The newest version both sides speak, if the other speaks those from `from` to `to`. `None` if there is none.
pub fn agree(from: u16, to: u16) -> Option<u16> {
    let newest = to.min(VERSION);
    (newest >= from.max(OLDEST)).then_some(newest)
}

/// Why a message was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// It ends before it should.
    Short,
    /// Something follows its end.
    Long,
    /// It holds a number that stands for nothing here: a message or a kind this version does not have.
    Unknown(u16),
    /// It asks for more than is allowed.
    TooMuch(Bound),
    /// A number is none, or not one that can be used there.
    Number,
    /// A text is not UTF-8.
    Text,
    /// A name is empty, or has characters that are not seen.
    Name,
    /// A path is not absolute, or has a zero in it.
    Path,
    /// A group of a picture ends without a beginning, or does not end.
    Groups,
    /// A backdrop blur reads what lies outside of the view.
    Reach,
    /// It speaks of something that was not sent or was taken back, or writes a letter its face does not have.
    Missing,
    /// It sends again what was sent once, or takes back what the picture shows.
    Turn,
    /// It is a difference from another picture than the one that is there. The whole one helps.
    Base,
    /// What it makes is not what it says it makes.
    Sum,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Short => "the message ends too early",
            Self::Long => "something follows the end of the message",
            Self::Unknown(number) => {
                return write!(f, "{number} stands for nothing in this version");
            }
            Self::TooMuch(bound) => return write!(f, "more than is allowed: {bound:?}"),
            Self::Number => "a number cannot be used",
            Self::Text => "a text is not UTF-8",
            Self::Name => "a name is empty or has characters that are not seen",
            Self::Path => "a path is not absolute or has a zero in it",
            Self::Groups => "the groups of the picture do not close",
            Self::Reach => "a blur reads outside of the view",
            Self::Missing => "it speaks of something that is not there",
            Self::Turn => "it comes out of turn",
            Self::Base => "it is a difference from another picture",
            Self::Sum => "the picture is not the one it should be",
        })
    }
}
impl std::error::Error for Error {}

/// Why a loan ends. The one who ends it says so, and sends nothing after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// It is not wanted any more.
    Done,
    /// The view is no more.
    Gone,
    /// The right to see it was taken back.
    Withdrawn,
    /// The application ends.
    Quit,
    /// The two speak no version of the messages in common, or none of what comes before them.
    Version,
    /// A message could not be read, or came out of turn.
    Broken,
    /// It needs more than this side allows.
    TooMuch,
    /// Nothing was heard for too long.
    Silent,
}
const REASONS: [Reason; 8] = [
    Reason::Done,
    Reason::Gone,
    Reason::Withdrawn,
    Reason::Quit,
    Reason::Version,
    Reason::Broken,
    Reason::TooMuch,
    Reason::Silent,
];
impl Reason {
    fn read(bytes: &mut Bytes<'_>) -> Result<Self, Error> {
        let number = bytes.u8()?;
        let at = usize::from(number).wrapping_sub(1);
        REASONS
            .get(at)
            .copied()
            .ok_or(Error::Unknown(number.into()))
    }
    fn write(self, out: &mut Vec<u8>) {
        out.u8(self as u8 + 1);
    }
}

impl From<Error> for Reason {
    /// What to tell the other side about a message of its that was not taken.
    fn from(error: Error) -> Self {
        match error {
            Error::TooMuch(_) => Self::TooMuch,
            _ => Self::Broken,
        }
    }
}

/// What a view is about, or should be: a value to look at, never something to run. The lender decides what it makes of
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About<'a> {
    /// Nothing in particular.
    Nothing,
    /// This folder.
    Folder(&'a Path),
    /// These files.
    Files(Vec<&'a Path>),
    /// This short text.
    Text(&'a str),
}

/// What the borrower says.
#[derive(Clone, Debug, PartialEq)]
pub enum ToLender<'a> {
    /// The first message.
    Hello {
        /// The oldest version it speaks.
        from: u16,
        /// The newest.
        to: u16,
        /// The faces it can draw with, see [`Faces`](crate::picture::Faces). A lender looks at as many as it allows.
        faces: Vec<Digest>,
        /// What it takes: nothing that breaks one of these is sent to it.
        limits: Limits,
    },
    /// Asks for a view by its name.
    Ask {
        /// The name the lender gave it.
        view: &'a str,
        /// What it should be about.
        about: About<'a>,
    },
    /// How the view is seen now.
    Look {
        /// Width and height of the place it has, in system logical units. The first is said before the borrower knows
        /// what the lender allows, so one that is too large is cut where it is read.
        size: (f32, f32),
        /// Physical pixels to one of them.
        scale: f32,
        /// Whether anybody can see it. Nothing is composed for one that is not seen.
        seen: bool,
    },
    /// Takes a picture now. No other is sent until it says so again.
    Want {
        /// The number of the one it has, zero for none.
        have: u32,
    },
    /// What a person did.
    Did {
        /// One more than the last.
        number: u32,
        /// What it was, with the number of the picture that person saw as its frame.
        act: Act,
    },
    /// The loan ends.
    End(Reason),
    /// The colours of what is around the view there, or that nothing is said of them any more.
    Around(Option<Around>),
    /// The view should be about this from now on. What becomes of that is the lender's to [say](ToBorrower::About).
    Turn(About<'a>),
    /// Leave to come to the front of the desktop, as the text of a [`Handover`](xen::Handover), empty if there is none:
    /// one answer to each [`Front`](ToBorrower::Front).
    Front(&'a str),
    /// The text to paste that was [asked for](ToBorrower::Asks), empty if there is none or none is given: one answer to
    /// each, in the order they were asked in.
    Pasted(&'a str),
}

impl<'a> ToLender<'a> {
    /// Reads a message, which has to be whole and nothing else.
    pub fn read(message: &'a [u8], limits: &Limits) -> Result<Self, Error> {
        let mut bytes = whole(message, limits)?;
        let bytes = &mut bytes;
        let read = match bytes.u8()? {
            1 => {
                let (from, to) = (bytes.u16()?, bytes.u16()?);
                if from == 0 || from > to {
                    return Err(Error::Number);
                }
                let faces = digests(bytes, usize::MAX, limits.faces)?;
                Self::Hello {
                    from,
                    to,
                    faces,
                    limits: allowed(bytes)?,
                }
            }
            2 => Self::Ask {
                view: name(bytes, limits)?,
                about: about(bytes, limits)?,
            },
            3 => {
                let size = (
                    within(bytes.f32()?, 0., f32::MAX)?,
                    within(bytes.f32()?, 0., f32::MAX)?,
                );
                let scale = within(bytes.f32()?, 1. / ZOOM, ZOOM)?;
                Self::Look {
                    size: cut(size, scale, limits),
                    scale,
                    seen: bytes.flag()?,
                }
            }
            4 => Self::Want { have: bytes.u32()? },
            5 => Self::Did {
                number: counted(bytes)?,
                act: Act {
                    frame: bytes.u64()?,
                    did: did(bytes, limits)?,
                },
            },
            7 => Self::End(Reason::read(bytes)?),
            8 => Self::Around(match bytes.flag()? {
                true => Some(Around {
                    ground: colour(bytes)?,
                    ink: colour(bytes)?,
                    accent: colour(bytes)?,
                }),
                false => None,
            }),
            9 => Self::Turn(about(bytes, limits)?),
            10 => Self::Front(bytes.text(limits.text, Bound::Text)?),
            11 => Self::Pasted(bytes.text(limits.paste, Bound::Paste)?),
            other => return Err(Error::Unknown(other.into())),
        };
        bytes.end()?;
        Ok(read)
    }

    /// Writes the message at the end of `out`. One the other side would refuse, or cut, is not written, and the error
    /// is the one it would have.
    pub fn write(&self, limits: &Limits, out: &mut Vec<u8>) -> Result<(), Error> {
        let start = out.len();
        let written = self.fits(limits).and_then(|()| {
            self.put(out)?;
            ToLender::read(&out[start..], limits)?;
            Ok(())
        });
        if written.is_err() {
            out.truncate(start);
        }
        written
    }

    /// Whether it asks for no more than is allowed, where a reader does not say so.
    fn fits(&self, limits: &Limits) -> Result<(), Error> {
        match self {
            Self::Hello { faces, .. } if faces.len() > limits.faces => {
                Err(Error::TooMuch(Bound::Faces))
            }
            Self::Look { size, scale, .. } => {
                within(size.0, 0., limits.side)?;
                within(size.1, 0., limits.side)?;
                if pixels(*size, *scale) > limits.area {
                    return Err(Error::TooMuch(Bound::Area));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Bytes of the longest message there is to read for whoever has these limits.
    pub(crate) fn longest(limits: &Limits) -> usize {
        // Whoever says it does not know the limits, and a later version says more in it.
        const HELLO: usize = 1 << 17;
        let files = limits.files.saturating_mul(limits.path.saturating_add(4));
        let texts = limits.text.saturating_mul(2).saturating_add(limits.name);
        let most = limits.paste.max(files).saturating_add(texts);
        most.saturating_add(1024).max(HELLO)
    }

    fn put(&self, out: &mut Vec<u8>) -> Result<(), Error> {
        match self {
            Self::Hello {
                from,
                to,
                faces,
                limits,
            } => {
                out.u8(1);
                out.u16(*from);
                out.u16(*to);
                put_digests(faces, out);
                put_allowed(limits, out);
            }
            Self::Ask { view, about } => {
                out.u8(2);
                out.block(view.as_bytes());
                put_about(about, out)?;
            }
            Self::Look { size, scale, seen } => {
                out.u8(3);
                out.pair(*size);
                out.f32(*scale);
                out.flag(*seen);
            }
            Self::Want { have } => {
                out.u8(4);
                out.u32(*have);
            }
            Self::Did { number, act } => {
                out.u8(5);
                out.u32(*number);
                out.u64(act.frame);
                put_did(&act.did, out)?;
            }
            Self::End(reason) => {
                out.u8(7);
                reason.write(out);
            }
            Self::Around(around) => {
                out.u8(8);
                out.flag(around.is_some());
                if let Some(around) = around {
                    out.u32(around.ground);
                    out.u32(around.ink);
                    out.u32(around.accent);
                }
            }
            Self::Turn(about) => {
                out.u8(9);
                put_about(about, out)?;
            }
            Self::Front(leave) => {
                out.u8(10);
                out.block(leave.as_bytes());
            }
            Self::Pasted(text) => {
                out.u8(11);
                out.block(text.as_bytes());
            }
        }
        Ok(())
    }
}

/// What the lender says to a question. It may say one thing and later another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The person is asked now.
    Asking,
    /// Yes, and what may be done with it besides seeing it.
    Granted {
        /// Use it: the pointer and the keys.
        may_use: bool,
        /// Paste into it.
        may_paste: bool,
    },
    /// No.
    Refused,
    /// There is no view of that name, or none about that.
    Unknown,
}

/// A picture of the view: what it is made from, and what to do to that.
///
/// [`Lent`](crate::picture::Lent) writes it, and [`Borrowed`](crate::picture::Borrowed) makes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picture<'a> {
    /// Its number, more than that of every picture before it.
    pub number: u32,
    /// The picture it is a difference from; zero if it is whole.
    pub base: u32,
    /// The last [`Did`](ToLender::Did) it took account of, zero for none.
    pub answered: u32,
    /// The size of the view in its own units. A picture may ask for as much as there is room for in that, and for no more
    /// than in the largest place it can be for: how [large](ToLender::Look) the view was said to be when the picture
    /// before it came, or since.
    pub size: (f32, f32),
    /// System logical units to one of them.
    pub zoom: f32,
    /// The borrower's physical pixels to a system logical unit it was made for: as the last [`Look`](ToLender::Look)
    /// said before the picture was [asked for](ToLender::Want), or one after that. Both sides count what goes by
    /// pixels in these.
    pub scale: f32,
    /// Where text is written now, in system logical units.
    pub caret: Option<Rect>,
    /// The shape of the pointer over the view.
    pub cursor: Cursor,
    /// The steps that make it.
    pub operations: &'a [u8],
    /// How many pieces and described regions it has then.
    pub count: u32,
    /// What they sum up to.
    pub sum: u64,
}

/// Which program is to come to the front of the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whom {
    /// The lender. The borrower knows from the system which process that is.
    Lender,
    /// One that is about to be started.
    Started,
    /// The one with this number.
    Process(u32),
}

/// What the lender says.
#[derive(Clone, Debug, PartialEq)]
pub enum ToBorrower<'a> {
    /// The first message, in answer to the other's.
    Hello {
        /// The version both speak from now on.
        version: u16,
        /// The faces both have. The texts of a picture name theirs by its place among them.
        faces: Vec<Digest>,
        /// What it takes: nothing that breaks one of these is sent to it.
        limits: Limits,
    },
    /// The answer to a question.
    Answer(Answer),
    /// The next picture.
    Picture(Picture<'a>),
    /// Nothing changed since the last picture.
    Same {
        /// The number of that picture.
        number: u32,
        /// The last [`Did`](ToLender::Did) that was taken account of.
        answered: u32,
        /// What that picture sums up to.
        sum: u64,
    },
    /// Pixels the pictures after it speak of. They are sent once and known by their digest from then on.
    Image {
        /// What they are known by.
        digest: Digest,
        /// Pixels in a row.
        width: u32,
        /// Rows.
        height: u32,
        /// Whether the colours are multiplied by the alpha, as those of a live surface and of a picture that was made
        /// smaller are.
        multiplied: bool,
        /// Red, green, blue and alpha of each, the top row first.
        pixels: &'a [u8],
    },
    /// No picture will speak of these pixels again, unless they are sent anew.
    Forget(Digest),
    /// The view is covered, or not any more. While it is, no picture comes and nothing done to it is taken.
    Covered(bool),
    /// The person copied this in the view.
    Copied(&'a str),
    /// What the view calls itself.
    Title(&'a str),
    /// What may be done with the view changed.
    Rights {
        /// Use it: the pointer and the keys.
        may_use: bool,
        /// Paste into it.
        may_paste: bool,
    },
    /// The loan ends.
    End(Reason),
    /// The views it lends, all of them. It says so after its Hello, and again when they are others.
    Offers(Vec<Offer>),
    /// The window of the view asks this of whoever shows it. To [paste](WindowCommand::Paste) is answered with one
    /// [`ToLender::Pasted`], and no more than [`PASTES`] wait for that.
    ///
    /// What a guest has no say in is unknown here: closing the window, hiding it, where it is and what it lies over.
    Asks(WindowCommand),
    /// What the view is about from now on.
    About(About<'a>),
    /// The person chose this in the view.
    Chose(About<'a>),
    /// The person selected this text in the view: what the middle button pastes.
    Selected(&'a str),
    /// Which field is written in from now on, by a number, zero for none. What an input method did not settle in one is
    /// not to go on in the next.
    Field(u32),
    /// The field with this number takes a password. It is said before that [field](Self::Field) is written in, and once
    /// it takes none any more it has another number.
    Secret(u32),
    /// Whether files would be taken where they are held over the view.
    Takes(bool),
    /// Because of what the person did, a window of this program is to come to the front of the desktop. The answer is
    /// one [`ToLender::Front`].
    Front(Whom),
}

/// So many texts to paste may be asked for before the first of them came.
pub const PASTES: usize = 4;

pub(crate) const PICTURE: u8 = 67;
const IMAGE: u8 = 69;

impl<'a> ToBorrower<'a> {
    /// Reads a message, which has to be whole and nothing else. The steps of a picture are read when it is made.
    pub fn read(message: &'a [u8], limits: &Limits) -> Result<Self, Error> {
        let mut bytes = whole(message, limits)?;
        let bytes = &mut bytes;
        let read = match bytes.u8()? {
            65 => Self::Hello {
                version: match bytes.u16()? {
                    0 => return Err(Error::Number),
                    version => version,
                },
                faces: digests(bytes, limits.faces, limits.faces)?,
                limits: allowed(bytes)?,
            },
            66 => Self::Answer(match bytes.u8()? {
                1 => Answer::Asking,
                2 => Answer::Granted {
                    may_use: bytes.flag()?,
                    may_paste: bytes.flag()?,
                },
                3 => Answer::Refused,
                4 => Answer::Unknown,
                other => return Err(Error::Unknown(other.into())),
            }),
            PICTURE => Self::Picture(picture(bytes, limits)?),
            68 => Self::Same {
                number: counted(bytes)?,
                answered: bytes.u32()?,
                sum: bytes.u64()?,
            },
            IMAGE => {
                let digest = Digest(*bytes.array()?);
                let (width, height) = (bytes.u32()?, bytes.u32()?);
                let side = limits.side as u32;
                if width == 0 || height == 0 || width > side || height > side {
                    return Err(Error::Number);
                }
                // Two sides of at most 32 bits each.
                let area = u64::from(width) * u64::from(height);
                if area > limits.picture as u64 {
                    return Err(Error::TooMuch(Bound::Picture));
                }
                let multiplied = bytes.flag()?;
                let long = usize::try_from(area).ok().and_then(|n| n.checked_mul(4));
                let pixels = bytes.slice(long.ok_or(Error::Short)?)?;
                Self::Image {
                    digest,
                    width,
                    height,
                    multiplied,
                    pixels,
                }
            }
            70 => Self::Forget(Digest(*bytes.array()?)),
            71 => Self::Covered(bytes.flag()?),
            72 => Self::Copied(bytes.text(limits.paste, Bound::Paste)?),
            73 => Self::Title(name(bytes, limits)?),
            74 => Self::Rights {
                may_use: bytes.flag()?,
                may_paste: bytes.flag()?,
            },
            75 => Self::End(Reason::read(bytes)?),
            76 => {
                // A name, a title and what it can be about, each at least as long as what says so.
                let count = bytes.count(4 + 4 + 1, limits.offers, Bound::Offers)?;
                Self::Offers((0..count).map(|_| offer(bytes)).collect::<Result<_, _>>()?)
            }
            77 => Self::Asks(command(bytes, limits)?),
            78 => Self::About(about(bytes, limits)?),
            79 => Self::Chose(about(bytes, limits)?),
            80 => Self::Selected(bytes.text(limits.paste, Bound::Paste)?),
            81 => Self::Field(bytes.u32()?),
            82 => Self::Takes(bytes.flag()?),
            83 => Self::Front(match bytes.u8()? {
                1 => Whom::Lender,
                2 => Whom::Started,
                3 => Whom::Process(counted(bytes)?),
                other => return Err(Error::Unknown(other.into())),
            }),
            84 => Self::Secret(counted(bytes)?),
            other => return Err(Error::Unknown(other.into())),
        };
        bytes.end()?;
        Ok(read)
    }

    /// Writes the message at the end of `out`. One the other side would refuse is not written, and the error is the
    /// one it would have. Give a title through [`clean`].
    pub fn write(&self, limits: &Limits, out: &mut Vec<u8>) -> Result<(), Error> {
        let start = out.len();
        let written = self
            .put(out)
            .and_then(|()| ToBorrower::read(&out[start..], limits).map(|_| ()));
        if written.is_err() {
            out.truncate(start);
        }
        written
    }

    fn put(&self, out: &mut Vec<u8>) -> Result<(), Error> {
        match self {
            Self::Hello {
                version,
                faces,
                limits,
            } => {
                out.u8(65);
                out.u16(*version);
                put_digests(faces, out);
                put_allowed(limits, out);
            }
            Self::Answer(answer) => {
                out.u8(66);
                match answer {
                    Answer::Asking => out.u8(1),
                    Answer::Granted { may_use, may_paste } => {
                        out.u8(2);
                        out.flag(*may_use);
                        out.flag(*may_paste);
                    }
                    Answer::Refused => out.u8(3),
                    Answer::Unknown => out.u8(4),
                }
            }
            Self::Picture(picture) => {
                let steps = picture.begin(out);
                out.bytes(picture.operations);
                Picture::finish(out, steps, picture.count, picture.sum);
            }
            Self::Same {
                number,
                answered,
                sum,
            } => {
                out.u8(68);
                out.u32(*number);
                out.u32(*answered);
                out.u64(*sum);
            }
            Self::Image {
                digest,
                width,
                height,
                multiplied,
                pixels,
            } => {
                out.bytes(&image_head(*digest, (*width, *height), *multiplied));
                out.bytes(pixels);
            }
            Self::Forget(digest) => out.bytes(&forget(*digest)),
            Self::Covered(covered) => {
                out.u8(71);
                out.flag(*covered);
            }
            Self::Copied(text) => {
                out.u8(72);
                out.block(text.as_bytes());
            }
            Self::Title(text) => {
                out.u8(73);
                out.block(text.as_bytes());
            }
            Self::Rights { may_use, may_paste } => {
                out.u8(74);
                out.flag(*may_use);
                out.flag(*may_paste);
            }
            Self::End(reason) => {
                out.u8(75);
                reason.write(out);
            }
            Self::Offers(offers) => {
                out.u8(76);
                out.count(offers.len());
                for offer in offers {
                    let (name, title, kinds) = offer.told();
                    out.block(name.as_bytes());
                    out.block(title.as_bytes());
                    out.u8(kinds);
                }
            }
            Self::Asks(command) => {
                out.u8(77);
                put_command(*command, out)?;
            }
            Self::About(about) => {
                out.u8(78);
                put_about(about, out)?;
            }
            Self::Chose(about) => {
                out.u8(79);
                put_about(about, out)?;
            }
            Self::Selected(text) => {
                out.u8(80);
                out.block(text.as_bytes());
            }
            Self::Field(field) => {
                out.u8(81);
                out.u32(*field);
            }
            Self::Secret(field) => {
                out.u8(84);
                out.u32(*field);
            }
            Self::Takes(takes) => {
                out.u8(82);
                out.flag(*takes);
            }
            Self::Front(whom) => {
                out.u8(83);
                match whom {
                    Whom::Lender => out.u8(1),
                    Whom::Started => out.u8(2),
                    Whom::Process(number) => {
                        out.u8(3);
                        out.u32(*number);
                    }
                }
            }
        }
        Ok(())
    }
}

/// Bytes of an [`Image`](ToBorrower::Image) before its pixels.
pub(crate) const IMAGE_HEAD: usize = 42;

/// All of an [`Image`](ToBorrower::Image) but its pixels, which follow it: they can be sent from where they are.
pub(crate) fn image_head(
    digest: Digest,
    (width, height): (u32, u32),
    multiplied: bool,
) -> [u8; IMAGE_HEAD] {
    let mut head = [IMAGE; IMAGE_HEAD];
    head[1..33].copy_from_slice(&digest.0);
    head[33..37].copy_from_slice(&width.to_le_bytes());
    head[37..41].copy_from_slice(&height.to_le_bytes());
    head[41] = multiplied.into();
    head
}

/// A whole [`Forget`](ToBorrower::Forget).
pub(crate) fn forget(digest: Digest) -> [u8; 33] {
    let mut all = [70; 33];
    all[1..].copy_from_slice(&digest.0);
    all
}

impl Picture<'_> {
    /// Writes what stands before the steps. They follow, and then [`finish`](Self::finish), which is given what this
    /// returns.
    pub(crate) fn begin(&self, out: &mut Vec<u8>) -> usize {
        out.u8(PICTURE);
        out.u32(self.number);
        out.u32(self.base);
        out.u32(self.answered);
        out.pair(self.size);
        out.f32(self.zoom);
        out.f32(self.scale);
        out.flag(self.caret.is_some());
        if let Some(caret) = self.caret {
            out.rect(caret);
        }
        out.u8(keys::cursor(self.cursor));
        out.u32(0);
        out.len()
    }

    pub(crate) fn finish(out: &mut Vec<u8>, steps: usize, count: u32, sum: u64) {
        let len = u32::try_from(out.len() - steps).unwrap_or(u32::MAX);
        out[steps - 4..steps].copy_from_slice(&len.to_le_bytes());
        out.u32(count);
        out.u64(sum);
    }
}

fn picture<'a>(bytes: &mut Bytes<'a>, limits: &Limits) -> Result<Picture<'a>, Error> {
    let number = counted(bytes)?;
    let base = bytes.u32()?;
    if base >= number {
        return Err(Error::Number);
    }
    let answered = bytes.u32()?;
    let size = bytes.pair()?;
    let zoom = within(bytes.f32()?, 1. / ZOOM, ZOOM)?;
    within(size.0 * zoom, 0., limits.side)?;
    within(size.1 * zoom, 0., limits.side)?;
    let scale = within(bytes.f32()?, 1. / ZOOM, ZOOM)?;
    let caret = if bytes.flag()? {
        let caret = bytes.rect()?;
        for v in [caret.x, caret.y] {
            within(v, -limits.far, limits.far)?;
        }
        for v in [caret.w, caret.h] {
            within(v, 0., limits.far)?;
        }
        Some(caret)
    } else {
        None
    };
    Ok(Picture {
        number,
        base,
        answered,
        size,
        zoom,
        scale,
        caret,
        cursor: keys::cursor_of(bytes.u8()?).unwrap_or_default(),
        operations: bytes.block(limits.message, Bound::Message)?,
        count: bytes.u32()?,
        sum: bytes.u64()?,
    })
}

/// How many physical pixels a unit has at most, and how far an application zooms: far beyond both.
pub(crate) const ZOOM: f32 = 16.;

fn whole<'a>(message: &'a [u8], limits: &Limits) -> Result<Bytes<'a>, Error> {
    if message.len() > limits.message {
        return Err(Error::TooMuch(Bound::Message));
    }
    Ok(Bytes(message))
}

/// The number itself, if it is one and lies there.
fn within(value: f32, least: f32, most: f32) -> Result<f32, Error> {
    if (least..=most).contains(&value) {
        Ok(value)
    } else {
        Err(Error::Number)
    }
}

/// A number that counts from one.
fn counted(bytes: &mut Bytes<'_>) -> Result<u32, Error> {
    match bytes.u32()? {
        0 => Err(Error::Number),
        number => Ok(number),
    }
}

/// Physical pixels of a view.
fn pixels((width, height): (f32, f32), scale: f32) -> f64 {
    let physical = |length: f32| f64::from(length) * f64::from(scale);
    physical(width) * physical(height)
}

/// As much of a place as may be asked for: both sides by the same share.
pub(crate) fn cut(size: (f32, f32), scale: f32, limits: &Limits) -> (f32, f32) {
    // A view is rounded to whole pixels, and is one smaller here so that it is not too large then.
    let side = (limits.side - 1. / scale).max(0.);
    let (width, height) = (size.0.min(side), size.1.min(side));
    let (asked, area) = (pixels((width, height), scale), limits.area.max(0.));
    if asked <= area {
        return (width, height);
    }
    let share = (area / asked).sqrt();
    let part = |length: f32| ((f64::from(length) * share).ceil() - 1.).max(0.) as f32;
    (part(width), part(height))
}

/// The digests that follow, of which there may be `most`, and the first of them that are `looked` at.
fn digests(bytes: &mut Bytes<'_>, most: usize, looked: usize) -> Result<Vec<Digest>, Error> {
    let count = bytes.count(32, most, Bound::Faces)?;
    let (all, _) = bytes.slice(count * 32)?.as_chunks::<32>();
    Ok(all.iter().take(looked).map(|one| Digest(*one)).collect())
}
fn put_digests(digests: &[Digest], out: &mut Vec<u8>) {
    out.count(digests.len());
    digests.iter().for_each(|digest| out.bytes(&digest.0));
}

/// What both Hellos end with: the limits of whoever says it, and what a later version has to say besides, which is no
/// more than two bytes can count and is not looked at.
fn allowed(bytes: &mut Bytes<'_>) -> Result<Limits, Error> {
    let mut limits = Limits::FIRST;
    for _ in 0..bytes.u8()? {
        let (number, most) = (bytes.u8()?, bytes.u64()?);
        limits.hear(number, most);
    }
    let later = bytes.u16()?;
    bytes.slice(later.into())?;
    Ok(limits)
}
fn put_allowed(limits: &Limits, out: &mut Vec<u8>) {
    let all = limits.said();
    out.u8(all.len() as u8);
    for (number, most) in all {
        out.u8(number);
        out.u64(most);
    }
    out.u16(0);
}

/// Characters that take no room and change how others are read, or that no name has.
fn unseen(ch: char) -> bool {
    ch.is_control()
        || matches!(ch, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

/// A name as it may cross: without the characters that are not seen, and no longer than `most` bytes. A title comes
/// from anywhere, also from what runs in a terminal.
pub fn clean(name: &str, most: usize) -> Cow<'_, str> {
    if name.len() <= most && !name.contains(unseen) {
        return Cow::Borrowed(name);
    }
    let mut clean = String::with_capacity(name.len().min(most));
    for ch in name.chars().filter(|ch| !unseen(*ch)) {
        if clean.len() + ch.len_utf8() > most {
            break;
        }
        clean.push(ch);
    }
    Cow::Owned(clean)
}

fn name<'a>(bytes: &mut Bytes<'a>, limits: &Limits) -> Result<&'a str, Error> {
    let name = bytes.text(limits.name, Bound::Name)?;
    if name.is_empty() || name.contains(unseen) {
        return Err(Error::Name);
    }
    Ok(name)
}

fn offer(bytes: &mut Bytes<'_>) -> Result<Offer, Error> {
    // No longer than either can be.
    let name = bytes.text(32, Bound::Name)?;
    let title = bytes.text(4 * crate::Name::LONGEST, Bound::Name)?;
    Offer::of(name, title, bytes.u8()?).ok_or(Error::Name)
}

/// `0xRRGGBB`, as every colour of a scene.
fn colour(bytes: &mut Bytes<'_>) -> Result<u32, Error> {
    let colour = bytes.u32()?;
    if colour > 0xff_ffff {
        return Err(Error::Number);
    }
    Ok(colour)
}

const EDGES: [ResizeEdge; 8] = [
    ResizeEdge::North,
    ResizeEdge::NorthEast,
    ResizeEdge::East,
    ResizeEdge::SouthEast,
    ResizeEdge::South,
    ResizeEdge::SouthWest,
    ResizeEdge::West,
    ResizeEdge::NorthWest,
];

fn command(bytes: &mut Bytes<'_>, limits: &Limits) -> Result<WindowCommand, Error> {
    Ok(match bytes.u8()? {
        1 => WindowCommand::Focus,
        2 => WindowCommand::Attention,
        3 => WindowCommand::Leave,
        4 => WindowCommand::Paste,
        5 => WindowCommand::PastePrimary,
        6 => {
            let mut side = || {
                let long = bytes.u32()?;
                within(long as f32, 1., limits.side).map(|_| long)
            };
            WindowCommand::Size(side()?, side()?)
        }
        7 => WindowCommand::Drag,
        8 => {
            let edge = bytes.u8()?;
            let found = EDGES.get(usize::from(edge).wrapping_sub(1));
            WindowCommand::Resize(*found.ok_or(Error::Unknown(edge.into()))?)
        }
        9 => WindowCommand::Minimize,
        10 => WindowCommand::ToggleMaximize,
        11 => WindowCommand::Maximize(bytes.flag()?),
        12 => WindowCommand::Fullscreen(bytes.flag()?),
        other => return Err(Error::Unknown(other.into())),
    })
}

fn put_command(command: WindowCommand, out: &mut Vec<u8>) -> Result<(), Error> {
    match command {
        WindowCommand::Focus => out.u8(1),
        WindowCommand::Attention => out.u8(2),
        WindowCommand::Leave => out.u8(3),
        WindowCommand::Paste => out.u8(4),
        WindowCommand::PastePrimary => out.u8(5),
        WindowCommand::Size(width, height) => {
            out.u8(6);
            out.u32(width);
            out.u32(height);
        }
        WindowCommand::Drag => out.u8(7),
        WindowCommand::Resize(edge) => {
            let at = EDGES.iter().position(|one| *one == edge);
            out.u8(8);
            out.u8(at.ok_or(Error::Unknown(0))? as u8 + 1);
        }
        WindowCommand::Minimize => out.u8(9),
        WindowCommand::ToggleMaximize => out.u8(10),
        WindowCommand::Maximize(maximized) => {
            out.u8(11);
            out.flag(maximized);
        }
        WindowCommand::Fullscreen(fullscreen) => {
            out.u8(12);
            out.flag(fullscreen);
        }
        _ => return Err(Error::Unknown(0)),
    }
    Ok(())
}

fn path<'a>(bytes: &mut Bytes<'a>, limits: &Limits) -> Result<&'a Path, Error> {
    let path = bytes.block(limits.path, Bound::Path)?;
    let sound = !path.contains(&0);
    path_of(path)
        .filter(|path| sound && path.is_absolute())
        .ok_or(Error::Path)
}

/// As many paths as may come at once.
fn paths<'a>(bytes: &mut Bytes<'a>, limits: &Limits) -> Result<Vec<&'a Path>, Error> {
    let count = bytes.count(4, limits.files, Bound::Files)?;
    (0..count).map(|_| path(bytes, limits)).collect()
}
fn put_paths<'a>(
    paths: impl ExactSizeIterator<Item = &'a Path>,
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    out.count(paths.len());
    for path in paths {
        out.block(path_bytes(path)?);
    }
    Ok(())
}

fn about<'a>(bytes: &mut Bytes<'a>, limits: &Limits) -> Result<About<'a>, Error> {
    Ok(match bytes.u8()? {
        1 => About::Nothing,
        2 => About::Folder(path(bytes, limits)?),
        3 => About::Files(paths(bytes, limits)?),
        4 => About::Text(bytes.text(limits.text, Bound::Text)?),
        other => return Err(Error::Unknown(other.into())),
    })
}

fn put_about(about: &About<'_>, out: &mut Vec<u8>) -> Result<(), Error> {
    match about {
        About::Nothing => out.u8(1),
        About::Folder(folder) => {
            out.u8(2);
            out.block(path_bytes(folder)?);
        }
        About::Files(files) => {
            out.u8(3);
            put_paths(files.iter().copied(), out)?;
        }
        About::Text(text) => {
            out.u8(4);
            out.block(text.as_bytes());
        }
    }
    Ok(())
}

// A path is bytes on Unix, whatever they mean. Elsewhere it crosses as text, and one that is none cannot.
#[cfg(unix)]
fn path_of(bytes: &[u8]) -> Option<&Path> {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    Some(Path::new(OsStr::from_bytes(bytes)))
}
#[cfg(unix)]
fn path_bytes(path: &Path) -> Result<&[u8], Error> {
    use std::os::unix::ffi::OsStrExt;
    Ok(path.as_os_str().as_bytes())
}
#[cfg(not(unix))]
fn path_of(bytes: &[u8]) -> Option<&Path> {
    std::str::from_utf8(bytes).ok().map(Path::new)
}
#[cfg(not(unix))]
fn path_bytes(path: &Path) -> Result<&[u8], Error> {
    path.to_str().map(str::as_bytes).ok_or(Error::Path)
}

fn pointer(bytes: &mut Bytes<'_>) -> Result<Pointer, Error> {
    Ok(match bytes.u8()? {
        1 => Pointer::Mouse,
        2 => Pointer::Touch(usize::try_from(bytes.u64()?).map_err(|_| Error::Number)?),
        3 => Pointer::Pen,
        other => return Err(Error::Unknown(other.into())),
    })
}
fn put_pointer(pointer: Pointer, out: &mut Vec<u8>) -> Result<(), Error> {
    match pointer {
        Pointer::Mouse => out.u8(1),
        Pointer::Touch(id) => {
            out.u8(2);
            out.u64(id as u64);
        }
        Pointer::Pen => out.u8(3),
        _ => return Err(Error::Unknown(0)),
    }
    Ok(())
}

fn phase(bytes: &mut Bytes<'_>) -> Result<GesturePhase, Error> {
    Ok(match bytes.u8()? {
        1 => GesturePhase::Start,
        2 => GesturePhase::Update,
        3 => GesturePhase::End,
        4 => GesturePhase::Cancel,
        other => return Err(Error::Unknown(other.into())),
    })
}
fn put_phase(phase: GesturePhase, out: &mut Vec<u8>) {
    out.u8(match phase {
        GesturePhase::Start => 1,
        GesturePhase::Update => 2,
        GesturePhase::End => 3,
        GesturePhase::Cancel => 4,
    });
}

const MODIFIERS: [Modifiers; 4] = [
    Modifiers::SHIFT,
    Modifiers::CONTROL,
    Modifiers::ALT,
    Modifiers::META,
];

fn did(bytes: &mut Bytes<'_>, limits: &Limits) -> Result<Did, Error> {
    let point = |bytes: &mut Bytes<'_>| {
        let mut one = || within(bytes.f32()?, -limits.side, limits.side);
        Ok((one()?, one()?))
    };
    let change = |bytes: &mut Bytes<'_>| within(bytes.f32()?, -limits.stretch, limits.stretch);
    let typed = |bytes: &mut Bytes<'_>| bytes.text(limits.text, Bound::Text).map(str::to_owned);
    Ok(match bytes.u8()? {
        1 => Did::Focused(bytes.flag()?),
        2 => {
            let held = bytes.u8()?;
            if held >= 1 << MODIFIERS.len() {
                return Err(Error::Unknown(held.into()));
            }
            let all = MODIFIERS.iter().enumerate();
            let held = all.filter(|(at, _)| held & 1 << at != 0);
            Did::Modifiers(held.fold(Modifiers::default(), |sum, (_, one)| sum | *one))
        }
        3 => Did::Moved {
            pointer: pointer(bytes)?,
            point: point(bytes)?,
        },
        4 => Did::Left {
            pointer: pointer(bytes)?,
        },
        5 => Did::Button {
            pointer: pointer(bytes)?,
            button: match bytes.u8()? {
                1 => PointerButton::Primary,
                2 => PointerButton::Secondary,
                3 => PointerButton::Middle,
                4 => PointerButton::Back,
                5 => PointerButton::Forward,
                6 => PointerButton::Other(bytes.u16()?),
                other => return Err(Error::Unknown(other.into())),
            },
            pressed: bytes.flag()?,
            point: point(bytes)?,
        },
        6 => Did::Wheel {
            point: point(bytes)?,
            delta: point(bytes)?,
            precise: bytes.flag()?,
        },
        7 => Did::Pinched(change(bytes)?, phase(bytes)?),
        8 => Did::Turned(change(bytes)?, phase(bytes)?),
        9 => Did::Key {
            key: match bytes.u8()? {
                1 => keys::named_of(bytes.u16()?).map_or(OwnedKey::Unidentified, OwnedKey::Named),
                2 => OwnedKey::Character(typed(bytes)?),
                3 => OwnedKey::Dead(None),
                4 => OwnedKey::Dead(Some(char::from_u32(bytes.u32()?).ok_or(Error::Text)?)),
                5 => OwnedKey::Unidentified,
                other => return Err(Error::Unknown(other.into())),
            },
            text: match bytes.flag()? {
                true => Some(typed(bytes)?),
                false => None,
            },
            code: keys::code_of(bytes.u16()?),
            repeat: bytes.flag()?,
            pressed: bytes.flag()?,
        },
        10 => Did::Composing(typed(bytes)?),
        11 => Did::Composed(typed(bytes)?),
        12 => Did::FilesHeld(match bytes.flag()? {
            true => Some(point(bytes)?),
            false => None,
        }),
        13 => {
            let paths = paths(bytes, limits)?;
            Did::FilesDropped {
                paths: paths.into_iter().map(Path::to_owned).collect(),
                point: point(bytes)?,
            }
        }
        14 => Did::Pasted {
            text: bytes.text(limits.paste, Bound::Paste)?.to_owned(),
            asked: None,
        },
        other => return Err(Error::Unknown(other.into())),
    })
}

/// Something a newer engine tells and this package has no bytes for is an unknown kind.
fn put_did(did: &Did, out: &mut Vec<u8>) -> Result<(), Error> {
    match did {
        Did::Focused(focused) => {
            out.u8(1);
            out.flag(*focused);
        }
        Did::Modifiers(held) => {
            out.u8(2);
            let held = [held.shift(), held.control(), held.alt(), held.meta()];
            let bits = held.iter().enumerate();
            out.u8(bits.fold(0, |all, (at, held)| all | u8::from(*held) << at));
        }
        Did::Moved { pointer, point } => {
            out.u8(3);
            put_pointer(*pointer, out)?;
            out.pair(*point);
        }
        Did::Left { pointer } => {
            out.u8(4);
            put_pointer(*pointer, out)?;
        }
        Did::Button {
            pointer,
            button,
            pressed,
            point,
        } => {
            out.u8(5);
            put_pointer(*pointer, out)?;
            match button {
                PointerButton::Primary => out.u8(1),
                PointerButton::Secondary => out.u8(2),
                PointerButton::Middle => out.u8(3),
                PointerButton::Back => out.u8(4),
                PointerButton::Forward => out.u8(5),
                PointerButton::Other(number) => {
                    out.u8(6);
                    out.u16(*number);
                }
                _ => return Err(Error::Unknown(0)),
            }
            out.flag(*pressed);
            out.pair(*point);
        }
        Did::Wheel {
            point,
            delta,
            precise,
        } => {
            out.u8(6);
            out.pair(*point);
            out.pair(*delta);
            out.flag(*precise);
        }
        Did::Pinched(change, phase) => {
            out.u8(7);
            out.f32(*change);
            put_phase(*phase, out);
        }
        Did::Turned(change, phase) => {
            out.u8(8);
            out.f32(*change);
            put_phase(*phase, out);
        }
        Did::Key {
            key,
            text,
            code,
            repeat,
            pressed,
        } => {
            out.u8(9);
            match key {
                OwnedKey::Named(name) => {
                    out.u8(1);
                    out.u16(keys::named(*name));
                }
                OwnedKey::Character(text) => {
                    out.u8(2);
                    out.block(text.as_bytes());
                }
                OwnedKey::Dead(None) => out.u8(3),
                OwnedKey::Dead(Some(accent)) => {
                    out.u8(4);
                    out.u32((*accent).into());
                }
                _ => out.u8(5),
            }
            out.flag(text.is_some());
            if let Some(text) = text {
                out.block(text.as_bytes());
            }
            out.u16(code.map_or(0, keys::code));
            out.flag(*repeat);
            out.flag(*pressed);
        }
        Did::Composing(text) => {
            out.u8(10);
            out.block(text.as_bytes());
        }
        Did::Composed(text) => {
            out.u8(11);
            out.block(text.as_bytes());
        }
        Did::FilesHeld(point) => {
            out.u8(12);
            out.flag(point.is_some());
            if let Some(point) = point {
                out.pair(*point);
            }
        }
        Did::FilesDropped { paths, point } => {
            out.u8(13);
            put_paths(paths.iter().map(AsRef::as_ref), out)?;
            out.pair(*point);
        }
        // What was asked for is given with a message of its own.
        Did::Pasted { text, asked: None } => {
            out.u8(14);
            out.block(text.as_bytes());
        }
        _ => return Err(Error::Unknown(0)),
    }
    Ok(())
}
