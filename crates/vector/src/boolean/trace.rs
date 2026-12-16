//! The edges a boolean keeps, joined into contours and put back on the curves they came from.

use super::grid::{Grid, Spot};
use super::snap::{Label, Line, Map, Tally};
use super::wind::{Ways, leads};
use super::{BooleanError, BooleanLimits, snap};
use crate::{Contour, Curve, Path, Point, Segment};

/// A stretch of a contour of the answer along one curve.
#[derive(Clone, Debug)]
struct Run {
    origin: u32,
    t: (f64, f64),
    /// The spots it goes through, its ends among them, as places in the map's.
    spots: Vec<u32>,
    /// Whether it is kept as the lines between its spots.
    flat: bool,
}

/// The answer before it is a path: each contour's runs.
pub(crate) struct Traced<'a> {
    map: &'a Map,
    grid: Grid,
    curves: &'a [Curve],
    tolerance: f64,
    runs: Vec<Run>,
    /// How many of the runs each contour has, in order.
    contours: Vec<usize>,
    /// Where each spot two runs meet at is, by its place in the map's.
    places: std::collections::BTreeMap<u32, Point>,
}

impl<'a> Traced<'a> {
    /// The contours of the edges `keep` says yes to, what is filled on the right hand of each edge (as it turns from x
    /// toward y): 1 for an edge kept as it runs from its lesser end to its greater, -1 the other way, 0 for none.
    pub(crate) fn new(map: &'a Map, ways: &Ways, keep: &[i8], curves: &'a [Curve], grid: Grid, tolerance: f64) -> Self {
        let mut traced =
            Self { map, grid, curves, tolerance, runs: Vec::new(), contours: Vec::new(), places: Default::default() };
        let mut around = vec![0u32; 2 * map.edges.len()];
        for at in 0..map.spots.len() {
            (0..).zip(ways.out_of(at)).for_each(|(i, &way)| around[way as usize] = i);
        }
        let kept = |way: u32| keep[way as usize / 2] == if way.is_multiple_of(2) { 1 } else { -1 };
        let mut taken = vec![false; map.edges.len()];
        for start in 0..map.edges.len() {
            if keep[start] == 0 || taken[start] {
                continue;
            }
            let mut way = 2 * start as u32 + u32::from(keep[start] < 0);
            let mut contour = Vec::new();
            while !taken[way as usize / 2] {
                taken[way as usize / 2] = true;
                contour.push(way);
                // What is filled lies just before the way back, by angle: the next edge is the first one met turning
                // into it. So two parts that only touch at a spot are two contours.
                let out = ways.out_of(leads(map, way));
                let back = around[way as usize ^ 1] as usize;
                let turned = (1..=out.len()).map(|i| out[(back + out.len() - i) % out.len()]);
                let Some(next) = turned.into_iter().find(|&way| kept(way)) else { break };
                way = next;
            }
            traced.put(&contour);
        }
        traced.settle(&[]);
        traced.let_go_of_thin();
        traced
    }

    /// Lets go of contours that were wide as lines and are not as curves: what lies between two curves nearly the same is
    /// as wide as their lines stray, until it is put back on them.
    fn let_go_of_thin(&mut self) {
        let mut kept = Vec::with_capacity(self.runs.len());
        let mut runs = std::mem::take(&mut self.runs).into_iter();
        let contours = std::mem::take(&mut self.contours).into_iter().filter(|&count| {
            let contour: Vec<Run> = runs.by_ref().take(count).collect();
            let curves: Vec<Curve> = contour.iter().flat_map(|run| self.drawn(run)).collect();
            let about = curves[0].start();
            let area: f64 = curves.iter().map(|curve| curve.swept(about)).sum();
            let length: f64 = curves.iter().map(|curve| curve.start().distance(curve.end())).sum();
            let wide = !thin(area, length, self.grid.step);
            if wide {
                kept.extend(contour);
            }
            wide
        });
        self.contours = contours.collect();
        self.runs = kept;
    }

