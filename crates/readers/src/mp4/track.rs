//! `moov` made a movie: its header, and each track's header, media, handler, data references, sample descriptions,
//! tables and edits, each box that may be given once given at most once and each one needed there.

use rocketfactory_core::Limits;

use super::boxes::{Fields, Once, Walk};
use super::scan::Scanned;
use super::tables::{self, Tables};
use super::{Child, Description, Edit, FORMAT, Kind, Movie, Mp4Limits, Shape, Track};
use crate::ReadError;
use crate::error::{corrupt, invalid, not_yet, unread, within};
use crate::kept::Kept;

/// How far from 0 the edits' durations may sum to, in the movie's units.
const TIME: u128 = 1 << 62;

/// A box within `moov` that is passed over, not read: named, so nothing a movie holds is dropped without a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Passed {
    /// The four letters of the box it is in.
    pub within: [u8; 4],
    /// Its own four letters.
    pub name: [u8; 4],
}

/// `name`, within `within`, named as passed over, charged before it is kept.
fn pass(passed: &mut Vec<Passed>, within: &[u8; 4], name: [u8; 4], kept: &mut Kept) -> Result<(), ReadError> {
    grow(passed, kept)?;
    passed.push(Passed { within: *within, name });
    Ok(())
}

/// Room for one more in `list`, charged before it is taken: the list grows by doubling, as a list does.
pub(super) fn grow<T>(list: &mut Vec<T>, kept: &mut Kept) -> Result<(), ReadError> {
    if list.len() == list.capacity() {
        let room = (2 * list.capacity()).max(4);
        kept.list::<T>(room as u64)?;
        list.reserve_exact(room - list.len());
    }
    Ok(())
}

/// A full box's version, held to `most`.
fn version(fields: &mut Fields<'_>, most: u8, what: &'static str) -> Result<u8, ReadError> {
    let version = fields.version()?;
    if version > most {
        return not_yet(FORMAT, what, version);
    }
    Ok(version)
}

/// The movie `moov`'s body holds.
pub(super) fn movie(
    moov: &[u8],
    walk: &Walk,
    scanned: &Scanned,
    limits: &Mp4Limits,
    core: &Limits,
    kept: &mut Kept,
) -> Result<Movie, ReadError> {
    let mut once = Once::new([b"mvhd"]);
    let mut traks: Vec<&[u8]> = Vec::new();
    let mut passed = Vec::new();
    for child in walk.children(moov, 1)? {
        let (name, body) = child?;
        match &name {
            b"trak" => {
                within("tracks", Some(traks.len() as u64 + 1), limits.tracks)?;
                grow(&mut traks, kept)?;
                traks.push(body);
            }
            b"mvex" => return unread(FORMAT, "part of a fragmented movie", name),
            b"cmov" => return unread(FORMAT, "compressed movie header", name),
            _ => {
                if !once.take(name, body)? {
                    pass(&mut passed, b"moov", name, kept)?;
                }
            }
        }
    }
    let mut fields = Fields::new(once.needs(b"mvhd")?, "movie header");
    let timescale = match version(&mut fields, 1, "version of the movie header")? {
        0 => {
            fields.take(8)?;
            fields.u32()?
        }
        _ => {
            fields.take(16)?;
            fields.u32()?
        }
    };
    if timescale == 0 {
        return invalid(FORMAT, "movie timescale", timescale);
    }
    kept.list::<Track>(traks.len() as u64)?;
    let mut tracks: Vec<Track> = Vec::with_capacity(traks.len());
    let mut bytes = 0u128;
    for trak in traks {
        let (track, held) = track(trak, walk, scanned, limits, core, kept)?;
        if tracks.iter().any(|it| it.id == track.id) {
            return corrupt(FORMAT, "two tracks have one id");
        }
        // Each sample is a byte or more of the media, so no count asks for more than the file holds; tracks that
        // share their samples' bytes would, and are not read yet. What is said is the media's bytes, which a u64
        // holds, never the samples' sum, which may not.
        bytes += held;
        if bytes > u128::from(scanned.media()) {
            let what = "media's bytes, fewer than its samples' bytes in all (as where tracks share them),";
            return not_yet(FORMAT, what, scanned.media());
        }
        tracks.push(track);
    }
    Ok(Movie { brand: [0; 4], timescale, tracks, passed })
}

