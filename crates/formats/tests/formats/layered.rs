//! The layered writer's files read back: header, profile, each layer's record and channels against the oracle, the
//! composite against the PNG writer's and, laid over white, against values worked by hand, a region off the origin, a
//! PackBits row worked by hand, and its refusals.

use std::io::Cursor;

use rocketfactory_colour::{Profile, RgbProfileSpec};
use rocketfactory_core::{Format, Limits, Rect, identify, srgb_to_linear};
use rocketfactory_formats::limits::{PsdHeader, PsdLimits};
use rocketfactory_formats::{Depth, PngOptions, PsdOptions, WriteError, png, psd};
use rocketfactory_raster::{
    Adjustment, BlendMode, Format as Words, HueSaturation, MaskDepth, Stack, StackError, TileSize,
};

use super::read::{layered::read, png::read as read_png};
use super::{noisy, rgba, srgb, stack, written};

/// The format's key for each mode, in `BlendMode::ALL`'s order.
const KEYS: [&[u8; 4]; 17] = [
    b"norm", b"mul ", b"scrn", b"over", b"hLit", b"sLit", b"dark", b"lite", b"idiv", b"div ", b"diff", b"smud",
    b"hue ", b"sat ", b"colr", b"lum ", b"lddg",
];

/// A stack of seventeen layers, one in each blend mode, some faded, hidden, clipped, filled less or masked.
fn layered() -> (Stack, Rect) {
    let mut stack = stack();
    let canvas = Rect::new(0, 0, 80, 50);
    for (i, mode) in BlendMode::ALL.into_iter().enumerate() {
        let place = Rect::new(i as i32 * 3, i as i32 * 2, 40 + i as i32 * 2, 30 + i as i32);
        let id = noisy(&mut stack, i, place, 100 + i as u64);
        stack.set_blend(id, mode).expect("set");
        stack.rename(id, if i == 3 { "Ébauche, à revoir" } else { mode.name() }).expect("named");
        if i % 4 == 1 {
            stack.set_opacity(id, 0.25 + i as f32 / 40.0).expect("set");
        }
        if i % 5 == 2 {
            stack.set_visible(id, false).expect("hidden");
        }
        if i % 6 == 3 {
            stack.set_clipped(id, true).expect("clipped");
        }
        if i == 7 {
            stack.set_fill(id, 0.5).expect("set");
        }
        if i % 7 == 4 {
            stack.add_mask(id, MaskDepth::U8, i == 4).expect("masked");
            stack.fill_mask(id, Rect::new(10, 10, 30, 20), 0.6).expect("filled");
        }
    }
    (stack, canvas)
}

