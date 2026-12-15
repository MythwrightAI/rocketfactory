//! What reshapes a selection, each held to an oracle written here apart from the crate's: the wand to a flood of its
//! own over the colours the stack gives, feather to the Gaussian summed in two dimensions, grow and shrink to the
//! most and least over every pixel of the disc, and a transform to bilinear sampling of the words.

use rocketfactory_core::{Limits, Rect, Refusal, linear_to_srgb};
use rocketfactory_raster::{
    Affine, Combine, Format, LayerId, MOST_SHRINK, MaskDepth, Sample, Selection, SelectionError, Shape, Stack,
    StackError, TileSize, Wand, composite, plan,
};

use super::selecting::{selection, star, words};
use super::{noise, rgba, stack};

/// A soft selection: a star, feathered a little, so its words take many values.
fn soft(side: u32) -> Selection {
    let mut s = selection(side);
    let points = star(11, (40.0, 36.0), 15, 8.0, 30.0);
    s.select(&Shape::Polygon { points, anti_alias: true }, Combine::Replace).expect("selected");
    s.select(&Shape::Rectangle(Rect::new(52, 5, 66, 13)), Combine::Add).expect("added");
    s
}

/// A stack of one layer painted in patches of a few colours, some near each other, over transparency.
fn patches() -> (Stack, LayerId) {
    let mut stack = stack(Format::F16, 32);
    let id = stack.insert(0, "patches").expect("inserted");
    let colours =
        [rgba(0.8, 0.1, 0.1, 1.0), rgba(0.78, 0.12, 0.1, 1.0), rgba(0.1, 0.2, 0.9, 1.0), rgba(0.8, 0.1, 0.1, 0.5)];
    let mut random = noise(4);
    for _ in 0..40 {
        let (x, y) = ((random() * 90.0) as i32, (random() * 70.0) as i32);
        let colour = colours[(random() * 4.0) as usize % 4];
        stack
            .fill_region(id, Rect::new(x, y, x + 3 + (random() * 14.0) as i32, y + 3 + (random() * 9.0) as i32), colour)
            .expect("filled");
    }
    stack.fill_region(id, Rect::new(10, 10, 20, 20), colours[0]).expect("filled");
    (stack, id)
}

/// The wand's rule written again: colours through the sRGB curve, each channel within `tolerance`, four-connected.
fn flooded(colours: &[[f32; 4]], width: usize, at: usize, tolerance: f32, contiguous: bool) -> Vec<bool> {
    let seen = |c: [f32; 4]| [linear_to_srgb(c[0]), linear_to_srgb(c[1]), linear_to_srgb(c[2]), c[3]];
    let seed = seen(colours[at]);
    let near: Vec<bool> =
        colours.iter().map(|c| seen(*c).iter().zip(&seed).all(|(a, b)| (a - b).abs() <= tolerance)).collect();
    if !contiguous {
        return near;
    }
    let mut taken = vec![false; near.len()];
    let mut todo = vec![at];
    while let Some(i) = todo.pop() {
        if taken[i] || !near[i] {
            continue;
        }
        taken[i] = true;
        let (x, y) = (i % width, i / width);
        if x > 0 {
            todo.push(i - 1);
        }
        if x + 1 < width {
            todo.push(i + 1);
        }
        if y > 0 {
            todo.push(i - width);
        }
        if i + width < near.len() {
            todo.push(i + width);
        }
    }
    taken
}

