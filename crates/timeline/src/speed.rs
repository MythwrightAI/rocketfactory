//! How fast a clip runs through its source, and which frame that has reached.

use std::sync::Arc;

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::{FrameRate, Rate};

use crate::exact::Split;
use crate::{Meter, TimelineError, limits};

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
    /// Which frame a freeze in each segment shows: by how the last segment before it that moved ended. Worked out once,
    /// here, so a place in a long freeze reads one entry rather than walking back through the freeze.
    sides: Arc<[Side]>,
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
        let mut ramp = Self { keys: keys.into(), reached: reached.into(), sides: Arc::default() };
        // In one pass: a segment's freeze shows what the last segment that moved before it left.
        let mut last = Side::At;
        let mut sides = Vec::with_capacity(keys.len());
        for i in 0..keys.len() {
            sides.push(last);
            let (from, to, _) = ramp.ends(i);
            // How the segment moved as it ended: by the speed it came to, or, where that is nothing, by the one it left.
            match (if to == 0 { from } else { to }).signum() {
                1 => last = Side::Before,
                -1 => last = Side::At,
                _ => {}
            }
        }
        ramp.sides = sides.into();
        Ok(ramp)
    }

    /// The bytes of each block a ramp of `keys` speeds keeps, for a reader to charge before it is made: the speeds, what
    /// has been run through at each, and the side a freeze in each segment shows.
    #[must_use]
    pub const fn blocks(keys: usize) -> [usize; 3] {
        [
            keys.saturating_mul(size_of::<SpeedKey>()),
            keys.saturating_mul(size_of::<i128>()),
            keys.saturating_mul(size_of::<Side>()),
        ]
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
        self.side_counted(at, &mut 0)
    }

    /// [`Ramp::side`], counting in `visits` each segment whose motion it reads: one, however long a freeze is.
    fn side_counted(&self, at: i64, visits: &mut u64) -> Side {
        *visits += 1;
        match self.way(at) {
            1 => Side::At,
            -1 => Side::Before,
            // A freeze within a ramp goes on showing the frame that was up: reached forwards, the one before a boundary.
            _ => self.sides[self.segment(at)],
        }
    }

    /// The speed at `at`, and its change a tick, in thousandths over `ticks`: `(from × ticks + (to − from) × into, to −
    /// from, ticks)`. Before the first key the first speed holds.
    fn speed_at(&self, at: i64) -> (i128, i128, i128) {
        if at < 0 {
            return (self.keys[0].speed.into(), 0, 1);
        }
        let i = self.segment(at);
        let (from, to, ticks) = self.ends(i);
        let into = i128::from(at - self.keys[i].at);
        (from * i128::from(ticks) + (to - from) * into, to - from, ticks.into())
    }

    /// The places the direction may turn or the speed change within `from..to`, `from` among them, for finding how far
    /// a clip reaches. A crossing of nothing is put on the tick it falls in, so one within the tick `from` begins is at
    /// `from`, and is kept: the place may rise and fall again within that one tick.
    ///
    /// The walk begins at the segment that holds `from`, not at the first speed at or after it: a segment that began
    /// earlier may cross nothing within the range.
    fn turns(&self, from: i64, to: i64) -> impl Iterator<Item = i64> + '_ {
        (self.segment(from)..self.keys.len())
            .take_while(move |&i| self.keys[i].at < to)
            .flat_map(|i| self.turns_of(i))
            .flatten()
            .filter(move |&at| at >= from && at < to)
    }

    /// Segment `i`'s speed, and where it crosses nothing, put on the tick it falls in.
    fn turns_of(&self, i: usize) -> [Option<i64>; 2] {
        let (a, b, ticks) = self.ends(i);
        let crosses = (a.signum() * b.signum() < 0)
            .then(|| self.keys[i].at + (a.abs() * i128::from(ticks) / (a.abs() + b.abs())) as i64);
        [Some(self.keys[i].at), crosses]
    }

    /// [`Ramp::turns`], paid for: the search for the segment that holds `from` at its fixed price, and each speed read
    /// in the range.
    fn turns_paid(&self, from: i64, to: i64, meter: &mut Meter) -> Result<Vec<i64>, TimelineError> {
        meter.search()?;
        let mut turns = Vec::new();
        for i in self.segment(from)..self.keys.len() {
            if self.keys[i].at >= to {
                break;
            }
            meter.key()?;
            turns.extend(self.turns_of(i).into_iter().flatten().filter(|&at| at >= from && at < to));
        }
        Ok(turns)
    }

    /// The largest magnitude of the speed over the ticks `from..=to`, in thousandths, as a numerator over a positive
    /// denominator: at the two ends, and at each speed between them. Between two speeds it is straight or held, so it is
    /// largest at one of them. Paid for as [`Ramp::turns_paid`] is.
    fn fastest(&self, from: i64, to: i64, meter: &mut Meter) -> Result<(i128, i128), TimelineError> {
        meter.search()?;
        let at = |tick: i64| {
            let (now, _, ticks) = self.speed_at(tick);
            (now.abs(), ticks)
        };
        let mut most = at(from);
        let mut more = |(p, q): (i128, i128)| {
            if p * most.1 > most.0 * q {
                most = (p, q);
            }
        };
        more(at(to));
        for i in self.segment(from) + 1..self.keys.len() {
            if self.keys[i].at > to {
                break;
            }
            meter.key()?;
            more((i128::from(self.keys[i].speed).abs(), 1));
            // A straight segment comes to the speed of the key it ends at; a held one keeps its own up to it.
            if !self.keys[i - 1].straight {
                more((i128::from(self.keys[i - 1].speed).abs(), 1));
            }
        }
        Ok(most)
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

    /// The frame, as [`Speed::frame`], at `frames / over` a second, before it is held to 64 bits: the whole of the two
    /// exact fractions [`Speed::parts_at`] gives, added.
    fn wide(&self, start: RationalTime, hz: i64, at: i64, rate: (i128, i128), side: Side) -> i128 {
        let (one, two) = self.parts_at(start, hz, at, rate);
        let (whole, exact) = one.plus(two);
        if exact && side == Side::Before { whole - 1 } else { whole }
    }

    /// Where it is at `at`, counted at `asked`, as two exact fractions whose sum it is: added over one denominator a
    /// ramp's would pass 128 bits.
    pub(crate) fn parts(&self, start: RationalTime, hz: i64, at: i64, asked: FrameRate) -> (Split, Split) {
        self.parts_at(start, hz, at, (i128::from(asked.num()), i128::from(asked.den())))
    }

    /// [`Speed::parts`] at `frames / over` a second, which may be twice a rate asked ([`Speed::nearest`]).
    fn parts_at(&self, start: RationalTime, hz: i64, at: i64, (frames, over): (i128, i128)) -> (Split, Split) {
        let (first, per) = (i128::from(start.value()), i128::from(start.rate()));
        let (hz, ticks) = (i128::from(hz), i128::from(at));
        match self {
            Self::Constant(rate) => {
                let (num, den) = (i128::from(rate.num()), i128::from(rate.den()));
                (Split::new(frames * (first * hz * den + ticks * num * per), over * per * hz * den), Split::new(0, 1))
            }
            Self::Ramp(ramp) => {
                let (reached, part, twice) = ramp.run(at);
                let before = Split::new(frames * (first * 2000 * hz + reached * per), over * per * 2000 * hz);
                (before, Split::new(frames * part, over * twice * 1000 * hz))
            }
        }
    }

    /// How fast it runs just after `at`, in what it is counted at a tick, and how much that changes a tick, each as a
    /// numerator over a positive denominator. Within a tick both are constant: speeds stand on whole ticks.
    pub(crate) fn motion(&self, hz: i64, at: i64, asked: FrameRate) -> ((i128, i128), (i128, i128)) {
        let (frames, over, hz) = (i128::from(asked.num()), i128::from(asked.den()), i128::from(hz));
        match self {
            Self::Constant(rate) => {
                let (num, den) = (i128::from(rate.num()), i128::from(rate.den()));
                ((frames * num, over * den * hz), (0, 1))
            }
            Self::Ramp(ramp) => {
                let (now, change, ticks) = ramp.speed_at(at);
                let den = over * 1000 * hz * ticks;
                ((frames * now, den), (frames * change, den))
            }
        }
    }

    /// Ticks of the clip's own time within `from..to`, `from` among them, at which which way it runs, or how fast, may
    /// change, and the tick after each: between two of them its place only rises, only falls, or stands. A turn on
    /// `from` itself is kept, with the tick after it, since the place may turn within that first tick.
    /// Paid for at `meter`: nothing for a constant speed, which has none.
    pub(crate) fn breaks(&self, from: i64, to: i64, meter: &mut Meter) -> Result<Vec<i64>, TimelineError> {
        match self {
            Self::Constant(_) => Ok(Vec::new()),
            Self::Ramp(ramp) => Ok(ramp.turns_paid(from, to, meter)?.into_iter().flat_map(|at| [at, at + 1]).collect()),
        }
    }

    /// The turns of [`Ramp::turns`] within `from..to`, paid for at `meter`; none for a constant speed.
    pub(crate) fn turns_paid(&self, from: i64, to: i64, meter: &mut Meter) -> Result<Vec<i64>, TimelineError> {
        match self {
            Self::Constant(_) => Ok(Vec::new()),
            Self::Ramp(ramp) => ramp.turns_paid(from, to, meter),
        }
    }

    /// The largest magnitude of the speed over the ticks `from..=to`, counted at `asked` a tick of a clock of `hz`, as a
    /// numerator over a positive denominator: an upper bound, since a straight ramp's speed at the ends of a tick is
    /// taken for the whole tick.
    pub(crate) fn fastest(
        &self,
        hz: i64,
        (from, to): (i64, i64),
        asked: FrameRate,
        meter: &mut Meter,
    ) -> Result<(i128, i128), TimelineError> {
        let (frames, over, hz) = (i128::from(asked.num()), i128::from(asked.den()), i128::from(hz));
        Ok(match self {
            Self::Constant(rate) => (frames * i128::from(rate.num()).abs(), over * i128::from(rate.den()) * hz),
            Self::Ramp(ramp) => {
                let (most, ticks) = ramp.fastest(from, to, meter)?;
                (frames * most, over * 1000 * hz * ticks)
            }
        })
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The walk back the freeze side was once found by: each segment before it visited until one moved.
    fn walked(ramp: &Ramp, at: i64, visits: &mut u64) -> Side {
        let i = ramp.segment(at);
        for i in (0..i).rev() {
            *visits += 1;
            let (from, to, _) = ramp.ends(i);
            match (if to == 0 { from } else { to }).signum() {
                1 => return Side::Before,
                -1 => return Side::At,
                _ => {}
            }
        }
        Side::At
    }

    /// A freeze of 998 held speeds of nothing, entered forwards and backwards: each place in it reads one segment, where
    /// the walk back read up to 998, and both say the same side.
    #[test]
    fn a_long_freeze_is_one_visit_whichever_way_it_was_entered() {
        for (first, want) in [(1_500, Side::Before), (-1_500, Side::At)] {
            let mut keys = vec![SpeedKey { at: 0, speed: first, straight: false }];
            keys.extend((1..=998).map(|i| SpeedKey { at: 10 * i, speed: 0, straight: false }));
            keys.push(SpeedKey { at: 9_990, speed: 1_000, straight: false });
            let ramp = Ramp::new(&keys).expect("a ramp");
            let (mut counted, mut most_walked) = (0, 0);
            for at in 10..9_990 {
                let mut visits = 0;
                let side = ramp.side_counted(at, &mut visits);
                let mut walk = 0;
                assert_eq!(side, walked(&ramp, at, &mut walk), "at {at}");
                assert_eq!((side, visits), (want, 1), "at {at}");
                (counted, most_walked) = (counted + visits, most_walked.max(walk));
            }
            assert_eq!((counted, most_walked), (9_980, 998));
        }
    }

    impl Speed {
        fn breaks_counted(&self, from: i64, to: i64) -> Vec<i64> {
            self.breaks(from, to, &mut Meter::counting()).expect("counted")
        }
    }

    /// A ramp whose speed crosses nothing exactly on `from`, and one that crosses it within the tick `from` begins: each
    /// turn there is a break, with the tick after it, as is one past `from`; `to` itself is not.
    #[test]
    fn a_turn_on_the_first_tick_asked_is_a_break_with_the_tick_after_it() {
        let ramp = |keys: &[(i64, i32, bool)]| {
            let keys: Vec<SpeedKey> =
                keys.iter().map(|&(at, speed, straight)| SpeedKey { at, speed, straight }).collect();
            Ramp::new(&keys).expect("a ramp")
        };
        let sorted = |mut breaks: Vec<i64>| {
            breaks.sort_unstable();
            breaks.dedup();
            breaks
        };
        // Straight from 1 to −1 over 100 ticks: it crosses nothing at tick 50, exactly.
        let even = Speed::Ramp(ramp(&[(0, 1_000, true), (100, -1_000, false)]));
        assert_eq!(sorted(even.breaks_counted(50, 100)), [50, 51]);
        assert_eq!(sorted(even.breaks_counted(49, 100)), [50, 51]);
        assert_eq!(sorted(even.breaks_counted(51, 100)), Vec::<i64>::new());
        assert_eq!(sorted(even.breaks_counted(0, 100)), [0, 1, 50, 51]);
        assert_eq!(sorted(even.breaks_counted(0, 101)), [0, 1, 50, 51, 100, 101]);
        // From 9 down to −91 over 10 ticks: it crosses nothing 0.9 of a tick in, put on tick 0, where it is asked from.
        let steep = ramp(&[(0, 9_000, true), (10, -91_000, false)]);
        assert_eq!(steep.turns(0, 12).filter(|&at| at == 0).count(), 2, "the first key and the crossing, both on 0");
        assert_eq!(sorted(Speed::Ramp(steep).breaks_counted(0, 12)), [0, 1, 10, 11]);
    }

    /// The walk over every speed that `Ramp::turns` once was.
    fn every_turn(ramp: &Ramp, from: i64, to: i64) -> Vec<i64> {
        (0..ramp.keys.len()).flat_map(|i| ramp.turns_of(i)).flatten().filter(|&at| at >= from && at < to).collect()
    }

    /// Turns found from the segment that holds `from` are those of the walk over every speed, on random ramps and
    /// ranges, a range that begins inside a segment crossing nothing among them; and what finding them is paid is the
    /// one search and each speed read in the range, an empty range paying the search.
    #[test]
    fn turns_from_the_segment_that_holds_from_are_those_of_the_walk_over_every_speed() {
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % below
        };
        let mut began_inside = 0;
        for _ in 0..2_000 {
            let mut keys = Vec::new();
            let mut at = 0;
            for _ in 0..=next(12) {
                let speed = next(8_001) as i32 - 4_000;
                keys.push(SpeedKey { at, speed, straight: next(3) > 0 });
                at += 1 + next(60) as i64;
            }
            let ramp = Ramp::new(&keys).expect("a ramp");
            let from = next(at as u64 + 40) as i64 - 20;
            let to = from + next(80) as i64;
            let found: Vec<i64> = ramp.turns(from, to).collect();
            assert_eq!(found, every_turn(&ramp, from, to), "from {from} to {to} of {keys:?}");
            let mut meter = Meter::counting();
            assert_eq!(ramp.turns_paid(from, to, &mut meter).expect("counted"), found);
            let read = keys.iter().enumerate().filter(|(i, key)| *i >= ramp.segment(from) && key.at < to).count();
            assert_eq!((meter.steps().searches, meter.steps().keys), (1, read as u64));
            // A crossing in the segment that holds `from`, which began before it: what a walk from `from`'s next speed
            // would lose.
            let here = ramp.segment(from);
            began_inside +=
                usize::from(ramp.keys[here].at < from && found.iter().any(|&turn| ramp.segment(turn) == here));
        }
        assert!(began_inside > 100, "{began_inside} ranges began inside a segment that turns within them");
    }
}