#[test]
fn a_layered_document_has_its_header_profile_and_a_record_for_each_layer() {
    let (stack, canvas) = layered();
    for depth in [Depth::Eight, Depth::Sixteen] {
        let bytes = written(|to| psd(&stack, canvas, PsdOptions { depth }, to));
        assert_eq!(identify(&bytes), Ok(Format::Psd));
        let file = read(&bytes);
        assert_eq!(
            (file.channels, file.height, file.width, u32::from(file.depth), file.mode),
            (4, 50, 80, depth.bits(), 3)
        );
        assert_eq!(
            file.resources[&1039],
            Profile::matrix_shaper(&RgbProfileSpec::ASSUMED_SRGB).expect("a profile").bytes()
        );
        assert_eq!((file.count, file.in_lr16), (-17, depth == Depth::Sixteen), "records in Lr16 for 16 bits");
        let limits = PsdLimits::DEFAULT;
        let header =
            PsdHeader { version: 1, channels: file.channels, height: 50, width: 80, depth: file.depth, mode: 3 };
        assert_eq!(
            limits.header(header),
            Ok(80 * 50 * 4 * u64::from(file.depth / 8)),
            "the limits take what is written"
        );
        assert_eq!(limits.layers(file.count), Ok(17));
        for ((layer, entry), (key, mode)) in file.layers.iter().zip(stack.layers()).zip(KEYS.iter().zip(BlendMode::ALL))
        {
            assert_eq!(&layer.key, *key, "{mode:?}");
            let bounds = entry.pixels().bounds().intersect(canvas);
            assert_eq!(layer.edges, [bounds.y0, bounds.x0, bounds.y1, bounds.x1]);
            assert_eq!(layer.opacity, Depth::Eight.quantise(entry.opacity()) as u8);
            assert_eq!((layer.clipping, layer.flags), (u8::from(entry.clipped()), if entry.visible() { 0 } else { 2 }));
            let ascii: String = entry.name().chars().map(|c| if c.is_ascii() { c } else { '?' }).collect();
            assert_eq!(layer.name, ascii.as_bytes());
            let units: Vec<u16> = entry.name().encode_utf16().collect();
            let mut luni = (units.len() as u32).to_be_bytes().to_vec();
            units.iter().for_each(|u| luni.extend(u.to_be_bytes()));
            luni.resize(luni.len().div_ceil(4) * 4, 0);
            assert_eq!(layer.blocks[b"luni"], luni);
            let fill = layer.blocks.get(b"iOpa").map(|b| b[0]);
            assert_eq!(fill, (entry.fill() < 1.0).then(|| Depth::Eight.quantise(entry.fill()) as u8));
            match entry.mask() {
                None => assert!(layer.mask.is_none()),
                Some(mask) => assert_eq!(layer.mask, Some((layer.edges, if mask.reveals() { 255 } else { 0 }))),
            }
            limits.layer(layer.edges, layer.channels.len() as u16, file.depth).expect("the limits take each layer");
            for (declared, row) in &layer.packed_rows {
                limits.packed_row(*declared, *row).expect("every coded row within PackBits's most");
            }
        }
    }
}

#[test]
fn a_layers_channels_are_its_pixels_through_the_srgb_curve_and_its_mask() {
    let (stack, canvas) = layered();
    for depth in [Depth::Eight, Depth::Sixteen] {
        let file = read(&written(|to| psd(&stack, canvas, PsdOptions { depth }, to)));
        for (layer, entry) in file.layers.iter().zip(stack.layers()) {
            let [top, left, bottom, right] = layer.edges;
            let place = Rect::new(left, top, right, bottom);
            let pixels = stack.read(entry.id(), place).expect("read");
            let ids: Vec<i16> = layer.channels.iter().map(|(id, _, _)| *id).collect();
            assert_eq!(ids, if entry.mask().is_some() { vec![-1, 0, 1, 2, -2] } else { vec![-1, 0, 1, 2] });
            for (id, compression, values) in &layer.channels {
                assert_eq!(*compression, u16::from(depth == Depth::Eight), "PackBits in 8 bits, raw in 16");
                let want: Vec<u16> = match id {
                    -2 => {
                        stack.read_mask(entry.id(), place).expect("read").iter().map(|v| depth.quantise(*v)).collect()
                    }
                    -1 => pixels.iter().map(|p| depth.quantise(p.a)).collect(),
                    c => pixels.iter().map(|p| srgb([p.r, p.g, p.b][*c as usize], depth)).collect(),
                };
                assert_eq!(values, &want, "channel {id} of {}", entry.name());
            }
        }
        // The composite is the PNG writer's, channel by channel: in 16 bits as it is, in 8 laid over white by its
        // alpha, within the PNG's own rounding.
        let png = read_png(&written(|to| png(&stack, canvas, PngOptions { depth, ..PngOptions::default() }, to)));
        for (c, channel) in file.composite.iter().enumerate() {
            for (got, pixel) in channel.iter().zip(png.samples.as_chunks::<4>().0) {
                let (straight, alpha) = (f32::from(pixel[c]), f32::from(pixel[3]));
                if depth == Depth::Sixteen || c == 3 || alpha == 255.0 {
                    assert_eq!(*got, pixel[c], "composite channel {c} at {depth:?}");
                } else {
                    let over = straight * alpha / 255.0 + 255.0 - alpha;
                    assert!((f32::from(*got) - over).abs() <= 1.0, "composite channel {c}: {got} of {pixel:?}");
                }
            }
        }
    }
}

