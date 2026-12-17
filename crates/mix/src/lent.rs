//! What a caller lends a call beside the revision and its sources: the desk as it plays, and meters.
//!
//! - **A meter is the caller's**, lent for the call: the mixer keeps no state, and a meter's runs across calls. A
//!   strip's meter reads the strip after its fader, in left and right: a muted strip's reads silence, and so does a
//!   metered strip nothing is heard on, every frame of the call. The mix's meter reads what the call gives back, after
//!   the master's gain, in the mix's channels.
//! - **Every meter is checked before any sample is pushed**: its rate, its channels, its track, and how many there
//!   are. A call refused, for a meter or for its budget, has pushed nothing to any of them.
//! - **A meter only reads.** The mix's bits are the same with no strip metered, any one, or all.
//! - **Its taps are charged**, a frame at a time ([`Loudness::units`]), and counted as they are run.

use rocketfactory_audio::{Channel, Loudness};
use rocketfactory_timeline::TrackId;

use crate::desk::Playing;
use crate::{Ask, MixError};

/// The most strips one call meters.
pub const METERED: usize = 64;

/// What a call is lent. Nothing, by default: no desk, so every strip and the master as they are mixed, and no meter.
#[derive(Debug, Default)]
pub struct Lent<'a> {
    /// The desk as it plays, read at the frames of its generation from [`Playing::mixed`] on.
    pub desk: Option<&'a Playing>,
    /// A meter of the mix: of left and right, or of mono where the call asks one channel.
    pub master: Option<&'a mut Loudness>,
    /// Meters of strips, each by its track of the sequence mixed: of left and right, at most [`METERED`], a track once.
    pub strips: Vec<(TrackId, &'a mut Loudness)>,
}

impl Lent<'_> {
    /// Checks what is lent against a call at `rate`, before anything is charged or pushed. Whether each metered
    /// track is the sequence's is found by the first pass, which pays for the search.
    pub(crate) fn check(&self, ask: &Ask, rate: u32) -> Result<(), MixError> {
        if let Some(desk) = self.desk.filter(|desk| desk.rate() != rate) {
            return Err(MixError::DeskRate { desk: desk.rate(), sequence: Some(rate) });
        }
        if self.strips.len() > METERED {
            return Err(MixError::Meters(self.strips.len()));
        }
        let stereo: &[Channel] = &[Channel::Left, Channel::Right];
        let mono: &[Channel] = &[Channel::Mono];
        let check = |strip: Option<TrackId>, meter: &Loudness, layout: &[Channel]| {
            if meter.rate() != rate {
                return Err(MixError::MeterRate { strip, meter: meter.rate(), mix: rate });
            }
            if meter.layout() != layout {
                return Err(MixError::MeterLayout { strip, channels: layout.len() });
            }
            Ok(())
        };
        for (index, (track, meter)) in self.strips.iter().enumerate() {
            if self.strips[..index].iter().any(|(other, _)| other == track) {
                return Err(MixError::MeteredTwice(*track));
            }
            check(Some(*track), meter, stereo)?;
        }
        if let Some(meter) = &self.master {
            check(None, meter, if ask.channels == 1 { mono } else { stereo })?;
        }
        Ok(())
    }

    /// The units a frame costs every meter lent together.
    pub(crate) fn units(&self) -> u64 {
        let strips: u64 = self.strips.iter().map(|(_, meter)| meter.units()).sum();
        strips + self.master.as_ref().map_or(0, |meter| meter.units())
    }

    /// The first track metered that is none of `tracks`, each of which is stepped over once.
    pub(crate) fn missing(&self, tracks: impl Iterator<Item = TrackId>) -> Option<TrackId> {
        let mut metered: Vec<(TrackId, bool)> = self.strips.iter().map(|(track, _)| (*track, false)).collect();
        metered.sort_unstable();
        for track in tracks {
            if let Ok(at) = metered.binary_search_by_key(&track, |(metered, _)| *metered) {
                metered[at].1 = true;
            }
        }
        self.strips.iter().map(|(track, _)| *track).find(|track| metered.contains(&(*track, false)))
    }

    /// Which of the strips' meters is `track`'s.
    pub(crate) fn meter_of(&self, track: TrackId) -> Option<usize> {
        self.strips.iter().position(|(other, _)| *other == track)
    }
}
