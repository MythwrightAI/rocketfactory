//! The timeline crate's tests, one binary, which ./check runs natively and as WebAssembly.
//!
//! `clock` holds frames and samples to whole ticks, and timecode to a count kept by hand; `running` holds a clip's
//! place in its source to a sum over every tick, backwards, frozen and ramped, and the arithmetic to its limits;
//! `showing` holds the lookup to a walk of every item, rates that do not divide, trims and nesting three deep;
//! `refusing` each refusal to its sentence; `reclocking` a sequence given another rate to what it showed before;
//! `laws` every edit to an oracle of rows of frames, on random lists of them, and undo to what was; `editing` linked
//! clips, cuts at rates that do not divide, and what a refusal offers; `turning` transitions, markers and speeds;
//! `keying` keys and what is between them, and effects; `reaching` where a clip stands in its source for sound, exactly,
//! and what is heard until when, through nesting.

mod clock;
mod editing;
mod keying;
mod laws;
mod metering;
mod reaching;
mod reclocking;
mod refusing;
mod rows;
mod running;
mod showing;
mod turning;

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::{FrameRate, Rate};
use rocketfactory_timeline::{
    Clip, Clock, Item, Kind, Layer, MediaId, SequenceId, Shows, Source, Speed, Timeline, TrackId,
};

/// The same numbers on every machine: a linear congruential generator.
struct Noise(u64);

impl Noise {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }

    /// From `low` to `high`, both among them.
    fn within(&mut self, low: i64, high: i64) -> i64 {
        low + self.below((high - low + 1) as u64) as i64
    }
}

const NTSC: FrameRate = FrameRate::new(30_000, 1001);

/// A clock of `rate` frames and 48,000 samples.
fn clock(rate: FrameRate) -> Clock {
    Clock::new(rate, 48_000).expect("a clock")
}

/// Frame `n` of `rate` as an instant.
fn at(n: i64, rate: FrameRate) -> RationalTime {
    rate.frame_time(n)
}

/// A constant speed.
fn speed(num: i64, den: i64) -> Speed {
    Speed::Constant(Rate::new(num, den))
}

/// A timeline of one sequence on `clock` with one track of pictures.
fn one(clock: Clock) -> (Timeline, SequenceId, TrackId) {
    let mut timeline = Timeline::new();
    let id = timeline.add_sequence("a", clock).expect("a sequence");
    let track = timeline.add_track(id, Kind::Pictures, "V1").expect("a track");
    (timeline, id, track)
}

/// `length` frames of `media` from its frame `first`, both at their own rates.
fn cut(clock: Clock, media: MediaId, rate: FrameRate, first: i64, length: i64) -> Clip {
    Clip::new(Source::Media(media), at(first, rate), clock.frames(length))
}

/// The frames a layer shows, through every sequence in it, the innermost last.
fn frames(layer: &Layer<'_>) -> Vec<i64> {
    match &layer.shows {
        Shows::Media { frame, .. } => vec![*frame],
        Shows::Sequence { frame, layers, .. } => {
            std::iter::once(*frame).chain(layers.iter().flat_map(frames)).collect()
        }
    }
}

/// The source frame on screen at each of `count` frames of a sequence with one track, `None` where nothing is.
fn film(timeline: &Timeline, id: SequenceId, count: i64) -> Vec<Option<i64>> {
    let shown = |n| {
        let layers = timeline.shown(id, n).expect("the sequence");
        assert!(layers.len() <= 1);
        layers.first().map(|layer| *frames(layer).last().expect("a frame"))
    };
    (0..count).map(shown).collect()
}

/// The clips of a track, in order.
fn clips(timeline: &Timeline, id: SequenceId, track: TrackId) -> Vec<Clip> {
    let track = timeline.sequence(id).and_then(|it| it.track(track)).expect("the track");
    track.items.iter().filter_map(|(_, item)| item.clip().map(|it| Clip::clone(it))).collect()
}

/// Items from clips, end to end.
fn end_to_end(clips: impl IntoIterator<Item = Clip>) -> Vec<Item> {
    clips.into_iter().map(Item::from).collect()
}
