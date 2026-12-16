//! How much of each pixel a path covers, against a slow reading of the same lines, and the cases a sum of signed areas
//! gets wrong.

use rocketfactory_core::Rect;
use rocketfactory_vector::{Contour, DEFAULT_TOLERANCE, FillRule, Path, Point, Segment, coverage};

use super::{near, noise, tangles};

const RULES: [FillRule; 2] = [FillRule::NonZero, FillRule::EvenOdd];

/// The cover of `rect` read along level lines, `levels` in each row: on each, every line of the whole path that crosses
/// it, sorted, and the stretches between them by the rule. It shares the path's lines with the filler and nothing else.
fn read(path: &Path, rule: FillRule, rect: Rect, levels: u32) -> Vec<f64> {
    let width = rect.width() as usize;
    let mut out = vec![0.0; width * rect.height() as usize];
    let lines = path.flatten(DEFAULT_TOLERANCE).expect("lines");
    let sides: Vec<(Point, Point)> = lines
        .iter()
        .flat_map(|line| {
            let next = line.points.iter().cycle().skip(1);
            line.points.iter().copied().zip(next.copied()).collect::<Vec<_>>()
        })
        .collect();
    for (row, cells) in out.chunks_mut(width).enumerate() {
        for level in 0..levels {
            let y = f64::from(rect.y0) + row as f64 + (f64::from(level) + 0.5) / f64::from(levels);
            let mut across: Vec<(f64, i32)> = sides
                .iter()
                .filter(|(a, b)| (a.y <= y) != (b.y <= y))
                .map(|(a, b)| (a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y), if a.y > b.y { 1 } else { -1 }))
                .collect();
            across.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            for pair in across.windows(2) {
                winding += pair[0].1;
                if rule.fills(winding) {
                    for (i, cell) in cells.iter_mut().enumerate() {
                        let x = f64::from(rect.x0) + i as f64;
                        *cell += (pair[1].0.min(x + 1.0) - pair[0].0.max(x)).max(0.0) / f64::from(levels);
                    }
                }
            }
        }
    }
    out
}

#[test]
fn each_pixel_is_the_area_covered_by_the_rule() {
    let rect = Rect::new(-30, -24, 34, 24);
    let small = rocketfactory_vector::Affine::scale(0.3, 0.3, (0.0, 0.0));
    let mut worst = 0.0f64;
    for seed in 0..10 {
        let path = tangles(seed, 2, 5).transformed(&small).expect("near");
        for rule in RULES {
            let filled = coverage(&path, rule, rect).expect("a cover");
            for (i, (&cover, oracle)) in filled.iter().zip(read(&path, rule, rect, 256)).enumerate() {
                let off = (f64::from(cover) - oracle).abs();
                // A level line is out by what starts or ends between two of them, and a tangle's pixel holds several.
                assert!(off < 0.02, "seed {seed}, {rule:?}, pixel {i}: {cover} against {oracle}");
                worst = worst.max(off);
            }
        }
    }
    assert!(worst > 1e-5, "the two agree to {worst}: they are not two readings");
}

#[test]
fn a_shape_covers_its_own_area() {
    let total = |path: &Path| {
        let cover = coverage(path, FillRule::NonZero, Rect::new(-50, -50, 50, 50)).expect("a cover");
        cover.iter().map(|&c| f64::from(c)).sum::<f64>()
    };
    let at = Point::new(0.37, -0.81);
    let circle = Path::ellipse(at, 40.3, 29.7).expect("an ellipse");
    // Inside its curve by no more than the tolerance, so short by less than its length times that.
    let short = circle.area() - total(&circle);
    assert!((0.0..200.0 * DEFAULT_TOLERANCE).contains(&short), "{short} short");
    // Level and upright sides: along them a row's cover is one part of its height, pixel after pixel.
    let block = Path::rectangle(-20.2, -10.3, 31.7, 17.9).expect("a rectangle");
    near(total(&block), block.area(), 1e-4, "a rectangle");
    for turned in [0.0, 13.7, 45.0] {
        let star = Path::star(at, 40.0, 11.0, 7, turned).expect("a star");
        near(total(&star), star.area(), 1e-4, "a star has lines alone, so its area is exact");
        near(total(&star.reversed()), star.area(), 1e-4, "and either way round");
    }
}

