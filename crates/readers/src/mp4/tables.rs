//! A track's sample tables, each checked against the others as it is read and kept as runs: a sample is found by its
//! number in time logarithmic in the runs, and nothing is made per sample but a table of sizes the file gives.

use rocketfactory_core::Limits;

use super::boxes::Fields;
use super::scan::Scanned;
use super::{FORMAT, Mp4Limits};
use crate::ReadError;
use crate::error::{corrupt, invalid, within};
use crate::kept::Kept;

/// How far from 0 any time may be, decode or presentation, in a track's units.
const TIME: i128 = 1 << 62;

/// Samples between two running sums of a table of sizes.
const SUMS: u64 = 256;

/// A sample: where its bytes are, how many, when it is decoded and shown, its description, and whether a decoder may
/// start at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    /// Its first byte in the file.
    pub offset: u64,
    /// Its bytes.
    pub size: u32,
    /// When it is decoded, in its track's units.
    pub decode: u64,
    /// When it is shown, in its track's units; below 0 where an offset puts it there.
    pub presentation: i64,
    /// Its description, numbered from 1.
    pub description: u32,
    /// Whether a decoder may start at it.
    pub sync: bool,
}

/// Sizes of samples: one for all, or a table with a running sum every [`SUMS`] samples.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Sizes {
    Uniform(u32),
    Table { sizes: Vec<u32>, sums: Vec<u64> },
}

/// A run of chunks of `per` samples each, from chunk `chunk` (from 1) and sample `sample` (from 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Run {
    chunk: u32,
    per: u32,
    description: u32,
    sample: u32,
}

/// A run of samples `delta` apart in decode time, from sample `first` at `time`; the next run says where it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Time {
    time: u64,
    first: u32,
    delta: u32,
}

/// A run of samples shown `offset` after they are decoded, from sample `first`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Offset {
    first: u32,
    offset: i32,
}

/// The tables of a track's samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Tables {
    pub(super) count: u64,
    sizes: Sizes,
    chunks: Vec<u64>,
    runs: Vec<Run>,
    times: Vec<Time>,
    offsets: Vec<Offset>,
    sync: Option<Vec<u32>>,
    /// The sum of the samples' durations.
    pub(super) duration: u64,
    /// The latest end of a sample's presentation, 0 where there is none.
    pub(super) end: i64,
}

/// The boxes of a sample table, as found.
pub(super) struct Boxes<'a> {
    pub(super) stsz: &'a [u8],
    pub(super) stsc: &'a [u8],
    pub(super) stts: &'a [u8],
    pub(super) ctts: Option<&'a [u8]>,
    /// `stco`'s or `co64`'s body, and whether it is `co64`.
    pub(super) chunks: (&'a [u8], bool),
    pub(super) stss: Option<&'a [u8]>,
}

fn table_version(fields: &mut Fields<'_>, name: &[u8; 4]) -> Result<u8, ReadError> {
    super::boxes::version(b"stbl", name, fields.version()?, "version of a sample table")
}

/// The tables of a track with `descriptions` sample descriptions, and the bytes all its samples come to.
pub(super) fn tables(
    found: &Boxes<'_>,
    descriptions: u32,
    scanned: &Scanned,
    limits: &Mp4Limits,
    core: &Limits,
    kept: &mut Kept,
) -> Result<(Tables, u128), ReadError> {
    let (count, sizes) = sizes(found.stsz, limits, core, kept)?;
    let chunks = chunks(found.chunks, kept)?;
    let runs = runs(found.stsc, count, chunks.len() as u64, descriptions, kept)?;
    let (times, duration) = times(found.stts, count, kept)?;
    let offsets = match found.ctts {
        Some(ctts) => offsets(ctts, count, kept)?,
        None => Vec::new(),
    };
    let sync = match found.stss {
        Some(stss) => Some(sync(stss, count, kept)?),
        None => None,
    };
    let mut tables = Tables { count, sizes, chunks, runs, times, offsets, sync, duration, end: 0 };
    tables.end = tables.presented(kept)?;
    let bytes = tables.held(scanned, kept)?;
    Ok((tables, bytes))
}