#[test]
fn the_wand_takes_the_colours_near_the_seeds_joined_to_it_or_anywhere() {
    let (mut stack, id) = patches();
    let within = Rect::new(-5, -3, 100, 80);
    let width = within.width() as usize;
    let at = (12, 12);
    let index = (at.1 - within.y0) as usize * width + (at.0 - within.x0) as usize;
    // A second layer half over the first, so the composite differs from the layer.
    let top = stack.insert(1, "veil").expect("inserted");
    stack.fill_region(top, Rect::new(0, 40, 100, 80), rgba(0.2, 0.9, 0.2, 0.5)).expect("veiled");
    for sample in [Sample::Layer(id), Sample::Merged] {
        let colours: Vec<[f32; 4]> = match sample {
            Sample::Layer(id) => stack.read(id, within).expect("read").iter().map(|c| [c.r, c.g, c.b, c.a]).collect(),
            Sample::Merged => composite(&stack, within)
                .expect("composited")
                .iter()
                .map(|p| p.unpremultiply())
                .map(|c| [c.r, c.g, c.b, c.a])
                .collect(),
        };
        for (tolerance, contiguous) in [(0.0, true), (0.05, true), (0.05, false), (0.3, false), (1.0, true)] {
            let mut s = selection(32);
            let wand = Wand { at, within, tolerance, contiguous, sample };
            s.wand(&stack, &wand, Combine::Replace).expect("selected");
            let want: Vec<u16> = flooded(&colours, width, index, tolerance, contiguous)
                .into_iter()
                .map(|taken| if taken { u16::MAX } else { 0 })
                .collect();
            assert_eq!(words(&s, within), want, "{sample:?} {tolerance} {contiguous}");
            let outside = [(within.x0 - 1, 10), (10, within.y1), (within.x1, within.y0)];
            assert!(outside.iter().all(|&(x, y)| s.get(x, y) == 0.0), "nothing outside the region");
        }
    }
    // At full tolerance the whole region joins, and the wand meets the standing selection as a shape does.
    let mut s = selection(32);
    s.select(&Shape::Rectangle(Rect::new(0, 0, 200, 200)), Combine::Replace).expect("selected");
    let all = Wand { at, within, tolerance: 1.0, contiguous: true, sample: Sample::Layer(id) };
    s.wand(&stack, &all, Combine::Subtract).expect("subtracted");
    assert_eq!((s.get(50, 50), s.get(150, 150)), (0.0, 1.0));
}

#[test]
fn the_wand_refuses_in_a_sentence_and_changes_nothing() {
    let (stack, id) = patches();
    let within = Rect::new(0, 0, 50, 50);
    let mut s = soft(32);
    let before = s.clone();
    let wand = |at, tolerance, sample| Wand { at, within, tolerance, contiguous: true, sample };
    let refused = [
        s.wand(&stack, &wand((60, 0), 0.1, Sample::Merged), Combine::Add),
        s.wand(&stack, &wand((5, 5), 1.5, Sample::Merged), Combine::Add),
        s.wand(&stack, &wand((5, 5), f32::NAN, Sample::Merged), Combine::Add),
        s.wand(&stack, &wand((5, 5), 0.1, Sample::Layer(LayerId(99))), Combine::Add),
        s.wand(
            &Stack::new(Format::U16, TileSize::DEFAULT, stack.working_space()),
            &wand((5, 5), 0.1, Sample::Merged),
            Combine::Add,
        ),
    ];
    assert_eq!(refused[3], Err(SelectionError::Sample(StackError::NoSuchLayer(LayerId(99)))));
    assert_eq!(refused[4], Err(SelectionError::Sample(StackError::EncodedWords)));
    for refusal in refused {
        let sentence = refusal.expect_err("refused").to_string();
        assert!(sentence.starts_with("The selection was not changed") && sentence.ends_with('.'), "{sentence}");
    }
    let mut tight = Selection::new(
        MaskDepth::U8,
        TileSize::new(32).expect("a size"),
        Limits { decompressed_bytes: 50_000, ..Limits::DEFAULT },
    );
    let refused = tight.wand(&stack, &wand((5, 5), 0.1, Sample::Layer(id)), Combine::Replace);
    assert!(matches!(refused, Err(SelectionError::PastLimit(_))), "{refused:?}");
    assert_eq!(s, before);
}

