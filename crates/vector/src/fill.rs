//! Paths filled into raster's tiles: into a pixel layer, shape over shape, and into a mask.
//!
//! A page is filled a tile at a time, over core's executor: each tile is read once, every shape that reaches it is laid
//! over it in order, and it is written once. So ten thousand small shapes cost their own pixels and a page's tiles, and
//! not ten thousand writes; and a shape's lines are made once, whatever it reaches. The tiles are the stack's own, so a
//! tile written whole is never read back from a spill to be overwritten.
//!
//! What is held at once is counted before it is held, all of it against one limit, the bytes the stack allows: the lines,
//! which of them reach which rows, which shapes reach which tiles, the tiles in hand, and what cutting their lines at
//! every pixel takes. Where a tile's shapes are too many for it to be made beside others it is made alone, its rows a few
//! at a time; so what is refused is only what could not be made at all, on any number of threads.
//!
//! Colours are laid as raster's layers are: the Normal blend mode, in the stack's linear working space, on premultiplied
//! values, each pixel's alpha scaled by how much of it the path covers (`coverage` says how exactly).

use rocketfactory_colour::Premultiplied;
use rocketfactory_core::{Limits, Rect, Refusal, Rgba, parallel};
use rocketfactory_raster::{BlendMode, Format, LayerId, Stack, StackError, Stored, TileSize};

use crate::coverage::{Outline, Room};
use crate::{FillError, FillRule, Path};

/// How far a line may stray from its curve when a path is filled, in pixels: 1/64. So a pixel an edge passes through is
/// out by no more than 1/64 of the edge's length in it, which corner to corner is 1/45, and nearly always far nearer.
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
    let mut budget = Budget::new(stack.limits());
    let outlines = outlines(fills, |fill| fill.path, canvas, stack.limits(), &mut budget)?;
    let page = Page::new(&outlines, stack.tile_size(), &mut budget)?;

    let mut drawn = stack.clone();
    let before = &*stack;
    let make = |rect: Rect, over: &[u32], bytes: u64| {
        let mut tile = Tile::read(before, layer, rect).map_err(Short::Refused)?;
        let mut room = Room::default();
        for &i in over {
            if let (Some(outline), Some(fill)) = (&outlines[i as usize], fills.get(i as usize)) {
                tile.lay(rect, fill.colour, |each| outline.cover(fill.rule, rect, bytes, &mut room, each))?;
            }
        }
        Ok(tile.changed())
    };
    page.make(&budget, size_of::<Rgba>() + size_of::<Premultiplied>(), make, |rect, changed| {
        match changed {
            Changed::No => {}
            Changed::Whole(pixel) => drop(drawn.fill_region(layer, rect, pixel)?),
            Changed::Pixels(pixels) => drop(drawn.write(layer, rect, &pixels)?),
        }
        Ok(())
    })?;
    *stack = drawn;
    Ok(page.region)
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
    let mut budget = Budget::new(stack.limits());
    let outlines = outlines(&[path], |path| path, canvas, stack.limits(), &mut budget)?;
    if let Some(outline) = outlines.iter().flatten().next() {
        let page = Page::new(&outlines, stack.tile_size(), &mut budget)?;
        let make = |rect: Rect, _: &[u32], bytes: u64| covered(outline, rule, rect, bytes).map_err(Short::Row);
        page.make(&budget, size_of::<f32>(), make, |rect, values| drawn.write_mask(entry, rect, &values).map(drop))?;
    }
    *stack = drawn;
    Ok(canvas)
}

