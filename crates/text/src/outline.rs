//! Positioned unhinted paths. Reserve the glyph-specific bound before entering the font.
use super::*;
use rocketfactory_font::{Pen, Point};
/// Layout-space coordinates, positive y down.
pub type Position = [f64; 2];
#[derive(Debug)]
/// One contour operation.
pub enum Command {
    /// Start at this point.
    Move(Position),
    /// Straight segment to the endpoint.
    Line(Position),
    /// Quadratic control and endpoint.
    Quad(Position, Position),
    /// Cubic controls and endpoint.
    Cubic(Position, Position, Position),
    /// Close the contour.
    Close,
}
#[derive(Debug)]
/// One positioned glyph path.
pub struct Outline {
    /// Commands in drawing order.
    pub commands: Vec<Command>,
}
struct Sink<'a> {
    b: &'a mut Budget,
    out: &'a mut Vec<Command>,
    g: &'a Glyph,
    size: f64,
    em: u16,
    failed: bool,
}
impl Sink<'_> {
    fn point(&self, p: Point) -> Position {
        let x = p.x.scaled(self.size, self.em);
        let y = -p.y.scaled(self.size, self.em);
        let g = self.g;
        let (dx, dy) = match g.orientation {
            Orientation::Upright => (x, if g.mirror { g.advance - y - 2. * g.offset[1] } else { y }),
            Orientation::Turned => (-y, if g.mirror { g.advance - x } else { x }),
            Orientation::Horizontal => (if g.mirror { g.advance - x } else { x }, y),
        };
        [g.x + g.offset[0] + dx, g.y + g.offset[1] + dy]
    }
    fn push(&mut self, cmd: Command) {
        if !self.failed {
            if self.b.reserve(self.out, 1).is_err() { self.failed = true } else { self.out.push(cmd) }
        }
    }
}
impl Pen for Sink<'_> {
    fn move_to(&mut self, p: Point) {
        self.push(Command::Move(self.point(p)))
    }
    fn line_to(&mut self, p: Point) {
        self.push(Command::Line(self.point(p)))
    }
    fn quad_to(&mut self, c: Point, p: Point) {
        self.push(Command::Quad(self.point(c), self.point(p)))
    }
    fn cubic_to(&mut self, c: Point, d: Point, p: Point) {
        self.push(Command::Cubic(self.point(c), self.point(d), self.point(p)))
    }
    fn close(&mut self) {
        self.push(Command::Close)
    }
}
impl Layout {
    /// Draw the entire layout with its original face order and coordinates.
    pub fn outlines(&self, fonts: &Fonts<'_>) -> Result<Vec<Outline>, Error> {
        if !self.faces.iter().map(|x| x.0).eq(fonts.faces.iter().map(|x| x.id())) {
            return Err(Error::Invalid("outline face list"));
        }
        let hard = TextLimits::default();
        let mut b = Budget {
            left: self.limits.outline_steps.min(hard.outline_steps),
            memory: self
                .limits
                .outline_bytes
                .min(hard.outline_bytes)
                .min(self.limits.memory.min(hard.memory).saturating_sub(self.kept)),
            used: 0,
            peak: 0,
            face: 0,
            bytes: 0..0,
            max: 0,
        };
        let mut paths = vec![];
        for g in &self.glyphs {
            b.face = g.face;
            b.bytes = g.bytes.clone();
            let f = fonts.faces[g.face];
            let cost = if g.hidden { 1 } else { f.outline_work(g.id, &self.faces[g.face].1)? };
            b.left = b.left.checked_sub(cost).ok_or_else(|| b.err("outline steps"))?;
            b.reserve(&mut paths, 1).map_err(|_| b.err("outline memory"))?;
            let mut commands = vec![];
            if !g.hidden {
                let scratch = f.outline_scratch(g.id)?;
                b.hold(scratch).map_err(|_| b.err("outline memory"))?;
                let mut pen = Sink {
                    b: &mut b,
                    out: &mut commands,
                    g,
                    size: self.size,
                    em: f.metrics().units_per_em,
                    failed: false,
                };
                f.outline_at(g.id, &self.faces[g.face].1, &mut pen)?;
                if pen.failed {
                    return Err(b.err("outline memory"));
                }
                b.used -= scratch;
            }
            paths.push(Outline { commands })
        }
        Ok(paths)
    }
}
