//! Snap rounding: lines on the grid, crossing as they like, made into edges that meet only at their ends.
//!
//! Greene and Yao (1986), Hobby (1999), Guibas and Marimont (1998). Every end and every crossing, rounded to its spot,
//! is a spot lines must go through; every line is then sent through each such spot whose square it passes, in the order
//! it passes them. What they proved is what the rest of the boolean stands on: the edges that come out cross nowhere,
//! and meet a spot only as an end, however many lines crossed there and however close. It takes one pass, and no edge
//! ends further than half a step each way from the line it came from.

use std::sync::atomic::{AtomicU64, Ordering};

use rocketfactory_core::parallel;

use super::grid::{Spot, along, crossing, lie_together, passes};
use super::tree::{Tree, line_near};
use super::{BooleanError, BooleanLimits};
use crate::Bounds;

/// A line on the grid: a piece of one operand's outline, its ends apart.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line {
    pub(crate) from: Spot,
    pub(crate) to: Spot,
    /// The curve it was flattened from, and where on it its ends are.
    pub(crate) origin: u32,
    pub(crate) t: (f64, f64),
    /// Which path it bounds: 0 the first, 1 the second.
    pub(crate) operand: u8,
}

/// Where an edge came from: a stretch of a curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Label {
    pub(crate) origin: u32,
    /// Where on the curve the edge's lesser end is, and its greater.
    pub(crate) t: (f64, f64),
}

/// An edge of the map, between two spots. Lines that fell together are one edge.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Edge {
    /// Its ends, as places in the map's spots, the lesser first.
    pub(crate) ends: (u32, u32),
    /// How often each path runs along it from the lesser end to the greater, less how often it runs back.
    pub(crate) runs: [i32; 2],
    /// Its labels, as a stretch of the map's.
    pub(crate) labels: (u32, u32),
}

/// Edges that meet only at their ends.
#[derive(Clone, Debug, Default)]
pub(crate) struct Map {
    /// Every spot, in order, each once.
    pub(crate) spots: Vec<Spot>,
    pub(crate) edges: Vec<Edge>,
    pub(crate) labels: Vec<Label>,
}

/// Lines taken by a worker at a time.
const SHARE: usize = 512;

/// One piece of a line between two spots it was sent through.
#[derive(Clone, Copy)]
struct Piece {
    ends: (u32, u32),
    label: Label,
    operand: u8,
    /// 1 where the line ran from the lesser end to the greater.
    way: i32,
}

/// Work counted for every worker together, against one limit, before it is held.
#[derive(Debug)]
pub(crate) struct Tally {
    count: AtomicU64,
    most: u64,
    what: &'static str,
}

impl Tally {
    pub(crate) const fn new(what: &'static str, most: u64) -> Self {
        Self { count: AtomicU64::new(0), most, what }
    }

    /// Counts `more`; whether all so far is within the limit.
    pub(crate) fn add(&self, more: u64) -> bool {
        self.count.fetch_add(more, Ordering::Relaxed).saturating_add(more) <= self.most
    }

    /// What was counted, for a test of how far past the limit it went.
    #[cfg(test)]
    pub(crate) fn counted(&self) -> u64 {
        self.count.load(Ordering::Relaxed)
    }

    pub(crate) fn within(&self) -> bool {
        self.count.load(Ordering::Relaxed) <= self.most
    }

    /// A refusal where more was counted than the limit.
    pub(crate) fn held(&self) -> Result<(), BooleanError> {
        if self.within() { Ok(()) } else { Err(BooleanError::TooMany { what: self.what, most: self.most }) }
    }
}

/// What `find` finds for every line, on every worker, in the lines' order. `find` counts each thing in `kept` before it
/// keeps it, and gives how many boxes it asked, which are counted in `asked`: a worker stops once either is past its
/// limit, whoever passed it, and then the whole is refused. (Where a problem passes both, which of them is said may
/// differ from one run to the next.)
fn over_lines<T: Send>(
    lines: &[Line],
    kept: &Tally,
    asked: &Tally,
    find: impl Fn(usize, &Line, &mut Vec<T>) -> u64 + Sync,
) -> Result<Vec<T>, BooleanError> {
    let shares: Vec<(usize, &[Line])> = lines.chunks(SHARE).enumerate().collect();
    let found = parallel::map(&shares, parallel::workers(), |&(share, lines)| {
        let mut found = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            if !kept.within() || !asked.add(find(share * SHARE + i, line, &mut found)) {
                break;
            }
        }
        found
    });
    kept.held()?;
    asked.held()?;
    let mut all = Vec::new();
    all.reserve_exact(found.iter().map(Vec::len).sum());
    found.into_iter().for_each(|found| all.extend(found));
    Ok(all)
}