#[test]
fn an_eight_bit_composite_is_laid_over_white_as_worked_by_hand_and_its_layers_stay_straight() {
    let mut stack = stack();
    let id = stack.insert(0, "parts").expect("inserted");
    // Black at 128 of 255; red at a fifth; the grey that is 128 at a fifth; and nothing.
    let grey = srgb_to_linear(128.0 / 255.0);
    let half = 128.0 / 255.0;
    let pixels =
        [rgba(0.0, 0.0, 0.0, half), rgba(1.0, 0.0, 0.0, 0.2), rgba(grey, grey, grey, 0.2), rgba(0.0, 0.0, 0.0, 0.0)];
    let region = Rect::new(0, 0, 4, 1);
    stack.write(id, region, &pixels).expect("written");
    let file = read(&written(|to| psd(&stack, region, PsdOptions { depth: Depth::Eight }, to)));
    // Alpha 128, 51, 51 and 0, and white under each by what is left: 255 - 128 = 127 under black; 204 under red, whose
    // own 51 makes 255; 204 + 128 / 5 = 229.6 for the grey; and white where there is nothing.
    assert_eq!(file.composite, [[127, 255, 230, 255], [127, 204, 230, 255], [127, 204, 230, 255], [128, 51, 51, 0]]);
    let layer: Vec<&[u16]> = file.layers[0].channels.iter().map(|(_, _, values)| &values[..4]).collect();
    assert_eq!(layer, [[128, 51, 51, 0], [0, 255, 128, 0], [0, 0, 128, 0], [0, 0, 128, 0]], "straight");
    // In 16 bits the composite is straight: what its readers do with white there is not known (the decision says so).
    let file = read(&written(|to| psd(&stack, region, PsdOptions::default(), to)));
    assert_eq!([0, 1, 3].map(|i| file.composite[0][i]), [0, 65_535, 0]);
    assert!(file.composite[0][2].abs_diff(32_896) <= 8, "the grey, as near as a 16-bit float layer holds it");
}

#[test]
fn a_region_off_the_origin_is_a_document_whose_layers_lie_where_they_were_on_it() {
    // The same picture twice, at the origin and moved by whole tiles, each written from its own corner, is one file.
    let drawn = |at: (i32, i32)| {
        let place = |r: Rect| Rect::new(r.x0 + at.0, r.y0 + at.1, r.x1 + at.0, r.y1 + at.1);
        let mut stack = stack();
        noisy(&mut stack, 0, place(Rect::new(0, 0, 100, 70)), 5);
        let masked = noisy(&mut stack, 1, place(Rect::new(40, 33, 90, 60)), 6);
        stack.add_mask(masked, MaskDepth::U8, true).expect("masked");
        stack.fill_mask(masked, place(Rect::new(50, 40, 70, 50)), 0.4).expect("filled");
        // A layer wholly outside the region is kept, empty.
        noisy(&mut stack, 2, place(Rect::new(256, 256, 260, 260)), 7);
        (stack, place(Rect::new(10, 20, 90, 66)))
    };
    for depth in [Depth::Eight, Depth::Sixteen] {
        let at = |corner| {
            let (stack, region) = drawn(corner);
            written(|to| psd(&stack, region, PsdOptions { depth }, to))
        };
        let file = read(&at((0, 0)));
        assert_eq!((file.width, file.height), (80, 46));
        // The second layer's tiles are 32 to 96 by 32 to 64, so 22 to 80 by 12 to 44 of a canvas begun at (10, 20).
        assert_eq!(file.layers.iter().map(|l| l.edges).collect::<Vec<_>>(), [[0, 0, 46, 80], [12, 22, 44, 80], [0; 4]]);
        assert_eq!(file.layers[1].mask, Some(([12, 22, 44, 80], 255)), "its mask with it");
        for corner in [(320, 320), (-640, -96)] {
            assert!(at(corner) == at((0, 0)), "{depth:?}: moved by {corner:?}");
        }
    }
    // The corner the council tried: a layer over it from (300, 300) lies on the canvas from its own corner.
    let mut stack = stack();
    noisy(&mut stack, 0, Rect::new(300, 300, 500, 500), 8);
    let file = read(&written(|to| psd(&stack, Rect::new(300, 300, 500, 500), PsdOptions::default(), to)));
    assert_eq!((file.width, file.height, file.layers[0].edges), (200, 200, [0, 0, 200, 200]));
}

