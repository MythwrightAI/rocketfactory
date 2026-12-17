//! One pass over a call: the first charges it and keeps nothing, the second mixes it.
//!
//! Both walk the same pieces: a call is cut at every change `heard_until` gives and at every 32nd sample of the
//! absolute grid, and within a piece the voices are the same. Each piece is opened (its voices' bounds, their
//! factors, what they make the report say) at its first frame, and then costs the same each frame. No charge depends
//! on where the call ends: an interval cut by its edge is charged whole as it is opened, a voice's reservations as it
//! first appears, and `heard_until` is never told where the call ends. So what the first pass has charged after `k`
//! frames is what a call of those `k` frames is charged.
//!
//! The first pass pays as it goes for what the second will do again (its questions, each piece's opening, each frame's
//! work), stopping at the first step past the budget, so the frames that fit are known.

use std::collections::BTreeSet;
use std::sync::Arc;

use rocketfactory_audio::{AudioError, Block, Heard, Reach, Resampler, copy, units as taps};
use rocketfactory_core::Quality;
use rocketfactory_timeline::{ClipId, SequenceId, TimelineError};

use crate::account::Account;
use crate::control::{self, Factors};
use crate::report::{Report, Unheard, What};
use crate::revision::Revision;
use crate::units::{self, Counts};
use crate::voice::{self, At, Voice};
use crate::{Ask, Sources};

/// How a voice is heard over a piece.
#[derive(Clone, Debug)]
enum Mode {
    /// Not at all.
    Silent,
    /// Its samples copied: the whole sample each level's input stands at on the piece's first frame, and the leaf's.
    Copy(Vec<i64>),
    /// Resampled at the bound of its read ratio.
    Resample(f64),
}

/// A voice of a piece, opened.
struct Opened<'t> {
    voice: Voice<'t>,
    mode: Mode,
    channels: usize,
    factors: Option<Factors>,
}

/// Where a pass stopped short of the call's end, and why.
pub(crate) enum Stop {
    /// At this sample, past the budget.
    Past(i64),
    /// A question refused while mixing.
    Fault(TimelineError),
    /// The audio engine refused what the mixer asked of it.
    Audio(AudioError),
}

impl From<TimelineError> for Stop {
    fn from(error: TimelineError) -> Self {
        Self::Fault(error)
    }
}

/// One pass of a call.
pub(crate) struct Pass<'t, 'c> {
    revision: &'t Revision,
    sources: &'c dyn Sources,
    ask: &'c Ask,
    quality: Quality,
    pub(crate) account: Account,
    pub(crate) report: &'c mut Report,
    /// Whether this pass mixes; the first charges.
    mixing: bool,
    seen: BTreeSet<Vec<u64>>,
    /// The clips whose unknown settings this call has said.
    unknown: BTreeSet<ClipId>,
    /// Units reserved for entries known only from samples, and those a sample came to use.
    pub(crate) reserved: u64,
    pub(crate) used: u64,
}

impl<'t, 'c> Pass<'t, 'c> {
    pub(crate) fn new(
        revision: &'t Revision,
        sources: &'c dyn Sources,
        ask: &'c Ask,
        (quality, mixing): (Quality, bool),
        report: &'c mut Report,
    ) -> Self {
        let most = if mixing { u64::MAX } else { ask.budget };
        Self {
            revision,
            sources,
            ask,
            quality,
            account: Account::new(most),
            report,
            mixing,
            seen: BTreeSet::new(),
            unknown: BTreeSet::new(),
            reserved: 0,
            used: 0,
        }
    }

    pub(crate) fn effect(&mut self) -> Result<(), TimelineError> {
        self.account.effect()
    }

    pub(crate) fn setting(&mut self) -> Result<(), TimelineError> {
        self.account.setting()
    }

