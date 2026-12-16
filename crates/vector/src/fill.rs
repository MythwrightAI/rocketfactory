//! Paths filled into raster's tiles: into a pixel layer, shape over shape, and into a mask.
//!
//! A page is filled a tile at a time, over core's executor: each tile is read once, every shape that reaches it is laid
//! over it in order, and it is written once. So ten thousand small shapes cost their own pixels and a page's tiles, and
//! not ten thousand writes; and a shape's lines are made once, whatever it reaches. The tiles are the stack's own, so a
//! tile written whole is never read back from a spill to be overwritten.
//!
//! Colours are laid as raster's layers are: the Normal blend mode, in the stack's linear working space, on premultiplied
//! values, each pixel's alpha scaled by how much of it the path covers (`coverage` says how exactly).

use std::collections::BTreeMap;

use rocketfactory_colour::Premultiplied;
use rocketfactory_core::{Limits, Rect, Refusal, Rgba, parallel};
use rocketfactory_raster::{BlendMode, Format, LayerId, Stack, StackError, Stored, TileSize};

use crate::coverage::{Outline, Room};
use crate::{FillError, FillRule, Path};

/// How far a line may stray from its curve when a path is filled, in pixels: 1/64, so a pixel on the edge of a curve is
/// within 1/64 of the area the curve itself covers in it, and nearly always far nearer.
const TOLERANCE: f64 = crate::DEFAULT_TOLERANCE;

/// A path to fill, in canvas pixels, and what with.
#[derive(Clone, Copy, Debug)]
pub struct Fill<'a> {
    /// The path, in canvas pixels, a pixel's edges on whole numbers; open contours are filled as if closed.
    pub path: &'a Path,
    /// Which of its windings are filled.
    pub rule: FillRule,
    /// The colour, straight alpha, in the stack's working space.
    pub colour: Rgba,
}