#[test]
fn a_solid_row_is_packed_as_worked_by_hand() {
    let mut stack = stack();
    let id = stack.insert(0, "red").expect("inserted");
    stack.fill_region(id, Rect::new(0, 0, 300, 2), rgba(1.0, 0.0, 0.0, 1.0)).expect("filled");
    let file = read(&written(|to| psd(&stack, Rect::new(0, 0, 300, 2), PsdOptions { depth: Depth::Eight }, to)));
    // 300 bytes of 255: a repeat of 128 (header 1 − 128, 0x81), another, and one of 44 (1 − 44, 0xD5).
    let rows = &file.layers[0].packed_rows;
    assert_eq!(rows[..2], [(6, 300), (6, 300)], "two rows of six bytes each");
    assert_eq!(super::read::layered::unpack(&[0x81, 255, 0x81, 255, 0xD5, 255]), vec![255; 300]);
    let red = &file.layers[0].channels[1].2;
    assert!(red.iter().all(|v| *v == 255) && red.len() == 600);
}

#[test]
fn more_layers_than_the_format_counts_are_refused_before_anything_is_written() {
    let mut stack = stack().with_limits(Limits { layers: 40_000, ..Limits::DEFAULT });
    for place in 0..=i16::MAX as usize {
        stack.insert(place, "").expect("inserted");
    }
    let mut cursor = Cursor::new(Vec::new());
    let refused = psd(&stack, Rect::new(0, 0, 1, 1), PsdOptions::default(), &mut cursor).expect_err("refused");
    assert_eq!(refused, WriteError::LayerCount(32_768));
    assert!(refused.to_string().ends_with("at most 32767 layers, and the stack has 32768."), "{refused}");
    assert!(cursor.into_inner().is_empty());
}

#[test]
fn a_layered_document_is_refused_in_a_sentence_before_anything_is_written() {
    let mut grouped = stack();
    let group = grouped.insert_group(None, 0, "group").expect("inserted");
    let mut adjusted = stack();
    let adjustment = adjusted
        .insert_adjustment(None, 0, "hue", Adjustment::HueSaturation(HueSaturation::IDENTITY))
        .expect("inserted");
    let mut words = Stack::new(Words::U16, TileSize::DEFAULT, grouped.working_space());
    words.insert(0, "words").expect("inserted");
    let options = PsdOptions::default();
    let mut cursor = Cursor::new(Vec::new());
    let canvas = Rect::new(0, 0, 10, 10);
    let refusals = [
        psd(&grouped, canvas, options, &mut cursor),
        psd(&adjusted, canvas, options, &mut cursor),
        psd(&grouped, Rect::new(0, 0, 30_001, 1), options, &mut cursor),
        psd(&words, canvas, options, &mut cursor),
        psd(&grouped, Rect::new(3, 3, 3, 3), options, &mut cursor),
        psd(&stack(), canvas, options, &mut cursor),
    ];
    assert_eq!(refusals[0], Err(WriteError::NotAPixelLayer(group)));
    assert_eq!(refusals[1], Err(WriteError::NotAPixelLayer(adjustment)));
    assert!(matches!(refusals[2], Err(WriteError::TooLarge { most: 30_000, .. })));
    assert_eq!(refusals[3], Err(WriteError::Stack(StackError::EncodedWords)));
    assert_eq!(refusals[5], Err(WriteError::LayerCount(0)), "with no layers nothing says the composite is clear");
    assert!(cursor.into_inner().is_empty(), "nothing was written for a refusal");
    for refusal in refusals {
        let sentence = refusal.expect_err("refused").to_string();
        assert!(sentence.starts_with("Nothing was written") && sentence.ends_with('.'), "{sentence}");
    }
}
