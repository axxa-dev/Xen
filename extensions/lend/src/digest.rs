//! Names for what is too large to be sent twice.
use std::fmt;

/// 32 bytes that stand for others: a font face both applications have, or the pixels of a picture.
///
/// Two applications work out the digest of a face alike. The one of a picture is a name to the borrower: it is
/// compared and never worked out again, because all pictures of a loan come from the one lender.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Digest(pub [u8; 32]);

impl Digest {
    /// The digest of these parts in this order. Each goes in with its length, so other parts give another digest also
    /// where they join to the same bytes.
    pub(crate) fn of(parts: &[&[u8]]) -> Self {
        let mut all = blake3::Hasher::new();
        for part in parts {
            all.update(&(part.len() as u64).to_le_bytes());
            all.update(part);
        }
        Self(*all.finalize().as_bytes())
    }

    /// The first eight bytes. The pieces of a picture name pixels by them.
    pub(crate) fn short(&self) -> u64 {
        let [first, ..] = self.0.as_chunks::<8>().0 else {
            return 0;
        };
        u64::from_le_bytes(*first)
    }
}

impl fmt::Debug for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0[..8]
            .iter()
            .try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}
