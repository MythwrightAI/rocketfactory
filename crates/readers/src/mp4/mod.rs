//! A movie in the ISO base media file format (MP4), its container read and nothing decoded (card rocketfactory-76).
//!
//! What is read is the movie's tracks and the tables that find each sample: where it is, how long, when it is decoded
//! and shown, which description it is of and whether a decoder may start at it. A track's codec configuration is handed
//! on as the bytes of its sample entry's boxes. No sample is read, and nothing is made per sample: a sample is found by
//! its number, in time logarithmic in the tables' runs.
//!
//! The file is read through a [`ByteSource`], so a movie larger than memory is read as one in memory is. Only the
//! top-level boxes' headers, `ftyp` and `moov` are read: at most two reads a top-level box and two more, and never a
//! byte of a media payload. `moov` is read whole, held to its own limit, and dropped before the read returns.
//!
//! Every hostile file is refused in a sentence, as the crate's readers refuse ([`crate`]):
//!
//! - **The allowlist**: core knows the format by its first box, `ftyp`, of under 64 KiB ([`rocketfactory_core::Format::Mp4`]).
//!   A file of its family that is no movie read here is refused by its major brand (QuickTime's, a still image's), by
//!   the boxes it holds (a fragmented movie's, a compressed or encrypted one's) or by its tracks' entries.
//! - **Boxes**: each size is held to what remains of its parent before anything in it is read; only a last `mdat` may
//!   run to the end of the file; a box that may be given once and is given twice, or one needed and missing, is refused
//!   by its name. Boxes are nested no deeper than the format's limit, and no more of them are visited than [`Mp4Limits`].
//! - **Tables**: counts are held to the bytes that hold them, and every run to the others: the sample count, the chunks,
//!   the descriptions. Every chunk of samples lies wholly within one `mdat`'s payload, and the samples of all tracks come
//!   to no more bytes than the payloads hold, so no count can ask a reader for more than the file has.
//! - **Times**: decode times rise, and every time, decode or presentation, is held within 2^62 of 0 at both ends of every
//!   run it is in. An edit's media time is in presentation time, held to the track's last presentation end.
//! - **Memory**: everything kept is charged before it is kept, `moov` too while it is held ([`Mp4Limits::kept`]).
//!
//! What is not read yet is refused by its name: a fragmented movie, a compressed `moov`, an encrypted entry, a table of
//! sample sizes in fewer than 32 bits, QuickTime's later sound entries, an edit at a rate other than 1, and samples in
//! another file.
//!
//! What is read and not carried is named. Every box within `moov` passed over is listed where it was found
//! ([`Movie::passed`], [`Track::passed`]), entries past a count included. The fields of the boxes read that are not
//! carried are the headers' times, the movie's rate, volume, matrix and next track id, a track's layer, group and
//! volume, the media's language, the handler's name, a video entry's resolution, frame count, compressor name and
//! depth, a sound entry's reserved fields, and a data reference's location. A top-level box other than `ftyp`, `moov` and `mdat` is passed over by
//! its header alone and not listed: a file cut before one is a whole file of its own, which must read as this one does.

mod boxes;
mod scan;
mod tables;
#[cfg(test)]
mod tests;
mod track;

use std::fmt;

use rocketfactory_core::{Format, Limits};

use crate::ReadError;
use crate::kept::Kept;

pub use tables::Sample;
pub use track::Passed;

const FORMAT: &str = "MP4";

/// Bytes a file is read from, at any place. A slice of bytes is one.
pub trait ByteSource {
    /// The bytes there are. It is asked once, before anything is read, and what is read is held to it.
    fn len(&self) -> u64;

    /// Whether there are no bytes.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Fills `buf` with the bytes from `offset`.
    ///
    /// # Errors
    ///
    /// [`SourceError`] where the bytes are not there or cannot be read. The read is not tried again.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError>;
}

/// A source's bytes were not there, or could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceError;

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "The bytes asked for are not there, or could not be read.")
    }
}

impl ByteSource for [u8] {
    fn len(&self) -> u64 {
        self.len() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError> {
        let at = usize::try_from(offset).map_err(|_| SourceError)?;
        let end = at.checked_add(buf.len()).ok_or(SourceError)?;
        buf.copy_from_slice(self.get(at..end).ok_or(SourceError)?);
        Ok(())
    }
}

/// What a movie is held to, beside the format's [`Limits`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mp4Limits {
    /// Bytes of `moov`, which is read whole.
    pub moov: u64,
    /// Bytes of all that is kept of it, `moov` included while it is held.
    pub kept: u64,
    /// Top-level boxes, each of which is a read of its header.
    pub top: u64,
    /// Boxes visited within `moov`.
    pub boxes: u64,
    /// Tracks.
    pub tracks: u64,
    /// Sample descriptions of a track.
    pub descriptions: u64,
    /// Bytes of one box of a sample entry, or of an entry of no known kind.
    pub child: u64,
    /// Edits of a track.
    pub edits: u64,
    /// Samples of a track whose sizes are a table, each kept.
    pub sizes: u64,
}

impl Mp4Limits {
    /// The usual limits.
    pub const DEFAULT: Self = Self {
        moov: 64 << 20,
        kept: 256 << 20,
        top: 4_096,
        boxes: 100_000,
        tracks: 64,
        descriptions: 8,
        child: 1 << 20,
        edits: 1_024,
        sizes: 1 << 24,
    };
}

