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
    // A luminosity past white is kept: no move toward grey can bring it within 0 to 1, so the colour is left as it is
    // rather than turned inside out.
    let out = BlendMode::Luminosity.blend([0.2, 0.4, 0.6], [2.0; 3]);
    assert!((lum(out) - 2.0).abs() < 1.0e-5 && out[0] < out[1] && out[1] < out[2], "{out:?}");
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
        "Layer 2 is locked: unlock it before changing its pixels, opacity, fill or blend mode, or removing it."
    );
}
