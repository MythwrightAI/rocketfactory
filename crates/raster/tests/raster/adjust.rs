//! Adjustment layers: levels, curves and hue and saturation, their parameters' refusals, each map worked by hand, and
//! how an adjustment layer composites over what is below it.

use rocketfactory_colour::Premultiplied;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::{
    Adjustment, BlendMode, Curves, Document, Format, HueSaturation, Levels, LevelsChannel, MaskDepth, Spline, Stack,
    StackError, composite,
};

use super::{noise, rgba, stack};

const AT: Rect = Rect::new(4, 4, 5, 5);

fn at(stack: &Stack) -> [f32; 4] {
    composite(stack, AT).expect("composited")[0].to_array()
}

#[track_caller]
fn close(got: [f32; 4], want: [f32; 4], within: f32) {
    assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() <= within), "{got:?}, wanted {want:?}");
}

fn stored(c: Rgba) -> Rgba {
    Format::F16.load(Format::F16.store(c))
}

/// A base of `colour` over 0..32, and an adjustment layer above it.
fn adjusted(colour: Rgba, adjustment: Adjustment) -> (Stack, rocketfactory_raster::LayerId) {
    let mut stack = stack(Format::F16, 32);
    let base = stack.insert(0, "base").expect("inserted");
    stack.fill_region(base, Rect::new(0, 0, 32, 32), colour).expect("filled");
    let id = stack.insert_adjustment(None, 1, "adjust", adjustment).expect("inserted");
    (stack, id)
}

#[test]
fn an_adjustments_parameters_out_of_range_are_refused_in_a_sentence() {
    let levels = |channel: LevelsChannel| Adjustment::Levels(Levels { red: channel, ..Levels::IDENTITY });
    let curve = |points: Vec<(f32, f32)>| Adjustment::Curves(Curves { green: points, ..Curves::identity() });
    let cases = [
        (
            levels(LevelsChannel { input_black: 0.6, input_white: 0.4, ..LevelsChannel::IDENTITY }),
            "The red levels' input black must be below its input white, by 1/65536 at least.",
        ),
        (levels(LevelsChannel { gamma: 0.05, ..LevelsChannel::IDENTITY }), "The red levels' gamma is from 0.1 to 10."),
        (
            levels(LevelsChannel { output_white: 1.5, ..LevelsChannel::IDENTITY }),
            "The red levels' blacks and whites, in and out, are each from 0 to 1.",
        ),
        (
            levels(LevelsChannel { gamma: f32::NAN, ..LevelsChannel::IDENTITY }),
            "The red levels' gamma is from 0.1 to 10.",
        ),
        (
            curve((0..17).map(|i| (i as f32 / 16.0, 0.5)).collect()),
            "The green curve has 17 points, and a curve has 2 to 16.",
        ),
        (curve(vec![(0.0, 0.0)]), "The green curve has 1 points, and a curve has 2 to 16."),
        (
            curve(vec![(0.0, 0.0), (0.5, 0.5), (0.5, 0.7), (1.0, 1.0)]),
            "The green curve's points must run left to right, each x past the one before.",
        ),
        (curve(vec![(0.0, -0.1), (1.0, 1.0)]), "The green curve's points are each within 0 to 1."),
        (
            Adjustment::HueSaturation(HueSaturation { hue: 200.0, ..HueSaturation::IDENTITY }),
            "Hue is from −180 to 180 degrees, and saturation and lightness each from −1 to 1.",
        ),
    ];
    let mut stack = stack(Format::F16, 32);
    let layer = stack.insert(0, "layer").expect("inserted");
    let fine = stack.insert_adjustment(None, 1, "fine", Adjustment::Levels(Levels::IDENTITY)).expect("inserted");
    let before = stack.clone();
    for (adjustment, sentence) in cases {
        assert_eq!(
            stack.insert_adjustment(None, 0, "bad", adjustment.clone()).expect_err(sentence).to_string(),
            sentence
        );
        assert_eq!(stack.set_adjustment(fine, adjustment).expect_err(sentence).to_string(), sentence);
    }
    assert_eq!(stack, before, "nothing changed");
    assert_eq!(
        stack.set_adjustment(layer, Adjustment::Levels(Levels::IDENTITY)),
        Err(StackError::NotAnAdjustment(layer))
    );
    assert_eq!(stack.set_fill(fine, 0.5), Err(StackError::NotALayer(fine)));
    // Sixteen points is a curve.
    let sixteen: Vec<_> = (0..16).map(|i| (i as f32 / 15.0, (i as f32 / 15.0).powi(2))).collect();
    stack.set_adjustment(fine, curve(sixteen)).expect("sixteen points");
}

