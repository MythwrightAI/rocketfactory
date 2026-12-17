//! What a font is held to as it is read.

use rocketfactory_core::Format;

/// The limits a font is held to. The defaults are set from the five real fonts' figures and the cost of a read at each
/// limit, natively and in WebAssembly (decision 0030): the most steps any of them takes is 0.9 a byte and 4.1 million
/// in all, and a read at the cap takes under a second in WebAssembly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontLimits {
    /// Bytes of the file.
    pub bytes: u64,
    /// Bytes kept beside the file by a read: the source's and each face's own, each counted with what the allocator
    /// may round it up to.
    pub kept: u64,
    /// Faces in a collection.
    pub faces: u32,
    /// Tables in one face's directory.
    pub tables: u16,
    /// Steps a read may take for each byte of the file.
    pub steps_a_byte: u64,
    /// The steps any read may take, however small its file: a small font is never held to fewer.
    pub steps_floor: u64,
    /// The steps any read may take, however large its file.
    pub steps: u64,
    /// The steps one glyph's outline may take to draw, its components and subroutines included: a point, a contour, a
    /// component, and each number and operator of a charstring, a step each. Each TrueType tuple also costs
    /// one step plus its point count including phantoms and three times the axis count. CFF2 blends add a
    /// step per region axis and per delta.
    pub glyph_steps: u64,
}

impl FontLimits {
    /// 128 MiB of file, 32 MiB kept beside it, 256 faces of 128 tables, 64 steps a byte, at least 2^20 and at most 2^26,
    /// and 65,536 steps a glyph.
    pub const DEFAULT: Self = Self {
        bytes: Format::Font.limits().decompressed_bytes,
        kept: 32 << 20,
        faces: 256,
        tables: 128,
        steps_a_byte: 64,
        steps_floor: 1 << 20,
        steps: 1 << 26,
        glyph_steps: 1 << 16,
    };

    /// The steps a read of a file of `bytes` may take: so many a byte, never below the floor nor above the cap.
    #[must_use]
    pub const fn budget(&self, bytes: u64) -> u64 {
        let asked = self.steps_a_byte.saturating_mul(bytes);
        let floored = if asked > self.steps_floor { asked } else { self.steps_floor };
        if floored < self.steps { floored } else { self.steps }
    }
}

impl Default for FontLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}