fn sizes(stsz: &[u8], limits: &Mp4Limits, core: &Limits, kept: &mut Kept) -> Result<(u64, Sizes), ReadError> {
    let mut fields = Fields::new(stsz, "table of sample sizes");
    table_version(&mut fields, b"stsz")?;
    let uniform = fields.u32()?;
    let count = within("frames", Some(u64::from(fields.u32()?)), core.frames)?;
    if uniform != 0 {
        return Ok((count, Sizes::Uniform(uniform)));
    }
    within("samples whose sizes are given one by one", Some(count), limits.sizes)?;
    if count.saturating_mul(4) > fields.remaining() as u64 {
        return Err(ReadError::Truncated { format: FORMAT, what: "table of sample sizes" });
    }
    kept.list::<u32>(count)?;
    let mut sizes = crate::error::buffer(count as usize)?;
    for _ in 0..count {
        kept.step(1);
        sizes.push(fields.u32()?);
    }
    let marks = count.div_ceil(SUMS);
    kept.list::<u64>(marks)?;
    let mut sums = crate::error::buffer(marks as usize)?;
    let mut sum = 0u64;
    kept.step(count);
    for (n, &size) in sizes.iter().enumerate() {
        if (n as u64).is_multiple_of(SUMS) {
            sums.push(sum);
        }
        sum += u64::from(size);
    }
    Ok((count, Sizes::Table { sizes, sums }))
}

fn chunks((body, wide): (&[u8], bool), kept: &mut Kept) -> Result<Vec<u64>, ReadError> {
    let mut fields = Fields::new(body, "table of chunk offsets");
    table_version(&mut fields, if wide { b"co64" } else { b"stco" })?;
    let each = if wide { 8 } else { 4 };
    let count = fields.count(each)?;
    kept.list::<u64>(u64::from(count))?;
    let mut chunks = crate::error::buffer(count as usize)?;
    for _ in 0..count {
        kept.step(1);
        chunks.push(if wide { fields.u64()? } else { u64::from(fields.u32()?) });
    }
    Ok(chunks)
}

fn runs(stsc: &[u8], count: u64, chunks: u64, descriptions: u32, kept: &mut Kept) -> Result<Vec<Run>, ReadError> {
    let mut fields = Fields::new(stsc, "table of samples to chunks");
    table_version(&mut fields, b"stsc")?;
    let entries = fields.count(12)?;
    kept.list::<Run>(u64::from(entries))?;
    let mut runs: Vec<Run> = crate::error::buffer(entries as usize)?;
    for _ in 0..entries {
        kept.step(2);
        let (chunk, per, description) = (fields.u32()?, fields.u32()?, fields.u32()?);
        match runs.last() {
            None if chunk != 1 => return invalid(FORMAT, "first chunk of the first run of samples to chunks", chunk),
            Some(last) if chunk <= last.chunk => return corrupt(FORMAT, "the runs of samples to chunks do not rise"),
            _ => {}
        }
        if u64::from(chunk) > chunks {
            return invalid(FORMAT, "first chunk of a run of samples to chunks", chunk);
        }
        if per == 0 {
            return invalid(FORMAT, "samples a chunk", per);
        }
        if description == 0 || description > descriptions {
            return invalid(FORMAT, "sample description of a run of chunks", description);
        }
        runs.push(Run { chunk, per, description, sample: 0 });
    }
    if runs.is_empty() && chunks > 0 {
        return corrupt(FORMAT, "a track's chunks are given no samples");
    }
    // The samples the runs give, each run's chunks to the next run's first, the last's to the last chunk.
    let mut sum = 0u128;
    for n in 0..runs.len() {
        let next = runs.get(n + 1).map_or(chunks + 1, |it| u64::from(it.chunk));
        // Within the count of sizes, a 32-bit field, until a run passes it; one past it is refused below.
        let Ok(sample) = u32::try_from(sum) else { break };
        runs[n].sample = sample;
        sum += u128::from(next - u64::from(runs[n].chunk)) * u128::from(runs[n].per);
        if sum > u128::from(count) {
            break;
        }
    }
    if sum != u128::from(count) {
        return corrupt(FORMAT, "the chunks hold another number of samples than the table of sizes gives");
    }
    Ok(runs)
}

