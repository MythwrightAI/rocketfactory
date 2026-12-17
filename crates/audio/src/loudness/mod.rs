//! Loudness and meters after ITU-R BS.1770-4 and EBU R 128: momentary, short-term and integrated loudness, the
//! loudness range of EBU Tech 3342, and the sample and true peak of each channel.
//!
//! - Samples are K-weighted ([`KWeighting`]) and squared in `f64`, and summed over sub-blocks of 10 ms. Sub-block `k`
//!   is samples `⌊k·r/100⌋` to `⌊(k+1)·r/100⌋`, whole at any rate `r`, 11,025 and 44,101 among them.
//! - At the end of every sub-block the last 40 give the momentary loudness (400 ms) and the last 300 the short-term
//!   (3 s), each summed afresh in the same order, so nothing drifts over hours.
//! - Every tenth sub-block ends a gating block of 400 ms, counted for integrated loudness; and a short-term value,
//!   counted for the loudness range. Each is counted in bins ([`Integrated`]), so memory does not grow.
//! - Before 400 ms, or 3 s, there is no momentary, or short-term, loudness. Silence is minus infinity; integrated
//!   loudness with no block above -70 LUFS is `None`.
//! - Filter states below 1e-30 are set to zero after every 4,096th sample of the whole, wherever a block ends, so the
//!   same samples give the same bits however they are cut into blocks.
//! - A meter takes any finite sample, `f32::MAX` among them: a mix of many voices passes what a source's samples are
//!   held to, and a meter is there to say how far. Everything it keeps is `f64`, and the loudest it can read is under
//!   the bins' cap ([`limits::LOUDNESS`]). A sample that is not a finite number is refused with its whole block.
//! - Its work is counted in units a frame ([`Loudness::units`]), for whoever charges it to a budget.

mod bins;
mod peak;
mod weighting;

use std::collections::VecDeque;

use crate::{AudioError, Block, limits};
use bins::loudness;
use peak::{HALF, TruePeak};

pub use bins::{Bins, Integrated, Range};
pub use peak::oversampling;
pub use weighting::{Biquad, Channel, KWeighting, PUBLISHED_48K};

/// Sub-blocks a second.
const SUB_BLOCKS: u64 = 100;
/// Sub-blocks of the momentary window, and of the short-term one.
const MOMENTARY: usize = 40;
const SHORT_TERM: usize = 300;
/// How often filter states are settled, in samples of the whole.
const SETTLE: u64 = 4_096;

/// What the meter says at the end of a sub-block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    /// The sample the sub-block ends before, counted from the first given.
    pub sample: u64,
    /// The momentary loudness there, once 400 ms have been given.
    pub momentary: Option<f64>,
    /// The short-term loudness there, once 3 s have been given.
    pub short_term: Option<f64>,
}

/// A loudness meter for one programme, given its samples block by block.
#[derive(Clone, Debug, PartialEq)]
pub struct Loudness {
    rate: u32,
    layout: Vec<Channel>,
    weights: Vec<f64>,
    weighting: KWeighting,
    states: Vec<weighting::State>,
    /// Samples given, and the sub-block now being summed, which ends before sample `end`.
    given: u64,
    sub_block: u64,
    end: u64,
    /// Each channel's sum of squares in this sub-block.
    sums: Vec<f64>,
    /// The last 300 sub-blocks' weighted sums of squares, and their samples, oldest first.
    kept: VecDeque<(f64, u64)>,
    momentary: Option<f64>,
    short_term: Option<f64>,
    momentary_max: Option<f64>,
    short_term_max: Option<f64>,
    blocks: Bins,
    shorts: Bins,
    sample_peak: Vec<f32>,
    /// Kept only where it was asked for: it costs most of what the meter does.
    true_peak: Option<TruePeak>,
}

impl Loudness {
    /// A meter of sound at `rate` samples a second, of these channels in this order.
    ///
    /// # Errors
    ///
    /// [`AudioError::MeterRate`], [`AudioError::MeterChannels`] past their limits, and [`AudioError::ChannelTwice`].
    pub fn new(rate: u32, layout: &[Channel]) -> Result<Self, AudioError> {
        let mut meter = Self::without_true_peak(rate, layout)?;
        meter.true_peak = Some(TruePeak::new(rate, layout.len()));
        Ok(meter)
    }

