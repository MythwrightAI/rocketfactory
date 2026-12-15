//! What a file may decode to, checked before anything is allocated.

use crate::Refusal;
use std::time::Duration;

/// The limits of memory, depth and time a file is held to. Each [`Format`](crate::Format) declares its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Pixels in one image or layer: width times height.
    pub pixels: u64,
    /// Layers in one document.
    pub layers: u64,
    /// Frames in one stream.
    pub frames: u64,
    /// Tiles in one image.
    pub tiles: u64,
    /// Bytes after decompression, in all.
    pub decompressed_bytes: u64,
    /// Nesting: groups within groups, boxes within boxes.
    pub depth: u64,
    /// Elements of one colour profile: tags, curve points and table entries, counted together.
    pub profile_elements: u64,
    /// Time on the processor for one read. **No reader checks it**: a reader holds its work to its file's size and to
    /// the limits above, and has no clock. The host that calls one must hold it to this, where it can end a read (a
    /// browser's worker, a process of its own), as AGENTS.md says.
    pub cpu: Duration,
}

/// A count a file asks for, beside pixels. Each picks its own limit from [`Limits`], so a caller cannot hold one
/// count to another's limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Count {
    /// Layers in one document.
    Layers,
    /// Frames in one stream.
    Frames,
    /// Tiles in one image.
    Tiles,
    /// Bytes after decompression, in all.
    DecompressedBytes,
    /// Nesting depth.
    Depth,
    /// Elements of one colour profile.
    ProfileElements,
}

impl Count {
    /// What is counted, as a person says it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Layers => "layers",
            Self::Frames => "frames",
            Self::Tiles => "tiles",
            Self::DecompressedBytes => "decompressed bytes",
            Self::Depth => "levels of nesting",
            Self::ProfileElements => "colour profile elements",
        }
    }
}

impl Limits {
    /// Where every format's limits start. A 16k-square image, 1 GiB decompressed (a quarter of what wasm32 can
    /// address), and two seconds of processor time.
    pub const DEFAULT: Self = Self {
        pixels: 1 << 28,
        layers: 1_000,
        frames: 1 << 20,
        tiles: 1 << 20,
        decompressed_bytes: 1 << 30,
        depth: 32,
        profile_elements: 1 << 20,
        cpu: Duration::from_secs(2),
    };

    /// The limit these limits set on `count`.
    #[must_use]
    pub const fn limit(&self, count: Count) -> u64 {
        match count {
            Count::Layers => self.layers,
            Count::Frames => self.frames,
            Count::Tiles => self.tiles,
            Count::DecompressedBytes => self.decompressed_bytes,
            Count::Depth => self.depth,
            Count::ProfileElements => self.profile_elements,
        }
    }

    /// The pixels of a `width` by `height` image, or a refusal where they pass [`Limits::pixels`] or cannot be
    /// counted.
    ///
    /// # Errors
    ///
    /// [`Refusal::PastLimit`] when the product passes the limit or overflows.
    pub fn pixels(&self, width: u64, height: u64) -> Result<u64, Refusal> {
        within("pixels", width.checked_mul(height), self.pixels)
    }

    /// `asked` of `count`, or a refusal where it passes the limit these limits set on it.
    ///
    /// # Errors
    ///
    /// [`Refusal::PastLimit`] when `asked` is above [`Limits::limit`] of `count`.
    pub fn count(&self, count: Count, asked: u64) -> Result<u64, Refusal> {
        within(count.name(), Some(asked), self.limit(count))
    }
}

fn within(what: &'static str, asked: Option<u64>, limit: u64) -> Result<u64, Refusal> {
    match asked {
        Some(n) if n <= limit => Ok(n),
        _ => Err(Refusal::PastLimit { what, asked, limit }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COUNTS: [Count; 6] =
        [Count::Layers, Count::Frames, Count::Tiles, Count::DecompressedBytes, Count::Depth, Count::ProfileElements];

    #[test]
    fn within_the_limit_is_given_back() {
        assert_eq!(Limits::DEFAULT.pixels(16_384, 16_384), Ok(1 << 28));
        for count in COUNTS {
            let limit = Limits::DEFAULT.limit(count);
            assert_eq!(Limits::DEFAULT.count(count, limit), Ok(limit), "{count:?}");
        }
    }

    #[test]
    fn each_count_is_held_to_its_own_limit() {
        let limits = Limits {
            layers: 1,
            frames: 2,
            tiles: 3,
            decompressed_bytes: 4,
            depth: 5,
            profile_elements: 6,
            ..Limits::DEFAULT
        };
        for (count, limit) in COUNTS.into_iter().zip(1..) {
            assert_eq!(limits.limit(count), limit);
            assert_eq!(
                limits.count(count, limit + 1),
                Err(Refusal::PastLimit { what: count.name(), asked: Some(limit + 1), limit })
            );
        }
    }

    #[test]
    fn past_the_limit_is_refused_in_a_sentence() {
        let refusal = Limits::DEFAULT.pixels(16_385, 16_384).unwrap_err();
        assert_eq!(refusal, Refusal::PastLimit { what: "pixels", asked: Some(16_385 * 16_384), limit: 1 << 28 });
        assert_eq!(
            refusal.to_string(),
            "The file was not read: it asks for 268451840 pixels, and its format allows at most 268435456."
        );
        assert_eq!(
            Limits::DEFAULT.count(Count::Layers, 1_001).unwrap_err().to_string(),
            "The file was not read: it asks for 1001 layers, and its format allows at most 1000."
        );
    }

    #[test]
    fn a_count_that_overflows_is_refused() {
        let refusal = Limits::DEFAULT.pixels(u64::MAX, 2).unwrap_err();
        assert_eq!(refusal, Refusal::PastLimit { what: "pixels", asked: None, limit: 1 << 28 });
        assert!(refusal.to_string().contains("more pixels than can be counted"));
    }
}
