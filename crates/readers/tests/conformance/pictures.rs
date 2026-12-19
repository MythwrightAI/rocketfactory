//! Pictures as the comparison sees them: 8-bit sRGB, premultiplied RGBA, row by row.

use rocketfactory_colour::{Premultiplied, WorkingSpace};
use rocketfactory_core::{Rect, Rgba, linear_to_srgb};
use rocketfactory_raster::{Stack, composite};
use rocketfactory_readers::svg::{self, Svg};
use rocketfactory_readers::{ReadError, ReadOptions, png};
use rocketfactory_vector::{Affine, Group, Item, Paint, Shape};

pub(crate) type Pixel = [u8; 4];

/// A picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Picture {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) pixels: Vec<Pixel>,
}

impl Picture {
    pub(crate) fn at(&self, x: usize, y: usize) -> Pixel {
        self.pixels[y * self.width + x]
    }

    /// How many pixels anything covers.
    pub(crate) fn covered(&self) -> usize {
        self.pixels.iter().filter(|p| p[3] != 0).count()
    }
}

/// What every read here is made with: the readers' defaults, linear sRGB.
pub(crate) fn options() -> ReadOptions {
    ReadOptions::default()
}

/// Every colour of `items` encoded to sRGB, alpha kept. Laid in a linear stack, they are laid as SVG lays colours. Every
/// kind of item and paint is matched by name, with no arm for the rest, so a new kind does not build until it is encoded.
pub(crate) fn encode(items: &mut [Item]) {
    for item in items {
        match item {
            Item::Shape(Shape { path: _, transform: _, opacity: _, fill, stroke }) => {
                if let Some(Paint { rule: _, colour }) = fill {
                    encoded(colour);
                }
                if let Some((_, colour)) = stroke {
                    encoded(colour);
                }
            }
            Item::Gradient { .. } => unreachable!("gradient drawings are encoded after compositing"),
            Item::Group(Group { transform: _, opacity: _, items }) => encode(items),
        }
    }
}

fn encoded(c: &mut Rgba) {
    *c = Rgba { r: linear_to_srgb(c.r), g: linear_to_srgb(c.g), b: linear_to_srgb(c.b), a: c.a };
}

/// The size resvg's harness draws a drawing of `size` at: its size rounded, at least 1, then 300 pixels wide and the
/// height rounded up, in f32 as resvg reckons it; or, for a file drawn at its own size, the size rounded.
pub(crate) fn resvg_size(size: (f64, f64), own: bool) -> (u32, u32) {
    let (w, h) = ((size.0 as f32).round().max(1.0), (size.1 as f32).round().max(1.0));
    if own {
        return (w as u32, h as u32);
    }
    (300, (300.0 * h / w).ceil() as u32)
}

// Gradient stops are already encoded. Use the actual linear compositor for these
// pictures and encode the composite once, just as in the picture entry point.
pub(crate) fn gradients(items: &[Item]) -> bool {
    items.iter().any(|item| match item {
        Item::Group(group) => gradients(&group.items),
        Item::Gradient { .. } => true,
        Item::Shape(_) => false,
    })
}

/// The file read, its colours encoded, as [`svg::picture_of`] takes it.
pub(crate) fn read(bytes: &[u8]) -> Result<Svg, ReadError> {
    let mut svg = svg::read(bytes, WorkingSpace::LinearSrgb, &options().svg)?;
    if !gradients(&svg.drawing.items) {
        encode(&mut svg.drawing.items);
    }
    Ok(svg)
}

/// `svg` (encoded) drawn on `width` by `height` pixels, its size stretched to them as resvg's harness does, then moved
/// `shift` pixels right and down; read back with no transfer.
pub(crate) fn ours(svg: &Svg, width: u32, height: u32, shift: f64) -> Result<Picture, ReadError> {
    let (w, h) = svg.drawing.size;
    let to = Affine { xx: f64::from(width) / w, yy: f64::from(height) / h, x0: shift, y0: shift, ..Affine::IDENTITY };
    let stack = svg::picture_of(svg, &options(), width, height, &to)?;
    if gradients(&svg.drawing.items) {
        return Ok(linear(&stack, width, height));
    }
    Ok(out(&stack, width, height, |p| [p.r, p.g, p.b, p.a].map(byte)))
}

/// An SVG of a 200-unit box holding `body`, encoded and drawn 300 pixels square, moved `shift` pixels: the faults' pictures.
pub(crate) fn drawn(body: &str, shift: f64) -> Picture {
    let text = format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 200 200'>{body}</svg>");
    let svg = read(text.as_bytes()).expect("a fault's drawing is read");
    ours(&svg, 300, 300, shift).expect("a fault's drawing is drawn")
}

/// A stack laid in linear light, composited and brought to 8-bit sRGB, premultiplied.
pub(crate) fn linear(stack: &Stack, width: u32, height: u32) -> Picture {
    out(stack, width, height, |p| {
        if p.a <= 0.0 {
            return [0; 4];
        }
        let colour = [p.r, p.g, p.b].map(|c| byte(linear_to_srgb((c / p.a).clamp(0.0, 1.0)) * p.a));
        [colour[0], colour[1], colour[2], byte(p.a)]
    })
}

/// The reference PNG, read by the readers' own PNG reader.
pub(crate) fn reference(png: &[u8], width: u32, height: u32) -> Picture {
    let stack = png::read(png, &options()).expect("a reference is read by the readers' PNG reader");
    linear(&stack, width, height)
}

fn byte(c: f32) -> u8 {
    (c * 255.0).round().clamp(0.0, 255.0) as u8
}

fn out(stack: &Stack, width: u32, height: u32, each: impl Fn(Premultiplied) -> Pixel) -> Picture {
    let rect = Rect::new(0, 0, width as i32, height as i32);
    let pixels = composite(stack, rect).expect("a picture is composited");
    Picture { width: width as usize, height: height as usize, pixels: pixels.into_iter().map(each).collect() }
}
