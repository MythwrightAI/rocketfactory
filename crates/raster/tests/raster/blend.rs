//! The blend modes' CPU oracle, held to W3C's formulas worked by hand, and its guards beyond 0 to 1.

use rocketfactory_colour::Premultiplied;
use rocketfactory_core::Rect;
use rocketfactory_raster::{BlendMode, Format, StackError, composite};

use super::{noise, rgba, stack};

const LUM: [f32; 3] = [0.3, 0.59, 0.11];

fn lum(c: [f32; 3]) -> f32 {
    (0..3).map(|k| LUM[k] * c[k]).sum()
}

#[track_caller]
fn close(got: [f32; 3], want: [f32; 3]) {
    assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1.0e-6), "{got:?}, wanted {want:?}");
}

#[test]
fn there_are_seventeen_modes_each_known_by_its_name_and_numbered_by_its_place() {
    assert_eq!(BlendMode::ALL.len(), 17);
    for (i, mode) in BlendMode::ALL.into_iter().enumerate() {
        assert_eq!(BlendMode::from_name(mode.name()), Some(mode));
        assert_eq!(mode.code() as usize, i, "{}", mode.name());
    }
    assert_eq!(BlendMode::from_name("Multiply"), None, "a name is matched as written, never guessed");
    assert_eq!(BlendMode::from_name("linear-burn"), None);
    assert_eq!(BlendMode::default(), BlendMode::Normal);
    let unseparable: Vec<_> = BlendMode::ALL.into_iter().filter(|m| !m.separable()).map(BlendMode::name).collect();
    assert_eq!(unseparable, ["hue", "saturation", "colour", "luminosity"]);
}

#[test]
fn each_separable_mode_is_w3cs_formula_worked_by_hand() {
    use BlendMode::*;
    let (b, s) = ([0.5, 0.2, 0.6], [0.4, 0.7, 0.3]);
    close(Normal.blend(b, s), s);
    close(Multiply.blend(b, s), [0.2, 0.14, 0.18]);
    close(Screen.blend(b, s), [0.7, 0.76, 0.72]);
    // Hard light: 2bs where s ≤ ½, else 1 − 2(1 − b)(1 − s); overlay swaps the two.
    close(HardLight.blend(b, s), [0.4, 1.0 - 2.0 * 0.8 * 0.3, 0.36]);
    close(Overlay.blend(b, s), [1.0 - 2.0 * 0.5 * 0.6, 0.28, 1.0 - 2.0 * 0.4 * 0.7]);
    close(Darken.blend(b, s), [0.4, 0.2, 0.3]);
    close(Lighten.blend(b, s), [0.5, 0.7, 0.6]);
    close(Difference.blend(b, s), [0.1, 0.5, 0.3]);
    close(Exclusion.blend(b, s), [0.5, 0.62, 0.54]);
    close(Add.blend(b, s), [0.9, 0.9, 0.9]);
    close(Add.blend([0.8; 3], [0.7; 3]), [1.5; 3]);
    // Soft light: idle where the layer is mid grey; the polynomial below a quarter, the square root above.
    close(SoftLight.blend(b, [0.5; 3]), b);
    let d = ((16.0 * 0.16 - 12.0) * 0.16 + 4.0) * 0.16;
    close(SoftLight.blend([0.16; 3], [0.75; 3]), [0.16 + 0.5 * (d - 0.16); 3]);
    close(SoftLight.blend([0.64; 3], [1.0; 3]), [0.8; 3]);
    close(SoftLight.blend([0.64; 3], [0.25; 3]), [0.64 - 0.5 * 0.64 * 0.36; 3]);
    // Burn and dodge, with their ends: white is never burnt, black never dodged.
    close(ColourBurn.blend([0.5, 0.8, 1.0], [0.25, 0.5, 0.0]), [0.0, 0.6, 1.0]);
    close(ColourBurn.blend([0.5; 3], [0.0; 3]), [0.0; 3]);
    close(ColourDodge.blend([0.25, 0.6, 0.0], [0.5, 0.5, 1.0]), [0.5, 1.0, 0.0]);
    close(ColourDodge.blend([0.3; 3], [1.0; 3]), [1.0; 3]);
}

