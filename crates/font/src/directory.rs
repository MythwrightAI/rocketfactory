//! A face's directory of tables: each record's tag printable, each table lying whole within the file.

use crate::cursor::Cursor;
use crate::error::{FontError, Where, invalid, within};
use crate::kept::Steps;
use crate::{FontLimits, Tag};

/// The version of a face whose outlines are TrueType's.
pub(crate) const TRUETYPE: u32 = 0x0001_0000;
/// The version of a face whose outlines are CFF's.
pub(crate) const CFF: u32 = u32::from_be_bytes(*b"OTTO");

/// One table of a face: its tag, and where its bytes are in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableRecord {
    /// Its tag.
    pub tag: Tag,
    /// Where it begins in the file.
    pub offset: u32,
    /// Its length in bytes.
    pub length: u32,
}

/// The directory at `offset`: its version and its count of tables, each record handed to `each` as it is read, a step
/// apiece.
pub(crate) fn walk(
    bytes: &[u8],
    offset: u32,
    limits: &FontLimits,
    steps: &mut Steps,
    mut each: impl FnMut(TableRecord) -> Result<(), FontError>,
) -> Result<(u32, u16), FontError> {
    let place = Where::Directory;
    let len = (bytes.len() as u64).saturating_sub(offset.into());
    let mut at = Cursor::new(bytes, offset.into(), len, place, "the directory")?;
    let version = at.u32("the directory's version")?;
    if version != TRUETYPE && version != CFF {
        return invalid(place, "the version", version.into());
    }
    let count = at.u16("the count of tables")?;
    within("tables", Some(count.into()), limits.tables.into())?;
    at.skip(6, "the directory's search fields")?;
    at.holds(count.into(), 16, "the records of its tables")?;
    for _ in 0..count {
        steps.take(1, place)?;
        let tag = at.tag("a table's tag")?;
        if !tag.is_printable() {
            return invalid(place, "a table's tag", tag.value().into());
        }
        at.skip(4, "a table's checksum")?;
        let offset = at.u32("a table's place")?;
        let length = at.u32("a table's length")?;
        if u64::from(offset) + u64::from(length) > bytes.len() as u64 {
            return Err(FontError::Truncated { place: Where::Table(tag), what: "the table its directory gives" });
        }
        each(TableRecord { tag, offset, length })?;
    }
    Ok((version, count))
}
