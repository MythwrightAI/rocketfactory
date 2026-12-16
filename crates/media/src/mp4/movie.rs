//! What a track is told in: the values the reader gives and the muxer takes, so a movie written and read back is the
//! same values.

/// What a track holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Pictures (`vide`).
    Video,
    /// Sound (`soun`).
    Audio,
    /// Anything else, by its handler.
    Other,
}

/// A sample description: its entry's four letters, what it says of its pictures or sound, and its boxes as bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Description {
    /// The sample entry's four letters, which name its codec (`avc1`, `mp4a`, ...).
    pub code: [u8; 4],
    /// What it says of its samples.
    pub shape: Shape,
    /// Each box of a video or sound entry, by its name and as its bytes after its header (`avcC`, `esds`, `colr`, ...).
    pub boxes: Vec<Child>,
}

/// What a sample description says of its samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Pictures of so many pixels, held to the format's pixels.
    Video {
        /// Pixels across.
        width: u16,
        /// Pixels down.
        height: u16,
    },
    /// Sound.
    Audio {
        /// Channels.
        channels: u16,
        /// Bits of a sample, as the entry states it.
        bits: u16,
        /// Samples a second, in 16.16, as written.
        rate: u32,
    },
    /// An entry of another kind: its bytes after its data reference, whole.
    Other(Vec<u8>),
}

/// A box of a sample entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Child {
    /// Its four letters.
    pub name: [u8; 4],
    /// Its bytes after its header.
    pub bytes: Vec<u8>,
}

/// An edit: so long of the movie shows the track from a media time, or nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edit {
    /// Its length in the movie's timescale.
    pub duration: u64,
    /// The presentation time in the track's timescale it shows from, or −1 for an empty edit.
    pub media_time: i64,
}
