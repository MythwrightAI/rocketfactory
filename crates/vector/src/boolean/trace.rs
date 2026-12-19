//! The edges a boolean keeps, joined into contours and put back on the curves they came from.

use std::collections::BTreeMap;

use super::grid::{Grid, Spot};
use super::snap::{Label, Line, Map, Tally};
use super::wind::{Ways, leads};
use super::{BooleanError, BooleanLimits, snap};
use crate::{Contour, Curve, Path, Point, Segment};

/// A stretch of a contour of the answer along one curve.
#[derive(Clone, Debug)]
struct Run {
    origin: u32,
    /// Where on its curve its lines began and ended, which says which way it runs and never changes.
    own: (f64, f64),
    /// Where it begins and ends now: there, or at the crossing its corner was put at.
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
    /// The ends of every run in the order of their spots: the spot, the run, and whether it is the end the run goes to.
    ends: Vec<(u32, usize, bool)>,
    /// The corner at each spot that runs end at, by its place in the map's: one for every run that ends there.
    corners: BTreeMap<u32, Corner>,
}

/// Where runs meet.
#[derive(Clone, Copy, Debug)]
struct Corner {
    place: Point,
    /// Whether it is the grid's own point, every run that ends there ending where its lines did: it stays so.
    pinned: bool,
}

impl Run {
    /// Whether it no longer runs along its curve the way its lines did.
    fn turned(&self) -> bool {
        !self.flat && (self.t.0 == self.t.1 || (self.t.0 < self.t.1) != (self.own.0 < self.own.1))
    }

    fn end(&self, to: bool) -> f64 {
        if to { self.t.1 } else { self.t.0 }
    }

    fn spot(&self, to: bool) -> u32 {
        self.spots[if to { self.spots.len() - 1 } else { 0 }]
    }
}

impl<'a> Traced<'a> {
    /// The contours of the edges `keep` says yes to, what is filled on the right hand of each edge (as it turns from x
    /// toward y): 1 for an edge kept as it runs from its lesser end to its greater, -1 the other way, 0 for none. `most`
    /// is the limit on lines, which holds for the points a contour is read at to be shown thin.
    pub(crate) fn new(
        map: &'a Map,
        ways: &Ways,
        keep: &[i8],
        curves: &'a [Curve],
        grid: Grid,
        tolerance: f64,
        most: u64,
    ) -> Self {
        let (runs, contours, ends, corners) = (Vec::new(), Vec::new(), Vec::new(), BTreeMap::new());
        let mut traced = Self { map, grid, curves, tolerance, runs, contours, ends, corners };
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
        traced.place();
        traced.let_go_of_thin(most);
        traced
    }

    /// Says where every corner is: where its runs meet, but on the grid wherever a run kept as lines passes.
    fn place(&mut self) {
        self.settle();
        self.pin(self.loose());
    }

    /// The corners a run kept as lines passes, at its ends or on its way, that are not the grid's own points. Its lines
    /// are the map's edges, which cross nothing and are near their curve; put through a corner that was moved along two
    /// other curves, they would be neither. So there may be none.
    fn loose(&self) -> Vec<u32> {
        let moved = |spot: &u32| self.corners.get(spot).is_some_and(|corner| !corner.pinned);
        self.runs.iter().filter(|run| run.flat).flat_map(|run| run.spots.iter().copied()).filter(moved).collect()
    }

    /// Lets go of contours that were wide as lines and are not as curves: what lies between two curves nearly the same is
    /// as wide as their lines stray, until it is put back on them.
    fn let_go_of_thin(&mut self, most: u64) {
        let mut kept = Vec::with_capacity(self.runs.len());
        let mut runs = std::mem::take(&mut self.runs).into_iter();
        let contours = std::mem::take(&mut self.contours).into_iter().filter(|&count| {
            let contour: Vec<Run> = runs.by_ref().take(count).collect();
            let wide = !self.thin_as_curves(&contour, most);
            if wide {
                kept.extend(contour);
            }
            wide
        });
        self.contours = contours.collect();
        self.runs = kept;
        self.find_ends();
    }

