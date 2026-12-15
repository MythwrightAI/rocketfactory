//! Masks, clipping and groups in the composite, each held to its arithmetic worked by hand.

use rocketfactory_colour::Premultiplied;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::{BlendMode, Document, Format, LayerId, MaskDepth, Op, Stack, composite, plan};

use super::{noise, rgba, stack};

const AT: Rect = Rect::new(4, 4, 5, 5);

fn at(stack: &Stack) -> [f32; 4] {
    composite(stack, AT).expect("composited")[0].to_array()
}

#[track_caller]
fn close(got: [f32; 4], want: [f32; 4]) {
    assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 2.0e-6), "{got:?}, wanted {want:?}");
}

fn stored(format: Format, c: Rgba) -> Rgba {
    format.load(format.store(c))
}

/// A base layer of grey, and a layer above it, each filled over 0..32.
fn two_layers(top: Rgba) -> (Stack, LayerId, LayerId) {
    let mut stack = stack(Format::F16, 32);
    let base = stack.insert(0, "base").expect("inserted");
    let layer = stack.insert(1, "top").expect("inserted");
    stack.fill_region(base, Rect::new(0, 0, 32, 32), rgba(0.5, 0.5, 0.5, 1.0)).expect("filled");
    stack.fill_region(layer, Rect::new(0, 0, 32, 32), top).expect("filled");
    (stack, base, layer)
}

#[test]
fn a_mask_keeps_8_or_16_bits_sparsely_and_shows_or_hides_where_never_written() {
    for (depth, step) in [(MaskDepth::U8, 1.0 / 255.0), (MaskDepth::U16, 1.0 / 65535.0)] {
        let (mut stack, _, layer) = two_layers(rgba(1.0, 0.0, 0.0, 1.0));
        stack.add_mask(layer, depth, true).expect("a mask");
        let mask = stack.layer(layer).and_then(|l| l.mask()).expect("the mask");
        assert!(mask.reveals() && mask.tile_count() == 0 && mask.get(1000, -1000) == 1.0);
        stack.fill_mask(layer, Rect::new(0, 0, 40, 40), 0.3).expect("filled");
        stack.write_mask(layer, Rect::new(1, 1, 3, 2), &[0.1, 2.0]).expect("written");
        let mask = stack.layer(layer).and_then(|l| l.mask()).expect("the mask");
        // 0..40 covers tile (0, 0) whole, but it was written after; it and three cut tiles are stored.
        assert_eq!(mask.tile_count(), 4, "{depth:?}");
        assert!((mask.get(20, 20) - 0.3).abs() <= step / 2.0);
        assert!((mask.get(1, 1) - 0.1).abs() <= step / 2.0 && mask.get(2, 1) == 1.0, "held to 1");
        assert_eq!(stack.read_mask(layer, Rect::new(39, 39, 41, 40)), Ok(vec![mask.get(39, 39), 1.0]));
        // Written back to showing everything, every tile is let go.
        stack.fill_mask(layer, Rect::new(-10, -10, 70, 70), 1.0).expect("filled");
        assert_eq!(stack.layer(layer).and_then(|l| l.mask()).expect("the mask").tile_count(), 0);
        // A mask that hides all hides where never written.
        stack.add_mask(layer, depth, false).expect("a new mask");
        let mask = stack.layer(layer).and_then(|l| l.mask()).expect("the mask");
        assert!(!mask.reveals() && mask.get(3, 3) == 0.0);
    }
    // An 8-bit mask tile is a byte a pixel, a 16-bit one two, and the document counts them.
    let (stack, _, layer) = two_layers(rgba(1.0, 0.0, 0.0, 1.0));
    let mut document = Document::new(stack);
    for (depth, bytes) in [(MaskDepth::U8, 32 * 32), (MaskDepth::U16, 2 * 32 * 32)] {
        document.change("Mask", |s| s.add_mask(layer, depth, true)).expect("a mask");
        let before = document.memory();
        document.change("Paint", |s| s.write_mask(layer, Rect::new(0, 0, 2, 1), &[0.2, 0.4])).expect("written");
        let after = document.memory();
        assert_eq!((after.mask_tiles - before.mask_tiles, after.mask_bytes - before.mask_bytes), (1, bytes));
    }
}

