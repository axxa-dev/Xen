//! Numbers that tell bytes apart quickly, and tables that go by them.
use std::hash::{BuildHasher, Hasher, RandomState};

const FIRST: u64 = 0x9e37_79b9_7f4a_7c15;
const SECOND: u64 = 0xd6e8_feb8_6659_fd93;

/// Both halves of the product, so that every bit of either depends on all bits before it.
#[inline]
fn fold(a: u64, b: u64) -> u64 {
    let wide = u128::from(a) * u128::from(b);
    wide as u64 ^ (wide >> 64) as u64
}

/// One number for the bytes of a step, the same on every computer: both sides state it, so it never changes.
///
/// It finds mistakes and is no protection. Whoever wants two steps with one number can make them, so nothing is taken
/// for the same without being compared.
#[inline]
pub(crate) fn mixed(bytes: &[u8]) -> u64 {
    let (pairs, rest) = bytes.as_chunks::<16>();
    let mut state = SECOND ^ bytes.len() as u64;
    let mut take = |&[a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p]: &[u8; 16]| {
        let first = u64::from_le_bytes([a, b, c, d, e, f, g, h]);
        let second = u64::from_le_bytes([i, j, k, l, m, n, o, p]);
        state = fold(first ^ FIRST, second ^ state);
    };
    pairs.iter().for_each(&mut take);
    if !rest.is_empty() {
        let mut last = [0; 16];
        last[..rest.len()].copy_from_slice(rest);
        take(&last);
    }
    fold(state ^ SECOND, FIRST)
}

/// The sum of the numbers of all pieces of a picture, then of its described regions, then of the masks and runs its
/// message brought, each in their order.
pub(crate) fn sum(pieces: impl Iterator<Item = u64>, regions: &[u64], brought: &[u64]) -> u64 {
    let add = |sum: u64, one: u64| fold(sum ^ one, FIRST).wrapping_add(SECOND);
    let sum = pieces.fold(FIRST, add);
    let sum = regions.iter().copied().fold(sum ^ SECOND, add);
    brought.iter().copied().fold(sum ^ SECOND, add)
}

/// Hashes the keys of a table with a secret of its own, so that names chosen by somebody else cannot all be made to
/// fall into one place.
#[derive(Clone)]
pub(crate) struct Keyed([u64; 2]);
impl Default for Keyed {
    fn default() -> Self {
        Self([1u8, 2].map(|part| RandomState::new().hash_one(part) | 1))
    }
}
impl BuildHasher for Keyed {
    type Hasher = Secret;
    fn build_hasher(&self) -> Secret {
        Secret {
            state: self.0[0],
            key: self.0[1],
        }
    }
}
pub(crate) struct Secret {
    state: u64,
    key: u64,
}
impl Hasher for Secret {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.write_u64(u64::from_le_bytes(*word));
        }
        let mut last = [0; 8];
        last[..rest.len()].copy_from_slice(rest);
        self.write_u64(u64::from_le_bytes(last));
    }
    #[inline]
    fn write_u64(&mut self, value: u64) {
        self.state = fold(self.state ^ value, self.key).wrapping_add(self.key);
    }
    fn write_u8(&mut self, value: u8) {
        self.write_u64(value.into());
    }
    fn write_u16(&mut self, value: u16) {
        self.write_u64(value.into());
    }
    fn write_u32(&mut self, value: u32) {
        self.write_u64(value.into());
    }
    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }
    #[inline]
    fn finish(&self) -> u64 {
        fold(self.state, self.key)
    }
}

#[test]
fn the_number_of_some_bytes_stays_what_it_was() {
    let bytes: Vec<u8> = (0..50).collect();
    assert_eq!(
        [0, 1, 16, 17, 50].map(|len| mixed(&bytes[..len])),
        [
            0,
            7981352534601695900,
            15384302411618829660,
            12924409600762141636,
            8012408820799118865
        ]
    );
    let all = sum([1, 2].into_iter(), &[3], &[4]);
    assert_eq!(all, 5307926290427829373);
    for other in [
        sum([1].into_iter(), &[2, 3], &[4]),
        sum([1, 2].into_iter(), &[3, 4], &[]),
        sum([2, 1].into_iter(), &[3], &[4]),
    ] {
        assert_ne!(all, other);
    }
}