#[test]
fn feather_is_the_gaussian_of_the_selection_summed_in_two_dimensions() {
    for (radius, side) in [(5.3f32, 32), (1.0, 32), (12.0, 64)] {
        let source = soft(side);
        let mut feathered = source.clone();
        let changed = feathered.feather(radius).expect("feathered");
        let reach = radius.ceil() as i32;
        let sigma = f64::from(radius) / 3.0;
        let weight = |d: i32| (-f64::from(d * d) / (2.0 * sigma * sigma)).exp();
        let total: f64 = (-reach..=reach).map(weight).sum();
        let mut most = 0i32;
        for y in -20..90 {
            for x in -20..90 {
                let mut sum = 0.0;
                for dy in -reach..=reach {
                    for dx in -reach..=reach {
                        sum += weight(dx) * weight(dy) * f64::from(source.word(x + dx, y + dy));
                    }
                }
                let want = (sum / (total * total) + 0.5).floor() as i32;
                most = most.max((i32::from(feathered.word(x, y)) - want).abs());
                if feathered.word(x, y) != source.word(x, y) {
                    assert!(changed.contains(x, y), "radius {radius}: ({x}, {y}) changed outside {changed:?}");
                }
            }
        }
        assert!(most <= 1, "radius {radius}: a word {most} from the Gaussian");
    }
    // The background, one word everywhere, stays as it is: a hole feathered in everything.
    let mut s = selection(32);
    s.select_all();
    s.select(&Shape::Rectangle(Rect::new(100, 100, 140, 140)), Combine::Subtract).expect("cut");
    s.feather(8.0).expect("feathered");
    assert_eq!((s.get(-1_000_000, 5), s.get(119, 119), s.get(80, 120)), (1.0, 0.0, 1.0));
    assert!(s.get(100, 120) > 0.3 && s.get(100, 120) < 0.7, "{}", s.get(100, 120));
    assert!(s.bounds().x0 >= 64 && s.bounds().x1 <= 192);
    // Below half a pixel nothing changes.
    let before = s.clone();
    assert_eq!(s.feather(0.4), Ok(Rect::EMPTY));
    assert_eq!(s, before);
}

#[test]
fn grow_and_shrink_take_the_most_and_least_within_a_disc_and_one_is_the_others_inverse() {
    for (radius, side) in [(3.7f32, 32), (1.0, 32), (9.0, 32), (40.5, 64)] {
        let source = soft(side);
        let reach = radius.floor() as i32;
        let disc: Vec<(i32, i32)> = (-reach..=reach)
            .flat_map(|dy| (-reach..=reach).map(move |dx| (dx, dy)))
            .filter(|(dx, dy)| f64::from(dx * dx + dy * dy) <= f64::from(radius) * f64::from(radius))
            .collect();
        let mut grown = source.clone();
        grown.grow(radius).expect("grown");
        let mut shrunk = source.clone();
        shrunk.shrink(radius).expect("shrunk");
        let step = if reach > 20 { 6 } else { 1 };
        for y in (-50..120).step_by(step) {
            for x in (-50..120).step_by(step) {
                let around = disc.iter().map(|(dx, dy)| source.word(x + dx, y + dy));
                assert_eq!(grown.word(x, y), around.clone().max().expect("a disc"), "grow {radius} ({x}, {y})");
                assert_eq!(shrunk.word(x, y), around.min().expect("a disc"), "shrink {radius} ({x}, {y})");
            }
        }
        let mut inverse = source.clone();
        inverse.invert().expect("inverted");
        inverse.grow(radius).expect("grown");
        inverse.invert().expect("inverted");
        assert_eq!(inverse, shrunk, "radius {radius}");
    }
    // A grown square's corners are round: a pixel 7 each way from its corner is within 10 of it, and 8 each way is not.
    let mut s = selection(32);
    s.select(&Shape::Rectangle(Rect::new(50, 50, 60, 60)), Combine::Replace).expect("selected");
    s.grow(10.0).expect("grown");
    assert_eq!((s.get(40, 55), s.get(69, 55), s.get(43, 43), s.get(42, 42), s.get(39, 55)), (1.0, 1.0, 1.0, 0.0, 0.0));
}

