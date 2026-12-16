//! Boxes kept so that those near something are found without asking every one.
//!
//! A packed tree: the boxes are put in the order a Hilbert curve visits their middles, so boxes that are near are near
//! in the order too, and each run of eight is held by one box above them, up to one that holds all (Kamel and Faloutsos
//! 1993). It is built once and only read after.

use crate::{Bounds, Point};

/// Boxes under one.
const UNDER: usize = 8;

/// A tree of boxes, each known by its place in the list it was made from.
#[derive(Clone, Debug)]
pub(crate) struct Tree {
    /// Every level's boxes, the leaves first and the one over all last.
    boxes: Vec<Bounds>,
    /// The place in the list of each leaf.
    places: Vec<u32>,
    /// Where each level starts in `boxes`.
    levels: Vec<usize>,
}

impl Tree {
    /// The tree of `boxes`.
    pub(crate) fn new(boxes: &[Bounds]) -> Self {
        let all = boxes.iter().copied().reduce(Bounds::union).unwrap_or(Bounds::of(Point::default()));
        let scale = |from: f64, size: f64, at: f64| if size > 0.0 { (at - from) / size * 65_535.0 } else { 0.0 };
        let mut order: Vec<(u32, u32)> = boxes
            .iter()
            .zip(0..)
            .map(|(b, place)| {
                let middle = b.least.lerp(b.most, 0.5);
                let x = scale(all.least.x, all.width(), middle.x) as u32;
                let y = scale(all.least.y, all.height(), middle.y) as u32;
                (hilbert(x, y), place)
            })
            .collect();
        order.sort_unstable();
        let places: Vec<u32> = order.into_iter().map(|(_, place)| place).collect();
        // Each level is an eighth of the one under it, and one over: less than a seventh of the leaves in all.
        let mut held: Vec<Bounds> = Vec::with_capacity(places.len() + places.len() / (UNDER - 1) + 16);
        held.extend(places.iter().map(|&place| boxes[place as usize]));
        let mut levels = vec![0];
        let mut from = 0;
        while held.len() - from > 1 {
            let to = held.len();
            levels.push(to);
            for i in (from..to).step_by(UNDER) {
                let over = held[i..to.min(i + UNDER)].iter().copied().reduce(Bounds::union);
                held.extend(over);
            }
            from = to;
        }
        Self { boxes: held, places, levels }
    }

    /// Gives `each` the place of every box `near` says yes to. `near` is asked of boxes over others first, so it must
    /// say yes to a box that holds one it says yes to. Returns how many boxes it was asked of.
    pub(crate) fn each_near(&self, near: impl Fn(&Bounds) -> bool, mut each: impl FnMut(u32)) -> u64 {
        if self.places.is_empty() {
            return 0;
        }
        let mut asked = 0;
        let mut open = vec![(self.levels.len() - 1, self.boxes.len() - 1)];
        while let Some((level, at)) = open.pop() {
            asked += 1;
            if !near(&self.boxes[at]) {
                continue;
            }
            if level == 0 {
                each(self.places[at]);
                continue;
            }
            let below = self.levels[level - 1];
            let from = below + (at - self.levels[level]) * UNDER;
            let to = (from + UNDER).min(self.levels[level]);
            open.extend((from..to).map(|under| (level - 1, under)));
        }
        asked
    }
}

/// Whether a line from `a` to `b`, `wide` to each side, may reach a box: never no where it does.
pub(crate) fn line_near(a: Point, b: Point, wide: f64) -> impl Fn(&Bounds) -> bool {
    let reach = Bounds::of(a).with(b);
    let (least, most) = (reach.least - Point::new(wide, wide), reach.most + Point::new(wide, wide));
    let d = b - a;
    move |held: &Bounds| {
        if held.least.x > most.x || held.most.x < least.x || held.least.y > most.y || held.most.y < least.y {
            return false;
        }
        // The box's middle no further from the line than the box reaches toward it.
        let middle = held.least.lerp(held.most, 0.5) - a;
        let half = Point::new(0.5 * held.width() + wide, 0.5 * held.height() + wide);
        let (p, q) = (d.x * middle.y, d.y * middle.x);
        let toward = d.x.abs() * half.y + d.y.abs() * half.x;
        (p - q).abs() <= toward + (toward + p.abs() + q.abs()) * 1e-14
    }
}

/// Where a Hilbert curve over a square of 2^16 cells a side visits the cell `(x, y)`.
fn hilbert(mut x: u32, mut y: u32) -> u32 {
    let mut at = 0;
    let mut s = 1u32 << 15;
    while s > 0 {
        let (right, up) = (u32::from(x & s > 0), u32::from(y & s > 0));
        at += s * s * ((3 * right) ^ up);
        if up == 0 {
            if right == 1 {
                (x, y) = (65_535 - x, 65_535 - y);
            }
            (x, y) = (y, x);
        }
        s /= 2;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxes(count: usize) -> Vec<Bounds> {
        let mut state = 9u64;
        let mut next = move || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        (0..count)
            .map(|_| {
                let at = Point::new(next() * 100.0, next() * 100.0);
                Bounds::of(at).with(at + Point::new(next() * 5.0, next() * 5.0))
            })
            .collect()
    }

    #[test]
    fn it_finds_what_asking_every_box_finds() {
        for count in [0, 1, 2, 8, 9, 64, 65, 1_000] {
            let all = boxes(count);
            let tree = Tree::new(&all);
            for asked in boxes(40) {
                let near = |b: &Bounds| {
                    b.least.x <= asked.most.x
                        && b.most.x >= asked.least.x
                        && b.least.y <= asked.most.y
                        && b.most.y >= asked.least.y
                };
                let mut found = Vec::new();
                tree.each_near(near, |place| found.push(place));
                found.sort_unstable();
                let every: Vec<u32> = (0..).zip(&all).filter(|(_, b)| near(b)).map(|(i, _)| i).collect();
                assert_eq!(found, every, "of {count}");
            }
        }
    }

    #[test]
    fn it_asks_few_and_a_long_line_passes_boxes_by() {
        let all = boxes(1_000);
        let tree = Tree::new(&all);
        let (a, b) = (Point::new(0.0, 0.0), Point::new(100.0, 100.0));
        let near = line_near(a, b, 0.0);
        let mut found = 0;
        let asked = tree.each_near(&near, |_| found += 1);
        assert!(found > 10 && asked < 700, "{asked} asked to find {found} along a line across all of it");
        // None the line reaches is passed by: every one with corners on both its sides is found.
        let across = all.iter().filter(|b| {
            let side = |x: f64, y: f64| y > x;
            side(b.least.x, b.most.y) != side(b.most.x, b.least.y)
        });
        assert!(across.clone().all(&near), "{}", across.count());
    }
}
