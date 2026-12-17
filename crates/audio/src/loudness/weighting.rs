//! The K-weighting of ITU-R BS.1770-4: a high shelf, then a high-pass, each a biquad in `f64`; and the weight of
//! each channel in the sum.

use crate::math::{pow10, powf, sin_pi, tan_pi};
use crate::{AudioError, limits};

/// A channel of a layout, by where it stands, for its weight in the sum (BS.1770-4, by azimuth: 1.41 from 60° to
/// 120° either side, and none for the low-frequency channel).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    /// The one channel of mono sound.
    Mono,
    /// Front left.
    Left,
    /// Front right.
    Right,
    /// Front centre.
    Centre,
    /// The low-frequency channel, left out of loudness.
    Lfe,
    /// Left surround, at about 110°.
    LeftSurround,
    /// Right surround.
    RightSurround,
    /// Left back, at about 150°.
    LeftBack,
    /// Right back.
    RightBack,
}

impl Channel {
    /// Its weight in the sum of channels' powers.
    #[must_use]
    pub const fn weight(self) -> f64 {
        match self {
            Self::Lfe => 0.0,
            Self::LeftSurround | Self::RightSurround => 1.41,
            _ => 1.0,
        }
    }

    /// What a person calls it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Mono => "mono",
            Self::Left => "left",
            Self::Right => "right",
            Self::Centre => "centre",
            Self::Lfe => "low-frequency",
            Self::LeftSurround => "left surround",
            Self::RightSurround => "right surround",
            Self::LeftBack => "left back",
            Self::RightBack => "right back",
        }
    }
}

/// A biquad's coefficients, `a0` taken as one: `y = b0 x + b1 x1 + b2 x2 - a1 y1 - a2 y2`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Biquad {
    /// The feed-forward coefficients.
    pub b: [f64; 3],
    /// The feedback coefficients `a1` and `a2`.
    pub a: [f64; 2],
}

impl Biquad {
    /// Its power gain at `hz`, for a sample rate `rate`: `|H(e^jω)|²`, worked out from the coefficients in terms of
    /// `φ = sin²(ω/2)`, which keeps its digits where a pole is near one and the frequency low.
    #[must_use]
    pub fn power_gain(&self, hz: f64, rate: f64) -> f64 {
        let s = sin_pi(hz / rate);
        let phi = s * s;
        let [b0, b1, b2] = self.b;
        let [a1, a2] = self.a;
        let part = |c0: f64, c1: f64, c2: f64| {
            let sum = c0 + c1 + c2;
            sum * sum - 4.0 * (c0 * c1 + 4.0 * c0 * c2 + c1 * c2) * phi + 16.0 * c0 * c2 * phi * phi
        };
        part(b0, b1, b2) / part(1.0, a1, a2)
    }
}

/// The high-pass's corner and Q.
const HIGH_PASS: (f64, f64) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);

/// The high-pass's `a0` at a rate: `1 + K/Q + K²`, `K = tan(π f0 / rate)`.
fn high_pass_a0(rate: f64) -> f64 {
    let k = tan_pi(HIGH_PASS.0 / rate);
    1.0 + k / HIGH_PASS.1 + k * k
}

/// The K-weighting at one sample rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KWeighting {
    /// The first stage: a high shelf of about +4 dB above 1.5 kHz, for the head.
    pub shelf: Biquad,
    /// The second: a high-pass at about 38 Hz (the RLB curve).
    pub high_pass: Biquad,
}

/// The recommendation's own coefficients at 48,000 samples a second (BS.1770-4, Tables 1 and 2), as written there.
pub const PUBLISHED_48K: KWeighting = KWeighting {
    shelf: Biquad {
        b: [1.535_124_859_586_97, -2.691_696_189_406_38, 1.198_392_810_852_85],
        a: [-1.690_659_293_182_41, 0.732_480_774_215_85],
    },
    high_pass: Biquad { b: [1.0, -2.0, 1.0], a: [-1.990_047_454_833_98, 0.990_072_250_366_21] },
};

impl KWeighting {
    /// The K-weighting at `rate`: the published coefficients at 48,000, and at any other rate the same two analog
    /// filters carried over by the bilinear transform ([`KWeighting::derived`]).
    ///
    /// # Errors
    ///
    /// [`AudioError::MeterRate`] for a rate outside [`limits::RATE_MIN`] to [`limits::RATE_MAX`].
    pub fn at(rate: u32) -> Result<Self, AudioError> {
        if !(limits::RATE_MIN..=limits::RATE_MAX).contains(&rate) {
            return Err(AudioError::MeterRate(rate));
        }
        Ok(if rate == 48_000 { PUBLISHED_48K } else { Self::derived(rate) })
    }

    /// The two filters made for `rate` from their analog forms: a shelf at 1,681.97 Hz of 3.9998 dB and Q 0.70718,
    /// and a high-pass at 38.135 Hz of Q 0.50033, each prewarped, the constants that give the published table at
    /// 48,000 (**from memory**, and held by the tests to the table's response). The high-pass's numerator is scaled so
    /// that its passband is the table's at every rate. At 48,000 these agree with the table to within the tests'
    /// bound, not to its last digit.
    #[must_use]
    pub fn derived(rate: u32) -> Self {
        let rate = f64::from(rate);
        // The shelf.
        let (f0, gain_db, q) = (1_681.974_450_955_533, 3.999_843_853_973_347, 0.707_175_236_955_419_6);
        let k = tan_pi(f0 / rate);
        let vh = pow10(gain_db / 20.0);
        let vb = powf(vh, 0.499_666_774_154_541_6);
        let a0 = 1.0 + k / q + k * k;
        let shelf = Biquad {
            b: [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        };
        // The high-pass. The table's numerator is [1, -2, 1], which leaves its passband `a0` above one: 0.04 dB at
        // 48,000, and more at lower rates. So the numerator is scaled to give every rate the passband 48,000 has.
        let a0 = high_pass_a0(rate);
        let k = tan_pi(HIGH_PASS.0 / rate);
        let (q, scale) = (HIGH_PASS.1, high_pass_a0(48_000.0) / a0);
        let high_pass =
            Biquad { b: [scale, -2.0 * scale, scale], a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0] };
        Self { shelf, high_pass }
    }

    /// The power gain of both stages at `hz`.
    #[must_use]
    pub fn power_gain(&self, hz: f64, rate: f64) -> f64 {
        self.shelf.power_gain(hz, rate) * self.high_pass.power_gain(hz, rate)
    }
}

/// One channel's two stages as they run: the last two inputs and outputs of each.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct State([[f64; 4]; 2]);

impl State {
    /// One sample through both stages.
    pub(crate) fn run(&mut self, weighting: &KWeighting, x: f64) -> f64 {
        let mut value = x;
        for (stage, filter) in self.0.iter_mut().zip([&weighting.shelf, &weighting.high_pass]) {
            let [x1, x2, y1, y2] = *stage;
            let y = filter.b[0] * value + filter.b[1] * x1 + filter.b[2] * x2 - filter.a[0] * y1 - filter.a[1] * y2;
            *stage = [value, x1, y, y1];
            value = y;
        }
        value
    }

    /// Sets to zero what is below 1e-30 in magnitude, so that silence never runs on into subnormal numbers.
    pub(crate) fn settle(&mut self) {
        for value in self.0.iter_mut().flatten() {
            if value.abs() < 1e-30 {
                *value = 0.0;
            }
        }
    }
}
