//! The paint of a view, as it crosses.
//!
//! The lender keeps the paint of each frame as a [`Painting`](xen::Painting) and gives it to [`Lent`], which writes
//! what the borrower needs to have the same: all of it, or what is other than in the picture before. [`Borrowed`]
//! makes a painting of it that can be [pasted](xen::Scene::paste) into the borrower's own frame.
//!
//! Every kind of paint crosses as itself, with these exceptions:
//!
//! - A text in a face the borrower does not have crosses as the masks of its letters, drawn by the lender's engine for
//!   the borrower's scale. Each crosses once. So does a text with a letter that its face does not draw itself, that is
//!   much larger than others or has many more lines, or that has colours of its own: the borrower draws no letter that
//!   takes longer than a letter counts for.
//! - A drawing crosses as its mask, once for each size it is shown in. That is what the engine keeps of it at home too,
//!   and no borrower works through the lines of a stranger.
//! - A live surface crosses as a picture of what it shows now.
//! - A picture that is shown in less than half of its pixels crosses as small as it is shown.
//! - A backdrop blur that reads what lies outside of the view is left out, and so are merged bodies softer than the
//!   view is large, and whatever a mapping puts millions of pixels away.
//! - Pictures, letters and drawings beyond what the [`Limits`](crate::Limits) have room for at one time are left out, and
//!   blurs, merged bodies, shadows, gradients and pictures once half of the time is gone that a picture may take, and
//!   texts once a tenth of it is left. The log says so once.
mod borrowed;
mod faces;
mod images;
mod lent;
mod letters;
mod own;
mod scales;
#[cfg(any(test, fuzzing))]
#[doc(hidden)]
pub mod spoiled;
mod sum;
mod tally;

pub use borrowed::{Borrowed, Shown, Taken};
pub use faces::Faces;
pub use lent::{Frame, Lent, Next};
pub(crate) use scales::Scales;
pub(crate) use tally::{Behind, Masks};
