//! A colour pipeline: the stages a transform runs a pixel through, from one profile's device values to another's.
//!
//! The shape is Little CMS's: each stage computes in `f64` and hands on `f32`, the connection space is carried
//! encoded (XYZ divided by 1 + 32767/32768, Lab as ICC v4 maps it onto 0 to 1), and two matrices next to each other
//! are joined into one, and dropped where the product is the identity, before anything runs. Keeping its shape keeps
//! its numbers, and its numbers are what Argo's fixtures hold. Little CMS is MIT licensed; its notice is in this
//! crate's `LICENSE-LITTLE-CMS`.

use std::sync::Arc;

use super::clut::{Clut16, Interpolation};
use super::curve::Curve;
use crate::lab::{ICC_D50, Lab};

/// The largest XYZ the encoded connection space holds, 1 + 32767/32768: XYZ is carried divided by it.
pub(crate) const MAX_ENCODEABLE_XYZ: f64 = 1.0 + 32767.0 / 32768.0;

/// The channels a stage may carry.
pub(crate) const MAX_CHANNELS: usize = 4;

/// One stage of a pipeline.
#[derive(Clone, Debug)]
pub(crate) enum Stage {
    /// A curve on each channel.
    Curves(Vec<Curve>),
    /// The inverse of a curve on each channel.
    InverseCurves(Vec<Curve>),
    /// `m · x + offset`, on three channels.
    Matrix { m: [[f64; 3]; 3], offset: Option<[f64; 3]> },
    /// A 16-bit table.
    Clut(Arc<Clut16>, Interpolation),
    /// Encoded XYZ to encoded Lab, on the D50 white.
    XyzToLab,
    /// Encoded Lab to encoded XYZ, on the D50 white.
    LabToXyz,
}

impl Stage {
    fn eval(&self, input: &[f32; MAX_CHANNELS], output: &mut [f32; MAX_CHANNELS]) {
        match self {
            Self::Curves(curves) => {
                for (k, curve) in curves.iter().enumerate() {
                    output[k] = curve.eval(f64::from(input[k])) as f32;
                }
            }
            Self::InverseCurves(curves) => {
                for (k, curve) in curves.iter().enumerate() {
                    output[k] = curve.eval_inverse(f64::from(input[k])) as f32;
                }
            }
            Self::Matrix { m, offset } => {
                let [x, y, z] = matrix_stage(m, offset.as_ref(), [input[0], input[1], input[2]]);
                output[..3].copy_from_slice(&[x, y, z]);
            }
            Self::Clut(table, interpolation) => {
                table.eval_float(*interpolation, &input[..table.inputs()], &mut output[..table.outputs()]);
            }
            Self::XyzToLab => {
                let xyz = [input[0], input[1], input[2]].map(|v| f64::from(v) * MAX_ENCODEABLE_XYZ);
                *output = encode_lab(lab_of_xyz(xyz));
            }
            Self::LabToXyz => {
                let xyz = xyz_of_lab(decode_lab(input));
                for k in 0..3 {
                    output[k] = (xyz[k] / MAX_ENCODEABLE_XYZ) as f32;
                }
            }
        }
    }
}

/// A matrix stage on three channels: each output summed in `f64` from the first input on, the offset added last,
/// handed on as `f32`. The one place this arithmetic is written, so a tabled path computes it to the bit.
#[inline]
pub(crate) fn matrix_stage(m: &[[f64; 3]; 3], offset: Option<&[f64; 3]>, input: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| {
        let mut sum = 0.0;
        for (j, c) in m[i].iter().enumerate() {
            sum += f64::from(input[j]) * c;
        }
        if let Some(offset) = offset {
            sum += offset[i];
        }
        sum as f32
    })
}

/// Lab as ICC v4 encodes it onto 0 to 1: L over 0 to 100, a and b over -128 to 127.
pub(crate) fn encode_lab(lab: Lab) -> [f32; MAX_CHANNELS] {
    [(lab.l / 100.0) as f32, ((lab.a + 128.0) / 255.0) as f32, ((lab.b + 128.0) / 255.0) as f32, 0.0]
}

/// The inverse of [`encode_lab`].
pub(crate) fn decode_lab(v: &[f32]) -> Lab {
    Lab::new(f64::from(v[0]) * 100.0, f64::from(v[1]) * 255.0 - 128.0, f64::from(v[2]) * 255.0 - 128.0)
}

/// XYZ to Lab on D50, as Little CMS's `cmsXYZ2Lab` does it.
pub(crate) fn lab_of_xyz(xyz: [f64; 3]) -> Lab {
    Lab::from_xyz(xyz, ICC_D50)
}

