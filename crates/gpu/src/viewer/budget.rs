//! Frames on a budget: tiles made off the frame, a strip at a time, as far as a frame's budget allows; a coarser cached
//! level standing in for a tile not yet made; tiles ahead of a pan and the level above made when there is time left
//! (card rocketfactory-40, decision 0013).
//!
//! Each piece of work is waited for and timed, and what each kind has cost lately says how much more fits. A strip of a
//! level-0 tile is as many rows as fit, 4 at least and 256 at most: what every strip costs, and beginning a tile, are
//! told apart from what each row does ([`StripCost`](super::StripCost)). A whole tile that fits takes with it the tiles
//! to its right that fit too, up to eight in one run, once the frame has made one alone and knows what one costs. A
//! coarser tile made from its children is one piece. Native only: in a browser a device is not waited for in this way,
//! and the clock is the page's.

#[cfg(test)]
use crate::Instant;
use std::time::Duration;
#[cfg(not(test))]
use std::time::Instant;

use rocketfactory_core::Rect;
use rocketfactory_raster::Stack;
use rocketfactory_raster::view::{MOST_LEVEL, TileKey, VIEW_TILE, View, content};

use super::{EMPTY, FrameStats, Viewer, down_job};
use crate::device::{Gpu, GpuError};

/// The fewest rows a strip composites.
const LEAST_ROWS: u32 = 4;

/// A piece of work toward a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Piece {
    /// Rows of a level-0 tile composited and packed into its slot.
    Strip(TileKey),
    /// A coarser tile made from its four children, all made.
    Down(TileKey),
}

impl Viewer {
    /// Draws `stack` for `view` within a budget: makes what tiles `budget` allows of those the view reaches (nearest
    /// its centre first), then of those ahead of a pan and the level above, and draws every tile of the view from
    /// itself if made, or else from the nearest coarser level made, or else as nothing. Waits for the work it does,
    /// not for the frame ([`Viewer::finish`]).
    ///
    /// # Errors
    ///
    /// As [`Viewer::draw`]: a view is refused before anything is made, the cache as it was.
    pub async fn draw_within(
        &mut self,
        gpu: &Gpu,
        stack: &Stack,
        view: &View,
        budget: Duration,
    ) -> Result<FrameStats, GpuError> {
        self.draw_timed(gpu, stack, view, budget, Instant::elapsed).await
    }