    /// Takes in a contour, its ways in order, unless it is thinner than the grid tells apart.
    fn put(&mut self, contour: &[u32]) {
        let spots: Vec<Spot> = contour.iter().map(|&way| self.map.spots[leads(self.map, way ^ 1)]).collect();
        let (area, length) = measured(&spots);
        if thin(area, length, 1.0) {
            return;
        }
        let labels = |i: usize| {
            let way = contour[i % contour.len()];
            let (from, to) = self.map.edges[way as usize / 2].labels;
            let back = way % 2 == 1;
            self.map.labels[from as usize..to as usize].iter().map(move |label| {
                let (a, b) = label.t;
                Label { origin: label.origin, t: if back { (b, a) } else { (a, b) } }
            })
        };
        // Whether a stretch goes on along its curve, the same way.
        let goes_on = |one: &Label, next: &Label| {
            one.origin == next.origin && one.t.1 == next.t.0 && (one.t.0 < one.t.1) == (next.t.0 < next.t.1)
        };
        let joined = |i: usize| labels(i).any(|one| labels(i + 1).any(|next| goes_on(&one, &next)));
        let count = contour.len();
        let start = (0..count).find(|&i| !joined(i + count - 1)).unwrap_or(0);
        let mut made = 0;
        let mut i = start;
        while i < start + count {
            let mut along: Vec<Label> = labels(i).collect();
            let mut spots = vec![leads(self.map, contour[i % count] ^ 1) as u32];
            loop {
                spots.push(leads(self.map, contour[i % count]) as u32);
                i += 1;
                if i == start + count {
                    break;
                }
                let on: Vec<Label> = along
                    .iter()
                    .filter_map(|one| {
                        let next = labels(i).find(|next| goes_on(one, next))?;
                        Some(Label { t: (one.t.0, next.t.1), ..*one })
                    })
                    .collect();
                if on.is_empty() {
                    break;
                }
                along = on;
            }
            // Where several curves run here, the first: each is as good.
            if let Some(first) = along.into_iter().min_by_key(|label| label.origin) {
                self.runs.push(Run { origin: first.origin, t: first.t, spots, flat: false });
                made += 1;
            }
        }
        self.contours.push(made);
    }

    /// Says where every spot that runs meet at is, those of `pinned` runs back on the grid.
    fn settle(&mut self, pinned: &[bool]) {
        // Each end of a run: its spot, its run, and whether it is the end the run goes to.
        let mut ends: Vec<(u32, usize, bool)> = Vec::with_capacity(2 * self.runs.len());
        for (i, run) in self.runs.iter().enumerate() {
            ends.push((run.spots[0], i, false));
            ends.push((run.spots[run.spots.len() - 1], i, true));
        }
        ends.sort_unstable();
        for here in ends.chunk_by(|a, b| a.0 == b.0) {
            let spot = here[0].0;
            let on_grid = self.grid.point(self.map.spots[spot as usize]);
            let back = here.iter().any(|&(_, run, _)| pinned.get(run).is_some_and(|&p| p));
            if !pinned.is_empty() && !back {
                continue;
            }
            let place = if back { on_grid } else { self.meeting(here, on_grid) };
            self.places.insert(spot, place);
        }
    }

    /// Where the runs that end `here` meet: where two of their curves cross, sought on the curves themselves from where
    /// their lines crossed, which for one curve going on from another is the end they share. Where no crossing is found
    /// near, the spot.
    fn meeting(&mut self, here: &[(u32, usize, bool)], on_grid: Point) -> Point {
        let at = |runs: &[Run], &(_, run, to): &(u32, usize, bool)| {
            let run = &runs[run];
            (run.origin, if to { run.t.1 } else { run.t.0 })
        };
        // An end of one of the paths' own curves stays where it is, to the bit: a crossing sought from it would be as near
        // as f64 rounds, and no nearer.
        let whole = here.iter().map(|end| at(&self.runs, end)).filter(|(_, t)| *t == 0.0 || *t == 1.0);
        if let Some((origin, t)) = whole.min_by_key(|end| end.0) {
            let curve = self.curves[origin as usize];
            return if t == 0.0 { curve.start() } else { curve.end() };
        }
        // Two ends on one curve a few steps apart are one place on it: its lines bend there, and each run stopped at its
        // own.
        let curves = self.curves;
        let near = 8.0 * self.grid.step;
        let same = |a: (u32, f64), b: (u32, f64)| {
            a.0 == b.0 && (a.1 - b.1).abs() * curves[a.0 as usize].velocity(a.1).length() <= near
        };
        let one = at(&self.runs, &here[0]);
        let Some(other) = here.iter().map(|end| at(&self.runs, end)).find(|end| !same(one, *end)) else {
            return on_grid;
        };
        let (a, b) = (&curves[one.0 as usize], &curves[other.0 as usize]);
        let Some((t, u)) = cross(a, one.1, b, other.1) else { return on_grid };
        // The lines were within the tolerance of their curves, and the spot within a step of the lines: so the crossing is
        // within a few tolerances of the spot across either curve, and along them as much further as they cross flat.
        let place = a.at(t).lerp(b.at(u), 0.5);
        let (p, q) = (a.velocity(t), b.velocity(u));
        let flat = p.cross(q).abs() / (p.length() * q.length());
        if place.distance(on_grid) * flat > 4.0 * self.tolerance {
            return on_grid;
        }
        // Where a curve crosses itself the two places have to stay two.
        if one.0 == other.0 && (t - u).abs() < 0.5 * (one.1 - other.1).abs() {
            return on_grid;
        }
        // Every run that ends on either curve here ends where it was found to, a run that both leaves and comes back at
        // each end. One that would be turned about by that was meant to end elsewhere: then so are they all.
        let were: Vec<(usize, (f64, f64))> = here.iter().map(|end| (end.1, self.runs[end.1].t)).collect();
        for end in here {
            let was = at(&self.runs, end);
            let found = if same(one, was) {
                t
            } else if same(other, was) {
                u
            } else {
                continue;
            };
            let run = &mut self.runs[end.1];
            *(if end.2 { &mut run.t.1 } else { &mut run.t.0 }) = found;
        }
        let turned = |&(run, was): &(usize, (f64, f64))| {
            let is = self.runs[run].t;
            is.0 == is.1 || (is.0 < is.1) != (was.0 < was.1)
        };
        if were.iter().any(turned) {
            were.iter().for_each(|&(run, was)| self.runs[run].t = was);
            return on_grid;
        }
        place
    }