    fn thin_as_curves(&self, contour: &[Run], most: u64) -> bool {
        let curves: Vec<Curve> = contour.iter().flat_map(|run| self.drawn(run)).collect();
        let about = curves[0].start();
        let area: f64 = curves.iter().map(|curve| curve.swept(about)).sum();
        let length: f64 = curves.iter().map(|curve| curve.start().distance(curve.end())).sum();
        let step = self.grid.step;
        if !narrow(area, length, step) {
            return false;
        }
        // Read to a step, which few contours ever are: those this narrow. The points are counted before they are held,
        // against what the answer's lines are held to, each of which is larger; one of more is kept as it is.
        let pieces = |curve: &Curve| curve.pieces(step).min(1 << 12);
        let count = curves.iter().map(pieces).fold(1, u64::saturating_add);
        if count > most.saturating_mul(4) {
            return false;
        }
        let mut points = Vec::with_capacity(count as usize);
        points.push(about);
        for curve in &curves {
            curve.walk(pieces(curve), |_, point| points.push(point));
        }
        points.pop();
        folds_flat(&points, WIDEST * step)
    }

    /// Finds which runs end at each spot.
    fn find_ends(&mut self) {
        self.ends.clear();
        self.ends.reserve_exact(2 * self.runs.len());
        for (i, run) in self.runs.iter().enumerate() {
            self.ends.extend([(run.spot(false), i, false), (run.spot(true), i, true)]);
        }
        self.ends.sort_unstable();
    }

    /// The ends of runs at `spot`, as a stretch of `ends`.
    fn ends_at(&self, spot: u32) -> std::ops::Range<usize> {
        self.ends.partition_point(|end| end.0 < spot)..self.ends.partition_point(|end| end.0 <= spot)
    }

