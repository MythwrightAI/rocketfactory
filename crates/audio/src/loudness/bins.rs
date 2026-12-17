//! Loudness values counted in bins of 0.01 LU, each keeping its count and the sum of its values' powers, so that a
//! programme of any length takes the same memory.
//!
//! The bins start exactly at -70 LUFS, the absolute gate, so the gate and the bins decide alike. Above +10 LUFS one
//! open bin keeps the rest. A relative gate falls inside one bin, whose values may stand on either side of it; so
//! what depends on it is given as two figures between which the answer lies ([`Integrated`], [`Range`]).

use crate::math::{log10, pow10};
use crate::{AudioError, limits};

/// Bins from -70 to +10 LUFS, 0.01 LU each, and one open above.
const BINS: usize = 8_000;
const FLOOR: f64 = -70.0;
const PER_LU: f64 = 100.0;

/// A power as loudness: `-0.691 + 10 log10(power)`.
pub(crate) fn loudness(power: f64) -> f64 {
    -0.691 + 10.0 * log10(power)
}

/// Integrated loudness, worked out from bins. The relative gate falls in one of them, and the blocks of that one may
/// stand on either side of it; BS.1770-4 counts the blocks strictly above the gate (as it is recalled; its text was
/// not to hand when this was written). The true figure lies between the two given.
///
/// The two may be far apart: they are the mean with the gate bin's blocks and without them, and those blocks lie
/// about 10 LU under the mean, so how far apart depends on how many there are. What is a bin wide is only where the
/// gate stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Integrated {
    /// With every block of the gate's bin counted, those at or below the gate among them.
    pub lufs: f64,
    /// With the gate's bin left out. Equal to `lufs` where the gate falls below the bins, so that no bin holds it.
    /// `None` where no block stands above the gate's bin: past a mean of +20 LUFS, where the gate falls in the open
    /// bin above +10, there is then no figure to bracket with.
    pub without: Option<f64>,
}

/// The loudness range (EBU Tech 3342), worked out from bins: the 95th percentile less the 10th, of the short-term
/// values above the relative gate.
///
/// Which of the gate bin's values stand above the gate is not known, and both percentiles move with how many do. Each
/// percentile is bounded alone, at none of them and at all of them (a percentile never rises as more of the lowest
/// values are taken in), and the bounds subtracted crosswise. So the true range lies from `low` to `high`, each good to
/// 0.02 LU, since each percentile is read as the mean loudness of its bin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    /// The least the range can be: the 95th percentile with all of the gate's bin taken in, less the 10th with none
    /// of it, and never below nothing.
    pub low: f64,
    /// The most: the 95th with none of the gate's bin, less the 10th with all of it.
    pub high: f64,
    /// Whether a percentile was read in the open bin above +10 LUFS, where a bin's mean says little of a value in it:
    /// the bracket does not hold then.
    pub open: bool,
}

/// Loudness values, each with its power, counted in bins of 0.01 LU above -70 LUFS and one open bin above +10.
#[derive(Clone, Debug, PartialEq)]
pub struct Bins {
    count: Vec<u64>,
    power: Vec<f64>,
}

impl Default for Bins {
    fn default() -> Self {
        Self::new()
    }
}

impl Bins {
    /// No values.
    #[must_use]
    pub fn new() -> Self {
        Self { count: vec![0; BINS + 1], power: vec![0.0; BINS + 1] }
    }

    /// The bin of a loudness above the floor: `⌊(l + 70) × 100⌋`, the top one open.
    fn bin(value: f64) -> usize {
        let index = ((value - FLOOR) * PER_LU).floor();
        if index >= BINS as f64 { BINS } else { index as usize }
    }

    /// The power of the loudest value counted, [`limits::LOUDNESS`]: `10^((820 + 0.691)/10)`, about 1.2e82.
    #[must_use]
    pub fn cap() -> f64 {
        pow10((limits::LOUDNESS + 0.691) / 10.0)
    }

