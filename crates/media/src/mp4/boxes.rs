//! The one table of a movie's boxes, which the reader takes what it accepts from and the muxer is held to.
//!
//! Each row is a box either side names under one parent: whether it may be given once there, whether it is needed,
//! which versions of it are read where it is a full box, what it holds, and its fate. A box read is [`Fate::Read`]; one
//! the muxer writes and the reader passes over (a video or sound media header) is [`Fate::Passed`]; one not read yet is
//! [`Fate::Refused`] by name, with what it is. A box under a parent of the table that no row names is passed over.

/// Where a box stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parent {
    /// At the top of the file.
    Top,
    /// Within a box of these letters.
    In([u8; 4]),
    /// Among the boxes of a sample entry, after its own fields.
    Entry,
}

/// Whether a box is needed where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// It must be there.
    Yes,
    /// It may be missing.
    No,
    /// One of these must be there, and not more than one (`stco` or `co64`).
    OneOf(&'static [[u8; 4]]),
}

/// What a box holds after its header and, for a full box, its version and flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    /// Fields.
    Fields,
    /// Boxes, one after another.
    Boxes,
    /// A count of entries, each a box (a sample description's entries, a data reference's).
    Entries,
}

/// What a reader does with a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// It is read.
    Read,
    /// It is passed over: the muxer writes it for players, and the reader takes nothing from it.
    Passed,
    /// It is refused by name, as not read yet: what it is, for the refusal's sentence.
    Refused(&'static str),
}

/// A box of the table, under one parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// Its four letters.
    pub name: [u8; 4],
    /// Where it stands.
    pub parent: Parent,
    /// Whether it may be given only once there.
    pub once: bool,
    /// Whether it is needed there.
    pub need: Need,
    /// The versions read, for a full box; empty for a box with no version.
    pub versions: &'static [u8],
    /// What it holds.
    pub holds: Holds,
    /// What a reader does with it.
    pub fate: Fate,
}

const fn read(name: &[u8; 4], parent: Parent, once: bool, need: Need, versions: &'static [u8], holds: Holds) -> Row {
    Row { name: *name, parent, once, need, versions, holds, fate: Fate::Read }
}

const fn passed(name: &[u8; 4], parent: Parent, versions: &'static [u8]) -> Row {
    Row { name: *name, parent, once: true, need: Need::No, versions, holds: Holds::Fields, fate: Fate::Passed }
}

const fn refused(name: &[u8; 4], parent: Parent, what: &'static str) -> Row {
    Row {
        name: *name,
        parent,
        once: false,
        need: Need::No,
        versions: &[],
        holds: Holds::Fields,
        fate: Fate::Refused(what),
    }
}

const MOOV: Parent = Parent::In(*b"moov");
const TRAK: Parent = Parent::In(*b"trak");
const EDTS: Parent = Parent::In(*b"edts");
const MDIA: Parent = Parent::In(*b"mdia");
const MINF: Parent = Parent::In(*b"minf");
const DINF: Parent = Parent::In(*b"dinf");
const DREF: Parent = Parent::In(*b"dref");
const STBL: Parent = Parent::In(*b"stbl");
const STSD: Parent = Parent::In(*b"stsd");
const CHUNKS: Need = Need::OneOf(&[*b"stco", *b"co64"]);
const FRAGMENTED: &str = "part of a fragmented movie";

/// Every box the reader and the muxer name, by where it stands.
pub const BOXES: &[Row] = &[
    read(b"ftyp", Parent::Top, true, Need::Yes, &[], Holds::Fields),
    read(b"moov", Parent::Top, true, Need::Yes, &[], Holds::Boxes),
    read(b"mdat", Parent::Top, false, Need::No, &[], Holds::Fields),
    refused(b"moof", Parent::Top, FRAGMENTED),
    refused(b"mfra", Parent::Top, FRAGMENTED),
    read(b"mvhd", MOOV, true, Need::Yes, &[0, 1], Holds::Fields),
    read(b"trak", MOOV, false, Need::No, &[], Holds::Boxes),
    refused(b"mvex", MOOV, FRAGMENTED),
    refused(b"cmov", MOOV, "compressed movie header"),
    read(b"tkhd", TRAK, true, Need::Yes, &[0, 1], Holds::Fields),
    read(b"mdia", TRAK, true, Need::Yes, &[], Holds::Boxes),
    read(b"edts", TRAK, true, Need::No, &[], Holds::Boxes),
    read(b"elst", EDTS, true, Need::No, &[0, 1], Holds::Fields),
    read(b"mdhd", MDIA, true, Need::Yes, &[0, 1], Holds::Fields),
    read(b"hdlr", MDIA, true, Need::Yes, &[0], Holds::Fields),
    read(b"minf", MDIA, true, Need::Yes, &[], Holds::Boxes),
    passed(b"vmhd", MINF, &[0]),
    passed(b"smhd", MINF, &[0]),
    read(b"dinf", MINF, true, Need::Yes, &[], Holds::Boxes),
    read(b"stbl", MINF, true, Need::Yes, &[], Holds::Boxes),
    read(b"dref", DINF, true, Need::Yes, &[0], Holds::Entries),
    read(b"url ", DREF, false, Need::No, &[0], Holds::Fields),
    read(b"urn ", DREF, false, Need::No, &[0], Holds::Fields),
    read(b"stsd", STBL, true, Need::Yes, &[0], Holds::Entries),
    read(b"stts", STBL, true, Need::Yes, &[0], Holds::Fields),
    read(b"ctts", STBL, true, Need::No, &[0, 1], Holds::Fields),
    read(b"stsc", STBL, true, Need::Yes, &[0], Holds::Fields),
    read(b"stsz", STBL, true, Need::Yes, &[0], Holds::Fields),
    read(b"stco", STBL, true, CHUNKS, &[0], Holds::Fields),
    read(b"co64", STBL, true, CHUNKS, &[0], Holds::Fields),
    read(b"stss", STBL, true, Need::No, &[0], Holds::Fields),
    refused(b"stz2", STBL, "table of sample sizes in fewer than 32 bits"),
    refused(b"encv", STSD, "encrypted sample entry"),
    refused(b"enca", STSD, "encrypted sample entry"),
    refused(b"sinf", Parent::Entry, "protected sample entry"),
];

/// The row of `name` under `parent`, if the table has one.
#[must_use]
pub fn row(parent: Parent, name: [u8; 4]) -> Option<&'static Row> {
    BOXES.iter().find(|it| it.parent == parent && it.name == name)
}

/// The boxes read under `parent` that may be given there only once, in the table's order.
pub fn once(parent: Parent) -> impl Iterator<Item = [u8; 4]> {
    BOXES.iter().filter(move |it| it.parent == parent && it.once && it.fate == Fate::Read).map(|it| it.name)
}

/// What is needed under `parent`, in the table's order: each box needed alone, and each group of which one is needed,
/// once.
pub fn needed(parent: Parent) -> impl Iterator<Item = Needed> {
    let mut seen: Option<&'static [[u8; 4]]> = None;
    BOXES.iter().filter(move |it| it.parent == parent).filter_map(move |it| match it.need {
        Need::Yes => Some(Needed::Box(it.name)),
        Need::OneOf(group) if seen != Some(group) => {
            seen = Some(group);
            Some(Needed::OneOf(group))
        }
        Need::OneOf(_) | Need::No => None,
    })
}

/// Something needed under a parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needed {
    /// This box.
    Box([u8; 4]),
    /// One of these boxes, and not more than one.
    OneOf(&'static [[u8; 4]]),
}
