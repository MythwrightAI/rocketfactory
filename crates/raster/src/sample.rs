//! How a tile's 16-bit words are read: the two sample formats, and what a pixel is stored as.

use rocketfactory_colour::half;
use rocketfactory_core::Rgba;

/// What a layer's 16-bit words mean. Both take 8 bytes a pixel, so a tile's size, its copies and the undo history
/// cost the same in either; only reading and writing a pixel differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// IEEE half floats in the document's linear working space: the default. A colour channel keeps values below 0
    /// and above 1 (a colour only a wider display shows, or one brighter than white), up to ±65504. Ten bits of
    /// mantissa give a step of 2⁻¹¹ of the value near white, and finer below it, where linear light needs it.
    F16,
    /// Unsigned integers, 0 to 65535 for 0 to 1: a 16-bit document's own words, kept exactly, every one of the four,
    /// so a 16-bit file read and written again comes back to the word, colour under no alpha included. The words are
    /// in the file's own encoding, not the linear working space (decision 0008), and a stack in this format is not
    /// composited until it can name that encoding. A colour channel is held to 0 to 1.
    U16,
}

impl Format {
    /// Its name, as a person reads it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::F16 => "16-bit float",
            Self::U16 => "16-bit integer",
        }
    }

    /// One colour channel as a word. Not a number is stored as 0; an F16 value past the largest half is held to it,
    /// never stored as an infinity, and a negative zero is stored as zero, so equal pixels have equal words.
    #[must_use]
    pub fn encode(self, value: f32) -> u16 {
        if value.is_nan() {
            return 0;
        }
        match self {
            Self::F16 => match half::encode(value.clamp(-65504.0, 65504.0)) {
                0x8000 => 0,
                word => word,
            },
            // Rounded to nearest: 65535 steps from 0 to 1, exact at both ends.
            Self::U16 => (value.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16,
        }
    }

    /// One word as the value it stores, exactly.
    #[must_use]
    pub fn decode(self, word: u16) -> f32 {
        match self {
            Self::F16 => half::decode(word),
            Self::U16 => f32::from(word) / 65535.0,
        }
    }

    /// A straight-alpha pixel as four words. Alpha is coverage, held to 0 to 1, not a number counted as 0.
    ///
    /// In F16, a pixel whose stored alpha is 0 is stored as four zero words whatever its colour, which straight alpha
    /// leaves meaningless there, so every transparent pixel is the same words. In U16 every word is kept as given,
    /// since a file's colour under no alpha (a texture's, a saved mask's) is its own and comes back to the word. In
    /// both, a tile is let go only when every word of it is zero.
    #[must_use]
    pub fn store(self, pixel: Rgba) -> [u16; 4] {
        let alpha = if pixel.a.is_nan() { 0.0 } else { pixel.a.clamp(0.0, 1.0) };
        let a = self.encode(alpha);
        if a == 0 && self == Self::F16 {
            return [0; 4];
        }
        [self.encode(pixel.r), self.encode(pixel.g), self.encode(pixel.b), a]
    }

    /// Four words as the straight-alpha pixel they store.
    #[must_use]
    pub fn load(self, words: [u16; 4]) -> Rgba {
        let [r, g, b, a] = words.map(|w| self.decode(w));
        Rgba { r, g, b, a }
    }
}
