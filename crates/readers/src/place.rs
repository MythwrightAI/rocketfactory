//! Decoded pixels put into a stack's layer a tile-sized piece at a time, so what is held beside the decoded samples is
//! one piece of colours, never a whole row of a wide image.

use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::{LayerId, Stack};

use crate::ReadError;
use crate::error::within;

/// The side of a piece, in pixels.
const PIECE: i32 = 256;

/// What is left of the bytes of tiles the stack may take ([`ReadOptions::stack_bytes`](crate::ReadOptions)).
pub(crate) struct Room(pub(crate) u64);

impl Room {
    /// Takes the tiles `rect` reaches, at `bytes` a pixel, each counted whole, or refuses.
    fn take(&mut self, stack: &Stack, rect: Rect, bytes: u64) -> Result<(), ReadError> {
        if rect.is_empty() {
            return Ok(());
        }
        let side = i64::from(stack.tile_size().side());
        let tiles = |a: i32, b: i32| ((i64::from(b) - 1).div_euclid(side) - i64::from(a).div_euclid(side) + 1) as u64;
        let asked = tiles(rect.x0, rect.x1)
            .checked_mul(tiles(rect.y0, rect.y1))
            .and_then(|tiles| tiles.checked_mul(side as u64 * side as u64 * bytes));
        self.0 -= within("bytes of tiles, with those of the layers before it", asked, self.0)?;
        Ok(())
    }
}

/// Writes `rect` of layer `id` from `colour(x, y)`, `x` and `y` counted from `rect`'s corner.
pub(crate) fn pixels(
    stack: &mut Stack,
    room: &mut Room,
    id: LayerId,
    rect: Rect,
    mut colour: impl FnMut(usize, usize) -> Rgba,
) -> Result<(), ReadError> {
    room.take(stack, rect, 8)?;
    pieces(rect, |piece| {
        let mut out = Vec::with_capacity(piece.area() as usize);
        for y in piece.y0..piece.y1 {
            for x in piece.x0..piece.x1 {
                out.push(colour((x - rect.x0) as usize, (y - rect.y0) as usize));
            }
        }
        stack.write(id, piece, &out)?;
        Ok(())
    })
}

/// Writes `rect` of layer `id`'s mask from `value(x, y)`.
pub(crate) fn mask(
    stack: &mut Stack,
    room: &mut Room,
    id: LayerId,
    rect: Rect,
    mut value: impl FnMut(usize, usize) -> f32,
) -> Result<(), ReadError> {
    room.take(stack, rect, 2)?;
    pieces(rect, |piece| {
        let mut out = Vec::with_capacity(piece.area() as usize);
        for y in piece.y0..piece.y1 {
            for x in piece.x0..piece.x1 {
                out.push(value((x - rect.x0) as usize, (y - rect.y0) as usize));
            }
        }
        stack.write_mask(id, piece, &out)?;
        Ok(())
    })
}

fn pieces(rect: Rect, mut each: impl FnMut(Rect) -> Result<(), ReadError>) -> Result<(), ReadError> {
    let mut y = rect.y0;
    while y < rect.y1 {
        let y1 = y.saturating_add(PIECE).min(rect.y1);
        let mut x = rect.x0;
        while x < rect.x1 {
            let x1 = x.saturating_add(PIECE).min(rect.x1);
            each(Rect::new(x, y, x1, y1))?;
            x = x1;
        }
        y = y1;
    }
    Ok(())
}
