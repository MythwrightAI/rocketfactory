//! One track streamed to a seekable destination, or a whole movie to any writer.
//! Payloads are never buffered here. Both paths use the same timing and chunk tables.

use super::{Description, Fate, Header, Kind, MovieLimits, Parent, Shape, row};
use crate::{Budget, BudgetError};
use std::fmt;
use std::io::{self, Seek, SeekFrom, Write};
mod boxes;
use boxes::{file_type, moov};

/// The common clock.
#[derive(Clone, Copy, Debug)]
pub struct MovieSpec {
    /// Movie ticks per second.
    pub timescale: u32,
}

/// Track metadata. Presentation times are relative to the first unit.
#[derive(Clone, Debug)]
pub struct TrackSpec {
    /// Unique, nonzero track identifier.
    pub id: u32,
    /// Video or audio.
    pub kind: Kind,
    /// Four-byte handler type.
    pub handler: [u8; 4],
    /// UTF-8 handler name without a terminator.
    pub handler_name: String,
    /// Media ticks per second.
    pub timescale: u32,
    /// Track transformation in MP4 fixed point.
    pub matrix: [i32; 9],
    /// Three lower-case language letters.
    pub language: [u8; 3],
    /// Leading gap in movie ticks.
    pub place: u64,
    /// Initial media ticks to omit.
    pub skip: u32,
    /// Exact displayed length in movie ticks, required for sound.
    pub length: Option<u64>,
}

/// An already framed sample in decode order.
#[derive(Clone, Copy, Debug)]
pub struct Unit<'a> {
    /// Encoded payload, passed through unchanged.
    pub bytes: &'a [u8],
    /// Presentation timestamp in track ticks.
    pub presentation: i64,
    /// Decode delta in track ticks.
    pub duration: u32,
    /// Random access sample.
    pub sync: bool,
    /// One-based description index.
    pub description: u32,
}

/// Borrowed track for a movie written with its tables first.
pub struct Whole<'a> {
    /// Track metadata.
    pub spec: &'a TrackSpec,
    /// Entries in index order.
    pub descriptions: &'a [Description],
    /// Samples in decode order. Only metadata is examined before the payload pass.
    pub units: &'a [Unit<'a>],
}

/// Completed output.
#[derive(Debug)]
pub struct Written {
    /// Total bytes including headers.
    pub bytes: u64,
}

/// Why no complete movie was delivered.
#[derive(Debug)]
pub enum MuxError {
    /// Invalid input or a movie limit.
    Invalid(&'static str),
    /// A presentation is off the frame grid, repeated or missing.
    Grid(&'static str),
    /// The displacement exceeds the reorder window.
    Window,
    /// A composition offset would exceed the reader's bound.
    Offset,
    /// An invalid decode delta or displayed length.
    Duration(&'static str),
    /// An invalid sample description or index.
    Description(&'static str),
    /// The shared allowance ran out.
    Budget(BudgetError),
    /// Destination failure.
    Io(io::Error),
}
impl fmt::Display for MuxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Window => write!(f, "The movie was not written: a picture is reordered by more than 16 frames."),
            Self::Offset => write!(f, "The movie was not written: a composition offset exceeds i32::MAX."),
            Self::Grid(reason) | Self::Description(reason) | Self::Duration(reason) | Self::Invalid(reason) => {
                write!(f, "The movie was not written: {reason}.")
            }
            Self::Budget(e) => e.fmt(f),
            Self::Io(e) => write!(f, "The movie could not be written: {e}."),
        }
    }
}
impl std::error::Error for MuxError {}
impl From<io::Error> for MuxError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<BudgetError> for MuxError {
    fn from(e: BudgetError) -> Self {
        Self::Budget(e)
    }
}
type Result<T> = std::result::Result<T, MuxError>;
use MuxError::Invalid;
fn require(ok: bool, why: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(Invalid(why)) }
}
fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or(Invalid("the file size overflows"))
}
const TIME: u64 = 1 << 62;

