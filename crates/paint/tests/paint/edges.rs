//! A smudge stroke coming into the region across each side and each corner (the council's finding on ed20747): what
//! it reads from beyond the region is the region's nearest pixel, and the painting is held to a smudge written out
//! plainly over the whole region, with no patches.

use rocketfactory_colour::Premultiplied;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_paint::{Brush, Dab, Painting, Sample, Stroke, Tool};

use crate::{noisy, words};

/// The region the strokes are held to, inside a layer of noise that runs well past it on every side. Its edges are
/// set against the painting's patches of 64 so that a pixel on each edge is in a patch of its own (60 to 63, and 256
/// or 192 alone), which a dab reaching in only so far never makes.
const REGION: Rect = Rect { x0: 60, y0: 60, x1: 257, y1: 193 };

/// The eight ways into the region, heading in across the left, right, top and bottom sides, and the top-left,
/// top-right, bottom-left and bottom-right corners.
const WAYS: [(f32, f32); 8] =
    [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)];

/// A stroke heading `way` from 240 pixels outside the region in. Its first dab inside falls 50 pixels in from a side
/// it crosses (45 each way from a corner it crosses), the dab a step of 120 before it laid wholly outside, so that at
/// a spacing of 2 on a radius of 30 the first dab the region sees reads from 120 pixels beyond its edge.
fn inward(brush: &Brush, way: (f32, f32)) -> Vec<Dab> {
    let r = REGION;
    let across = |v: f32, lo: i32, hi: i32, depth: f32| match v {
        v if v > 0.0 => lo as f32 + depth,
        v if v < 0.0 => hi as f32 - depth,
        _ => (lo + hi) as f32 / 2.0,
    };
    let depth = if way.0 != 0.0 && way.1 != 0.0 { 45.0 } else { 50.0 };
    let first = (across(way.0, r.x0, r.x1, depth), across(way.1, r.y0, r.y1, depth));
    let unit = 1.0 / way.0.hypot(way.1);
    let (ux, uy) = (way.0 * unit, way.1 * unit);
    let mut stroke = Stroke::new(brush.clone()).expect("a brush");
    let mut dabs = stroke.push(Sample::at(first.0 - 240.0 * ux, first.1 - 240.0 * uy, 0.0)).expect("outside");
    dabs.extend(stroke.push(Sample::at(first.0 + 60.0 * ux, first.1 + 60.0 * uy, 40.0)).expect("inside"));
    dabs
}

/// The smudge written out plainly: the whole region premultiplied, each dab reading the region as the dabs before
/// left it, bilinearly, a read beyond the region taking its nearest pixel.
fn plainly(before: &[Rgba], dabs: &[Dab], strength_times_flow: impl Fn(&Dab) -> f32) -> Vec<Rgba> {
    let (w, h) = (REGION.width() as i32, REGION.height() as i32);
    let mut work: Vec<[f32; 4]> = before.iter().map(|p| Premultiplied::from(*p).to_array()).collect();
    let mut moved = vec![false; work.len()];
    for dab in dabs {
        let (dx, dy) = dab.shift();
        if (dx, dy) == (0.0, 0.0) {
            continue;
        }
        let at = |work: &[[f32; 4]], x: f32, y: f32| {
            let (x, y) = ((x as i32 - REGION.x0).clamp(0, w - 1), (y as i32 - REGION.y0).clamp(0, h - 1));
            work[(y * w + x) as usize]
        };
        let read = work.clone();
        let area = dab.bounds().intersect(REGION);
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let c = dab.coverage(x, y);
                let k = strength_times_flow(dab) * c;
                if c <= 0.0 || k <= 0.0 {
                    continue;
                }
                let (sx, sy) = (x as f32 - dx, y as f32 - dy);
                let (x0, y0) = (sx.floor(), sy.floor());
                let (fx, fy) = (sx - x0, sy - y0);
                let (a, b) = (at(&read, x0, y0), at(&read, x0 + 1.0, y0));
                let (e, f) = (at(&read, x0, y0 + 1.0), at(&read, x0 + 1.0, y0 + 1.0));
                let i = ((y - REGION.y0) * w + x - REGION.x0) as usize;
                for ch in 0..4 {
                    let top = a[ch] + (b[ch] - a[ch]) * fx;
                    let bottom = e[ch] + (f[ch] - e[ch]) * fx;
                    let carried = top + (bottom - top) * fy;
                    work[i][ch] += (carried - work[i][ch]) * k;
                }
                moved[i] = true;
            }
        }
    }
    work.iter()
        .zip(moved)
        .zip(before)
        .map(|((p, m), b)| if m { Premultiplied { r: p[0], g: p[1], b: p[2], a: p[3] }.unpremultiply() } else { *b })
        .collect()
}

/// The stroke coming in `way` at the usual spacing and at a wide one, whose first step into the region reads from far
/// beyond it, held to the plain smudge.
fn coming_in(way: (f32, f32)) {
    let (stack, id) = noisy(Rect::new(-300, -300, 500, 450), 23);
    let before = stack.read(id, REGION).expect("read");
    for spacing in [0.125, 2.0] {
        let brush =
            Brush { spacing, hardness: 0.4, ..Brush::paint([0.0; 3], 30.0) }.doing(Tool::Smudge { strength: 0.8 });
        let dabs = inward(&brush, way);
        let mut painting = Painting::begin(&stack, id, &brush, None, REGION).expect("begun");
        painting.apply(&dabs).expect("applied");
        let got = painting.pixels(REGION).expect("shown");
        let want = plainly(&before, &dabs, Dab::flow);
        let off = got.iter().zip(&want).filter(|(g, w)| words(**g) != words(**w)).count();
        assert_eq!(off, 0, "spacing {spacing}, coming in {way:?}: {off} pixels differ from the plain smudge");
        assert!(got.iter().zip(&before).any(|(g, b)| words(*g) != words(*b)), "{way:?} moved nothing");
    }
}

#[test]
fn a_smudge_coming_in_across_the_left_side_reads_the_regions_nearest_pixel_beyond_it() {
    coming_in(WAYS[0]);
}

#[test]
fn a_smudge_coming_in_across_the_right_side_reads_the_regions_nearest_pixel_beyond_it() {
    coming_in(WAYS[1]);
}

#[test]
fn a_smudge_coming_in_across_the_top_reads_the_regions_nearest_pixel_beyond_it() {
    coming_in(WAYS[2]);
}

#[test]
fn a_smudge_coming_in_across_the_bottom_reads_the_regions_nearest_pixel_beyond_it() {
    coming_in(WAYS[3]);
}

#[test]
fn a_smudge_coming_in_across_the_top_left_corner_reads_the_regions_nearest_pixel_beyond_it() {
    coming_in(WAYS[4]);
}

#[test]
fn a_smudge_coming_in_across_the_top_right_corner_reads_the_regions_nearest_pixel_beyond_it() {
    coming_in(WAYS[5]);
}

#[test]
fn a_smudge_coming_in_across_the_bottom_left_corner_reads_the_regions_nearest_pixel_beyond_it() {
    coming_in(WAYS[6]);
}

#[test]
fn a_smudge_coming_in_across_the_bottom_right_corner_reads_the_regions_nearest_pixel_beyond_it() {
    coming_in(WAYS[7]);
}