    /// Keeps `what` for `clip`, paying for a new entry: one known only from samples out of what was reserved for it.
    pub(crate) fn note(&mut self, clip: ClipId, what: What, first: i64) -> Result<(), TimelineError> {
        if !self.report.has(clip, &what) {
            self.account.entry()?;
            if what.from_samples() {
                self.used += units::ENTRY;
            }
        }
        self.report.note(clip, what, first);
        Ok(())
    }

    /// Says the settings `clip`'s known effects do not have, found as the revision was handed over: once a call, by the
    /// first pass, each entry paid; the second pass has them already.
    pub(crate) fn unknown(&mut self, clip: ClipId, first: i64) -> Result<(), TimelineError> {
        if self.mixing || !self.unknown.insert(clip) {
            return Ok(());
        }
        for (handle, setting) in self.revision.unknown(clip) {
            let what = What::UnknownSetting { handle: Arc::clone(handle), setting: Arc::clone(setting) };
            self.note(clip, what, first)?;
        }
        Ok(())
    }

    /// Runs the call, into `out` (left and right, the call's frames) where this pass mixes.
    pub(crate) fn run(&mut self, resampler: &mut Resampler, out: &mut [Vec<f32>; 2]) -> Result<(), Stop> {
        let timeline = self.revision.timeline();
        let sequence: SequenceId = self.ask.sequence;
        let clock = timeline.sequence(sequence).ok_or(TimelineError::NoSuchSequence(sequence))?.clock;
        let (first, end) = (self.ask.from, self.ask.from + self.ask.frames as i64);
        let (mut at, mut next) = (first, first);
        let mut voices = Vec::new();
        while at < end {
            let before = (self.account.spent(), self.account.paid_ahead(), self.account.counts().entries);
            if at >= next {
                let until = timeline.heard_until_paid(sequence, at, self.account.meter()).map_err(|e| stop(e, at))?;
                voices = voice::voices(&until.layers, clock, at);
                next = until.next;
            }
            let grid = at.div_euclid(32) * 32;
            let piece = next.min(grid + 32).min(end);
            let opened = self.open(&voices, at, grid).map_err(|e| stop(e, at))?;
            if !self.mixing {
                // The second pass will ask and open the same, but for the entries this pass made.
                let (spent, ahead, entries) = before;
                let made = self.account.counts().entries - entries;
                let again = self.account.spent() - spent - (self.account.paid_ahead() - ahead) - made * units::ENTRY;
                self.account.ahead(again).map_err(|e| stop(e, at))?;
                let each: u64 = opened.iter().map(|it| self.each_frame(it)).sum();
                let frames = (piece - at) as u64;
                if each > 0 && self.account.left() / each < frames {
                    return Err(Stop::Past(at + (self.account.left() / each) as i64));
                }
                self.account.ahead(each.saturating_mul(frames)).map_err(|e| stop(e, at))?;
            } else {
                self.mix(resampler, &opened, (at, piece, grid), out)?;
            }
            at = piece;
        }
        Ok(())
    }

    /// The units a frame of an opened voice costs.
    fn each_frame(&self, opened: &Opened<'_>) -> u64 {
        match opened.mode {
            Mode::Silent => 0,
            Mode::Copy(_) => opened.channels as u64,
            Mode::Resample(ratio) => {
                opened.voice.levels.len() as u64 * units::PLACE
                    + taps(self.quality, ratio, opened.channels).unwrap_or(u64::MAX / 4)
            }
        }
    }

