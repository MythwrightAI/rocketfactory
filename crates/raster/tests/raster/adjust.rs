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

/// Levels' channel as it was before the gamma-1 shortcut: `exp2(log2(t) / gamma)` at every gamma.
fn levels_before(c: &LevelsChannel, x: f32) -> f32 {
    let t = ((x - c.input_black) / (c.input_white - c.input_black)).clamp(0.0, 1.0);
    let bent = if t <= 0.0 { 0.0 } else { (t.log2() / c.gamma).exp2() };
    c.output_black + bent * (c.output_white - c.output_black)
}

/// A spline's value as it was before the identity skip: the span found and its Hermite cubic, for any curve.
fn spline_before(s: &Spline, x: f32) -> f32 {
    let last = s.x.len() - 1;
    if x <= s.x[0] {
        return s.y[0];
    }
    if x >= s.x[last] {
        return s.y[last];
    }
    let mut i = 0;
    while i + 1 < last && x >= s.x[i + 1] {
        i += 1;
    }
    let (x0, x1, y0, y1, m0, m1) = (s.x[i], s.x[i + 1], s.y[i], s.y[i + 1], s.m[i], s.m[i + 1]);
    let h = x1 - x0;
    let t = (x - x0) / h;
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * y0 + (t3 - 2.0 * t2 + t) * h * m0 + (-2.0 * t3 + 3.0 * t2) * y1 + (t3 - t2) * h * m1
}

/// An adjustment applied as it was before way 1, as `Prepared::apply` composes it: each channel, then the master.
fn applied_before(adjustment: &Adjustment, c: [f32; 3]) -> [f32; 3] {
    let c = c.map(|v| v.clamp(0.0, 1.0));
    match adjustment {
        Adjustment::Levels(l) => {
            let own = [l.red, l.green, l.blue];
            [0, 1, 2].map(|k| levels_before(&l.master, levels_before(&own[k], c[k])))
        }
        Adjustment::Curves(curves) => {
            let s = curves.splines();
            [0, 1, 2].map(|k| spline_before(&s[0], spline_before(&s[k + 1], c[k])))
        }
        Adjustment::HueSaturation(hs) => hs.apply(c),
    }
}

/// A seeded generator of numbers in 0 to 1, the same on every machine.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[test]
fn an_identity_channel_and_the_identity_curve_give_their_input_back_to_the_bit() {
    let levels = Adjustment::Levels(Levels::IDENTITY).prepared();
    let curves = Adjustment::Curves(Curves::identity()).prepared();
    let line = Spline::through(&[(0.0, 0.0), (1.0, 1.0)]);
    assert!(line.is_identity());
    let mut seeded = Seeded(0x9e37_79b9_7f4a_7c15);
    // Every half float from 0 to 1, which a tile's words hold, and a million f32 between.
    let halves = (0u16..=0x3c00).map(rocketfactory_colour::half::decode);
    let between = (0..1_000_000).map(|_| seeded.next());
    // Why the result before is not kept: it was often not the input. Counted for levels, the curve and either, each
    // with the most ulp it was off (inputs and results are 0 to 1, so their bits are ordered as their values).
    let ulps = |a: f32, b: f32| a.to_bits().abs_diff(b.to_bits());
    let (mut inputs, mut levels_off, mut curve_off, mut either_off, mut levels_most, mut curve_most) =
        (0, 0, 0, 0, 0, 0);
    for x in halves.chain(between) {
        assert_eq!(LevelsChannel::IDENTITY.apply(x).to_bits(), x.to_bits(), "levels at {x}");
        assert_eq!(levels.apply([x; 3]), [x; 3], "prepared levels at {x}");
        assert_eq!(line.at(x).to_bits(), x.to_bits(), "the identity curve at {x}");
        assert_eq!(curves.apply([x; 3]), [x; 3], "prepared curves at {x}");
        let (by_levels, by_curve) =
            (ulps(levels_before(&LevelsChannel::IDENTITY, x), x), ulps(spline_before(&line, x), x));
        inputs += 1;
        levels_off += usize::from(by_levels > 0);
        curve_off += usize::from(by_curve > 0);
        either_off += usize::from(by_levels > 0 || by_curve > 0);
        levels_most = levels_most.max(by_levels);
        curve_most = curve_most.max(by_curve);
    }
    println!(
        "of {inputs} inputs, the result before way 1 was not the input for identity levels at {levels_off} (at most \
         {levels_most} ulp off), for the identity curve at {curve_off} (at most {curve_most} ulp), for either at {either_off}"
    );
}

#[test]
fn two_points_with_slopes_other_than_one_are_not_the_identity_and_are_evaluated_as_their_cubic() {
    // The slopes are public, so a spline may be made by hand with the identity's two points and other slopes. It is
    // not the line: with slopes of 0, its value at 0.25 is 0.15625. `Spline::at` is called directly, as paint calls it.
    let line = Spline::through(&[(0.0, 0.0), (1.0, 1.0)]);
    assert_eq!(line.m, [1.0, 1.0], "the slopes `through` gives two points of the line");
    let flat = Spline { x: vec![0.0, 1.0], y: vec![0.0, 1.0], m: vec![0.0, 0.0] };
    assert!(!flat.is_identity());
    assert_eq!(flat.at(0.25), 0.15625);
    assert_eq!(flat.at(0.75), 0.84375);
    let mut seeded = Seeded(11);
    for m in [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [2.0, 0.5], [3.0, 3.0], [1.0, 1.0 + f32::EPSILON]] {
        let spline = Spline { x: vec![0.0, 1.0], y: vec![0.0, 1.0], m: m.to_vec() };
        assert!(!spline.is_identity(), "slopes {m:?}");
        for _ in 0..10_000 {
            let x = seeded.next();
            assert_eq!(spline.at(x).to_bits(), spline_before(&spline, x).to_bits(), "slopes {m:?} at {x}");
        }
    }
}

