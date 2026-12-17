//! The mixer: a call's frames of a sequence, from a revision and its sources, charged and then mixed.

use std::collections::BTreeMap;
use std::sync::Arc;

use rocketfactory_audio::{Block, Kernel, Resampler, Sound, laws, limits};
use rocketfactory_core::Quality;
use rocketfactory_timeline::{MediaId, SequenceId};

use crate::lent::Lent;
use crate::pass::{Pass, Stop};
use crate::report::{Report, Snapshot};
use crate::revision::Revision;
use crate::{MixError, units};

/// The sources of a revision's media, by their ids.
pub trait Sources {
    /// The source of `media`, or `None` where none was handed over.
    fn sound(&self, media: MediaId) -> Option<&dyn Sound>;
}

impl Sources for BTreeMap<MediaId, Box<dyn Sound>> {
    fn sound(&self, media: MediaId) -> Option<&dyn Sound> {
        self.get(&media).map(AsRef::as_ref)
    }
}

/// What a call asks: frames of a sequence, how many channels, and the units it may spend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    /// The sequence mixed.
    pub sequence: SequenceId,
    /// Its first sample.
    pub from: i64,
    /// How many frames, from 1 to [`limits::FRAMES`].
    pub frames: usize,
    /// One channel, or two.
    pub channels: usize,
    /// The units it may spend: [`units::BUDGET`] unless it says otherwise.
    pub budget: u64,
}

impl Ask {
    /// `frames` frames of `sequence` from sample `from`, in two channels, under the budget.
    #[must_use]
    pub const fn new(sequence: SequenceId, from: i64, frames: usize) -> Self {
        Self { sequence, from, frames, channels: 2, budget: units::BUDGET }
    }

    /// The same in `channels` channels.
    #[must_use]
    pub const fn channels(self, channels: usize) -> Self {
        Self { channels, ..self }
    }

    /// The same under a budget of `budget` units.
    #[must_use]
    pub const fn budget(self, budget: u64) -> Self {
        Self { budget, ..self }
    }
}

/// A mixer of one quality: its resampler, made once. It keeps no state between calls: every sample of a call is a
/// function of the revision, the sources, the desk it is lent and its index, so any split of a range into calls gives
/// the same bits.
#[derive(Clone, Debug)]
pub struct Mixer {
    quality: Quality,
    resampler: Resampler,
}

impl Mixer {
    /// A mixer at `quality`.
    #[must_use]
    pub fn new(quality: Quality) -> Self {
        Self { quality, resampler: Resampler::new(Arc::new(Kernel::new(quality))) }
    }

    /// Its quality.
    #[must_use]
    pub const fn quality(&self) -> Quality {
        self.quality
    }

    /// Mixes what `ask` asks of `revision`, its media read from `sources`, with no desk and no meter: the call is
    /// charged first, refused past its budget, then mixed. The block is at the sequence's rate.
    ///
    /// # Errors
    ///
    /// [`MixError::Frames`], [`MixError::Channels`], [`MixError::From`], [`MixError::NoSuchSequence`] and
    /// [`MixError::Rate`] for what is asked, before anything is charged; [`MixError::PastBudget`] and
    /// [`MixError::NothingFits`]; and, as faults of the mixer's own, [`MixError::NotFinite`], [`MixError::Timeline`] and
    /// [`MixError::Audio`].
    pub fn mix(&mut self, revision: &Revision, sources: &dyn Sources, ask: &Ask) -> Result<(Block, Report), MixError> {
        self.mix_with(revision, sources, ask, Lent::default())
    }

