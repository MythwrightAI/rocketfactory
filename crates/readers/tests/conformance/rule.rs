//! The comparison: the colour-line rule on premultiplied RGBA, asked both ways (council of rocketfactory-96).
//!
//! A pixel of one picture passes where it lies within the tolerance, in every channel, of the segment between two
//! colours of the other picture's 3 x 3 neighbourhood at the same place (one colour may stand as both). An antialiased
//! edge, or a shift within a pixel, gives a blend of the colours beside it, which lies on such a segment; a wrong colour,
//! or a shape missing, does not. The tolerance is [`FLAT`] where either neighbourhood is flat, and [`EDGE`] only where
//! both have an edge.

use std::fmt;

use crate::pictures::{Picture, Pixel};

/// The tolerance where either picture is flat. A ceiling: it may only fall, held by a flat fill 9 off (`faults`).
pub(crate) const FLAT: u8 = 8;
/// The tolerance where both pictures have an edge. A ceiling: it may only fall, held by a hairline `#303030` for black,
/// 48 off (`faults`).
pub(crate) const EDGE: u8 = 40;
/// How near the whole line through two neighbouring colours every failing pixel of a `sampling` file must lie.
pub(crate) const WHOLE_LINE: u8 = 8;

const _: () = assert!(FLAT <= 8 && EDGE <= 40 && WHOLE_LINE <= 8, "the tolerances are ceilings that only fall");

/// What a comparison found: failing pixels and the worst distance, ours against the reference and the reference
/// against ours, distances rounded to whole steps of 255.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Figures {
    pub(crate) failing: [usize; 2],
    pub(crate) worst: [u32; 2],
}

impl Figures {
    pub(crate) fn passes(&self) -> bool {
        self.failing == [0, 0]
    }
}

impl fmt::Display for Figures {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ([a, b], [c, d]) = (self.failing, self.worst);
        write!(f, "failing {a}/{b}, worst {c}/{d}")
    }
}

type Colour = [f32; 4];

/// The distinct colours of `picture`'s 3 x 3 neighbourhood at `(x, y)`, and how many.
fn near(picture: &Picture, x: usize, y: usize) -> ([Colour; 9], usize) {
    let mut out = [[0.0; 4]; 9];
    let mut n = 0;
    for v in y.saturating_sub(1)..=(y + 1).min(picture.height - 1) {
        for u in x.saturating_sub(1)..=(x + 1).min(picture.width - 1) {
            let c = picture.at(u, v).map(f32::from);
            if !out[..n].contains(&c) {
                out[n] = c;
                n += 1;
            }
        }
    }
    (out, n)
}

/// Whether every channel's range in a neighbourhood is within [`FLAT`].
fn flat(near: &[Colour]) -> bool {
    (0..4).all(|c| {
        let (low, high) = near.iter().fold((f32::MAX, f32::MIN), |(l, h), n| (l.min(n[c]), h.max(n[c])));
        high - low <= f32::from(FLAT)
    })
}

/// How far `p` is, in its worst channel, from the nearest point of the line from `a` to `b`: stopped at each end, or
/// the whole line.
fn off(p: Colour, a: Colour, b: Colour, stopped: bool) -> f32 {
    let (from, along): (Colour, Colour) = (std::array::from_fn(|c| p[c] - a[c]), std::array::from_fn(|c| b[c] - a[c]));
    let dot = from.iter().zip(&along).fold(0.0, |sum, (f, l)| sum + f * l);
    let len = along.iter().fold(0.0, |sum, l| sum + l * l);
    let t = if len > 0.0 { dot / len } else { 0.0 };
    let t = if stopped { t.clamp(0.0, 1.0) } else { t };
    from.iter().zip(&along).map(|(f, l)| (f - t * l).abs()).fold(0.0, f32::max)
}

/// The least distance from `p` to a line between two colours of `near`, or the first found within `within`.
fn least(p: Colour, near: &[Colour], stopped: bool, within: f32) -> f32 {
    let mut least = f32::MAX;
    for (i, a) in near.iter().enumerate() {
        for b in &near[i..] {
            least = least.min(off(p, *a, *b, stopped));
            if least <= within {
                return least;
            }
        }
    }
    least
}

/// A pixel where the two pictures differ, and what is known of it.
struct Differing {
    /// The pixel of each, and the other's neighbourhood there: ours against the reference's, then the other way.
    sides: [(Colour, [Colour; 9], usize); 2],
    edge: bool,
}

fn differing<'a>(ours: &'a Picture, reference: &'a Picture) -> impl Iterator<Item = Differing> + 'a {
    assert_eq!((ours.width, ours.height), (reference.width, reference.height), "pictures of one size are compared");
    (0..ours.pixels.len()).filter(move |&at| ours.pixels[at] != reference.pixels[at]).map(move |at| {
        let (x, y) = (at % ours.width, at / ours.width);
        let (theirs, n) = near(reference, x, y);
        let (mine, m) = near(ours, x, y);
        let edge = !flat(&theirs[..n]) && !flat(&mine[..m]);
        let colour = |p: Pixel| p.map(f32::from);
        Differing { sides: [(colour(ours.pixels[at]), theirs, n), (colour(reference.pixels[at]), mine, m)], edge }
    })
}

/// The two pictures compared, both ways.
pub(crate) fn compare(ours: &Picture, reference: &Picture) -> Figures {
    let mut figures = Figures::default();
    for pixel in differing(ours, reference) {
        let t = f32::from(if pixel.edge { EDGE } else { FLAT });
        for (side, (p, near, n)) in pixel.sides.iter().enumerate() {
            let d = least(*p, &near[..*n], true, t);
            if d > t {
                figures.failing[side] += 1;
                figures.worst[side] = figures.worst[side].max(least(*p, &near[..*n], true, -1.0).round() as u32);
            }
        }
    }
    figures
}

/// Whether a failing file may be listed as `sampling`, a right drawing against a right reference: every failing pixel,
/// both ways, lies where both pictures have an edge, and within [`WHOLE_LINE`] of the whole line through two colours
/// of the other picture's neighbourhood. A coverage difference moves a pixel along that line; a wrong colour moves it
/// off. The first pixel that breaks either is said.
pub(crate) fn sampling(ours: &Picture, reference: &Picture) -> Result<(), String> {
    let names = ["ours", "the reference's"];
    for pixel in differing(ours, reference) {
        let t = f32::from(if pixel.edge { EDGE } else { FLAT });
        for (side, (p, near, n)) in pixel.sides.iter().enumerate() {
            if least(*p, &near[..*n], true, t) <= t {
                continue;
            }
            if !pixel.edge {
                return Err(format!("a failing pixel of {} lies on flat ground", names[side]));
            }
            let whole = least(*p, &near[..*n], false, -1.0);
            if whole > f32::from(WHOLE_LINE) {
                return Err(format!("a failing pixel of {} is {whole:.0} off the whole line", names[side]));
            }
        }
    }
    Ok(())
}
