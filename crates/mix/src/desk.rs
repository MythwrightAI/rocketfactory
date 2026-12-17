//! The desk: a strip for a track of the outermost sequence (gain, pan, mute, solo) and the master's gain; and how it is
//! heard through a playing generation.
//!
//! - **[`Desk`] is a value**, the player's, kept in no timeline. A track it holds no strip for is heard as the default
//!   strip: 0 dB, in the middle, not muted, and silent while another strip is soloed. Every value is checked as it is
//!   set, and one past its range is refused, never held. It is named by its content hash ([`HashContent`]).
//! - **Solo and mute.** While any strip is soloed, only soloed strips are heard. A muted strip is never heard, soloed
//!   or not. A track the timeline turns off is not heard at all; the desk's mute is a choice of the mix, not an edit.
//! - **[`Playing`] is the desk through a generation**: from a seek to the next. A change takes effect at the first
//!   frame mixed after it, and every fader it moves runs to its new place over a hundredth of a second, from the value
//!   it has there ([`Ramp`]), a change in the middle of a ramp among them. A seek begins a new generation with the desk
//!   as it is, no fader moving, so none goes back to an old value. A render or a measurement begins one of its own and
//!   changes nothing in it: a snapshot, with no ramps.
//! - **What moves is a strip's whole left and right factors**: its gain as a factor, the side panned away from turned
//!   down ([`laws::balance`]), and nothing where it is not heard. So mute and solo run to and from silence the same
//!   way, and nothing clicks.
//!
//! A call is lent a [`Playing`] and reads it at the frames of the generation it mixes, `mixed` on; the player says
//! what it has mixed ([`Playing::advance`]). So a call's samples are still a function of what it is given and their
//! index, and any split of a range into calls gives the same bits.

use std::collections::BTreeMap;

use rocketfactory_audio::laws::{self, Ramp};
use rocketfactory_audio::limits;
use rocketfactory_core::{ContentHash, ContentHasher, HashContent};
use rocketfactory_timeline::TrackId;

use crate::MixError;

/// The most strips a desk holds: as many as a sequence holds tracks.
pub const STRIPS: usize = rocketfactory_timeline::limits::TRACKS;

/// One strip's settings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Strip {
    /// Its gain, in decibels, from -144 to +24.
    pub gain: f64,
    /// Its balance, -1 left to 1 right.
    pub pan: f64,
    /// Whether it is muted: not heard, soloed or not.
    pub mute: bool,
    /// Whether it is soloed: while any strip is, only soloed strips are heard.
    pub solo: bool,
}

/// A strip as the desk keeps it: its settings, and what its gain and pan come to as left and right factors.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kept {
    strip: Strip,
    sides: (f64, f64),
}

/// The desk: strips by their tracks, and the master's gain.
#[derive(Clone, Debug, PartialEq)]
pub struct Desk {
    strips: BTreeMap<TrackId, Kept>,
    /// How many strips are soloed.
    soloed: usize,
    /// The master's gain in decibels, and as a factor.
    master: (f64, f64),
}

impl Default for Desk {
    fn default() -> Self {
        Self::new()
    }
}

impl Desk {
    /// A desk of no strips, its master at 0 dB: every track is heard as it is mixed.
    #[must_use]
    pub const fn new() -> Self {
        Self { strips: BTreeMap::new(), soloed: 0, master: (0.0, 1.0) }
    }

    /// `track`'s strip: the default one where the desk holds none.
    #[must_use]
    pub fn strip(&self, track: TrackId) -> Strip {
        self.strips.get(&track).map_or_else(Strip::default, |kept| kept.strip)
    }

    /// Whether the desk holds a strip for `track`.
    #[must_use]
    pub fn holds(&self, track: TrackId) -> bool {
        self.strips.contains_key(&track)
    }

