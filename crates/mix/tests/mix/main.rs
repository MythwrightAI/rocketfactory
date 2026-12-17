//! The mixer's tests, one binary, which ./check runs natively and as WebAssembly.
//!
//! `places` holds where a voice is read, through nesting, to an exact oracle by a steep line; `bounds` the bound of a
//! voice's read ratio over an interval, a turn between its ends and sixteen levels among them; `budget` the charge to
//! the work and the frames that fit; `strips` the order of the sums; `laws` the gains, pans and crossfades; `report`
//! what is not heard, and the revision's check; `desk` the desk's values, its solo and mute, each change's ramp to the
//! sample, a seek's generation and the desk's commands; `meters` the meters lent, checked before any is pushed, the
//! same figures whichever are lent, and their charge; `handles` what the mixer offers the registry.

mod bounds;
mod budget;
mod desk;
mod handles;
mod laws;
mod meters;
mod places;
mod report;
mod strips;

use std::collections::BTreeMap;
use std::sync::Arc;

use rocketfactory_audio::{Block, Sound};
use rocketfactory_core::time::{FrameRate, Rate};
use rocketfactory_core::{Quality, RationalTime};
use rocketfactory_mix::{Ask, MixError, Mixer, Report, Revision};
use rocketfactory_timeline::{
    Clip, Clock, Effect, Item, Kind, Media, MediaId, Param, Ramp, SequenceId, Setting, Source, Speed, SpeedKey,
    Timeline,
};

/// The steep line: `(k − c)/16` within 4,096 samples of `c`, so it reaches 256 and no further, and silence beyond.
pub(crate) struct Line {
    pub(crate) rate: u32,
    pub(crate) c: f64,
}

impl Sound for Line {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> usize {
        2
    }

    fn frames(&self) -> Option<u64> {
        None
    }

    fn read(&self, _: usize, from: i64, into: &mut [f32]) {
        for (i, x) in into.iter_mut().enumerate() {
            let d = (from + i as i64) as f64 - self.c;
            *x = if d.abs() <= 4_096.0 { (d / 16.0) as f32 } else { 0.0 };
        }
    }
}

/// The same value on every sample of each channel, from 0 to `frames` (or always), silent elsewhere.
pub(crate) struct Steady {
    pub(crate) rate: u32,
    pub(crate) values: Vec<f32>,
    pub(crate) frames: Option<u64>,
}

impl Sound for Steady {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> usize {
        self.values.len()
    }

    fn frames(&self) -> Option<u64> {
        self.frames
    }

    fn read(&self, channel: usize, from: i64, into: &mut [f32]) {
        for (i, x) in into.iter_mut().enumerate() {
            let k = from + i as i64;
            let inside = k >= 0 && self.frames.is_none_or(|end| (k as u64) < end);
            *x = if inside { self.values[channel] } else { 0.0 };
        }
    }
}

/// Samples made from their place alone: noise, the same however they are asked for.
pub(crate) struct Hashed {
    pub(crate) rate: u32,
}

impl Sound for Hashed {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> usize {
        2
    }

    fn frames(&self) -> Option<u64> {
        None
    }

    fn read(&self, channel: usize, from: i64, into: &mut [f32]) {
        for (i, x) in into.iter_mut().enumerate() {
            let k = (from + i as i64) as u64 ^ ((channel as u64) << 60);
            let h = k.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            *x = (h >> 40) as f32 / (1u64 << 24) as f32 - 0.5;
        }
    }
}

/// A sound clock of `samples` a second at 25 frames: one tick a sample at 48,000.
pub(crate) fn clock(samples: i64) -> Clock {
    Clock::new(FrameRate::integer(25), samples).expect("a clock")
}

pub(crate) fn speed(num: i64, den: i64) -> Speed {
    Speed::Constant(Rate::new(num, den))
}

pub(crate) fn ramp(keys: &[(i64, i32, bool)]) -> Speed {
    let keys: Vec<SpeedKey> = keys.iter().map(|&(at, speed, straight)| SpeedKey { at, speed, straight }).collect();
    Speed::Ramp(Ramp::new(&keys).expect("a ramp"))
}

/// A clip of a sequence or a media, from the source's sample `first` of its rate, `samples` samples of `clock` long.
pub(crate) fn clip(source: Source, first: (i64, i64), clock: Clock, samples: i64) -> Clip {
    Clip::new(source, RationalTime::new(first.0, first.1), samples * clock.sample())
}

/// An effect of `handle` with one setting fixed.
pub(crate) fn effect(handle: &str, name: &str, value: f64) -> Effect {
    Effect::new(handle).with(name, Param::Fixed(Setting::Number(value)))
}

/// A sequence of one track of sound, on which `items` are laid.
pub(crate) fn sequence(timeline: &mut Timeline, clock: Clock, items: Vec<Item>) -> SequenceId {
    let id = timeline.add_sequence("s", clock).expect("a sequence");
    let track = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
    timeline.lay(id, track, items).expect("laid");
    id
}

