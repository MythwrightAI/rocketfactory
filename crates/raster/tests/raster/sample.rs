//! Each format's words and the values they store.

use rocketfactory_raster::Format;

use super::rgba;

#[test]
fn every_half_but_the_nans_comes_back_to_its_word_and_every_integer_word_too() {
    for word in 0..=u16::MAX {
        let value = Format::F16.decode(word);
        if value.is_nan() {
            assert_eq!(Format::F16.encode(value), 0, "a NaN is stored as 0");
        } else if value.is_infinite() {
            assert_eq!(Format::F16.encode(value), if value > 0.0 { 0x7bff } else { 0xfbff }, "held to the largest");
        } else if word == 0x8000 {
            assert_eq!(Format::F16.encode(value), 0, "negative zero is stored as zero");
        } else {
            assert_eq!(Format::F16.encode(value), word, "half {word:#06x} is {value}");
        }
        assert_eq!(Format::U16.encode(Format::U16.decode(word)), word, "integer word {word}");
    }
}

#[test]
fn a_float_layer_keeps_colours_past_white_and_below_black_and_an_integer_layer_holds_them() {
    // P3's green in linear sRGB has a channel below 0; an HDR highlight is above 1.
    for value in [-0.2253, 1.0, 4.5, 0.18, 1.0e-5] {
        let kept = Format::F16.decode(Format::F16.encode(value));
        // Ten bits of mantissa: within 2⁻¹¹ of the value, relative, and of 2⁻²⁴ among the subnormals.
        assert!((kept - value).abs() <= value.abs() * 2f32.powi(-11) + 2f32.powi(-25), "{value} kept as {kept}");
    }
    assert_eq!(Format::U16.decode(Format::U16.encode(-0.2)), 0.0);
    assert_eq!(Format::U16.decode(Format::U16.encode(4.5)), 1.0);
    assert_eq!(Format::F16.decode(Format::F16.encode(1.0e9)), 65504.0);
    assert_eq!(Format::F16.decode(Format::F16.encode(f32::NEG_INFINITY)), -65504.0);
    // Near white an integer word is finer than a half (2⁻¹⁶ against 2⁻¹¹), and near black coarser.
    let step = |format: Format, at: f32| format.decode(format.encode(at) + 1) - format.decode(format.encode(at));
    assert!(step(Format::U16, 0.99) < step(Format::F16, 0.99) / 16.0);
    assert!(step(Format::F16, 0.001) < step(Format::U16, 0.001) / 8.0);
}

#[test]
fn a_float_layers_transparent_pixel_is_zero_words_and_an_integer_layer_keeps_every_word() {
    for format in [Format::F16, Format::U16] {
        // Alpha is coverage, held to 1; a colour channel that is not a number is stored as 0.
        let held = format.load(format.store(rgba(f32::NAN, 0.5, 0.25, 7.0)));
        assert_eq!((held.r, held.a), (0.0, 1.0));
        assert!((held.g - 0.5).abs() < 1.0e-4 && (held.b - 0.25).abs() < 1.0e-4, "{}", format.name());
    }
    // A float layer's transparency is one set of words, whatever the colour, and too little coverage to keep too.
    for alpha in [0.0, f32::NAN, -1.0, 1.0e-9] {
        assert_eq!(Format::F16.store(rgba(0.3, 0.6, 0.9, alpha)), [0; 4], "alpha {alpha}");
    }
    // An integer layer keeps a file's colour under no alpha, to the word.
    let words = [12_345, 54_321, 7, 0];
    assert_eq!(Format::U16.store(Format::U16.load(words)), words);
    assert_eq!(Format::U16.store(rgba(0.3, 0.6, 0.9, 0.0))[..3], [19_661, 39_321, 58_982]);
}