// Charge every live allocation including both rooms during growth. The caller
// owns the shared budget and may use it for another muxer between calls.
struct Account {
    limits: MovieLimits,
    held: u64,
}
impl Account {
    fn block<T>(&mut self, b: &mut Budget, n: usize) -> Result<u64> {
        if n == 0 {
            return Ok(0);
        }
        let mut local = Budget::new(self.limits.kept - self.held);
        local.list::<T>(n as u64).map_err(|_| Invalid("the movie exceeds its memory limit"))?;
        let bytes = local.charged();
        b.charge(bytes)?;
        self.held += bytes;
        Ok(bytes)
    }
    fn give(&mut self, b: &mut Budget, n: u64) -> Result<()> {
        b.release(n)?;
        self.held -= n;
        Ok(())
    }
    fn grow<T>(&mut self, b: &mut Budget, v: &mut Vec<T>, more: usize) -> Result<()> {
        let old = v.capacity();
        let need = v.len().checked_add(more).ok_or(Invalid("the table size overflows"))?;
        if need <= old {
            return Ok(());
        }
        let room = need.max(old.saturating_mul(2)).max(4);
        self.block::<T>(b, room)?;
        v.try_reserve_exact(room - v.len()).map_err(|_| Invalid("the table does not fit in memory"))?;
        if old != 0 {
            self.give(b, (old * size_of::<T>()) as u64 + rocketfactory_core::BLOCK as u64)?;
        }
        Ok(())
    }
}

fn check_spec(movie: &MovieSpec, t: &TrackSpec, l: &MovieLimits) -> Result<()> {
    require(l.top >= 3, "three top-level boxes are required")?;
    require(l.tracks > 0, "the track limit is zero")?;
    require(t.id != 0, "the track id is zero")?;
    require(movie.timescale != 0 && t.timescale != 0, "a timescale is zero")?;
    require(
        t.language.iter().all(u8::is_ascii_lowercase) && !t.handler_name.contains('\0'),
        "the language or handler name is invalid",
    )?;
    match t.kind {
        Kind::Video => require(
            &t.handler == b"vide" && t.timescale == movie.timescale,
            "pictures need a video handler and the movie clock",
        ),
        Kind::Audio => require(
            &t.handler == b"soun" && t.timescale == 48000 && t.place == 0 && t.length.is_some(),
            "sound needs a sound handler, 48000 ticks per second and one nonempty edit",
        ),
        Kind::Other => Err(Invalid("only pictures and sound can be written")),
    }
}
fn description(t: &TrackSpec, d: &Description, l: &MovieLimits) -> Result<()> {
    let allowed = |p, n| !matches!(row(p, n).map(|r| r.fate), Some(Fate::Refused(_)));
    if !allowed(Parent::In(*b"stsd"), d.code) {
        return Err(MuxError::Description("encrypted sample entries are unsupported"));
    }
    match (&d.shape, t.kind) {
        (Shape::Video { width, height }, Kind::Video) => {
            let pixels = u64::from(*width) * u64::from(*height);
            if pixels == 0 || pixels > rocketfactory_core::Format::Mp4.limits().pixels {
                return Err(MuxError::Description("invalid picture dimensions"));
            }
        }
        (Shape::Audio { .. }, Kind::Audio) => {}
        _ => return Err(Invalid("the sample entry has the wrong shape")),
    }
    for c in &d.boxes {
        if !allowed(Parent::Entry, c.name) {
            return Err(MuxError::Description("protected samples are unsupported"));
        }
        if c.bytes.len() as u64 > l.child {
            return Err(MuxError::Description("a description child exceeds its byte limit"));
        }
    }
    Ok(())
}

struct Sample {
    size: u32,
    delta: u32,