    /// What a run draws, from its first place to its last.
    fn drawn(&self, run: &Run) -> Vec<Curve> {
        let place = |spot: u32| {
            self.places.get(&spot).copied().unwrap_or_else(|| self.grid.point(self.map.spots[spot as usize]))
        };
        if run.flat {
            return run.spots.windows(2).map(|pair| Curve::Line([place(pair[0]), place(pair[1])])).collect();
        }
        let curve = &self.curves[run.origin as usize];
        let part = match run.t {
            (0.0, 1.0) => *curve,
            (1.0, 0.0) => curve.reversed(),
            (t, u) => curve.between(t, u),
        };
        vec![part.with_ends(place(run.spots[0]), place(run.spots[run.spots.len() - 1]))]
    }

    /// Holds the answer to its law: no two of its edges cross but at their ends or lie along one another, read at a
    /// quarter of the tolerance. (That no run goes the other way along its curve than its lines did is held where its ends
    /// are placed.)
    /// Where two runs do, both are kept as the lines the edges were, their ends on the grid, and it is asked again.
    /// Each time at least one more run is lines, and lines alone are the map's own edges, which cross nowhere; past a few
    /// times all that is left of those contours is made lines at once. Returns how many curves are kept as lines.
    pub(crate) fn hold(&mut self, limits: &BooleanLimits, asked: &Tally) -> Result<usize, BooleanError> {
        for times in 0.. {
            // Read four times as finely, a curve is twice as many lines.
            let most = 4 * limits.lines;
            let tolerance = self.tolerance / 4.0;
            let mut count = 0u64;
            for run in &self.runs {
                count = self.drawn(run).iter().map(|curve| curve.pieces(tolerance)).fold(count, u64::saturating_add);
                if count > most {
                    return Err(BooleanError::TooMany { what: "lines in the answer", most });
                }
            }
            let mut lines = Vec::with_capacity(count as usize);
            for (run, number) in self.runs.iter().zip(0u32..) {
                for curve in self.drawn(run) {
                    put_on(&self.grid, &curve, tolerance, (0.0, 1.0), |from, to, t| {
                        lines.push(Line { from, to, origin: number, t, operand: 0 });
                    });
                }
            }
            let mut broken = vec![false; self.runs.len()];
            for (i, j) in snap::broken(&lines, limits, asked)? {
                broken[lines[i as usize].origin as usize] = true;
                broken[lines[j as usize].origin as usize] = true;
            }
            if times >= 4 {
                let mut from = 0;
                for &count in &self.contours {
                    let contour = &mut broken[from..from + count];
                    if times >= 8 || contour.contains(&true) {
                        contour.fill(true);
                    }
                    from += count;
                }
            }
            let new = self.runs.iter().zip(&broken).filter(|(run, broken)| **broken && !run.flat).count();
            if new == 0 {
                break;
            }
            self.runs.iter_mut().zip(&broken).for_each(|(run, &broken)| run.flat |= broken);
            self.settle(&broken);
        }
        let curved = |run: &&Run| run.flat && !matches!(self.curves[run.origin as usize], Curve::Line(_));
        Ok(self.runs.iter().filter(curved).count())
    }

