//! A place in one part of a font, which never reads past that part: every number is read big-endian, as the format
//! writes them, and a part that ends within one is refused as cut short, saying where.

use crate::error::{FontError, Where};

/// A cursor over `bytes[start..end]`, at `at`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cursor<'a> {
    bytes: &'a [u8],
    start: usize,
    end: usize,
    at: usize,
    place: Where,
}

impl<'a> Cursor<'a> {
    /// A cursor over `bytes[start..end]`, refused as cut short where that is past the bytes.
    pub(crate) fn new(
        bytes: &'a [u8],
        start: u64,
        len: u64,
        place: Where,
        what: &'static str,
    ) -> Result<Self, FontError> {
        let end = start.checked_add(len).filter(|end| *end <= bytes.len() as u64);
        match end {
            Some(end) => Ok(Self { bytes, start: start as usize, end: end as usize, at: start as usize, place }),
            None => Err(FontError::Truncated { place, what }),
        }
    }

    /// The whole file the part is of.
    pub(crate) const fn file(&self) -> &'a [u8] {
        self.bytes
    }

    pub(crate) const fn place(&self) -> Where {
        self.place
    }

    /// Where the part begins in the file.
    pub(crate) const fn start(&self) -> usize {
        self.start
    }

    /// The part's length.
    pub(crate) const fn len(&self) -> usize {
        self.end - self.start
    }

    /// Where the cursor is in the file.
    pub(crate) const fn position(&self) -> usize {
        self.at
    }

    /// The bytes after the cursor within the part.
    pub(crate) const fn remaining(&self) -> usize {
        self.end - self.at
    }

    pub(crate) const fn cut(&self, what: &'static str) -> FontError {
        FontError::Truncated { place: self.place, what }
    }

    /// The same part, the cursor `offset` bytes from its start.
    pub(crate) fn at(&self, offset: u64, what: &'static str) -> Result<Self, FontError> {
        match usize::try_from(offset).ok().filter(|offset| *offset <= self.len()) {
            Some(offset) => Ok(Self { at: self.start + offset, ..*self }),
            None => Err(self.cut(what)),
        }
    }

    /// A part of this part: `len` bytes from `offset` bytes after its start.
    pub(crate) fn part(&self, offset: u64, len: u64, what: &'static str) -> Result<Self, FontError> {
        let fits = offset.checked_add(len).is_some_and(|end| end <= self.len() as u64);
        if fits {
            let start = self.start + offset as usize;
            Ok(Self { bytes: self.bytes, start, end: start + len as usize, at: start, place: self.place })
        } else {
            Err(self.cut(what))
        }
    }

    /// The part from `offset` bytes after its start to its end.
    pub(crate) fn rest_from(&self, offset: u64, what: &'static str) -> Result<Self, FontError> {
        let len = (self.len() as u64).checked_sub(offset).ok_or_else(|| self.cut(what))?;
        self.part(offset, len, what)
    }

    /// That `count` items of `size` bytes each fit after the cursor, before any is read.
    pub(crate) fn holds(&self, count: u64, size: u64, what: &'static str) -> Result<(), FontError> {
        match count.checked_mul(size) {
            Some(bytes) if bytes <= self.remaining() as u64 => Ok(()),
            _ => Err(self.cut(what)),
        }
    }

    /// The next `n` bytes.
    pub(crate) fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8], FontError> {
        if n <= self.remaining() {
            let out = &self.bytes[self.at..self.at + n];
            self.at += n;
            Ok(out)
        } else {
            Err(self.cut(what))
        }
    }

    pub(crate) fn skip(&mut self, n: usize, what: &'static str) -> Result<(), FontError> {
        self.take(n, what).map(|_| ())
    }

    fn array<const N: usize>(&mut self, what: &'static str) -> Result<[u8; N], FontError> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N, what)?);
        Ok(out)
    }

    pub(crate) fn u8(&mut self, what: &'static str) -> Result<u8, FontError> {
        Ok(self.array::<1>(what)?[0])
    }

    pub(crate) fn u16(&mut self, what: &'static str) -> Result<u16, FontError> {
        Ok(u16::from_be_bytes(self.array(what)?))
    }

    pub(crate) fn i16(&mut self, what: &'static str) -> Result<i16, FontError> {
        Ok(i16::from_be_bytes(self.array(what)?))
    }

    pub(crate) fn u24(&mut self, what: &'static str) -> Result<u32, FontError> {
        let [a, b, c] = self.array(what)?;
        Ok(u32::from_be_bytes([0, a, b, c]))
    }

    pub(crate) fn u32(&mut self, what: &'static str) -> Result<u32, FontError> {
        Ok(u32::from_be_bytes(self.array(what)?))
    }

    pub(crate) fn i32(&mut self, what: &'static str) -> Result<i32, FontError> {
        Ok(i32::from_be_bytes(self.array(what)?))
    }

    pub(crate) fn tag(&mut self, what: &'static str) -> Result<crate::Tag, FontError> {
        Ok(crate::Tag(self.array(what)?))
    }
}
