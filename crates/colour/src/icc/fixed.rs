//! The number encodings of an ICC profile and of a 16-bit colour pipeline.
//!
//! A profile stores its numbers in fixed point (s15.16, u16.16), and a 16-bit pipeline carries colour as words of
//! 0 to 65535. Every rounding here is the one Little CMS makes (`_cmsDoubleTo15Fixed16`, `_cmsQuickSaturateWord`,
//! `FROM_16_TO_8`), so that this crate's numbers land where Argo's fixtures, made by Little CMS 2.19, landed. Little
//! CMS is MIT licensed; its notice is in this crate's `LICENSE-LITTLE-CMS`.

/// A value as an ICC `s15Fixed16Number` stores it: the nearest multiple of 1/65536, halves rounded up.
#[must_use]
pub(crate) fn s15_fixed16(value: f64) -> i32 {
    (value * 65536.0 + 0.5).floor() as i32
}

/// Whether `value` rounds to an `s15Fixed16Number` at all: finite, and within -32768 to just under 32768. Outside,
/// [`s15_fixed16`] would saturate and write a number that is not the value.
#[must_use]
pub(crate) fn fits_s15_fixed16(value: f64) -> bool {
    let fixed = (value * 65536.0 + 0.5).floor();
    fixed.is_finite() && fixed >= f64::from(i32::MIN) && fixed <= f64::from(i32::MAX)
}

/// The value an `s15Fixed16Number` holds.
#[must_use]
pub(crate) fn from_s15_fixed16(fixed: i32) -> f64 {
    f64::from(fixed) / 65536.0
}

/// `value` rounded to s15.16 and read back: what a reader of the profile sees.
#[must_use]
pub(crate) fn quantise_s15_fixed16(value: f64) -> f64 {
    from_s15_fixed16(s15_fixed16(value))
}

/// A value as an ICC `u16Fixed16Number` stores it.
#[must_use]
pub(crate) fn u16_fixed16(value: f64) -> u32 {
    (value * 65536.0 + 0.5).floor() as u32
}

/// Little CMS's `_cmsQuickFloor`: the value rounded to the nearest 1/65536 (halves to even), then floored. It is
/// `floor` except within 2⁻¹⁷ below an integer, where it gives that integer.
fn quick_floor(value: f64) -> i64 {
    ((value * 65536.0).round_ties_even() as i64) >> 16
}

/// A value of 0 to 1 as a 16-bit word, as Little CMS saturates it (`_cmsQuickSaturateWord`): rounded half up, held
/// to 0 to 65535, NaN to 0.
#[must_use]
pub(crate) fn word(unit: f64) -> u16 {
    let d = unit * 65535.0 + 0.5;
    if d.is_nan() || d <= 0.0 {
        0
    } else if d >= 65535.0 {
        u16::MAX
    } else {
        (quick_floor(d - 32767.0) + 32767) as u16
    }
}

/// A 16-bit word as 0 to 1, in `f32` as a pipeline carries it.
#[must_use]
pub(crate) fn unit_of_word(word: u16) -> f32 {
    f32::from(word) / 65535.0
}

/// A 16-bit word as a byte, rounded (Little CMS's `FROM_16_TO_8`).
#[must_use]
pub(crate) const fn byte_of_word(word: u16) -> u8 {
    ((word as u32 * 65281 + 8_388_608) >> 24) as u8
}

/// A byte as a 16-bit word (`FROM_8_TO_16`): 255 is 65535.
#[must_use]
pub(crate) const fn word_of_byte(byte: u8) -> u16 {
    byte as u16 * 257
}

/// A value of 0 to 1 as a byte, through a 16-bit word, as Little CMS packs a float pipeline into bytes.
#[must_use]
pub(crate) fn byte(unit: f64) -> u8 {
    byte_of_word(word(unit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_point_rounds_to_the_nearest_step_with_halves_up() {
        assert_eq!(s15_fixed16(1.0), 65536);
        assert_eq!(s15_fixed16(0.9642), 0xf6d6);
        assert_eq!(s15_fixed16(0.8249), 0xd32d);
        assert_eq!(s15_fixed16(-0.5 / 65536.0), 0);
        assert_eq!(s15_fixed16(-1.5 / 65536.0), -1);
        assert_eq!(u16_fixed16(0.64), 0xa3d7);
        assert_eq!(quantise_s15_fixed16(2.2), 144_179.0 / 65536.0);
        assert!(fits_s15_fixed16(-32768.0) && fits_s15_fixed16(32767.0 + 65535.0 / 65536.0));
        assert!(!fits_s15_fixed16(32768.0) && !fits_s15_fixed16(-32768.0 - 1.0 / 65536.0));
        assert!(!fits_s15_fixed16(f64::NAN) && !fits_s15_fixed16(f64::INFINITY));
    }

    #[test]
    fn words_saturate_and_round_as_little_cms_does() {
        assert_eq!(word(0.0), 0);
        assert_eq!(word(-3.0), 0);
        assert_eq!(word(f64::NAN), 0);
        assert_eq!(word(1.0), 65535);
        assert_eq!(word(7.0), 65535);
        assert_eq!(word(0.5), 32768);
        assert_eq!(word(100.0 / 65535.0), 100);
        // Just under a half rounds down, as it should; within 2⁻¹⁷ of it, Little CMS's quick floor rounds up.
        assert_eq!(word(100.49 / 65535.0), 100);
        assert_eq!(word(100.499_999 / 65535.0), 101);
        for b in 0..=255u8 {
            assert_eq!(byte_of_word(word_of_byte(b)), b);
            assert_eq!(byte(f64::from(b) / 255.0), b);
        }
        assert_eq!(byte_of_word(128), 0);
        assert_eq!(byte_of_word(129), 1);
    }
}
