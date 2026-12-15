//! What reaches each pixel from its neighbours: feather, a Gaussian blur of the selection, and grow and shrink, the
//! most and the least selected within a disc.
//!
//! Argo's feather (two box passes a side, a triangle) and its expand (a square window) are the contract for what they
//! are for; here feather is the Gaussian the card asks for, and grow and shrink reach as far in every direction, a
//! disc, so a grown square's corners are round. Each is computed a tile at a time from a window of the tile and its
//! neighbours as far as the operation reaches; a tile whose window is one word throughout stays that word, so only
//! the tiles near an edge cost anything, and the background, which is one word everywhere, stays as it is.

use std::collections::BTreeSet;

use rocketfactory_core::{Rect, parallel};

use super::{Selection, SelectionError};
use crate::Mask;

/// The largest feather radius, in pixels.
pub const MOST_FEATHER: f32 = 250.0;

/// The largest radius selections grow or shrink by, in pixels.
pub const MOST_GROW: f32 = 500.0;

impl Selection {
    /// Softens the selection's edges: each pixel becomes the mean of its neighbours weighted by a Gaussian of
    /// standard deviation `radius / 3`, reaching `radius` pixels (rounded up) each way, its weights summing to 1. A
    /// hard edge then rises from unselected to selected over about `radius` pixels each side of it. A radius below
    /// half a pixel changes nothing. Returns the region that changed.
    ///
    /// # Errors
    ///
    /// [`SelectionError::OutOfRange`] for a radius outside 0 to [`MOST_FEATHER`], and [`SelectionError::PastLimit`]
    /// where the tiles it remakes, or the window it reads for one, pass the tiles or bytes.
    pub fn feather(&mut self, radius: f32) -> Result<Rect, SelectionError> {
        let reach = checked("the feather's radius", radius, MOST_FEATHER)?.ceil() as i32;
        if radius < 0.5 {
            return Ok(Rect::EMPTY);
        }
        let weights = gaussian(f64::from(radius) / 3.0, reach);
        let side = self.tile_size().side() as usize;
        let span = side + 2 * reach as usize;
        // The window's words and their values; the blur across; the blur down and the tile's words.
        let window = (span * span) as u64 * 6 + (span * side) as u64 * 4 + (side * side) as u64 * 6;
        let mask = around(self, reach, window, |words| blurred(words, span, side, &weights))?;
        Ok(self.put(mask))
    }

    /// Selects every pixel as much as the most selected pixel within `radius` of it (its centre within `radius` of
    /// theirs), so a selection's edge moves out by `radius`, rounded down. Exact on the words. Returns the region that
    /// changed.
    ///
    /// # Errors
    ///
    /// As [`Selection::feather`], for a radius from 0 to [`MOST_GROW`].
    pub fn grow(&mut self, radius: f32) -> Result<Rect, SelectionError> {
        self.extreme("the radius to grow by", radius, u16::max)
    }

    /// Selects every pixel as much as the least selected pixel within `radius` of it, so a selection's edge moves in
    /// by `radius`, rounded down. Exact on the words, and the inverse's growing: shrinking a selection is inverting it,
    /// growing that and inverting it again, to the word. Returns the region that changed.
    ///
    /// # Errors
    ///
    /// As [`Selection::grow`].
    pub fn shrink(&mut self, radius: f32) -> Result<Rect, SelectionError> {
        self.extreme("the radius to shrink by", radius, u16::min)
    }

    fn extreme(
        &mut self,
        what: &'static str,
        radius: f32,
        pick: impl Fn(u16, u16) -> u16 + Copy + Sync,
    ) -> Result<Rect, SelectionError> {
        let reach = checked(what, radius, MOST_GROW)?.floor() as i32;
        if reach == 0 {
            return Ok(Rect::EMPTY);
        }
        let widths = disc(f64::from(radius), reach);
        let side = self.tile_size().side() as usize;
        let span = side + 2 * reach as usize;
        let levels = levels(2 * reach as usize + 1);
        // The window's words, and the table of its runs beside them; the tile's words.
        let window = (span * span) as u64 * 2 * (levels as u64 + 2) + (side * side) as u64 * 2;
        let mask = around(self, reach, window, |words| extremes(words, span, side, &widths, levels, pick))?;
        Ok(self.put(mask))
    }
}