    /// The strips the desk holds, in the order of their tracks' ids.
    pub fn strips(&self) -> impl Iterator<Item = (TrackId, Strip)> + '_ {
        self.strips.iter().map(|(track, kept)| (*track, kept.strip))
    }

    /// Sets `track`'s strip whole, checked before anything is changed.
    ///
    /// # Errors
    ///
    /// [`MixError::DeskGain`] for a gain that is not a finite number from -144 to +24 dB, [`MixError::DeskPan`] for a
    /// pan that is not one from -1 to 1, and [`MixError::DeskStrips`] for a strip more than [`STRIPS`]. A desk refused
    /// a strip is as it was.
    pub fn set(&mut self, track: TrackId, strip: Strip) -> Result<(), MixError> {
        let gain = laws::gain(strip.gain).map_err(|_| MixError::DeskGain { strip: Some(track), gain: strip.gain })?;
        let (left, right) = laws::balance(strip.pan).map_err(|_| MixError::DeskPan { strip: track, pan: strip.pan })?;
        if !self.strips.contains_key(&track) && self.strips.len() >= STRIPS {
            return Err(MixError::DeskStrips { most: STRIPS });
        }
        // Nothing below nothing: -0 and 0 are one setting, and one content.
        let strip = Strip { gain: strip.gain + 0.0, pan: strip.pan + 0.0, ..strip };
        let was = self.strips.insert(track, Kept { strip, sides: (left * gain, right * gain) });
        self.soloed = self.soloed + usize::from(strip.solo) - usize::from(was.is_some_and(|kept| kept.strip.solo));
        Ok(())
    }

    /// Sets `track`'s gain, in decibels.
    ///
    /// # Errors
    ///
    /// What [`Desk::set`] refuses.
    pub fn set_gain(&mut self, track: TrackId, gain: f64) -> Result<(), MixError> {
        self.set(track, Strip { gain, ..self.strip(track) })
    }

    /// Sets `track`'s balance, -1 left to 1 right.
    ///
    /// # Errors
    ///
    /// What [`Desk::set`] refuses.
    pub fn set_pan(&mut self, track: TrackId, pan: f64) -> Result<(), MixError> {
        self.set(track, Strip { pan, ..self.strip(track) })
    }

    /// Mutes `track`, or lets it be heard again.
    ///
    /// # Errors
    ///
    /// What [`Desk::set`] refuses.
    pub fn set_mute(&mut self, track: TrackId, mute: bool) -> Result<(), MixError> {
        self.set(track, Strip { mute, ..self.strip(track) })
    }

    /// Solos `track`, or ends its solo.
    ///
    /// # Errors
    ///
    /// What [`Desk::set`] refuses.
    pub fn set_solo(&mut self, track: TrackId, solo: bool) -> Result<(), MixError> {
        self.set(track, Strip { solo, ..self.strip(track) })
    }

    /// Takes `track`'s strip off the desk: the track is heard as the default strip. For a track that is gone; in a
    /// [`Playing`] its fader does not run home but is there at once.
    pub fn remove(&mut self, track: TrackId) -> Option<Strip> {
        let was = self.strips.remove(&track)?;
        self.soloed -= usize::from(was.strip.solo);
        Some(was.strip)
    }

    /// The master's gain, in decibels.
    #[must_use]
    pub const fn master(&self) -> f64 {
        self.master.0
    }

    /// Sets the master's gain, in decibels.
    ///
    /// # Errors
    ///
    /// [`MixError::DeskGain`] for a gain that is not a finite number from -144 to +24 dB.
    pub fn set_master(&mut self, gain: f64) -> Result<(), MixError> {
        let factor = laws::gain(gain).map_err(|_| MixError::DeskGain { strip: None, gain })?;
        self.master = (gain + 0.0, factor);
        Ok(())
    }

    /// Whether any strip is soloed.
    #[must_use]
    pub const fn soloed(&self) -> bool {
        self.soloed > 0
    }

    /// Whether `track` is heard: not muted, and soloed where any strip is.
    #[must_use]
    pub fn heard(&self, track: TrackId) -> bool {
        let strip = self.strip(track);
        !strip.mute && (strip.solo || self.soloed == 0)
    }

    /// What `track`'s strip comes to as left and right factors: nothing where it is not heard.
    #[must_use]
    pub fn sides(&self, track: TrackId) -> (f64, f64) {
        if !self.heard(track) {
            return (0.0, 0.0);
        }
        self.strips.get(&track).map_or((1.0, 1.0), |kept| kept.sides)
    }

    /// The left and right factors of a track the desk holds no strip for: one, or nothing while a strip is soloed.
    const fn unlisted(&self) -> (f64, f64) {
        if self.soloed > 0 { (0.0, 0.0) } else { (1.0, 1.0) }
    }
}

impl HashContent for Desk {
    /// The master's gain, and each strip that is not the default one, by its track: a strip set to the default is
    /// heard as none is, and is the same content.
    fn hash_content(&self, hasher: &mut ContentHasher) {
        let set = || self.strips.iter().filter(|(_, kept)| kept.strip != Strip::default());
        hasher.tag("rocketfactory.mix.desk").f64(self.master.0).u64(set().count() as u64);
        for (track, kept) in set() {
            let strip = kept.strip;
            hasher.u64(track.0).f64(strip.gain).f64(strip.pan).bool(strip.mute).bool(strip.solo);
        }
    }
}

/// The desk through a playing generation: where each fader stands at each frame mixed in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Playing {
    rate: u32,
    generation: u64,
    /// Frames mixed in this generation.
    mixed: u64,
    desk: Desk,
    hash: ContentHash,
    /// Each held strip's left and right factors.
    faders: BTreeMap<TrackId, [Ramp; 2]>,
    /// The left and right factors of every track the desk holds no strip for.
    unlisted: [Ramp; 2],
    master: Ramp,
    /// The frame of the generation from which no fader moves.
    settled: u64,
}