/// The boxes of `within` that may be there once, each other passed over and named.
fn children<'a, const N: usize>(
    walk: &Walk,
    (within, body): (&[u8; 4], &'a [u8]),
    depth: u64,
    names: [&'static [u8; 4]; N],
    (passed, kept): (&mut Vec<Passed>, &mut Kept),
) -> Result<Once<'a, N>, ReadError> {
    let mut once = Once::new(names);
    for child in walk.children(body, depth)? {
        let (name, body) = child?;
        if !once.take(name, body)? {
            pass(passed, within, name, kept)?;
        }
    }
    Ok(once)
}

/// The boxes of `within` past the entries its count gives, each passed over and named.
fn past<'a>(
    within: &[u8; 4],
    entries: impl Iterator<Item = Result<([u8; 4], &'a [u8]), ReadError>>,
    passed: &mut Vec<Passed>,
    kept: &mut Kept,
) -> Result<(), ReadError> {
    for entry in entries {
        pass(passed, within, entry?.0, kept)?;
    }
    Ok(())
}

fn track(
    trak: &[u8],
    walk: &Walk,
    scanned: &Scanned,
    limits: &Mp4Limits,
    core: &Limits,
    kept: &mut Kept,
) -> Result<(Track, u128), ReadError> {
    let mut passed = Vec::new();
    let trak = children(walk, (b"trak", trak), 2, [b"tkhd", b"mdia", b"edts"], (&mut passed, kept))?;
    let mut fields = Fields::new(trak.needs(b"tkhd")?, "track header");
    let (header, flags) = fields.flags()?;
    if header > 1 {
        return not_yet(FORMAT, "version of a track header", header);
    }
    let id = match header {
        0 => {
            fields.take(8)?;
            let id = fields.u32()?;
            fields.take(8)?;
            id
        }
        _ => {
            fields.take(16)?;
            let id = fields.u32()?;
            fields.take(12)?;
            id
        }
    };
    if id == 0 {
        return invalid(FORMAT, "track id", id);
    }
    fields.take(16)?;
    let mut matrix = [0; 9];
    for value in &mut matrix {
        *value = fields.i32()?;
    }
    let size = [fields.u32()?, fields.u32()?];
    let mdia = children(walk, (b"mdia", trak.needs(b"mdia")?), 3, [b"mdhd", b"hdlr", b"minf"], (&mut passed, kept))?;
    let mut fields = Fields::new(mdia.needs(b"mdhd")?, "media header");
    let (timescale, stated) = match version(&mut fields, 1, "version of a media header")? {
        0 => {
            fields.take(8)?;
            (fields.u32()?, u64::from(fields.u32()?))
        }
        _ => {
            fields.take(16)?;
            (fields.u32()?, fields.u64()?)
        }
    };
    if timescale == 0 {
        return invalid(FORMAT, "track timescale", timescale);
    }
    let mut fields = Fields::new(mdia.needs(b"hdlr")?, "handler");
    fields.version()?;
    fields.take(4)?;
    let handler = fields.tag()?;
    let kind = match &handler {
        b"vide" => Kind::Video,
        b"soun" => Kind::Audio,
        _ => Kind::Other,
    };
    let minf = children(walk, (b"minf", mdia.needs(b"minf")?), 4, [b"dinf", b"stbl"], (&mut passed, kept))?;
    let dinf = children(walk, (b"dinf", minf.needs(b"dinf")?), 5, [b"dref"], (&mut passed, kept))?;
    let references = references(dinf.needs(b"dref")?, walk, &mut passed, kept)?;
    let stbl = minf.needs(b"stbl")?;
    let mut table = Once::new([b"stsd", b"stts", b"ctts", b"stsc", b"stsz", b"stco", b"co64", b"stss"]);
    for child in walk.children(stbl, 5)? {
        let (name, body) = child?;
        if &name == b"stz2" {
            return unread(FORMAT, "table of sample sizes in fewer than 32 bits", name);
        }
        if !table.take(name, body)? {
            pass(&mut passed, b"stbl", name, kept)?;
        }
    }
    let found = (kind, references.as_slice());
    let descriptions = descriptions(table.needs(b"stsd")?, found, walk, limits, core, (&mut passed, kept))?;
    let chunks = match (table.get(b"stco"), table.get(b"co64")) {
        (Some(_), Some(_)) => {
            return Err(ReadError::Named {
                format: FORMAT,
                name: *b"co64",
                what: "is given beside stco, where one of them may be",
            });
        }
        (Some(stco), None) => (stco, false),
        (None, Some(co64)) => (co64, true),
        (None, None) => (table.needs(b"stco")?, false),
    };
    let found = tables::Boxes {
        stsz: table.needs(b"stsz")?,
        stsc: table.needs(b"stsc")?,
        stts: table.needs(b"stts")?,
        ctts: table.get(b"ctts"),
        chunks,
        stss: table.get(b"stss"),
    };
    let count = descriptions.len() as u32;
    let (tables, bytes): (Tables, u128) = tables::tables(&found, count, scanned, limits, core, kept)?;
    let edits = match trak.get(b"edts") {
        Some(edts) => {
            let elst = children(walk, (b"edts", edts), 3, [b"elst"], (&mut passed, kept))?.get(b"elst");
            edits(elst, tables.end, limits, kept)?
        }
        None => Vec::new(),
    };
    let duration = tables.duration;
    let track = Track {
        id,
        kind,
        handler,
        timescale,
        duration,
        stated,
        matrix,
        flags,
        size,
        descriptions,
        edits,
        passed,
        tables,
    };
    Ok((track, bytes))
}

