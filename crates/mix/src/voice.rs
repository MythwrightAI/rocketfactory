//! A voice: one leaf clip heard through any depth of nesting, its path of clips, and its place carried down it.
//!
//! - **Its path** is the clips from the outermost sequence's down to the one that shows a media, each with the clock
//!   of the sequence it is on and the tick of that sequence its own time counts from. `heard` picks the clips; every
//!   place on a level is then asked of that same clip, inside it or not.
//! - **A place** is a whole sample and the fraction past it ([`At`]). At each level it is turned into ticks of that
//!   level's sequence, the whole sample exactly (`n × unit`, in integers) and only what is below one tick, `g`, a
//!   double. The clip's exact place at the whole tick, its speed `v` there and its change `a` ([`Clip::motion`]) give
//!   the place `g` on: `v·g + a·g²/2` further. Speeds stand on whole ticks, so nothing splits a tick.
//! - **Its bound** over a 32-sample interval of the outermost sequence ([`bound`]): at each level the lowest and the
//!   highest place the interval reaches, its turns among them, handed down exactly as places are; and the fastest the
//!   level's clip runs over them, searched on a copy of that range rounded out to whole ticks. The product of each
//!   level's fastest is a bound on the read ratio, never less than it; so is the product below each level.

use std::cmp::Ordering;

use rocketfactory_core::time::{FrameRate, Rate};
use rocketfactory_timeline::{Clip, Clock, Layer, MediaId, Motion, Shows, Speed, TimelineError, TrackId, Transition};

use crate::account::Account;

/// A place: a whole sample, and the fraction past it, from nothing to below one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct At {
    pub(crate) n: i64,
    pub(crate) f: f64,
}

impl At {
    /// `n + x`, for any finite `x`, its whole part moved into `n`.
    pub(crate) fn of(n: i64, x: f64) -> Result<Self, TimelineError> {
        let whole = x.floor();
        let mut f = x - whole;
        let mut n = n.checked_add(whole as i64).ok_or(TimelineError::Length)?;
        // Below nothing by less than a rounding comes to one: it is the next whole sample.
        if f >= 1.0 {
            (n, f) = (n.checked_add(1).ok_or(TimelineError::Length)?, 0.0);
        }
        Ok(Self { n, f })
    }

    fn order(&self, other: &Self) -> Ordering {
        self.n.cmp(&other.n).then(self.f.total_cmp(&other.f))
    }
}

/// A transition a level's clip is in.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cross<'a> {
    pub(crate) transition: &'a Transition,
    /// Whether this clip leaves; it arrives where not.
    pub(crate) leaves: bool,
    /// The tick of the sequence the transition starts at.
    pub(crate) start: i64,
}

/// One clip of a voice's path.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Level<'a> {
    pub(crate) clip: &'a Clip,
    pub(crate) track: TrackId,
    /// The clock of the sequence the clip is on.
    pub(crate) clock: Clock,
    /// The ticks of a sample of that sequence.
    pub(crate) unit: i64,
    /// The tick of that sequence at which the clip's own time, `into`, is nothing.
    pub(crate) starts: i64,
    /// What the clip's source is counted at: the samples of the sequence inside, or the media's.
    pub(crate) asked: FrameRate,
    pub(crate) cross: Option<Cross<'a>>,
}

