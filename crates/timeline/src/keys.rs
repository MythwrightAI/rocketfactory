//! Settings that change along a clip: keys, and what is between them.
//!
//! The contract is Argo's (`argo-core`'s `anim.rs`), written anew here: a key says how it is left, so moving one never
//! changes how its neighbour behaves; outside the keys the nearest holds; a hold is a mode of its own, since a drawing
//! shown on twos never passes through what is between two drawings; and a curve's handles are normalised to its
//! segment, so that moving a key or changing a value does not bend every ease about it.

use std::sync::Arc;

use rocketfactory_core::{Curve, RationalTime, Rgba};

use crate::media::check_text;
use crate::{TimelineError, limits};

/// What a setting is set to: the kinds a handle's parameter may be ([`rocketfactory_core::handle`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    /// A number.
    Number(f64),
    /// A colour, linear, its alpha straight.
    Colour(Rgba),
    /// Yes or no.
    Flag(bool),
    /// Words, or one of a handle's choices.
    Text(Arc<str>),
    /// A curve's points.
    Curve(Curve),
    /// An instant.
    Time(RationalTime),
}

impl Setting {
    /// Holds one to what may be written down, and gives it in its one spelling: nothing below zero is written as
    /// nothing.
    pub(crate) fn checked(&self) -> Result<Self, TimelineError> {
        let whole = |value: f64| value.is_finite().then_some(value + 0.0).ok_or(TimelineError::NotANumber);
        Ok(match self {
            Self::Number(value) => Self::Number(whole(*value)?),
            Self::Colour(it) => {
                let [r, g, b, a] = it.to_array();
                if ![r, g, b, a].iter().all(|it| it.is_finite()) {
                    return Err(TimelineError::NotANumber);
                }
                Self::Colour(Rgba::new(r + 0.0, g + 0.0, b + 0.0, a + 0.0))
            }
            Self::Text(text) => {
                check_text(text)?;
                self.clone()
            }
            Self::Time(time) => Self::Time(time.reduced()),
            // A curve was checked as it was made.
            Self::Curve(curve) => {
                let points: Vec<_> = curve.points().iter().map(|&(x, y)| (x + 0.0, y + 0.0)).collect();
                Self::Curve(Curve::new(&points).map_err(|_| TimelineError::NotANumber)?)
            }
            Self::Flag(_) => self.clone(),
        })
    }

    /// Whether it is already in its one spelling, which [`Setting::checked`] would give back unchanged, worked out without
    /// making anything.
    pub(crate) fn spelled(&self) -> bool {
        let number = |value: f64| value.is_finite() && value.to_bits() == (value + 0.0).to_bits();
        match self {
            Self::Number(value) => number(*value),
            Self::Colour(it) => it.to_array().iter().all(|&it| number(it.into())),
            Self::Text(text) => check_text(text).is_ok(),
            Self::Time(time) => *time == time.reduced(),
            Self::Curve(curve) => curve.points().iter().all(|&(x, y)| number(x) && number(y)),
            Self::Flag(_) => true,
        }
    }

    pub(crate) fn alike(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    /// `part` of the way from this to `other`, for numbers and colours; the rest have nothing between, and hold. With
    /// none of the way gone it is this one, with no arithmetic. Whatever the two are it is finite, as a setting is.
    fn towards(&self, other: &Self, part: f64) -> Self {
        if part == 0.0 {
            return self.clone();
        }
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => Self::Number(between(*a, *b, part)),
            (Self::Colour(a), Self::Colour(b)) => {
                // Each channel in the wider type, so that a channel that does not change does not move, and held to the
                // narrower one's most as it comes back.
                let most = f64::from(f32::MAX);
                let mix = |a: f32, b: f32| between(a.into(), b.into(), part).clamp(-most, most) as f32;
                Self::Colour(Rgba::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b), mix(a.a, b.a)))
            }
            _ => self.clone(),
        }
    }
}

/// `part` of the way from `a` to `b`, all finite, and past either where `part` is, up to the most a number may be. Where
/// that would pass it on the way, the same in halves.
fn between(a: f64, b: f64, part: f64) -> f64 {
    let plain = a + (b - a) * part;
    if plain.is_finite() {
        return plain;
    }
    let half = a / 2.0 + (b / 2.0 - a / 2.0) * part;
    half.clamp(-f64::MAX / 2.0, f64::MAX / 2.0) * 2.0
}

/// How a key is left for the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Leaves {
    /// Held until the next, which comes at once.
    Held,
    /// Straight to the next.
    Straight,
    /// Along a curve from (0, 0) to (1, 1), time across and value up, by its two handles `[x1, y1, x2, y2]`. A handle's
    /// time is within the segment. Its value may be past either end, for what overshoots and settles.
    Curve([f64; 4]),
}

impl Leaves {
    /// Slow to leave and slow to arrive.
    pub const EASE: Self = Self::Curve([0.42, 0.0, 0.58, 1.0]);
    /// How far past the segment's own values a handle may reach, either way, in segments.
    const REACH: f64 = 1_000.0;

