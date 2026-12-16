//! The numbers themselves, pinned: ./check runs this natively and in WebAssembly, so a machine, a compiler or a system
//! library that computes others is seen.

use rocketfactory_core::ContentHasher;
use rocketfactory_vector::{Path, Point, turn};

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
