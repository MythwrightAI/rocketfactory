//! Each pixel's arithmetic held to its definition: coverage, bounds, the build-up, paint, the eraser and the smudge.

use rocketfactory_core::Rect;
use rocketfactory_paint::Dab;
use rocketfactory_paint::dab::{build, erased, painted, smudged};

use crate::{noise, rgba};

#[test]
fn a_dab_covers_fully_at_its_core_and_falls_to_nothing_at_its_edge() {
    let soft = Dab::new((9.5, 9.5), 8.0, 1.0, 0.0, 0.0, 1.0, 1.0);
    // Pixel (9, 9)'s centre is the dab's.
    assert_eq!(soft.coverage(9, 9), 1.0);
    let along: Vec<f32> = (9..20).map(|x| soft.coverage(x, 9)).collect();
    assert!(along.windows(2).all(|w| w[1] <= w[0]), "{along:?}");
    // Centres 8 or more away are outside.
    assert_eq!((soft.coverage(17, 9), soft.coverage(9, 1)), (0.0, 0.0));
    // Halfway out, the smoothstep is a half.
    assert!((soft.coverage(13, 9) - 0.5).abs() < 1e-6);
    // A hard dab is solid to its last pixel and soft across that one.
    let hard = Dab::new((9.5, 9.5), 8.0, 1.0, 0.0, 1.0, 1.0, 1.0);
    assert_eq!(hard.coverage(15, 9), 1.0);
    let rim = hard.coverage(16, 10);
    assert!(rim > 0.0 && rim < 1.0, "{rim}");
    // A dab under a pixel across is all rim.
    let speck = Dab::new((0.5, 0.5), 0.6, 1.0, 0.0, 1.0, 1.0, 1.0);
    assert_eq!(speck.coverage(0, 0), 1.0);
    assert_eq!(speck.coverage(1, 0), 0.0);
}

#[test]
fn every_pixel_a_dab_covers_is_inside_its_bounds() {
    let mut next = noise(7);
    for _ in 0..300 {
        let dab = Dab::new(
            (next() * 200.0 - 100.0, next() * 200.0 - 100.0),
            0.5 + next() * 30.0,
            0.1 + next() * 0.9,
            next() * 7.0,
            next(),
            1.0,
            1.0,
        );
        let bounds = dab.bounds();
        let around = bounds.expand(4);
        for y in around.y0..around.y1 {
            for x in around.x0..around.x1 {
                if dab.coverage(x, y) > 0.0 {
                    assert!(bounds.contains(x, y), "{dab:?} covers ({x}, {y}) outside {bounds:?}");
                }
            }
        }
        // And the bounds are near what it covers: a pixel and a little more each way.
        let half = dab.radius().ceil() as u32 * 2 + 6;
        assert!(bounds.width() <= half && bounds.height() <= half, "{bounds:?} for {dab:?}");
    }
    assert_eq!(Dab::new((0.0, 0.0), 1.0, 1.0, 0.0, 0.0, 1.0, 1.0).bounds(), Rect::new(-3, -3, 3, 3));
}

#[test]
fn the_build_up_approaches_the_opacity_by_flow_and_never_passes_or_lowers_it() {
    let mut cover = 0.0;
    let mut seen = Vec::new();
    for _ in 0..40 {
        cover = build(cover, 1.0, 0.6, 0.25);
        seen.push(cover);
    }
    assert!((seen[0] - 0.15).abs() < 1e-7 && (seen[1] - 0.2625).abs() < 1e-6);
    assert!(seen.windows(2).all(|w| w[1] >= w[0]) && seen.iter().all(|c| *c <= 0.6));
    assert!((cover - 0.6).abs() < 1e-4);
    // A light dab over a firmer stroke changes nothing; a firmer one takes it further.
    assert_eq!(build(0.6, 1.0, 0.3, 1.0), 0.6);
    assert!((build(0.6, 0.5, 1.0, 1.0) - 0.8).abs() < 1e-6);
    // Full flow and coverage take it to the opacity at once.
    assert_eq!(build(0.0, 1.0, 0.7, 1.0), 0.7);
}

#[test]
fn paint_the_eraser_and_the_smudge_are_their_formulas() {
    let before = rgba(0.2, 0.4, 0.6, 0.5);
    // Nothing covered leaves the pixel as it was, to the bit.
    assert_eq!(painted(before, [1.0, 0.0, 0.0], 0.0).to_array(), before.to_array());
    assert_eq!(erased(before, 0.0).to_array(), before.to_array());
    // Half red over it: alpha 0.5 + 0.5 × 0.5, colour (0.5 + 0.2 × 0.25) / 0.75, and so on.
    let half = painted(before, [1.0, 0.0, 0.0], 0.5);
    let want = [0.55 / 0.75, 0.1 / 0.75, 0.15 / 0.75, 0.75];
    assert!(half.to_array().iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-6), "{half:?}");
    // Full cover is the colour, opaque, over anything.
    assert_eq!(painted(rgba(0.0, 0.0, 0.0, 0.0), [0.3, 2.0, -0.1], 1.0).to_array(), [0.3, 2.0, -0.1, 1.0]);
    assert_eq!(erased(before, 0.25).to_array(), [0.2, 0.4, 0.6, 0.375]);
    assert_eq!(erased(before, 1.0).a, 0.0);
    assert_eq!(smudged([0.0, 0.25, 0.5, 0.5], [1.0, 1.0, 1.0, 1.0], 0.5), [0.5, 0.625, 0.75, 0.75]);
    assert_eq!(smudged([0.1, 0.2, 0.3, 0.4], [9.0; 4], 0.0), [0.1, 0.2, 0.3, 0.4]);
}
