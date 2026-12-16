//! What a timeline's numbers are held to as they come in.
//!
//! The first group is what makes the arithmetic exact: a clip's place in its source is worked out in 128-bit integers,
//! and these bound every product it forms below 2^127 (`exact` says how, and the tests drive each to its end). The
//! second is what a document may hold, so a hostile one is refused before its size is paid for.

/// Ticks a second of a sequence's clock, at most: 2^25. The usual rates' most is 17,640,000, for 120000/1001 frames
/// beside 44,100 samples.
pub const CLOCK: i64 = 1 << 25;
/// The numerator of a frame rate, at most, and samples a second.
pub const RATE: i64 = 1 << 20;
/// The denominator of a frame rate, at most.
pub const RATE_DENOMINATOR: i64 = 1 << 16;
/// What a clip may be asked its place in, a second, at most: a file's own ticks among them.
pub const ASKED: i64 = 1 << 24;
/// The ticks of a track, of a clip, and between a clip's zero and its start either way, at most: 106 days at 240,000
/// a second, and 18 hours at the finest clock.
pub const TICKS: i64 = 1 << 41;
/// Where in its source a clip's zero may be, in seconds either way: 48 days.
pub const SOURCE_SECONDS: i64 = 1 << 22;
/// The rate a clip's source instant is written at, in lowest terms, at most. No trim changes the instant, and a change
/// of speed brings in only the sequence's rate and the old speed's denominator ([`Clip::sped`](crate::Clip::sped)).
pub const SOURCE_RATE: i64 = 1 << 36;
/// How fast a clip may run, either way: a hundred times.
pub const SPEED: i64 = 100;
/// The denominator of a constant speed, at most: thousandths of a percent.
pub const SPEED_DENOMINATOR: i64 = 100_000;
/// The ticks between two speeds of a ramp, at most.
pub const RAMP_TICKS: i64 = 1 << 36;

/// The speeds of one ramp, at most.
pub const RAMP_KEYS: usize = 1_000;
/// Media of one timeline, at most.
pub const MEDIA: usize = 1 << 20;
/// Sequences of one timeline, at most.
pub const SEQUENCES: usize = 10_000;
/// Tracks of one sequence, at most.
pub const TRACKS: usize = 1_000;
/// Items of one track, clips and gaps, at most.
pub const ITEMS: usize = 1 << 20;
/// Markers of one sequence, or of one clip, at most.
pub const MARKERS: usize = 10_000;
/// Effects of one clip, at most.
pub const EFFECTS: usize = 256;
/// Settings of one effect, or of one transition, at most.
pub const PARAMS: usize = 256;
/// Keys of one setting, at most.
pub const KEYS: usize = 10_000;
/// Sequences one inside another, at most.
pub const DEPTH: usize = 16;
/// The highest id anything may have, so that a document's ids are whole in any number format.
pub const ID: u64 = 1 << 52;
/// Layers one lookup may come to, counted through every nested sequence as if each track showed its widest clip.
pub const LAYERS: u64 = 4_096;
/// Bytes of a name or of where a medium is, at most.
pub const TEXT: usize = 4_096;
/// The most bytes a sequence may be written out as in OpenTimelineIO's shape, each sequence it shows once for every clip
/// that shows it: as many as the reader of that shape takes.
pub const WRITTEN: u64 = 256 << 20;