fn times(stts: &[u8], count: u64, kept: &mut Kept) -> Result<(Vec<Time>, u64), ReadError> {
    let mut fields = Fields::new(stts, "table of decode times");
    table_version(&mut fields, b"stts")?;
    let entries = fields.count(8)?;
    kept.list::<Time>(u64::from(entries))?;
    let mut times = crate::error::buffer(entries as usize)?;
    let (mut first, mut time) = (0u64, 0u128);
    for n in 0..entries {
        kept.step(1);
        let (samples, delta) = (fields.u32()?, fields.u32()?);
        if samples == 0 {
            return invalid(FORMAT, "samples of a run of decode times", samples);
        }
        // A sample of no duration is only the last; before it, decode times would not rise.
        if delta == 0 && !(n + 1 == entries && samples == 1) {
            return corrupt(FORMAT, "a sample before the last has no duration");
        }
        if first + u64::from(samples) > count {
            return corrupt(FORMAT, "the decode times give more samples than the table of sizes");
        }
        times.push(Time { time: time as u64, first: first as u32, delta });
        first += u64::from(samples);
        time += u128::from(samples) * u128::from(delta);
        if time > TIME as u128 {
            return corrupt(FORMAT, "a decode time is more than 2^62 from 0");
        }
    }
    if first != count {
        return corrupt(FORMAT, "the decode times give fewer samples than the table of sizes");
    }
    Ok((times, time as u64))
}

fn offsets(ctts: &[u8], count: u64, kept: &mut Kept) -> Result<Vec<Offset>, ReadError> {
    let mut fields = Fields::new(ctts, "table of presentation offsets");
    let signed = table_version(&mut fields, b"ctts")? == 1;
    let entries = fields.count(8)?;
    kept.list::<Offset>(u64::from(entries))?;
    let mut offsets = crate::error::buffer(entries as usize)?;
    let mut first = 0u64;
    for _ in 0..entries {
        kept.step(1);
        let samples = fields.u32()?;
        let offset = if signed {
            fields.i32()?
        } else {
            let offset = fields.u32()?;
            i32::try_from(offset).or_else(|_| invalid(FORMAT, "presentation offset", offset))?
        };
        if samples == 0 {
            return invalid(FORMAT, "samples of a run of presentation offsets", samples);
        }
        if first + u64::from(samples) > count {
            return corrupt(FORMAT, "the presentation offsets give more samples than the table of sizes");
        }
        offsets.push(Offset { first: first as u32, offset });
        first += u64::from(samples);
    }
    if first != count {
        return corrupt(FORMAT, "the presentation offsets give fewer samples than the table of sizes");
    }
    Ok(offsets)
}

fn sync(stss: &[u8], count: u64, kept: &mut Kept) -> Result<Vec<u32>, ReadError> {
    let mut fields = Fields::new(stss, "table of sync samples");
    table_version(&mut fields, b"stss")?;
    let entries = fields.count(4)?;
    kept.list::<u32>(u64::from(entries))?;
    let mut sync: Vec<u32> = crate::error::buffer(entries as usize)?;
    for _ in 0..entries {
        kept.step(1);
        let sample = fields.u32()?;
        if sample == 0 || u64::from(sample) > count || sync.last().is_some_and(|&last| sample <= last) {
            return invalid(FORMAT, "sync sample", sample);
        }
        sync.push(sample);
    }
    Ok(sync)
}