/// Fills `fills` into layer `layer` of `stack`, the first lowest, each over what is there; only `canvas` (the document's
/// bounds) is drawn on. Returns the region that changed. Refused, it changes nothing.
///
/// # Errors
///
/// [`FillError::Colour`] for a colour that is not finite, [`FillError::Path`] for a path that takes too many lines,
/// [`FillError::EncodedWords`] for a stack of a 16-bit file's own words, [`FillError::Layer`] for a layer that is not
/// there, not a pixel layer or locked, and [`FillError::PastLimit`] where the region, the tiles or what is held at once
/// would pass the stack's limits.
pub fn fill(stack: &mut Stack, layer: LayerId, canvas: Rect, fills: &[Fill<'_>]) -> Result<Rect, FillError> {
    if stack.format() != Format::F16 {
        return Err(FillError::EncodedWords);
    }
    // Asked first with nothing to write, so a layer that cannot be drawn on is refused before any work.
    stack.clone().write(layer, Rect::EMPTY, &[]).map_err(FillError::layer)?;
    for fill in fills {
        let Rgba { r, g, b, a } = fill.colour;
        if ![r, g, b, a].iter().all(|v| v.is_finite()) {
            return Err(FillError::Colour);
        }
    }
    let limits = stack.limits();
    let outlines = outlines(fills, canvas, limits)?;
    let bounds = outlines.iter().map(|outline| outline.as_ref().map_or(Rect::EMPTY, Outline::bounds));
    let page = Page::new(bounds, stack.tile_size(), limits)?;
    let region = page.region;

    let mut drawn = stack.clone();
    for batch in page.batches(limits, size_of::<Rgba>() + size_of::<Premultiplied>())? {
        let before = &*stack;
        let tiles = parallel::map(batch, parallel::workers(), |(rect, over)| {
            let mut tile = Tile::read(before, layer, *rect)?;
            let (mut room, mut runs) = (Room::default(), Vec::new());
            for &i in over {
                let (Some(outline), Some(fill)) = (&outlines[i as usize], fills.get(i as usize)) else { continue };
                runs.clear();
                outline.cover(fill.rule, *rect, &mut room, |y, x0, x1, cover| runs.push((y, x0, x1, cover as f32)));
                tile.lay(*rect, &runs, fill.colour);
            }
            Ok::<_, StackError>(tile.changed())
        });
        for ((rect, _), tile) in batch.iter().zip(tiles) {
            match tile.map_err(FillError::layer)? {
                Changed::No => {}
                Changed::Whole(pixel) => {
                    drawn.fill_region(layer, *rect, pixel).map_err(FillError::layer)?;
                }
                Changed::Pixels(pixels) => {
                    drawn.write(layer, *rect, &pixels).map_err(FillError::layer)?;
                }
            }
        }
    }
    *stack = drawn;
    Ok(region)
}

/// Sets entry `entry`'s mask over `canvas` to how much of each pixel `path` covers by `rule`: a vector mask. Returns the
/// region written, which is all of `canvas`. Refused, it changes nothing.
///
/// # Errors
///
/// [`FillError::Layer`] for an entry that is not there, has no mask or is locked, and [`FillError::Path`] and
/// [`FillError::PastLimit`] as for [`fill`].
pub fn fill_mask(
    stack: &mut Stack,
    entry: LayerId,
    canvas: Rect,
    path: &Path,
    rule: FillRule,
) -> Result<Rect, FillError> {
    let mut drawn = stack.clone();
    // All of it hidden, which takes no pixels; then the tiles the path reaches.
    drawn.fill_mask(entry, canvas, 0.0).map_err(FillError::layer)?;
    let limits = stack.limits();
    let fill = Fill { path, rule, colour: Rgba::BLACK };
    if let Some(outline) = outlines(&[fill], canvas, limits)?.into_iter().flatten().next() {
        let page = Page::new(std::iter::once(outline.bounds()), stack.tile_size(), limits)?;
        for batch in page.batches(limits, size_of::<f32>())? {
            let tiles = parallel::map(batch, parallel::workers(), |(rect, _)| covered(&outline, rule, *rect));
            for ((rect, _), values) in batch.iter().zip(tiles) {
                drawn.write_mask(entry, *rect, &values).map_err(FillError::layer)?;
            }
        }
    }
    *stack = drawn;
    Ok(canvas)
}

/// How much of each pixel of `rect` `path` covers by `rule`, 0 to 1, row by row: what [`fill`] scales a colour by.
///
/// # Errors
///
/// [`FillError::Path`] for a path that takes too many lines, and [`FillError::PastLimit`] for a region past
/// [`Limits::DEFAULT`]'s pixels.
pub fn coverage(path: &Path, rule: FillRule, rect: Rect) -> Result<Vec<f32>, FillError> {
    Limits::DEFAULT.pixels(u64::from(rect.width()), u64::from(rect.height())).map_err(FillError::PastLimit)?;
    let outline = Outline::new(path, TOLERANCE, rect).map_err(FillError::Path)?;
    Ok(outline.map_or_else(|| vec![0.0; rect.area() as usize], |outline| covered(&outline, rule, rect)))
}

fn covered(outline: &Outline, rule: FillRule, rect: Rect) -> Vec<f32> {
    let mut values = vec![0.0f32; rect.area() as usize];
    let width = rect.width() as usize;
    outline.cover(rule, rect, &mut Room::default(), |y, x0, x1, cover| {
        let row = (y - rect.y0) as usize * width;
        values[row + (x0 - rect.x0) as usize..row + (x1 - rect.x0) as usize].fill(cover as f32);
    });
    values
}

/// Bytes a line of a path takes while it is filled: its ends and winding, and its place in each band it reaches.
const LINE_BYTES: u64 = 48;

/// Each fill's lines, those that reach `canvas`; what they take together held to the bytes `limits` allow before any is
/// made.
fn outlines(fills: &[Fill<'_>], canvas: Rect, limits: Limits) -> Result<Vec<Option<Outline>>, FillError> {
    let mut lines = 0u64;
    for fill in fills {
        lines = lines.saturating_add(fill.path.lines(TOLERANCE).map_err(FillError::Path)?);
    }
    held(lines.saturating_mul(LINE_BYTES), limits)?;
    let made = parallel::map(fills, parallel::workers(), |fill| Outline::new(fill.path, TOLERANCE, canvas));
    made.into_iter().collect::<Result<_, _>>().map_err(FillError::Path)
}

/// That `bytes` may be held at once.
fn held(bytes: u64, limits: Limits) -> Result<(), FillError> {
    let limit = limits.decompressed_bytes;
    if bytes <= limit {
        return Ok(());
    }
    Err(FillError::PastLimit(Refusal::PastLimit { what: "bytes held at once", asked: Some(bytes), limit }))
}

/// A tile being drawn on: one pixel while every pixel of it is the same, as tiles no shape's edge crosses are from
/// beginning to end, and otherwise each.
enum Tile {
    Whole { was: Rgba, is: Premultiplied },
    Pixels(Vec<Premultiplied>),
}

/// What became of a tile.
enum Changed {
    No,
    Whole(Rgba),
    Pixels(Vec<Rgba>),
}

impl Tile {
    /// The pixels of `rect`, within one tile of layer `layer`.
    fn read(stack: &Stack, layer: LayerId, rect: Rect) -> Result<Self, StackError> {
        let pixels = stack.layer(layer).ok_or(StackError::NotALayer(layer))?.pixels();
        let was = match pixels.stored(rect).next() {
            None => pixels.format().load([0; 4]),
            Some((_, Stored::Solid(words))) => pixels.format().load(words),
            Some((_, Stored::Words(_))) => {
                return Ok(Self::Pixels(stack.read(layer, rect)?.into_iter().map(Premultiplied::from).collect()));
            }
        };
        Ok(Self::Whole { was, is: was.into() })
    }

    /// Lays `colour` over the tile, `rect`, as much as each of `runs` covers: its row, from where to where, and how much.
    fn lay(&mut self, rect: Rect, runs: &[(i32, i32, i32, f32)], colour: Rgba) {
        if runs.is_empty() {
            return;
        }
        if let Self::Whole { is, .. } = self {
            let alike = runs[0].3;
            let whole = |&(_, x0, x1, cover): &(i32, i32, i32, f32)| x0 == rect.x0 && x1 == rect.x1 && cover == alike;
            if runs.len() == rect.height() as usize && runs.iter().all(whole) {
                *is = BlendMode::Normal.over(*is, colour, alike);
                return;
            }
            *self = Self::Pixels(vec![*is; rect.area() as usize]);
        }
        let Self::Pixels(is) = self else { return };
        let width = rect.width() as usize;
        for &(y, x0, x1, cover) in runs {
            let row = (y - rect.y0) as usize * width;
            for pixel in &mut is[row + (x0 - rect.x0) as usize..row + (x1 - rect.x0) as usize] {
                *pixel = BlendMode::Normal.over(*pixel, colour, cover);
            }
        }
    }

    /// What is to be written. A pixel nothing was laid on comes back to its own words: a half float times a half float is
    /// exact in 32 bits, so a colour taken through its alpha and back is the colour it was.
    fn changed(self) -> Changed {
        match self {
            Self::Whole { was, is } if is == was.into() => Changed::No,
            Self::Whole { is, .. } => Changed::Whole(is.unpremultiply()),
            Self::Pixels(is) => Changed::Pixels(is.into_iter().map(Premultiplied::unpremultiply).collect()),
        }
    }
}

/// A tile to fill, held to the region, and which shapes reach it, in order.
type Place = (Rect, Vec<u32>);

/// The tiles some shapes reach.
struct Page {
    region: Rect,
    side: u64,
    tiles: Vec<Place>,
}

impl Page {
    /// The tiles of `size` that `bounds`, a shape's each, reach; refused past the pixels and bytes `limits` allow.
    fn new(bounds: impl Iterator<Item = Rect> + Clone, size: TileSize, limits: Limits) -> Result<Self, FillError> {
        let side = size.side() as i32;
        let columns = |b: Rect| b.x0.div_euclid(side)..=(b.x1 - 1).div_euclid(side);
        let rows = |b: Rect| b.y0.div_euclid(side)..=(b.y1 - 1).div_euclid(side);
        let region = bounds.clone().fold(Rect::EMPTY, Rect::union);
        limits.pixels(u64::from(region.width()), u64::from(region.height())).map_err(FillError::PastLimit)?;
        // Each shape is named once in each tile it reaches.
        let count = |b: Rect| if b.is_empty() { 0 } else { (columns(b).count() * rows(b).count()) as u64 };
        held(bounds.clone().map(count).fold(0, u64::saturating_add).saturating_mul(8), limits)?;
        let mut tiles: BTreeMap<(i32, i32), Vec<u32>> = BTreeMap::new();
        for (i, b) in bounds.enumerate().filter(|(_, b)| !b.is_empty()) {
            for ty in rows(b) {
                columns(b).for_each(|tx| tiles.entry((ty, tx)).or_default().push(i as u32));
            }
        }
        let whole = |tx: i32, ty: i32| Rect::at((tx * side, ty * side), size.side(), size.side());
        let tiles = tiles.into_iter().map(|((ty, tx), over)| (whole(tx, ty).intersect(region), over)).collect();
        Ok(Self { region, side: u64::from(size.side()), tiles })
    }

    /// The tiles in batches made at once, `bytes` a pixel, within the bytes `limits` allow: one tile at least.
    fn batches(&self, limits: Limits, bytes: usize) -> Result<std::slice::Chunks<'_, Place>, FillError> {
        let tile = self.side * self.side * bytes as u64;
        held(tile, limits)?;
        let most = (limits.decompressed_bytes / tile).min(4 * parallel::workers() as u64);
        Ok(self.tiles.chunks(most.max(1) as usize))
    }
}
