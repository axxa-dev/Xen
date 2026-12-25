//! Numbers and texts as bytes: little-endian, and a length before what it is the length of.
use super::Error;
use crate::limits::Bound;
use xen::Rect;

/// What is left of a message that is being read. Nothing here panics, and nothing asks for memory.
#[derive(Clone, Copy)]
pub(crate) struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    pub fn is_empty(self) -> bool {
        self.0.is_empty()
    }
    /// Nothing may follow the end.
    pub fn end(self) -> Result<(), Error> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(Error::Long)
        }
    }
    #[inline]
    pub fn array<const N: usize>(&mut self) -> Result<&'a [u8; N], Error> {
        let (head, rest) = self.0.split_first_chunk().ok_or(Error::Short)?;
        self.0 = rest;
        Ok(head)
    }
    #[inline]
    pub fn slice(&mut self, len: usize) -> Result<&'a [u8], Error> {
        let (head, rest) = self.0.split_at_checked(len).ok_or(Error::Short)?;
        self.0 = rest;
        Ok(head)
    }
    #[inline]
    pub fn u8(&mut self) -> Result<u8, Error> {
        self.array::<1>().map(|b| b[0])
    }
    #[inline]
    pub fn u16(&mut self) -> Result<u16, Error> {
        self.array().map(|b| u16::from_le_bytes(*b))
    }
    #[inline]
    pub fn u32(&mut self) -> Result<u32, Error> {
        self.array().map(|b| u32::from_le_bytes(*b))
    }
    #[inline]
    pub fn u64(&mut self) -> Result<u64, Error> {
        self.array().map(|b| u64::from_le_bytes(*b))
    }
    /// A number as it stands there. Whether it can be used is asked where it is known what for.
    #[inline]
    pub fn f32(&mut self) -> Result<f32, Error> {
        self.array().map(|b| f32::from_le_bytes(*b))
    }
    #[inline]
    pub fn pair(&mut self) -> Result<(f32, f32), Error> {
        Ok((self.f32()?, self.f32()?))
    }
    #[inline]
    pub fn four(&mut self) -> Result<[f32; 4], Error> {
        let bytes = self.array::<16>()?;
        let at =
            |i: usize| f32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
        Ok([at(0), at(4), at(8), at(12)])
    }
    #[inline]
    pub fn rect(&mut self) -> Result<Rect, Error> {
        self.four().map(|[x, y, w, h]| Rect::new(x, y, w, h))
    }
    pub fn flag(&mut self) -> Result<bool, Error> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(Error::Unknown(other.into())),
        }
    }
    /// How many things of at least `each` bytes follow. Never more than there is room for in what is left.
    pub fn count(&mut self, each: usize, most: usize, bound: Bound) -> Result<usize, Error> {
        let count = self.u32()? as usize;
        if count > most {
            return Err(Error::TooMuch(bound));
        }
        if count > self.0.len() / each {
            return Err(Error::Short);
        }
        Ok(count)
    }
    /// As many bytes as the length before them says.
    pub fn block(&mut self, most: usize, bound: Bound) -> Result<&'a [u8], Error> {
        let len = self.count(1, most, bound)?;
        self.slice(len)
    }
    pub fn text(&mut self, most: usize, bound: Bound) -> Result<&'a str, Error> {
        std::str::from_utf8(self.block(most, bound)?).map_err(|_| Error::Text)
    }
}

/// Puts numbers and texts at the end of a message.
pub(crate) trait Put {
    fn bytes(&mut self, bytes: &[u8]);

    fn u8(&mut self, value: u8) {
        self.bytes(&[value]);
    }
    fn u16(&mut self, value: u16) {
        self.bytes(&value.to_le_bytes());
    }
    fn u32(&mut self, value: u32) {
        self.bytes(&value.to_le_bytes());
    }
    fn u64(&mut self, value: u64) {
        self.bytes(&value.to_le_bytes());
    }
    fn f32(&mut self, value: f32) {
        self.bytes(&value.to_le_bytes());
    }
    fn pair(&mut self, (x, y): (f32, f32)) {
        self.f32(x);
        self.f32(y);
    }
    fn four(&mut self, values: [f32; 4]) {
        let [a, b, c, d] = values.map(f32::to_le_bytes);
        let mut all = [0; 16];
        for (to, from) in all.chunks_exact_mut(4).zip([a, b, c, d]) {
            to.copy_from_slice(&from);
        }
        self.bytes(&all);
    }
    fn rect(&mut self, rect: Rect) {
        self.four([rect.x, rect.y, rect.w, rect.h]);
    }
    fn flag(&mut self, value: bool) {
        self.u8(value.into());
    }
    /// How many follow. More than can be written is written as the most, which every reader refuses.
    fn count(&mut self, count: usize) {
        self.u32(u32::try_from(count).unwrap_or(u32::MAX));
    }
    fn block(&mut self, bytes: &[u8]) {
        self.count(bytes.len());
        self.bytes(bytes);
    }
}

impl Put for Vec<u8> {
    #[inline]
    fn bytes(&mut self, bytes: &[u8]) {
        self.extend_from_slice(bytes);
    }
}
