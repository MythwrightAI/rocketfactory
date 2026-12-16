//! The engine's own arithmetic, against the standard library and at its edges.

use rocketfactory_audio::math::{bessel_i0, cos_pi, db_to_gain, exp2, log2, log10, pow10, sin_pi, sinc, tan_pi};

/// How many units in the last place `a` is from `b`.
fn ulps(a: f64, b: f64) -> f64 {
    if a == b {
        return 0.0;
    }
    let unit = f64::from_bits(b.abs().to_bits() + 1) - b.abs();
    (a - b).abs() / unit
}

/// Inputs from `low` to `high`, `n` of them, and a few that are not round.
fn grid(low: f64, high: f64, n: usize) -> impl Iterator<Item = f64> {
    (0..=n).map(move |i| low + (high - low) * (i as f64 / n as f64) * (1.0 + 1e-9 * (i % 7) as f64))
}

#[test]
fn exp2_and_pow10_are_within_two_units_of_the_standard_library() {
    let mut worst = 0.0f64;
    for x in grid(-1_000.0, 1_000.0, 20_000) {
        worst = worst.max(ulps(exp2(x), x.exp2()));
    }
    for x in grid(-300.0, 300.0, 20_000) {
        worst = worst.max(ulps(pow10(x), 10f64.powf(x)));
    }
    assert!(worst <= 2.0, "{worst} units");
}

#[test]
fn logarithms_are_within_two_units_of_the_standard_library() {
    let (mut worst2, mut worst10) = ((0.0f64, 0.0), (0.0f64, 0.0));
    for x in grid(-700.0, 700.0, 20_000).map(f64::exp2).chain(grid(0.5, 2.0, 20_000)) {
        // Near one the answer is near zero: measured against its own size.
        let (two, ten) = (ulps(log2(x), x.log2()), ulps(log10(x), x.log10()));
        if two > worst2.0 {
            worst2 = (two, x);
        }
        if ten > worst10.0 {
            worst10 = (ten, x);
        }
    }
    assert!(worst2.0 <= 2.0 && worst10.0 <= 2.0, "log2 {worst2:?}, log10 {worst10:?}");
}

#[test]
fn sine_and_cosine_of_pi_x_are_within_two_units_and_exact_at_halves() {
    let mut worst = 0.0f64;
    for x in grid(-8.0, 8.0, 40_000) {
        // The library's sin(π x) rounds π x first; that error is |π x| × 2^-53 × |cos|, allowed beside the two units.
        let allowance = (std::f64::consts::PI * x).abs() * f64::EPSILON;
        let (ours, theirs) = (sin_pi(x), (std::f64::consts::PI * x).sin());
        let unit = f64::from_bits(theirs.abs().to_bits() + 1) - theirs.abs();
        worst = worst.max(((ours - theirs).abs() - allowance).max(0.0) / unit);
        let (ours, theirs) = (cos_pi(x), (std::f64::consts::PI * x).cos());
        let unit = f64::from_bits(theirs.abs().to_bits() + 1) - theirs.abs();
        worst = worst.max(((ours - theirs).abs() - allowance).max(0.0) / unit);
    }
    assert!(worst <= 2.0, "{worst} units");
    for k in -20i32..=20 {
        let x = f64::from(k);
        assert_eq!(sin_pi(x), 0.0);
        assert_eq!(cos_pi(x), if k % 2 == 0 { 1.0 } else { -1.0 });
        assert_eq!(sin_pi(x + 0.5), if k.rem_euclid(2) == 0 { 1.0 } else { -1.0 });
        assert_eq!(cos_pi(x + 0.5), 0.0);
    }
    assert_eq!(sin_pi(1e300), 0.0);
    assert_eq!(cos_pi(3.0 * 2f64.powi(52)), 1.0);
    assert!((tan_pi(0.25) - 1.0).abs() <= f64::EPSILON);
    assert_eq!(sinc(0.0), 1.0);
    assert!((sinc(0.5) - 2.0 / std::f64::consts::PI).abs() <= 2.0 * f64::EPSILON);
}

#[test]
fn powers_of_two_and_whole_decibels_are_exact() {
    for n in -1074i32..=1023 {
        // 2^n from its bits: a normal number's exponent, or a subnormal's one bit.
        let power =
            if n >= -1022 { f64::from_bits(((n + 1023) as u64) << 52) } else { f64::from_bits(1 << (n + 1074)) };
        assert_eq!(exp2(f64::from(n)), power, "2^{n}");
        assert_eq!(log2(power), f64::from(n), "log2 2^{n}");
    }
    for n in 0..=22 {
        // 10^n is a double for n up to 22, and is given exactly.
        assert_eq!(pow10(f64::from(n)), format!("1e{n}").parse::<f64>().unwrap(), "10^{n}");
    }
    for n in -300..0 {
        let power = format!("1e{n}").parse::<f64>().unwrap();
        assert!(ulps(pow10(f64::from(n)), power) <= 1.0, "10^{n}: {}", pow10(f64::from(n)));
    }
    assert_eq!(db_to_gain(0.0), 1.0);
    assert_eq!(db_to_gain(20.0), 10.0);
    assert!(ulps(db_to_gain(-20.0), 0.1) <= 1.0);
}

#[test]
fn the_edges_give_what_each_function_says() {
    assert_eq!(exp2(1024.0), f64::INFINITY);
    assert_eq!(exp2(-1100.0), 0.0);
    assert_eq!(pow10(400.5), f64::INFINITY);
    assert_eq!(pow10(f64::NEG_INFINITY), 0.0);
    assert!(exp2(f64::NAN).is_nan() && pow10(f64::NAN).is_nan());
    assert_eq!(log2(0.0), f64::NEG_INFINITY);
    assert_eq!(log10(f64::INFINITY), f64::INFINITY);
    assert!(log2(-1.0).is_nan() && log10(f64::NAN).is_nan());
    assert_eq!(log2(f64::from_bits(1)), -1074.0);
    assert!(sin_pi(f64::INFINITY).is_nan() && cos_pi(f64::NAN).is_nan());
}

#[test]
fn bessel_i0_is_its_series() {
    assert_eq!(bessel_i0(0.0), 1.0);
    for (x, value) in [(1.0, 1.266_065_877_752_008_4), (8.0, 427.564_115_721_804_74), (20.0, 43_558_282.559_553_53)] {
        assert!((bessel_i0(x) - value).abs() <= 4.0 * f64::EPSILON * value, "I0({x}) = {}", bessel_i0(x));
    }
}

/// Every function on a grid, folded into one number: the same here and in WebAssembly, bit for bit.
#[test]
fn the_arithmetic_is_the_same_bits_on_every_target() {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut fold = |value: f64| {
        hash ^= value.to_bits();
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    };
    for x in grid(-50.0, 50.0, 4_000) {
        fold(exp2(x));
        fold(pow10(x / 4.0));
        fold(log2(x.abs() + 1e-3));
        fold(log10(x.abs() + 1e-3));
        fold(sin_pi(x / 7.0));
        fold(cos_pi(x / 7.0));
        fold(sinc(x / 9.0));
        fold(bessel_i0(x / 5.0));
    }
    assert_eq!(hash, HASH, "{hash:#x}");
}

const HASH: u64 = 0x15cb_13e5_7797_3c25;
