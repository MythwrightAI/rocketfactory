//! The composite's CPU oracle: what the GPU's composite is to be held to.

use rocketfactory_colour::Premultiplied;
use rocketfactory_core::Rect;

use crate::{Format, Stack, StackError};

/// The visible layers of `stack` composited over transparency in `rect`, bottom first, row by row, premultiplied in
/// the stack's working space: what a display transform or a GPU pass takes next.
///
/// Each layer is blended normally ("source over"): its pixel's alpha, held to 0 to 1, times its opacity and its fill
/// is how much of it covers what is below, `out = colour × a + below × (1 − a)` on premultiplied values. A hidden
/// layer, and one whose opacity or fill is 0, adds nothing. Colours outside 0 to 1 are composited as they are, never
/// held. Each layer is blended straight from its tiles, a tile at a time, so the one buffer allocated is the result.
/// Computed in `f32` from the stored words, so it is the same natively and in WebAssembly.
///
/// # Errors
///
/// [`StackError::PastLimit`] where `rect` passes the stack's pixels in one change or the result's bytes (16 a pixel)
/// its decompressed bytes, refused before anything is allocated: at the default 1 GiB, an 8192 square is the most
/// composited at once, and a larger document is composited a region at a time. [`StackError::EncodedWords`] for a
/// stack in [`Format::U16`], whose words are in its file's encoding, which the stack cannot yet name (decision 0008).
pub fn composite(stack: &Stack, rect: Rect) -> Result<Vec<Premultiplied>, StackError> {
    if stack.format() == Format::U16 {
        return Err(StackError::EncodedWords);
    }
    let pixels = stack.region(rect, std::mem::size_of::<Premultiplied>() as u64)?;
    let mut out = vec![Premultiplied::TRANSPARENT; pixels];
    let format = stack.format();
    for layer in stack.layers() {
        let strength = layer.opacity() * layer.fill();
        if !layer.visible() || strength == 0.0 {
            continue;
        }
        // A pixel where no tile is stored is transparent, and covers nothing: it is passed over.
        layer.pixels().visit(rect, |i, words| {
            let pixel = format.load(words);
            let a = pixel.a.clamp(0.0, 1.0) * strength;
            if a == 0.0 {
                return;
            }
            let (below, rest) = (out[i], 1.0 - a);
            out[i] = Premultiplied {
                r: pixel.r * a + below.r * rest,
                g: pixel.g * a + below.g * rest,
                b: pixel.b * a + below.b * rest,
                a: a + below.a * rest,
            };
        });
    }
    Ok(out)
}