    /// The integration tests supply a fixed elapsed time per piece. Both the strip estimates
    /// and the frame total must read the same clock, including when a parent is made.
    #[doc(hidden)]
    pub async fn draw_timed(
        &mut self,
        gpu: &Gpu,
        stack: &Stack,
        view: &View,
        budget: Duration,
        elapsed: impl Fn(&Instant) -> Duration,
    ) -> Result<FrameStats, GpuError> {
        let bounds = content(stack);
        let keys = self.drawable(gpu, view, bounds)?;
        self.hold(&keys);
        let mut stats = FrameStats { drawn: keys.len(), ..FrameStats::default() };
        self.strips.frame();
        let budget_ms = budget.as_secs_f64() * 1000.0;
        let mut wanted = by_nearness(view, &keys);
        wanted.extend(self.ahead(view));
        wanted.extend(above(view));
        // A tile begun a strip at a time that this frame does not want gives its slot back.
        let area = wanted.iter().fold(Rect::EMPTY, |area, key| area.union(key.rect()));
        self.reclaim(area);
        'work: for key in wanted {
            while let Some(piece) = self.next_piece(key, bounds) {
                // What the frame has made is held until it is drawn: a piece that needs a slot when none is to
                // spare waits. A strip of a tile being made already has its slot.
                let needs = match piece {
                    Piece::Strip(tile) => usize::from(!self.building.contains_key(&tile)),
                    Piece::Down(_) => 1,
                };
                if needs > self.spare() {
                    break 'work;
                }
                let left = budget_ms - stats.work_ms;
                let started = Instant::now();
                match piece {
                    Piece::Strip(tile) => {
                        let done = self.building.get(&tile).map_or(0, |(_, done)| *done);
                        // With any budget at all, the first piece of a frame is made whatever it is thought to cost,
                        // the fewest rows: a frame always makes some way, and what a row costs is measured again
                        // rather than guessed forever. A budget of nothing makes nothing.
                        let first = budget_ms > 0.0 && stats.strips + stats.downsampled == 0;
                        let fewest = first.then_some(LEAST_ROWS.min(VIEW_TILE - done));
                        let begins = done == 0;
                        let beside = if begins { self.strips.begin_ms(1) } else { 0.0 };
                        let fit = self.strips.rows_within(left - beside, LEAST_ROWS, VIEW_TILE - done).or(fewest);
                        let Some(mut rows) = fit else { break 'work };
                        if first && !begins {
                            rows = self.strips.first(rows, VIEW_TILE - done);
                        }
                        // A whole tile that fits takes with it the tiles to its right that fit too.
                        let mut batch = vec![tile];
                        if begins && rows == VIEW_TILE {
                            batch = self.batch(tile, bounds);
                            let most = batch.len().min(self.spare()) as u32;
                            batch.truncate(self.strips.tiles_within(left, VIEW_TILE, most) as usize);
                        }
                        let made = self.strip(gpu, stack, &batch, rows).await?;
                        self.finish(gpu)?;
                        let ms = elapsed(&started).as_secs_f64() * 1000.0;
                        let made_rows = rows * made as u32;
                        if begins {
                            self.strips.began(made as u32, made_rows, ms, rows == VIEW_TILE);
                        } else {
                            self.strips.measured(made_rows, ms, left);
                        }
                        stats.strips += 1;
                        if !self.building.contains_key(&tile) {
                            stats.composited += made;
                        }
                    }
                    Piece::Down(tile) => {
                        let first = budget_ms > 0.0 && stats.strips + stats.downsampled == 0;
                        if self.down_ms.unwrap_or(1.0) > left && !first {
                            break 'work;
                        }
                        self.down_into(gpu, tile).await?;
                        self.finish(gpu)?;
                        let ms = elapsed(&started).as_secs_f64() * 1000.0;
                        self.down_ms = Some(blend(self.down_ms, ms));
                        stats.downsampled += 1;
                    }
                }
                stats.work_ms += elapsed(&started).as_secs_f64() * 1000.0;
            }
        }
        let mut table = Vec::with_capacity(keys.len() * 2);
        for key in &keys {
            let (slot, coarser) = self.stand_in(*key, bounds);
            if coarser > 0 {
                stats.stood_in += 1;
            } else if slot == EMPTY && !key.rect().intersect(bounds).is_empty() {
                stats.blank += 1;
            } else {
                stats.reused += usize::from(slot != EMPTY);
            }
            table.extend([slot, coarser]);
        }
        stats.sharp = stats.stood_in == 0 && stats.blank == 0;
        let (tx0, ty0) = keys.first().map_or((0, 0), |key| (key.x, key.y));
        let cols = keys.iter().filter(|key| key.y == ty0).count() as u32;
        let rows = (keys.len() as u32).checked_div(cols).unwrap_or(0);
        self.draw_frame(gpu, view, &table, [tx0, ty0], [cols, rows]).await?;
        self.last = Some(*view);
        Ok(stats)
    }

    /// The next piece of work toward tile `key`, depth first, or `None` once it is made or has nothing in it;
    /// touches the tiles found made. A child found made is held as well, as [`Viewer::ensure`] holds one, until its
    /// parent is made from it: no piece made meanwhile, nor the parent itself, is given its slot.
    fn next_piece(&mut self, key: TileKey, bounds: Rect) -> Option<Piece> {
        if let Some(&slot) = self.cached.get(&key) {
            self.touch(slot);
            return None;
        }
        if key.rect().intersect(bounds).is_empty() {
            return None;
        }
        let Some(children) = key.children() else { return Some(Piece::Strip(key)) };
        for child in children {
            if let Some(&slot) = self.cached.get(&child) {
                self.touch(slot);
                self.pinned.insert(slot);
            } else if let Some(piece) = self.next_piece(child, bounds) {
                return Some(piece);
            }
        }
        Some(Piece::Down(key))
    }

    /// The next `rows` rows of level-0 tiles `keys`, side by side and at the same row, composited on the device and
    /// packed into their slots; each tile is kept once its last row is.
    /// Returns how many of them were composited: fewer where the run was cut to fit the device's binding.
    async fn strip(&mut self, gpu: &Gpu, stack: &Stack, keys: &[TileKey], rows: u32) -> Result<usize, GpuError> {
        let done = self.building.get(&keys[0]).map_or(0, |(_, done)| *done);
        let made = self.composite_into(gpu, stack, keys, [done, rows]).await?;
        let count = made.len();
        for (key, slot) in made {
            if done + rows >= VIEW_TILE {
                self.building.remove(&key);
                self.keep(key, slot);
            } else {
                self.holder[slot as usize] = Some(key);
                self.building.insert(key, (slot, done + rows));
                self.touch(slot);
            }
        }
        Ok(count)
    }

