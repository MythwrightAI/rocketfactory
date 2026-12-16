//! A contour cut into dashes.

use super::{Run, Stroke, side};
use crate::{Contour, Curve, PathError, Place};

/// The most dashes one contour is cut into.
const MOST: u64 = 1 << 20;

/// The lengths of one round of `dashes`: an odd number is taken twice over, so dashes and gaps change places the second
/// time.
fn lengths(dashes: &[f64]) -> impl Iterator<Item = f64> + '_ {
    let twice = if dashes.len().is_multiple_of(2) { 1 } else { 2 };
    dashes.iter().copied().cycle().take(twice * dashes.len())
}

/// How long one round of `dashes` is, added one length after another as the dashes are taken: so a check of it holds
/// for the very sum [`dashed`] uses, rounding and all, which doubling a sum would not.
pub(super) fn period(dashes: &[f64]) -> f64 {
    lengths(dashes).sum()
}

/// Gives `each` the dashes of `contour`, each a run of its own, one at a time, so that however many there are no more
/// than two are held. On a closed contour a dash that runs over its start is one, joined as the contour is, and last.
pub(super) fn dashed(
    contour: &Contour,
    stroke: &Stroke,
    tolerance: f64,
    mut each: impl FnMut(&Run) -> Result<(), PathError>,
) -> Result<(), PathError> {
    let measured = contour.measure(tolerance)?;
    let length = measured.length();
    if length == 0.0 {
        // A point is a dot as it would be undashed, wherever in the dashes it falls.
        return each(&Run { pieces: Vec::new(), at: contour.start(), direction: None, closed: false });
    }
    let curves: Vec<Curve> = contour.curves().collect();
    let lengths = || lengths(&stroke.dashes);
    let round = period(&stroke.dashes);
    let asked = (length / round) * lengths().count() as f64;
    if asked > MOST as f64 {
        // A cast of an f64 to u64 saturates.
        return Err(PathError::TooManyLines { asked: asked as u64, most: MOST });
    }
    let run = |parts: &[(f64, f64)], closed: bool| {
        let places: Vec<(Place, Place)> = parts.iter().map(|&(a, b)| (measured.at(a), measured.at(b))).collect();
        let pieces = places.iter().flat_map(|(a, b)| between(&curves, a, b)).flat_map(side::smooth).collect();
        Run { pieces, at: places[0].0.point, direction: places[0].0.direction, closed }
    };

    // Which length the contour starts in, and how much of it is left there. Each is found by the remainder of a whole
    // number of rounds, which is exact, and then by whole lengths: a remainder added back to a sum would be rounded.
    let all: Vec<f64> = lengths().collect();
    let (mut i, left) = start(&all, stroke.dash_offset % round);
    // The dash a closed contour starts in, kept until it is known whether it ends in one.
    let mut first = None;
    let (mut from, mut to) = (0.0, left);
    // Each round passes at least the round's length, but for rounding; the lengths it may take are counted above.
    for _ in 0..=2 * MOST {
        if i % 2 == 0 && from < length && (to > from || all[i] == 0.0) {
            let here = (from, to.min(length));
            let last = contour.closed() && here.1 == length;
            match first {
                // One dash is all of it, and has no ends.
                None if contour.closed() && here == (0.0, length) => return each(&run(&[here], true)),
                None if contour.closed() && here.0 == 0.0 => first = Some(here),
                Some(start) if last => return each(&run(&[here, start], false)),
                _ => each(&run(&[here], false))?,
            }
        }
        if to >= length {
            break;
        }
        i = (i + 1) % all.len();
        (from, to) = (to, to + all[i]);
    }
    if to < length {
        return Err(PathError::TooManyLines { asked: 2 * MOST + 1, most: MOST });
    }
    first.map_or(Ok(()), |start| each(&run(&[start], false)))
}

/// The curves from one place to another further along. A place at a corner is the start of what leaves it, of which a
/// dash that ends there has nothing.
fn between(curves: &[Curve], from: &Place, to: &Place) -> Vec<Curve> {
    (from.segment..=to.segment)
        .filter_map(|i| {
            let t0 = if i == from.segment { from.t } else { 0.0 };
            let t1 = if i == to.segment { to.t } else { 1.0 };
            match (t0, t1) {
                (0.0, 1.0) => Some(curves[i]),
                (t0, t1) if t0 < t1 => Some(curves[i].between(t0, t1)),
                _ => None,
            }
        })
        .collect()
}

/// Which of `all` a contour `into` them starts in, and how much of it is left there: `into` is less than their sum, and
/// below 0 is before the start of the first.
fn start(all: &[f64], into: f64) -> (usize, f64) {
    if into >= 0.0 {
        let (mut i, mut into) = (0, into);
        // At the very end of a length the next begins, so a dash of none there is still a dot at the start.
        while into > all[i] && i + 1 < all.len() {
            into -= all[i];
            i += 1;
        }
        (i, all[i] - into)
    } else {
        // Before the start by `-into`: the lengths are walked back from the end of a round.
        let (mut i, mut before) = (all.len() - 1, -into);
        // Just as far before the start as a length is long, the contour starts at that length's own start: a dash of none
        // there is a dot at the start.
        while before >= all[i] && i > 0 {
            before -= all[i];
            i -= 1;
        }
        (i, before)
    }
}