/// Lab on D50 to XYZ (`cmsLab2XYZ`).
pub(crate) fn xyz_of_lab(lab: Lab) -> [f64; 3] {
    let f_inverse = |t: f64| if t <= 24.0 / 116.0 { 108.0 / 841.0 * (t - 16.0 / 116.0) } else { t * t * t };
    let fy = (lab.l + 16.0) / 116.0;
    let fx = fy + 0.002 * lab.a;
    let fz = fy - 0.005 * lab.b;
    [f_inverse(fx) * ICC_D50[0], f_inverse(fy) * ICC_D50[1], f_inverse(fz) * ICC_D50[2]]
}

/// A pipeline of stages, `inputs` channels in.
#[derive(Clone, Debug)]
pub(crate) struct Pipeline {
    inputs: usize,
    stages: Vec<Stage>,
}

impl Pipeline {
    /// An empty pipeline on `inputs` channels: the identity.
    pub(crate) const fn new(inputs: usize) -> Self {
        Self { inputs, stages: Vec::new() }
    }

    /// Its stages.
    pub(crate) fn stages(&self) -> &[Stage] {
        &self.stages
    }

    /// `stage`, appended.
    pub(crate) fn push(&mut self, stage: Stage) {
        self.stages.push(stage);
    }

    /// `other`'s stages, appended.
    pub(crate) fn extend(&mut self, other: Self) {
        self.stages.extend(other.stages);
    }

    /// Join every pair of matrices without offsets into one, and drop a product that is the identity, as Little CMS
    /// does before a pipeline runs (`_MultiplyMatrix`).
    pub(crate) fn optimise(&mut self) {
        let mut i = 0;
        while i + 1 < self.stages.len() {
            if let (Stage::Matrix { m: first, offset: None }, Stage::Matrix { m: second, offset: None }) =
                (&self.stages[i], &self.stages[i + 1])
            {
                let product = multiply(second, first);
                self.stages.drain(i..i + 2);
                if !is_identity(&product) {
                    self.stages.insert(i, Stage::Matrix { m: product, offset: None });
                }
                i = i.saturating_sub(1);
            } else {
                i += 1;
            }
        }
    }

    /// The pipeline at `input`; the outputs are in the first [`Pipeline::outputs`] channels.
    pub(crate) fn eval(&self, input: &[f32]) -> [f32; MAX_CHANNELS] {
        let mut a = [0.0f32; MAX_CHANNELS];
        a[..self.inputs].copy_from_slice(&input[..self.inputs]);
        let mut b = [0.0f32; MAX_CHANNELS];
        for stage in &self.stages {
            stage.eval(&a, &mut b);
            a = b;
        }
        a
    }
}

/// `a · b`.
pub(crate) fn multiply(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    out
}

/// Whether `m` is within 1/65535 of the identity everywhere (`_cmsMAT3isIdentity`).
fn is_identity(m: &[[f64; 3]; 3]) -> bool {
    (0..3).all(|i| (0..3).all(|j| (m[i][j] - if i == j { 1.0 } else { 0.0 }).abs() < 1.0 / 65535.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lab_and_xyz_round_trip_through_their_encodings() {
        for xyz in [[0.9642, 1.0, 0.8249], [0.2, 0.3, 0.1], [0.001, 0.002, 0.0005], [0.0, 0.0, 0.0]] {
            let encoded = xyz.map(|v| (v / MAX_ENCODEABLE_XYZ) as f32);
            let mut p = Pipeline::new(3);
            p.push(Stage::XyzToLab);
            p.push(Stage::LabToXyz);
            let back = p.eval(&encoded);
            for k in 0..3 {
                assert!((f64::from(back[k]) * MAX_ENCODEABLE_XYZ - xyz[k]).abs() < 1e-6, "{xyz:?} {back:?}");
            }
        }
    }

    #[test]
    fn matrices_are_joined_and_an_identity_product_is_dropped() {
        let m = [[2.0, 0.0, 0.0], [0.0, 4.0, 0.0], [0.0, 0.0, 8.0]];
        let inverse = [[0.5, 0.0, 0.0], [0.0, 0.25, 0.0], [0.0, 0.0, 0.125]];
        let mut p = Pipeline::new(3);
        p.push(Stage::Matrix { m, offset: None });
        p.push(Stage::Matrix { m: inverse, offset: None });
        p.optimise();
        assert!(p.stages.is_empty());
        let mut q = Pipeline::new(3);
        q.push(Stage::Matrix { m, offset: None });
        q.push(Stage::Matrix { m, offset: None });
        q.push(Stage::Matrix { m: inverse, offset: Some([0.5, 0.0, 0.0]) });
        q.optimise();
        assert_eq!(q.stages.len(), 2);
        assert_eq!(q.eval(&[1.0, 1.0, 1.0])[..3], [2.5, 4.0, 8.0]);
    }
}