    /// Takes in a contour, its ways in order, unless it is thinner than the grid tells apart.
    fn put(&mut self, contour: &[u32]) {
        let first = self.map.spots[leads(self.map, contour[0] ^ 1)].in_steps();
        let spot = |&way: &u32| self.map.spots[leads(self.map, way ^ 1)].in_steps() - first;
        let points: Vec<Point> = contour.iter().map(spot).collect();
        let next = points.iter().cycle().skip(1);
        let (area, length) = points
            .iter()
            .zip(next)
            .fold((0.0, 0.0), |(area, length), (a, b)| (area + a.cross(*b), length + a.distance(*b)));
        if narrow(area, length, 1.0) && folds_flat(&points, WIDEST) {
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
        // An edge's labels are in the order of their curves, and one may have as many as there are curves along it: each is
        // looked for among the next edge's, not held against them all.
        let next_of = |one: &Label, i: usize| {
            let way = contour[i % contour.len()];
            let (from, to) = self.map.edges[way as usize / 2].labels;
            let of = &self.map.labels[from as usize..to as usize];
            let at = of.partition_point(|label| label.origin < one.origin);
            let many = of[at..].iter().take_while(|label| label.origin == one.origin).count();
            labels(i).skip(at).take(many).find(|next| goes_on(one, next))
        };
        let joined = |i: usize| labels(i).any(|one| next_of(&one, i + 1).is_some());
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
                        let next = next_of(one, i)?;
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
                // One whose two ends f64 tells no further apart on its curve has no way along it to keep to.
                let flat = first.t.0 == first.t.1;
                self.runs.push(Run { origin: first.origin, own: first.t, t: first.t, spots, flat });
                made += 1;
            }
        }
        self.contours.push(made);
    }

    /// Puts every corner where its runs meet. None is taken that would turn a run about, so afterwards none is turned.
    fn settle(&mut self) {
        self.find_ends();
        let mut from = 0;
        while from < self.ends.len() {
            let spot = self.ends[from].0;
            let to = self.ends_at(spot).end;
            let place = self.meeting(from..to, self.on_grid(spot));
            let pinned = place.is_none();
            self.corners.insert(spot, Corner { place: place.unwrap_or(self.on_grid(spot)), pinned });
            from = to;
        }
    }

    fn on_grid(&self, spot: u32) -> Point {
        self.grid.point(self.map.spots[spot as usize])
    }

    /// Puts the corners at `open` back on the grid, and every end of a run there back where its lines had it: the two go
    /// together, or the run would be another stretch of its curve than lies between its corners. Where that turns a run
    /// about, its other corner goes back too, and so on. It comes to an end, since a corner once back stays, and a run
    /// with both its ends back runs as its lines did.
    fn pin(&mut self, mut open: Vec<u32>) {
        while let Some(spot) = open.pop() {
            let place = self.on_grid(spot);
            if self.corners.insert(spot, Corner { place, pinned: true }).is_some_and(|corner| corner.pinned) {
                continue;
            }
            for i in self.ends_at(spot) {
                let (_, run, to) = self.ends[i];
                let run = &mut self.runs[run];
                if to {
                    run.t.1 = run.own.1
                } else {
                    run.t.0 = run.own.0
                }
                if run.turned() {
                    open.push(run.spot(!to));
                }
            }
        }
    }

    /// Where the runs whose ends are `here` meet: where two of their curves cross, sought on the curves themselves from
    /// where their lines crossed, which for one curve going on from another is the end they share. Their ends are moved
    /// to it along their curves. `None` where no crossing is found near, or one that does not suit every run that ends
    /// here: then each keeps its own end, and the corner is the grid's point.
    fn meeting(&mut self, here: std::ops::Range<usize>, on_grid: Point) -> Option<Point> {
        let curves = self.curves;
        let ends = &self.ends[here];
        let at = |&(_, run, to): &(u32, usize, bool)| (self.runs[run].origin, self.runs[run].end(to));
        // A run that is not moved along its curve is bent to its corner instead, by no more than its lines strayed from
        // the curve, and the few steps the grid moved them.
        let near = self.tolerance + 4.0 * self.grid.step;
        let suits = |end: (u32, f64), place: Point| curves[end.0 as usize].at(end.1).distance(place) <= near;
        // An end of one of the paths' own curves stays where it is, to the bit: a crossing sought from it would be as near
        // as f64 rounds, and no nearer.
        let whole = ends.iter().map(at).filter(|(_, t)| *t == 0.0 || *t == 1.0);
        if let Some((origin, t)) = whole.min_by_key(|end| end.0) {
            let curve = curves[origin as usize];
            let place = if t == 0.0 { curve.start() } else { curve.end() };
            return ends.iter().map(at).all(|end| suits(end, place)).then_some(place);
        }
        // Two ends on one curve a few steps apart are one place on it: its lines bend there, and each run stopped at its
        // own.
        let same = |a: (u32, f64), b: (u32, f64)| {
            a.0 == b.0 && (a.1 - b.1).abs() * curves[a.0 as usize].velocity(a.1).length() <= 8.0 * self.grid.step
        };
        let one = at(&ends[0]);
        let other = ends.iter().map(at).find(|end| !same(one, *end))?;
        let (a, b) = (&curves[one.0 as usize], &curves[other.0 as usize]);
        let (t, u) = cross(a, one.1, b, other.1)?;
        // The lines were within the tolerance of their curves, and the spot within a step of the lines: so the crossing is
        // within a few tolerances of the spot across either curve, and along them as much further as they cross flat.
        let place = a.at(t).lerp(b.at(u), 0.5);
        let (p, q) = (a.velocity(t), b.velocity(u));
        let flat = p.cross(q).abs() / (p.length() * q.length());
        // Where a curve crosses itself the two places have to stay two.
        let one_place = one.0 == other.0 && (t - u).abs() < 0.5 * (one.1 - other.1).abs();
        if place.distance(on_grid) * flat > 4.0 * self.tolerance || one_place {
            return None;
        }
        // The runs on either of the two curves end at the crossing, which is on both. Any other run here is one whose
        // lines came by the same spot, and its curve may not come by the crossing.
        let mut found = Vec::with_capacity(ends.len());
        for end in ends {
            let was = at(end);
            if same(one, was) {
                found.push(t);
            } else if same(other, was) {
                found.push(u);
            } else if suits(was, place) {
                found.push(was.1);
            } else {
                return None;
            }
        }
        // One that would be turned about by that was meant to end elsewhere: then so are they all.
        let ends: Vec<(usize, bool)> = ends.iter().map(|&(_, run, to)| (run, to)).collect();
        let were: Vec<(f64, f64)> = ends.iter().map(|&(run, _)| self.runs[run].t).collect();
        for (&(run, to), &t) in ends.iter().zip(&found) {
            let run = &mut self.runs[run];
            *(if to { &mut run.t.1 } else { &mut run.t.0 }) = t;
        }
        if ends.iter().any(|&(run, _)| self.runs[run].turned()) {
            // In the other order, so a run with both its ends here is put back as it was before the first was moved.
            for (&(run, _), &was) in ends.iter().zip(&were).rev() {
                self.runs[run].t = was;
            }
            return None;
        }
        Some(place)
    }

    /// What a run draws, from its first place to its last.
    fn drawn(&self, run: &Run) -> Vec<Curve> {
        let place = |spot: u32| self.corners.get(&spot).map_or_else(|| self.on_grid(spot), |corner| corner.place);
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
    /// quarter of the tolerance. (That no run goes the other way along its curve than its lines did is held wherever a
    /// corner is placed, and asked of every answer as it is made into a path.)
    /// Where two runs do, both are kept as the lines the edges were, every corner on them on the grid, and it is asked
    /// again.
    /// Each time at least one more run is lines, and lines alone are the map's own edges, which cross nowhere; past a few
    /// times all that is left of those contours is made lines at once. Returns how many curves are kept as lines.
    pub(crate) fn hold(&mut self, limits: &BooleanLimits, asked: &Tally) -> Result<usize, BooleanError> {
        for times in 0.. {
            // Read four times as finely, a curve is twice as many lines.
            let most = limits.lines.saturating_mul(4);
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
            self.pin(self.loose());
        }
        let curved = |run: &&Run| run.flat && !matches!(self.curves[run.origin as usize], Curve::Line(_));
        Ok(self.runs.iter().filter(curved).count())
    }

    /// The answer as a path.
    pub(crate) fn path(&self) -> Result<Path, BooleanError> {
        debug_assert!(!self.runs.iter().any(Run::turned), "a piece runs its curve the other way than its lines did");
        debug_assert!(
            self.runs
                .iter()
                .filter(|run| run.flat)
                .flat_map(|run| &run.spots)
                .all(|spot| { self.corners.get(spot).is_none_or(|corner| corner.place == self.on_grid(*spot)) }),
            "lines go through a corner that was moved"
        );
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

/// The widest a contour may be anywhere and be let go, in steps: what is filled then changes within four of its edge.
const WIDEST: f64 = 8.0;

/// Whether a contour is no wider on the whole than two steps: twice its area over its length all round. That alone does
/// not make it thin: a wide part with a hair long enough is as narrow as that too.
fn narrow(twice_area: f64, length: f64, step: f64) -> bool {
    twice_area.abs() <= 2.0 * step * length
}

/// Whether the closed contour of `points` is nowhere wider than `wide`: whether from some point of it two hands, one
/// going each way round, can go to where they meet and never be further apart than that. (So the one side can be drawn
/// over to the other with no point going further; every point within it is passed on the way, and is as near the edge as
/// that. It may say no of a thin one, and then it is kept.)
fn folds_flat(points: &[Point], wide: f64) -> bool {
    let order = |key: fn(Point) -> f64| (0..points.len()).min_by(|&i, &j| key(points[i]).total_cmp(&key(points[j])));
    // The ends of a long thin thing are furthest out some way, and a contour starts at a corner.
    let mut starts: Vec<usize> = [|p: Point| p.x, |p: Point| -p.x, |p: Point| p.y, |p: Point| -p.y]
        .into_iter()
        .filter_map(order)
        .chain([0])
        .collect();
    starts.sort_unstable();
    starts.dedup();
    starts.into_iter().any(|start| folds_from(points, start, wide))
}

fn folds_from(points: &[Point], start: usize, wide: f64) -> bool {
    let count = points.len();
    let on = |i: usize| points[(start + i) % count];
    let back = |i: usize| points[(start + count - i % count) % count];
    // The point of the line from `a` to `b` nearest `p`.
    let nearest = |a: Point, b: Point, p: Point| {
        let along = b - a;
        let whole = along.dot(along);
        if whole == 0.0 { a } else { a.lerp(b, (along.dot(p - a) / whole).clamp(0.0, 1.0)) }
    };
    // How many points each hand has passed, and where it is.
    let (mut i, mut j, mut a, mut b) = (0, 0, on(0), on(0));
    while i + j + 1 < count {
        // Either goes to its next point, the other as near to it as its own line takes it: whichever is nearer.
        let (next, last) = (on(i + 1), back(j + 1));
        let (b_there, a_there) = (nearest(b, last, next), nearest(a, next, last));
        if next.distance(b_there) <= last.distance(a_there) {
            (i, a, b) = (i + 1, next, b_there);
        } else {
            (j, a, b) = (j + 1, a_there, last);
        }
        if a.distance(b) > wide {
            return false;
        }
    }
    true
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_that_starts_as_lines_holds_the_corners_it_passes_on_the_grid() {
        // One whose ends are one place on its curve, as f64 tells, though it passes a spot between: no drawing known comes
        // to it, so it is made by hand. At that spot two other curves meet, and cross a hundredth away.
        let p = Point::new;
        let curves = [
            Curve::Quadratic([p(0.0, 0.0), p(1.0, 1.0), p(2.0, 0.0)]),
            Curve::Quadratic([p(0.0, 1.0), p(1.0, 1.0), p(2.0, 1.0)]),
            Curve::Quadratic([p(1.0, 0.0), p(1.0, 1.0), p(1.0, 2.0)]),
        ];
        let tolerance = 1.0 / 64.0;
        let grid = Grid::new(curves[0].hull().union(curves[2].hull()), tolerance);
        let places = [(1.01, 0.999), (1.01, 1.0), (1.01, 1.001), (0.5, 1.0), (1.0, 1.5)];
        let spots = places.map(|(x, y)| grid.spot(p(x, y))).to_vec();
        let map = Map { spots, edges: Vec::new(), labels: Vec::new() };
        let run = |origin, own, spots: &[u32], flat| Run { origin, own, t: own, spots: spots.to_vec(), flat };
        let runs = vec![
            run(0, (0.5, 0.5), &[0, 1, 2], true),
            run(1, (0.25, 0.505), &[3, 1], false),
            run(2, (0.5, 0.75), &[1, 4], false),
        ];
        let (contours, ends, corners) = (vec![3], Vec::new(), BTreeMap::new());
        let mut traced = Traced { map: &map, grid, curves: &curves, tolerance, runs, contours, ends, corners };
        // By themselves the two put the corner where they cross.
        traced.settle();
        assert_eq!((traced.corners[&1].place, traced.runs[1].t), (p(1.0, 1.0), (0.25, 0.5)));
        traced.runs.iter_mut().for_each(|run| run.t = run.own);
        traced.place();
        assert_eq!(traced.corners[&1].place, traced.on_grid(1));
        assert_eq!(traced.runs[1].t, (0.25, 0.505), "and what ends there ends where its lines did");
        let drawn: Vec<Point> = traced.drawn(&traced.runs[0]).iter().flat_map(|c| [c.start(), c.end()]).collect();
        assert_eq!(drawn, [0, 1, 1, 2].map(|spot| traced.on_grid(spot)), "the lines are the grid's");
    }

    #[test]
    fn a_contour_of_more_points_than_may_be_held_is_kept_unasked() {
        // Out along a curve and back four steps beside it.
        let p = |x: f64, y: f64| Point::new(x, y);
        let out = Curve::Cubic([p(0.0, 0.0), p(30.0, 40.0), p(70.0, 40.0), p(100.0, 0.0)]);
        let grid = Grid::new(out.hull(), 1.0 / 64.0);
        let beside = out.reversed().map(|at| at + p(0.0, 4.0 * grid.step));
        let curves = [out, beside];
        let spots = vec![grid.spot(p(0.0, 0.0)), grid.spot(p(100.0, 0.0))];
        let map = Map { spots, edges: Vec::new(), labels: Vec::new() };
        let t = (0.0, 1.0);
        let run = |origin, spots: [u32; 2]| Run { origin, own: t, t, spots: spots.to_vec(), flat: false };
        let contour = vec![run(0, [0, 1]), run(1, [1, 0])];
        let (contours, ends, corners) = (Vec::new(), Vec::new(), BTreeMap::new());
        let (runs, tolerance) = (Vec::new(), 1.0 / 64.0);
        let traced = Traced { map: &map, grid, curves: &curves, tolerance, runs, contours, ends, corners };
        let points = curves.iter().map(|curve| curve.pieces(grid.step)).sum::<u64>() + 1;
        assert!(points > 1_000, "{points}");
        assert!(traced.thin_as_curves(&contour, points.div_ceil(4)), "thin, and shown so");
        assert!(!traced.thin_as_curves(&contour, points.div_ceil(4) - 1), "thin, and not asked");
        // At L = 1, a triangle fits exactly with its starting point. A fourth side
        // takes the count to five, so even this one-step-wide strip must be kept.
        let spots =
            [(0., 0.), (100., 0.), (100., 1.), (0., 1.)].map(|(x, y)| grid.spot(p(x * grid.step, y * grid.step)));
        let map = Map { spots: spots.to_vec(), ..Map::default() };
        let traced = Traced { map: &map, ..traced };
        let strip = |spots: Vec<u32>| Run { spots, flat: true, ..run(0, [0, 1]) };
        for _ in 0..3 {
            assert!(traced.thin_as_curves(&[strip(vec![0, 1, 2, 0])], 1));
            assert!(!traced.thin_as_curves(&[strip(vec![0, 1, 2, 3, 0])], 1));
            assert!(traced.thin_as_curves(&[strip(vec![0, 1, 2, 3, 0])], 2));
        }
    }

    fn points(all: &[(f64, f64)]) -> Vec<Point> {
        all.iter().map(|&(x, y)| Point::new(x, y)).collect()
    }

    #[test]
    fn a_contour_folds_flat_only_where_it_is_nowhere_wide() {
        // A hair, bent, its points opposite one another or not; begun at its tip, in its side, or at its other end.
        let hair = [(0.0, 0.0), (50.0, 0.0), (90.0, 40.0), (200.0, 40.0), (90.0, 43.0), (49.0, 3.0), (20.0, 3.0)];
        for from in 0..hair.len() {
            let mut turned = points(&hair);
            turned.rotate_left(from);
            assert!(folds_flat(&turned, 8.0), "from {from}");
            assert!(!folds_flat(&turned, 1.0), "from {from}: it is three wide");
            turned.reverse();
            assert!(folds_flat(&turned, 8.0), "from {from}, the other way round");
        }
        // The same with a block at either end or on the way, however long the rest.
        for long in [1e2, 1e6, 1e9] {
            let at_end = [(0.0, 0.0), (20.0, 0.0), (20.0, 9.0), (long, 9.0), (20.0, 10.0), (20.0, 20.0), (0.0, 20.0)];
            let between = [(-long, 9.0), (0.0, 9.0), (0.0, 0.0), (20.0, 0.0), (20.0, 9.0), (long, 9.0), (0.0, 20.0)];
            assert!(!folds_flat(&points(&at_end), 8.0), "{long} long");
            assert!(!folds_flat(&points(&between), 8.0), "{long} long");
        }
        // A ring drawn as one contour, cut through: thin all round, and no tip of its is the end of a fold of all of it.
        let turns = |count: usize, r: f64| {
            (0..count).map(move |i| {
                let (x, y) = crate::turn(359.0 * i as f64 / (count - 1) as f64, Point::default()).apply((r, 0.0));
                Point::new(x, y)
            })
        };
        let ring: Vec<Point> = turns(90, 500.0).chain(turns(90, 503.0).collect::<Vec<_>>().into_iter().rev()).collect();
        assert!(folds_flat(&ring, 8.0), "a ring with a cut is a hair bent round");
        let disc: Vec<Point> = turns(90, 500.0).collect();
        assert!(!folds_flat(&disc, 8.0));
    }
}
