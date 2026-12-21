//! A movie in the ISO base media file format (MP4), its container read by tables (card 76) and its pictures sought through [`seek`] (card 77).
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
pub mod seek;
mod tables;
#[cfg(test)]
mod tests;
mod track;

use rocketfactory_media::Budget;

use rocketfactory_core::{Format, Limits};

use crate::ReadError;
use crate::kept::Kept;

pub use tables::Sample;
pub use track::Passed;

const FORMAT: &str = "MP4";

pub use rocketfactory_media::mp4::{
    ByteSource, Child, Description, Edit, Kind, MovieLimits as Mp4Limits, Shape, SourceError,
};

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
    held: u64,
}

impl Movie {
    /// Bytes charged for the read, including temporary storage for the movie header.
    /// Release this amount once the movie returned by [`read_charged`] is dropped.
    #[must_use]
    pub const fn held(&self) -> u64 {
        self.held
    }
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

impl Track {
    /// How many samples it has.
    #[must_use]
    pub fn samples(&self) -> u64 {
        self.tables.count
    }

    /// Samples in decode order, in constant time per sample without searches or allocation.
    pub fn walk(&self) -> impl Iterator<Item = Sample> + '_ {
        self.tables.walk()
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
    read_charged(source, limits, core, &mut Budget::new(limits.kept))
}

/// Reads within both the movie limits and the caller's remaining budget.
/// [`Movie::held`] gives the exact charge to release when the movie is dropped.
///
/// # Errors
///
/// [`ReadError::Budget`] if the caller has less room than the movie limit and this read exceeds it.
/// Otherwise as for [`read_within`], including ties. A refusal leaves the caller's budget unchanged.
pub fn read_charged(
    source: &(impl ByteSource + ?Sized),
    limits: &Mp4Limits,
    core: &Limits,
    budget: &mut Budget,
) -> Result<Movie, ReadError> {
    let before = budget.charged();
    let mut movie =
        Kept::using(budget, limits.kept, "bytes of what it says", |kept| parse(source, limits, core, kept))?;
    movie.held = budget.charged() - before;
    Ok(movie)
}

fn parse(
    source: &(impl ByteSource + ?Sized),
    limits: &Mp4Limits,
    core: &Limits,
    kept: &mut Kept,
) -> Result<Movie, ReadError> {
    let mut from = scan::Reads::new(source, limits);
    let scanned = scan::scan(&mut from, limits, kept)?;
    let moov = from.moov(&scanned, kept)?;
    let walk = boxes::Walk::new(limits, core);
    let mut movie = track::movie(&moov, &walk, &scanned, limits, core, kept)?;
    kept.step(walk.visited());
    movie.brand = scanned.brand;
    Ok(movie)
}