/// `value`, which must be finite and from 0 to `most`.
fn checked(what: &'static str, value: f32, most: f32) -> Result<f32, SelectionError> {
    if !value.is_finite() {
        return Err(SelectionError::NotFinite { what });
    }
    if !(0.0..=most).contains(&value) {
        return Err(SelectionError::OutOfRange { what, value: f64::from(value), least: 0.0, most: f64::from(most) });
    }
    Ok(value)
}

/// The selection's mask with each tile whose neighbourhood `reach` pixels round is not one word throughout made again
/// by `each`, from the words of its window (the tile grown by `reach` each side, row by row). The tiles visited are
/// held to the tiles as they are gathered; then those to make, `window` bytes for the one window read at a time, and
/// the tiles kept, all before any is made.
fn around(
    selection: &Selection,
    reach: i32,
    window: u64,
    each: impl Fn(&[u16]) -> Vec<u16> + Sync,
) -> Result<Mask, SelectionError> {
    let mask = &selection.mask;
    let size = selection.tile_size();
    let near = (reach + size.side() as i32 - 1) / size.side() as i32;
    let limit = selection.limits.tiles;
    let mut visited = BTreeSet::new();
    for (ty, tx) in mask.keys() {
        for dy in -near..=near {
            for dx in -near..=near {
                visited.insert((ty + dy, tx + dx));
                if visited.len() as u64 > limit {
                    selection.tiles(visited.len() as u64)?;
                }
            }
        }
    }
    let one_word = |(ty, tx): (i32, i32)| {
        let word = mask.uniform((ty, tx))?;
        let all = (-near..=near).all(|dy| (-near..=near).all(|dx| mask.uniform((ty + dy, tx + dx)) == Some(word)));
        all.then_some(word)
    };
    let remade: Vec<(i32, i32)> = visited.into_iter().filter(|&key| one_word(key).is_none()).collect();
    let reached = remade.iter().fold(Rect::EMPTY, |bounds, &(ty, tx)| bounds.union(size.rect(tx, ty)));
    let edges = [(reached.x0, -1), (reached.y0, -1), (reached.x1, 1), (reached.y1, 1)];
    if let Some(value) =
        edges.map(|(v, way)| i64::from(v) + way * i64::from(reach)).into_iter().find(|v| i32::try_from(*v).is_err())
        && !remade.is_empty()
    {
        let (least, most) = (f64::from(i32::MIN), f64::from(i32::MAX));
        return Err(SelectionError::OutOfRange {
            what: "a coordinate it reads around",
            value: value as f64,
            least,
            most,
        });
    }
    selection.tiles(mask.tile_count() as u64 + remade.len() as u64)?;
    // Each thread reads one window at a time; the tiles made are held until all are, then put in place.
    // Threads that would pass the bytes are fewer, down to one, so threads never refuse what one thread would do.
    let made = (remade.len() as u64).checked_mul(selection.tile_bytes());
    let held = |workers: usize| made?.checked_add(window.checked_mul(workers as u64)?);
    let workers = selection.fitting(selection.workers.min(remade.len()), held)?;

    let tiles = parallel::map(&remade, workers, |&(ty, tx)| {
        let tile = size.rect(tx, ty);
        let grown = Rect::new(tile.x0 - reach, tile.y0 - reach, tile.x1 + reach, tile.y1 + reach);
        let words = mask.read_words(grown);
        // A tile whose neighbours are kept pixel by pixel may still read one word within its reach.
        if words.iter().all(|w| *w == words[0]) { Remade::Solid(words[0]) } else { Remade::Words(each(&words)) }
    });
    let mut out = mask.clone();
    for (key, tile) in remade.into_iter().zip(tiles) {
        match tile {
            Remade::Solid(word) => out.set_solid(key, word),
            Remade::Words(words) => out.set_tile(key, words),
        }
    }
    Ok(out)
}

/// A tile made again: one word throughout, or its words.
enum Remade {
    Solid(u16),
    Words(Vec<u16>),
}

