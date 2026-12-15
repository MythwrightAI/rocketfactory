//! A stroke: pointer samples in, dabs out, evenly spaced along the path between them.
//!
//! The contract is Argo's `Stroke` (`argo-raster`'s `brush.rs`), taken as a contract and written here afresh. Input
//! comes as sparse samples at uneven times, so the stroke is rebuilt by laying dabs at even steps along the segments
//! between them. The distance to the next dab carries across segments, or dabs would clump wherever the pen slowed.
//! The step follows each dab's own size, so a stroke thinned by a light touch lays its dabs closer, not dotted.
//! Pressure, tilt and time ramp along a segment rather than jumping at each sample, which a tablet reports far less
//! often than a stroke has dabs. A stroke's first sample lays a dab at once, so a tap marks. Argo's stabiliser, taper,
//! spline through the samples and mirroring are later slices.

use crate::{Brush, Dab, PaintError, Sample};

/// A stroke being drawn: its brush, the last sample, and how far along the path the next dab falls.
#[derive(Clone, Debug)]
pub struct Stroke {
    brush: Brush,
    last: Option<Sample>,
    last_dab: (f32, f32),
    next: f32,
    speed: f32,
    laid: u64,
}

impl Stroke {
    /// The most dabs one sample may lay: past it the sample is refused, before any dab is made.
    pub const MOST_DABS_A_SAMPLE: u64 = 65_536;

    /// A stroke of `brush`, which is checked.
    ///
    /// # Errors
    ///
    /// [`PaintError::Setting`] or [`PaintError::Curve`] for a setting out of its range.
    pub fn new(brush: Brush) -> Result<Self, PaintError> {
        brush.check()?;
        Ok(Self { brush, last: None, last_dab: (0.0, 0.0), next: 0.0, speed: 0.0, laid: 0 })
    }

    /// Its brush.
    #[must_use]
    pub const fn brush(&self) -> &Brush {
        &self.brush
    }

    /// How many dabs it has laid.
    #[must_use]
    pub const fn laid(&self) -> u64 {
        self.laid
    }

    /// The dabs `sample` lays, in order: one at it if it is the stroke's first; otherwise one at each step along the
    /// segment from the sample before, the first where the step carried from the last segment falls. A sample where
    /// the one before was lays none, and only its pressure, tilt and time are taken up.
    ///
    /// # Errors
    ///
    /// [`PaintError::Sample`] for a value out of its range, [`PaintError::BackInTime`] for a time before the last
    /// sample's, and [`PaintError::TooManyDabs`] for one that would lay more than [`Stroke::MOST_DABS_A_SAMPLE`]. A
    /// refused sample changes nothing.
    pub fn push(&mut self, sample: Sample) -> Result<Vec<Dab>, PaintError> {
        sample.check()?;
        let Some(last) = self.last else {
            let dab = self.brush.dab(&sample, 0.0, (0.0, 0.0));
            self.next = self.brush.step(dab.radius());
            self.last = Some(sample);
            self.last_dab = (sample.x, sample.y);
            self.laid += 1;
            return Ok(vec![dab]);
        };
        if sample.time < last.time {
            return Err(PaintError::BackInTime { before: last.time, given: sample.time });
        }
        let (dx, dy) = (sample.x - last.x, sample.y - last.y);
        let length = dx.hypot(dy);
        if length == 0.0 {
            self.last = Some(sample);
            return Ok(Vec::new());
        }
        // The fewest dabs the segment could take is at the brush's smallest step: refuse before laying any.
        let fewest = (f64::from(length) / f64::from(self.brush.step(self.brush.radius))).floor() as u64;
        if fewest > Self::MOST_DABS_A_SAMPLE {
            return Err(PaintError::TooManyDabs { asked: fewest, limit: Self::MOST_DABS_A_SAMPLE });
        }
        let elapsed = sample.time - last.time;
        let speed = if elapsed > 0.0 { (f64::from(length) / elapsed) as f32 } else { self.speed };
        let mut dabs = Vec::new();
        let (mut at, mut from) = (self.next, self.last_dab);
        while at <= length {
            if dabs.len() as u64 >= Self::MOST_DABS_A_SAMPLE {
                let asked = dabs.len() as u64 + 1;
                return Err(PaintError::TooManyDabs { asked, limit: Self::MOST_DABS_A_SAMPLE });
            }
            let between = between(&last, &sample, at / length);
            let dab = self.brush.dab(&between, speed, (between.x - from.0, between.y - from.1));
            from = (between.x, between.y);
            at += self.brush.step(dab.radius());
            dabs.push(dab);
        }
        self.next = at - length;
        self.last_dab = from;
        self.last = Some(sample);
        self.speed = speed;
        self.laid += dabs.len() as u64;
        Ok(dabs)
    }
}

/// The sample `t` of the way from `a` to `b`: every value ramped.
fn between(a: &Sample, b: &Sample, t: f32) -> Sample {
    let mix = |p: f32, q: f32| p + (q - p) * t;
    Sample {
        x: mix(a.x, b.x),
        y: mix(a.y, b.y),
        pressure: mix(a.pressure, b.pressure),
        tilt_x: mix(a.tilt_x, b.tilt_x),
        tilt_y: mix(a.tilt_y, b.tilt_y),
        time: a.time + (b.time - a.time) * f64::from(t),
    }
}