    fn check(self) -> Result<Self, TimelineError> {
        let Self::Curve([x1, y1, x2, y2]) = self else { return Ok(self) };
        let within = |x: f64| (0.0..=1.0).contains(&x);
        if !within(x1) || !within(x2) || !(y1.abs() <= Self::REACH && y2.abs() <= Self::REACH) {
            return Err(TimelineError::Keys("A key's handles are from 0 to 1 in time, and at most 1,000 in value."));
        }
        Ok(Self::Curve([x1 + 0.0, y1 + 0.0, x2 + 0.0, y2 + 0.0]))
    }

    /// How much of the way has been gone at `part` of the time, both from 0 to 1.
    fn gone(self, part: f64) -> f64 {
        match self {
            Self::Held => 0.0,
            Self::Straight => part,
            Self::Curve([x1, y1, x2, y2]) => bezier(y1, y2, solve(x1, x2, part)),
        }
    }
}

/// One axis of a cubic from 0 to 1 with these handles, at `t`.
fn bezier(a: f64, b: f64, t: f64) -> f64 {
    let u = 1.0 - t;
    3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
}

/// The `t` at which a cubic whose handles are from 0 to 1 has come to `x`. It only rises, so there is one, and it is
/// kept between two bounds: Newton's step where that stays within them, and their middle where it does not. Written in
/// the four operations alone, so it is the same number on every machine.
fn solve(x1: f64, x2: f64, x: f64) -> f64 {
    let (mut low, mut high, mut t) = (0.0, 1.0, x);
    for _ in 0..80 {
        let past = bezier(x1, x2, t) - x;
        if past.abs() < 1e-14 || high - low < 1e-15 {
            break;
        }
        if past < 0.0 {
            low = t
        } else {
            high = t
        }
        let u = 1.0 - t;
        let slope = 3.0 * u * u * x1 + 6.0 * u * t * (x2 - x1) + 3.0 * t * t * (1.0 - x2);
        let next = t - past / slope;
        t = if next > low && next < high { next } else { low + (high - low) / 2.0 };
    }
    t
}

/// What is said of a key past the most ticks there may be.
pub(crate) const TOO_FAR: &str = "A key is too far from its clip.";

/// What is said of a key of another kind than the setting it is put on.
pub(crate) const ONE_KIND: &str = "One setting's keys are all of one kind.";

/// A setting at a place.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    /// Where, in ticks of the clip's own time, from its zero.
    pub at: i64,
    /// What it is set to there.
    pub value: Setting,
    /// How it is left for the next. The last key's is kept for when one is put after it.
    pub leaves: Leaves,
}

/// Keys in order, one to a tick, all of one kind, and at least one.
#[derive(Clone, Debug, PartialEq)]
pub struct Keys(Arc<[Key]>);

impl Keys {
    /// Checks `keys` and holds them.
    ///
    /// # Errors
    ///
    /// [`TimelineError::Keys`], saying what is wrong with them, or what is wrong with a value.
    pub fn new(keys: &[Key]) -> Result<Self, TimelineError> {
        let refuse = |why| Err(TimelineError::Keys(why));
        if keys.is_empty() || keys.len() > limits::KEYS {
            return refuse("A setting has from 1 to 10,000 keys.");
        }
        if keys.windows(2).any(|pair| pair[1].at <= pair[0].at) {
            return refuse("Keys run in order, one to a place.");
        }
        if keys.iter().any(|key| key.at.saturating_abs() > limits::TICKS) {
            return refuse(TOO_FAR);
        }
        if keys.iter().any(|key| !key.value.alike(&keys[0].value)) {
            return refuse(ONE_KIND);
        }
        let checked = |key: &Key| Ok(Key { at: key.at, value: key.value.checked()?, leaves: key.leaves.check()? });
        Ok(Self(keys.iter().map(checked).collect::<Result<_, TimelineError>>()?))
    }

    /// The keys, in order.
    #[must_use]
    pub fn all(&self) -> &[Key] {
        &self.0
    }

    /// The setting at `at` ticks of the clip's own time.
    #[must_use]
    pub fn at(&self, at: i64) -> Setting {
        let next = self.0.partition_point(|key| key.at <= at);
        let (Some(from), Some(to)) = (self.0[..next].last(), self.0.get(next)) else {
            // Before the first, or from the last on.
            return self.0[next.min(self.0.len() - 1)].value.clone();
        };
        // Both are whole numbers a float holds, so the place between two keys is rounded once.
        let part = (at - from.at) as f64 / (to.at - from.at) as f64;
        from.value.towards(&to.value, from.leaves.gone(part))
    }

    /// With `key` put in, over one at the same place.
    ///
    /// # Errors
    ///
    /// What [`Keys::new`] refuses, and a key of another kind than these, though it would be put over the only one.
    pub fn with(&self, key: Key) -> Result<Self, TimelineError> {
        if !key.value.alike(&self.0[0].value) {
            return Err(TimelineError::Keys(ONE_KIND));
        }
        let mut keys = self.0.to_vec();
        match keys.binary_search_by_key(&key.at, |it| it.at) {
            Ok(place) => keys[place] = key,
            Err(place) => keys.insert(place, key),
        }
        Self::new(&keys)
    }

    /// The same keys `by` ticks earlier.
    pub(crate) fn back(&self, by: i64) -> Result<Self, TimelineError> {
        Self::new(&self.0.iter().map(|key| Key { at: key.at - by, ..key.clone() }).collect::<Vec<_>>())
    }
}