    sync: bool,
    desc: u32,
}
#[derive(Default)]
struct Table {
    samples: Vec<Sample>,
    // Run length and displacement in frames.
    shifts: Vec<(u32, i8)>,
    origin: i64,
    window: u64,
    duration: u64,
    delay: u64,
    largest: u64,
    bytes: u64,
    shown: u64,
    chunks: Vec<Chunk>,
}
struct Chunk {
    first: usize,
    end: usize,
    time: u64,
    offset: u64,
}
impl Table {
    fn push(&mut self, t: &TrackSpec, count: usize, u: Unit<'_>, a: &mut Account, b: &mut Budget) -> Result<()> {
        let n = self.samples.len() as u64;
        require(n < a.limits.sizes && n < u64::from(u32::MAX), "the sample count exceeds the size table limit")?;
        if u.description == 0 || u.description as usize > count {
            return Err(MuxError::Description("a sample names an undeclared description"));
        }
        require(!u.bytes.is_empty(), "a sample is empty")?;
        let size = u32::try_from(u.bytes.len()).map_err(|_| Invalid("a sample is too large"))?;
        if u.duration == 0 {
            return Err(MuxError::Duration("a sample has zero duration"));
        }
        if n == 0 {
            require(u.sync, "the first sample must be a sync sample")?;
            self.origin = u.presentation;
        }
        let p = u
            .presentation
            .checked_sub(self.origin)
            .and_then(|p| u64::try_from(p).ok())
            .ok_or(MuxError::Grid("a presentation precedes the first or overflows"))?;
        let delta = u64::from(u.duration);

        if t.kind == Kind::Video {
            if self.samples.first().is_some_and(|s| s.delta != u.duration) {
                return Err(MuxError::Duration("variable frame duration is unsupported"));
            }
            if !p.is_multiple_of(delta) {
                return Err(MuxError::Grid("a picture is off the frame grid"));
            }
            let frame = p / delta;
            if frame.abs_diff(n) > 16 {
                return Err(MuxError::Window);
            }
            // At decode index n, bit 16 denotes n. Discard the oldest
            // slot only once its last possible decode position has passed.
            let bit = 1 << (frame + 16 - n);
            if self.window & bit != 0 {
                return Err(MuxError::Grid("a presentation time is duplicated"));
            }
            self.window |= bit;
            if n >= 16 && self.window & 1 == 0 {
                return Err(MuxError::Grid("a picture is missing from the grid"));
            }
            self.window >>= 1;
            self.delay = self.delay.max(self.duration.saturating_sub(p));
            self.largest = self.largest.max(p.saturating_sub(self.duration));
            if self.delay + self.largest > i32::MAX as u64 {
                return Err(MuxError::Offset);
            }
            let distance = (frame as i64 - n as i64) as i8;
            if let Some(last) = self.shifts.last_mut().filter(|last| last.1 == distance) {
                last.0 += 1;
            } else {
                a.grow(b, &mut self.shifts, 1)?;
                self.shifts.push((1, distance));
            }
        } else if p != self.duration {
            return Err(MuxError::Duration("sound packets have a gap or overlap"));
        }
        require(self.duration + delta + self.delay <= TIME, "a media time exceeds 2^62")?;
        a.grow(b, &mut self.samples, 1)?;
        self.samples.push(Sample { size, delta: u.duration, sync: u.sync, desc: u.description });
        self.duration += delta;
        self.bytes = add(self.bytes, u64::from(size))?;
        Ok(())
    }

    fn complete(&mut self, m: &MovieSpec, t: &TrackSpec, a: &mut Account, b: &mut Budget) -> Result<()> {
        require(!self.samples.is_empty(), "the track contains no samples")?;
        if self.window >> 16 != 0 {
            return Err(MuxError::Grid("a picture is missing from the grid"));
        }
        let available = self.duration.checked_sub(u64::from(t.skip)).ok_or(Invalid("the skip exceeds the track"))?;
        let span = u128::from(available) * u128::from(m.timescale);
        let scale = u128::from(t.timescale);
        self.shown = if let Some(length) = t.length {
            if u128::from(length) * scale > span {
                return Err(MuxError::Duration("the samples do not cover the edit"));
            }
            length
        } else {
            if !span.is_multiple_of(scale) {
                return Err(MuxError::Duration("the duration is not whole in movie ticks"));
            }
            (span / scale) as u64
        };
        if self.shown == 0 || add(t.place, self.shown)? > TIME {
            return Err(MuxError::Duration("invalid displayed duration"));
        }
        require(self.edit_count(t) <= a.limits.edits, "the edit count exceeds its limit")?;
        self.chunks(t.timescale, a, b)
    }
    fn edit_count(&self, t: &TrackSpec) -> u64 {
        if t.place > 0 { 2 } else { u64::from(t.length.is_some() || t.skip != 0 || self.delay != 0) }
    }
    // Boundaries depend only on the samples, never on source file layout.
    fn chunks(&mut self, scale: u32, a: &mut Account, b: &mut Budget) -> Result<()> {
        let mut time = 0;
        let mut first = 0;
        while first < self.samples.len() {
            let start = time;
            let mut end = first;
            for s in &self.samples[first..] {
                let next = time + u64::from(s.delta);
                if end > first && (s.desc != self.samples[first].desc || next - start > u64::from(scale)) {
                    break;
                }
                time = next;
                end += 1;
            }
            a.grow(b, &mut self.chunks, 1)?;
            self.chunks.push(Chunk { first, end, time: start, offset: 0 });
            first = end;
        }
        Ok(())
    }
}