    /// Mixes what `ask` asks with what is lent: the desk as it plays, each strip through its fader and the mix
    /// through the master's, and meters, a strip's reading it after its fader and the mix's what is given back. The
    /// report names the desk. The frames are the desk's generation's from [`Playing::mixed`](crate::Playing::mixed)
    /// on; whoever plays says they were mixed ([`Playing::advance`](crate::Playing::advance)).
    ///
    /// # Errors
    ///
    /// What [`Mixer::mix`] refuses; and, before anything is charged or any meter pushed, [`MixError::DeskRate`],
    /// [`MixError::Meters`], [`MixError::MeteredTwice`], [`MixError::MeterRate`] and [`MixError::MeterLayout`]; and
    /// [`MixError::NoSuchStrip`], once the search for the metered tracks is paid. A call refused has pushed nothing to
    /// a meter. A fault of the mixer's own may come after some frames were pushed.
    pub fn mix_with(
        &mut self,
        revision: &Revision,
        sources: &dyn Sources,
        ask: &Ask,
        mut lent: Lent<'_>,
    ) -> Result<(Block, Report), MixError> {
        if !(1..=limits::FRAMES).contains(&ask.frames) {
            return Err(MixError::Frames(ask.frames));
        }
        if !(1..=2).contains(&ask.channels) {
            return Err(MixError::Channels(ask.channels));
        }
        let last = ask.from.saturating_add(ask.frames as i64 - 1);
        let reach = limits::REACH.unsigned_abs();
        if ask.from.unsigned_abs() > reach || last.unsigned_abs() > reach {
            return Err(MixError::From(ask.from));
        }
        let sequence = revision.timeline().sequence(ask.sequence).ok_or(MixError::NoSuchSequence(ask.sequence))?;
        let rate = u32::try_from(sequence.clock.samples()).unwrap_or(0);
        if !(limits::RATE_MIN..=limits::RATE_MAX).contains(&rate) {
            return Err(MixError::Rate(sequence.clock.samples()));
        }
        lent.check(ask, rate)?;
        let mut report = Report::default();
        let mut out = [vec![0.0f32; ask.frames], vec![0.0f32; ask.frames]];
        let (charged, first, ahead, reserved) = {
            let mut pass = Pass::new(revision, sources, ask, (self.quality, false, rate), &mut report);
            match pass.run(&mut self.resampler, &mut out, &mut lent) {
                Ok(()) => {}
                Err(Stop::Refused(error)) => return Err(error),
                Err(Stop::NotFinite(frame)) => return Err(MixError::NotFinite { frame }),
                Err(Stop::Past(at)) => {
                    let fits = (at - ask.from) as usize;
                    return Err(if fits == 0 {
                        MixError::NothingFits { most: ask.budget }
                    } else {
                        MixError::PastBudget { most: ask.budget, fits }
                    });
                }
                Err(Stop::Fault(error)) => return Err(MixError::Timeline(error)),
                Err(Stop::Audio(error)) => return Err(MixError::Audio(error)),
            }
            (pass.account.spent(), pass.counts(), pass.account.paid_ahead(), pass.reserved)
        };
        let _ = ahead;
        let (second, used) = {
            let mut pass = Pass::new(revision, sources, ask, (self.quality, true, rate), &mut report);
            match pass.run(&mut self.resampler, &mut out, &mut lent) {
                Ok(()) => {}
                Err(Stop::Refused(error)) => return Err(error),
                Err(Stop::NotFinite(frame)) => return Err(MixError::NotFinite { frame }),
                Err(Stop::Past(_)) => return Err(MixError::NothingFits { most: ask.budget }),
                Err(Stop::Fault(error)) => return Err(MixError::Timeline(error)),
                Err(Stop::Audio(error)) => return Err(MixError::Audio(error)),
            }
            (pass.counts(), pass.used)
        };
        report.counts = first.and(second);
        report.charge = charged;
        report.work = report.counts.units();
        report.unspent = reserved - used;
        report.desk = lent.desk.map(|desk| Snapshot {
            hash: desk.hash(),
            generation: desk.generation(),
            mixed: desk.mixed(),
            still: desk.still(),
        });
        let block = if ask.channels == 1 {
            let mono: Vec<f32> = out[0].iter().zip(&out[1]).map(|(l, r)| laws::fold(*l, *r)).collect();
            Block::from_channels(rate, &[&mono])?
        } else {
            Block::from_channels(rate, &[&out[0], &out[1]])?
        };
        report.over = (0..block.channels())
            .flat_map(|channel| block.channel(channel).iter())
            .filter(|sample| sample.abs() > 1.0)
            .count() as u64;
        Ok((block, report))
    }
}
