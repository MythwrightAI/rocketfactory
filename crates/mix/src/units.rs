//! What a call may spend, and what each kind of work costs, in units.
//!
//! The units are decision 0031's. A filter's taps are counted by the resampler itself ([`rocketfactory_audio::units`]),
//! and a meter's by the meter ([`rocketfactory_audio::Loudness::units`]); the rest are here. Each is charged before a call is mixed, and counted as it is done ([`Counts`]), so a test holds
//! what was done to what was charged, to the unit.

use rocketfactory_timeline::Prices;

/// The units one call may spend: 2²⁷.
pub const BUDGET: u64 = 1 << 27;
/// A track stepped over by `heard_until`, at any depth, heard or not.
pub const TRACK: u64 = 16;
/// A clip's place or motion asked, a level a sample.
pub const PLACE: u64 = 64;
/// One of a ramp's speeds read.
pub const KEY: u64 = 16;
/// A search of a ramp's speeds for a range, at its worst: ten probes of 1,000 speeds, at a speed's price each.
pub const SEARCH: u64 = 10 * KEY;
/// A level of a voice's path, each time a piece opens the voice, before anything of it is looked up: its key, the
/// revision's word on its clips, its source, and the voice kept for the piece.
pub const OPEN: u64 = 64;
/// An effect visited on a voice's path, at a control point.
pub const EFFECT: u64 = 16;
/// A setting read, of an effect at a control point or of a transition.
pub const SETTING: u64 = 64;
/// A report entry, and each one reserved before it can be known.
pub const ENTRY: u64 = 64;
/// The entries a voice may make once its samples are read, reserved as it first appears in a call: a source short of
/// what is asked, samples that are not finite numbers, and samples past the limit.
pub const RESERVED: u64 = 3 * ENTRY;

/// A strip heard, each time a piece opens it, where a desk or a strip's meter is lent: paid before its fader and its
/// meter are looked up.
pub const STRIP: u64 = 64;
/// A frame of a strip through its fader, and a frame of the mix through the master's: its two sides.
pub const FADED: u64 = 2;

/// The prices of the timeline's questions.
pub const PRICES: Prices = Prices { track: TRACK, place: PLACE, key: KEY, search: SEARCH };

/// How much of each kind of work was done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Tracks stepped over: by `heard_until`, and once each by a call lent strips' meters, to find their tracks.
    pub tracks: u64,
    /// Places and motions asked: by `heard_until`, and by the bound of a voice's ratio over an interval.
    pub places: u64,
    /// Places asked for each sample of a voice resampled, a level each, or for a voice copied, at a piece's first.
    pub positions: u64,
    /// Speeds of ramps read.
    pub keys: u64,
    /// Searches of ramps' speeds.
    pub searches: u64,
    /// Levels of voices opened, a piece at a time.
    pub opened: u64,
    /// Effects visited.
    pub effects: u64,
    /// Settings read.
    pub settings: u64,
    /// Units of the resampler's taps, and of samples copied.
    pub taps: u64,
    /// Report entries made.
    pub entries: u64,
    /// Strips opened, a piece at a time, where a desk or a strip's meter is lent.
    pub strips: u64,
    /// Units of frames through faders: two a frame a strip heard, and two a frame for the master.
    pub faded: u64,
    /// Units of the taps of the meters lent.
    pub metered: u64,
}

impl Counts {
    /// None of anything.
    #[must_use]
    pub const fn zero() -> Self {
        Self {
            tracks: 0,
            places: 0,
            positions: 0,
            keys: 0,
            searches: 0,
            opened: 0,
            effects: 0,
            settings: 0,
            taps: 0,
            entries: 0,
            strips: 0,
            faded: 0,
            metered: 0,
        }
    }

    /// What the work comes to, in units.
    #[must_use]
    pub const fn units(&self) -> u64 {
        self.tracks * TRACK
            + (self.places + self.positions) * PLACE
            + self.keys * KEY
            + self.searches * SEARCH
            + self.opened * OPEN
            + self.effects * EFFECT
            + self.settings * SETTING
            + self.taps
            + self.entries * ENTRY
            + self.strips * STRIP
            + self.faded
            + self.metered
    }

    pub(crate) fn and(self, other: Self) -> Self {
        Self {
            tracks: self.tracks + other.tracks,
            places: self.places + other.places,
            positions: self.positions + other.positions,
            keys: self.keys + other.keys,
            searches: self.searches + other.searches,
            opened: self.opened + other.opened,
            effects: self.effects + other.effects,
            settings: self.settings + other.settings,
            taps: self.taps + other.taps,
            entries: self.entries + other.entries,
            strips: self.strips + other.strips,
            faded: self.faded + other.faded,
            metered: self.metered + other.metered,
        }
    }
}
