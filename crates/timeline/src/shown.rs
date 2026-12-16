//! What is on screen at a frame, and what is heard at a sample.

use rocketfactory_core::time::FrameRate;

use crate::{Clip, Clock, Item, Kind, Media, MediaId, Sequence, SequenceId, Source, Timeline, TimelineError, TrackId};

/// One clip on screen, or heard, at the moment asked about.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer<'a> {
    /// The track it is on.
    pub track: TrackId,
    /// The clip.
    pub clip: &'a Clip,
    /// How far into the clip the moment is, in ticks from where the clip starts.
    pub into: i64,
    /// What it shows.
    pub shows: Shows<'a>,
    clock: Clock,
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

impl Layer<'_> {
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
        self.layers_at(sequence, Kind::Pictures, frame)
    }

    /// What is heard at sample `sample` of a sequence, for each track of sound that is on.
    ///
    /// # Errors
    ///
    /// [`TimelineError::NoSuchSequence`].
    pub fn heard(&self, sequence: SequenceId, sample: i64) -> Result<Vec<Layer<'_>>, TimelineError> {
        self.layers_at(sequence, Kind::Sound, sample)
    }

    /// Nested sequences are walked by recursion, held by the nesting a timeline was checked for as it was made.
    fn layers_at(&self, id: SequenceId, kind: Kind, n: i64) -> Result<Vec<Layer<'_>>, TimelineError> {
        let sequence = self.sequence(id).ok_or(TimelineError::NoSuchSequence(id))?;
        let clock = sequence.clock;
        let ticks = n.saturating_mul(kind.unit(clock));
        let mut layers = Vec::new();
        for track in sequence.tracks.iter().filter(|track| track.enabled && track.kind == kind) {
            let Some((_, start, Item::Clip(clip))) = track.items.at(ticks) else { continue };
            if !clip.enabled {
                continue;
            }
            let into = ticks - start;
            let shows = match clip.source {
                Source::Media(id) => {
                    let media = self.media(id).ok_or(TimelineError::NoSuchMedia(id))?;
                    let rate = match kind {
                        Kind::Pictures => media.pictures.map(|it| it.rate),
                        Kind::Sound => media.sound.map(|it| FrameRate::integer(it.rate)),
                    };
                    let rate = rate.ok_or(TimelineError::NothingOfKind { media: id, what: kind.name() })?;
                    Shows::Media { id, media, frame: clip.place(clock, into, rate)? }
                }
                Source::Sequence(id) => {
                    let sequence = self.sequence(id).ok_or(TimelineError::NoSuchSequence(id))?;
                    let rate = match kind {
                        Kind::Pictures => sequence.clock.rate(),
                        Kind::Sound => FrameRate::integer(sequence.clock.samples()),
                    };
                    let frame = clip.place(clock, into, rate)?;
                    Shows::Sequence { sequence, frame, layers: self.layers_at(id, kind, frame)? }
                }
            };
            layers.push(Layer { track: track.id, clip, into, shows, clock });
        }
        Ok(layers)
    }
}