/// The oracle's bilinear read of `selection`'s words at `(x, y)`.
fn bilinear(selection: &Selection, (x, y): (f64, f64)) -> f64 {
    let (u, v) = (x - 0.5, y - 0.5);
    let (x0, y0) = (u.floor(), v.floor());
    let (fx, fy) = (u - x0, v - y0);
    let w = |dx: i32, dy: i32| f64::from(selection.word(x0 as i32 + dx, y0 as i32 + dy));
    (w(0, 0) * (1.0 - fx) + w(1, 0) * fx) * (1.0 - fy) + (w(0, 1) * (1.0 - fx) + w(1, 1) * fx) * fy
}

#[test]
fn a_transform_resamples_the_selection_bilinearly_averaging_where_it_shrinks() {
    let rotate = Affine::rotate(0.37, (40.0, 40.0));
    let scale_up = Affine::scale(2.0, 1.5, (30.0, 30.0));
    let shrink = Affine::scale(0.25, 0.25, (0.0, 0.0)).then(Affine::translate(3.0, 7.0));
    let all = Affine::rotate(-1.1, (10.0, 60.0))
        .then(Affine::scale(1.3, 0.8, (5.0, 5.0)))
        .then(Affine::translate(-17.5, 3.25));
    for (affine, samples) in [(rotate, 1), (scale_up, 1), (shrink, 4), (all, 2)] {
        let source = soft(32);
        let mut moved = source.clone();
        moved.transform(affine).expect("transformed");
        let inverse = affine.inverse().expect("invertible");
        let mut most = 0i32;
        for y in -40..140 {
            for x in -40..140 {
                let mut sum = 0.0;
                for j in 0..samples {
                    for i in 0..samples {
                        let step = 1.0 / f64::from(samples);
                        let point =
                            (f64::from(x) + (f64::from(i) + 0.5) * step, f64::from(y) + (f64::from(j) + 0.5) * step);
                        sum += bilinear(&source, inverse.apply(point));
                    }
                }
                let want = (sum / f64::from(samples * samples) + 0.5).floor() as i32;
                most = most.max((i32::from(moved.word(x, y)) - want).abs());
            }
        }
        assert!(most <= 1, "{affine:?}: a word {most} from the oracle");
    }
}

#[test]
fn a_move_by_whole_pixels_moves_the_words_exactly_and_keeps_the_background() {
    let source = soft(32);
    let mut moved = source.clone();
    moved.transform(Affine::translate(37.0, -45.0)).expect("moved");
    let region = Rect::new(-20, -20, 100, 100);
    let shifted = Rect::new(region.x0 + 37, region.y0 - 45, region.x1 + 37, region.y1 - 45);
    assert_eq!(words(&moved, shifted), words(&source, region));
    // Moving back is the selection itself, and moving by nothing changes nothing.
    moved.transform(Affine::translate(-37.0, 45.0)).expect("moved back");
    assert_eq!(moved, source);
    assert_eq!(moved.transform(Affine::IDENTITY), Ok(Rect::EMPTY));
    // Everything but a hole, moved, is everything but the moved hole.
    let mut s = selection(32);
    s.select_all();
    s.select(&Shape::Rectangle(Rect::new(0, 0, 10, 10)), Combine::Subtract).expect("cut");
    s.transform(Affine::translate(100.0, 0.0)).expect("moved");
    assert_eq!((s.get(5, 5), s.get(105, 5), s.get(-9_999, 9_999)), (1.0, 0.0, 1.0));
    // Two small selections far apart move as two, not as the region between them.
    let mut apart = selection(32);
    apart.select(&Shape::Rectangle(Rect::new(0, 0, 5, 5)), Combine::Replace).expect("one");
    apart.select(&Shape::Rectangle(Rect::new(200_000, 90_000, 200_005, 90_005)), Combine::Add).expect("two");
    apart.transform(Affine::translate(-3.0, 2.0)).expect("moved");
    assert_eq!((apart.get(-3, 2), apart.get(199_997, 90_002), apart.get(2, 2)), (1.0, 1.0, 0.0));
    // Turning a quarter four times is the selection again, to the word.
    let mut turned = source.clone();
    for _ in 0..4 {
        turned.transform(Affine::rotate(std::f64::consts::FRAC_PI_2, (40.0, 40.0))).expect("turned");
    }
    assert_eq!(words(&turned, region), words(&source, region));
}

