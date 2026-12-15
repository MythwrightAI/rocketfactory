//! The composite's CPU oracle, held to the blend written out by hand.

use rocketfactory_colour::Premultiplied;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::{Format, LayerId, Stack, composite};

use super::{noise, rgba, stack};

/// What the oracle is held to: source over, written out once more, on stored values.
fn by_hand(stack: &Stack, x: i32, y: i32) -> [f32; 4] {
    let mut out = [0.0f32; 4];
    for layer in stack.layers().iter().filter(|layer| layer.visible()) {
        let Rgba { r, g, b, a } = layer.pixels().get(x, y);
        let a = a * layer.opacity() * layer.fill();
        out = [
            r * a + out[0] * (1.0 - a),
            g * a + out[1] * (1.0 - a),
            b * a + out[2] * (1.0 - a),
            a + out[3] * (1.0 - a),
        ];
    }
    out
}

fn four_layers(format: Format) -> (Stack, [LayerId; 4]) {
    let mut stack = stack(format, 32);
    let ids = ["base", "glaze", "hidden", "spots"].map(|name| {
        let place = stack.layers().len();
        stack.insert(place, name).expect("inserted")
    });
    let [base, glaze, hidden, spots] = ids;
    stack.fill_region(base, Rect::new(0, 0, 80, 80), rgba(0.8, 0.6, 0.4, 1.0)).expect("filled");
    stack.fill_region(glaze, Rect::new(20, 20, 100, 100), rgba(0.1, 0.3, 0.9, 0.5)).expect("filled");
    // A corner of it past white, which only a float layer keeps.
    stack.fill_region(glaze, Rect::new(84, 84, 100, 100), rgba(0.1, 0.3, 1.4, 0.5)).expect("filled");
    stack.fill_region(hidden, Rect::new(0, 0, 100, 100), rgba(1.0, 0.0, 0.0, 1.0)).expect("filled");
    let rect = Rect::new(-10, 30, 90, 70);
    let mut next = noise(5);
    let spots_pixels: Vec<_> = (0..rect.area()).map(|_| rgba(next(), next(), next(), next())).collect();
    stack.write(spots, rect, &spots_pixels).expect("written");
    stack.set_opacity(glaze, 0.75).expect("set");
    stack.set_fill(spots, 0.6).expect("set");
    stack.set_opacity(spots, 0.9).expect("set");
    stack.set_visible(hidden, false).expect("hidden");
    (stack, ids)
}

#[test]
fn the_composite_is_source_over_bottom_first_with_opacity_and_fill_and_skips_hidden_layers() {
    for format in [Format::F16, Format::U16] {
        let (stack, _) = four_layers(format);
        let rect = Rect::new(-16, -16, 112, 112);
        let out = composite(&stack, rect);
        assert_eq!(out.len(), 128 * 128);
        for (i, pixel) in out.iter().enumerate() {
            let (x, y) = (rect.x0 + (i % 128) as i32, rect.y0 + (i / 128) as i32);
            let want = by_hand(&stack, x, y);
            for (got, want) in pixel.to_array().iter().zip(want) {
                assert!((got - want).abs() <= 1.0e-6, "{} at ({x}, {y}): {pixel:?}, {want:?}", format.name());
            }
        }
        // Outside every layer, transparent; inside the base alone, the base.
        assert_eq!(out[0], Premultiplied::TRANSPARENT);
        let base = stack.layers()[0].pixels().get(5, 5);
        assert_eq!(out[(21 * 128 + 21) as usize].to_array(), [base.r, base.g, base.b, 1.0]);
    }
}

#[test]
fn a_float_layer_composites_colours_past_white_and_an_integer_layer_has_held_them() {
    let (float, _) = four_layers(Format::F16);
    let (integer, _) = four_layers(Format::U16);
    // The glaze's corner is blue 1.4, past white: kept by the float stack, held to 1 by the integer stack.
    let at = Rect::new(90, 90, 91, 91);
    let (f, i) = (composite(&float, at)[0], composite(&integer, at)[0]);
    let a = 0.5 * 0.75;
    assert!((f.b - 1.4 * a).abs() < 1.0e-3 && (i.b - a).abs() < 1.0e-4, "{f:?} {i:?}");
    // Where every colour is within 0 to 1 the two agree to what their words keep: a half's step, near white 2⁻¹¹.
    let rect = Rect::new(0, 0, 80, 80);
    let (f, i) = (composite(&float, rect), composite(&integer, rect));
    let worst = f
        .iter()
        .zip(&i)
        .flat_map(|(f, i)| f.to_array().into_iter().zip(i.to_array()).map(|(a, b)| (a - b).abs()))
        .fold(0.0f32, f32::max);
    assert!(worst < 2.0e-3, "the formats differ by {worst}");
}

#[test]
fn hiding_or_emptying_every_layer_leaves_transparency() {
    let (mut stack, ids) = four_layers(Format::F16);
    for id in ids {
        stack.set_visible(id, false).expect("hidden");
    }
    assert!(composite(&stack, Rect::new(0, 0, 50, 50)).iter().all(|p| *p == Premultiplied::TRANSPARENT));
    for id in ids {
        stack.set_visible(id, true).expect("shown");
        stack.set_opacity(id, 0.0).expect("set");
    }
    assert!(composite(&stack, Rect::new(0, 0, 50, 50)).iter().all(|p| *p == Premultiplied::TRANSPARENT));
    assert!(composite(&stack, Rect::EMPTY).is_empty());
}
