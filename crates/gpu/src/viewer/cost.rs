//! What a strip of rows costs, as strips have cost lately: a part every strip pays whatever it holds (recording it,
//! submitting it, waiting for the device to say it is done) and a part for each row (card rocketfactory-53).
//!
//! The two are told apart because the first is most of a small strip's cost, and grows with how busy the machine is
//! while the second hardly does. Charged to the rows, as raster 6 charged it, it makes rows look dear: on a crowded
//! machine a strip of 4 rows took 110 ms and one of 8 was thought to take 220, so every frame within 200 ms made 4 rows
//! and no more, for good.
//!
//! A strip that begins a tile pays for a third thing, its layers' tiles sent to the device, several strips' worth. It is
//! kept apart as well: charged to the rows, it made them look dear again at every tile. Pure arithmetic, with no clock:
//! the viewer measures, and asks.

/// How much of what came before a new measure leaves: a quarter of the weight is the new one's.
const KEPT: f64 = 0.75;
/// How far past the most rows made lately a strip may go: what is measured says little of what is far from it.
const REACH: f64 = 4.0;
/// The most frames a larger strip is not tried again for, after one that did not fit.
const MOST_REST: u32 = 64;

/// What strips have cost lately.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StripCost {
    /// Sums over the measures, each weighed less the older it is: of the weights, the rows, the milliseconds, the rows
    /// squared and the rows times the milliseconds.
    sums: [f64; 5],
    /// What a row costs, once strips of more than one size have been measured.
    row_ms: Option<f64>,
    /// What beginning a tile has cost beside its strip, lately.
    begin_ms: f64,
    /// The most a whole tile has cost in the frame being made, all of its strip's cost shared among the strip's tiles.
    whole_ms: Option<f64>,
    /// About the most rows a strip made lately.
    most: f64,
    /// The last strip's rows, and whether it stayed within what was left for it.
    last: Option<(u32, bool)>,
    /// Frames a larger strip is not to be tried for, and how many that was set to last.
    rest: u32,
    rested: u32,
}

impl StripCost {
    /// A frame begins: how many tiles a strip may begin at once is told from this frame's alone.
    pub const fn frame(&mut self) {
        self.whole_ms = None;
    }

    /// A strip that began `tiles` tiles, `rows` rows in all, took `ms`; `whole` where those were all of their rows.
    pub fn began(&mut self, tiles: u32, rows: u32, ms: f64, whole: bool) {
        if whole {
            let each = ms / f64::from(tiles.max(1));
            self.whole_ms = Some(self.whole_ms.map_or(each, |was| was.max(each)));
        }
        let thought = self.ms(rows).unwrap_or(0.0);
        if ms < thought {
            // It began its tiles as well, for less than its rows alone were thought to take: the machine has grown calmer
            // since strips were measured, and where every tile is made whole no strip would measure it again.
            let by = KEPT + (1.0 - KEPT) * ms / thought;
            self.sums[2] *= by;
            self.sums[4] *= by;
            self.row_ms = self.row_ms.map(|row| row * by);
        }
        let beside = (ms - thought).max(0.0) / f64::from(tiles.max(1));
        self.begin_ms = if self.begin_ms > 0.0 { self.begin_ms * KEPT + beside * (1.0 - KEPT) } else { beside };
        self.most = self.most.max(f64::from(rows));
    }

    /// The milliseconds beginning `tiles` tiles is thought to take beside their strip.
    #[must_use]
    pub fn begin_ms(&self, tiles: u32) -> f64 {
        self.begin_ms * f64::from(tiles)
    }