#[test]
fn the_two_lobes_of_a_crossing_both_count() {
    // A bow tie whose crossing is in the middle of a pixel: two triangles, of windings 1 and -1. Their signed areas in
    // that pixel cancel; what is covered there is half of it.
    let bow = Path::build().move_to(0.5, 0.5).line_to(4.5, 4.5).line_to(4.5, 0.5).line_to(0.5, 4.5).close();
    let bow = bow.finish().expect("a path");
    for rule in RULES {
        let cover = coverage(&bow, rule, Rect::new(2, 2, 3, 3)).expect("a cover");
        assert_eq!(cover, [0.5], "{rule:?}");
    }
}

#[test]
fn an_edge_gone_over_twice_counts_once() {
    let square = Path::rectangle(0.3, 0.3, 3.4, 3.4).expect("a square");
    let rect = Rect::new(0, 0, 4, 4);
    let once = coverage(&square, FillRule::NonZero, rect).expect("a cover");
    near(f64::from(once[0]), 0.49, 1e-7, "a corner");
    let twice: Path = [&square, &square].into_iter().flat_map(|p| p.contours().iter().cloned()).collect();
    assert_eq!(coverage(&twice, FillRule::NonZero, rect).expect("a cover"), once, "drawn twice it is the same");
    assert_eq!(coverage(&twice, FillRule::EvenOdd, rect).expect("a cover"), [0.0; 16], "an even number of times");
    let back: Path = [square.clone(), square.reversed()].iter().flat_map(|p| p.contours().iter().cloned()).collect();
    assert_eq!(coverage(&back, FillRule::NonZero, rect).expect("a cover"), [0.0; 16], "once each way");
}

#[test]
fn shapes_that_share_an_edge_leave_no_seam() {
    // Two halves of one path, parted by a slanted line and a curve: every pixel along them is covered whole.
    let parted = Path::build()
        .move_to(0.0, 0.0)
        .line_to(3.3, 0.0)
        .cubic_to((6.1, 3.0), (1.2, 5.0), (5.7, 10.0))
        .line_to(0.0, 10.0)
        .close()
        .move_to(10.0, 0.0)
        .line_to(10.0, 10.0)
        .line_to(5.7, 10.0)
        .cubic_to((1.2, 5.0), (6.1, 3.0), (3.3, 0.0))
        .close()
        .finish()
        .expect("a path");
    let cover = coverage(&parted, FillRule::NonZero, Rect::new(0, 0, 10, 10)).expect("a cover");
    assert!(cover.iter().all(|&c| c == 1.0), "{cover:?}");
}

#[test]
fn a_window_gives_the_same_bits_as_the_whole() {
    let path = tangles(77, 3, 7);
    let whole = Rect::new(-90, -80, 90, 80);
    let all = coverage(&path, FillRule::NonZero, whole).expect("a cover");
    let mut next = noise(9);
    for _ in 0..40 {
        let x = whole.x0 + (next() * 170.0) as i32;
        let y = whole.y0 + (next() * 150.0) as i32;
        let window = Rect::at((x, y), 1 + (next() * 60.0) as u32, 1 + (next() * 60.0) as u32).intersect(whole);
        let part = coverage(&path, FillRule::NonZero, window).expect("a cover");
        for (i, cover) in part.iter().enumerate() {
            let (px, py) = (i as i32 % window.width() as i32 + window.x0, i as i32 / window.width() as i32 + window.y0);
            let at = (py - whole.y0) * whole.width() as i32 + px - whole.x0;
            assert_eq!(cover.to_bits(), all[at as usize].to_bits(), "({px}, {py}) in {window:?}");
        }
    }
}

#[test]
fn a_thicket_in_one_pixel_is_read_all_the_same() {
    // Two hundred combs' teeth within one pixel, past the lines whose crossings are sought.
    let teeth = 200;
    let comb: Vec<Segment> = (0..teeth)
        .flat_map(|i| {
            let x = f64::from(i) / f64::from(teeth);
            let half = x + 0.5 / f64::from(teeth);
            [(x, 0.9), (half, 0.9), (half, 0.1)].map(|(x, y)| Segment::Line(Point::new(x, y)))
        })
        .chain([Segment::Line(Point::new(1.0, 0.1))])
        .collect();
    let comb = Path::new(vec![Contour::new(Point::new(0.0, 0.1), comb, true).expect("a comb")]);
    let cover = coverage(&comb, FillRule::EvenOdd, Rect::new(0, 0, 1, 1)).expect("a cover");
    near(f64::from(cover[0]), comb.area().abs(), 0.03, "a comb");
}

