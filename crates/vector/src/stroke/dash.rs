//! A contour cut into dashes.

use super::{Run, Stroke, side};
use crate::{Contour, Curve, PathError, Place};

/// The most dashes one contour is cut into.
const MOST: u64 = 1 << 20;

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
    // An odd number of lengths is taken twice over, so dashes and gaps change places the second time.
    let twice = if stroke.dashes.len().is_multiple_of(2) { 1 } else { 2 };
    let lengths = || stroke.dashes.iter().copied().cycle().take(twice * stroke.dashes.len());
    let round: f64 = lengths().sum();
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

    // Where the first round began: at the contour's start or before it.
    let mut from = -(stroke.dash_offset % round);
    if from > 0.0 {
        from -= round;
    }
    // The dash a closed contour starts in, kept until it is known whether it ends in one.
    let mut first = None;
    for (i, dash) in lengths().cycle().enumerate() {
        let to = from + dash;
        if i % 2 == 0 && to >= 0.0 && from < length && (to > 0.0 || dash == 0.0) {
            let here = (from.max(0.0), to.min(length));
            let last = contour.closed() && here.1 == length;
            match first {
                // One dash is all of it, and has no ends.
                None if contour.closed() && here == (0.0, length) => return each(&run(&[here], true)),
                None if contour.closed() && here.0 == 0.0 => first = Some(here),
                Some(start) if last => return each(&run(&[here, start], false)),
                _ => each(&run(&[here], false))?,
            }
        }
        from = to;
        if from >= length {
            break;
        }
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