/// A movie: its timescale and its tracks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Movie {
    /// Its major brand, from `ftyp`.
    pub brand: [u8; 4],
    /// Units of its time a second, in which its edits' durations are counted.
    pub timescale: u32,
    /// Its tracks, in the order the file gives them.
    pub tracks: Vec<Track>,
    /// The boxes within `moov` but outside its tracks that are passed over, not read, in the order found.
    pub passed: Vec<Passed>,
}

/// What a track holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Pictures (`vide`).
    Video,
    /// Sound (`soun`).
    Audio,
    /// Anything else, by its handler.
    Other,
}

/// A track: what it is, its timescale, its descriptions and edits, and the tables that find each of its samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    /// Its id, above 0 and its own among the movie's.
    pub id: u32,
    /// What it holds.
    pub kind: Kind,
    /// Its handler's four letters.
    pub handler: [u8; 4],
    /// Units of its time a second.
    pub timescale: u32,
    /// Its length in its own time: the sum of its samples' durations.
    pub duration: u64,
    /// The length its header states, often all ones for "unknown"; kept as stated and never used as a bound.
    pub stated: u64,
    /// Its header's matrix, nine values in 16.16 (and 2.30 for the third column), as written.
    pub matrix: [i32; 9],
    /// Its header's flags, as written: 1 where it is enabled, 2 in the movie, 4 in its preview.
    pub flags: u32,
    /// Its header's width and height, in 16.16, as written: the size it is shown at before its matrix.
    pub size: [u32; 2],
    /// Its sample descriptions, numbered from 1.
    pub descriptions: Vec<Description>,
    /// Its edit list, empty where it has none.
    pub edits: Vec<Edit>,
    /// The boxes within it that are passed over, not read, in the order found.
    pub passed: Vec<Passed>,
    tables: tables::Tables,
}

/// A sample description: its entry's four letters, what it says of its pictures or sound, and its boxes as bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Description {
    /// The sample entry's four letters, which name its codec (`avc1`, `mp4a`, ...).
    pub code: [u8; 4],
    /// What it says of its samples.
    pub shape: Shape,
    /// Each box of a video or sound entry, by its name and as its bytes after its header (`avcC`, `esds`, `colr`, ...).
    pub boxes: Vec<Child>,
}

/// What a sample description says of its samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Pictures of so many pixels, held to the format's pixels.
    Video {
        /// Pixels across.
        width: u16,
        /// Pixels down.
        height: u16,
    },
    /// Sound.
    Audio {
        /// Channels.
        channels: u16,
        /// Bits of a sample, as the entry states it.
        bits: u16,
        /// Samples a second, in 16.16, as written.
        rate: u32,
    },
    /// An entry of another kind: its bytes after its data reference, whole.
    Other(Vec<u8>),
}

/// A box of a sample entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Child {
    /// Its four letters.
    pub name: [u8; 4],
    /// Its bytes after its header.
    pub bytes: Vec<u8>,
}

/// An edit: so long of the movie shows the track from a media time, or nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edit {
    /// Its length in the movie's timescale.
    pub duration: u64,
    /// The presentation time in the track's timescale it shows from, or −1 for an empty edit.
    pub media_time: i64,
}

impl Track {
    /// How many samples it has.
    #[must_use]
    pub fn samples(&self) -> u64 {
        self.tables.count
    }

    /// Sample `n`, counted from 0, or `None` past its last.
    #[must_use]
    pub fn sample(&self, n: u64) -> Option<Sample> {
        self.tables.sample(n)
    }

    /// The first and last sample of every run of its tables and of every chunk, in order, each once, and at most
    /// `most` of them: where its tables change, so where a reader of them is likeliest to go wrong.
    #[must_use]
    pub fn edges(&self, most: usize) -> Vec<u64> {
        self.tables.edges(most)
    }

    /// The last sample at or before sample `n` that a decoder may start at, or `None` where there is none.
    #[must_use]
    pub fn sync_before(&self, n: u64) -> Option<u64> {
        self.tables.sync_before(n)
    }
}

/// The movie in `source`, held to the usual limits.
///
/// # Errors
///
/// [`ReadError::NotAllowed`] for a file on no signature of the allowlist, [`ReadError::NotOfKind`] for one of another
/// format, [`ReadError::Source`] where the source fails, and what is wrong with the first thing in it that is.
pub fn read(source: &(impl ByteSource + ?Sized)) -> Result<Movie, ReadError> {
    read_within(source, &Mp4Limits::DEFAULT, &Format::Mp4.limits())
}

/// [`read`], held to other limits.
///
/// # Errors
///
/// As [`read`].
pub fn read_within(source: &(impl ByteSource + ?Sized), limits: &Mp4Limits, core: &Limits) -> Result<Movie, ReadError> {
    parts(source, limits, core).map(|it| it.0)
}

/// The movie, the bytes charged for it and the steps taken.
fn parts(
    source: &(impl ByteSource + ?Sized),
    limits: &Mp4Limits,
    core: &Limits,
) -> Result<(Movie, u64, u64), ReadError> {
    let mut kept = Kept::new(limits.kept, "bytes of what it says");
    let mut from = scan::Reads::new(source, limits);
    let scanned = scan::scan(&mut from, limits, &mut kept)?;
    let moov = from.moov(&scanned, &mut kept)?;
    let walk = boxes::Walk::new(limits, core);
    let mut movie = track::movie(&moov, &walk, &scanned, limits, core, &mut kept)?;
    kept.step(walk.visited());
    movie.brand = scanned.brand;
    Ok((movie, kept.kept(), kept.steps()))
}