    /// The same meter without the true peak, which costs about seven times the rest: for loudness alone.
    ///
    /// # Errors
    ///
    /// What [`Loudness::new`] refuses.
    pub fn without_true_peak(rate: u32, layout: &[Channel]) -> Result<Self, AudioError> {
        let weighting = KWeighting::at(rate)?;
        if !(1..=limits::CHANNELS).contains(&layout.len()) {
            return Err(AudioError::MeterChannels(layout.len()));
        }
        for (index, channel) in layout.iter().enumerate() {
            if layout[..index].contains(channel) {
                return Err(AudioError::ChannelTwice(*channel));
            }
        }
        let channels = layout.len();
        Ok(Self {
            rate,
            layout: layout.to_vec(),
            weights: layout.iter().map(|it| it.weight()).collect(),
            weighting,
            states: vec![weighting::State::default(); channels],
            given: 0,
            sub_block: 0,
            end: edge(0, rate),
            sums: vec![0.0; channels],
            kept: VecDeque::with_capacity(SHORT_TERM),
            momentary: None,
            short_term: None,
            momentary_max: None,
            short_term_max: None,
            blocks: Bins::new(),
            shorts: Bins::new(),
            sample_peak: vec![0.0; channels],
            true_peak: None,
        })
    }

    /// Measures a block, the next of the programme.
    ///
    /// # Errors
    ///
    /// What [`Loudness::push_with`] refuses.
    pub fn push(&mut self, block: &Block) -> Result<(), AudioError> {
        self.push_with(block, |_| {})
    }

    /// Measures a block, the next of the programme, saying what the meter reads at every sub-block's end in it.
    ///
    /// # Errors
    ///
    /// [`AudioError::OtherRate`] and [`AudioError::OtherChannels`] for a block unlike the meter, and
    /// [`AudioError::NotFinite`] for a sample that is not a finite number; any finite sample is measured. A block
    /// refused changes nothing: it is checked whole before any sample is measured.
    pub fn push_with(&mut self, block: &Block, mut on_edge: impl FnMut(Edge)) -> Result<(), AudioError> {
        if block.rate() != self.rate {
            return Err(AudioError::OtherRate { block: block.rate(), meter: self.rate });
        }
        if block.channels() != self.weights.len() {
            return Err(AudioError::OtherChannels { block: block.channels(), meter: self.weights.len() });
        }
        block.check_finite()?;
        let channels: Vec<&[f32]> = (0..block.channels()).map(|it| block.channel(it)).collect();
        for frame in 0..block.frames() {
            for (index, samples) in channels.iter().enumerate() {
                let x = samples[frame];
                self.sample_peak[index] = self.sample_peak[index].max(x.abs());
                let y = self.states[index].run(&self.weighting, f64::from(x));
                self.sums[index] += y * y;
            }
            if let Some(peak) = &mut self.true_peak {
                peak.push(channels.iter().map(|it| f64::from(it[frame])));
            }
            self.given += 1;
            if self.given.is_multiple_of(SETTLE) {
                self.states.iter_mut().for_each(weighting::State::settle);
            }
            if self.given == self.end {
                on_edge(self.close_sub_block());
            }
        }
        Ok(())
    }

    /// Ends the sub-block being summed, and says what the meter reads.
    fn close_sub_block(&mut self) -> Edge {
        let samples = self.end - edge_start(self.sub_block, self.rate);
        let power: f64 = self.sums.iter().zip(&self.weights).map(|(sum, weight)| weight * sum).sum();
        self.sums.iter_mut().for_each(|sum| *sum = 0.0);
        if self.kept.len() == SHORT_TERM {
            self.kept.pop_front();
        }
        self.kept.push_back((power, samples));
        let mean = |last: usize| -> Option<f64> {
            if self.kept.len() < last {
                return None;
            }
            let (mut power, mut samples) = (0.0, 0u64);
            for (sum, count) in self.kept.iter().skip(self.kept.len() - last) {
                power += sum;
                samples += count;
            }
            Some(power / samples as f64)
        };
        let (momentary, short_term) = (mean(MOMENTARY), mean(SHORT_TERM));
        self.momentary = momentary.map(loudness);
        self.short_term = short_term.map(loudness);
        self.momentary_max = max(self.momentary_max, self.momentary);
        self.short_term_max = max(self.short_term_max, self.short_term);
        // Every tenth sub-block ends a gating block of 400 ms, and a short-term value for the range.
        if (self.sub_block + 1).is_multiple_of(10) {
            // Samples at `f32::MAX` read at most about +791 LUFS, under the bins' cap of +820 (tested).
            if let Some(power) = momentary {
                self.blocks.add(power).expect("a block's power is under the bins' cap, its samples finite `f32`s");
            }
            if let Some(power) = short_term {
                self.shorts.add(power).expect("a short-term power is under the bins' cap, its samples finite `f32`s");
            }
        }
        let said = Edge { sample: self.end, momentary: self.momentary, short_term: self.short_term };
        self.sub_block += 1;
        self.end = edge(self.sub_block, self.rate);
        said
    }