impl Level<'_> {
    /// A place on this level's sequence in its ticks: the whole tick, exactly, and the part past it.
    pub(crate) fn ticks(&self, at: At) -> Result<(i64, f64), TimelineError> {
        let x = at.f * self.unit as f64;
        let whole = x.floor();
        let tick = at.n.checked_mul(self.unit).and_then(|it| it.checked_add(whole as i64));
        Ok((tick.ok_or(TimelineError::Length)?, x - whole))
    }

    /// The clip's motion at a whole tick of the sequence.
    pub(crate) fn motion(&self, tick: i64) -> Result<Motion, TimelineError> {
        self.clip.motion(self.clock, tick.checked_sub(self.starts).ok_or(TimelineError::Length)?, self.asked)
    }

    /// The place `at` of this level's sequence comes to in the clip's source.
    pub(crate) fn step(&self, at: At) -> Result<At, TimelineError> {
        let (tick, g) = self.ticks(at)?;
        let motion = self.motion(tick)?;
        Ok(along(&motion, g)?.0)
    }

    /// Whether the level passes a whole sample through and adds no fraction: speed exactly one, the source counted at
    /// the sequence's own rate.
    pub(crate) fn copies(&self) -> bool {
        matches!(self.clip.speed, Speed::Constant(rate) if rate == Rate::ONE)
            && self.asked == FrameRate::integer(self.clock.samples())
    }

    /// How far through its transition a place of this level's sequence is, from 0 to 1, taken at the middle of its
    /// sample, the fraction carried down counted: at a whole sample, `Within::done`.
    pub(crate) fn done(&self, cross: &Cross<'_>, at: At) -> f64 {
        let length = cross.transition.length() as f64;
        let into = (at.n as f64 * self.unit as f64 - cross.start as f64) + at.f * self.unit as f64;
        ((2.0 * into + self.unit as f64) / (2.0 * length)).clamp(0.0, 1.0)
    }
}

/// The place `g` of a tick on from a motion, and the speed there, in source samples a tick.
fn along(motion: &Motion, g: f64) -> Result<(At, f64), TimelineError> {
    let v = motion.speed.0 as f64 / motion.speed.1 as f64;
    let a = motion.change.0 as f64 / motion.change.1 as f64;
    let at = At::of(motion.reach.index(), motion.reach.fraction() + v * g + a * g * g / 2.0)?;
    Ok((at, v + a * g))
}

/// A leaf clip heard, and its path.
#[derive(Clone, Debug)]
pub(crate) struct Voice<'a> {
    pub(crate) levels: Vec<Level<'a>>,
    pub(crate) media: MediaId,
    /// The rate the media says its sound has.
    pub(crate) rate: Option<i64>,
}

impl Voice<'_> {
    /// The leaf clip.
    pub(crate) fn clip(&self) -> &Clip {
        self.levels[self.levels.len() - 1].clip
    }

    /// The track of the outermost sequence it is heard on: its strip.
    pub(crate) fn strip(&self) -> TrackId {
        self.levels[0].track
    }

    /// What tells it from every other voice: its tracks and clips, level by level.
    pub(crate) fn key(&self) -> Vec<u64> {
        self.levels.iter().flat_map(|level| [level.track.0, level.clip.id.0]).collect()
    }

    /// Whether every level passes a whole sample through.
    pub(crate) fn copies(&self) -> bool {
        self.levels.iter().all(Level::copies)
    }
}

/// The voices of what is heard at sample `n` of a sequence of `clock`, in the order of the layers: tracks bottom
/// first, in a transition what leaves first, nested sequences in place.
pub(crate) fn voices<'a>(layers: &[Layer<'a>], clock: Clock, n: i64) -> Vec<Voice<'a>> {
    let mut found = Vec::new();
    walk(layers, clock, n, &mut Vec::new(), &mut found);
    found
}

fn walk<'a>(layers: &[Layer<'a>], clock: Clock, n: i64, path: &mut Vec<Level<'a>>, found: &mut Vec<Voice<'a>>) {
    let unit = clock.sample();
    for layer in layers {
        let ticks = i128::from(n) * i128::from(unit);
        let cross = layer.within.map(|within| {
            // `done` is (2 × ticks into it + unit) / (2 × its length), in lowest terms.
            let twice = 2 * i128::from(within.transition.length());
            let into = (i128::from(within.done.num()) * twice / i128::from(within.done.den()) - i128::from(unit)) / 2;
            Cross { transition: within.transition, leaves: within.leaves, start: (ticks - into) as i64 }
        });
        let starts = (ticks - i128::from(layer.into)) as i64;
        let level = |asked| Level { clip: layer.clip, track: layer.track, clock, unit, starts, asked, cross };
        match &layer.shows {
            Shows::Media { id, media, .. } => {
                let rate = media.sound.map(|sound| sound.rate);
                path.push(level(FrameRate::integer(rate.unwrap_or(1))));
                found.push(Voice { levels: path.clone(), media: *id, rate });
                path.pop();
            }
            Shows::Sequence { sequence, frame, layers } => {
                path.push(level(FrameRate::integer(sequence.clock.samples())));
                walk(layers, sequence.clock, *frame, path, found);
                path.pop();
            }
        }
    }
}

