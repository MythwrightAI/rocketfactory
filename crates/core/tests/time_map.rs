//! The speed-ramp integral against the published mapping oracle.
//!
//! Ported from Argo's `argo-core` (`tests/g047_f2_time_map.rs`), Copyright (c) 2026 The Argo Contributors, MIT OR
//! Apache-2.0. Its one test of a keyed speed track is left behind with Argo's keyframes, which core M1 does not port.
//!
//! `TimeMap::source_at` is the answer for a rate that does not change, `integrate` the answer for one that does, and
//! they must be **the same function** wherever both apply; otherwise every retimed clip is a frame out somewhere and
//! nothing says which. So, in order of what a failure would mean: every oracle row comes out of the integral at
//! several clocks; freeze and reverse integrate as rates; and a linear ramp integrates to its exact area, which is
//! not the instantaneous `speed × elapsed`.

use rocketfactory_core::time::{INTEGRATION_LIMIT, TIME_MAP_ORACLE, integrate};
use rocketfactory_core::{Rate, RationalTime, TimeMap};

/// The clocks a real document mixes: 24 fps, 48 kHz and 90 kHz have no common rate any one of them can hold.
const CLOCKS: [i64; 3] = [24, 48_000, 90_000];

fn seconds(value: i64, rate: i64) -> RationalTime {
    RationalTime::new(value, rate)
}

/// Whether `integrate` answers at all over this span on this clock: it refuses past [`INTEGRATION_LIMIT`] steps
/// rather than approximating or looping without end, and that refusal is part of the contract. It is also why a
/// constant rate never goes through the integral: the map answers an hour into a 48 kHz clock in one multiply.
fn within_limit(anchor: RationalTime, at: RationalTime, clock: i64) -> bool {
    let span = if at < anchor { anchor.minus(at) } else { at.minus(anchor) }.reduced();
    let ticks = span.value() as i128 * clock as i128 / span.rate() as i128;
    ticks <= INTEGRATION_LIMIT as i128
}

/// Asserted rather than assumed, because every cross-check below is only as good as its coverage of the table.
#[test]
fn the_oracle_is_sixteen_rows() {
    assert_eq!(TIME_MAP_ORACLE.len(), 16, "the oracle changed size; this test must be re-read, not re-numbered");
}

/// For a constant rate the integral and the map are the same function, at every clock: a midpoint sum of a constant
/// is the constant times the span on any grid.
#[test]
fn the_integral_reproduces_every_oracle_row_at_every_clock() {
    for case in TIME_MAP_ORACLE {
        let map = TimeMap::new(case.timeline_origin, case.source_origin, case.rate);
        assert_eq!(map.source_at(case.timeline), case.source, "the map disagrees with its own row: {}", case.name);
        for clock in CLOCKS {
            let integrated =
                integrate(case.timeline_origin, case.source_origin, case.timeline, clock, |_| Some(case.rate));
            if within_limit(case.timeline_origin, case.timeline, clock) {
                assert_eq!(integrated, Some(case.source), "integrate disagrees at clock {clock}: {}", case.name);
            } else {
                assert_eq!(integrated, None, "the integral answered past its limit at clock {clock}: {}", case.name);
            }
        }
    }
}

/// A freeze is a rate of zero, and integrating zero travels nowhere, before the anchor or after it.
#[test]
fn a_freeze_integrates_to_its_source_origin_everywhere() {
    let anchor = seconds(24, 24);
    let origin = seconds(5, 2);
    for at in [seconds(-100, 24), anchor, seconds(25, 24), seconds(9_999, 24)] {
        for clock in CLOCKS {
            if within_limit(anchor, at, clock) {
                assert_eq!(
                    integrate(anchor, origin, at, clock, |_| Some(Rate::FREEZE)),
                    Some(origin),
                    "{at} at {clock}"
                );
            }
        }
    }
}

/// Reverse walks the source backwards as the timeline runs forwards, and forwards again before the anchor.
#[test]
fn reverse_integrates_backwards_from_the_anchor() {
    let anchor = seconds(24, 24);
    let origin = seconds(10, 1);
    let reverse = |_: RationalTime| Some(Rate::REVERSE);
    for clock in CLOCKS {
        assert_eq!(integrate(anchor, origin, seconds(48, 24), clock, reverse), Some(seconds(9, 1)), "clock {clock}");
        assert_eq!(
            integrate(anchor, origin, RationalTime::ZERO, clock, reverse),
            Some(seconds(11, 1)),
            "clock {clock}"
        );
        assert_eq!(integrate(anchor, origin, anchor, clock, reverse), Some(origin), "clock {clock}");
    }
}

/// A rate rising linearly from 1× to 3× over two seconds, given as exact rationals: at `τ = v/r` it is `(r + v)/r`.
/// Its integral is `t + t²/2`, and a midpoint sum is exact for a rate linear in the step, so these are equalities.
fn ramp(tau: RationalTime) -> Option<Rate> {
    let tau = tau.reduced();
    Some(Rate::new(tau.rate() + tau.value(), tau.rate()))
}

#[test]
fn a_linear_speed_ramp_integrates_to_its_exact_area() {
    let expected = [
        (RationalTime::ZERO, seconds(0, 8)),
        (seconds(4, 8), seconds(5, 8)),
        (seconds(8, 8), seconds(12, 8)),
        (seconds(12, 8), seconds(21, 8)),
        (seconds(16, 8), seconds(32, 8)),
    ];
    for (at, area) in expected {
        for clock in CLOCKS {
            assert_eq!(
                integrate(RationalTime::ZERO, RationalTime::ZERO, at, clock, ramp),
                Some(area),
                "{at} at {clock}"
            );
        }
    }
}

/// The forbidden shortcut, named: at the ramp's end the rate is 3×, so `speed × elapsed` says six seconds where the
/// integral says four. A clip arriving at six instead of four is a wrong frame that renders perfectly.
#[test]
fn the_instantaneous_shortcut_is_a_different_answer() {
    let end = seconds(2, 1);
    let integral = integrate(RationalTime::ZERO, RationalTime::ZERO, end, 24, ramp).expect("the ramp integrates");
    let shortcut = end.scaled(Rate::new(3, 1));
    assert_eq!(integral, seconds(4, 1));
    assert_eq!(shortcut, seconds(6, 1));
}

#[test]
fn a_non_finite_rate_sample_refuses_the_integral() {
    let nan = |_: RationalTime| Rate::from_scalar(f64::NAN);
    assert_eq!(integrate(RationalTime::ZERO, RationalTime::ZERO, seconds(1, 1), 24, nan), None);
}

/// One tick inside the limit answers; past it refuses, rather than approximating or hanging a render.
#[test]
fn the_integral_refuses_a_span_past_its_limit() {
    let limit = i64::from(INTEGRATION_LIMIT);
    let clock = 48_000;
    let one = |_: RationalTime| Some(Rate::ONE);
    let inside = RationalTime::new(limit, clock);
    assert_eq!(integrate(RationalTime::ZERO, RationalTime::ZERO, inside, clock, one), Some(inside));
    let outside = RationalTime::new(limit + clock, clock);
    assert_eq!(integrate(RationalTime::ZERO, RationalTime::ZERO, outside, clock, one), None);
}
