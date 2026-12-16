//! How fast a clip runs through its source, and which frame that has reached.

use std::sync::Arc;

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::{FrameRate, Rate};

use crate::exact::Split;
use crate::{TimelineError, limits};

/// How fast a clip runs: source seconds a second of the sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Speed {
    /// The same all along. Nothing is a freeze on the instant at the clip's zero, and below nothing is backwards.
    Constant(Rate),
    /// Changing along the clip.
    Ramp(Ramp),
}

impl Default for Speed {
    fn default() -> Self {
        Self::Constant(Rate::ONE)
    }
}

/// One speed of a [`Ramp`], and how it is left for the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpeedKey {
    /// Where, in ticks from the clip's zero.
    pub at: i64,
    /// Thousandths of the source's own speed: 1000 is real time, -500 is half speed backwards.
    pub speed: i32,
    /// Whether the speed goes straight from here to the next; held until it where not.
    pub straight: bool,
}

/// Speeds at places in a clip's own time, held or straight between. Before the first the first holds, after the last
/// the last.
///
/// The first is at the clip's zero, where the clip's source instant is. The place a ramp has reached is the integral
/// of its speed. Between two speeds that is a quadratic with whole coefficients, so it is worked out exactly at any
/// tick, with no walk over the ticks before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ramp {
    keys: Arc<[SpeedKey]>,
    /// The integral up to each key, in half thousandths of a tick.
    reached: Arc<[i128]>,
}

/// Which frame holds the instants just after a place: the place's own, or the one before where it is on a boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    At,
    Before,
}

impl Ramp {
    /// Checks `keys` and holds them.
    ///
    /// # Errors
    ///
    /// [`TimelineError::Ramp`], saying what is wrong with them.
    pub fn new(keys: &[SpeedKey]) -> Result<Self, TimelineError> {
        let refuse = |why| Err(TimelineError::Ramp(why));
        if keys.is_empty() || keys.len() > limits::RAMP_KEYS {
            return refuse("A ramp has from 1 to 1,000 speeds.");
        }
        if keys[0].at != 0 {
            return refuse("A ramp's first speed is at the clip's own zero.");
        }
        if keys.iter().any(|key| i64::from(key.speed).abs() > limits::SPEED * 1000) {
            return refuse("A ramp's speeds are at most 100 times, either way.");
        }
        // Compared before they are subtracted, so no file's places overflow the subtraction.
        if keys.windows(2).any(|pair| pair[1].at <= pair[0].at) {
            return refuse("A ramp's speeds run in order, each past the one before.");
        }
        if keys.windows(2).any(|pair| pair[1].at - pair[0].at > limits::RAMP_TICKS)
            || keys[keys.len() - 1].at > limits::TICKS
        {
            return refuse("A ramp's speeds are too far apart.");
        }
        let mut reached = vec![0i128];
        for pair in keys.windows(2) {
            let end = if pair[0].straight { pair[1].speed } else { pair[0].speed };
            let moved = (i128::from(pair[0].speed) + i128::from(end)) * i128::from(pair[1].at - pair[0].at);
            reached.push(reached[reached.len() - 1] + moved);
        }
        Ok(Self { keys: keys.into(), reached: reached.into() })
    }

    /// The speeds, in order.
    #[must_use]
    pub fn keys(&self) -> &[SpeedKey] {
        &self.keys
    }

    /// The key whose segment holds `at`; the first for what is before it.
    fn segment(&self, at: i64) -> usize {
        self.keys.partition_point(|key| key.at <= at).max(1) - 1
    }

    /// The speeds at the two ends of segment `i`, and its ticks: alike, and one tick, where the speed is held.
    fn ends(&self, i: usize) -> (i128, i128, i64) {
        let key = self.keys[i];
        match self.keys.get(i + 1) {
            Some(next) if key.straight => (key.speed.into(), next.speed.into(), next.at - key.at),
            _ => (key.speed.into(), key.speed.into(), 1),
        }
    }

    /// What has been run through at `at`: whole segments in half thousandths of a tick, and the part of the last as
    /// a numerator over `2 × its ticks` thousandths of a tick.
    fn run(&self, at: i64) -> (i128, i128, i128) {
        let i = self.segment(at);
        let (from, to, ticks) =
            if at < 0 { (self.keys[0].speed.into(), self.keys[0].speed.into(), 1) } else { self.ends(i) };
        let into = i128::from(at - self.keys[i].at);
        let twice = 2 * i128::from(ticks);
        (self.reached[i], into * (twice * from + (to - from) * into), twice)
    }

