//! A stroke's dabs: evenly spaced along the path, the step carried across samples, and every value ramped between.

use rocketfactory_paint::{Brush, Dab, PaintError, Response, Sample, Stroke};

fn centres(dabs: &[Dab]) -> Vec<(f32, f32)> {
    dabs.iter().map(Dab::centre).collect()
}

#[test]
fn a_tap_lays_one_dab_and_a_sample_where_the_last_was_lays_none() {
    let mut stroke = Stroke::new(Brush::paint([1.0; 3], 8.0)).expect("a brush");
    let tap = stroke.push(Sample::at(3.0, 4.0, 0.0)).expect("a tap");
    assert_eq!(centres(&tap), [(3.0, 4.0)]);
    assert!(stroke.push(Sample::at(3.0, 4.0, 5.0).pressing(0.2)).expect("still").is_empty());
    assert_eq!(stroke.laid(), 1);
}

#[test]
fn dabs_fall_at_even_steps_of_a_share_of_their_diameter() {
    // Radius 8 at spacing 0.125: a step of 2 pixels.
    let mut stroke = Stroke::new(Brush::paint([1.0; 3], 8.0)).expect("a brush");
    stroke.push(Sample::at(0.0, 0.0, 0.0)).expect("first");
    let dabs = stroke.push(Sample::at(9.0, 0.0, 9.0)).expect("a segment");
    assert_eq!(centres(&dabs), [(2.0, 0.0), (4.0, 0.0), (6.0, 0.0), (8.0, 0.0)]);
    // The step is never under half a pixel.
    let tiny = Brush { radius: 0.5, spacing: 0.01, ..Brush::paint([1.0; 3], 8.0) };
    let mut stroke = Stroke::new(tiny).expect("a brush");
    stroke.push(Sample::at(0.0, 0.0, 0.0)).expect("first");
    assert_eq!(stroke.push(Sample::at(2.0, 0.0, 1.0)).expect("a segment").len(), 4);
}

#[test]
fn the_step_carries_across_samples_so_many_short_segments_lay_what_one_long_one_does() {
    let brush = Brush { spacing: 0.3, ..Brush::paint([1.0; 3], 7.0) };
    let mut whole = Stroke::new(brush.clone()).expect("a brush");
    let mut laid = whole.push(Sample::at(0.0, 0.0, 0.0)).expect("first");
    laid.extend(whole.push(Sample::at(300.0, 0.0, 100.0)).expect("one segment"));
    let mut pieces = Stroke::new(brush).expect("a brush");
    let mut again = pieces.push(Sample::at(0.0, 0.0, 0.0)).expect("first");
    for i in 1..=97 {
        let x = 300.0 * i as f32 / 97.0;
        again.extend(pieces.push(Sample::at(x, 0.0, f64::from(i))).expect("a piece"));
    }
    assert_eq!(laid.len(), again.len());
    for (a, b) in laid.iter().zip(&again) {
        assert!((a.centre().0 - b.centre().0).abs() < 2e-3, "{:?} against {:?}", a.centre(), b.centre());
    }
    // A dab's shift is its step from the one before.
    assert_eq!(laid[0].shift(), (0.0, 0.0));
    assert!(laid[1..].iter().all(|d| (d.shift().0 - 4.2).abs() < 1e-3 && d.shift().1 == 0.0));
}

#[test]
fn pressure_and_time_ramp_along_a_segment_and_the_step_follows_the_dab() {
    let brush = Brush { size_by_pressure: Response::linear(), ..Brush::paint([1.0; 3], 16.0) };
    let mut stroke = Stroke::new(brush).expect("a brush");
    stroke.push(Sample::at(0.0, 0.0, 100.0).pressing(1.0)).expect("first");
    let dabs = stroke.push(Sample::at(100.0, 0.0, 200.0).pressing(0.0)).expect("a segment");
    for dab in &dabs {
        let t = dab.centre().0 / 100.0;
        assert!((dab.radius() - (16.0 * (1.0 - t)).max(0.5)).abs() < 1e-3, "{dab:?}");
        assert!((dab.time() - (100.0 + 100.0 * f64::from(t))).abs() < 1e-3, "{dab:?}");
    }
    // Thinner dabs lie closer together.
    let gaps: Vec<f32> = dabs.windows(2).map(|w| w[1].centre().0 - w[0].centre().0).collect();
    assert!(gaps.windows(2).all(|g| g[1] <= g[0] + 1e-4), "{gaps:?}");
    assert!(gaps[0] > 3.0 && *gaps.last().expect("gaps") < 1.0);
}

#[test]
fn a_sample_from_before_the_last_or_too_far_for_the_spacing_is_refused_and_changes_nothing() {
    let mut stroke = Stroke::new(Brush::paint([1.0; 3], 2.0)).expect("a brush");
    stroke.push(Sample::at(0.0, 0.0, 10.0)).expect("first");
    let earlier = stroke.push(Sample::at(5.0, 0.0, 9.0));
    assert_eq!(earlier, Err(PaintError::BackInTime { before: 10.0, given: 9.0 }));
    // Radius 2 steps half a pixel: a million pixels is two million dabs.
    match stroke.push(Sample::at(1.0e6, 0.0, 11.0)) {
        Err(e @ PaintError::TooManyDabs { limit: Stroke::MOST_DABS_A_SAMPLE, .. }) => {
            assert!(e.to_string().contains("spacing"), "{e}");
        }
        other => panic!("{other:?}"),
    }
    // A light touch steps less than the brush at full size; that too is refused before anything is laid.
    let light = Brush { size_by_pressure: Response::linear(), ..Brush::paint([1.0; 3], 100.0) };
    let mut stroke = Stroke::new(light).expect("a brush");
    stroke.push(Sample::at(0.0, 0.0, 0.0).pressing(0.0)).expect("first");
    assert!(matches!(stroke.push(Sample::at(40_000.0, 0.0, 1.0).pressing(0.0)), Err(PaintError::TooManyDabs { .. })));
    let next = stroke.push(Sample::at(1.0, 0.0, 2.0).pressing(0.0)).expect("still drawing");
    assert_eq!(centres(&next), [(0.5, 0.0), (1.0, 0.0)]);
}
