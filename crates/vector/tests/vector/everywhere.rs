//! The numbers themselves, pinned: ./check runs this natively and in WebAssembly, so a machine, a compiler or a system
//! library that computes others is seen.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::ContentHasher;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::{Format, Stack, TileSize};
use rocketfactory_vector::{Cap, Fill, FillRule, Join, Operation, Path, Point, Precision, Stroke, combine, fill, turn};

use super::{noise, somewhere, tangles};

#[test]
fn every_operation_gives_the_same_bits() {
    let mut all = ContentHasher::new();
    let mut next = noise(61);
    for seed in 0..12 {
        let spun = turn(next() * 360.0, Point::new(3.0, 4.0));
        let path = tangles(seed, 2, 6).transformed(&spun).expect("near");
        all.value(&path).f64(path.area());
        let bounds = path.bounds().expect("bounds");
        for p in [bounds.least, bounds.most] {
            all.f64(p.x).f64(p.y);
        }
        for line in path.flatten(0.01).expect("lines") {
            for p in line.points {
                all.f64(p.x).f64(p.y);
            }
        }
        for contour in path.contours() {
            let measured = contour.measure(1e-6).expect("a measure");
            all.f64(measured.length());
            for i in 0..10 {
                let place = measured.at(measured.length() * f64::from(i) / 9.0);
                all.f64(place.t).f64(place.point.x).f64(place.point.y);
            }
        }
        for _ in 0..10 {
            let at = somewhere(&mut next, 250.0);
            let nearest = path.nearest(at).expect("a path");
            all.f64(nearest.t).f64(nearest.distance).i32(path.winding(at));
        }
    }
    all.value(&Path::star(Point::new(1.0, 2.0), 9.0, 5.0, 7, 33.3).expect("a star"));
    assert_eq!(all.finish().to_string(), "sha256:9f8951a73edbc459da7a32eba6a5b7c5b2d7ae27bcbc4302923329d45ca5aff1");
}

#[test]
fn a_filled_page_is_the_same_words() {
    let mut stack = Stack::new(Format::F16, TileSize::new(64).expect("a tile size"), WorkingSpace::LinearSrgb);
    let layer = stack.insert(0, "page").expect("a layer");
    let mut next = noise(62);
    let shapes: Vec<(Path, Rgba)> = (0..60)
        .map(|seed| {
            let near = rocketfactory_vector::Affine::translate(100.0, 100.0);
            let path = tangles(seed, 1, 5).transformed(&near).expect("near");
            (path, Rgba::new(next() as f32, next() as f32, next() as f32, next() as f32))
        })
        .collect();
    let rule = |i: usize| if i.is_multiple_of(2) { FillRule::NonZero } else { FillRule::EvenOdd };
    let fills: Vec<Fill<'_>> =
        shapes.iter().enumerate().map(|(i, (path, colour))| Fill { path, rule: rule(i), colour: *colour }).collect();
    let canvas = Rect::new(0, 0, 200, 200);
    fill(&mut stack, layer, canvas, &fills).expect("a fill");
    let mut all = ContentHasher::new();
    for Rgba { r, g, b, a } in stack.read(layer, canvas).expect("pixels") {
        all.f32(r).f32(g).f32(b).f32(a);
    }
    assert_eq!(all.finish().to_string(), "sha256:e72a2db6d19d8939ed89fcc51a6ee84a9e9cc8072f76824e435eaecc71c6d055");
}

#[test]
fn a_boolean_is_the_same_curves() {
    let mut all = ContentHasher::new();
    for seed in 0..6 {
        let (a, b) = (tangles(seed, 2, 5), tangles(seed + 50, 2, 5));
        for operation in Operation::ALL {
            let answer = combine(&a, &b, FillRule::NonZero, operation, &Precision::default()).expect("an answer");
            all.value(&answer.path).u64(answer.flattened as u64);
        }
    }
    assert_eq!(all.finish().to_string(), "sha256:98a0f2ee9bd9899c57f410f16bf5cbc6b7d12121b659444bbe02cd59a869844a");
}

#[test]
fn a_stroke_and_an_offset_are_the_same_numbers() {
    let mut all = ContentHasher::new();
    let stroke = Stroke { join: Join::Round, cap: Cap::Round, dashes: vec![31.0, 9.0], ..Stroke::new(12.0) };
    for seed in 0..6 {
        let path = tangles(seed, 1, 5);
        all.value(&path.stroked(&stroke, 0.01).expect("a stroke"));
        for distance in [4.0, -4.0] {
            let moved = path.offset(distance, Join::Miter { limit: 4.0 }, FillRule::NonZero, &Precision::default());
            all.value(&moved.expect("an answer").path);
        }
    }
    all.value(&Path::ellipse(Point::new(1.0, 2.0), 9_000.0, 5_000.0).expect("an ellipse"));
    assert_eq!(all.finish().to_string(), "sha256:bffc49ca89fec4cbcbfabd39119035a489fbc9f920726bc624662e097bd4bf70");
}
