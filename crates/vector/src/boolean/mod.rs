//! Booleans: two paths united, intersected, one taken from the other, or both but where they meet; and one path made of
//! contours that cross nowhere.
//!
//! The decision on vector's shape says how and why, and each module one step of it: `prepare` makes what the two paths
//! share one, `grid` is the grid and the questions asked exactly on it, `snap` rounds every crossing to it, `wind`
//! carries the windings round each spot, and `trace` joins the edges kept, puts them back on their curves and holds the
//! answer to its law.

mod grid;
mod prepare;
mod snap;
mod trace;
mod tree;
mod wind;

use std::fmt;

use grid::Grid;
use snap::{Line, Tally};
use trace::{Traced, put_on};
use wind::{Ways, Winding, windings};

use crate::flatten::checked;
use crate::{Bounds, DEFAULT_TOLERANCE, FillRule, Path, PathError};

/// What is kept of two paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Operation {
    /// What either fills.
    Union,
    /// What both fill.
    Intersect,
    /// What the first fills and the second does not.
    Subtract,
    /// What one fills and not the other.
    Exclude,
}

impl Operation {
    /// Every operation, in the order a palette shows them.
    pub const ALL: [Self; 4] = [Self::Union, Self::Intersect, Self::Subtract, Self::Exclude];

    /// Whether what the first path fills (`a`) and the second (`b`) is kept.
    #[must_use]
    pub const fn keeps(self, a: bool, b: bool) -> bool {
        match self {
            Self::Union => a || b,
            Self::Intersect => a && b,
            Self::Subtract => a && !b,
            Self::Exclude => a != b,
        }
    }
}

/// How much one boolean may take, counted as it goes: the first two hold its memory, the third its work. Edges may cross
/// as the square of their number, so none of these follows from the paths' size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BooleanLimits {
    /// Lines both paths flatten to.
    pub lines: u64,
    /// Places where two lines cross.
    pub crossings: u64,
    /// Boxes looked at to find them.
    pub tests: u64,
}

impl BooleanLimits {
    /// A million lines, a million crossings (measured to hold 1.0 GB with both at once) and 2^30 boxes looked at.
    pub const DEFAULT: Self = Self { lines: 1 << 20, crossings: 1 << 20, tests: 1 << 30 };
}

/// How a boolean is worked out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Precision {
    /// How far the paths may be strayed from in deciding what crosses what, in their units. The answer's curves are the
    /// paths' own whatever it is.
    pub tolerance: f64,
    /// What it may take.
    pub limits: BooleanLimits,
}

impl Default for Precision {
    fn default() -> Self {
        Self { tolerance: DEFAULT_TOLERANCE, limits: BooleanLimits::DEFAULT }
    }
}

/// The answer of a boolean.
#[derive(Clone, Debug, PartialEq)]
pub struct Combined {
    /// What is kept: closed contours that cross neither themselves nor each other, the outer ones clockwise on a screen
    /// and the holes the other way, so either rule fills it alike. Its curves are those of the paths, cut.
    pub path: Path,
    /// The step of the grid it was worked out on, a power of two: what is thinner than a few of these may be gone.
    pub step: f64,
    /// How many of its curves are lines instead, no further from them than the tolerance, because as curves they would
    /// have crossed one another.
    pub flattened: usize,
}

/// What `operation` keeps of what `a` and `b` fill, each by `rule`.
///
/// # Errors
///
/// [`BooleanError::Path`] for a tolerance that is not a finite number above 0, and for paths that reach to
/// [`MOST_COORDINATE`](crate::MOST_COORDINATE) itself, where a corner of the answer may come to lie a rounding past it;
/// and [`BooleanError::TooMany`] past one of the limits.
pub fn combine(
    a: &Path,
    b: &Path,
    rule: FillRule,
    operation: Operation,
    precision: &Precision,
) -> Result<Combined, BooleanError> {
    solve(&[a, b], precision, |[a, b]| operation.keeps(rule.fills(a), rule.fills(b)))
}

impl Path {
    /// What the path fills by `rule`, as contours that cross neither themselves nor each other and that either rule
    /// fills alike.
    ///
    /// # Errors
    ///
    /// As for [`combine`].
    pub fn resolved(&self, rule: FillRule, precision: &Precision) -> Result<Combined, BooleanError> {
        solve(&[self], precision, |[a, _]| rule.fills(a))
    }
}

/// How near, in steps of the grid, an end is to a curve it is on, and two curves are to being one: a quarter of a thousandth of a unit at
/// the default tolerance, so that what a file of four decimals rounded apart is together again.
const NEAR: f64 = 4.0;

fn solve(paths: &[&Path], precision: &Precision, filled: impl Fn(Winding) -> bool) -> Result<Combined, BooleanError> {
    let Precision { tolerance, limits } = *precision;
    checked(tolerance).map_err(BooleanError::Path)?;
    // A path's control points are within the box the grid is made for, and so is all that is made of it.
    let hulls = paths.iter().flat_map(|path| path.contours()).flat_map(crate::Contour::outline).map(|c| c.hull());
    let Some(bounds) = hulls.reduce(Bounds::union) else {
        return Ok(Combined { path: Path::default(), step: 0.0, flattened: 0 });
    };
    let grid = Grid::new(bounds, tolerance);

    let asked = Tally::new("comparisons of two edges", limits.tests);
    // Before anything is made of them, and again once they are split where they meet.
    let counted = |lines: u64| {
        if lines > limits.lines { Err(BooleanError::TooMany { what: "lines", most: limits.lines }) } else { Ok(lines) }
    };
    let outlines = paths.iter().flat_map(|path| path.contours()).flat_map(crate::Contour::outline);
    counted(outlines.map(|curve| curve.pieces(tolerance)).fold(0, u64::saturating_add))?;
    let (curves, stretches) = prepare::prepare(paths, NEAR * grid.step, limits.lines, &asked)?;
    let count = counted(stretches.iter().map(|s| s.curve.pieces(tolerance)).fold(0, u64::saturating_add))?;
    let mut lines = Vec::with_capacity(count as usize);
    for stretch in &stretches {
        put_on(&grid, &stretch.curve, tolerance, stretch.t, |from, to, t| {
            lines.push(Line { from, to, origin: stretch.origin, t, operand: stretch.operand });
        });
    }
    drop(stretches);

    let map = snap::round(&lines, &limits, &asked)?;
    drop(lines);
    let ways = Ways::new(&map);
    let sides = windings(&map, &ways, &asked)?;
    let keep: Vec<i8> = sides.iter().map(|&[right, left]| i8::from(filled(right)) - i8::from(filled(left))).collect();
    let mut traced = Traced::new(&map, &ways, &keep, &curves, grid, tolerance, limits.lines);
    let flattened = traced.hold(&limits, &asked)?;
    Ok(Combined { path: traced.path()?, step: grid.step, flattened })
}

/// Why a boolean was refused. Its [`Display`](fmt::Display) is one sentence, for a person.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BooleanError {
    /// The tolerance, or a path.
    Path(PathError),
    /// It would take more than its limits allow.
    TooMany {
        /// Of what, as a person says it.
        what: &'static str,
        /// The most.
        most: u64,
    },
}

impl fmt::Display for BooleanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(why) => write!(f, "{why}"),
            Self::TooMany { what, most } => write!(
                f,
                "The paths were not combined: it would take more than {most} {what}. Combine fewer of them at once, or \
                 give a larger tolerance."
            ),
        }
    }
}

impl std::error::Error for BooleanError {}