/// A media of sound at `rate`, never ending.
pub(crate) fn media(timeline: &mut Timeline, rate: i64) -> MediaId {
    timeline.add_media(Media::of_sound("m", rate, None)).expect("media")
}

pub(crate) type Sources = BTreeMap<MediaId, Box<dyn Sound>>;

/// Mixes `frames` frames of `sequence` from `from` at `quality`.
pub(crate) fn mix(
    revision: &Revision,
    sources: &Sources,
    (sequence, from, frames): (SequenceId, i64, usize),
    quality: Quality,
) -> Result<(Block, Report), MixError> {
    Mixer::new(quality).mix(revision, sources, &Ask::new(sequence, from, frames))
}

pub(crate) fn revision(timeline: Timeline) -> Revision {
    Revision::new(Arc::new(timeline))
}

/// The left channel and the right, as vectors.
pub(crate) fn sides(block: &Block) -> (Vec<f32>, Vec<f32>) {
    (block.channel(0).to_vec(), block.channel(block.channels() - 1).to_vec())
}

/// That the report's work and what it left unspent come to its charge, to the unit.
pub(crate) fn balanced(report: &Report) {
    assert_eq!(report.work + report.unspent, report.charge, "{report:?}");
    assert_eq!(report.work, report.counts.units());
}

/// A fraction in lowest terms, its denominator positive; every operation checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Exact(pub(crate) i128, pub(crate) i128);

impl Exact {
    pub(crate) fn new(num: i128, den: i128) -> Self {
        let (mut a, mut b) = (num.unsigned_abs(), den.unsigned_abs());
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let by = a.max(1) as i128 * den.signum();
        Self(num / by, den / by)
    }

    pub(crate) fn whole(n: i64) -> Self {
        Self(i128::from(n), 1)
    }

    pub(crate) fn plus(self, other: Self) -> Self {
        let num = self.0.checked_mul(other.1).and_then(|it| it.checked_add(other.0.checked_mul(self.1)?));
        Self::new(num.expect("fits"), self.1.checked_mul(other.1).expect("fits"))
    }

    pub(crate) fn times(self, other: Self) -> Self {
        let (a, b) = (Self::new(self.0, other.1), Self::new(other.0, self.1));
        Self::new(a.0.checked_mul(b.0).expect("fits"), a.1.checked_mul(b.1).expect("fits"))
    }

    pub(crate) fn floor(self) -> i64 {
        self.0.div_euclid(self.1) as i64
    }

    pub(crate) fn f64(self) -> f64 {
        let whole = self.floor();
        whole as f64 + (self.0 - i128::from(whole) * self.1) as f64 / self.1 as f64
    }
}

/// One level of a path, for the oracle: its clip as laid, the clock of its sequence, the tick its own time counts from,
/// and what its source is counted at.
pub(crate) struct Step {
    pub(crate) clip: Clip,
    pub(crate) clock: Clock,
    pub(crate) starts: i64,
    pub(crate) asked: FrameRate,
}

/// The oracle: where sample `n` of the outermost sequence stands in the leaf's source, every place exact: at each level
/// the whole tick and the exact part past it, the clip's exact place at the tick, and `v·g + a·g²/2` in fractions.
pub(crate) fn exact(path: &[Step], n: i64) -> Exact {
    let mut place = Exact::whole(n);
    for step in path {
        let ticks = place.times(Exact::whole(step.clock.sample()));
        let tick = ticks.floor();
        let g = ticks.plus(Exact::whole(-tick));
        let motion = step.clip.motion(step.clock, tick - step.starts, step.asked).expect("a motion");
        let [(a, b), (c, d)] = motion.reach.parts();
        let reached = Exact::whole(motion.reach.index()).plus(Exact::new(a, b)).plus(Exact::new(c, d));
        let v = Exact::new(motion.speed.0, motion.speed.1);
        let change = Exact::new(motion.change.0, motion.change.1);
        place = reached.plus(v.times(g)).plus(change.times(g).times(g).times(Exact::new(1, 2)));
    }
    place
}

/// The oracle's tolerance, a sum over the path: each level's rounding, about `2⁻⁵⁰` of the largest place it handles,
/// carried down by the read ratio of every level below it.
pub(crate) fn tolerance(places: &[f64], ratios: &[f64]) -> f64 {
    (0..places.len())
        .map(|k| (places[k].abs() + 2.0) / (1u64 << 50) as f64 * ratios[k + 1..].iter().product::<f64>())
        .sum()
}

/// That two blocks are the same bits.
pub(crate) fn same_bits(a: &Block, b: &Block) {
    assert_eq!((a.channels(), a.frames()), (b.channels(), b.frames()));
    for channel in 0..a.channels() {
        let (x, y) = (a.channel(channel), b.channel(channel));
        assert!(x.iter().zip(y).all(|(p, q)| p.to_bits() == q.to_bits()), "channel {channel}");
    }
}

pub(crate) fn media_sources(list: Vec<(MediaId, Box<dyn Sound>)>) -> Sources {
    list.into_iter().collect()
}

pub(crate) const FINAL: Quality = Quality::Final;
pub(crate) const INTERACTIVE: Quality = Quality::Interactive;
