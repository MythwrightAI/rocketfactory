//! Colours leaving the working space for a file: moved to the file's primaries, through its transfer function, held to
//! 0 to 1 and rounded to its samples.

use rocketfactory_colour::{
    ACES_WHITE, Conversion, D65, Premultiplied, Profile, RgbProfileSpec, TransferFunction, Trc, WorkingSpace,
};
use rocketfactory_core::{Limits, Rect, Refusal, Rgba};
use rocketfactory_raster::{Stack, composite, plan};

use crate::WriteError;

/// How many bits a sample takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Depth {
    /// 0 to 255.
    Eight,
    /// 0 to 65,535.
    Sixteen,
}

impl Depth {
    /// Bits a sample.
    #[must_use]
    pub const fn bits(self) -> u32 {
        match self {
            Self::Eight => 8,
            Self::Sixteen => 16,
        }
    }

    /// Bytes a sample.
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::Eight => 1,
            Self::Sixteen => 2,
        }
    }

    /// The sample that means 1.
    #[must_use]
    pub const fn most(self) -> u16 {
        match self {
            Self::Eight => 255,
            Self::Sixteen => u16::MAX,
        }
    }

    /// Whether `value` is clipped by [`Depth::quantise`]: its nearest sample would be below 0 or past the most, so
    /// below −½ or past the most and ½ of a step, or it is not a number. Float noise at black and white rounds to them,
    /// and is not counted.
    #[must_use]
    pub fn clips(self, value: f32) -> bool {
        let most = f32::from(self.most());
        !(value * most >= -0.5 && value * most < most + 0.5)
    }

    /// `value`, held to 0 to 1 (not a number is 0), as the nearest sample.
    #[must_use]
    pub fn quantise(self, value: f32) -> u16 {
        let value = if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) };
        (value * f32::from(self.most()) + 0.5) as u16
    }
}

/// What a file's colours are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Encoding {
    /// sRGB: its primaries, its white and its transfer function (IEC 61966-2-1), what nearly every reader assumes.
    Srgb,
    /// The stack's own working space, linear, as it composites: nothing clipped to sRGB's gamut, and the file's ICC
    /// profile says so.
    WorkingLinear,
}

/// What becomes of the composite's alpha in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Alpha {
    /// Written beside straight colours.
    Straight,
    /// Not written: the composite is laid over white, in linear light.
    Dropped,
    /// Written beside colours already laid over white by it, in the file's encoded values: what the layered format's
    /// readers take back out of an 8-bit composite.
    Matted,
}

/// Turns the working space's colours into a file's samples.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Encoder {
    conversion: Conversion,
    transfer: TransferFunction,
    depth: Depth,
    space: WorkingSpace,
    alpha: Alpha,
}

impl Encoder {
    pub(crate) const fn new(space: WorkingSpace, encoding: Encoding, depth: Depth, alpha: Alpha) -> Self {
        let (target, transfer) = match encoding {
            Encoding::Srgb => (WorkingSpace::LinearSrgb, TransferFunction::Srgb),
            Encoding::WorkingLinear => (space, TransferFunction::Linear),
        };
        Self { conversion: space.conversion_to(target), transfer, depth, space, alpha }
    }

    /// A straight-alpha colour as four samples.
    pub(crate) fn straight(&self, colour: Rgba) -> [u16; 4] {
        self.straight_seen(colour, &mut false)
    }

    /// [`Encoder::straight`], setting `clipped` where a sample is clipped ([`Depth::clips`]).
    fn straight_seen(&self, colour: Rgba, clipped: &mut bool) -> [u16; 4] {
        let c = self.conversion.apply(colour);
        let q = |v: f32, clipped: &mut bool| {
            *clipped |= self.depth.clips(v);
            self.depth.quantise(v)
        };
        let t = |v: f32| self.transfer.from_linear(v);
        [q(t(c.r), clipped), q(t(c.g), clipped), q(t(c.b), clipped), q(colour.a, clipped)]
    }

    /// A composited colour as four samples, its alpha as [`Alpha`] says, setting `clipped` where a sample is clipped.
    pub(crate) fn composited(&self, colour: Premultiplied, clipped: &mut bool) -> [u16; 4] {
        match self.alpha {
            Alpha::Straight => self.straight_seen(colour.unpremultiply(), clipped),
            Alpha::Dropped => {
                let under = 1.0 - colour.a.clamp(0.0, 1.0);
                let over = Rgba { r: colour.r + under, g: colour.g + under, b: colour.b + under, a: 1.0 };
                self.straight_seen(over, clipped)
            }
            Alpha::Matted => self.matted(colour.unpremultiply(), clipped),
        }
    }

    /// A straight colour laid over white in the file's encoded values, by the alpha as the file holds it, so that a
    /// reader which takes the white out by that alpha has the colour back.
    fn matted(&self, colour: Rgba, clipped: &mut bool) -> [u16; 4] {
        let c = self.conversion.apply(colour);
        *clipped |= self.depth.clips(colour.a);
        let alpha = self.depth.quantise(colour.a);
        let cover = f32::from(alpha) / f32::from(self.depth.most());
        let mut over = |v: f32| {
            let encoded = self.transfer.from_linear(v);
            *clipped |= self.depth.clips(encoded);
            let encoded = if encoded.is_nan() { 0.0 } else { encoded.clamp(0.0, 1.0) };
            self.depth.quantise(encoded * cover + (1.0 - cover))
        };
        [over(c.r), over(c.g), over(c.b), alpha]
    }

