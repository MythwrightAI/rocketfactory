//! The boxes within `moov`, walked in memory: each size held to its parent, each visit counted, the depth held, and the
//! fields of a box read in order, every one held to the bytes there are.

use std::cell::Cell;

use rocketfactory_core::Limits;

use super::{FORMAT, Mp4Limits};
use crate::ReadError;
use crate::error::{invalid, within};

/// What every walk within one `moov` shares: the boxes visited so far, and how many and how deep there may be.
pub(super) struct Walk {
    visited: Cell<u64>,
    most: u64,
    depth: u64,
}

impl Walk {
    pub(super) const fn new(limits: &Mp4Limits, core: &Limits) -> Self {
        Self { visited: Cell::new(0), most: limits.boxes, depth: core.depth }
    }

    /// The boxes visited so far.
    pub(super) fn visited(&self) -> u64 {
        self.visited.get()
    }

    /// The boxes within `body`, a box `depth` deep.
    pub(super) fn children<'a, 'w>(&'w self, body: &'a [u8], depth: u64) -> Result<Children<'a, 'w>, ReadError> {
        within("levels of boxes within each other", Some(depth), self.depth)?;
        Ok(Children { walk: self, body, at: 0 })
    }
}

/// The boxes within a body, one after another.
pub(super) struct Children<'a, 'w> {
    walk: &'w Walk,
    body: &'a [u8],
    at: usize,
}

impl<'a> Iterator for Children<'a, '_> {
    type Item = Result<([u8; 4], &'a [u8]), ReadError>;

    fn next(&mut self) -> Option<Self::Item> {
        (self.at < self.body.len()).then(|| self.one())
    }
}

impl<'a> Children<'a, '_> {
    fn one(&mut self) -> Result<([u8; 4], &'a [u8]), ReadError> {
        let visited = self.walk.visited.get() + 1;
        self.walk.visited.set(within("boxes within moov", Some(visited), self.walk.most)?);
        let rest = &self.body[self.at..];
        let mut fields = Fields::new(rest, "box header");
        let size = fields.u32()?;
        let name = fields.tag()?;
        let (size, header) = match size {
            1 => {
                let large = fields.u64()?;
                if large < 16 {
                    return invalid(FORMAT, "box size", large);
                }
                (large, 16)
            }
            // Only a last `mdat` may run to the end of the file, and there is none within `moov`.
            0 => {
                return Err(ReadError::Named {
                    format: FORMAT,
                    name,
                    what: "runs to the end of the file, which only a last mdat may",
                });
            }
            2..=7 => return invalid(FORMAT, "box size", size),
            size => (u64::from(size), 8),
        };
        if size > rest.len() as u64 {
            return Err(ReadError::Truncated { format: FORMAT, what: "box" });
        }
        let size = size as usize;
        self.at += size;
        Ok((name, &rest[header..size]))
    }
}

/// The fields of a box, read in order.
pub(super) struct Fields<'a> {
    data: &'a [u8],
    at: usize,
    what: &'static str,
}

impl<'a> Fields<'a> {
    /// The fields of `data`, which are of `what` where it ends too soon.
    pub(super) const fn new(data: &'a [u8], what: &'static str) -> Self {
        Self { data, at: 0, what }
    }

    /// The bytes not yet read.
    pub(super) fn rest(&self) -> &'a [u8] {
        &self.data[self.at..]
    }

    pub(super) const fn remaining(&self) -> usize {
        self.data.len() - self.at
    }

    pub(super) fn take(&mut self, n: usize) -> Result<&'a [u8], ReadError> {
        if n > self.remaining() {
            return Err(ReadError::Truncated { format: FORMAT, what: self.what });
        }
        let taken = &self.data[self.at..self.at + n];
        self.at += n;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], ReadError> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    pub(super) fn u8(&mut self) -> Result<u8, ReadError> {
        Ok(self.array::<1>()?[0])
    }

    pub(super) fn u16(&mut self) -> Result<u16, ReadError> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    pub(super) fn u32(&mut self) -> Result<u32, ReadError> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    pub(super) fn i32(&mut self) -> Result<i32, ReadError> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    pub(super) fn u64(&mut self) -> Result<u64, ReadError> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    pub(super) fn i64(&mut self) -> Result<i64, ReadError> {
        Ok(i64::from_be_bytes(self.array()?))
    }

    pub(super) fn tag(&mut self) -> Result<[u8; 4], ReadError> {
        self.array()
    }

    /// A full box's version, its flags passed over.
    pub(super) fn version(&mut self) -> Result<u8, ReadError> {
        let version = self.u8()?;
        self.take(3)?;
        Ok(version)
    }

    /// A full box's version and its flags.
    pub(super) fn flags(&mut self) -> Result<(u8, u32), ReadError> {
        let word = self.u32()?;
        Ok(((word >> 24) as u8, word & 0x00ff_ffff))
    }

    /// A count of entries of `each` bytes that follow, held to the bytes there are.
    pub(super) fn count(&mut self, each: usize) -> Result<u32, ReadError> {
        let count = self.u32()?;
        if (count as usize).saturating_mul(each) > self.remaining() {
            return Err(ReadError::Truncated { format: FORMAT, what: self.what });
        }
        Ok(count)
    }
}

/// The once-only boxes among a box's children: each given at most once, found by its name.
pub(super) struct Once<'a, const N: usize> {
    names: [&'static [u8; 4]; N],
    found: [Option<&'a [u8]>; N],
}

impl<'a, const N: usize> Once<'a, N> {
    pub(super) const fn new(names: [&'static [u8; 4]; N]) -> Self {
        Self { names, found: [None; N] }
    }

    /// Takes a child of these names; whether it was one of them. One given twice is refused by its name.
    pub(super) fn take(&mut self, name: [u8; 4], body: &'a [u8]) -> Result<bool, ReadError> {
        let Some(at) = self.names.iter().position(|it| **it == name) else { return Ok(false) };
        if self.found[at].is_some() {
            return Err(ReadError::Named { format: FORMAT, name, what: "is given twice, where it may be once" });
        }
        self.found[at] = Some(body);
        Ok(true)
    }

    /// The child of this name, if given.
    pub(super) fn get(&self, name: &[u8; 4]) -> Option<&'a [u8]> {
        self.names.iter().position(|it| *it == name).and_then(|at| self.found[at])
    }

    /// The child of this name, which must be given.
    pub(super) fn needs(&self, name: &'static [u8; 4]) -> Result<&'a [u8], ReadError> {
        self.get(name).ok_or(ReadError::Named { format: FORMAT, name: *name, what: "is missing, and is needed" })
    }
}