/// Whether each data reference is in this file.
fn references(dref: &[u8], walk: &Walk, passed: &mut Vec<Passed>, kept: &mut Kept) -> Result<Vec<bool>, ReadError> {
    let mut fields = Fields::new(dref, "data references");
    fields.version()?;
    let count = fields.count(12)?;
    kept.list::<bool>(u64::from(count))?;
    let mut references = Vec::with_capacity(count as usize);
    let mut entries = walk.children(fields.rest(), 6)?;
    for _ in 0..count {
        kept.step(1);
        let (name, body) = entries.next().ok_or(ReadError::Truncated { format: FORMAT, what: "data references" })??;
        let mut fields = Fields::new(body, "data reference");
        let flags = fields.u32()? & 0x00ff_ffff;
        references.push(matches!(&name, b"url " | b"urn ") && flags & 1 == 1);
    }
    past(b"dref", entries, passed, kept)?;
    Ok(references)
}

/// A track's sample descriptions, each held to what its kind says and its data reference in this file.
fn descriptions(
    stsd: &[u8],
    (kind, references): (Kind, &[bool]),
    walk: &Walk,
    limits: &Mp4Limits,
    core: &Limits,
    (passed, kept): (&mut Vec<Passed>, &mut Kept),
) -> Result<Vec<Description>, ReadError> {
    let mut fields = Fields::new(stsd, "sample descriptions");
    fields.version()?;
    let count = u64::from(fields.count(8)?);
    within("sample descriptions of a track", Some(count), limits.descriptions)?;
    kept.list::<Description>(count)?;
    let mut descriptions = Vec::with_capacity(count as usize);
    let mut entries = walk.children(fields.rest(), 6)?;
    for _ in 0..count {
        kept.step(1);
        let (code, body) =
            entries.next().ok_or(ReadError::Truncated { format: FORMAT, what: "sample descriptions" })??;
        if matches!(&code, b"encv" | b"enca") {
            return unread(FORMAT, "encrypted sample entry", code);
        }
        let mut fields = Fields::new(body, "sample entry");
        fields.take(6)?;
        let reference = fields.u16()?;
        match references.get(usize::from(reference).wrapping_sub(1)) {
            None => return invalid(FORMAT, "data reference of a sample entry", reference),
            Some(false) => return not_yet(FORMAT, "data reference, to another file, of a sample entry", reference),
            Some(true) => {}
        }
        let shape = match kind {
            Kind::Video => {
                fields.take(16)?;
                let (width, height) = (fields.u16()?, fields.u16()?);
                if width == 0 || height == 0 {
                    return invalid(FORMAT, "side of a video sample entry", 0u8);
                }
                within("pixels", Some(u64::from(width) * u64::from(height)), core.pixels)?;
                fields.take(50)?;
                Shape::Video { width, height }
            }
            Kind::Audio => {
                let version = fields.u16()?;
                if version != 0 {
                    return not_yet(FORMAT, "version of a sound sample entry", version);
                }
                fields.take(6)?;
                let (channels, bits) = (fields.u16()?, fields.u16()?);
                fields.take(4)?;
                Shape::Audio { channels, bits, rate: fields.u32()? }
            }
            // Its own fields come first, so its boxes cannot be told from them: its bytes are kept whole.
            Kind::Other => {
                let rest = fields.rest();
                within("bytes of a box of a sample entry", Some(rest.len() as u64), limits.child)?;
                kept.block(rest.len())?;
                Shape::Other(rest.to_vec())
            }
        };
        let mut boxes = Vec::new();
        if kind != Kind::Other {
            for child in walk.children(fields.rest(), 7)? {
                let (name, bytes) = child?;
                if &name == b"sinf" {
                    return unread(FORMAT, "protected sample entry", name);
                }
                within("bytes of a box of a sample entry", Some(bytes.len() as u64), limits.child)?;
                grow(&mut boxes, kept)?;
                kept.block(bytes.len())?;
                boxes.push(Child { name, bytes: bytes.to_vec() });
            }
        }
        descriptions.push(Description { code, shape, boxes });
    }
    past(b"stsd", entries, passed, kept)?;
    Ok(descriptions)
}