#[test]
fn a_path_far_larger_than_the_canvas_is_cut_to_it() {
    let huge = Path::ellipse(Point::new(0.0, 2e9), 2e9, 2e9).expect("a circle");
    // It touches y = 0 at the middle and is level there, so below it all is covered and above it nothing.
    let cover = coverage(&huge, FillRule::NonZero, Rect::new(-2, -2, 2, 2)).expect("a cover");
    assert_eq!(cover[..8], [0.0; 8]);
    assert!(cover[8..].iter().all(|&c| c > 0.98), "{cover:?}");
    let around = Path::rectangle(-4e9, -4e9, 8e9, 8e9).expect("a rectangle");
    assert_eq!(coverage(&around, FillRule::NonZero, Rect::new(5, 5, 7, 6)).expect("a cover"), [1.0; 2]);
    let past = coverage(&around, FillRule::NonZero, Rect::new(0, 0, i32::MAX, i32::MAX)).expect_err("a refusal");
    assert!(past.to_string().contains("pixels"), "{past}");
}

#[test]
fn a_pixel_on_a_curve_is_as_near_as_said_to_what_the_curve_itself_covers() {
    // The same curves as lines 10,000 times as fine, which are the curves as far as a pixel can tell.
    let fine = |path: &Path| -> Path {
        let lines = path.flatten(DEFAULT_TOLERANCE * 1e-4).expect("lines");
        let drawn = |points: &[Point]| points[1..].iter().map(|&p| Segment::Line(p)).collect();
        lines.iter().map(|l| Contour::new(l.points[0], drawn(&l.points), true).expect("a contour")).collect()
    };
    let rect = Rect::new(-120, -120, 120, 120);
    let mut worst = 0.0f32;
    for (reach, turned) in [(3.0, 0.0), (31.7, 8.0), (118.0, 21.0), (2_000.0, 45.0)] {
        // The largest has its side through the middle of the window, at a slant.
        let (x, y) = rocketfactory_vector::turn(turned, Point::default()).apply((reach, 0.0));
        let at = if reach > 1_000.0 { Point::new(x, y) } else { Point::new(0.31, -0.17) };
        let circle = Path::ellipse(at, reach, reach).expect("a circle");
        let cover = |path: &Path| coverage(path, FillRule::NonZero, rect).expect("a cover");
        for (one, other) in cover(&circle).iter().zip(cover(&fine(&circle))) {
            worst = worst.max((one - other).abs());
        }
    }
    assert!(worst <= std::f32::consts::SQRT_2 / 64.0, "{worst} out");
    assert!(worst > 1.0 / 640.0, "{worst}: nothing was put to the proof");
}

#[test]
fn a_row_crowded_with_ends_is_read_as_the_lines_are() {
    // Bars that begin along a row and run past it, ending at heights in no order, under lines crossing it on a slant: the
    // pixels the slants pass have steps beside them at heights of their own.
    let mut next = noise(12);
    let mut contours: Vec<Contour> = (0..300)
        .flat_map(|_| {
            let (x, y) = (60.0 * next(), 0.9 * next());
            Path::rectangle(x, y, 100.0, 0.02 + 0.05 * next()).expect("a bar").contours().to_vec()
        })
        .collect();
    for i in 0..12 {
        let x = 5.0 * f64::from(i);
        let slant = [(x, -1.0), (x + 4.0, 2.0), (x + 4.5, 2.0), (x + 0.5, -1.0)];
        let drawn = slant[1..].iter().map(|&(x, y)| Segment::Line(Point::new(x, y))).collect();
        contours.push(Contour::new(Point::new(slant[0].0, slant[0].1), drawn, true).expect("a slant"));
    }
    let path: Path = contours.into_iter().collect();
    let rect = Rect::new(0, 0, 64, 1);
    for rule in RULES {
        let filled = coverage(&path, rule, rect).expect("a cover");
        for (i, (&cover, oracle)) in filled.iter().zip(read(&path, rule, rect, 4_096)).enumerate() {
            // The reading is out by up to half a level for each end and each crossing in the pixel, some twenty here.
            assert!((f64::from(cover) - oracle).abs() < 5e-3, "{rule:?}, pixel {i}: {cover} against {oracle}");
        }
    }
}