struct Track<'a> {
    spec: &'a TrackSpec,
    descriptions: &'a [Description],
    table: Table,
    offsets: usize,
}

/// One streaming track. Use the same budget for every call. After an error
/// abandon the stream and discard the destination. Finish consumes the stream
/// and releases its charges even on error.
pub struct Muxer<W> {
    to: W,
    movie: MovieSpec,
    spec: TrackSpec,
    descriptions: Vec<Description>,
    table: Table,
    account: Account,
    failed: bool,
}
impl<W: Write + Seek> Muxer<W> {
    /// Starts at byte zero of an empty destination.
    ///
    /// # Errors
    /// Invalid metadata, lack of room or a destination failure.
    pub fn new(
        mut to: W,
        movie: MovieSpec,
        track: TrackSpec,
        limits: &MovieLimits,
        budget: &mut Budget,
    ) -> Result<Self> {
        check_spec(&movie, &track, limits)?;
        require(to.seek(SeekFrom::End(0))? == 0, "the streaming destination is not empty")?;
        let mut account = Account { limits: *limits, held: 0 };
        // The window is inline in a streaming muxer. Whole-file tables
        // already include it in their charged Track allocation.
        if track.kind == Kind::Video {
            require(limits.kept >= 8, "the movie exceeds its memory limit")?;
            budget.charge(8)?;
            account.held = 8;
        }
        if let Err(e) = account.block::<u8>(budget, track.handler_name.capacity()) {
            account.give(budget, account.held)?;
            return Err(e);
        }
        if let Err(e) = file_type(&mut to).and_then(|()| Ok(to.write_all(&Header::PLACEHOLDER)?)) {
            account.give(budget, account.held)?;
            return Err(e);
        }
        Ok(Self { to, movie, spec: track, account, table: Table::default(), descriptions: Vec::new(), failed: false })
    }
    /// Declares a one-based entry before its first sample.
    ///
    /// # Errors
    /// A gap, changed entry, invalid shape or exhausted allowance.
    pub fn describe(&mut self, index: u32, d: Description, budget: &mut Budget) -> Result<()> {
        require(!self.failed, "the stream has already failed")?;
        self.failed = true;
        let n = index.checked_sub(1).ok_or(MuxError::Description("description indices start at one"))? as usize;
        if let Some(old) = self.descriptions.get(n) {
            if old != &d {
                return Err(MuxError::Description("a declared description changed"));
            }
        } else {
            let a = &mut self.account;
            if n != self.descriptions.len() {
                return Err(MuxError::Description("description indices must have no gaps"));
            }
            if n as u64 >= a.limits.descriptions.min(8) {
                return Err(MuxError::Description("too many descriptions"));
            }
            description(&self.spec, &d, &a.limits)?;
            a.block::<super::Child>(budget, d.boxes.capacity())?;
            for c in &d.boxes {
                a.block::<u8>(budget, c.bytes.capacity())?;
            }
            a.grow(budget, &mut self.descriptions, 1)?;
            self.descriptions.push(d);
        }
        self.failed = false;
        Ok(())
    }
    /// Writes one payload immediately, retaining only table data.
    ///
    /// # Errors
    /// Invalid timing, size or description, lack of space or a write failure.
    pub fn push(&mut self, unit: Unit<'_>, budget: &mut Budget) -> Result<()> {
        require(!self.failed, "the stream has already failed")?;
        self.failed = true;
        self.table.push(&self.spec, self.descriptions.len(), unit, &mut self.account, budget)?;
        self.to.write_all(unit.bytes)?;
        self.failed = false;
        Ok(())
    }
    /// Drops the unfinished track without patching or flushing.
    pub fn abandon(self, budget: &mut Budget) {
        budget.release(self.account.held).expect("the stream's original budget");
    }
    /// Flushes the completed tables before publishing the payload size, then flushes again.
    ///
    /// # Errors
    /// An incomplete track, a limit or a destination error.
    pub fn finish(mut self, budget: &mut Budget) -> Result<Written> {
        let result = self.finish_inner(budget);
        self.account.give(budget, self.account.held)?;
        result
    }
    fn finish_inner(&mut self, b: &mut Budget) -> Result<Written> {
        require(!self.failed, "the stream has already failed")?;
        let a = &mut self.account;
        self.table.complete(&self.movie, &self.spec, a, b)?;
        let size = add(16, self.table.bytes)?;
        let mut tracks = [Track {
            spec: &self.spec,
            descriptions: &self.descriptions,
            table: std::mem::take(&mut self.table),
            offsets: 0,
        }];
        let mut at = boxes::FTYP + 16;
        for c in &mut tracks[0].table.chunks {
            c.offset = at;
            for s in &tracks[0].table.samples[c.first..c.end] {
                at = add(at, u64::from(s.size))?;
            }
        }
        let data = moov(&self.movie, &mut tracks, a, b)?;
        let bytes = add(at, data.len() as u64)?;
        self.to.write_all(&data)?;
        self.to.flush()?;
        self.to.seek(SeekFrom::Start(boxes::FTYP + 8))?;
        self.to.write_all(&size.to_be_bytes())?;
        self.to.flush()?;
        Ok(Written { bytes })
    }
}

