//! CFF's INDEX: a count of items, the size of its offsets, and the offsets, each read whole at read: the first is 1, none
//! falls, and the last lies within the table. So an item a query asks for is always there.

use crate::cursor::Cursor;
use crate::error::{FontError, invalid};
use crate::kept::Steps;

/// Where an INDEX's items are in the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Index {
    pub(crate) count: u32,
    size: u8,
    offsets: usize,
    data: usize,
}

impl Index {
    /// The INDEX at `at`, the cursor left after it, a step for each of its offsets.
    pub(crate) fn read(at: &mut Cursor<'_>, steps: &mut Steps, what: &'static str) -> Result<Self, FontError> {
        let count = u32::from(at.u16(what)?);
        Self::body(at, steps, count)
    }
    pub(super) fn two(at: &mut Cursor<'_>, steps: &mut Steps) -> Result<Self, FontError> {
        let count = at.u32("CFF2 INDEX count")?;
        Self::body(at, steps, count)
    }
    fn body(at: &mut Cursor<'_>, steps: &mut Steps, count: u32) -> Result<Self, FontError> {
        let place = at.place();
        if count == 0 {
            return Ok(Self::default());
        }
        let size = at.u8("the size of an INDEX's offsets")?;
        if !(1..=4).contains(&size) {
            return invalid(place, "the size of an INDEX's offsets", size.into());
        }
        let entries = u64::from(count) + 1;
        at.holds(entries, size.into(), "an INDEX's offsets")?;
        steps.take(entries, place)?;
        let offsets = at.position();
        let mut before = 0;
        for i in 0..entries {
            let offset = offset(at, size)?;
            if (i == 0 && offset != 1) || offset < before {
                return invalid(place, "an INDEX's offset, not 1 first or before the one before it", offset.into());
            }
            before = offset;
        }
        let data = at.position() - 1;
        at.skip((before - 1) as usize, "the data of an INDEX")?;
        Ok(Self { count, size, offsets, data })
    }

    /// Where item `i` begins and ends in the file, of an INDEX the read checked.
    pub(crate) fn item(self, bytes: &[u8], i: u32) -> Option<(usize, usize)> {
        if i >= self.count {
            return None;
        }
        let size = usize::from(self.size);
        let at = |k: usize| -> Option<usize> {
            let start = self.offsets + k * size;
            let field = bytes.get(start..start + size)?;
            Some(field.iter().fold(0usize, |v, b| (v << 8) | usize::from(*b)))
        };
        let i = i as usize;
        Some((self.data + at(i)?, self.data + at(i + 1)?))
    }
}

fn offset(at: &mut Cursor<'_>, size: u8) -> Result<u32, FontError> {
    let bytes = at.take(size.into(), "an INDEX's offset")?;
    Ok(bytes.iter().fold(0, |v, b| (v << 8) | u32::from(*b)))
}