/// A track's edits, each media time in presentation time: −1 for an empty edit, else from 0 to `end`, the track's
/// latest presentation end.
fn edits(elst: Option<&[u8]>, end: i64, limits: &Mp4Limits, kept: &mut Kept) -> Result<Vec<Edit>, ReadError> {
    let Some(elst) = elst else { return Ok(Vec::new()) };
    let mut fields = Fields::new(elst, "edit list");
    let wide = version(&mut fields, 1, "version of an edit list")? == 1;
    let count = u64::from(fields.count(if wide { 20 } else { 12 })?);
    within("edits of a track", Some(count), limits.edits)?;
    kept.list::<Edit>(count)?;
    let mut edits = Vec::with_capacity(count as usize);
    let mut sum = 0u128;
    for _ in 0..count {
        kept.step(1);
        let (duration, media_time) =
            if wide { (fields.u64()?, fields.i64()?) } else { (u64::from(fields.u32()?), i64::from(fields.i32()?)) };
        let rate = fields.u32()?;
        if rate != 0x0001_0000 {
            return not_yet(FORMAT, "edit's rate, in 16.16,", rate);
        }
        if media_time != -1 && !(0..=end).contains(&media_time) {
            return corrupt(FORMAT, "an edit's media time is past the track's presentation, or below −1");
        }
        sum += u128::from(duration);
        if sum > TIME {
            return corrupt(FORMAT, "the edits' durations come to more than 2^62");
        }
        edits.push(Edit { duration, media_time });
    }
    Ok(edits)
}