    /// Opens each voice for the piece from `at`, in the interval from `grid`.
    fn open<'v>(&mut self, voices: &[Voice<'v>], at: i64, grid: i64) -> Result<Vec<Opened<'v>>, TimelineError> {
        let mut opened = Vec::with_capacity(voices.len());
        for voice in voices {
            let (mode, channels, factors) = self.open_one(voice, at, grid)?;
            opened.push(Opened { voice: voice.clone(), mode, channels, factors });
        }
        Ok(opened)
    }

    fn open_one(
        &mut self,
        voice: &Voice<'_>,
        at: i64,
        grid: i64,
    ) -> Result<(Mode, usize, Option<Factors>), TimelineError> {
        // Paid before anything of it is looked up, each time a piece opens it, silent or not.
        self.account.open(voice.levels.len())?;
        let silent = (Mode::Silent, 0, None);
        if !self.mixing && self.seen.insert(voice.key()) {
            self.account.ahead(units::RESERVED)?;
            self.reserved += units::RESERVED;
        }
        for level in &voice.levels {
            if let Some(why) = self.revision.unheard(level.clip.id) {
                self.note(level.clip.id, What::Unheard(why.clone()), at)?;
                return Ok(silent);
            }
        }
        let leaf = voice.clip().id;
        let Some(sound) = self.sources.sound(voice.media) else {
            self.note(leaf, What::Unheard(Unheard::NoSource), at)?;
            return Ok(silent);
        };
        if voice.rate != Some(i64::from(sound.rate())) {
            self.note(leaf, What::Unheard(Unheard::Rate { media: voice.rate, source: sound.rate() }), at)?;
            return Ok(silent);
        }
        let channels = sound.channels();
        if channels > 2 {
            self.note(leaf, What::Unheard(Unheard::Channels(channels)), at)?;
            return Ok(silent);
        }
        let bound = match voice::bound(voice, grid, &mut self.account) {
            Ok(bound) => bound,
            Err(error @ TimelineError::PastBudget { .. }) => return Err(error),
            Err(error) => {
                self.note(leaf, What::Unheard(Unheard::Place(error)), at)?;
                return Ok(silent);
            }
        };
        if bound.deep > DEEP * voice::SLACK {
            self.note(leaf, What::TooDeep { bound: bound.deep }, at)?;
            return Ok(silent);
        }
        if bound.ratio > RATIO * voice::SLACK {
            self.note(leaf, What::TooFast { bound: bound.ratio }, at)?;
            return Ok(silent);
        }
        let factors = control::factors(self, voice, &bound, channels, at)?;
        let mode = if voice.copies() {
            // Each level passes the whole sample its input stands at through, and drops the fraction.
            let mut starts = vec![at];
            for level in &voice.levels {
                self.account.position()?;
                let (tick, _) = level.ticks(At { n: starts[starts.len() - 1], f: 0.0 })?;
                starts.push(level.motion(tick)?.reach.index());
            }
            Mode::Copy(starts)
        } else {
            Mode::Resample(bound.ratio.min(RATIO))
        };
        Ok((mode, channels, Some(factors)))
    }

    /// Mixes the frames `at..piece` of the interval from `grid` into `out`, strip by strip: each strip's voices summed
    /// alone, in order, then added to the mix in the order of the tracks, so its bits are the same whichever strips
    /// are metered and however a call is cut.
    fn mix(
        &mut self,
        resampler: &mut Resampler,
        opened: &[Opened<'_>],
        (at, piece, grid): (i64, i64, i64),
        out: &mut [Vec<f32>; 2],
    ) -> Result<(), Stop> {
        let mut chunk = at;
        while chunk < piece {
            let length = (piece - chunk).min(1_024) as usize;
            let offset = (chunk - self.ask.from) as usize;
            let mut strip = [vec![0.0f32; length], vec![0.0f32; length]];
            let mut filled = false;
            for (index, it) in opened.iter().enumerate() {
                if let Some(factors) = &it.factors {
                    self.voice(resampler, it, factors, (chunk, length, grid), &mut strip)?;
                    filled = true;
                }
                let last = opened.get(index + 1).is_none_or(|next| next.voice.strip() != it.voice.strip());
                if last && filled {
                    for (side, samples) in strip.iter_mut().enumerate() {
                        for (to, from) in out[side][offset..offset + length].iter_mut().zip(samples.iter_mut()) {
                            *to += *from;
                            *from = 0.0;
                        }
                    }
                    filled = false;
                }
            }
            chunk += length as i64;
        }
        Ok(())
    }

    /// Adds one voice's `length` frames from `chunk` into `strip`.
    fn voice(
        &mut self,
        resampler: &mut Resampler,
        it: &Opened<'_>,
        factors: &Factors,
        (chunk, length, grid): (i64, usize, i64),
        strip: &mut [Vec<f32>; 2],
    ) -> Result<(), Stop> {
        let sound = self.sources.sound(it.voice.media).ok_or(TimelineError::NoSuchMedia(it.voice.media))?;
        // The block's rate is not read by the resampler or the copy; any in range does.
        let rate = rocketfactory_audio::limits::RATE_MIN;
        let mut block = Block::silent(rate, it.channels, length).map_err(fault)?;
        let levels = &it.voice.levels;
        // Each level's input at each frame, for its transition.
        let mut inputs: Vec<Vec<At>> = vec![Vec::new(); levels.len()];
        let heard = match &it.mode {
            Mode::Silent => return Ok(()),
            Mode::Copy(starts) => {
                let gone = chunk - starts[0];
                for (k, input) in inputs.iter_mut().enumerate() {
                    input.extend((0..length as i64).map(|i| At { n: starts[k] + gone + i, f: 0.0 }));
                }
                copy(sound, starts[levels.len()] + gone, &mut block).map_err(fault)?
            }
            Mode::Resample(ratio) => {
                let mut reaches = Vec::with_capacity(length);
                for i in 0..length as i64 {
                    let mut place = At { n: chunk + i, f: 0.0 };
                    for (level, input) in levels.iter().zip(&mut inputs) {
                        input.push(place);
                        place = level.step(place)?;
                    }
                    reaches.push(Reach::new(place.n, place.f, *ratio).map_err(fault)?);
                }
                self.account.done(levels.len() as u64 * length as u64, 0)?;
                resampler.resample(sound, &reaches, &mut block).map_err(fault)?
            }
        };
        self.account.done(0, heard.work)?;
        self.samples(it.voice.clip().id, &heard, chunk)?;
        for i in 0..length {
            let w = (chunk + i as i64 - grid) as f64 / 32.0;
            let (mut left, mut right) = factors.at(w);
            for fade in &factors.fades {
                let level = &levels[fade.level];
                let cross = level.cross.as_ref().ok_or(TimelineError::Length)?;
                let weight = fade.law.weight(level.done(cross, inputs[fade.level][i]), fade.leaves);
                (left, right) = (left * weight, right * weight);
            }
            let (l, r) = if it.channels == 1 {
                let y = f64::from(block.channel(0)[i]);
                (y * left, y * right)
            } else {
                (f64::from(block.channel(0)[i]) * left, f64::from(block.channel(1)[i]) * right)
            };
            strip[0][i] += l as f32;
            strip[1][i] += r as f32;
        }
        Ok(())
    }

    /// What a voice's samples made the report say.
    fn samples(&mut self, clip: ClipId, heard: &Heard, first: i64) -> Result<(), TimelineError> {
        let found = [
            What::Short { samples: heard.before + heard.short },
            What::NotFinite { samples: heard.not_finite },
            What::OutOfRange { samples: heard.out_of_range },
        ];
        for what in found {
            let count = match what {
                What::Short { samples } | What::NotFinite { samples } | What::OutOfRange { samples } => samples,
                _ => 0,
            };
            if count > 0 {
                self.note(clip, what, first)?;
            }
        }
        Ok(())
    }

    /// The work this pass did, by its kind.
    pub(crate) fn counts(&self) -> Counts {
        self.account.counts()
    }
}

/// The most the product of the read ratios below a level may be: 2³².
const DEEP: f64 = 4_294_967_296.0;
/// The fastest a voice may be read.
const RATIO: f64 = rocketfactory_audio::limits::RATIO;

/// A question stopped at `at`: past the budget there, or refused.
fn stop(error: TimelineError, at: i64) -> Stop {
    match error {
        TimelineError::PastBudget { .. } => Stop::Past(at),
        error => Stop::Fault(error),
    }
}

const fn fault(error: AudioError) -> Stop {
    Stop::Audio(error)
}
