//! The 16-bit image path of a matrix-shaper transform: curves, matrices and inverse curves, with the curves tabled
//! as [`crate::table16`] tables them.
//!
//! A transform between two matrix-shaper RGB profiles is a pipeline of the input's curves, the matrices between them
//! (joined into one, or kept apart by black point compensation's offset), and the output's inverse curves. Each
//! curve going in is tabled for every word, to the bit of what its stage gives; the matrices run as their stages
//! run, through the same function ([`matrix_stage`]); each inverse curve coming out is tabled over 4,096 intervals,
//! and an interval whose interpolation would stray is left to the curve. A value outside 0 to 1 (a colour out of the
//! output's gamut) is left to the curve too, as the pipeline would compute it.

use super::curve::Curve;
use super::fixed::word;
use super::pipeline::{Pipeline, Stage, matrix_stage};
use crate::table16::{OutputTable, input_table};

/// A matrix stage: its matrix and its offset.
type Matrix = ([[f64; 3]; 3], Option<[f64; 3]>);

/// The tables of a matrix-shaper pipeline, built once.
#[derive(Clone, Debug)]
pub(super) struct MatrixShaper16 {
    /// Each distinct curve going in, tabled; `first[k]` is channel k's.
    tables: Vec<Box<[f32]>>,
    first: [usize; 3],
    matrices: Vec<Matrix>,
    second: [Curve; 3],
    encode: [OutputTable; 3],
}

impl MatrixShaper16 {
    /// The tables, where `pipeline` is three curves, any matrices on three channels, and three inverse curves.
    pub(super) fn of(pipeline: &Pipeline) -> Option<Self> {
        let [Stage::Curves(first), middle @ .., Stage::InverseCurves(second)] = pipeline.stages() else {
            return None;
        };
        let (Ok(first), Ok(second)) =
            (<[Curve; 3]>::try_from(first.as_slice()), <[Curve; 3]>::try_from(second.as_slice()))
        else {
            return None;
        };
        let matrices = middle
            .iter()
            .map(|stage| match stage {
                Stage::Matrix { m, offset } => Some((*m, *offset)),
                _ => None,
            })
            .collect::<Option<Vec<Matrix>>>()?;
        let mut distinct: Vec<Curve> = Vec::with_capacity(3);
        let which = first.map(|curve| {
            distinct.iter().position(|seen| *seen == curve).unwrap_or_else(|| {
                distinct.push(curve);
                distinct.len() - 1
            })
        });
        let tables = distinct.iter().map(|curve| input_table(|v| curve.eval(f64::from(v)) as f32)).collect();
        let encode = second.map(|curve| OutputTable::new(|y| f64::from(inverse(&curve, y)).clamp(0.0, 1.0)));
        Some(Self { tables, first: which, matrices, second, encode })
    }

    /// One colour of words through the tables, to words.
    #[inline]
    pub(super) fn rgb16(&self, rgb: [u16; 3]) -> [u16; 3] {
        let mut v: [f32; 3] = std::array::from_fn(|k| self.tables[self.first[k]][usize::from(rgb[k])]);
        for (m, offset) in &self.matrices {
            v = matrix_stage(m, offset.as_ref(), v);
        }
        std::array::from_fn(|k| {
            let y = v[k];
            match (0.0..=1.0).contains(&y).then(|| self.encode[k].lookup(y)).flatten() {
                Some(w) => (w + 0.5) as u16,
                None => word(f64::from(inverse(&self.second[k], y))),
            }
        })
    }
}

/// The inverse curve at `y`, as its stage hands it on.
fn inverse(curve: &Curve, y: f32) -> f32 {
    curve.eval_inverse(f64::from(y)) as f32
}
