//! Frame-exact video seeks on one immutable track and byte source. Only opening a player expands the timing
//! runs, up to the index limit. Frame numbers count in presentation order. Decoder output is addressed by
//! sample number, so delayed and reordered pictures occupy the same positions as immediate ones.

use super::{ByteSource, Kind, Track};
use rocketfactory_media::decode::{DecodeError as Error, Decoder, Packet, Picture};
use std::{collections::VecDeque, ops::RangeInclusive, rc::Rc};

/// Resource bounds independent of the movie reader's metadata allowance.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Maximum entries in the sorted (presentation time, sample number) index.
    pub frames: usize,
    /// Maximum samples fed on a single miss.
    pub run: usize,
    /// Maximum total compressed bytes read on a single miss.
    pub input: u64,
    /// Bytes of picture storage retained between requests. Zero disables caching.
    pub cache: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self { frames: 1 << 20, run: 4096, input: 64 << 20, cache: 128 << 20 }
    }
}

/// A frame in display order and the inclusive decode interval needed to produce it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Zero-based display position.
    pub frame: usize,
    /// Start in track ticks.
    pub presentation: i64,
    /// From the nearest sync sample through the requested sample, both zero-based.
    pub samples: RangeInclusive<u64>,
}

/// A player owns its decoder and cache. Caller-held references and the current result are outside the cache budget.
pub struct Player<'a, S: ?Sized, D: Decoder> {
    track: &'a Track,
    source: &'a S,
    decoder: D,
    limits: Limits,
    order: Vec<(i64, u64)>,
    cache: VecDeque<Rc<Picture<D::Frame>>>,
    held: u64,
}

impl<'a, S: ByteSource + ?Sized, D: Decoder> Player<'a, S, D> {
    /// Bind a track to the unchanged source it was read from.
    ///
    /// # Errors
    ///
    /// Refuses non-video tracks and indexes past the frame limit.
    pub fn new(track: &'a Track, source: &'a S, decoder: D, limits: Limits) -> Result<Self, Error> {
        if track.kind != Kind::Video || track.timescale == 0 {
            return Err(Error::Unsupported);
        }
        if track.samples() > limits.frames as u64 {
            return Err(Error::Limit);
        }
        let mut order = Vec::new();
        order.try_reserve_exact(track.samples() as usize).map_err(|_| Error::Limit)?;
        order.extend(track.walk().enumerate().map(|(n, sample)| (sample.presentation, n as u64)));
        order.sort_unstable();
        Ok(Self { track, source, decoder, limits, order, cache: VecDeque::new(), held: 0 })
    }

    /// Find the picture holding a signed media tick, before edit-list mapping. Each start is inclusive until
    /// the next distinct start. The last decode number wins ties. The track's latest presentation end is exclusive.
    ///
    /// # Errors
    ///
    /// Refuses an uncovered tick or a picture without a sync point.
    pub fn at(&self, tick: i64) -> Result<Plan, Error> {
        if tick >= self.track.tables.end {
            return Err(Error::Outside);
        }
        let past = self.order.partition_point(|&(pts, _)| pts <= tick);
        self.plan(past.checked_sub(1).ok_or(Error::Outside)?)
    }

    /// Map a movie tick through rate-one edits. Empty edits show nothing. Floor only after scaling the
    /// elapsed ticks within the chosen edit, preserving exact boundaries at unrelated timescales.
    ///
    /// # Errors
    ///
    /// Refuses a zero movie timescale, an uncovered tick or a picture without a sync point.
    pub fn movie_at(&self, mut tick: u64, timescale: u32) -> Result<Plan, Error> {
        if timescale == 0 {
            return Err(Error::Unsupported);
        }
        let media = |elapsed: u64, start: i64| {
            let at = i128::from(start) + i128::from(elapsed) * i128::from(self.track.timescale) / i128::from(timescale);
            self.at(i64::try_from(at).map_err(|_| Error::Outside)?)
        };
        if self.track.edits.is_empty() {
            return media(tick, 0);
        }
        for edit in &self.track.edits {
            if tick < edit.duration {
                return if edit.media_time == -1 { Err(Error::Outside) } else { media(tick, edit.media_time) };
            }
            tick -= edit.duration;
        }
        Err(Error::Outside)
    }