#[test]
fn a_gamma_one_channel_that_moves_black_and_white_is_within_2_to_the_minus_22_absolute_of_its_old_arithmetic() {
    // An absolute bound, not one in ulp: near black a small result is many of its own ulp off for a tiny difference.
    // Half the channels move their output too, half leave it at 0 to 1. The worst seen is printed, in both measures.
    let bound = 2f32.powi(-22);
    let mut seeded = Seeded(7);
    let (mut worst, mut worst_ulps) = (0.0f32, 0u32);
    for n in 0..2_000 {
        let black = seeded.next() * 0.5;
        let white = black + 0.01 + seeded.next() * (1.0 - black - 0.01);
        let (output_black, output_white) =
            if n % 2 == 0 { (seeded.next() * 0.3, 0.7 + seeded.next() * 0.3) } else { (0.0, 1.0) };
        let channel = LevelsChannel { input_black: black, input_white: white, gamma: 1.0, output_black, output_white };
        for _ in 0..200 {
            let x = seeded.next();
            let (now, before) = (channel.apply(x), levels_before(&channel, x));
            let diff = (now - before).abs();
            assert!(diff <= bound, "{channel:?} at {x}: {now} against {before}");
            worst = worst.max(diff);
            worst_ulps = worst_ulps.max(now.to_bits().abs_diff(before.to_bits()));
        }
    }
    println!(
        "a gamma-1 channel against its old arithmetic: worst {worst:e} absolute, at most {worst_ulps} ulp of the result"
    );
}

#[test]
fn random_levels_and_curves_old_against_new_differ_only_where_the_stack_is_steep() {
    // Each channel identity, moved at a gamma of 1, or bent; each curve identity or three to five points. What way 1
    // changes is a few ulp in a channel; the master after it may amplify that by its own slope, which is the stack's
    // conditioning and no bound of way 1's. So the worst case is reported with the slope there.
    let mut seeded = Seeded(0xdead_beef);
    let channel = |seeded: &mut Seeded| match (seeded.next() * 3.0) as u32 {
        0 => LevelsChannel::IDENTITY,
        kind => {
            let black = seeded.next() * 0.4;
            let white = black + 0.05 + seeded.next() * (0.95 - black);
            let gamma = if kind == 1 { 1.0 } else { 0.3 + seeded.next() * 3.0 };
            LevelsChannel { input_black: black, input_white: white, gamma, output_black: 0.0, output_white: 1.0 }
        }
    };
    let curve = |seeded: &mut Seeded| {
        if seeded.next() < 0.4 {
            return vec![(0.0, 0.0), (1.0, 1.0)];
        }
        let n = 3 + (seeded.next() * 3.0) as usize;
        (0..n)
            .map(|i| {
                (
                    i as f32 / (n - 1) as f32,
                    if i == 0 {
                        0.0
                    } else if i == n - 1 {
                        1.0
                    } else {
                        seeded.next()
                    },
                )
            })
            .collect()
    };
    let (mut worst, mut worst_slope, mut worst_at) = (0.0f32, 0.0f32, String::new());
    for _ in 0..300 {
        let levels = Adjustment::Levels(Levels {
            master: channel(&mut seeded),
            red: channel(&mut seeded),
            green: channel(&mut seeded),
            blue: channel(&mut seeded),
        });
        let curves = Adjustment::Curves(Curves {
            master: curve(&mut seeded),
            red: curve(&mut seeded),
            green: curve(&mut seeded),
            blue: curve(&mut seeded),
        });
        for adjustment in [levels, curves] {
            let prepared = adjustment.prepared();
            for _ in 0..300 {
                let c = [seeded.next(), seeded.next(), seeded.next()];
                let (now, before) = (prepared.apply(c), applied_before(&adjustment, c));
                for k in 0..3 {
                    let diff = (now[k] - before[k]).abs();
                    // The old map's slope along this channel, from the steepest of three small steps.
                    let slope = [1e-3f32, 1e-4, 1e-5]
                        .iter()
                        .map(|&h| {
                            let (mut up, mut down) = (c, c);
                            up[k] = (c[k] + h).min(1.0);
                            down[k] = (c[k] - h).max(0.0);
                            let span = up[k] - down[k];
                            if span > 0.0 {
                                (applied_before(&adjustment, up)[k] - applied_before(&adjustment, down)[k]).abs() / span
                            } else {
                                0.0
                            }
                        })
                        .fold(0.0f32, f32::max);
                    assert!(
                        diff <= 8.0 * f32::EPSILON * slope.max(1.0),
                        "{adjustment:?} at {c:?}, channel {k}: {} against {}, slope {slope}",
                        now[k],
                        before[k]
                    );
                    if diff > worst {
                        (worst, worst_slope, worst_at) = (diff, slope, format!("{adjustment:?} at {c:?}, channel {k}"));
                    }
                }
            }
        }
    }
    println!("the worst difference, old against new: {worst:e}, where the stack's slope is {worst_slope}: {worst_at}");
}