#[test]
fn a_layer_mask_scales_its_pixels_alpha() {
    let top = rgba(0.9, 0.2, 0.1, 0.8);
    let (mut stack, _, layer) = two_layers(top);
    stack.set_blend(layer, BlendMode::Screen).expect("set");
    stack.set_opacity(layer, 0.5).expect("set");
    stack.add_mask(layer, MaskDepth::U16, true).expect("a mask");
    stack.fill_mask(layer, Rect::new(0, 0, 32, 32), 0.6).expect("filled");
    let m = stack.layer(layer).and_then(|l| l.mask()).expect("the mask").get(4, 4);
    let (grey, top) = (stored(Format::F16, rgba(0.5, 0.5, 0.5, 1.0)), stored(Format::F16, top));
    let below = BlendMode::Normal.over(Premultiplied::TRANSPARENT, grey, 1.0);
    let want = BlendMode::Screen.over(below, Rgba { a: top.a * m, ..top }, 0.5).to_array();
    close(at(&stack), want);
    // A mask hiding all hides the layer.
    stack.add_mask(layer, MaskDepth::U8, false).expect("a hiding mask");
    close(at(&stack), below.to_array());
}

#[test]
fn a_pass_through_group_at_full_opacity_is_its_entries_composited_in_place() {
    let mut flat = stack(Format::F16, 32);
    let mut grouped = flat.clone();
    let colours = [rgba(0.5, 0.5, 0.5, 1.0), rgba(0.9, 0.3, 0.2, 0.7), rgba(0.1, 0.8, 0.6, 0.5)];
    let modes = [BlendMode::Normal, BlendMode::Multiply, BlendMode::SoftLight];
    let group = grouped.insert_group(None, 0, "group").expect("inserted");
    for (i, (colour, mode)) in colours.into_iter().zip(modes).enumerate() {
        let a = flat.insert(i, "layer").expect("inserted");
        let b = if i == 0 { grouped.insert(0, "layer") } else { grouped.insert_layer(Some(group), i - 1, "layer") }
            .expect("inserted");
        for (stack, id) in [(&mut flat, a), (&mut grouped, b)] {
            stack.fill_region(id, Rect::new(0, 0, 32, 32), colour).expect("filled");
            stack.set_blend(id, mode).expect("set");
        }
    }
    assert_eq!(composite(&grouped, Rect::new(0, 0, 32, 32)), composite(&flat, Rect::new(0, 0, 32, 32)));
    // Isolated, the multiply inside has nothing of its own group below it to multiply, so the result differs.
    grouped.set_pass_through(group, false).expect("isolated");
    assert_ne!(at(&grouped), at(&flat));
}

#[test]
fn an_isolated_group_composites_its_entries_alone_then_blends_the_result_in_its_mode() {
    let (mut stack, _, top) = two_layers(rgba(0.8, 0.4, 0.2, 1.0));
    let group = stack.insert_group(None, 2, "group").expect("inserted");
    stack.set_pass_through(group, false).expect("isolated");
    stack.move_into(top, Some(group), 0).expect("moved in");
    stack.set_blend(top, BlendMode::Multiply).expect("set");
    stack.set_blend(group, BlendMode::Screen).expect("set");
    stack.set_opacity(group, 0.5).expect("set");
    stack.add_mask(group, MaskDepth::U8, true).expect("a mask");
    stack.fill_mask(group, Rect::new(0, 0, 32, 32), 0.5).expect("filled");
    let m = MaskDepth::U8.decode(MaskDepth::U8.encode(0.5));
    let (grey, top) = (stored(Format::F16, rgba(0.5, 0.5, 0.5, 1.0)), stored(Format::F16, rgba(0.8, 0.4, 0.2, 1.0)));
    let below = BlendMode::Normal.over(Premultiplied::TRANSPARENT, grey, 1.0);
    // Inside, multiply over nothing is the layer itself; the group then screens it, by half, through half a mask.
    let inside = BlendMode::Multiply.over(Premultiplied::TRANSPARENT, top, 1.0);
    let result = Rgba { r: inside.r / inside.a, g: inside.g / inside.a, b: inside.b / inside.a, a: inside.a * m };
    close(at(&stack), BlendMode::Screen.over(below, result, 0.5).to_array());
}

#[test]
fn a_pass_through_groups_opacity_and_mask_move_between_before_and_after_it() {
    let (mut stack, _, top) = two_layers(rgba(0.8, 0.4, 0.2, 1.0));
    let group = stack.insert_group(None, 2, "group").expect("inserted");
    stack.move_into(top, Some(group), 0).expect("moved in");
    stack.set_blend(top, BlendMode::Difference).expect("set");
    let after = at(&stack);
    stack.set_visible(group, false).expect("hidden");
    let before = at(&stack);
    stack.set_visible(group, true).expect("shown");
    stack.set_opacity(group, 0.6).expect("set");
    stack.add_mask(group, MaskDepth::U16, true).expect("a mask");
    stack.fill_mask(group, Rect::new(0, 0, 32, 32), 0.5).expect("filled");
    let t = 0.6 * MaskDepth::U16.decode(MaskDepth::U16.encode(0.5));
    close(at(&stack), [0, 1, 2, 3].map(|k| before[k] + (after[k] - before[k]) * t));
    assert!(matches!(plan(&stack, AT).expect("a plan").ops().last(), Some(Op::Mix { .. })));
}