    /// Plan by display number, including pictures hidden by edits.
    ///
    /// # Errors
    ///
    /// Refuses a missing frame or sync point.
    pub fn plan(&self, frame: usize) -> Result<Plan, Error> {
        let &(presentation, n) = self.order.get(frame).ok_or(Error::Outside)?;
        let first = self.track.sync_before(n).ok_or(Error::NoSync)?;
        Ok(Plan { frame, presentation, samples: first..=n })
    }

    /// Retained picture bytes.
    #[must_use]
    pub fn cached_bytes(&self) -> u64 {
        self.held
    }

    /// Return the picture at a media tick.
    ///
    /// # Errors
    ///
    /// As for [Self::at] and [Self::frame].
    pub async fn seek(&mut self, tick: i64) -> Result<Rc<Picture<D::Frame>>, Error> {
        self.frame(self.at(tick)?.frame).await
    }

    /// Return a frame by display number. Hits refresh recency. Only a successful drain admits a result.
    ///
    /// # Errors
    ///
    /// Refuses a missing frame, missing sync, excessive run, description change, failed read or decoder error.
    pub async fn frame(&mut self, frame: usize) -> Result<Rc<Picture<D::Frame>>, Error> {
        let plan = self.plan(frame)?;
        let target = *plan.samples.end();
        if let Some(at) = self.cache.iter().position(|p| p.number == target) {
            let hit = self.cache.remove(at).ok_or(Error::Output)?;
            self.cache.push_back(hit.clone());
            return Ok(hit);
        }
        let first = *plan.samples.start();
        let count = (target - first + 1) as usize;
        if count > self.limits.run {
            return Err(Error::Limit);
        }
        let track = self.track;
        let id = track.sample(first).ok_or(Error::Outside)?.description;
        let description = track.descriptions.get(id as usize - 1).ok_or(Error::Unsupported)?;
        let mut remaining = self.limits.input;
        let mut packets = plan.samples.map(|number| {
            let sample = track.sample(number).ok_or(Error::Outside)?;
            if sample.description != id {
                return Err(Error::Unsupported);
            }
            remaining = remaining.checked_sub(u64::from(sample.size)).ok_or(Error::Limit)?;
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(sample.size as usize).map_err(|_| Error::Limit)?;
            bytes.resize(sample.size as usize, 0);
            self.source.read_at(sample.offset, &mut bytes).map_err(|_| Error::Source)?;
            Ok(Packet { number, presentation: sample.presentation, sync: sample.sync, bytes })
        });
        let mut seen = vec![false; count];
        let mut result = None;
        let mut accept = |picture: Picture<D::Frame>| {
            if !(first..=target).contains(&picture.number) || picture.bytes == 0 {
                return Err(Error::Output);
            }
            if std::mem::replace(&mut seen[(picture.number - first) as usize], true) {
                return Err(Error::Output);
            }
            if picture.number == target {
                result = Some(Rc::new(picture));
            }
            Ok(())
        };
        self.decoder.decode(description, &mut packets, &mut accept).await?;
        if packets.size_hint().0 != 0 || seen.contains(&false) {
            return Err(Error::Output);
        }
        let result = result.ok_or(Error::Output)?;
        if result.bytes <= self.limits.cache {
            while self.held > self.limits.cache - result.bytes {
                self.held -= self.cache.pop_front().ok_or(Error::Output)?.bytes;
            }
            self.held += result.bytes;
            self.cache.push_back(result.clone());
        }
        Ok(result)
    }
}
