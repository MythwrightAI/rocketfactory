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
