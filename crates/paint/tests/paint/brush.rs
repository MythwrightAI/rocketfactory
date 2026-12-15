//! A brush's checks, and what pressure, tilt and speed do to its dabs.

use rocketfactory_paint::{Brush, Dab, PaintError, Response, Sample, Stroke, Tool};

/// The first dab a stroke of `brush` lays at `sample`.
fn first(brush: Brush, sample: Sample) -> Dab {
    Stroke::new(brush).expect("a brush").push(sample).expect("a sample")[0]
}

#[test]
fn a_setting_out_of_its_range_is_refused_naming_it() {
    let ok = Brush::paint([1.0, 0.0, 0.0], 10.0);
    assert_eq!(ok.check(), Ok(()));
    let cases = [
        (Brush { radius: 0.25, ..ok.clone() }, "radius"),
        (Brush { radius: 1001.0, ..ok.clone() }, "radius"),
        (Brush { hardness: 1.5, ..ok.clone() }, "hardness"),
        (Brush { spacing: 0.0, ..ok.clone() }, "spacing"),
        (Brush { opacity: f32::NAN, ..ok.clone() }, "opacity"),
        (Brush { flow: -1.0, ..ok.clone() }, "flow"),
        (Brush { tilt: 2.0, ..ok.clone() }, "tilt"),
        (Brush { speed: -0.5, ..ok.clone() }, "speed"),
        (Brush { colour: [0.0, f32::INFINITY, 0.0], ..ok.clone() }, "green"),
        (ok.clone().doing(Tool::Smudge { strength: 1.1 }), "smudge strength"),
    ];
    for (brush, named) in cases {
        match Stroke::new(brush.clone()) {
            Err(PaintError::Setting { what, .. }) => assert_eq!(what, named),
            other => panic!("{brush:?} gave {other:?}"),
        }
        let said = brush.check().unwrap_err().to_string();
        assert!(said.starts_with("A brush's") && said.ends_with('.'), "{said}");
    }
}

#[test]
fn a_curve_that_is_not_one_is_refused_in_a_sentence() {
    let refused = |points: &[(f32, f32)]| match Response::curve("size", points) {
        Err(e @ PaintError::Curve { what: "size", .. }) => e.to_string(),
        other => panic!("{points:?} gave {other:?}"),
    };
    assert!(refused(&[(0.0, 0.0)]).contains("2 to 16 points"));
    assert!(refused(&[(0.0, 0.0); 17]).contains("2 to 16 points"));
    assert!(refused(&[(0.0, 0.0), (1.0, 1.5)]).contains("from 0 to 1"));
    assert!(refused(&[(0.5, 0.0), (0.5, 1.0)]).contains("1/65536"));
    assert!(refused(&[(0.0, 0.0), (1.0 / 131_072.0, 1.0)]).contains("1/65536"));
    assert!(Response::curve("size", &[(0.0, 0.0), (1.0 / 65536.0, 1.0)]).is_ok());
}

#[test]
fn with_no_curve_or_at_full_pressure_on_a_linear_one_a_dab_is_the_brush_as_set() {
    let brush = Brush { opacity: 0.8, flow: 0.6, ..Brush::paint([1.0; 3], 12.0) };
    let firm = first(brush.clone(), Sample::at(5.0, 5.0, 0.0).pressing(0.3));
    assert_eq!((firm.radius(), firm.opacity(), firm.flow()), (12.0, 0.8, 0.6));
    let linear = Brush {
        size_by_pressure: Response::linear(),
        opacity_by_pressure: Response::linear(),
        flow_by_pressure: Response::linear(),
        ..brush
    };
    let full = first(linear.clone(), Sample::at(5.0, 5.0, 0.0));
    assert_eq!((full.radius(), full.opacity(), full.flow()), (12.0, 0.8, 0.6));
    let half = first(linear.clone(), Sample::at(5.0, 5.0, 0.0).pressing(0.5));
    assert!((half.radius() - 6.0).abs() < 1e-5 && (half.opacity() - 0.4).abs() < 1e-5);
    assert!((half.flow() - 0.3).abs() < 1e-5);
    // The lightest touch still marks: the dab is held to the floor.
    let none = first(linear, Sample::at(5.0, 5.0, 0.0).pressing(0.0));
    assert_eq!(none.radius(), Brush::LEAST_RADIUS);
}

#[test]
fn a_curve_shapes_the_response_through_its_points() {
    let soft = Response::curve("size", &[(0.0, 0.0), (0.25, 0.75), (1.0, 1.0)]).expect("a curve");
    assert_eq!(soft.at(0.25), 0.75);
    assert!(soft.at(0.1) > 0.1 && soft.at(0.1) < 0.75);
    assert_eq!((soft.at(-1.0), soft.at(2.0)), (0.0, 1.0));
    assert_eq!(Response::OFF.at(0.0), 1.0);
    let brush = Brush { size_by_pressure: soft, ..Brush::paint([1.0; 3], 20.0) };
    let dab = first(brush, Sample::at(0.0, 0.0, 0.0).pressing(0.25));
    assert!((dab.radius() - 15.0).abs() < 1e-4, "{}", dab.radius());
}

#[test]
fn tilt_flattens_the_dab_along_the_pens_lean_by_the_brushs_share() {
    let brush = Brush { tilt: 1.0, ..Brush::paint([1.0; 3], 10.0) };
    let upright = first(brush.clone(), Sample::at(0.0, 0.0, 0.0));
    assert_eq!((upright.roundness(), upright.angle()), (1.0, 0.0));
    let leaning = first(brush.clone(), Sample::at(0.0, 0.0, 0.0).leaning(0.0, 60.0));
    assert!((leaning.roundness() - 30f32.to_radians().sin()).abs() < 1e-5, "{}", leaning.roundness());
    assert!((leaning.angle() - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    let lying = first(brush.clone(), Sample::at(0.0, 0.0, 0.0).leaning(90.0, 0.0));
    assert_eq!(lying.roundness(), Brush::LEAST_ROUNDNESS);
    let half = first(Brush { tilt: 0.5, ..brush }, Sample::at(0.0, 0.0, 0.0).leaning(0.0, 60.0));
    assert!((half.roundness() - 0.75).abs() < 1e-5);
    // Its long side lies along the lean: it covers farther that way than across.
    assert!(leaning.coverage(0, 6) > 0.0 && leaning.coverage(6, 0) == 0.0);
    let untilted = first(Brush::paint([1.0; 3], 10.0), Sample::at(0.0, 0.0, 0.0).leaning(0.0, 60.0));
    assert_eq!(untilted.roundness(), 1.0);
}

#[test]
fn speed_thins_the_dab_by_the_brushs_share() {
    let brush = Brush { speed: 1.0, ..Brush::paint([1.0; 3], 10.0) };
    let mut stroke = Stroke::new(brush).expect("a brush");
    assert_eq!(stroke.push(Sample::at(0.0, 0.0, 0.0)).expect("first")[0].radius(), 10.0);
    // 100 pixels in 40 ms: 2.5 a millisecond, half of FAST.
    let dabs = stroke.push(Sample::at(100.0, 0.0, 40.0)).expect("a segment");
    assert!(!dabs.is_empty() && dabs.iter().all(|d| (d.radius() - 5.0).abs() < 1e-5), "{dabs:?}");
    let dabs = stroke.push(Sample::at(200.0, 0.0, 41.0)).expect("a fast one");
    assert!(dabs.iter().all(|d| d.radius() == Brush::LEAST_RADIUS));
}
