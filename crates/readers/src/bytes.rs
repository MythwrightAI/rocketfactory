//! A cursor over a file's bytes that never reads past what remains: every take says what it is for, and a file that
//! ends within it is refused as such.

use crate::ReadError;

/// Big- or little-endian numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Order {
    Big,
    Little,
}

/// A cursor over `data`, from `at`.
#[derive(Clone, Debug)]
pub(crate) struct Cursor<'a> {
    data: &'a [u8],
    at: usize,
    format: &'static str,
    order: Order,
}

impl<'a> Cursor<'a> {
    pub(crate) const fn new(data: &'a [u8], format: &'static str, order: Order) -> Self {
        Self { data, at: 0, format, order }
    }

    /// A cursor over `data[at..]` and no further, as this one reads numbers.
    pub(crate) fn at(&self, at: u64, what: &'static str) -> Result<Self, ReadError> {
        let at = usize::try_from(at).ok().filter(|at| *at <= self.data.len());
        match at {
            Some(at) => Ok(Self { at, ..self.clone() }),
            None => Err(self.ends(what)),
        }
    }

    pub(crate) const fn remaining(&self) -> usize {
        self.data.len() - self.at
    }

    pub(crate) const fn ends(&self, what: &'static str) -> ReadError {
        ReadError::Truncated { format: self.format, what }
    }

    /// The next `n` bytes.
    pub(crate) fn take(&mut self, n: u64, what: &'static str) -> Result<&'a [u8], ReadError> {
        match usize::try_from(n).ok().filter(|n| *n <= self.remaining()) {
            Some(n) => {
                let out = &self.data[self.at..self.at + n];
                self.at += n;
                Ok(out)
            }
            None => Err(self.ends(what)),
        }
    }

    pub(crate) fn skip(&mut self, n: u64, what: &'static str) -> Result<(), ReadError> {
        self.take(n, what).map(|_| ())
    }

    /// Passes over the zeros that pad a part to a whole number of bytes, at most `most` of them. What comes after begins
    /// with no zero.
    pub(crate) fn padding(&mut self, most: usize) {
        self.at += self.data[self.at..].iter().take(most).take_while(|b| **b == 0).count();
    }

    /// Whether what is left is zeros alone, or nothing: padding, and no part of anything cut short.
    pub(crate) fn only_zeros(&self) -> bool {
        self.data[self.at..].iter().all(|b| *b == 0)
    }

    fn array<const N: usize>(&mut self, what: &'static str) -> Result<[u8; N], ReadError> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N as u64, what)?);
        Ok(out)
    }

    pub(crate) fn u8(&mut self, what: &'static str) -> Result<u8, ReadError> {
        Ok(self.array::<1>(what)?[0])
    }

    pub(crate) fn u16(&mut self, what: &'static str) -> Result<u16, ReadError> {
        let bytes = self.array(what)?;
        Ok(match self.order {
            Order::Big => u16::from_be_bytes(bytes),
            Order::Little => u16::from_le_bytes(bytes),
        })
    }

    pub(crate) fn u32(&mut self, what: &'static str) -> Result<u32, ReadError> {
        let bytes = self.array(what)?;
        Ok(match self.order {
            Order::Big => u32::from_be_bytes(bytes),
            Order::Little => u32::from_le_bytes(bytes),
        })
    }

    pub(crate) fn i16(&mut self, what: &'static str) -> Result<i16, ReadError> {
        Ok(self.u16(what)? as i16)
    }

    pub(crate) fn i32(&mut self, what: &'static str) -> Result<i32, ReadError> {
        Ok(self.u32(what)? as i32)
    }

    pub(crate) fn tag(&mut self, what: &'static str) -> Result<[u8; 4], ReadError> {
        self.array(what)
    }
}
