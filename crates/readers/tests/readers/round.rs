//! Each reader against the writers: what a writer wrote, read and written again.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::Rect;
use rocketfactory_formats::{
    Depth, Encoding, Level, PngOptions, PsdOptions, TiffCompression, TiffOptions, png, psd, tiff,
};
use rocketfactory_raster::{BlendMode, MaskDepth, Stack};
use rocketfactory_readers::read;

use super::{noisy, options, stack, written};

/// A picture of two layers, one in multiply and faded, over a canvas of 70 by 45.
fn picture(space: WorkingSpace) -> (Stack, Rect) {
    let mut s = stack(space);
    noisy(&mut s, 0, Rect::new(0, 0, 70, 45), 1);
    let top = noisy(&mut s, 1, Rect::new(10, 5, 60, 40), 2);
    s.set_blend(top, BlendMode::Multiply).expect("set");
    s.set_opacity(top, 0.7).expect("set");
    (s, Rect::new(0, 0, 70, 45))
}

#[test]
fn a_png_read_and_written_again_is_the_same_file_at_8_bits() {
    let (s, canvas) = picture(WorkingSpace::LinearSrgb);
    for alpha in [true, false] {
        let options_png = PngOptions { depth: Depth::Eight, alpha, level: Level::DEFAULT };
        let file = written(|to| png(&s, canvas, options_png, to));
        let back = read(&file, &options(WorkingSpace::LinearSrgb)).expect("read");
        assert_eq!(back.layers().len(), 1);
        assert_eq!(back.layers()[0].name(), "Image");
        assert_eq!(written(|to| png(&back, canvas, options_png, to)), file, "alpha {alpha}");
    }
}

/// The most two 16-bit samples of the same value may differ once it has been kept as a half float between: a half's
/// step near 1 is 2⁻¹¹, which the sRGB curve takes to at most 32 steps of 65,535.
const SIXTEEN: u16 = 32;

/// The most where a stack's working space is not the file's: a half's step of a value of 1 in the stack's space
/// (2⁻¹¹), moved to sRGB's primaries by a matrix whose rows sum to at most 1.5 in magnitude, and steepened by sRGB's
/// curve's 12.92 near black, is about 620 steps of 65,535.
const CROSSED: u16 = 620;

/// The samples of a 16-bit TIFF written raw, after its header: little-endian, in rows.
fn raw_samples(file: &[u8], count: usize) -> Vec<u16> {
    file[8..8 + count * 2].as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect()
}

#[test]
fn a_tiff_read_and_written_again_is_the_same_file_at_8_bits_and_within_a_half_floats_step_at_16() {
    for space in [WorkingSpace::LinearSrgb, WorkingSpace::DisplayP3] {
        let (s, canvas) = picture(space);
        for encoding in [Encoding::Srgb, Encoding::WorkingLinear] {
            for compression in [TiffCompression::None, TiffCompression::Deflate(Level::DEFAULT)] {
                let eight = TiffOptions { depth: Depth::Eight, alpha: true, encoding, compression };
                let file = written(|to| tiff(&s, canvas, eight, to));
                let back = read(&file, &options(space)).expect("read");
                assert_eq!(
                    written(|to| tiff(&back, canvas, eight, to)),
                    file,
                    "{space:?} {encoding:?} {compression:?}"
                );
            }
            let sixteen =
                TiffOptions { depth: Depth::Sixteen, alpha: true, encoding, compression: TiffCompression::None };
            let file = written(|to| tiff(&s, canvas, sixteen, to));
            let back = read(&file, &options(space)).expect("read");
            let again = written(|to| tiff(&back, canvas, sixteen, to));
            let count = canvas.area() as usize * 4;
            let worst =
                raw_samples(&file, count).iter().zip(raw_samples(&again, count)).map(|(a, b)| a.abs_diff(b)).max();
            let bound = if space != WorkingSpace::LinearSrgb && encoding == Encoding::Srgb { CROSSED } else { SIXTEEN };
            assert!(worst.expect("samples") <= bound, "{space:?} {encoding:?}: {worst:?} apart");
        }
    }
}

#[test]
fn a_16_bit_png_read_back_holds_its_samples_within_a_half_floats_step() {
    let (s, canvas) = picture(WorkingSpace::LinearSrgb);
    let sixteen = PngOptions { depth: Depth::Sixteen, alpha: true, level: Level::DEFAULT };
    let back = read(&written(|to| png(&s, canvas, sixteen, to)), &options(WorkingSpace::LinearSrgb)).expect("read");
    // Written again as raw TIFF, both: the same samples within the step.
    let raw = TiffOptions {
        depth: Depth::Sixteen,
        alpha: true,
        encoding: Encoding::Srgb,
        compression: TiffCompression::None,
    };
    let (a, b) = (written(|to| tiff(&s, canvas, raw, to)), written(|to| tiff(&back, canvas, raw, to)));
    let count = canvas.area() as usize * 4;
    let worst = raw_samples(&a, count).iter().zip(raw_samples(&b, count)).map(|(a, b)| a.abs_diff(b)).max();
    assert!(worst.expect("samples") <= SIXTEEN, "{worst:?} apart");
}

