//! A file's samples brought into the working space: each made a fraction of its depth, through the file's transfer
//! function to linear light, and moved to the working space's primaries. Alpha is straight, as the stack keeps it.

use rocketfactory_colour::{Conversion, TransferFunction, WorkingSpace};
use rocketfactory_core::Rgba;
use rocketfactory_formats::Encoding;

/// Turns a file's samples into the working space's colours.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Decoder {
    conversion: Conversion,
    transfer: TransferFunction,
    most: f32,
}

impl Decoder {
    /// For samples of `bits` in `encoding`, into `space`.
    pub(crate) const fn new(space: WorkingSpace, encoding: Encoding, bits: u32) -> Self {
        match encoding {
            Encoding::Srgb => Self::from(WorkingSpace::LinearSrgb, TransferFunction::Srgb, space, bits),
            Encoding::WorkingLinear => Self::from(space, TransferFunction::Linear, space, bits),
        }
    }

    /// For samples of `bits` in `from`'s primaries through `transfer`, into `space`.
    pub(crate) const fn from(from: WorkingSpace, transfer: TransferFunction, space: WorkingSpace, bits: u32) -> Self {
        let most = if bits == 8 { 255.0 } else { 65_535.0 };
        Self { conversion: from.conversion_to(space), transfer, most }
    }

    /// Red, green, blue and alpha samples as a straight colour.
    pub(crate) fn colour(&self, [r, g, b, a]: [u16; 4]) -> Rgba {
        let linear = |v: u16| self.transfer.to_linear(f32::from(v) / self.most);
        self.conversion.apply(Rgba { r: linear(r), g: linear(g), b: linear(b), a: f32::from(a) / self.most })
    }

    /// A sample as a fraction, as a mask's value is.
    pub(crate) fn fraction(&self, v: u16) -> f32 {
        f32::from(v) / self.most
    }
}