    /// Which way it runs just after `at`: 1, -1, or 0 where it stands still.
    fn way(&self, at: i64) -> i64 {
        let i = self.segment(at);
        let (from, to, ticks) =
            if at < 0 { (self.keys[0].speed.into(), self.keys[0].speed.into(), 1) } else { self.ends(i) };
        let now = from * i128::from(ticks) + (to - from) * i128::from(at.max(0) - self.keys[i].at);
        // At a turn the speed is nothing for that moment alone, and what comes after it decides.
        (if now == 0 { to - from } else { now }).signum() as i64
    }

    fn side(&self, at: i64) -> Side {
        match self.way(at) {
            1 => Side::At,
            -1 => Side::Before,
            _ => self.still(self.segment(at)),
        }
    }

    /// A freeze within a ramp goes on showing the frame that was up: reached forwards, the one before a boundary.
    fn still(&self, i: usize) -> Side {
        for i in (0..i).rev() {
            let (from, to, _) = self.ends(i);
            // How the segment moved as it ended: by the speed it came to, or, where that is nothing, by the one it left.
            match (if to == 0 { from } else { to }).signum() {
                1 => return Side::Before,
                -1 => return Side::At,
                _ => {}
            }
        }
        Side::At
    }

    /// The places the direction may turn or the speed change within `from..to`, for finding how far a clip reaches.
    fn turns(&self, from: i64, to: i64) -> impl Iterator<Item = i64> + '_ {
        (0..self.keys.len())
            .flat_map(|i| {
                let (a, b, ticks) = self.ends(i);
                let crosses = (a.signum() * b.signum() < 0)
                    .then(|| self.keys[i].at + (a.abs() * i128::from(ticks) / (a.abs() + b.abs())) as i64);
                [Some(self.keys[i].at), crosses]
            })
            .flatten()
            .filter(move |&at| at > from && at < to)
    }
}

/// `start`, a source instant held to its limits, as ticks over a rate.
fn held(start: RationalTime) -> Result<RationalTime, TimelineError> {
    let start = start.reduced();
    let most = i128::from(limits::SOURCE_SECONDS) * i128::from(start.rate());
    if start.rate() > limits::SOURCE_RATE || i128::from(start.value()).abs() > most {
        return Err(TimelineError::SourceInstant);
    }
    Ok(start)
}

/// `start`, within its limits, and `value / rate` seconds more, exactly, or `None` where that is past them.
pub(crate) fn moved(start: RationalTime, value: i128, rate: i128) -> Option<RationalTime> {
    let (value, rate) = lowest(value, rate);
    let (first, per) = (i128::from(start.value()), i128::from(start.rate()));
    let (value, rate) = (value.checked_mul(per)?.checked_add(first.checked_mul(rate)?)?, rate.checked_mul(per)?);
    let (value, rate) = lowest(value, rate);
    held(RationalTime::new(i64::try_from(value).ok()?, i64::try_from(rate).ok()?)).ok()
}

impl Speed {
    /// Holds a source instant and a speed to their limits.
    pub(crate) fn check(&self, start: RationalTime) -> Result<(), TimelineError> {
        held(start)?;
        match self {
            // A ramp was checked as it was made.
            Self::Ramp(_) => Ok(()),
            Self::Constant(rate) => {
                let fastest = i128::from(limits::SPEED) * i128::from(rate.den());
                if rate.den() > limits::SPEED_DENOMINATOR || i128::from(rate.num()).abs() > fastest {
                    return Err(TimelineError::Speed);
                }
                Ok(())
            }
        }
    }

    /// The frame, counted at `asked`, that holds the source instants just after the clip has run `at` ticks of a
    /// clock of `hz` from its zero, where the source is at `start`.
    ///
    /// Forwards that is the floor of `asked × (start + what was run through)`. Backwards it is the frame that ends at
    /// a boundary rather than the one that begins there, so a reversed clip shows its frames each once.
    ///
    /// Nothing overflows: with every number at its limit ([`limits`]), the constant case's numerator is below 2^127
    /// and the ramp's two parts below 2^121.
    pub(crate) fn place(&self, start: RationalTime, hz: i64, at: i64, asked: FrameRate) -> i64 {
        let side = match self {
            Self::Constant(rate) if rate.is_reverse() => Side::Before,
            Self::Constant(_) => Side::At,
            Self::Ramp(ramp) => ramp.side(at),
        };
        self.frame(start, hz, at, asked, side)
    }

    /// The same for the source instants just before the clip has run `at` ticks, running `way`: the last frame of what it
    /// has run through.
    pub(crate) fn ended(&self, start: RationalTime, hz: i64, at: i64, asked: FrameRate, way: i64) -> i64 {
        self.frame(start, hz, at, asked, if way < 0 { Side::At } else { Side::Before })
    }