    /// The ICC profile of what the samples are.
    pub(crate) fn profile(&self) -> Result<Profile, WriteError> {
        let spec = match self.transfer {
            TransferFunction::Srgb => RgbProfileSpec::ASSUMED_SRGB,
            _ => linear_profile(self.space),
        };
        Ok(Profile::matrix_shaper(&spec)?)
    }
}

/// The ICC profile a writer embeds for samples in `encoding` from a stack in `space`, for a reader to know them by.
///
/// # Errors
///
/// [`WriteError::Profile`] where the profile cannot be made.
pub fn embedded_profile(space: WorkingSpace, encoding: Encoding) -> Result<Profile, WriteError> {
    Encoder::new(space, encoding, Depth::Sixteen, Alpha::Straight).profile()
}

/// The working space's own primaries and white, linear.
fn linear_profile(space: WorkingSpace) -> RgbProfileSpec {
    const CC0: &str = "Generated by rocketfactory from the published chromaticities of its working space, linear. \
                       Public domain (CC0 1.0); no third-party profile data is included.";
    let description = match space {
        WorkingSpace::LinearSrgb => "rocketfactory linear sRGB working space",
        WorkingSpace::DisplayP3 => "rocketfactory linear Display P3 working space",
        WorkingSpace::Rec2020 => "rocketfactory linear Rec.2020 working space",
        WorkingSpace::AcesCg => "rocketfactory ACEScg working space",
    };
    let white = if space == WorkingSpace::AcesCg { ACES_WHITE } else { D65 };
    RgbProfileSpec { description, copyright: CC0, white, primaries: space.primaries(), trc: Trc::Gamma(1.0) }
}

/// The first band of `rect` that [`rows`] composites: as tall as a tile, or as the region.
fn first_band(stack: &Stack, rect: Rect) -> Rect {
    Rect::new(rect.x0, rect.y0, rect.x1, rect.y0.saturating_add(stack.tile_size().side() as i32).min(rect.y1))
}

/// That `rect` of `stack` can be composited a band at a time, and that a band of its composite and the `beside` bytes a
/// writer holds with it stay within the stack's bytes: asked before a writer's first byte, so that a refusal leaves
/// its destination as it was. The first band's plan makes every refusal a later band's would, since no band is larger
/// and each needs the same buffers.
pub(crate) fn fits(stack: &Stack, rect: Rect, beside: Option<u64>) -> Result<(), WriteError> {
    let band = first_band(stack, rect);
    within(stack.limits(), band.area().checked_mul(16).and_then(|held| held.checked_add(beside?)))?;
    plan(stack, band)?;
    Ok(())
}

/// What a writer tells as it writes: each row done, of how many. The page shows an export's progress from it.
pub type Progress<'a> = &'a mut dyn FnMut(u32, u32);

/// What a writer did: the bytes it wrote, and how many pixels had a sample clipped ([`Depth::clips`]): colours past
/// the file's gamut or past white (an `Add` blend can pass 1), held to what its samples can say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written {
    /// The file's bytes.
    pub bytes: u64,
    /// Pixels with at least one sample clipped.
    pub clipped: u64,
}

/// Composites `rect` of `stack` a band of rows at a time and hands each row's samples to `row`, top first, stopping at
/// the first row it fails on. A band is as tall as a tile, so what is held at once is the stack's own bound on a
/// composite. Once each row is taken, `progress` is told it and the rows in all. Gives the pixels with a sample clipped.
pub(crate) fn rows(
    stack: &Stack,
    rect: Rect,
    encoder: &Encoder,
    progress: Progress<'_>,
    mut row: impl FnMut(&[[u16; 4]]) -> Result<(), WriteError>,
) -> Result<u64, WriteError> {
    let width = rect.width() as usize;
    let (height, mut done, mut clipped) = (rect.height(), 0u32, 0u64);
    let mut samples = Vec::with_capacity(width);
    let mut y = rect.y0;
    while y < rect.y1 {
        let part = first_band(stack, Rect::new(rect.x0, y, rect.x1, rect.y1));
        let colours = composite(stack, part)?;
        for line in colours.chunks_exact(width) {
            samples.clear();
            samples.extend(line.iter().map(|c| {
                let mut seen = false;
                let made = encoder.composited(*c, &mut seen);
                clipped += u64::from(seen);
                made
            }));
            row(&samples)?;
            done += 1;
            progress(done, height);
        }
        y = part.y1;
    }
    Ok(clipped)
}

/// That a file of at most `asked` bytes stays within the bytes `limits` allow at once.
pub(crate) fn within(limits: Limits, asked: Option<u64>) -> Result<(), WriteError> {
    let limit = limits.decompressed_bytes;
    match asked {
        Some(asked) if asked <= limit => Ok(()),
        asked => Err(WriteError::PastLimit(Refusal::PastLimit { what: "bytes", asked, limit })),
    }
}

/// The most bytes a zlib stream of `raw` bytes takes. A block is never sent larger than stored, and stored costs its
/// bytes and at most five more; a block ends every 16,384 tokens (so every 16,384 bytes at least), at every mebibyte
/// piece, and once more at the end. Then the two-byte header and the four-byte checksum.
pub(crate) const fn deflated_at_most(raw: u64) -> u64 {
    raw + 5 * (raw.div_ceil(16_384) + raw.div_ceil(1 << 20) + 2) + 6
}
