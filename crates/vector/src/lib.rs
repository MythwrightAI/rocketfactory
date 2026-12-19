//! Vector: paths, and what is done with them.
//!
//! Vector 1, the first slice of vector M1 (docs/spec.md, Pieces and sizes; card rocketfactory-62), on the decision
//! 0027:
//!
//! - **A path is a checked, plain value.** [`Path`] is [`Contour`]s of lines, quadratics and cubics in f64, every
//!   number finite and within [`MOST_COORDINATE`] of the origin, so no operation has to ask again.
//! - **Geometry on the curves themselves.** [`Path::bounds`], [`Path::area`], [`Path::winding`], [`Path::nearest`] and
//!   splitting ([`Curve::between`]) do not flatten; what they give is as near as f64 rounds.
//! - **Lines within a tolerance.** [`Path::flatten`] gives polylines no further from the curves than asked, and reads a
//!   curve the same from either end, point for point, so two shapes sharing an edge share its lines.
//! - **Filled into raster's tiles.** [`fill`] lays shapes into a pixel layer in order, [`fill_mask`] makes a path a
//!   layer's mask, each pixel by the exact area the path covers in it under its [`FillRule`], crossings and shared edges
//!   as they are (vector 2, card rocketfactory-63).
//! - **Booleans.** [`combine`] unites two paths, intersects them, takes one from the other or keeps what only one
//!   fills, and [`Path::resolved`] makes one path contours that cross nowhere: solved exactly on a grid of whole numbers,
//!   and answered in the paths' own curves (vector 3, card rocketfactory-64).
//! - **Strokes and offsets.** [`Path::stroked`] is the outline a pen covers, with its joins, caps and dashes, right where
//!   a thick pen folds over a tight bend; [`Path::offset`] grows or shrinks what a path fills (vector 4 and 5, cards
//!   rocketfactory-65 and 66).
//! - **Drawings.** A [`Drawing`] is shapes, each filled, stroked or both, and groups of them, drawn into a layer whole
//!   ([`Drawing::render`]); `rocketfactory-formats` writes one as SVG (vector 6, card rocketfactory-67).
//! - **Length.** [`Contour::measure`] gives a contour's length and the place at any distance along it.
//!
//! Pure Rust, no `unsafe`, and the same numbers on every machine, natively and in WebAssembly: only what IEEE 754
//! fixes to the bit is used (the four operations, square root, comparing and rounding), never the system's sine or cube
//! root. A tool that turns a path takes its [`Affine`] from [`turn`], which keeps to that too.

mod arc;
mod boolean;
mod bounds;
mod contour;
mod coverage;
mod curve;
mod drawing;
mod error;
mod fill;
mod flatten;
mod gradient;
mod measure;
mod nearest;
mod path;
mod point;
mod roots;
mod shapes;
mod stroke;
mod trig;
mod winding;

pub use arc::quarter_cubics;
pub use boolean::{BooleanError, BooleanLimits, Combined, Operation, Precision, combine};
pub use bounds::Bounds;
pub use contour::{Contour, Segment};
pub use curve::Curve;
pub use drawing::{Drawing, Group, Item, MOST_DEPTH, Paint, Shape};
pub use error::{FillError, PathError};
pub use fill::{Fill, coverage, fill, fill_mask};
pub use flatten::{DEFAULT_TOLERANCE, MOST_LINES, Polyline};
pub use gradient::{Gradient, GradientGeometry, Stop};
pub use measure::{Measured, Place};
pub use nearest::Nearest;
pub use path::{Path, PathBuilder};
pub use point::{MOST_COORDINATE, Point};
pub use stroke::{Cap, Join, Stroke};
pub use trig::turn;
pub use winding::FillRule;

/// The transform a path takes ([`Path::transformed`]): raster's own, so one drives a selection and a path alike. Its
/// `rotate` takes its sine from the system; [`turn`] does not.
pub use rocketfactory_raster::Affine;