    /// The frame at `asked` nearest to the source instant at `at`, a half rounded up: the frame `place` finds at twice
    /// the rate, forwards, halved, since ⌊(⌊2x⌋ + 1) / 2⌋ = ⌊x + ½⌋ for any x. Twice a rate within [`limits::RATE`] is
    /// within [`limits::ASKED`], so nothing overflows, and the frame is kept in 128 bits until it is halved.
    pub(crate) fn nearest(&self, start: RationalTime, hz: i64, at: i64, asked: FrameRate) -> i128 {
        let twice = (2 * i128::from(asked.num()), i128::from(asked.den()));
        (self.wide(start, hz, at, twice, Side::At) + 1).div_euclid(2)
    }

    fn frame(&self, start: RationalTime, hz: i64, at: i64, asked: FrameRate, side: Side) -> i64 {
        let frame = self.wide(start, hz, at, (i128::from(asked.num()), i128::from(asked.den())), side);
        // Only a clock of a few ticks a second can run so long that a frame's number passes 64 bits, and then the
        // frame is past any a source has, whichever it is said to be.
        i64::try_from(frame).unwrap_or(if frame < 0 { i64::MIN } else { i64::MAX })
    }

    /// The frame, as [`Speed::frame`], at `frames / over` a second, before it is held to 64 bits.
    fn wide(&self, start: RationalTime, hz: i64, at: i64, (frames, over): (i128, i128), side: Side) -> i128 {
        let (first, per) = (i128::from(start.value()), i128::from(start.rate()));
        let (hz, ticks) = (i128::from(hz), i128::from(at));
        let (whole, exact) = match self {
            Self::Constant(rate) => {
                let (num, den) = (i128::from(rate.num()), i128::from(rate.den()));
                let place = Split::new(frames * (first * hz * den + ticks * num * per), over * per * hz * den);
                place.plus(Split::new(0, 1))
            }
            Self::Ramp(ramp) => {
                let (reached, part, twice) = ramp.run(at);
                let before = Split::new(frames * (first * 2000 * hz + reached * per), over * per * 2000 * hz);
                before.plus(Split::new(frames * part, over * twice * 1000 * hz))
            }
        };
        if exact && side == Side::Before { whole - 1 } else { whole }
    }

    /// Which way it runs just after `at`: 1, -1, or 0 where it stands still.
    pub(crate) fn way(&self, at: i64) -> i64 {
        match self {
            Self::Constant(rate) => rate.num().signum(),
            Self::Ramp(ramp) => ramp.way(at),
        }
    }

    /// The source instant at `at`, exactly, or `None` where no source instant within the limits is it.
    pub(crate) fn instant(&self, start: RationalTime, hz: i64, at: i64) -> Option<RationalTime> {
        let run = self.run(hz, at)?;
        moved(start, run.0, run.1)
    }

    /// How far into its source it has run by `at`, in seconds, as a fraction: its top and its bottom.
    pub(crate) fn run(&self, hz: i64, at: i64) -> Option<(i128, i128)> {
        Some(match self {
            Self::Constant(rate) => (i128::from(at) * i128::from(rate.num()), i128::from(hz) * i128::from(rate.den())),
            Self::Ramp(ramp) => {
                let (reached, part, twice) = ramp.run(at);
                // Over one denominator: `2000 × hz × half of twice`, `twice` being even.
                (reached.checked_mul(twice / 2)?.checked_add(part)?, 1000 * i128::from(hz) * twice)
            }
        })
    }

    /// The first and the last frame, counted at `asked`, of those shown every `step` ticks over `from..to`.
    pub(crate) fn reach(
        &self,
        start: RationalTime,
        hz: i64,
        range: (i64, i64),
        step: i64,
        asked: FrameRate,
    ) -> (i64, i64) {
        let (from, to) = range;
        let last = from + (to - 1 - from) / step * step;
        let place = |at| self.place(start, hz, at, asked);
        let (a, b) = (place(from), place(last));
        let mut reach = (a.min(b), a.max(b));
        if let Self::Ramp(ramp) = self {
            // Between two turns the place only rises or only falls, so it is furthest at a turn's two neighbours.
            for turn in ramp.turns(from, to) {
                let before = from + (turn - from) / step * step;
                for at in [before, (before + step).min(last)] {
                    reach = (reach.0.min(place(at)), reach.1.max(place(at)));
                }
            }
        }
        reach
    }
}

/// `value / rate` in lowest terms, for a positive `rate`.
pub(crate) fn lowest(value: i128, rate: i128) -> (i128, i128) {
    let (mut a, mut b) = (value.unsigned_abs(), rate.unsigned_abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let by = a.max(1) as i128;
    (value / by, rate / by)
}