#[test]
fn a_clipped_layer_shows_only_where_its_base_is_the_bases_opacity_holding_both() {
    let mut stack = stack(Format::F16, 32);
    let backdrop = stack.insert(0, "backdrop").expect("inserted");
    let base = stack.insert(1, "base").expect("inserted");
    let clipped = stack.insert(2, "clipped").expect("inserted");
    stack.fill_region(backdrop, Rect::new(0, 0, 32, 32), rgba(0.2, 0.2, 0.2, 1.0)).expect("filled");
    // The base covers the left half alone, at alpha 0.8; the clipped layer covers everything.
    stack.fill_region(base, Rect::new(0, 0, 16, 32), rgba(0.9, 0.9, 0.1, 0.8)).expect("filled");
    stack.fill_region(clipped, Rect::new(0, 0, 32, 32), rgba(0.1, 0.5, 0.9, 1.0)).expect("filled");
    stack.set_clipped(clipped, true).expect("clipped");
    stack.set_blend(clipped, BlendMode::Overlay).expect("set");
    stack.set_opacity(clipped, 0.7).expect("set");
    stack.set_fill(base, 0.5).expect("set");
    stack.set_opacity(base, 0.9).expect("set");
    stack.set_blend(base, BlendMode::Multiply).expect("set");
    let f = |c| stored(Format::F16, c);
    let below = BlendMode::Normal.over(Premultiplied::TRANSPARENT, f(rgba(0.2, 0.2, 0.2, 1.0)), 1.0);
    // The set: the base at its fill alone, the clipped layer atop it, then the set in the base's mode at its opacity.
    let set = BlendMode::Normal.over(Premultiplied::TRANSPARENT, f(rgba(0.9, 0.9, 0.1, 0.8)), 0.5);
    let set = BlendMode::Overlay.atop(set, f(rgba(0.1, 0.5, 0.9, 1.0)), 0.7);
    let done = Rgba { r: set.r / set.a, g: set.g / set.a, b: set.b / set.a, a: set.a };
    close(at(&stack), BlendMode::Multiply.over(below, done, 0.9).to_array());
    // Where the base is not, the clipped layer is not either.
    close(composite(&stack, Rect::new(20, 4, 21, 5)).expect("composited")[0].to_array(), below.to_array());
    // A hidden base hides what is clipped to it.
    stack.set_visible(base, false).expect("hidden");
    close(at(&stack), below.to_array());
}

#[test]
fn a_clipped_layer_with_no_layer_below_it_is_drawn_unclipped() {
    let mut stack = stack(Format::F16, 32);
    let group = stack.insert_group(None, 0, "group").expect("inserted");
    let alone = stack.insert(1, "alone").expect("inserted");
    let inside = stack.insert_layer(Some(group), 0, "first in its group").expect("inserted");
    for id in [alone, inside] {
        stack.fill_region(id, Rect::new(0, 0, 32, 32), rgba(0.3, 0.6, 0.9, 0.5)).expect("filled");
    }
    let unclipped = at(&stack);
    stack.set_clipped(alone, true).expect("clipped");
    stack.set_clipped(inside, true).expect("clipped");
    assert_eq!(at(&stack), unclipped);
}

#[test]
fn a_stack_of_layers_alone_composites_as_raster_2_to_the_bit() {
    let mut stack = stack(Format::F16, 32);
    let mut next = noise(35);
    let rect = Rect::new(-8, -8, 40, 40);
    for (i, mode) in BlendMode::ALL.into_iter().enumerate() {
        let id = stack.insert(i, "layer").expect("inserted");
        let pixels: Vec<_> = (0..rect.area()).map(|_| rgba(next() * 1.2 - 0.1, next(), next(), next())).collect();
        stack.write(id, rect, &pixels).expect("written");
        stack.set_blend(id, mode).expect("set");
        stack.set_opacity(id, 0.3 + 0.7 * next()).expect("set");
        stack.set_fill(id, 0.5 + 0.5 * next()).expect("set");
    }
    let mut want = vec![Premultiplied::TRANSPARENT; rect.area() as usize];
    for layer in stack.layers() {
        for (below, pixel) in want.iter_mut().zip(stack.read(layer.id(), rect).expect("read")) {
            *below = layer.blend().over(*below, pixel, layer.opacity() * layer.fill());
        }
    }
    assert_eq!(composite(&stack, rect), Ok(want));
}

