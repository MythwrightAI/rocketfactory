//! The composite's CPU oracle: what the GPU's composite is to be held to.

use rocketfactory_colour::Premultiplied;
use rocketfactory_core::Rect;

use crate::Stack;

/// The visible layers of `stack` composited over transparency in `rect`, bottom first, row by row, premultiplied in
/// the stack's working space: what a display transform or a GPU pass takes next.
///
/// Each layer is blended normally ("source over"): its pixel's alpha, held to 0 to 1, times its opacity and its fill
/// is how much of it covers what is below, `out = colour × a + below × (1 − a)` on premultiplied values. A hidden
/// layer, and one whose opacity or fill is 0, adds nothing. Colours outside 0 to 1 (a 16-bit float layer's) are
/// composited as they are, never held. Computed in `f32` from the stored words, so it is the same natively and in
/// WebAssembly.
#[must_use]
pub fn composite(stack: &Stack, rect: Rect) -> Vec<Premultiplied> {
    let mut out = vec![Premultiplied::TRANSPARENT; usize::try_from(rect.area()).unwrap_or(usize::MAX)];
    for layer in stack.layers() {
        let strength = layer.opacity() * layer.fill();
        if !layer.visible() || strength == 0.0 || layer.pixels().tile_count() == 0 {
            continue;
        }
        for (below, pixel) in out.iter_mut().zip(layer.pixels().read(rect)) {
            let a = pixel.a.clamp(0.0, 1.0) * strength;
            if a == 0.0 {
                continue;
            }
            let rest = 1.0 - a;
            *below = Premultiplied {
                r: pixel.r * a + below.r * rest,
                g: pixel.g * a + below.g * rest,
                b: pixel.b * a + below.b * rest,
                a: a + below.a * rest,
            };
        }
    }
    out
}
