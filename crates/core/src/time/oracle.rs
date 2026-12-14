//! The mapping's published answers, as data.
//!
//! Ported from Argo's `argo-core` (`time.rs`), Copyright (c) 2026 The Argo Contributors, MIT OR Apache-2.0.

use super::{Rate, RationalTime};

/// One published answer the mapping must give: `TimeMap::new(timeline_origin, source_origin, rate)` maps `timeline`
/// to `source`, exactly.
///
/// Data rather than a test, and public rather than test-only, because the point is that every engine agrees: a
/// timeline's retime and an audio engine's shifted stream each run this same table through their own machinery, so
/// a divergence is a failing test in the crate that diverged rather than a number retyped differently in two places.
#[derive(Clone, Copy, Debug)]
pub struct TimeMapCase {
    /// Why the row is here, and what a failure of it means.
    pub name: &'static str,
    /// The map's timeline origin.
    pub timeline_origin: RationalTime,
    /// The map's source origin.
    pub source_origin: RationalTime,
    /// The map's rate.
    pub rate: Rate,
    /// The instant asked for.
    pub timeline: RationalTime,
    /// The instant the mapping must give back.
    pub source: RationalTime,
}

/// The mapping oracle: in every row `source_at(timeline) == source`, exactly.
///
/// Endpoints, one tick before and at a half-open end, reverse, freeze and mixed rates, at the clocks a real document
/// mixes: a 24 fps picture grid, a 48 kHz sample grid and a 90 kHz container grid, which have no common rate any one
/// of them can hold.
pub const TIME_MAP_ORACLE: &[TimeMapCase] = &[
    TimeMapCase {
        name: "identity is exactly the instant asked for",
        timeline_origin: RationalTime::ZERO,
        source_origin: RationalTime::ZERO,
        rate: Rate::ONE,
        timeline: RationalTime::new(24, 24),
        source: RationalTime::new(1, 1),
    },
    TimeMapCase {
        name: "the included start maps to the source origin",
        timeline_origin: RationalTime::new(24, 24),
        source_origin: RationalTime::new(12, 24),
        rate: Rate::ONE,
        timeline: RationalTime::new(24, 24),
        source: RationalTime::new(1, 2),
    },
    TimeMapCase {
        name: "one tick before a half-open end is still inside",
        timeline_origin: RationalTime::new(0, 24),
        source_origin: RationalTime::ZERO,
        rate: Rate::ONE,
        timeline: RationalTime::new(239, 24),
        source: RationalTime::new(239, 24),
    },
    TimeMapCase {
        name: "the excluded end maps too, and is the next clip's start",
        timeline_origin: RationalTime::new(0, 24),
        source_origin: RationalTime::ZERO,
        rate: Rate::ONE,
        timeline: RationalTime::new(240, 24),
        source: RationalTime::new(10, 1),
    },
    TimeMapCase {
        name: "double speed doubles the distance from the origin",
        timeline_origin: RationalTime::ZERO,
        source_origin: RationalTime::ZERO,
        rate: Rate::new(2, 1),
        timeline: RationalTime::new(240, 24),
        source: RationalTime::new(20, 1),
    },
    TimeMapCase {
        name: "a third speed is a third, not 333333 millionths",
        timeline_origin: RationalTime::ZERO,
        source_origin: RationalTime::ZERO,
        rate: Rate::new(1, 3),
        timeline: RationalTime::new(1, 1),
        source: RationalTime::new(1, 3),
    },
    TimeMapCase {
        name: "reverse runs the source backwards from the origin",
        timeline_origin: RationalTime::new(24, 24),
        source_origin: RationalTime::new(10, 1),
        rate: Rate::REVERSE,
        timeline: RationalTime::new(48, 24),
        source: RationalTime::new(9, 1),
    },
    TimeMapCase {
        name: "reverse before the origin runs it forwards again",
        timeline_origin: RationalTime::new(24, 24),
        source_origin: RationalTime::new(10, 1),
        rate: Rate::REVERSE,
        timeline: RationalTime::ZERO,
        source: RationalTime::new(11, 1),
    },
    TimeMapCase {
        name: "a freeze shows the source origin at every instant",
        timeline_origin: RationalTime::new(24, 24),
        source_origin: RationalTime::new(5, 2),
        rate: Rate::FREEZE,
        timeline: RationalTime::new(9_999, 24),
        source: RationalTime::new(5, 2),
    },
    TimeMapCase {
        name: "a freeze before its own origin is still frozen",
        timeline_origin: RationalTime::new(24, 24),
        source_origin: RationalTime::new(5, 2),
        rate: Rate::FREEZE,
        timeline: RationalTime::new(-100, 24),
        source: RationalTime::new(5, 2),
    },
    TimeMapCase {
        name: "a frame boundary is a whole number of samples away",
        timeline_origin: RationalTime::ZERO,
        source_origin: RationalTime::ZERO,
        rate: Rate::ONE,
        timeline: RationalTime::new(1, 24),
        source: RationalTime::new(2_000, 48_000),
    },
    TimeMapCase {
        name: "a 90 kHz container timestamp lands exactly on a 48 kHz grid",
        timeline_origin: RationalTime::new(90_000, 90_000),
        source_origin: RationalTime::new(48_000, 48_000),
        rate: Rate::ONE,
        timeline: RationalTime::new(135_000, 90_000),
        source: RationalTime::new(3, 2),
    },
    TimeMapCase {
        name: "an hour in at 23.976 has not drifted by a tick",
        timeline_origin: RationalTime::ZERO,
        source_origin: RationalTime::ZERO,
        rate: Rate::ONE,
        timeline: RationalTime::new(1001 * 60 * 60 * 24, 24_000),
        source: RationalTime::new(1001 * 60 * 60, 1_000),
    },
    // A retiming gesture read the way a renderer reads it, timeline to source. The gesture moves source frames by
    // `t -> 24 + (t + 12 - 24) * 2`, so playing it back is the inverse: `source = 12 + (timeline - 24) / 2`, in
    // frames.
    TimeMapCase {
        name: "the gesture's pivot: timeline frame 24 shows source frame 12",
        timeline_origin: RationalTime::new(24, 24),
        source_origin: RationalTime::new(12, 24),
        rate: Rate::new(1, 2),
        timeline: RationalTime::new(24, 24),
        source: RationalTime::new(1, 2),
    },
    TimeMapCase {
        name: "the gesture's second key: timeline frame 72 shows source frame 36",
        timeline_origin: RationalTime::new(24, 24),
        source_origin: RationalTime::new(12, 24),
        rate: Rate::new(1, 2),
        timeline: RationalTime::new(72, 24),
        source: RationalTime::new(3, 2),
    },
    TimeMapCase {
        name: "the gesture's composition end: timeline frame 480 shows source frame 240",
        timeline_origin: RationalTime::new(24, 24),
        source_origin: RationalTime::new(12, 24),
        rate: Rate::new(1, 2),
        timeline: RationalTime::new(480, 24),
        source: RationalTime::new(10, 1),
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::TimeMap;

    /// Every published row, exactly.
    #[test]
    fn the_oracle_is_reproduced_exactly_by_the_map() {
        for case in TIME_MAP_ORACLE {
            let map = TimeMap::new(case.timeline_origin, case.source_origin, case.rate);
            assert_eq!(map.source_at(case.timeline), case.source, "{}", case.name);
        }
    }

    /// Exact both ways, the property a float speed cannot give.
    #[test]
    fn the_oracle_inverts_wherever_it_has_an_inverse() {
        for case in TIME_MAP_ORACLE {
            let map = TimeMap::new(case.timeline_origin, case.source_origin, case.rate);
            match map.timeline_at(case.source) {
                Some(back) => assert_eq!(map.source_at(back), case.source, "{}: round trip", case.name),
                None => assert!(map.is_freeze(), "{}: only a freeze has no inverse", case.name),
            }
        }
    }
}