    /// Coarser tile `key` made from its four children, which are made.
    async fn down_into(&mut self, gpu: &Gpu, key: TileKey) -> Result<(), GpuError> {
        let children = key.children().expect("a coarser tile has children");
        let slots = children.map(|child| self.cached.get(&child).copied().unwrap_or(EMPTY));
        let slot = self.slot()?;
        self.run(gpu, false, &[down_job(slot, slots)?], None).await?;
        self.keep(key, slot);
        // Children made into their parent are held no longer, but for the view's own tiles (children of the level
        // above it), which are held until the frame is drawn; and they go first.
        if key.level <= self.level {
            for child in slots.into_iter().filter(|s| *s != EMPTY) {
                self.pinned.remove(&child);
            }
        }
        self.let_go_first(slots);
        Ok(())
    }

    /// What draws tile `key`: its own slot and 0, or the slot of the nearest coarser tile made and how many levels
    /// coarser it is, or nothing (a tile with nothing in it, or none made yet).
    fn stand_in(&self, key: TileKey, bounds: Rect) -> (u32, u32) {
        if key.rect().intersect(bounds).is_empty() {
            return (EMPTY, 0);
        }
        for coarser in 0..=MOST_LEVEL.saturating_sub(key.level) {
            let at = TileKey { level: key.level + coarser, x: key.x >> coarser, y: key.y >> coarser };
            if let Some(&slot) = self.cached.get(&at) {
                return (slot, coarser);
            }
        }
        (EMPTY, 0)
    }

    /// Slots that may still be given out this frame: every one it does not hold. A strip left by an earlier frame
    /// is let go in its turn, as a cached tile is.
    fn spare(&self) -> usize {
        self.holder.len().saturating_sub(self.pinned.len())
    }

    /// The tiles of the view's level just past its edge in the direction it last moved: a pan's next tiles.
    fn ahead(&self, view: &View) -> Vec<TileKey> {
        let Some(last) = self.last else { return Vec::new() };
        if last.level() != view.level() {
            return Vec::new();
        }
        let step = (VIEW_TILE << view.level()) as f32;
        let (dx, dy) = (view.x - last.x, view.y - last.y);
        let next = View {
            x: view.x + if dx == 0.0 { 0.0 } else { step.copysign(dx) },
            y: view.y + if dy == 0.0 { 0.0 } else { step.copysign(dy) },
            ..*view
        };
        if next == *view {
            return Vec::new();
        }
        let here = view.tiles();
        next.tiles().into_iter().filter(|key| !here.contains(key)).collect()
    }
}

/// The view's tiles, the nearest its centre first.
fn by_nearness(view: &View, keys: &[TileKey]) -> Vec<TileKey> {
    let side = f64::from(VIEW_TILE << view.level());
    let (cx, cy) = (
        f64::from(view.x) + f64::from(view.width) * f64::from(view.scale) / 2.0,
        f64::from(view.y) + f64::from(view.height) * f64::from(view.scale) / 2.0,
    );
    let mut keys = keys.to_vec();
    keys.sort_by(|a, b| {
        let far =
            |k: &TileKey| ((f64::from(k.x) + 0.5) * side - cx).powi(2) + ((f64::from(k.y) + 0.5) * side - cy).powi(2);
        far(a).total_cmp(&far(b))
    });
    keys
}

/// The tiles of the level above the view's that cover it: what a zoom out will want.
fn above(view: &View) -> Vec<TileKey> {
    let level = view.level();
    if level >= MOST_LEVEL {
        return Vec::new();
    }
    let mut keys: Vec<TileKey> =
        view.tiles().iter().map(|k| TileKey { level: level + 1, x: k.x >> 1, y: k.y >> 1 }).collect();
    keys.dedup();
    keys.sort();
    keys.dedup();
    keys
}

/// A cost lately: the new measure weighed a quarter against what came before.
fn blend(lately: Option<f64>, now: f64) -> f64 {
    lately.map_or(now, |was| was * 0.75 + now * 0.25)
}
