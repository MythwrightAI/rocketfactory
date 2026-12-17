//! What the audio engine's numbers are held to as they come in. Past one, a sentence says which ([`AudioError`]).
//!
//! [`AudioError`]: crate::AudioError

/// The lowest sample rate a block or a meter may have.
pub const RATE_MIN: u32 = 8_000;
/// The highest sample rate a block or a meter may have.
pub const RATE_MAX: u32 = 384_000;
/// The most channels a block or a meter may have.
pub const CHANNELS: usize = 8;
/// The most frames one block may hold: 1.4 s at 48,000.
pub const FRAMES: usize = 65_536;
/// The loudest value [`Bins`](crate::Bins) counts, in LUFS: a power of about 1.2e10, so that even `u64::MAX` values at
/// it sum to about 2e29 and no sum leaves `f64`'s range. A meter's samples, held to [`SAMPLE`], read at most about
/// +69 LUFS, which the crate's tests measure.
pub const LOUDNESS: f64 = 100.0;
/// The largest magnitude a sample may have: 256, which is 48 dB over full scale. A sample past it, or not a finite
/// number, is refused before any state takes it in, so no filter ever holds an infinity or a NaN.
pub const SAMPLE: f32 = 256.0;
/// The most bytes of samples the sources kept by one holder ([`Held`](crate::Held)) may take together: 1 GiB, charged
/// before any is kept.
pub const HELD: u64 = 1 << 30;
/// The fastest a source may be read: its read ratio, `abs(speed) × source rate ÷ output rate`, at most 16. The filter
/// widens with the ratio, so this bounds the taps of one output sample.
pub const RATIO: f64 = 16.0;
/// The farthest from a source's first sample a position may stand, either way: 2^53, where every whole number is still
/// a double, and far inside `i64`.
pub const REACH: i64 = 1 << 53;
/// The quietest gain, in decibels.
pub const GAIN_MIN: f64 = -144.0;
/// The loudest gain, in decibels.
pub const GAIN_MAX: f64 = 24.0;
/// The largest end a desk's ramp may run from or to, either way: a gain of +24 dB is a factor of 15.85, and a pan is
/// at most 1. Held so, `to - from` and every value between stay finite.
pub const RAMP: f64 = 16.0;
/// The source samples one window of the resampler holds a channel: 1,024 output samples read at the ratio limit, and
/// the taps of the widest filter beside them.
pub const WINDOW: usize = 1_024 * 16 + 2 * 1_248;