    /// The answer as a path.
    pub(crate) fn path(&self) -> Result<Path, BooleanError> {
        let mut runs = self.runs.iter();
        let contours = self.contours.iter().map(|&count| {
            let curves: Vec<Curve> = runs.by_ref().take(count).flat_map(|run| self.drawn(run)).collect();
            let start = curves[0].start();
            let next = curves.iter().cycle().skip(1);
            debug_assert!(curves.iter().zip(next).all(|(a, b)| a.end() == b.start()), "a corner in two places");
            let mut segments: Vec<Segment> = curves.into_iter().map(Segment::from).collect();
            // A line back to the start is the one a closed contour closes itself with.
            if segments.len() > 1 && segments.last() == Some(&Segment::Line(start)) {
                segments.pop();
            }
            Contour::new(start, segments, true)
        });
        Ok(Path::new(contours.collect::<Result<_, _>>().map_err(BooleanError::Path)?))
    }
}

/// Gives `each` the lines `curve` is on the grid, within `tolerance`: between which spots, and where on the curve, which
/// is the stretch `t` of its own. What falls within one spot is part of the line before it.
pub(crate) fn put_on(
    grid: &Grid,
    curve: &Curve,
    tolerance: f64,
    t: (f64, f64),
    mut each: impl FnMut(Spot, Spot, (f64, f64)),
) {
    let mut from = (grid.spot(curve.start()), t.0);
    let mut last: Option<(Spot, Spot, (f64, f64))> = None;
    curve.walk(curve.pieces(tolerance), |s, point| {
        let to = grid.spot(point);
        let at = if s >= 1.0 { t.1 } else { t.0 + (t.1 - t.0) * s };
        if to == from.0 {
            if let Some((.., (_, end))) = &mut last {
                (*end, from.1) = (at, at);
            }
            return;
        }
        if let Some((a, b, t)) = last.replace((from.0, to, (from.1, at))) {
            each(a, b, t);
        }
        from = (to, at);
    });
    if let Some((a, b, t)) = last {
        each(a, b, t);
    }
}

/// Whether a contour is no wider, on the whole, than two steps: twice its area over its length all round is the width of
/// a thin one.
fn thin(twice_area: f64, length: f64, step: f64) -> bool {
    twice_area.abs() <= 2.0 * step * length
}

/// Twice the area of a contour on the grid, and its length, in steps.
fn measured(spots: &[Spot]) -> (f64, f64) {
    let first = spots[0].in_steps();
    let next = spots.iter().cycle().skip(1);
    spots.iter().zip(next).fold((0.0, 0.0), |(area, length), (a, b)| {
        let (a, b) = (a.in_steps() - first, b.in_steps() - first);
        (area + a.cross(b), length + a.distance(b))
    })
}

/// Where the curves `a` and `b` cross, sought by Newton's step from `t` on the one and `u` on the other, each step
/// halved until it brings the two nearer: where they cross flat a whole step goes far past.
fn cross(a: &Curve, t: f64, b: &Curve, u: f64) -> Option<(f64, f64)> {
    let (mut t, mut u) = (t, u);
    let mut gap = b.at(u) - a.at(t);
    'nearer: for _ in 0..32 {
        let (p, q) = (a.velocity(t), b.velocity(u));
        let turn = p.cross(q);
        if turn.abs() <= 1e-9 * p.length() * q.length() {
            break;
        }
        let (mut dt, mut du) = (gap.cross(q) / turn, gap.cross(p) / turn);
        for _ in 0..8 {
            let next = ((t + dt).clamp(0.0, 1.0), (u + du).clamp(0.0, 1.0));
            let left = b.at(next.1) - a.at(next.0);
            if left.length() < gap.length() {
                (t, u, gap) = (next.0, next.1, left);
                continue 'nearer;
            }
            (dt, du) = (dt / 2.0, du / 2.0);
        }
        // No step brings the two nearer: f64 tells them no further apart, or they come no nearer here.
        break;
    }
    let reach = a.hull().union(b.hull());
    let size = [reach.least, reach.most].map(|p| p.x.abs().max(p.y.abs())).into_iter().fold(0.0, f64::max);
    (gap.length() <= size * 1e-12 + reach.width().max(reach.height()) * 1e-10).then_some((t, u))
}
