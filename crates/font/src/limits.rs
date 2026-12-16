//! What a font is held to as it is read.

use rocketfactory_core::Format;

/// The limits a font is held to. The numbers are the design's first; each is set again from the real fonts' figures
/// in the ballot of the commit that brings what it holds.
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
}

impl FontLimits {
    /// 128 MiB of file, 32 MiB kept beside it, 256 faces of 128 tables, and 64 steps a byte, at least 2^20 and at most
    /// 2^27.
    pub const DEFAULT: Self = Self {
        bytes: Format::Font.limits().decompressed_bytes,
        kept: 32 << 20,
        faces: 256,
        tables: 128,
        steps_a_byte: 64,
        steps_floor: 1 << 20,
        steps: 1 << 27,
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