/// What a voice is over one 32-sample interval of the outermost sequence.
#[derive(Clone, Debug)]
pub(crate) struct Bound {
    /// The read ratio's bound: the product of each level's fastest.
    pub(crate) ratio: f64,
    /// The largest product of the levels' fastest from one level down to the leaf.
    pub(crate) deep: f64,
    /// Each level's places at the interval's two ends, on the sequence the level's clip is on.
    pub(crate) ends: Vec<[At; 2]>,
}

/// Rounding up of a bound worked out in doubles: a few roundings, each at most half a unit in the last place.
const UP: f64 = 1.0 + 1.0 / (1u64 << 48) as f64;
/// What a bound may pass a limit by and be within it: the rounding up of sixteen levels, two a level, under 2⁻⁴³. A
/// path whose read ratio is exactly 16 then reads 16, not a hair past it.
pub(crate) const SLACK: f64 = 1.0 + 1.0 / (1u64 << 40) as f64;

/// The voice's [`Bound`] over the interval of 32 samples from `first`, each step paid for at `account`.
pub(crate) fn bound(voice: &Voice<'_>, first: i64, account: &mut Account) -> Result<Bound, TimelineError> {
    let start = At { n: first, f: 0.0 };
    let end = At { n: first.checked_add(32).ok_or(TimelineError::Length)?, f: 0.0 };
    let (mut ends, mut reached) = ([start, end], [start, end]);
    let (mut fastest, mut kept) = (Vec::new(), Vec::new());
    for level in &voice.levels {
        kept.push(ends);
        for at in &mut ends {
            account.place()?;
            *at = level.step(*at)?;
        }
        let (low, high) = (level.ticks(reached[0])?, level.ticks(reached[1])?);
        // The range rounded out to whole ticks, on a copy, for the search of the clip's speeds alone.
        let (from, to) = (low.0 - level.starts, high.0 - level.starts + i64::from(high.1 > 0.0));
        let (p, q) = level.clip.fastest(level.clock, (from, to), level.asked, account.meter())?;
        fastest.push(p as f64 / q as f64 * level.unit as f64 * UP);
        let mut next = [level.step_paid(reached[0], account)?, level.step_paid(reached[1], account)?];
        if next[1].order(&next[0]).is_lt() {
            next.swap(0, 1);
        }
        for turn in level.clip.turns((from, to + 1), account.meter())? {
            account.place()?;
            let tick = turn + level.starts;
            let motion = level.motion(tick)?;
            let v = motion.speed.0 as f64 / motion.speed.1 as f64;
            let a = motion.change.0 as f64 / motion.change.1 as f64;
            // The places within this tick that may be furthest: its start, its end, and where the speed is nothing.
            let mut parts = vec![0.0, 1.0];
            if a != 0.0 && (0.0..1.0).contains(&(-v / a)) {
                parts.push(-v / a);
            }
            for g in parts {
                // Only places within the range reached are handed down; the rounded copy is the search's alone.
                let inside = (tick, g).partial_cmp(&low).is_some_and(Ordering::is_ge)
                    && (tick, g).partial_cmp(&high).is_some_and(Ordering::is_le);
                if inside {
                    let (at, _) = along(&motion, g)?;
                    if at.order(&next[0]).is_lt() {
                        next[0] = at;
                    }
                    if at.order(&next[1]).is_gt() {
                        next[1] = at;
                    }
                }
            }
        }
        reached = next;
    }
    if reached.iter().any(|at| at.n.unsigned_abs() >= rocketfactory_audio::limits::REACH.unsigned_abs()) {
        return Err(TimelineError::Length);
    }
    let (mut ratio, mut deep) = (1.0, 0.0f64);
    for level in fastest.iter().rev() {
        ratio = ratio * level * UP;
        deep = deep.max(ratio);
    }
    Ok(Bound { ratio, deep, ends: kept })
}

impl Level<'_> {
    fn step_paid(&self, at: At, account: &mut Account) -> Result<At, TimelineError> {
        account.place()?;
        self.step(at)
    }
}