/// What `meets` gives for every pair of `lines` that may meet, the earlier first, each counted in `kept`.
fn pairs<T: Send>(
    lines: &[Line],
    kept: &Tally,
    asked: &Tally,
    meets: impl Fn((u32, &Line), (u32, &Line)) -> Option<T> + Sync,
) -> Result<Vec<T>, BooleanError> {
    let boxes: Vec<Bounds> = lines.iter().map(|l| Bounds::of(l.from.in_steps()).with(l.to.in_steps())).collect();
    let tree = Tree::new(&boxes);
    drop(boxes);
    over_lines(lines, kept, asked, |i, line, found| {
        let near = line_near(line.from.in_steps(), line.to.in_steps(), 0.0);
        tree.each_near(near, |j| {
            if j as usize > i
                && let Some(met) = meets((i as u32, line), (j, &lines[j as usize]))
                && kept.add(1)
            {
                found.push(met);
            }
        })
    })
}

/// The lines, two and two, that break the law of an answer: that cross, or lie along one another for more than a spot.
pub(crate) fn broken(lines: &[Line], limits: &BooleanLimits, asked: &Tally) -> Result<Vec<(u32, u32)>, BooleanError> {
    pairs(lines, &Tally::new("crossings", limits.crossings), asked, |(i, a), (j, b)| {
        let (a, b) = ((a.from, a.to), (b.from, b.to));
        (crossing(a.0, a.1, b.0, b.1).is_some() || lie_together(a.0, a.1, b.0, b.1)).then_some((i, j))
    })
}