#[test]
fn levels_map_black_white_and_gamma_each_channel_then_the_master() {
    let red = LevelsChannel { input_black: 0.2, input_white: 0.8, gamma: 2.0, output_black: 0.1, output_white: 0.9 };
    assert!((red.apply(0.5) - (0.1 + 0.5f32.sqrt() * 0.8)).abs() < 1.0e-6);
    assert_eq!((red.apply(0.1), red.apply(0.95)), (0.1, 0.9), "below black is black, above white is white");
    let master = LevelsChannel { output_white: 0.5, ..LevelsChannel::IDENTITY };
    let levels = Adjustment::Levels(Levels { master, red, ..Levels::IDENTITY });
    let out = levels.prepared().apply([0.5, 0.5, 0.5]);
    assert!((out[0] - master.apply(red.apply(0.5))).abs() < 1.0e-6 && (out[1] - 0.25).abs() < 1.0e-6, "{out:?}");
    // The identity changes nothing, to a float's rounding.
    let mut next = noise(41);
    for _ in 0..500 {
        let c = [next(), next(), next()];
        let out = Adjustment::Levels(Levels::IDENTITY).prepared().apply(c);
        assert!((0..3).all(|k| (out[k] - c[k]).abs() < 1.0e-6), "{c:?} {out:?}");
    }
}

#[test]
fn a_curve_passes_through_its_points_and_never_overshoots_them() {
    let mut next = noise(43);
    for n in 2..=Curves::MOST_POINTS {
        let mut xs: Vec<f32> = (0..n).map(|_| next()).collect();
        xs.sort_by(f32::total_cmp);
        xs.dedup();
        if xs.len() < 2 {
            continue;
        }
        let mut ys: Vec<f32> = xs.iter().map(|_| next()).collect();
        if n % 2 == 0 {
            ys.sort_by(f32::total_cmp); // a rising curve, which must stay rising
        }
        let points: Vec<_> = xs.iter().copied().zip(ys.iter().copied()).collect();
        let spline = Spline::through(&points);
        for (x, y) in &points {
            assert!((spline.at(*x) - y).abs() < 1.0e-5, "{n} points: through ({x}, {y})");
        }
        let mut last = f32::NEG_INFINITY;
        for i in 0..=1000 {
            let x = i as f32 / 1000.0;
            let v = spline.at(x);
            let span = xs.windows(2).position(|w| x >= w[0] && x <= w[1]);
            if let Some(k) = span {
                let (lo, hi) = (ys[k].min(ys[k + 1]), ys[k].max(ys[k + 1]));
                assert!(v >= lo - 1.0e-6 && v <= hi + 1.0e-6, "{n} points: {v} at {x} leaves its span {lo}..{hi}");
            }
            if n % 2 == 0 {
                assert!(v >= last - 1.0e-6, "{n} rising points: falls at {x}");
                last = v;
            }
        }
        assert_eq!((spline.at(-1.0), spline.at(2.0)), (ys[0], ys[ys.len() - 1]), "level beyond its ends");
    }
    // A channel's curve first, then the master's over it.
    let lift = vec![(0.0, 0.0), (0.5, 0.75), (1.0, 1.0)];
    let curves = Curves { master: vec![(0.0, 0.0), (1.0, 0.5)], red: lift.clone(), ..Curves::identity() };
    let out = Adjustment::Curves(curves).prepared().apply([0.5, 0.5, 2.0]);
    assert!(
        (out[0] - 0.375).abs() < 1.0e-6 && (out[1] - 0.25).abs() < 1.0e-6 && (out[2] - 0.5).abs() < 1.0e-6,
        "{out:?}"
    );
}

#[test]
fn hue_and_saturation_turn_the_wheel_drain_and_lighten_as_argos_did() {
    let turn = |hue: f32, c: [f32; 3]| HueSaturation { hue, ..HueSaturation::IDENTITY }.apply(c);
    let green = turn(120.0, [1.0, 0.0, 0.0]);
    assert!((green[0]).abs() < 1.0e-6 && (green[1] - 1.0).abs() < 1.0e-6 && green[2].abs() < 1.0e-6, "{green:?}");
    let blue = turn(-120.0, [1.0, 0.0, 0.0]);
    assert!((blue[2] - 1.0).abs() < 1.0e-6, "{blue:?}");
    let grey = HueSaturation { saturation: -1.0, ..HueSaturation::IDENTITY }.apply([0.8, 0.4, 0.2]);
    assert!((grey[0] - grey[1]).abs() < 1.0e-6 && (grey[1] - grey[2]).abs() < 1.0e-6, "{grey:?}");
    let white = HueSaturation { lightness: 1.0, ..HueSaturation::IDENTITY }.apply([0.3, 0.6, 0.1]);
    let black = HueSaturation { lightness: -1.0, ..HueSaturation::IDENTITY }.apply([0.3, 0.6, 0.1]);
    assert!(
        white.iter().all(|c| (c - 1.0).abs() < 1.0e-6) && black.iter().all(|c| c.abs() < 1.0e-6),
        "{white:?} {black:?}"
    );
    let mut next = noise(47);
    for _ in 0..500 {
        let c = [next(), next(), next()];
        let out = HueSaturation::IDENTITY.apply(c);
        assert!((0..3).all(|k| (out[k] - c[k]).abs() < 1.0e-5), "{c:?} {out:?}");
    }
}

