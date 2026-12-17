//! What is on screen at a frame, and what is heard at a sample.

use std::sync::Arc;

use rocketfactory_core::time::FrameRate;

use crate::{
    Clip, Clock, Effect, Item, Kind, Media, MediaId, Meter, Sequence, SequenceId, Setting, Source, Timeline,
    TimelineError, TrackId, Within,
};

/// One clip on screen, or heard, at the moment asked about.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer<'a> {
    /// The track it is on.
    pub track: TrackId,
    /// The clip.
    pub clip: &'a Clip,
    /// How far into the clip the moment is, in ticks from where the clip starts: below zero, or past its length, in a
    /// transition.
    pub into: i64,
    /// What it shows.
    pub shows: Shows<'a>,
    /// The transition it is in, where it is in one. Of two layers in one, what leaves is below what arrives.
    pub within: Option<Within<'a>>,
    clock: Clock,
}

/// An effect as it is at a moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Set<'a> {
    /// The effect.
    pub effect: &'a Effect,
    /// Its settings then, by name.
    pub settings: Vec<(&'a str, Setting)>,
}

/// What a clip shows at a moment.
#[derive(Clone, Debug, PartialEq)]
pub enum Shows<'a> {
    /// A frame of a media, or a sample of it on a track of sound.
    Media {
        /// Its id.
        id: MediaId,
        /// The media.
        media: &'a Media,
        /// Which, counted from its first at its own rate.
        frame: i64,
    },
    /// A frame of another sequence, or a sample of it.
    Sequence {
        /// The sequence.
        sequence: &'a Sequence,
        /// Which, counted from its first at its own rate.
        frame: i64,
        /// What is in it then, bottom first; nothing before its start and after its end.
        layers: Vec<Layer<'a>>,
    },
}

impl<'a> Layer<'a> {
    /// The clip's effects that are on, the first first, each with its settings at this moment.
    pub fn effects(&self) -> impl Iterator<Item = Set<'a>> + use<'a> {
        let (clip, at) = (self.clip, self.clip.head + self.into);
        clip.effects.iter().filter(|effect| effect.enabled).map(move |effect| {
            let settings = effect.params.iter().map(|(name, param)| (name.as_ref(), param.at(at))).collect();
            Set { effect, settings }
        })
    }

    /// The frame of the source on screen, counted at another rate than the source's own: the ticks its file keeps time
    /// in, where its frames have no one rate ([`Clip::place`]).
    ///
    /// # Errors
    ///
    /// [`TimelineError::Rate`] for a rate past [`limits::ASKED`](crate::limits::ASKED).
    pub fn place(&self, asked: FrameRate) -> Result<i64, TimelineError> {
        self.clip.place(self.clock, self.into, asked)
    }
}

impl Timeline {
    /// What is on screen at frame `frame` of a sequence, bottom first: for each track of pictures that is shown, the
    /// clip there and the frame of its source.
    ///
    /// It is a function of the timeline and the frame alone, and searches each track once, so a frame far in costs
    /// what the first does.
    ///
    /// # Errors
    ///
    /// [`TimelineError::NoSuchSequence`].
    pub fn shown(&self, sequence: SequenceId, frame: i64) -> Result<Vec<Layer<'_>>, TimelineError> {
        self.layers_at(sequence, Kind::Pictures, frame, &mut Meter::counting())
    }

    /// What is heard at sample `sample` of a sequence, for each track of sound that is on.
    ///
    /// # Errors
    ///
    /// [`TimelineError::NoSuchSequence`].
    pub fn heard(&self, sequence: SequenceId, sample: i64) -> Result<Vec<Layer<'_>>, TimelineError> {
        self.layers_at(sequence, Kind::Sound, sample, &mut Meter::counting())
    }

    /// Nested sequences are walked by recursion, held by the nesting a timeline was checked for as it was made. Each
    /// track is paid for at `meter` as it is stepped over, heard or not, and each place as it is asked.
    pub(crate) fn layers_at<'a>(
        &'a self,
        id: SequenceId,
        kind: Kind,
        n: i64,
        meter: &mut Meter,
    ) -> Result<Vec<Layer<'a>>, TimelineError> {
        let sequence = self.sequence(id).ok_or(TimelineError::NoSuchSequence(id))?;
        let clock = sequence.clock;
        let ticks = n.saturating_mul(kind.unit(clock));
        let mut layers = Vec::new();
        for track in &sequence.tracks {
            meter.track()?;
            if !track.enabled || track.kind != kind {
                continue;
            }
            let Some((index, start, Item::Clip(clip))) = track.items.at(ticks) else { continue };
            let into = ticks - start;
            let beside = |index: Option<usize>| track.items.item(index?)?.clip().map(Arc::as_ref);
            // What is on: the clip there, and in a transition the one it comes from or goes to, each in its own ticks.
            let mut on = |clip: &'a Clip, into: i64, within: Option<Within<'a>>| -> Result<(), TimelineError> {
                if clip.enabled {
                    layers.push(self.layer(track.id, (clock, kind), clip, into, within, meter)?);
                }
                Ok(())
            };
            let (unit, past) = (kind.unit(clock), into - clip.length);
            let next = beside(Some(index + 1)).and_then(|next| Some((next, next.opens.as_ref()?)));
            if let Some(turn) = clip.opens.as_ref().filter(|turn| into < turn.after) {
                let within = |leaves| Some(Within::new(turn, leaves, into + turn.before, unit));
                if let Some(before) = beside(index.checked_sub(1)) {
                    on(before, before.length + into, within(true))?;
                }
                on(clip, into, within(false))?;
            } else if let Some((next, turn)) = next.filter(|(_, turn)| past >= -turn.before) {
                let within = |leaves| Some(Within::new(turn, leaves, past + turn.before, unit));
                on(clip, into, within(true))?;
                on(next, past, within(false))?;
            } else {
                let turn = clip.closes.as_ref().filter(|turn| past >= -turn.before);
                on(clip, into, turn.map(|turn| Within::new(turn, true, past + turn.before, unit)))?;
            }
        }
        Ok(layers)
    }
    /// One clip on, `into` ticks after its start: before it, or past its end, in a transition.
    fn layer<'a>(
        &'a self,
        track: TrackId,
        (clock, kind): (Clock, Kind),
        clip: &'a Clip,
        into: i64,
        within: Option<Within<'a>>,
        meter: &mut Meter,
    ) -> Result<Layer<'a>, TimelineError> {
        meter.place()?;
        let frame = clip.place(clock, into, self.own_rate(kind, clip.source)?)?;
        let shows = match clip.source {
            Source::Media(id) => {
                Shows::Media { id, media: self.media(id).ok_or(TimelineError::NoSuchMedia(id))?, frame }
            }
            Source::Sequence(id) => {
                let sequence = self.sequence(id).ok_or(TimelineError::NoSuchSequence(id))?;
                Shows::Sequence { sequence, frame, layers: self.layers_at(id, kind, frame, meter)? }
            }
        };
        Ok(Layer { track, clip, into, shows, within, clock })
    }
}