/// The map of `lines`.
pub(crate) fn round(lines: &[Line], limits: &BooleanLimits, asked: &Tally) -> Result<Map, BooleanError> {
    let kept = Tally::new("crossings", limits.crossings);
    let mut spots = pairs(lines, &kept, asked, |(_, a), (_, b)| crossing(a.from, a.to, b.from, b.to))?;
    spots.reserve_exact(2 * lines.len());
    spots.extend(lines.iter().flat_map(|line| [line.from, line.to]));
    spots.sort_unstable();
    spots.dedup();

    let points: Vec<Bounds> = spots.iter().map(|spot| Bounds::of(spot.in_steps())).collect();
    let tree = Tree::new(&points);
    drop(points);
    // Each crossing parts two lines, and a line is also sent through spots it merely passes, of which there are few.
    let kept = Tally::new("pieces of edges", limits.lines.saturating_add(limits.crossings).saturating_mul(4));
    let mut pieces = over_lines(lines, &kept, asked, |_, line, found| {
        let mut through: Vec<(i128, u32)> = Vec::new();
        let near = line_near(line.from.in_steps(), line.to.in_steps(), 0.5);
        let asked = tree.each_near(near, |place| {
            let spot = spots[place as usize];
            if passes(line.from, line.to, spot) && kept.add(1) {
                through.push((along(line.from, line.to, spot), place));
            }
        });
        through.sort_unstable();
        let whole = along(line.from, line.to, line.to) as f64;
        let t = |part: i128| match part as f64 / whole {
            s if s <= 0.0 => line.t.0,
            s if s >= 1.0 => line.t.1,
            s => line.t.0 + (line.t.1 - line.t.0) * s,
        };
        for pair in through.windows(2) {
            let [(p, a), (q, b)] = [pair[0], pair[1]];
            let forward = a < b;
            let (ends, t) = if forward { ((a, b), (t(p), t(q))) } else { ((b, a), (t(q), t(p))) };
            let label = Label { origin: line.origin, t };
            found.push(Piece { ends, label, operand: line.operand, way: if forward { 1 } else { -1 } });
        }
        asked
    })?;
    pieces.sort_unstable_by(|a, b| {
        a.ends.cmp(&b.ends).then(a.label.origin.cmp(&b.label.origin)).then(a.label.t.0.total_cmp(&b.label.t.0))
    });

    drop(tree);
    let edges = pieces.chunk_by(|a, b| a.ends == b.ends).count();
    let mut map = Map { spots, edges: Vec::with_capacity(edges), labels: Vec::with_capacity(pieces.len()) };
    for together in pieces.chunk_by(|a, b| a.ends == b.ends) {
        let mut runs = [0; 2];
        together.iter().for_each(|piece| runs[usize::from(piece.operand)] += piece.way);
        // Run along and back as often, it bounds nothing for either path.
        if runs == [0; 2] {
            continue;
        }
        let from = map.labels.len() as u32;
        for piece in together {
            if map.labels[from as usize..].last() != Some(&piece.label) {
                map.labels.push(piece.label);
            }
        }
        map.edges.push(Edge { ends: together[0].ends, runs, labels: (from, map.labels.len() as u32) });
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::super::grid::side;
    use super::*;

    fn line(from: (i64, i64), to: (i64, i64), operand: u8) -> Line {
        let spot = |(x, y)| Spot { x, y };
        Line { from: spot(from), to: spot(to), origin: 0, t: (0.0, 1.0), operand }
    }

    const fn comparisons(most: u64) -> Tally {
        Tally::new("comparisons of two edges", most)
    }

    fn map(lines: &[Line]) -> Map {
        round(lines, &BooleanLimits::DEFAULT, &comparisons(u64::MAX)).expect("a map")
    }

    /// Asks every pair of edges, in whole numbers, whether they meet anywhere but at an end they share.
    fn meet_only_at_ends(map: &Map) {
        let ends = |e: &Edge| (map.spots[e.ends.0 as usize], map.spots[e.ends.1 as usize]);
        for (i, e) in map.edges.iter().enumerate() {
            let (a, b) = ends(e);
            for (at, &spot) in map.spots.iter().enumerate() {
                if at as u32 != e.ends.0 && at as u32 != e.ends.1 && side(a, b, spot) == 0 {
                    let within = along(a, b, spot) > 0 && along(b, a, spot) > 0;
                    assert!(!within, "{spot:?} is on the edge {a:?} to {b:?}");
                }
            }
            for f in &map.edges[i + 1..] {
                let (c, d) = ends(f);
                assert!(crossing(a, b, c, d).is_none(), "{a:?} to {b:?} crosses {c:?} to {d:?}");
                assert!(e.ends != f.ends, "one edge twice");
            }
        }
    }

    #[test]
    fn edges_meet_only_at_their_ends_however_thick_the_crossings() {
        let mut state = 5u64;
        let mut next = move |most: i64| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 20) as i64 % (2 * most + 1) - most
        };
        // On so few spots that nearly every square a line passes is one another line ends or crosses in.
        for most in [3, 6, 12, 40, 1_000, 1 << 39] {
            for _ in 0..12 {
                let lines: Vec<Line> = (0..40)
                    .map(|i| line((next(most), next(most)), (next(most), next(most)), i % 2))
                    .filter(|l| l.from != l.to)
                    .collect();
                let map = map(&lines);
                meet_only_at_ends(&map);
                // Every path through the map still starts and ends where its lines did: what runs out of each spot less
                // what runs in is as it was.
                let mut sums = std::collections::BTreeMap::new();
                let mut add = |spot: Spot, operand: usize, by: i32| {
                    *sums.entry((spot, operand)).or_insert(0) += by;
                };
                for l in &lines {
                    add(l.from, usize::from(l.operand), 1);
                    add(l.to, usize::from(l.operand), -1);
                }
                for e in &map.edges {
                    for operand in 0..2 {
                        add(map.spots[e.ends.0 as usize], operand, -e.runs[operand]);
                        add(map.spots[e.ends.1 as usize], operand, e.runs[operand]);
                    }
                }
                assert!(sums.values().all(|&sum| sum == 0));
            }
        }
    }

    #[test]
    fn lines_that_fall_together_are_one_edge() {
        let map =
            map(&[line((0, 0), (9, 0), 0), line((9, 0), (3, 0), 1), line((3, 0), (6, 0), 0), line((0, 0), (9, 0), 0)]);
        let edges: Vec<_> = map.edges.iter().map(|e| (map.spots[e.ends.0 as usize].x, e.runs)).collect();
        assert_eq!(edges, [(0, [2, 0]), (3, [3, -1]), (6, [2, -1])]);
        let back = self::map(&[line((0, 0), (9, 4), 0), line((9, 4), (0, 0), 0)]);
        assert!(back.edges.is_empty(), "there and back is nothing");
    }

    #[test]
    fn a_label_says_where_on_its_curve_each_end_is() {
        let map = map(&[line((8, 4), (0, 0), 0), line((4, 0), (4, 9), 1)]);
        let edge = map.edges.iter().find(|e| map.spots[e.ends.0 as usize] == Spot { x: 0, y: 0 }).expect("an edge");
        assert_eq!(map.labels[edge.labels.0 as usize].t, (1.0, 0.5), "the first line runs toward its lesser end");
    }

    #[test]
    fn every_worker_counts_against_one_limit_and_nothing_past_it_is_kept() {
        // Many shares of lines, each share alone past the limit: what all of them kept together is within it.
        let most = 1_000;
        let (kept, asked) = (Tally::new("crossings", most), comparisons(u64::MAX));
        let held = AtomicU64::new(0);
        let lines = vec![line((0, 0), (9, 9), 0); 20 * SHARE];
        let refused = over_lines(&lines, &kept, &asked, |_, _, found| {
            for _ in 0..10 {
                if kept.add(1) {
                    held.fetch_add(1, Ordering::Relaxed);
                    found.push(());
                }
            }
            1
        });
        assert_eq!(refused, Err(BooleanError::TooMany { what: "crossings", most }));
        assert_eq!(held.into_inner(), most);
    }

    #[test]
    fn what_passes_a_limit_is_refused_before_it_is_kept() {
        let comb: Vec<Line> = (0..60)
            .flat_map(|i| [line((i * 10 + 5, 0), (i * 10 + 5, 600), 0), line((0, i * 10 + 5), (600, i * 10 + 5), 1)])
            .collect();
        let made = |limits: BooleanLimits| round(&comb, &limits, &comparisons(limits.tests));
        let refused = |limits: BooleanLimits| made(limits).expect_err("a refusal");
        let few = BooleanLimits { crossings: 3_599, ..BooleanLimits::DEFAULT };
        assert_eq!(refused(few), BooleanError::TooMany { what: "crossings", most: 3_599 });
        assert!(made(BooleanLimits { crossings: 3_600, ..few }).is_ok());
        let idle = BooleanLimits { tests: 1_000, ..BooleanLimits::DEFAULT };
        assert_eq!(refused(idle), BooleanError::TooMany { what: "comparisons of two edges", most: 1_000 });
    }

    #[test]
    fn one_outstanding_search_per_share_including_unstarted_shares() {
        let shares = parallel::MOST_WORKERS + 1;
        let lines = vec![line((0, 0), (1, 1), 0); shares * SHARE];
        let boxes = 17;
        let demand = lines.len() as u64 * boxes;
        for _ in 0..4 {
            for most in [0, demand - 1, demand] {
                let asked = comparisons(most);
                let found = over_lines::<()>(&lines, &Tally::new("items", 0), &asked, |_, _, _| boxes);
                assert_eq!(found.is_ok(), most == demand);
                assert_eq!(asked.counted(), if most == 0 { shares as u64 * boxes } else { demand });
                assert!(asked.counted() <= most + shares as u64 * boxes);
            }
        }
        let limits = BooleanLimits::DEFAULT;
        let visits = 4 * (limits.lines + limits.crossings);
        assert!(u32::try_from(2 * visits).is_ok());
        let outstanding = (4 * limits.lines).div_ceil(SHARE as u64) * (2 * visits + 1) + 512;
        assert!(limits.tests + outstanding < 1 << 38);
    }

    #[test]
    fn visits_count_both_ends_before_making_pieces() {
        let limits = BooleanLimits { lines: 5, crossings: 0, ..BooleanLimits::DEFAULT };
        let run = |lines: &[Line]| round(lines, &limits, &comparisons(limits.tests));
        for _ in 0..4 {
            // 2 + 3 + 4 + 5 + 6 visits. Moving the shortest span adds one visit.
            let mut lines: Vec<_> = (1..=5).map(|x| line((0, 0), (x, 0), 0)).collect();
            assert!(run(&lines).is_ok());
            lines[0] = line((1, 0), (3, 0), 0);
            assert_eq!(
                run(&lines).expect_err("21 visits"),
                BooleanError::TooMany { what: "pieces of edges", most: 20 }
            );
        }
    }
}
