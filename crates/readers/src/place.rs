//! Decoded pixels put into a stack's layer a tile-sized piece at a time, so what is held beside the decoded samples is
//! one piece of colours, never a whole row of a wide image.

use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::{LayerId, Stack, TileSize};

use crate::ReadError;
use crate::error::within;

/// The side of a piece, in pixels.
const PIECE: i32 = 256;

/// What is left of the bytes of tiles the stack may take ([`ReadOptions::stack_bytes`](crate::ReadOptions)).
pub(crate) struct Room(pub(crate) u64);

impl Room {
    /// Takes the tiles `rect` reaches, at `bytes` a pixel, each counted whole, or refuses.
    pub(crate) fn take(&mut self, tile: TileSize, rect: Rect, bytes: u64) -> Result<(), ReadError> {
        if rect.is_empty() {
            return Ok(());
        }
        self.0 -= within("bytes of tiles, with those of the layers before it", tile_bytes(tile, rect, bytes), self.0)?;
        Ok(())
    }
}

/// The bytes of tiles of `tile`'s side that `rect` reaches at `bytes` a pixel, each tile counted whole; none where the
/// sum cannot be held.
pub(crate) fn tile_bytes(tile: TileSize, rect: Rect, bytes: u64) -> Option<u64> {
    if rect.is_empty() {
        return Some(0);
    }
    let side = i64::from(tile.side());
    let tiles = |a: i32, b: i32| ((i64::from(b) - 1).div_euclid(side) - i64::from(a).div_euclid(side) + 1) as u64;
    tiles(rect.x0, rect.x1)
        .checked_mul(tiles(rect.y0, rect.y1))
        .and_then(|tiles| tiles.checked_mul(side as u64 * side as u64 * bytes))
}

/// Writes `rect` of layer `id` from `colour(x, y)`, `x` and `y` counted from `rect`'s corner.
pub(crate) fn pixels(
    stack: &mut Stack,
    id: LayerId,
    rect: Rect,
    mut colour: impl FnMut(usize, usize) -> Rgba,
) -> Result<(), ReadError> {
    pieces(stack.tile_size(), rect, |piece| {
        let mut out = crate::error::buffer(piece.area() as usize)?;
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
    id: LayerId,
    rect: Rect,
    mut value: impl FnMut(usize, usize) -> f32,
) -> Result<(), ReadError> {
    pieces(stack.tile_size(), rect, |piece| {
        let mut out = crate::error::buffer(piece.area() as usize)?;
        for y in piece.y0..piece.y1 {
            for x in piece.x0..piece.x1 {
                out.push(value((x - rect.x0) as usize, (y - rect.y0) as usize));
            }
        }
        stack.write_mask(id, piece, &out)?;
        Ok(())
    })
}

fn pieces(tile: TileSize, rect: Rect, mut each: impl FnMut(Rect) -> Result<(), ReadError>) -> Result<(), ReadError> {
    // A single-tile write lets the stack reserve the tile before changing it.
    let side = PIECE.min(tile.side() as i32);
    let next = |v: i32| v.saturating_add(side - v.rem_euclid(side));
    let mut y = rect.y0;
    while y < rect.y1 {
        let y1 = next(y).min(rect.y1);
        let mut x = rect.x0;
        while x < rect.x1 {
            let x1 = next(x).min(rect.x1);
            each(Rect::new(x, y, x1, y1))?;
            x = x1;
        }
        y = y1;
    }
    Ok(())
}

/// At most a tile's height or 4 MiB, always at least one whole row.
pub(crate) fn band_rows(line: usize) -> usize {
    ((4 << 20) / line).clamp(1, PIECE as usize)
}