impl Playing {
    /// A generation begun at `rate` samples a second with `desk` as it is: no fader moving. This is what a render or
    /// a measurement mixes with, and what a player begins with.
    ///
    /// # Errors
    ///
    /// [`MixError::DeskRate`] for a rate the audio engine does not take, 8,000 to 384,000.
    pub fn new(rate: u32, desk: Desk) -> Result<Self, MixError> {
        if !(limits::RATE_MIN..=limits::RATE_MAX).contains(&rate) {
            return Err(MixError::DeskRate { desk: rate, sequence: None });
        }
        let still = Ramp::new(rate, 0, 1.0, 1.0).map_err(MixError::Audio)?;
        let mut playing = Self {
            rate,
            generation: 0,
            mixed: 0,
            hash: desk.content_hash(),
            desk,
            faders: BTreeMap::new(),
            unlisted: [still; 2],
            master: still,
            settled: 0,
        };
        playing.rest()?;
        Ok(playing)
    }

    /// Every fader at its place, none moving.
    fn rest(&mut self) -> Result<(), MixError> {
        let (rate, at) = (self.rate, self.mixed);
        let still = |value: f64| Ramp::new(rate, at, value, value).map_err(MixError::Audio);
        let mut faders = BTreeMap::new();
        for (track, _) in self.desk.strips() {
            let (left, right) = self.desk.sides(track);
            faders.insert(track, [still(left)?, still(right)?]);
        }
        let (left, right) = self.desk.unlisted();
        (self.faders, self.unlisted, self.master) = (faders, [still(left)?, still(right)?], still(self.desk.master.1)?);
        self.settled = at;
        Ok(())
    }

    /// Changes the desk to `desk`, from the first frame mixed after this: every fader runs to its new place over a
    /// hundredth of a second from the value it has there, one in the middle of a ramp among them. A strip `desk` no
    /// longer holds is the default strip at once.
    ///
    /// # Errors
    ///
    /// [`MixError::Audio`], as a fault of the mixer's own: every value of a desk is within what a ramp takes.
    pub fn set(&mut self, desk: Desk) -> Result<(), MixError> {
        let (rate, at) = (self.rate, self.mixed);
        let mut moves = false;
        let mut ramp = |from: f64, to: f64| {
            moves |= from != to;
            Ramp::new(rate, at, from, to).map_err(MixError::Audio)
        };
        let mut faders = BTreeMap::new();
        for (track, _) in desk.strips() {
            let [left, right] = self.fader(track);
            let to = desk.sides(track);
            faders.insert(track, [ramp(left.at(at), to.0)?, ramp(right.at(at), to.1)?]);
        }
        let to = desk.unlisted();
        let unlisted = [ramp(self.unlisted[0].at(at), to.0)?, ramp(self.unlisted[1].at(at), to.1)?];
        let master = ramp(self.master.at(at), desk.master.1)?;
        self.settled = if moves { at.saturating_add(master.length()) } else { at };
        (self.hash, self.desk) = (desk.content_hash(), desk);
        (self.faders, self.unlisted, self.master) = (faders, unlisted, master);
        Ok(())
    }

    /// A seek: a new generation, with the desk as it is and no fader moving.
    ///
    /// # Errors
    ///
    /// [`MixError::Audio`], as a fault of the mixer's own.
    pub fn seek(&mut self) -> Result<(), MixError> {
        self.generation = self.generation.saturating_add(1);
        self.mixed = 0;
        self.rest()
    }

    /// Says `frames` more frames of this generation were mixed: the next call's first frame is that much on.
    pub const fn advance(&mut self, frames: u64) {
        self.mixed = self.mixed.saturating_add(frames);
    }

    /// The desk every fader is at, or running to.
    #[must_use]
    pub const fn desk(&self) -> &Desk {
        &self.desk
    }

    /// That desk's content hash.
    #[must_use]
    pub const fn hash(&self) -> ContentHash {
        self.hash
    }

    /// Samples a second.
    #[must_use]
    pub const fn rate(&self) -> u32 {
        self.rate
    }

    /// Which generation: nothing for the first, one more with every seek.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Frames mixed in this generation.
    #[must_use]
    pub const fn mixed(&self) -> u64 {
        self.mixed
    }

    /// Whether no fader moves from the next frame mixed on: what is mixed is then of exactly [`Playing::desk`].
    #[must_use]
    pub const fn still(&self) -> bool {
        self.mixed >= self.settled
    }

    /// `track`'s left and right factors, as ramps over the frames of the generation.
    pub(crate) fn fader(&self, track: TrackId) -> [Ramp; 2] {
        self.faders.get(&track).copied().unwrap_or(self.unlisted)
    }

    /// The master's factor, as a ramp over the frames of the generation.
    pub(crate) const fn master(&self) -> Ramp {
        self.master
    }
}