    /// How many whole tiles of `rows` rows, of the `most` there are side by side, the next strip may begin at once in
    /// `left` milliseconds: one, until the frame has made a whole tile; then as many as fit if each costs the most one
    /// has in this frame, and if the strip costs what strips lately say.
    ///
    /// A strip's own cost is shared by its tiles, so where tiles cost alike, one among others costs no more than one
    /// alone did. So such a strip takes at most `left`, times how much busier the machine has grown since the frame's
    /// dearest tile, and times how much dearer its tiles are than that one. Tiles need not cost alike: a chunk that is
    /// empty, solid or on the device already is not sent, and a cheap tile may come before dear ones (card
    /// rocketfactory-82). What
    /// earlier frames cost never lets more through: noise among small strips can make rows look free, and the first
    /// frame on a dearer view or a busier machine finds that out with one tile and not with eight.
    #[must_use]
    pub fn tiles_within(&self, left: f64, rows: u32, most: u32) -> u32 {
        let Some(whole) = self.whole_ms else { return 1 };
        let fits = |tiles: &u32| {
            whole * f64::from(*tiles) <= left
                && self.ms(rows * tiles).is_none_or(|ms| ms + self.begin_ms(*tiles) <= left)
        };
        (2..=most).take_while(fits).last().unwrap_or(1)
    }

    /// A strip that went on with a tile, of `rows` rows, took `ms`, where `left` was left for it.
    pub fn measured(&mut self, rows: u32, ms: f64, left: f64) {
        let (x, y) = (f64::from(rows), ms);
        for (sum, new) in self.sums.iter_mut().zip([1.0, x, y, x * x, x * y]) {
            *sum = *sum * KEPT + new;
        }
        let [n, sx, sy, _, sxy] = self.sums;
        // The line through the measures, where they lie apart: a row costs its slope, no less than nothing, and no more
        // than if a strip cost nothing but its rows.
        if let Some(apart) = self.apart() {
            self.row_ms = Some(((n * sxy - sx * sy) / apart).clamp(0.0, sy / sx));
        }
        self.most = (self.most * 0.9).max(x);
        // A strip larger than the last that did not fit is not tried again at once, and each time for longer.
        let fitted = ms <= left;
        if let Some((before, _)) = self.last
            && rows > before
        {
            self.rested = if fitted { 0 } else { (self.rested * 2).clamp(1, MOST_REST) };
            self.rest = self.rested;
        }
        self.last = Some((rows, fitted));
    }

    /// How far the strips measured lately lie apart in rows, where that is far enough to tell a row's cost by.
    fn apart(&self) -> Option<f64> {
        let [n, sx, _, sxx, _] = self.sums;
        let apart = n * sxx - sx * sx;
        (apart > 0.01 * sx * sx).then_some(apart)
    }

    /// The milliseconds a strip of `rows` rows is thought to take; `None` before any is measured. Where every strip
    /// lately had as many rows as another, what a row costs is what it was last found to, or at most a strip's whole
    /// cost shared among its rows.
    #[must_use]
    pub fn ms(&self, rows: u32) -> Option<f64> {
        let [n, sx, sy, ..] = self.sums;
        if n == 0.0 {
            return None;
        }
        let row = self.row_ms.unwrap_or(f64::INFINITY).min(sy / sx);
        Some((sy - row * sx) / n + row * f64::from(rows))
    }

    /// The most rows a strip should have, of `most` left and `left` milliseconds: every one left where that fits, else
    /// `least` doubled as often as fits, and no more than four times the most made lately. `None` where not even
    /// `least` is thought to fit.
    #[must_use]
    pub fn rows_within(&self, left: f64, least: u32, most: u32) -> Option<u32> {
        let least = least.min(most);
        let Some(cost) = self.ms(least) else { return (left > 0.0).then_some(least) };
        if cost > left {
            return None;
        }
        let fits = |rows: u32| f64::from(rows) <= REACH * self.most && self.ms(rows).is_some_and(|ms| ms <= left);
        if fits(most) {
            return Some(most);
        }
        let mut rows = least;
        while rows * 2 <= most && fits(rows * 2) {
            rows *= 2;
        }
        Some(rows)
    }

    /// A frame's first strip, `rows` rows as thought to fit: twice as many where every strip lately had that many, and
    /// the last one fitted. Strips all of one size never say what a larger one costs, so one is tried, at the head of a
    /// frame; not again for a while once it has not fitted.
    #[must_use]
    pub fn first(&mut self, rows: u32, most: u32) -> u32 {
        let Some((last, true)) = self.last else { return rows };
        if rows != last || last * 2 > most || self.apart().is_some() {
            return rows;
        }
        if self.rest > 0 {
            self.rest -= 1;
            return rows;
        }
        last * 2
    }
}