#[test]
fn a_transform_refuses_what_it_cannot_resample_in_a_sentence() {
    let mut s = soft(32);
    let before = s.clone();
    let refusals = [
        s.transform(Affine::scale(0.0, 1.0, (0.0, 0.0))),
        s.transform(Affine { xx: f64::NAN, ..Affine::IDENTITY }),
        s.transform(Affine::scale(1.0 / 65.0, 1.0, (0.0, 0.0))),
        s.transform(Affine::translate(f64::from(1u32 << 30), 0.0)),
        s.transform(Affine::scale(300.0, 300.0, (0.0, 0.0))),
    ];
    assert_eq!(refusals[0], Err(SelectionError::Flattens));
    assert!(matches!(refusals[2], Err(SelectionError::ShrinksTooFar { most: MOST_SHRINK, .. })));
    for refusal in refusals {
        let sentence = refusal.expect_err("refused").to_string();
        assert!(sentence.starts_with("The selection was not changed") && sentence.ends_with('.'), "{sentence}");
    }
    assert_eq!(s, before);
}

#[test]
fn the_slow_changes_give_the_same_words_on_any_number_of_threads() {
    // Where no thread can be started (WebAssembly with none), the work falls back to the calling thread.
    let (stack, id) = patches();
    let within = Rect::new(-40, -30, 140, 110);
    let mut results = Vec::new();
    for workers in [1, 3, 8] {
        let mut s = soft(32).with_workers(workers);
        assert_eq!(s.workers(), workers);
        let mut steps = Vec::new();
        s.feather(6.5).expect("feathered");
        steps.push(s.clone());
        s.grow(4.2).expect("grown");
        steps.push(s.clone());
        s.shrink(7.0).expect("shrunk");
        steps.push(s.clone());
        for (sample, contiguous) in [(Sample::Merged, true), (Sample::Layer(id), false)] {
            let wand = Wand { at: (12, 12), within, tolerance: 0.05, contiguous, sample };
            s.wand(&stack, &wand, Combine::Add).expect("selected");
            steps.push(s.clone());
        }
        results.push(steps.iter().map(|step| words(step, within)).collect::<Vec<_>>());
    }
    assert!(results[1] == results[0] && results[2] == results[0], "every step equal to the word on 1, 3 and 8 threads");
    assert!(soft(32).workers() >= 1);
}

/// A change made to `selection` held to `bytes` at once, on `workers` threads: what it said and what it left.
fn limited(
    selection: &Selection,
    bytes: u64,
    workers: usize,
    change: &dyn Fn(&mut Selection) -> Result<Rect, SelectionError>,
) -> (Result<Rect, SelectionError>, Selection) {
    let limits = Limits { decompressed_bytes: bytes, ..Limits::DEFAULT };
    let mut s = selection.clone().with_limits(limits).with_workers(workers);
    (change(&mut s), s)
}

/// The fewest bytes at once with which `change` succeeds on one thread, found by asking for what each refusal says it
/// needed; and that, at it, any number of threads succeed with the same words, and one byte under refuse alike.
fn least_bytes(
    selection: &Selection,
    what: &str,
    change: &dyn Fn(&mut Selection) -> Result<Rect, SelectionError>,
) -> u64 {
    let mut low = 1;
    loop {
        match limited(selection, low, 1, change).0 {
            Ok(_) => break,
            Err(SelectionError::PastLimit(Refusal::PastLimit { asked: Some(asked), .. })) if asked > low => low = asked,
            other => panic!("{what} at {low} bytes: {other:?}"),
        }
    }
    let (done, one) = limited(selection, low, 1, change);
    let (refused, _) = limited(selection, low - 1, 1, change);
    assert!(matches!(refused, Err(SelectionError::PastLimit(_))), "{what}: {refused:?}");
    for workers in [2, 8, 64] {
        let (result, many) = limited(selection, low, workers, change);
        assert_eq!(result, done, "{what} at the least bytes on {workers} threads");
        assert_eq!(many.mask(), one.mask(), "{what} on {workers} threads");
        assert_eq!(limited(selection, low - 1, workers, change).0, refused, "{what} a byte under on {workers} threads");
    }
    low
}