/// How much of each pixel of `rect` `path` covers by `rule`, 0 to 1, row by row: what [`fill`] scales a colour by.
///
/// # Errors
///
/// [`FillError::Path`] for a path that takes too many lines, and [`FillError::PastLimit`] for a region past
/// [`Limits::DEFAULT`]'s pixels or one that would hold more than its bytes.
pub fn coverage(path: &Path, rule: FillRule, rect: Rect) -> Result<Vec<f32>, FillError> {
    let limits = Limits::DEFAULT;
    limits.pixels(u64::from(rect.width()), u64::from(rect.height())).map_err(FillError::PastLimit)?;
    let mut budget = Budget::new(limits);
    budget.take(rect.area() * size_of::<f32>() as u64)?;
    match outlines(&[path], |path| path, rect, limits, &mut budget)?.into_iter().flatten().next() {
        None => Ok(vec![0.0; rect.area() as usize]),
        Some(outline) => covered(&outline, rule, rect, budget.left()).map_err(|row| budget.refused(row)),
    }
}

/// The cover of `rect`, its cells within `bytes` at once; or the bytes a single row of it takes, where that is more.
fn covered(outline: &Outline, rule: FillRule, rect: Rect, bytes: u64) -> Result<Vec<f32>, u64> {
    let mut values = vec![0.0f32; rect.area() as usize];
    let width = rect.width() as usize;
    outline.cover(rule, rect, bytes, &mut Room::default(), |y, x0, x1, cover| {
        let row = y.abs_diff(rect.y0) as usize * width;
        values[row + x0.abs_diff(rect.x0) as usize..row + x1.abs_diff(rect.x0) as usize].fill(cover as f32);
    })?;
    Ok(values)
}

/// The bytes a fill may hold at once, less those it holds for as long as it lasts.
#[derive(Clone, Copy, Debug)]
struct Budget {
    taken: u64,
    limit: u64,
}

impl Budget {
    const fn new(limits: Limits) -> Self {
        Self { taken: 0, limit: limits.decompressed_bytes }
    }

    const fn left(&self) -> u64 {
        self.limit - self.taken
    }

    /// Takes `bytes` more, or refuses before they are held.
    fn take(&mut self, bytes: u64) -> Result<(), FillError> {
        if bytes > self.left() {
            return Err(self.refused(bytes));
        }
        self.taken += bytes;
        Ok(())
    }

    /// That `bytes` more are more than there is.
    const fn refused(&self, bytes: u64) -> FillError {
        let asked = Some(self.taken.saturating_add(bytes));
        FillError::PastLimit(Refusal::PastLimit { what: "bytes held at once", asked, limit: self.limit })
    }
}