#[test]
fn the_non_separable_modes_trade_hue_saturation_and_luminosity_as_w3c_says() {
    let mut next = noise(21);
    for _ in 0..2000 {
        let (b, s) = ([next(), next(), next()], [next(), next(), next()]);
        for (mode, keeps) in [
            (BlendMode::Hue, lum(b)),
            (BlendMode::Saturation, lum(b)),
            (BlendMode::Colour, lum(b)),
            (BlendMode::Luminosity, lum(s)),
        ] {
            let out = mode.blend(b, s);
            assert!((lum(out) - keeps).abs() < 1.0e-5, "{} of {b:?} and {s:?}: {out:?}", mode.name());
            assert!(out.iter().all(|c| (-1.0e-6..=1.0 + 1.0e-6).contains(c)), "{}: {out:?} left 0 to 1", mode.name());
        }
    }
    // Colour on a grey backdrop is the layer's colour moved to the grey's luminosity, and luminosity the reverse.
    let (grey, red) = ([0.4; 3], [0.9, 0.1, 0.1]);
    let tinted = BlendMode::Colour.blend(grey, red);
    close(tinted, red.map(|c| c + 0.4 - lum(red)));
    close(BlendMode::Luminosity.blend(red, grey), tinted);
    // Saturation from a grey layer takes the backdrop's colour to grey at its own luminosity.
    close(BlendMode::Saturation.blend(red, grey), [lum(red); 3]);
}

#[test]
fn beyond_zero_to_one_the_modes_are_guarded_and_never_give_not_a_number() {
    // A luminosity past white is held to the brightest channel of the colours blended, never turned inside out: a
    // grey of 2 takes a colour to that grey (decision 0007's trade).
    close(BlendMode::Luminosity.blend([0.2, 0.4, 0.6], [2.0; 3]), [2.0; 3]);
    let out = BlendMode::Luminosity.blend([0.2, 0.4, 3.0], [2.0; 3]);
    assert!((lum(out) - 2.0).abs() < 1.0e-5 && out.iter().all(|c| (-1.0e-6..=3.0 + 1.0e-6).contains(c)), "{out:?}");
    // A colour all one value below 0 is not divided by its zero range.
    close(BlendMode::Colour.blend([0.5; 3], [-0.2; 3]), [0.5; 3]);
    close(BlendMode::ColourDodge.blend([-0.3; 3], [0.5; 3]), [0.0; 3]);
    close(BlendMode::ColourBurn.blend([1.4; 3], [0.5; 3]), [1.0; 3]);
    let values = [-0.5, -0.25, 0.0, 0.25, 0.5, 0.75, 1.0, 1.5, 3.0];
    for mode in BlendMode::ALL {
        for &x in &values {
            for &y in &values {
                for &z in &values {
                    let (b, s) = ([x, y, z], [z, x, y]);
                    let out = mode.blend(b, s);
                    assert!(out.iter().all(|c| c.is_finite()), "{} of {b:?} and {s:?}: {out:?}", mode.name());
                }
            }
        }
    }
}

#[test]
fn over_is_the_general_formula_then_source_over_and_normal_is_unchanged() {
    let below = Premultiplied { r: 0.2, g: 0.1, b: 0.3, a: 0.5 };
    let pixel = rgba(0.6, 0.8, 0.2, 0.8);
    for mode in BlendMode::ALL {
        // cs' = (1 − αb) Cs + αb B(Cb, Cs); co = cs' αs + cb (1 − αs); αo = αs + αb (1 − αs).
        let (a, ab) = (0.8 * 0.5, 0.5);
        let b = mode.blend([0.4, 0.2, 0.6], [0.6, 0.8, 0.2]);
        let cs = [0.6f32, 0.8, 0.2];
        let mixed = [0, 1, 2].map(|k| (1.0 - ab) * cs[k] + ab * b[k]);
        let out = mode.over(below, pixel, 0.5);
        let want = [mixed[0] * a + 0.2 * (1.0 - a), mixed[1] * a + 0.1 * (1.0 - a), mixed[2] * a + 0.3 * (1.0 - a)];
        close([out.r, out.g, out.b], want);
        assert!((out.a - (a + ab * (1.0 - a))).abs() < 1.0e-6);
        // Over nothing, every mode is normal: the backdrop has no colour to blend with.
        let alone = mode.over(Premultiplied::TRANSPARENT, pixel, 1.0);
        assert_eq!(alone, BlendMode::Normal.over(Premultiplied::TRANSPARENT, pixel, 1.0), "{}", mode.name());
        // A pixel that covers nothing leaves what is below exactly.
        assert_eq!(mode.over(below, rgba(1.0, 1.0, 1.0, 0.0), 1.0), below);
        assert_eq!(mode.over(below, pixel, 0.0), below);
    }
    // Normal is raster 1's blend to the bit.
    let out = BlendMode::Normal.over(below, pixel, 0.5);
    let a = 0.8f32 * 0.5;
    assert_eq!(out.r, 0.6 * a + 0.2 * (1.0 - a));
}