/// Five layers in five blend modes: faded, hidden, clipped, filled less, masked revealing and hiding, one named in
/// letters past ASCII, and one empty.
fn layered() -> (Stack, Rect) {
    let mut s = stack(WorkingSpace::LinearSrgb);
    let canvas = Rect::new(0, 0, 64, 40);
    let modes = [BlendMode::Normal, BlendMode::Screen, BlendMode::Overlay, BlendMode::Difference, BlendMode::Add];
    for (i, mode) in modes.into_iter().enumerate() {
        let id =
            noisy(&mut s, i, Rect::new(i as i32 * 4, i as i32 * 3, 40 + i as i32 * 4, 30 + i as i32), 10 + i as u64);
        s.set_blend(id, mode).expect("set");
        match i {
            1 => s.set_opacity(id, 0.4).expect("set"),
            2 => s.set_visible(id, false).expect("hidden"),
            3 => s.set_clipped(id, true).expect("clipped"),
            _ => Rect::EMPTY,
        };
        if i == 4 {
            s.set_fill(id, 0.5).expect("set");
            s.rename(id, "Ébauche, à revoir").expect("named");
        }
        if i == 1 || i == 3 {
            s.add_mask(id, MaskDepth::U8, i == 1).expect("masked");
            s.fill_mask(id, Rect::new(8, 6, 30, 20), 0.6).expect("filled");
        }
    }
    s.insert(5, "empty").expect("inserted");
    (s, canvas)
}

#[test]
fn a_layered_document_read_back_keeps_each_layer_and_writes_again_the_same_at_8_bits() {
    let (s, canvas) = layered();
    for depth in [Depth::Eight, Depth::Sixteen] {
        let file = written(|to| psd(&s, canvas, PsdOptions { depth }, to));
        let back = read(&file, &options(WorkingSpace::LinearSrgb)).expect("read");
        assert_eq!(back.layers().len(), s.layers().len(), "{depth:?}");
        for (a, b) in s.layers().iter().zip(back.layers()) {
            assert_eq!(b.name(), a.name());
            assert_eq!(b.blend(), a.blend());
            assert_eq!((b.visible(), b.clipped()), (a.visible(), a.clipped()), "{}", a.name());
            assert!((b.opacity() - a.opacity()).abs() <= 0.51 / 255.0, "{}", a.name());
            assert!((b.fill() - a.fill()).abs() <= 0.51 / 255.0, "{}", a.name());
            assert_eq!(b.mask().map(|m| m.reveals()), a.mask().map(|m| m.reveals()), "{}", a.name());
            assert_eq!(b.pixels().bounds().is_empty(), a.pixels().bounds().is_empty(), "{}", a.name());
        }
        // Everything but the composite comes out byte for byte at 8 bits. The composite is blended again in linear
        // light from the layers as read, which a file's 8-bit samples hold less closely than the stack did.
        if depth == Depth::Eight {
            let again = written(|to| psd(&back, canvas, PsdOptions { depth }, to));
            let composite = canvas.area() as usize * 4 + 2;
            assert_eq!(again.len(), file.len());
            assert_eq!(again[..again.len() - composite], file[..file.len() - composite]);
        }
    }
}

#[test]
fn a_document_written_from_a_region_off_the_origin_is_read_back_where_its_canvas_puts_it() {
    let (canvas, size) = (Rect::new(300, 290, 364, 330), Rect::new(0, 0, 64, 40));
    let mut s = stack(WorkingSpace::LinearSrgb);
    noisy(&mut s, 0, Rect::new(290, 280, 340, 320), 41);
    let masked = noisy(&mut s, 1, Rect::new(310, 300, 370, 340), 42);
    s.add_mask(masked, MaskDepth::U8, false).expect("masked");
    s.fill_mask(masked, Rect::new(315, 305, 340, 325), 0.8).expect("filled");
    for depth in [Depth::Eight, Depth::Sixteen] {
        let file = written(|to| psd(&s, canvas, PsdOptions { depth }, to));
        let back = read(&file, &options(WorkingSpace::LinearSrgb)).expect("read");
        assert_eq!(back.layers().len(), 2);
        let most = if depth == Depth::Eight { 0.51 / 255.0 } else { 1e-3 };
        for (a, b) in s.layers().iter().zip(back.layers()) {
            let tiles = Rect::new(0, 0, 64, 64);
            assert_eq!(tiles.union(b.pixels().bounds()), tiles, "no tile outside the canvas's own");
            let (was, is) = (s.read(a.id(), canvas).expect("read"), back.read(b.id(), size).expect("read"));
            assert!(was.iter().any(|p| p.a > 0.0), "something to compare");
            for (was, is) in was.iter().zip(&is) {
                assert!((was.a - is.a).abs() <= most, "{}: {was:?} read back as {is:?}", a.name());
                let far = [(was.r, is.r), (was.g, is.g), (was.b, is.b)].iter().any(|(w, i)| (w - i).abs() > 0.02);
                assert!(!far, "{}: {was:?} read back as {is:?}", a.name());
            }
        }
        let mask = |s: &Stack, rect| s.read_mask(s.layers()[1].id(), rect).expect("read");
        let pairs = mask(&s, canvas).into_iter().zip(mask(&back, size));
        assert!(pairs.into_iter().all(|(was, is)| (was - is).abs() <= 0.51 / 255.0), "{depth:?}: its mask with it");
    }
}