/// A Gaussian's weights of standard deviation `sigma` from `−reach` to `reach`, summing to 1.
fn gaussian(sigma: f64, reach: i32) -> Vec<f32> {
    let raw: Vec<f64> = (-reach..=reach).map(|k| (-f64::from(k * k) / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f64 = raw.iter().sum();
    raw.iter().map(|w| (w / sum) as f32).collect()
}

/// The middle `side` square of a `span`-square window of words, blurred by `weights` across and then down, each
/// result rounded to the nearest word.
fn blurred(words: &[u16], span: usize, side: usize, weights: &[f32]) -> Vec<u16> {
    let values: Vec<f32> = words.iter().map(|w| f32::from(*w)).collect();
    // Across: every row of the window, the middle `side` columns.
    let mut across = vec![0.0f32; span * side];
    for (row, out) in values.chunks_exact(span).zip(across.chunks_exact_mut(side)) {
        for (k, weight) in weights.iter().enumerate() {
            for (o, v) in out.iter_mut().zip(&row[k..k + side]) {
                *o += weight * v;
            }
        }
    }
    // Down: the middle `side` rows.
    let mut down = vec![0.0f32; side * side];
    for (y, out) in down.chunks_exact_mut(side).enumerate() {
        for (k, weight) in weights.iter().enumerate() {
            for (o, v) in out.iter_mut().zip(&across[(y + k) * side..(y + k + 1) * side]) {
                *o += weight * v;
            }
        }
    }
    down.into_iter().map(|v| (v + 0.5).clamp(0.0, f32::from(u16::MAX)) as u16).collect()
}

/// For each row `dy` of a disc of `radius` (from `−reach` to `reach`), how far it reaches across: the most `w` with
/// `w² + dy² <= radius²`.
fn disc(radius: f64, reach: i32) -> Vec<usize> {
    let square = radius * radius;
    (-reach..=reach)
        .map(|dy| {
            let left = square - f64::from(dy * dy);
            let mut w = left.max(0.0).sqrt().floor() as i64;
            while w > 0 && (w * w) as f64 > left {
                w -= 1;
            }
            while ((w + 1) * (w + 1)) as f64 <= left {
                w += 1;
            }
            w as usize
        })
        .collect()
}

/// The levels of a table of runs of 1, 2, 4… that answers a run as long as `longest`.
fn levels(longest: usize) -> usize {
    (usize::BITS - 1 - longest.leading_zeros()) as usize
}

/// The middle `side` square of a `span`-square window of words, each pixel the `pick` (most or least) of the window's
/// words within the disc whose rows reach `widths` across. Each window row is made a table of its runs of 1, 2, 4…
/// words, so the pick of any run is two lookups; a pixel then takes one run a row of the disc. The loops run along
/// slices, so the compiler may pick many words at once.
fn extremes(
    words: &[u16],
    span: usize,
    side: usize,
    widths: &[usize],
    levels: usize,
    pick: impl Fn(u16, u16) -> u16 + Copy,
) -> Vec<u16> {
    let plane = words.len();
    let mut table = vec![0u16; plane * (levels + 1)];
    table[..plane].copy_from_slice(words);
    for level in 1..=levels {
        let half = 1 << (level - 1);
        let (below, rest) = table.split_at_mut(level * plane);
        let (below, here) = (&below[(level - 1) * plane..], &mut rest[..plane]);
        for (from, to) in below.chunks_exact(span).zip(here.chunks_exact_mut(span)) {
            for ((t, a), b) in to.iter_mut().zip(from).zip(&from[half..]) {
                *t = pick(*a, *b);
            }
            to[span - half..].copy_from_slice(&from[span - half..]);
        }
    }
    let reach = widths.len() / 2;
    // Each pixel starts as itself, which its disc always holds.
    let mut out: Vec<u16> =
        words.chunks_exact(span).skip(reach).take(side).flat_map(|row| &row[reach..reach + side]).copied().collect();
    for (y, out) in out.chunks_exact_mut(side).enumerate() {
        for (dy, &w) in widths.iter().enumerate() {
            let level = levels.min((usize::BITS - 1 - (2 * w + 1).leading_zeros()) as usize);
            let start = level * plane + (y + dy) * span + reach - w;
            let last = 2 * w + 1 - (1 << level);
            let (first, second) = (&table[start..start + side], &table[start + last..start + last + side]);
            for ((o, a), b) in out.iter_mut().zip(first).zip(second) {
                *o = pick(*o, pick(*a, *b));
            }
        }
    }
    out
}
