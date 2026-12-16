//! How many times each path winds around the two sides of every edge of a map.
//!
//! Crossing an edge changes a path's winding by how often the path runs along it, a whole number. So once the winding
//! is known in one place it is known all round a spot, going from one edge out of it to the next by angle, and from
//! there along each edge at the spot it leads to. Each connected piece of the map needs one place to start: just left
//! of its leftmost spot, where the winding is that of the edges of other pieces a ray to the left crosses. Nothing is
//! rounded, so nothing can disagree: around each spot the changes sum to none, since every contour is closed.

use super::BooleanError;
use super::grid::{Spot, by_angle, side};
use super::snap::{Map, Tally};
use super::tree::Tree;
use crate::{Bounds, Point};

/// The ways out of each spot: which half of which edge, by angle from the way to the left.
///
/// Edge `e` is way `2 e` out of its lesser end and `2 e + 1` out of its greater.
#[derive(Debug)]
pub(crate) struct Ways {
    starts: Vec<u32>,
    ways: Vec<u32>,
}

impl Ways {
    pub(crate) fn new(map: &Map) -> Self {
        let mut starts = vec![0u32; map.spots.len() + 1];
        for edge in &map.edges {
            starts[edge.ends.0 as usize + 1] += 1;
            starts[edge.ends.1 as usize + 1] += 1;
        }
        for i in 1..starts.len() {
            starts[i] += starts[i - 1];
        }
        let mut next = starts.clone();
        let mut ways = vec![0u32; 2 * map.edges.len()];
        for (e, edge) in (0..).zip(&map.edges) {
            for (way, end) in [(2 * e, edge.ends.0), (2 * e + 1, edge.ends.1)] {
                ways[next[end as usize] as usize] = way;
                next[end as usize] += 1;
            }
        }
        for (at, &spot) in map.spots.iter().enumerate() {
            ways[starts[at] as usize..starts[at + 1] as usize]
                .sort_unstable_by(|&a, &b| by_angle(spot, map.spots[leads(map, a)], map.spots[leads(map, b)]));
        }
        Self { starts, ways }
    }

    /// The ways out of spot `at`, by angle.
    pub(crate) fn out_of(&self, at: usize) -> &[u32] {
        &self.ways[self.starts[at] as usize..self.starts[at + 1] as usize]
    }
}

/// The spot a way leads to.
pub(crate) fn leads(map: &Map, way: u32) -> usize {
    let ends = map.edges[way as usize / 2].ends;
    (if way.is_multiple_of(2) { ends.1 } else { ends.0 }) as usize
}

/// The winding of each path on one side of something.
pub(crate) type Winding = [i32; 2];

/// Each edge's windings: on the side its way from its lesser end to its greater turns to from x toward y (on a screen,
/// the right hand), and on the other.
pub(crate) fn windings(map: &Map, ways: &Ways, asked: &Tally) -> Result<Vec<[Winding; 2]>, BooleanError> {
    let mut known: Vec<Option<[Winding; 2]>> = vec![None; map.edges.len()];
    let mut rays: Option<Tree> = None;
    let mut open: Vec<(usize, Winding)> = Vec::new();
    // The spots are in order by x, so the first not yet reached is the leftmost of a piece.
    let mut seen = vec![false; map.spots.len()];
    let first_piece = (0..map.spots.len()).find(|&at| !ways.out_of(at).is_empty()).unwrap_or(0);
    for leftmost in 0..map.spots.len() {
        if seen[leftmost] || ways.out_of(leftmost).is_empty() {
            continue;
        }
        // Nothing is left of the first piece, and where it is the only one no ray is ever asked for.
        let around = if leftmost == first_piece {
            [0; 2]
        } else {
            let tree = rays.get_or_insert_with(|| Tree::new(&boxes(map)));
            let around = left_of(map, tree, map.spots[leftmost], asked);
            asked.held()?;
            around
        };
        seen[leftmost] = true;
        open.push((leftmost, around));
        // Each spot is opened with the winding just before its first way.
        while let Some((at, mut now)) = open.pop() {
            for &way in ways.out_of(at) {
                let edge = &map.edges[way as usize / 2];
                let before = now;
                // Past a way out along the edge, the runs along it are added; past one back along it, taken off.
                let by = if way.is_multiple_of(2) { 1 } else { -1 };
                now = [now[0] + by * edge.runs[0], now[1] + by * edge.runs[1]];
                let sides = if way.is_multiple_of(2) { [now, before] } else { [before, now] };
                debug_assert!(known[way as usize / 2].is_none_or(|known| known == sides), "two windings for one side");
                known[way as usize / 2] = Some(sides);
                let next = leads(map, way);
                if !seen[next] {
                    seen[next] = true;
                    open.push((next, first(map, ways, next, way, sides)));
                }
            }
        }
    }
    Ok(known.into_iter().map(Option::unwrap_or_default).collect())
}

/// The winding just before the first way out of `at`, where `way` led to it along an edge whose sides have the windings
/// `sides`.
fn first(map: &Map, ways: &Ways, at: usize, way: u32, sides: [Winding; 2]) -> Winding {
    let back = way ^ 1;
    // Just before the way back along the edge is the side it turns from.
    let mut now = if back.is_multiple_of(2) { sides[1] } else { sides[0] };
    for &other in ways.out_of(at).iter().take_while(|&&other| other != back) {
        let runs = map.edges[other as usize / 2].runs;
        let by = if other.is_multiple_of(2) { 1 } else { -1 };
        now = [now[0] - by * runs[0], now[1] - by * runs[1]];
    }
    now
}

fn boxes(map: &Map) -> Vec<Bounds> {
    let spot = |at: u32| map.spots[at as usize].in_steps();
    map.edges.iter().map(|e| Bounds::of(spot(e.ends.0)).with(spot(e.ends.1))).collect()
}

/// The winding just left of `at`, a spot with no edge to its left that touches it: the edges a ray to the left crosses.
fn left_of(map: &Map, tree: &Tree, at: Spot, asked: &Tally) -> Winding {
    let Point { x, y } = at.in_steps();
    let mut sum = [0; 2];
    let near = |b: &Bounds| b.least.x < x && b.least.y <= y && b.most.y > y;
    let boxes = tree.each_near(near, |e| {
        let edge = &map.edges[e as usize];
        let (a, b) = (map.spots[edge.ends.0 as usize], map.spots[edge.ends.1 as usize]);
        // An end level with the ray counts as below it for both the edges that share it.
        let way = match (a.y <= at.y, b.y <= at.y) {
            (false, true) => 1,
            (true, false) => -1,
            _ => return,
        };
        // Going up (y falling), what is right of the edge is on the side it turns to.
        if side(a, b, at) == way {
            sum = [sum[0] + way * edge.runs[0], sum[1] + way * edge.runs[1]];
        }
    });
    asked.add(boxes);
    sum
}