/// The lines of each of `shapes`' paths (`path` gives it), those that reach `canvas`, and which of its rows each reaches:
/// the region they fill held to the pixels `limits` allow before a line is made, and the outlines, their lines and the
/// places of those to `budget` before each is.
fn outlines<T: Sync>(
    shapes: &[T],
    path: impl Fn(&T) -> &Path + Sync,
    canvas: Rect,
    limits: Limits,
    budget: &mut Budget,
) -> Result<Vec<Option<Outline>>, FillError> {
    let bounds = shapes.iter().filter_map(|shape| path(shape).bounds());
    let region = bounds.map(|bounds| bounds.pixels().intersect(canvas)).fold(Rect::EMPTY, Rect::union);
    limits.pixels(u64::from(region.width()), u64::from(region.height())).map_err(FillError::PastLimit)?;

    let mut lines = 0u64;
    for shape in shapes {
        lines = lines.saturating_add(path(shape).lines(TOLERANCE).map_err(FillError::Path)?);
    }
    budget.take((shapes.len() as u64).saturating_mul(size_of::<Option<Outline>>() as u64))?;
    budget.take(lines.saturating_mul(Outline::LINE_BYTES))?;
    // One list, as long as it will ever be, each place filled by whichever thread takes it: results gathered by each
    // thread and joined would be held twice, in lists that grow by doubling.
    let mut made = Vec::new();
    made.reserve_exact(shapes.len());
    made.resize_with(shapes.len(), || None);
    parallel::each_mut(&mut made, parallel::workers(), |i, outline| {
        *outline = Outline::new(path(&shapes[i]), TOLERANCE, canvas);
    });
    let index = made.iter().flatten().map(Outline::index_bytes).fold(0, u64::saturating_add);
    budget.take(index)?;
    parallel::each_mut(&mut made, parallel::workers(), |_, outline| {
        if let Some(outline) = outline {
            outline.index();
        }
    });
    Ok(made)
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

    /// Lays `colour` over the tile, `rect`, as much as the runs `cover` gives cover: each its row, from where to where, and
    /// how much, from the top. The tile stays one pixel for as long as every row is covered whole and alike.
    fn lay<E>(
        &mut self,
        rect: Rect,
        colour: Rgba,
        cover: impl FnOnce(&mut dyn FnMut(i32, i32, i32, f64)) -> Result<(), E>,
    ) -> Result<(), E> {
        let (width, height) = (rect.width() as usize, rect.height() as usize);
        let over = |pixels: &mut [Premultiplied], cover: f32| {
            pixels.iter_mut().for_each(|pixel| *pixel = BlendMode::Normal.over(*pixel, colour, cover));
        };
        // While the tile is one pixel: how many rows, from the first, are covered whole, and by how much.
        let (mut rows, mut alike) = (0, 0.0);
        cover(&mut |y, x0, x1, cover| {
            let (row, cover) = (y.abs_diff(rect.y0) as usize, cover as f32);
            if let Self::Whole { is, .. } = self {
                if (x0, x1) == (rect.x0, rect.x1) && row == rows && (rows == 0 || cover == alike) {
                    (rows, alike) = (rows + 1, cover);
                    return;
                }
                let mut pixels = vec![*is; width * height];
                over(&mut pixels[..rows * width], alike);
                *self = Self::Pixels(pixels);
            }
            if let Self::Pixels(is) = self {
                let row = row * width;
                over(&mut is[row + x0.abs_diff(rect.x0) as usize..row + x1.abs_diff(rect.x0) as usize], cover);
            }
        })?;
        if let Self::Whole { is, .. } = self {
            if rows == height {
                *is = BlendMode::Normal.over(*is, colour, alike);
            } else if rows > 0 {
                let mut pixels = vec![*is; width * height];
                over(&mut pixels[..rows * width], alike);
                *self = Self::Pixels(pixels);
            }
        }
        Ok(())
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

/// Why a tile was not made.
enum Short {
    /// A single row of it takes these bytes of cells, more than it was given.
    Row(u64),
    /// The stack refused it.
    Refused(StackError),
}

impl From<u64> for Short {
    fn from(row: u64) -> Self {
        Self::Row(row)
    }
}

/// The tiles some shapes reach, row by row over `region`, and which shapes reach each, in order: those of `shapes` from
/// `starts[i]` to `starts[i + 1]` for tile `i`.
struct Page {
    region: Rect,
    size: TileSize,
    /// The first column and row of tiles, and how many columns.
    first: (i32, i32),
    columns: usize,
    starts: Vec<usize>,
    shapes: Vec<u32>,
}

impl Page {
    fn new(outlines: &[Option<Outline>], size: TileSize, budget: &mut Budget) -> Result<Self, FillError> {
        let side = size.side() as i32;
        let bounds = || (0u32..).zip(outlines).filter_map(|(i, outline)| Some((i, outline.as_ref()?.bounds())));
        let region = bounds().map(|(_, b)| b).fold(Rect::EMPTY, Rect::union);
        let tile = |v: i32| v.div_euclid(side);
        let first = (tile(region.x0), tile(region.y0));
        let past = |least: i32, most: i32| (tile(most - 1).abs_diff(tile(least)) + 1) as usize;
        let (columns, rows) =
            if region.is_empty() { (0, 0) } else { (past(region.x0, region.x1), past(region.y0, region.y1)) };
        // Each shape is named once in each tile it reaches.
        let reached = |b: Rect| (past(b.x0, b.x1) * past(b.y0, b.y1)) as u64;
        let named: u64 = bounds().map(|(_, b)| reached(b)).fold(0, u64::saturating_add);
        let places = (columns as u64 * rows as u64 + 1) * 2 * size_of::<usize>() as u64;
        budget.take(places.saturating_add(named.saturating_mul(size_of::<u32>() as u64)))?;

        let mut starts = vec![0usize; columns * rows + 1];
        let each = |b: Rect| {
            let columns_of = move || tile(b.x0).abs_diff(first.0) as usize..=tile(b.x1 - 1).abs_diff(first.0) as usize;
            let rows_of = tile(b.y0).abs_diff(first.1) as usize..=tile(b.y1 - 1).abs_diff(first.1) as usize;
            rows_of.flat_map(move |row| columns_of().map(move |column| row * columns + column))
        };
        bounds().for_each(|(_, b)| each(b).for_each(|at| starts[at + 1] += 1));
        for i in 1..starts.len() {
            starts[i] += starts[i - 1];
        }
        let mut next = starts.clone();
        let mut shapes = vec![0u32; named as usize];
        for (i, b) in bounds() {
            for at in each(b) {
                shapes[next[at]] = i;
                next[at] += 1;
            }
        }
        Ok(Self { region, size, first, columns, starts, shapes })
    }

    /// The part of tile `i` within the region, and the shapes that reach it.
    fn tile(&self, i: usize) -> (Rect, &[u32]) {
        let side = i64::from(self.size.side());
        let at = |first: i32, i: usize| ((i64::from(first) + i as i64) * side) as i32;
        let corner = (at(self.first.0, i % self.columns), at(self.first.1, i / self.columns));
        let whole = Rect::at(corner, self.size.side(), self.size.side());
        (whole.intersect(self.region), &self.shapes[self.starts[i]..self.starts[i + 1]])
    }

    /// Has `make` make every tile a shape reaches, on every thread, and gives each to `put` in order. A tile takes
    /// `pixel` bytes a pixel while it is made and until it is put, and its cells the bytes `make` is given; what is held
    /// together is within `budget`. One that takes more is made again alone, with all there is, and refused only then.
    fn make<T: Send>(
        &self,
        budget: &Budget,
        pixel: usize,
        make: impl Fn(Rect, &[u32], u64) -> Result<T, Short> + Sync,
        mut put: impl FnMut(Rect, T) -> Result<(), StackError>,
    ) -> Result<(), FillError> {
        // Its pixels, and a little for its places in the lists of those in hand.
        let tile = self.size.pixels() as u64 * pixel as u64 + 256;
        let left = budget.left();
        let mut reached = (0..self.starts.len() - 1).filter(|&i| self.starts[i] < self.starts[i + 1]).peekable();
        if reached.peek().is_none() {
            return Ok(());
        }
        if tile > left {
            return Err(budget.refused(tile));
        }
        // Half of what is left for tiles, enough of them that no thread waits, and the rest for the cells of those being
        // made. How many threads there are decides how many are tried together and never what is refused.
        let workers = parallel::workers() as u64;
        let together = (left / 2 / tile).clamp(1, 4 * workers);
        let cells = (left - together * tile) / together.min(workers);
        let (mut batch, mut alone) = (Vec::new(), Vec::new());
        batch.reserve_exact(together as usize);
        alone.reserve_exact(together as usize);
        while reached.peek().is_some() {
            batch.clear();
            batch.extend(reached.by_ref().take(together as usize));
            let made = parallel::map(&batch, workers as usize, |&i| {
                let (rect, shapes) = self.tile(i);
                make(rect, shapes, cells)
            });
            for (&i, made) in batch.iter().zip(made) {
                match made {
                    Ok(made) => put(self.tile(i).0, made).map_err(FillError::layer)?,
                    Err(Short::Row(_)) => alone.push(i),
                    Err(Short::Refused(error)) => return Err(FillError::layer(error)),
                }
            }
            for i in alone.drain(..) {
                let (rect, shapes) = self.tile(i);
                match make(rect, shapes, left - tile) {
                    Ok(made) => put(rect, made).map_err(FillError::layer)?,
                    Err(Short::Row(row)) => return Err(budget.refused(tile + row)),
                    Err(Short::Refused(error)) => return Err(FillError::layer(error)),
                }
            }
        }
        Ok(())
    }
}
