//! What a movie may hold: the reader refuses past each, and the muxer writes nothing past one.

/// What a movie is held to, beside the format's [`rocketfactory_core::Limits`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MovieLimits {
    /// Bytes of `moov`, which is read whole.
    pub moov: u64,
    /// Bytes of all that is kept of it, `moov` included while it is held.
    pub kept: u64,
    /// Top-level boxes, each of which is a read of its header.
    pub top: u64,
    /// Boxes visited within `moov`.
    pub boxes: u64,
    /// Tracks.
    pub tracks: u64,
    /// Sample descriptions of a track.
    pub descriptions: u64,
    /// Bytes of one box of a sample entry, or of an entry of no known kind.
    pub child: u64,
    /// Edits of a track.
    pub edits: u64,
    /// Samples of a track whose sizes are a table, each kept.
    pub sizes: u64,
}

impl MovieLimits {
    /// The usual limits (card rocketfactory-76's design, settled by the council).
    pub const DEFAULT: Self = Self {
        moov: 64 << 20,
        kept: 256 << 20,
        top: 4_096,
        boxes: 100_000,
        tracks: 64,
        descriptions: 8,
        child: 1 << 20,
        edits: 1_024,
        sizes: 1 << 24,
    };
}