#[test]
fn a_layers_mode_is_set_undone_with_the_rest_and_refused_on_a_locked_layer() {
    let mut stack = stack(Format::F16, 32);
    let base = stack.insert(0, "base").expect("inserted");
    let top = stack.insert(1, "top").expect("inserted");
    stack.fill_region(base, Rect::new(0, 0, 40, 40), rgba(0.5, 0.5, 0.5, 1.0)).expect("filled");
    stack.fill_region(top, Rect::new(0, 0, 40, 40), rgba(0.5, 0.25, 1.0, 1.0)).expect("filled");
    assert_eq!(stack.layer(top).expect("the layer").blend(), BlendMode::Normal);
    assert_eq!(stack.set_blend(top, BlendMode::Multiply), Ok(Rect::new(0, 0, 64, 64)));
    let out = composite(&stack, Rect::new(5, 5, 6, 6)).expect("composited")[0];
    close([out.r, out.g, out.b], [0.25, 0.125, 0.5]);
    stack.set_locked(top, true).expect("locked");
    assert_eq!(stack.set_blend(top, BlendMode::Screen), Err(StackError::Locked(top)));
    assert_eq!(
        StackError::Locked(top).to_string(),
        "Entry 2 is locked: unlock it before changing it or what is in it (showing, hiding, renaming and moving aside), \
         or removing it."
    );
}

/// W3C's `SetSat`, by its sort into min, mid and max.
fn w3c_set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let mut order = [0, 1, 2];
    order.sort_by(|a, b| c[*a].total_cmp(&c[*b]));
    let [lo, mid, hi] = order;
    let mut out = [0.0; 3];
    if c[hi] > c[lo] {
        out[mid] = (c[mid] - c[lo]) * s / (c[hi] - c[lo]);
        out[hi] = s;
    }
    out
}

/// W3C's `ClipColor` and `SetLum`, written with no guard (but for a division by a zero range, which it never meets
/// within 0 to 1 but by rounding).
fn w3c_set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    let mut c = c.map(|v| v + d);
    let l = lum(c);
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if n < 0.0 && l != n {
        c = c.map(|v| l + (v - l) * l / (l - n));
    }
    if x > 1.0 && x != l {
        c = c.map(|v| l + (v - l) * (1.0 - l) / (x - l));
    }
    c
}

fn w3c_sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

#[test]
fn within_zero_to_one_the_non_separable_modes_are_w3cs_unguarded_formulas_black_and_white_included() {
    let one_below = 1.0 - f32::EPSILON / 2.0;
    let levels = [0.0, f32::MIN_POSITIVE, 1.0e-7, 0.25, 0.5, 0.75, one_below, 1.0];
    let mut colours = Vec::new();
    for &r in &levels {
        for &g in &levels {
            for &b in &levels {
                colours.push([r, g, b]);
            }
        }
    }
    // Colours whose luminosity is a float either side of 0 and of 1 (within 0 to 1, they can only be inside).
    colours.extend([[one_below, 1.0, 1.0], [1.0, one_below, 1.0], [1.0, 1.0, one_below], [1.0e-7, 0.0, 0.0]]);
    let mut worst = (0.0f32, BlendMode::Normal, [0.0; 3], [0.0; 3]);
    for &cb in &colours {
        for &cs in &colours {
            for (mode, want) in [
                (BlendMode::Hue, w3c_set_lum(w3c_set_sat(cs, w3c_sat(cb)), lum(cb))),
                (BlendMode::Saturation, w3c_set_lum(w3c_set_sat(cb, w3c_sat(cs)), lum(cb))),
                (BlendMode::Colour, w3c_set_lum(cs, lum(cb))),
                (BlendMode::Luminosity, w3c_set_lum(cb, lum(cs))),
            ] {
                let got = mode.blend(cb, cs);
                let off = (0..3).map(|k| (got[k] - want[k]).abs()).fold(0.0, f32::max);
                if off > worst.0 || off.is_nan() {
                    worst = (off, mode, cb, cs);
                }
                assert!(
                    got.iter().all(|c| (-1.0e-6..=1.0 + 1.0e-6).contains(c)),
                    "{} {cb:?} {cs:?}: {got:?}",
                    mode.name()
                );
            }
        }
    }
    let (off, mode, cb, cs) = worst;
    assert!(off <= 1.0e-5, "{} of {cb:?} and {cs:?} is {off:e} from W3C's", mode.name());
    // The case that once stepped: a colour layer over black is black, and over a backdrop a float past white it is
    // within a float of what it is over white, with no jump.
    close(BlendMode::Colour.blend([0.0; 3], [0.5, 1.0, 0.0]), [0.0; 3]);
    let (white, past) = (
        BlendMode::Colour.blend([1.0; 3], [0.5, 1.0, 0.0]),
        BlendMode::Colour.blend([1.0 + f32::EPSILON; 3], [0.5, 1.0, 0.0]),
    );
    assert!((0..3).all(|k| (white[k] - past[k]).abs() < 1.0e-5), "{white:?} {past:?}");
}