impl Tables {
    /// The latest end of a sample's presentation, every presentation time checked within [`TIME`] of 0 at both ends of
    /// every stretch where its decode run and its offset run are both the same: within one it moves one way only.
    fn presented(&self, kept: &mut Kept) -> Result<i64, ReadError> {
        let (mut sample, mut t, mut o) = (0u64, 0, 0);
        let mut end = if self.count == 0 { 0 } else { i128::MIN };
        let past = |at: i128| (-TIME..=TIME).contains(&at);
        while sample < self.count {
            kept.step(1);
            let time = self.times[t];
            let time_end = self.times.get(t + 1).map_or(self.count, |it| u64::from(it.first));
            let (offset, offset_end) = match self.offsets.get(o) {
                Some(it) => (it.offset, self.offsets.get(o + 1).map_or(self.count, |it| u64::from(it.first))),
                None => (0, self.count),
            };
            let stop = time_end.min(offset_end);
            let at = |n: u64| {
                i128::from(time.time)
                    + i128::from(n - u64::from(time.first)) * i128::from(time.delta)
                    + i128::from(offset)
            };
            let (first, last) = (at(sample), at(stop - 1));
            let after = last + i128::from(time.delta);
            if !(past(first) && past(last) && past(after)) {
                return corrupt(FORMAT, "a presentation time is more than 2^62 from 0");
            }
            end = end.max(after);
            sample = stop;
            t += usize::from(stop == time_end);
            o += usize::from(stop == offset_end);
        }
        Ok(end as i64)
    }

    /// The bytes of samples `from` to `to`, not including `to`.
    fn bytes(&self, from: u64, to: u64) -> u64 {
        match &self.sizes {
            Sizes::Uniform(size) => (to - from) * u64::from(*size),
            Sizes::Table { sizes, sums } => {
                // The sum of the sizes before sample `n`: the running sum at or before it, and at most 255 more.
                let before = |n: u64| {
                    let Some(last) = (sums.len() as u64).checked_sub(1) else { return 0 };
                    let mark = (n / SUMS).min(last);
                    let tail: u64 = sizes[(mark * SUMS) as usize..n as usize].iter().map(|&it| u64::from(it)).sum();
                    sums[mark as usize] + tail
                };
                before(to) - before(from)
            }
        }
    }

    /// That every chunk of a byte or more lies wholly within one media payload; the bytes of all the samples.
    fn held(&self, scanned: &Scanned, kept: &mut Kept) -> Result<u128, ReadError> {
        let mut sample = 0usize;
        let mut all = 0u128;
        for (n, run) in self.runs.iter().enumerate() {
            let next = self.runs.get(n + 1).map_or(self.chunks.len() as u64 + 1, |it| u64::from(it.chunk));
            for chunk in u64::from(run.chunk)..next {
                kept.step(1);
                let bytes = match &self.sizes {
                    Sizes::Uniform(size) => u64::from(run.per) * u64::from(*size),
                    Sizes::Table { sizes, .. } => {
                        let end = sample + run.per as usize;
                        kept.step(u64::from(run.per));
                        let bytes = sizes[sample..end].iter().map(|&it| u64::from(it)).sum();
                        sample = end;
                        bytes
                    }
                };
                if bytes > 0 && !scanned.holds(self.chunks[chunk as usize - 1], bytes, kept) {
                    return corrupt(FORMAT, "a chunk of samples is not wholly within the media");
                }
                all += u128::from(bytes);
            }
        }
        Ok(all)
    }

