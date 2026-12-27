#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! One application shows a live view of another, with the consent of the person (D-0049).
mod borrower;
#[cfg(target_os = "linux")]
mod channel;
#[cfg(not(target_os = "linux"))]
#[path = "nowhere.rs"]
mod channel;
mod digest;
mod friends;
mod lender;
mod limits;
mod names;
mod offer;
mod outlet;
pub mod picture;
mod secret;
mod start;
mod terms;
mod view;
pub mod wire;

pub use borrower::{Borrower, Ended, Meeting, Pairing};
pub use digest::Digest;
pub use friends::{Friend, Friends, InFile, InMemory, Keeper, Rights};
pub use lender::{Lasts, Lender, Loan, LoanId, News, Question, Stranger};
pub use limits::{Bound, Limits};
pub use names::{Digits, Id, Introduction, Key, Name};
pub use offer::Offer;
pub use start::was_called;
pub use terms::{Patience, Topic};
pub use view::{Standing, View};

/// Why an application can neither lend nor borrow.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Shut {
    /// There is no way for two applications to talk on this system yet.
    NotHere,
    /// There is no directory that is this person's alone. On Linux the session makes one, `XDG_RUNTIME_DIR`.
    NoPlace,
    /// An application of this identity lends already.
    Taken,
    /// The system gave no random numbers to make a key of.
    NoKey,
    /// What is known of others could not be read, or not be kept.
    Keeper(String),
    /// The system refused, in its own words.
    System(String),
}

impl Shut {
    fn keeper(error: &std::io::Error) -> Self {
        Self::Keeper(error.to_string())
    }
}

impl std::fmt::Display for Shut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotHere => {
                f.write_str("applications cannot show each other's views on this system yet")
            }
            Self::NoPlace => f.write_str("there is no directory that is this person's alone"),
            Self::Taken => f.write_str("another application of this identity lends already"),
            Self::NoKey => f.write_str("the system gave no random numbers"),
            Self::Keeper(why) => write!(f, "what is known of other applications: {why}"),
            Self::System(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Shut {}