#[test]
fn an_adjustment_layer_changes_the_colour_below_by_its_opacity_and_mask_never_its_alpha() {
    let hs = Adjustment::HueSaturation(HueSaturation { hue: 120.0, ..HueSaturation::IDENTITY });
    let (mut stack, id) = adjusted(rgba(0.9, 0.2, 0.1, 0.6), hs.clone());
    let base = stored(rgba(0.9, 0.2, 0.1, 0.6));
    let below = BlendMode::Normal.over(Premultiplied::TRANSPARENT, base, 1.0);
    let turned = hs.prepared().apply([base.r, base.g, base.b]);
    close(at(&stack), [turned[0] * base.a, turned[1] * base.a, turned[2] * base.a, base.a], 1.0e-6);
    // At half opacity through a mask of a half, in multiply: W3C's source-atop with the general formula.
    stack.set_opacity(id, 0.5).expect("set");
    stack.set_blend(id, BlendMode::Multiply).expect("set");
    stack.add_mask(id, MaskDepth::U16, true).expect("a mask");
    stack.fill_mask(id, Rect::new(0, 0, 32, 32), 0.5).expect("filled");
    let m = MaskDepth::U16.decode(MaskDepth::U16.encode(0.5));
    let want = BlendMode::Multiply.atop(below, Rgba { r: turned[0], g: turned[1], b: turned[2], a: m }, 0.5);
    close(at(&stack), want.to_array(), 1.0e-6);
    assert_eq!(at(&stack)[3], below.a, "the alpha is the layer's below");
    // Where nothing is below, there is nothing to adjust.
    close(composite(&stack, Rect::new(40, 40, 41, 41)).expect("composited")[0].to_array(), [0.0; 4], 0.0);
    // A colour beyond 0 to 1 is held to it first: a float layer's highlight comes out within it.
    let (beyond, _) = adjusted(rgba(1.8, 0.5, -0.2, 1.0), Adjustment::Levels(Levels::IDENTITY));
    let out = at(&beyond);
    assert!(out.iter().all(|c| (-1.0e-6..=1.0 + 1.0e-6).contains(c)), "{out:?}");
}

#[test]
fn an_adjustment_reaches_what_is_below_it_in_its_group_or_its_clipping_set_and_no_further() {
    let lighten = Adjustment::HueSaturation(HueSaturation { lightness: 1.0, ..HueSaturation::IDENTITY });
    let mut stack = stack(Format::F16, 32);
    let under = stack.insert(0, "under").expect("inserted");
    stack.fill_region(under, Rect::new(0, 0, 32, 32), rgba(0.2, 0.3, 0.4, 1.0)).expect("filled");
    let base = stack.insert(1, "base").expect("inserted");
    stack.fill_region(base, Rect::new(0, 0, 16, 32), rgba(0.5, 0.1, 0.1, 1.0)).expect("filled");
    let untouched = at(&stack);
    // Clipped to the base, it whitens the base alone: where the base is not, the layer under shows as it was.
    let clip = stack.insert_adjustment(None, 2, "lighten", lighten.clone()).expect("inserted");
    stack.set_clipped(clip, true).expect("clipped");
    close(at(&stack), [1.0; 4], 1.0e-6);
    let beside = composite(&stack, Rect::new(20, 4, 21, 5)).expect("composited")[0].to_array();
    let under_only = stored(rgba(0.2, 0.3, 0.4, 1.0));
    close(beside, [under_only.r, under_only.g, under_only.b, 1.0], 1.0e-6);
    // Unclipped, it whitens everything below it.
    stack.set_clipped(clip, false).expect("unclipped");
    close(composite(&stack, Rect::new(20, 4, 21, 5)).expect("composited")[0].to_array(), [1.0; 4], 1.0e-6);
    // In an isolated group with the base, it whitens the group's own and not the layer under.
    let group = stack.insert_group(None, 1, "group").expect("inserted");
    stack.set_pass_through(group, false).expect("isolated");
    stack.move_into(base, Some(group), 0).expect("moved");
    stack.move_into(clip, Some(group), 1).expect("moved");
    close(at(&stack), [1.0; 4], 1.0e-6);
    close(
        composite(&stack, Rect::new(20, 4, 21, 5)).expect("composited")[0].to_array(),
        [under_only.r, under_only.g, under_only.b, 1.0],
        1.0e-6,
    );
    // Pass-through, it reaches the layer under the group too.
    stack.set_pass_through(group, true).expect("pass-through");
    close(composite(&stack, Rect::new(20, 4, 21, 5)).expect("composited")[0].to_array(), [1.0; 4], 1.0e-6);
    // Hidden, it is as if it were not there.
    stack.set_visible(clip, false).expect("hidden");
    assert_eq!(at(&stack), untouched);
}