#[test]
fn a_plan_is_held_to_the_buffers_it_needs_at_once_and_uses_them_again() {
    use rocketfactory_core::{Limits, Refusal};
    use rocketfactory_raster::StackError;
    // 64 × 64 pixels at 16 bytes is 64 KiB a buffer; the limit allows two.
    let limits = Limits { decompressed_bytes: 2 * 64 * 64 * 16, tiles: 4, ..Limits::DEFAULT };
    let mut stack = stack(Format::F16, 32).with_limits(limits);
    let rect = Rect::new(0, 0, 64, 64);
    let outer = stack.insert_group(None, 0, "outer").expect("inserted");
    let first = stack.insert_layer(Some(outer), 0, "first").expect("inserted");
    stack.fill_region(first, rect, rgba(0.5, 0.5, 0.5, 1.0)).expect("filled");
    stack.set_opacity(outer, 0.5).expect("set");
    // One group: two buffers at once, within the limit.
    assert_eq!(plan(&stack, rect).expect("within").buffers(), 2);
    // Two groups side by side use the second buffer in turn: still two.
    let second = stack.insert_group(None, 1, "second").expect("inserted");
    stack.set_pass_through(second, false).expect("isolated");
    let inside = stack.insert_layer(Some(second), 0, "inside").expect("inserted");
    stack.fill_region(inside, rect, rgba(0.9, 0.1, 0.1, 0.5)).expect("filled");
    let two = plan(&stack, rect).expect("within");
    assert_eq!(two.buffers(), 2);
    assert!(two.ops().contains(&Op::Clear { dst: 1 }), "the buffer used again is cleared first");
    // One group inside another needs three at once: past the limit, refused before allocating.
    stack.move_into(second, Some(outer), 1).expect("nested");
    assert_eq!(
        plan(&stack, rect).map(|plan| plan.buffers()),
        Err(StackError::PastLimit(Refusal::PastLimit {
            what: "bytes of pixels",
            asked: Some(3 * 64 * 64 * 16),
            limit: 2 * 64 * 64 * 16
        }))
    );
    assert!(composite(&stack, Rect::new(0, 0, 32, 32)).is_ok(), "a smaller region is composited");
    // A mask is read within the limits, and a mask at its limit of tiles may be filled back to its empty value.
    stack.add_mask(first, MaskDepth::U8, true).expect("a mask");
    stack.fill_mask(first, Rect::new(1, 1, 63, 63), 0.5).expect("four tiles");
    assert!(stack.fill_mask(first, Rect::new(64, 0, 65, 1), 0.5).is_err(), "a fifth");
    stack.fill_mask(first, Rect::new(0, 0, 96, 96), 1.0).expect("back to showing all, at the limit");
    assert!(matches!(stack.read_mask(first, Rect::new(0, 0, 1 << 15, 1 << 15)), Err(StackError::PastLimit(_))));
}

#[test]
fn a_mask_change_is_held_to_the_bytes_of_tiles_it_may_write() {
    use rocketfactory_core::{Limits, Refusal};
    use rocketfactory_raster::StackError;
    // A mask tile of 32 is written as a word a pixel, then kept as a byte: 3 KiB a tile. 32 KiB allows ten.
    let limits = Limits { decompressed_bytes: 32 * 1024, ..Limits::DEFAULT };
    let mut stack = stack(Format::F16, 32).with_limits(limits);
    let layer = stack.insert(0, "layer").expect("inserted");
    stack.add_mask(layer, MaskDepth::U8, true).expect("a mask");
    let thin = Rect::new(0, 0, 640, 1);
    assert!(matches!(
        stack.fill_mask(layer, thin, 0.5),
        Err(StackError::PastLimit(Refusal::PastLimit { what: "bytes of tiles", .. }))
    ));
    assert_eq!(stack.layer(layer).and_then(|l| l.mask()).expect("the mask").tile_count(), 0, "nothing made");
    // Filling with what the mask holds where it was never written writes nothing, however thin and long.
    stack.fill_mask(layer, thin, 1.0).expect("nothing to write");
    // Whole tiles are set as one value; a write reaches its tiles pixel by pixel: ten within the bytes, eleven not.
    stack.fill_mask(layer, Rect::new(0, 0, 640, 64), 0.25).expect("whole tiles");
    stack.write_mask(layer, Rect::new(0, 100, 320, 101), &[0.5; 320]).expect("ten tiles");
    assert!(stack.write_mask(layer, Rect::new(0, 100, 352, 101), &[0.5; 352]).is_err(), "eleven");
}