#[test]
fn threads_never_refuse_what_one_thread_does_and_a_byte_under_refuse_alike() {
    let mut s = selection(64);
    let bounds = Rect::new(0, 0, 700, 640);
    s.select(&Shape::Ellipse { bounds, anti_alias: true }, Combine::Replace).expect("selected");
    least_bytes(&s, "feather", &|s| s.feather(40.0));
    least_bytes(&s, "grow", &|s| s.grow(40.0));
    least_bytes(&s, "shrink", &|s| s.shrink(40.0));
}

#[test]
fn the_merged_wand_counts_each_threads_composite_by_the_buffers_its_plan_holds() {
    // A layer at the top, and the same layer within eight groups of opacity 0.9, none folded into its parent.
    let paint = |stack: &mut Stack, parent: Option<LayerId>| {
        let id = stack.insert_layer(parent, 0, "paint").expect("inserted");
        stack.fill_region(id, Rect::new(0, 40, 32, 300), rgba(0.2, 0.6, 0.3, 1.0)).expect("filled");
    };
    let mut flat = stack(Format::F16, 32);
    paint(&mut flat, None);
    let mut nested = stack(Format::F16, 32);
    let mut parent = None;
    for depth in 0..8 {
        let group = nested.insert_group(parent, 0, &format!("group {depth}")).expect("a group");
        nested.set_opacity(group, 0.9).expect("set");
        parent = Some(group);
    }
    paint(&mut nested, parent);
    let within = Rect::new(0, 0, 32, 512);
    let wand = Wand { at: (5, 100), within, tolerance: 0.05, contiguous: true, sample: Sample::Merged };
    let buffers = |stack: &Stack| plan(stack, within).expect("planned").buffers() as u64;
    assert!(buffers(&nested) > buffers(&flat), "the groups are not folded away");
    let blank = selection(32);
    let least_flat = least_bytes(&blank, "the wand, flat", &|s| s.wand(&flat, &wand, Combine::Replace));
    let least_nested = least_bytes(&blank, "the wand, nested", &|s| s.wand(&nested, &wand, Combine::Replace));
    // One thread holds a tile's composite: 16 bytes a pixel for each buffer of its plan.
    assert_eq!(least_nested - least_flat, 32 * 32 * 16 * (buffers(&nested) - buffers(&flat)));
}

#[test]
fn a_held_tile_is_its_pixels_until_the_tile_is_written_and_gone_once_no_selection_has_them() {
    let mut s = soft(32);
    let key = (1, 1);
    let feather = s.plan_feather(3.0).expect("laid out").expect("a radius");
    let held = feather.held(key).expect("a tile of each pixel's word");
    assert!(feather.held((40, 40)).is_none(), "a tile not stored is one word, not held");
    // Planned again, or from a copy, the tile's pixels are the same pixels.
    let copy = s.clone();
    assert_eq!(copy.plan_feather(5.0).expect("laid out").expect("a radius").held(key), Some(held.clone()));
    // Written, the tile is new pixels; the copy keeps the old ones.
    s.select(&Shape::Rectangle(Rect::new(34, 34, 36, 36)), Combine::Add).expect("added");
    let written = s.plan_feather(3.0).expect("laid out").expect("a radius").held(key).expect("held");
    assert_ne!(written, held);
    assert!(held.alive());
    drop((copy, feather));
    assert!(!held.alive(), "no selection has the old pixels");
}