    /// Samples a second.
    #[must_use]
    pub const fn rate(&self) -> u32 {
        self.rate
    }

    /// Its channels, in the order a block gives them.
    #[must_use]
    pub fn layout(&self) -> &[Channel] {
        &self.layout
    }

    /// The units of work a frame costs it, a unit a filter tap: the K-weighting's ten a channel
    /// ([`limits::WEIGHTING_TAPS`]), and the true peak's, each phase between two samples a filter of 32 taps a channel,
    /// where it is kept. At 48,000 in two channels that is 212 with the true peak and 20 without.
    #[must_use]
    pub fn units(&self) -> u64 {
        let peak = if self.true_peak.is_some() { (oversampling(self.rate) as u64 - 1) * 2 * HALF as u64 } else { 0 };
        self.layout.len() as u64 * (limits::WEIGHTING_TAPS + peak)
    }

    /// Frames given so far.
    #[must_use]
    pub const fn given(&self) -> u64 {
        self.given
    }

    /// The momentary loudness at the last sub-block's end, in LUFS.
    #[must_use]
    pub const fn momentary(&self) -> Option<f64> {
        self.momentary
    }

    /// The short-term loudness at the last sub-block's end, in LUFS.
    #[must_use]
    pub const fn short_term(&self) -> Option<f64> {
        self.short_term
    }

    /// The highest momentary loudness at any sub-block's end.
    #[must_use]
    pub const fn momentary_max(&self) -> Option<f64> {
        self.momentary_max
    }

    /// The highest short-term loudness at any sub-block's end.
    #[must_use]
    pub const fn short_term_max(&self) -> Option<f64> {
        self.short_term_max
    }

    /// The integrated loudness of every gating block so far: `None` until one is above -70 LUFS.
    #[must_use]
    pub fn integrated(&self) -> Option<Integrated> {
        self.blocks.integrated(10.0)
    }

    /// The loudness range so far, as the two figures it lies between ([`Range`]): `None` until a short-term value
    /// is above -70 LUFS, and `None` where the range's gate, 20 LU under the mean, falls in the open bin above +10
    /// LUFS (a mean past +30), since then no value is known to stand above it.
    #[must_use]
    pub fn range(&self) -> Option<Range> {
        self.shorts.range(20.0)
    }

    /// Gating blocks above +10 LUFS, which no bin of 0.01 LU holds: they are in one open bin.
    #[must_use]
    pub fn above_bins(&self) -> u64 {
        self.blocks.above()
    }

    /// Each channel's largest sample magnitude.
    #[must_use]
    pub fn sample_peak(&self) -> &[f32] {
        &self.sample_peak
    }

    /// Each channel's true peak, as a magnitude, up to the last points that need samples not yet given; `None` for
    /// a meter made without it.
    #[must_use]
    pub fn true_peak(&self) -> Option<&[f64]> {
        self.true_peak.as_ref().map(TruePeak::peaks)
    }

    /// Each channel's true peak, with the last points finished as if silence followed: for a programme that has
    /// ended.
    #[must_use]
    pub fn true_peak_ended(&self) -> Option<Vec<f64>> {
        self.true_peak.as_ref().map(TruePeak::with_tail)
    }
}

/// The sample sub-block `k` ends before: `⌊(k + 1) × rate / 100⌋`.
fn edge(k: u64, rate: u32) -> u64 {
    ((u128::from(k) + 1) * u128::from(rate) / u128::from(SUB_BLOCKS)) as u64
}

/// The sample sub-block `k` starts at.
fn edge_start(k: u64, rate: u32) -> u64 {
    (u128::from(k) * u128::from(rate) / u128::from(SUB_BLOCKS)) as u64
}

fn max(kept: Option<f64>, now: Option<f64>) -> Option<f64> {
    match (kept, now) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}