/// Writes a complete movie with metadata first. Chunks with equal decode
/// times are ordered by increasing track id. All charges are returned on exit.
///
/// # Errors
/// Invalid tracks, exhausted limits or an output error.
pub fn write_whole(
    mut to: impl Write,
    movie: &MovieSpec,
    tracks: &[Whole<'_>],
    limits: &MovieLimits,
    budget: &mut Budget,
) -> Result<Written> {
    let mut a = Account { limits: *limits, held: 0 };
    let result = whole(&mut to, movie, tracks, &mut a, budget);
    a.give(budget, a.held)?;
    result
}
fn whole(to: &mut impl Write, m: &MovieSpec, inputs: &[Whole<'_>], a: &mut Account, b: &mut Budget) -> Result<Written> {
    let l = a.limits;
    require(!inputs.is_empty() && inputs.len() as u64 <= l.tracks.min(64), "invalid number of tracks")?;
    let mut tracks = Vec::new();
    a.grow(b, &mut tracks, inputs.len())?;

    let mut size = 16;
    for (i, input) in inputs.iter().enumerate() {
        let t = input.spec;
        check_spec(m, t, &l)?;
        require(!inputs[..i].iter().any(|x| x.spec.id == t.id), "track identifiers must differ")?;
        if input.descriptions.len() as u64 > l.descriptions.min(8) {
            return Err(MuxError::Description("too many descriptions"));
        }
        for d in input.descriptions {
            description(t, d, &l)?;
        }
        let mut table = Table::default();
        for &u in input.units {
            table.push(t, input.descriptions.len(), u, a, b)?;
        }
        table.complete(m, t, a, b)?;
        size = add(size, table.bytes)?;
        tracks.push(Track { spec: t, descriptions: input.descriptions, table, offsets: 0 });
    }
    // Compare rational times exactly. co64 keeps the header length independent of placement.
    let mut data = moov(m, &mut tracks, a, b)?;
    let mut at = add(boxes::FTYP + 16, data.len() as u64)?;
    let bytes = add(at, size - 16)?;
    for (i, j) in interleave(&tracks) {
        let t = &tracks[i];
        let pos = t.offsets + 8 * j;
        data[pos..pos + 8].copy_from_slice(&at.to_be_bytes());
        let c = &t.table.chunks[j];
        for s in &t.table.samples[c.first..c.end] {
            at += u64::from(s.size);
        }
    }
    file_type(to)?;
    to.write_all(&data)?;
    let mut header = [0; 16];
    Header::write_wide(*b"mdat", size, &mut header).map_err(|_| Invalid("invalid payload size"))?;
    to.write_all(&header)?;
    for (i, j) in interleave(&tracks) {
        let c = &tracks[i].table.chunks[j];
        for u in &inputs[i].units[c.first..c.end] {
            to.write_all(u.bytes)?;
        }
    }
    to.flush()?;
    Ok(Written { bytes })
}

// Merge at most 64 monotone sequences. Repeat the same walk for the payload
// instead of retaining a second copy of the chunk order.
fn interleave<'a>(tracks: &'a [Track<'_>]) -> impl Iterator<Item = (usize, usize)> + 'a {
    let mut next = [0usize; 64];
    std::iter::from_fn(move || {
        let (i, _, _, _) = tracks
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let c = t.table.chunks.get(next[i])?;
                Some((i, u128::from(c.time), u128::from(t.spec.timescale), t.spec.id))
            })
            .min_by(|&(_, x, a, id), &(_, y, b, other)| (x * b).cmp(&(y * a)).then(id.cmp(&other)))?;
        let j = next[i];
        next[i] += 1;
        Some((i, j))
    })
}