    /// Each cursor advances at most once per sample. A new chunk resets the running byte position.
    pub(super) fn walk(&self) -> impl Iterator<Item = Sample> + '_ {
        let (mut run, mut time, mut offset, mut sync) = (0, 0, 0, 0);
        let mut position = 0;
        (0..self.count).map(move |n| {
            if self.runs.get(run + 1).is_some_and(|r| u64::from(r.sample) == n) {
                run += 1;
            }
            if self.times.get(time + 1).is_some_and(|t| u64::from(t.first) == n) {
                time += 1;
            }
            if self.offsets.get(offset + 1).is_some_and(|o| u64::from(o.first) == n) {
                offset += 1;
            }
            let r = self.runs[run];
            let into = n - u64::from(r.sample);
            if into.is_multiple_of(u64::from(r.per)) {
                let chunk = u64::from(r.chunk) - 1 + into / u64::from(r.per);
                position = self.chunks[chunk as usize];
            }
            let size = self.size(n);
            let start = position;
            position += u64::from(size);
            let t = self.times[time];
            let decode = t.time + (n - u64::from(t.first)) * u64::from(t.delta);
            let shift = self.offsets.get(offset).map_or(0, |o| o.offset);
            let key = self.sync.as_ref().is_none_or(|keys| {
                let hit = keys.get(sync).is_some_and(|&sample| u64::from(sample) == n + 1);
                sync += usize::from(hit);
                hit
            });
            Sample {
                offset: start,
                size,
                decode,
                presentation: decode as i64 + i64::from(shift),
                description: r.description,
                sync: key,
            }
        })
    }

    fn size(&self, n: u64) -> u32 {
        match &self.sizes {
            Sizes::Uniform(size) => *size,
            Sizes::Table { sizes, .. } => sizes[n as usize],
        }
    }

    pub(super) fn sample(&self, n: u64) -> Option<Sample> {
        if n >= self.count {
            return None;
        }
        let run = self.runs[self.runs.partition_point(|it| u64::from(it.sample) <= n) - 1];
        let into = (n - u64::from(run.sample)) / u64::from(run.per);
        let first = u64::from(run.sample) + into * u64::from(run.per);
        let chunk = self.chunks[(u64::from(run.chunk) - 1 + into) as usize];
        let size = self.size(n);
        let time = self.times[self.times.partition_point(|it| u64::from(it.first) <= n) - 1];
        let decode = time.time + (n - u64::from(time.first)) * u64::from(time.delta);
        let offset = match self.offsets.partition_point(|it| u64::from(it.first) <= n) {
            0 => 0,
            at => self.offsets[at - 1].offset,
        };
        Some(Sample {
            offset: chunk + self.bytes(first, n),
            size,
            decode,
            presentation: decode as i64 + i64::from(offset),
            description: run.description,
            sync: self.sync.as_ref().is_none_or(|it| it.binary_search(&((n + 1) as u32)).is_ok()),
        })
    }

    /// The first and last sample of every run of every table and of every chunk, in order, each once, at most `most`.
    pub(super) fn edges(&self, most: usize) -> Vec<u64> {
        let mut all: Vec<u64> = Vec::new();
        let put = |all: &mut Vec<u64>, from: u64, to: u64| {
            if from < to && all.len() < most {
                all.extend([from, to - 1]);
            }
        };
        let ends = |firsts: &mut dyn Iterator<Item = u64>| {
            let firsts: Vec<u64> = firsts.chain([self.count]).collect();
            firsts.windows(2).map(|it| (it[0], it[1])).collect::<Vec<_>>()
        };
        for (from, to) in ends(&mut self.times.iter().map(|it| u64::from(it.first))) {
            put(&mut all, from, to);
        }
        for (from, to) in ends(&mut self.offsets.iter().map(|it| u64::from(it.first))) {
            put(&mut all, from, to);
        }
        for (n, run) in self.runs.iter().enumerate() {
            let next = self.runs.get(n + 1).map_or(self.chunks.len() as u64 + 1, |it| u64::from(it.chunk));
            let mut sample = u64::from(run.sample);
            for _ in u64::from(run.chunk)..next {
                put(&mut all, sample, sample + u64::from(run.per));
                sample += u64::from(run.per);
                if all.len() >= most {
                    break;
                }
            }
        }
        all.sort_unstable();
        all.dedup();
        all.truncate(most);
        all
    }

    pub(super) fn sync_before(&self, n: u64) -> Option<u64> {
        if n >= self.count {
            return None;
        }
        let Some(sync) = &self.sync else { return Some(n) };
        match sync.partition_point(|&it| u64::from(it) <= n + 1) {
            0 => None,
            at => Some(u64::from(sync[at - 1]) - 1),
        }
    }
}