#[test]
fn adding_and_changing_an_adjustment_are_steps_undone_and_the_region_they_change_is_everything_below() {
    let mut document = Document::new(stack(Format::F16, 32));
    let layer = document.change("New layer", |s| s.insert(0, "layer").map(|_| Rect::EMPTY)).expect("inserted");
    assert_eq!(layer, Rect::EMPTY);
    let id = document.stack().layers()[0].id();
    document.change("Paint", |s| s.fill_region(id, Rect::new(0, 0, 70, 40), rgba(0.5, 0.5, 0.5, 1.0))).expect("filled");
    let before = document.stack().clone();
    let mut new = None;
    let dirty = document
        .change("Curves", |s| {
            new = Some(s.insert_adjustment(None, 1, "curves", Adjustment::Curves(Curves::identity()))?);
            Ok(Rect::EMPTY)
        })
        .expect("inserted");
    assert_eq!(dirty, Rect::EMPTY);
    let adjustment = new.expect("an id");
    let changed = document
        .change("Lift", |s| {
            s.set_adjustment(
                adjustment,
                Adjustment::Curves(Curves { master: vec![(0.0, 0.2), (1.0, 1.0)], ..Curves::identity() }),
            )
        })
        .expect("changed");
    assert_eq!(changed, Rect::new(0, 0, 96, 64), "everything below it may look different");
    let lifted = document.stack().clone();
    document.undo().expect("undone");
    document.undo().expect("undone");
    assert_eq!(document.stack(), &before);
    document.redo().expect("redone");
    document.redo().expect("redone");
    assert_eq!(document.stack(), &lifted);
    assert!(lifted.adjustment(adjustment).is_some_and(|a| matches!(a.adjustment(), Adjustment::Curves(_))));
}

#[test]
fn points_closer_than_the_least_gap_are_refused_so_no_slope_or_division_can_overflow() {
    use rocketfactory_raster::LEAST_GAP;
    let curve = |points: Vec<(f32, f32)>| Adjustment::Curves(Curves { master: points, ..Curves::identity() });
    let levels = |black: f32, white: f32| {
        Adjustment::Levels(Levels {
            master: LevelsChannel { input_black: black, input_white: white, ..LevelsChannel::IDENTITY },
            ..Levels::IDENTITY
        })
    };
    // The council's cases: a slope of infinity near 0, and between two points far from it.
    for refused in [
        curve(vec![(0.0, 0.0), (1.0e-40, 0.5), (1.0, 1.0)]),
        curve(vec![(0.0, 0.0), (2.0e-38, 0.2), (2.5e-38, 0.9), (1.0, 1.0)]),
        curve(vec![(0.0, 0.0), (0.5, 0.2), (0.5 + LEAST_GAP / 2.0, 0.9), (1.0, 1.0)]),
    ] {
        assert_eq!(
            refused.check().map_err(|e| e.to_string()),
            Err("The master curve's points must be 1/65536 apart along x at least.".to_owned())
        );
    }
    assert_eq!(
        levels(0.0, 1.0e-40).check().map_err(|e| e.to_string()),
        Err("The master levels' input black must be below its input white, by 1/65536 at least.".to_owned())
    );
    // The least gap, and neighbouring 16-bit values, are a curve, and its spline stays finite everywhere.
    for gap in [LEAST_GAP, 1.0 / 65535.0] {
        let tight = curve(vec![(0.0, 0.0), (0.5, 0.0), (0.5 + gap, 1.0), (1.0, 1.0)]);
        tight.check().expect("a curve");
        let Adjustment::Curves(curves) = &tight else { unreachable!() };
        let spline = Spline::through(&curves.master);
        assert!(spline.m.iter().all(|m| m.is_finite() && m.abs() < 3.0 * 65536.0), "{:?}", spline.m);
        let mut next = noise(71);
        for _ in 0..2000 {
            let x = if next() < 0.5 { next() } else { 0.5 + next() * gap };
            assert!(spline.at(x).is_finite() && (-1.0e-6..=1.0 + 1.0e-6).contains(&spline.at(x)), "at {x}");
        }
        levels(0.25, 0.25 + gap).check().expect("levels");
    }
}
