//! Nothing that changes the picture is passed over with no word: each file here is whole and allowed by its format, and
//! holds one thing the readers do not read. It is refused by name, or it is shown to change nothing.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba, srgb_to_linear};
use rocketfactory_formats::{Crc32, Depth, PngOptions, png};
use rocketfactory_raster::Stack;
use rocketfactory_readers::psd::{HARMLESS, NEUTRAL};
use rocketfactory_readers::{ReadError, read};

use super::built::{Layer, document, flat, fractions, information, short, small_tiff};
use super::{noisy, options, stack, written};

/// Why `file` is refused, in its sentence.
fn refusal(file: &[u8]) -> String {
    let said = read(file, &options(WorkingSpace::LinearSrgb)).expect_err("refused").to_string();
    assert!(said.starts_with("The file was not read: ") && said.ends_with('.') && !said.contains('\n'), "{said}");
    said
}

fn opened(file: &[u8]) -> Stack {
    read(file, &options(WorkingSpace::LinearSrgb)).unwrap_or_else(|why| panic!("{why}"))
}

/// The document of `layer` alone, as a writer counts it: its count negative, its composite's fourth channel transparency.
fn of(layer: &Layer) -> Vec<u8> {
    document(&information(layer, -1), &[], 4)
}

#[test]
fn a_layers_block_of_any_key_not_known_harmless_is_refused_by_its_name() {
    // The plain layer is read, so each refusal below is for the block.
    assert_eq!(opened(&of(&Layer::plain())).layers().len(), 1);
    // Adjustments old and new, effects, vector masks, kinds of layer, and keys no one has given a meaning.
    let keys: [&[u8; 4]; 34] = [
        b"blwh", b"clrL", b"hue ", b"hue2", b"levl", b"curv", b"brit", b"blnc", b"vibA", b"expA", b"mixr", b"selc",
        b"nvrt", b"post", b"thrs", b"grdm", b"phfl", b"CgEd", b"SoCo", b"GdFl", b"PtFl", b"lfx2", b"lrFX", b"lmfx",
        b"vmsk", b"vsms", b"SoLd", b"PlLd", b"TySh", b"FEid", b"artb", b"vstk", b"zzzz", b"new1",
    ];
    for key in keys {
        let said = refusal(&of(&Layer::with(key, &[0; 8])));
        assert!(said.contains(&format!("named \"{}\"", key.escape_ascii())), "{said}");
    }
    // A name that is not letters is still one line of them.
    assert!(refusal(&of(&Layer::with(b"a\n\"\xff", &[]))).contains(r#"named "a\n\"\xff""#));
}

#[test]
fn a_layers_harmless_blocks_are_passed_over_and_a_yes_or_no_one_only_where_it_changes_nothing() {
    let plain = opened(&of(&Layer::plain()));
    let same = |file: &[u8], what: &str| {
        let got = opened(file);
        let all = Rect::new(0, 0, 2, 1);
        let read = |s: &Stack| s.read(s.layers()[0].id(), all).expect("read");
        assert_eq!(read(&got), read(&plain), "{what}");
        assert_eq!((got.layers()[0].name(), got.layers()[0].fill()), ("a", 1.0), "{what}");
    };
    for key in HARMLESS {
        same(&of(&Layer::with(key, &[1, 2, 3, 4, 5, 6, 7, 8])), &key.escape_ascii().to_string());
    }
    for (key, neutral, _) in NEUTRAL {
        let name = key.escape_ascii().to_string();
        same(&of(&Layer::with(key, &[neutral, 0, 0, 0])), &name);
        assert!(refusal(&of(&Layer::with(key, &[1 - neutral, 0, 0, 0]))).contains(&name));
    }
    // A divider that divides nothing, and restrictions of no channel; and each where it says something.
    same(&of(&Layer::with(b"lsct", &[0, 0, 0, 0])), "lsct");
    same(&of(&Layer::with(b"brst", &[])), "brst");
    for kind in 1..=3 {
        assert!(refusal(&of(&Layer::with(b"lsct", &[0, 0, 0, kind]))).contains("a group, by the block named \"lsct\""));
    }
    assert!(refusal(&of(&Layer::with(b"brst", &[0, 0, 0, 1]))).contains("brst"));
    // Blocks padded past their lengths, to two bytes or to four, are read past whole.
    let padded = Layer { blocks: vec![(*b"lyid", vec![0, 0, 0, 1, 9], 3), (*b"lnsr", vec![1], 1)], ..Layer::plain() };
    same(&of(&padded), "padded");
}

#[test]
fn a_layer_shown_over_some_greys_only_is_refused_and_one_shown_over_all_is_read() {
    let all = [0, 0, 255, 255].repeat(10);
    opened(&of(&Layer { ranges: all.clone(), ..Layer::plain() }));
    for at in 0..all.len() {
        let mut some = all.clone();
        some[at] ^= 1;
        assert!(refusal(&of(&Layer { ranges: some, ..Layer::plain() })).contains("blending ranges"), "byte {at}");
    }
    assert!(refusal(&of(&Layer { ranges: all[..6].to_vec(), ..Layer::plain() })).contains("blending ranges"));
}

#[test]
fn a_mask_with_a_density_a_feather_or_a_second_mask_is_refused_and_so_is_one_turned_off() {
    // Its edges, its colour outside them, its flags and two bytes of padding.
    let mask = |flags: u8, more: &[u8]| {
        let mut data: Vec<u8> = [0i32, 0, 1, 2].iter().flat_map(|edge| edge.to_be_bytes()).collect();
        data.extend([255, flags]);
        data.extend(more);
        of(&Layer { mask: data, ..Layer::plain() })
    };
    let read = opened(&mask(0, &[0, 0]));
    let id = read.layers()[0].id();
    assert_eq!(read.read_mask(id, Rect::new(0, 0, 2, 1)).expect("read"), [1.0, 0.0]);
    // Parameters: that a density follows, and it, a half; that a feather does, and it, as eight bytes.
    assert!(refusal(&mask(0x10, &[1, 128])).contains("a density or a feather"));
    assert!(refusal(&mask(0x10, &[2, 64, 20, 0, 0, 0, 0, 0, 0])).contains("a density or a feather"));
    assert!(refusal(&mask(0x02, &[0, 0])).contains("turned off"));
    for flags in [0x01, 0x04, 0x08, 0x20] {
        assert!(refusal(&mask(flags, &[0, 0])).contains("mask flags"), "{flags}");
    }
    assert!(refusal(&mask(0, &[0; 18])).contains("a second mask"));
    // And a layer whose pixels are not its picture.
    assert!(refusal(&of(&Layer { flags: 0x18, ..Layer::plain() })).contains("layer's flags"));
}

/// A mask's data: its edges, the layer's own; white outside them; its flags, and two bytes of padding.
fn plain_mask() -> Vec<u8> {
    let mut data: Vec<u8> = [0i32, 0, 1, 2].iter().flat_map(|edge| edge.to_be_bytes()).collect();
    data.extend([255, 0, 0, 0]);
    data
}

#[test]
fn a_composite_compressed_as_zip_is_refused_beside_layers_and_without_them() {
    for (file, channels) in [(of(&Layer::plain()), 4), (document(&[], &[], 3), 3)] {
        opened(&file);
        // Two pixels a channel, after the compression's two bytes.
        let at = file.len() - 2 * channels - 2;
        for zip in [2, 3] {
            let mut zipped = file.clone();
            zipped[at + 1] = zip;
            assert!(refusal(&zipped).contains("composite compression (zip)"), "{channels} channels, {zip}");
            // Nor is one with nothing after that word, which named a composite and brought none.
            assert!(refusal(&zipped[..at + 2]).contains("composite compression (zip)"));
        }
    }
}

#[test]
fn a_mask_with_no_channel_is_refused_and_so_is_a_channel_with_no_mask() {
    opened(&of(&Layer { mask: plain_mask(), ..Layer::plain() }));
    let bare = Layer { mask: plain_mask(), channels: Some(vec![-1, 0, 1, 2]), ..Layer::plain() };
    assert!(refusal(&of(&bare)).contains("a mask and no mask's channel"));
    let stray = Layer { channels: Some(vec![-1, 0, 1, 2, -2]), ..Layer::plain() };
    assert!(refusal(&of(&stray)).contains("a mask's channel and no mask"));
    // A layer with no alpha is one that is opaque, as the format's own backgrounds are: that is said by its leaving out.
    let opaque = opened(&of(&Layer { channels: Some(vec![0, 1, 2]), ..Layer::plain() }));
    let pixels = opaque.read(opaque.layers()[0].id(), Rect::new(0, 0, 2, 1)).expect("read");
    assert!(pixels.iter().all(|pixel| pixel.a == 1.0));
}

#[test]
fn a_channel_listed_twice_is_refused_whichever_it_is() {
    for id in [-2, -1, 0, 1, 2] {
        let mut ids = vec![-1, 0, 1, 2, -2];
        opened(&of(&Layer { mask: plain_mask(), channels: Some(ids.clone()), ..Layer::plain() }));
        ids.push(id);
        let twice = Layer { mask: plain_mask(), channels: Some(ids), ..Layer::plain() };
        assert!(refusal(&of(&twice)).contains("one of its channels twice"), "channel {id}");
    }
}

#[test]
fn a_block_or_a_field_given_twice_is_refused_and_not_one_of_them_taken() {
    // Two fills, two names, and two of a block that changes nothing: which is meant is not said.
    let fill = |v: u8| (*b"iOpa", vec![v, 0, 0, 0], 0);
    let name = |v: u8| (*b"luni", vec![0, 0, 0, 1, 0, v], 2);
    let number = (*b"lyid", vec![0, 0, 0, 1], 0);
    opened(&of(&Layer { blocks: vec![fill(128), name(b'b'), number.clone()], ..Layer::plain() }));
    for twice in
        [vec![fill(128), fill(255)], vec![name(b'b'), number.clone(), name(b'c')], vec![number.clone(), number]]
    {
        assert!(refusal(&of(&Layer { blocks: twice, ..Layer::plain() })).contains("two tagged blocks of one key"));
    }
    // A TIFF's width given twice, and its first kept, would be another picture than its second says.
    let twice = small_tiff(vec![super::built::longs(256, &[1])]);
    assert!(refusal(&twice).contains("gives a field twice"));
}

#[test]
fn a_block_cut_short_or_layers_past_the_count_are_refused_and_not_passed_over_as_padding() {
    // A layer's block of effects named, with less than its length and data after it: too short to be read as a block.
    let layer = information(&Layer::plain(), -1);
    let extra = layer.windows(4).position(|w| w == [0, 0, 0, 12]).expect("the extra data's length");
    for cut in [&b"8BIMlfx2"[..], b"8BIMlfx2\0\0\0", b"8BIM"] {
        let mut short = layer.clone();
        short[extra + 3] += cut.len() as u8;
        short.splice(extra + 16..extra + 16, cut.iter().copied());
        assert!(refusal(&document(&short, &[], 4)).contains("ends within a tagged block"), "{cut:?}");
    }
    // The document's own, the same: a whole document whose layer and mask information is a few bytes longer.
    let whole = document(&layer, &[], 4);
    let section = 26 + 4 + 4;
    let length = u32::from_be_bytes(whole[section..section + 4].try_into().expect("four"));
    let longer = |more: &[u8]| {
        let mut file = whole.clone();
        file[section..section + 4].copy_from_slice(&(length + more.len() as u32).to_be_bytes());
        let end = section + 4 + length as usize;
        file.splice(end..end, more.iter().copied());
        file
    };
    opened(&longer(&[0; 6]));
    assert!(refusal(&longer(b"8BIMLr32")).contains("ends within a tagged block"));
    // Layers after the last the count says there are.
    let mut more = layer.clone();
    more.extend(b"more");
    assert!(refusal(&document(&more, &[], 4)).contains("goes on after its last layer's channels"));
}

#[test]
fn a_document_of_no_layers_is_its_red_green_and_blue_opaque() {
    for packed in [false, true] {
        let back = opened(&flat(3, packed));
        assert_eq!((back.layers().len(), back.layers()[0].name()), (1, "Image"));
        let pixels = back.read(back.layers()[0].id(), Rect::new(0, 0, 5, 3)).expect("read");
        for (i, pixel) in pixels.iter().enumerate() {
            let (x, y) = (i as u16 % 5, i as u16 / 5);
            let sample = |c: u16| if y == 2 { 200 + c } else { 10 * c + 7 * x + 50 * y };
            let want = [0, 1, 2].map(|c| srgb_to_linear(f32::from(sample(c)) / 255.0));
            let Rgba { r, g, b, a } = *pixel;
            assert_eq!(a, 1.0, "opaque");
            assert!([r, g, b].iter().zip(want).all(|(got, want)| (got - want).abs() <= 1e-3), "({x}, {y}): {pixel:?}");
        }
    }
    // The two kept as the fuzzer's seeds are these.
    assert!(flat(3, false) == include_bytes!("../../fuzz/corpus/psd/composite-rgb-8-raw.psd"));
    assert!(flat(3, true) == include_bytes!("../../fuzz/corpus/psd/composite-rgb-8-packed.psd"));
}

#[test]
fn a_saved_selection_is_never_read_as_transparency_nor_dropped() {
    // With no layers, nothing says a fourth channel is transparency: it is a saved selection, or a spot colour's.
    for channels in [4, 5] {
        for packed in [false, true] {
            assert!(refusal(&flat(channels, packed)).contains("saved selections or spot colours"));
        }
    }
    // With layers, a negative count says the fourth is, or the document's own block does; a fifth is more than that.
    let layer = |count| information(&Layer::plain(), count);
    opened(&document(&layer(-1), &[], 4));
    opened(&document(&layer(1), &[(*b"Mtrn", Vec::new(), 0)], 4));
    opened(&document(&layer(1), &[], 3));
    for file in [document(&layer(1), &[], 4), document(&layer(-1), &[], 5)] {
        assert!(refusal(&file).contains("saved selections or spot colours"));
    }
}

#[test]
fn a_documents_blocks_are_read_past_however_they_are_padded_and_layers_found_after_them() {
    for (data, padding) in [(vec![1; 5], 3), (vec![1; 5], 1), (vec![1; 5], 0), (vec![1; 6], 2), (vec![1; 8], 0)] {
        let tail = [(*b"Patt", data.clone(), padding), (*b"Lr16", information(&Layer::plain(), -1), 0)];
        let back = opened(&document(&[], &tail, 4));
        assert_eq!(back.layers()[0].name(), "a", "{} bytes and {padding} of padding", data.len());
    }
    let layers = information(&Layer::plain(), -1);
    let twice = document(&layers, &[(*b"Lr16", layers.clone(), 0)], 4);
    assert!(refusal(&twice).contains("gives its layers twice"));
    assert!(refusal(&document(&[], &[(*b"Layr", layers, 0)], 4)).contains("named \"Layr\""));
}

#[test]
fn a_tiff_whose_fields_say_other_colours_or_bits_the_other_way_round_is_refused() {
    opened(&small_tiff(Vec::new()));
    // sRGB's own, said, change nothing.
    let white = [3127, 3290];
    let primaries = [6400, 3300, 3000, 6000, 1500, 600];
    opened(&small_tiff(vec![short(266, 1), fractions(318, &white), fractions(319, &primaries)]));
    // Rec.2020's primaries, D50's white, a fraction over nothing, too few, bits from the lowest, and a curve of any kind.
    let wide = [7080, 2920, 1700, 7970, 1310, 460];
    assert!(refusal(&small_tiff(vec![fractions(319, &wide)])).contains("primaries other than sRGB's"));
    assert!(refusal(&small_tiff(vec![fractions(318, &[3457, 3585])])).contains("white point other than sRGB's"));
    assert!(refusal(&small_tiff(vec![fractions(318, &white[..1])])).contains("white point other than sRGB's"));
    let over_nothing = (318, 5, 2, [0u8; 16].to_vec());
    assert!(refusal(&small_tiff(vec![over_nothing])).contains("white point other than sRGB's"));
    assert!(refusal(&small_tiff(vec![short(266, 2)])).contains("fill order"));
    assert!(refusal(&small_tiff(vec![(301, 3, 256, vec![0; 512])])).contains("transfer function"));
}

#[test]
fn a_png_whose_chunks_say_other_colours_or_transparency_apart_is_refused() {
    let mut s = stack(WorkingSpace::LinearSrgb);
    noisy(&mut s, 0, Rect::new(0, 0, 4, 4), 9);
    let opaque = PngOptions { depth: Depth::Eight, alpha: false, ..PngOptions::default() };
    let file = written(|to| png(&s, Rect::new(0, 0, 4, 4), opaque, to));
    let with = |kind: &[u8; 4], data: &[u8]| {
        let mut out = file[..33].to_vec();
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(kind);
        out.extend(data);
        out.extend(Crc32::new().update(kind).update(data).value().to_be_bytes());
        out.extend(&file[33..]);
        out
    };
    // sRGB by its code points is what the samples are; Rec.2020 with PQ is not, nor a narrow range, nor half a chunk.
    opened(&with(b"cICP", &[1, 13, 0, 1]));
    for points in [&[9, 16, 0, 1][..], &[1, 13, 0, 0], &[1, 13]] {
        assert!(refusal(&with(b"cICP", points)).contains("named \"cICP\""));
    }
    let clear = read(&with(b"tRNS", &[0, 200, 0, 100, 0, 50]), &options(WorkingSpace::LinearSrgb));
    assert!(matches!(clear, Err(ReadError::Unread { name: [b't', b'R', b'N', b'S'], .. })), "{clear:?}");
}