    /// Counts a value of mean-square power `power` (its loudness is `-0.691 + 10 log10(power)`), if it is above the
    /// absolute gate of -70 LUFS. Silence, a power of nothing, is below it.
    ///
    /// # Errors
    ///
    /// [`AudioError::BinPower`] for a power that is not a finite number, is below nothing, or is past
    /// [`Bins::cap`]. Nothing is counted then.
    pub fn add(&mut self, power: f64) -> Result<(), AudioError> {
        if !power.is_finite() || power < 0.0 || power > Self::cap() {
            return Err(AudioError::BinPower(power));
        }
        let value = loudness(power);
        if value > FLOOR {
            let bin = Self::bin(value);
            self.count[bin] += 1;
            self.power[bin] += power;
        }
        Ok(())
    }

    /// How many values are in the open bin above +10 LUFS.
    #[must_use]
    pub fn above(&self) -> u64 {
        self.count[BINS]
    }

    /// The mean power of the values in bins from `from` up.
    fn mean_from(&self, from: usize) -> Option<f64> {
        let (mut count, mut power) = (0u64, 0.0);
        for bin in from..=BINS {
            count += self.count[bin];
            power += self.power[bin];
        }
        (count > 0).then(|| power / count as f64)
    }

    /// The bin a relative gate `below` LU under the mean of every value falls in, and whether it falls in one at all:
    /// `(0, false)` where it is at or below the floor, since then every value is above it.
    fn gate(&self, below: f64) -> Option<(usize, bool)> {
        let gate = loudness(self.mean_from(0)?) - below;
        if gate <= FLOOR {
            return Some((0, false));
        }
        Some((Self::bin(gate), true))
    }

    /// The integrated loudness of the values counted, gated `below` LU under their mean (10 for programme loudness):
    /// `None` with no value above -70 LUFS.
    #[must_use]
    pub fn integrated(&self, below: f64) -> Option<Integrated> {
        let (bin, inside) = self.gate(below)?;
        let lufs = loudness(self.mean_from(bin)?);
        let without = if inside { self.mean_from(bin + 1).map(loudness) } else { Some(lufs) };
        Some(Integrated { lufs, without })
    }

    /// The loudness range of the values counted, gated `below` LU under their mean (20 for Tech 3342): `None` with no
    /// value above -70 LUFS, or where the gate falls in the open bin (a mean past +30 LUFS), so that no value is
    /// known to stand above it.
    #[must_use]
    pub fn range(&self, below: f64) -> Option<Range> {
        let (bin, inside) = self.gate(below)?;
        // `k` values in the gate's bin, `n0` above it. With the gate below the floor, every value is above it.
        let (gate_bin, above) = if inside { (Some(bin), bin + 1) } else { (None, 0) };
        if gate_bin == Some(BINS) {
            return None;
        }
        let k = gate_bin.map_or(0, |bin| self.count[bin]);
        let n0: u64 = self.count[above..].iter().sum();
        if n0 == 0 {
            return None;
        }
        let mut open = false;
        // The percentile `share` with `j` of the gate bin's values taken in, as the lowest.
        let mut at = |j: u64, share: f64| -> f64 {
            let n = n0 + j;
            let rank = ((n - 1) as f64 * share + 0.5).floor() as u64;
            if rank < j {
                // `j > 0`, so the gate's bin is there.
                return self.mean_of(gate_bin.unwrap_or(0));
            }
            let (value, in_open) = self.at_rank(rank - j, above);
            open |= in_open;
            value
        };
        let low = (at(k, 0.95) - at(0, 0.10)).max(0.0);
        let high = at(0, 0.95) - at(k, 0.10);
        Some(Range { low, high, open })
    }

    /// The mean loudness of the values in `bin`.
    fn mean_of(&self, bin: usize) -> f64 {
        loudness(self.power[bin] / self.count[bin].max(1) as f64)
    }

    /// The mean loudness of the bin holding the value of rank `rank` (from nothing, in order) among those from `from`
    /// up, and whether that is the open bin.
    fn at_rank(&self, rank: u64, from: usize) -> (f64, bool) {
        let mut seen = 0;
        for bin in from..=BINS {
            seen += self.count[bin];
            if seen > rank {
                return (self.mean_of(bin), bin == BINS);
            }
        }
        (self.mean_of(BINS), true)
    }
}
