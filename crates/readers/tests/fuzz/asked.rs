//! What a timeline read from a file is asked, once it is let in: every number a file can hold goes, at its extremes
//! too, through each function that counts with it. What a moment shows, what an effect is set to there, its label, and
//! edits by the most and the least there may be, each of which gives a whole timeline or is refused in a sentence.

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::{FrameRate, Rate};
use rocketfactory_timeline::{
    Clip, ClipId, Clock, Edge, Edit, Effect, Key, Keys, Kind, Layer, Leaves, Marker, On, Param, Ramp, Sequence,
    SequenceId, Setting, Shows, Source, Speed, SpeedKey, Timeline, TrackId, Transition, limits,
};

use crate::mutate::Random;

use std::cell::Cell;

thread_local! {
    /// The edits made and refused so far on this thread, kinds of edit among them, so that a run says how much of what it
    /// tried got past the first checks.
    pub(crate) static MADE: Cell<[usize; 2]> = const { Cell::new([0, 0]) };
    /// The timelines read, written in OpenTimelineIO's shape with nothing lost and read again with nothing passed over,
    /// whose playing was compared.
    pub(crate) static PLAYED: Cell<usize> = const { Cell::new(0) };
}

fn count(made: bool) {
    MADE.with(|it| {
        let mut both = it.get();
        both[usize::from(!made)] += 1;
        it.set(both);
    });
}

/// Edits tried on each timeline that is read.
const EDITS: usize = 40;

/// What is wrong with what `timeline` answers, if anything is.
pub(crate) fn asked(timeline: &Timeline, seed: u64) -> Option<String> {
    for sequence in timeline.sequences() {
        if let Some(why) = shown(timeline, sequence) {
            return Some(why);
        }
    }
    let mut random = Random::new(seed);
    (0..EDITS).find_map(|_| edited(timeline, &mut random))
}

/// Where what `back` shows and plays differs from what `was` did, at frames and samples spread over its length, by the
/// names and frames of what is shown and never by ids.
pub(crate) fn played(was: &Timeline, id: SequenceId, back: &Timeline, again: SequenceId) -> Option<String> {
    fn told(it: &Layer<'_>) -> String {
        let within =
            it.within.map(|it| format!(" {}/{} {}", it.done.num(), it.done.den(), it.leaves)).unwrap_or_default();
        let shows = match &it.shows {
            Shows::Media { media, frame, .. } => format!("{} {}:{frame}", media.target, media.name),
            // A nested sequence's labels too, which its playing does not show.
            Shows::Sequence { sequence, frame, layers } => format!(
                "{}:{frame} {} {:?}[{}]",
                sequence.name,
                sequence.first,
                sequence.timecode,
                layers.iter().map(told).collect::<Vec<_>>().join(",")
            ),
        };
        format!("{}{} {} {}", it.clip.name, within, it.clip.enabled, shows)
    }
    let (Some(one), Some(two)) = (was.sequence(id), back.sequence(again)) else { return Some("no sequence".into()) };
    if (one.frames(), one.first, one.clock, one.timecode) != (two.frames(), two.first, two.clock, two.timecode) {
        return Some(format!("{:?} is now {:?}", (one.frames(), one.first), (two.frames(), two.first)));
    }
    let samples = one.length() / one.clock.sample().max(1);
    for (most, kind) in [(one.frames(), Kind::Pictures), (samples, Kind::Sound)] {
        let step = (most / 32).max(1);
        for n in (0..most).step_by(usize::try_from(step).unwrap_or(1)).chain([most - 1]) {
            let [a, b] = [(was, id), (back, again)].map(|(it, id)| {
                let layers = if kind == Kind::Pictures { it.shown(id, n) } else { it.heard(id, n) };
                layers.map(|it| it.iter().map(told).collect::<Vec<_>>()).map_err(|it| it.to_string())
            });
            if a != b {
                return Some(format!("at {n} of {kind:?}, {b:?} where it was {a:?}"));
            }
        }
    }
    None
}

fn shown(timeline: &Timeline, sequence: &Sequence) -> Option<String> {
    let (frames, samples) = (sequence.frames(), sequence.length() / sequence.clock.sample().max(1));
    for (most, kind) in [(frames, Kind::Pictures), (samples, Kind::Sound)] {
        for n in [i64::MIN, -1, 0, 1, most / 3, most / 2, most - 1, most, i64::MAX] {
            let layers = match kind {
                Kind::Pictures => timeline.shown(sequence.id, n),
                Kind::Sound => timeline.heard(sequence.id, n),
            };
            let why = match layers {
                Ok(layers) if layers.len() as u64 > limits::LAYERS => Some(format!("{} layers", layers.len())),
                Ok(layers) => layers.iter().find_map(layer),
                Err(error) => Some(format!("nothing can be shown: {error}")),
            };
            if let Some(why) = why {
                return Some(format!("at {n}, {why}"));
            }
        }
    }
    for frame in [i64::MIN, -1, 0, frames, i64::MAX] {
        let label = sequence.label(frame);
        // Read back or refused, and no more asked of it: a label of a frame this far has more hours than are read.
        let _ = sequence.timecode.frame(&label);
    }
    None
}

fn layer(layer: &Layer<'_>) -> Option<String> {
    for (name, setting) in layer.effects().flat_map(|set| set.settings) {
        let finite = match &setting {
            Setting::Number(it) => it.is_finite(),
            Setting::Colour(it) => it.to_array().iter().all(|it| it.is_finite()),
            _ => true,
        };
        if !finite {
            return Some(format!("{name} is set to {setting:?}"));
        }
    }
    if let Some(within) = &layer.within
        && !(0..=within.done.den()).contains(&within.done.num())
    {
        return Some(format!("a transition has gone {:?} of its way", within.done));
    }
    for rate in [FrameRate::new(1, limits::RATE_DENOMINATOR), FrameRate::new(limits::ASKED, 1)] {
        if let Err(error) = layer.place(rate) {
            return Some(format!("its place at {rate:?} is not given: {error}"));
        }
    }
    match &layer.shows {
        Shows::Sequence { layers, .. } => layers.iter().find_map(self::layer),
        Shows::Media { .. } => None,
    }
}

/// One edit by a number as far as a number goes, or near what is there.
fn edited(timeline: &Timeline, random: &mut Random) -> Option<String> {
    let sequences: Vec<&Sequence> = timeline.sequences().collect();
    let sequence = *sequences.get(random.below(sequences.len()))?;
    let mut clips: Vec<(TrackId, &Clip)> = Vec::new();
    for track in &sequence.tracks {
        clips.extend(track.items.iter().filter_map(|it| Some((track.id, it.1.clip()?.as_ref()))));
    }
    let each = sequence.clock.frame();
    let mut far = || {
        let near = random.below(9) as i64 - 4;
        let long = [0, each, limits::TICKS, limits::TICKS - sequence.length(), i64::MAX - 8, i64::MIN + 8];
        let at = long[random.below(long.len())];
        if random.below(2) == 0 { at.saturating_add(near) } else { at / each * each }
    };
    let (by, other) = (far(), far());
    let (alone, stretch) = (random.chance(2), random.chance(2));
    let edge = if random.chance(2) { Edge::Start } else { Edge::End };
    let id = sequence.id;
    let edit = match clips.get(random.below(clips.len())) {
        None => Edit::SetMarker { on: On::Sequence(id), marker: Marker::new(by, "m") },
        Some(&clip) => of_clip(random, sequence, clip, (by, other), edge, (alone, stretch)),
    };
    let edited = timeline.edited(std::slice::from_ref(&edit));
    count(edited.is_ok());
    match edited {
        Ok((changed, _)) => changed.check().err().map(|why| format!("{edit:?} leaves no timeline: {why}")),
        Err(refused) => {
            let said = refused.why.to_string();
            (!said.ends_with('.')).then(|| format!("{edit:?} is refused by no sentence: {said}"))
        }
    }
}

fn of_clip(
    random: &mut Random,
    sequence: &Sequence,
    (track, clip): (TrackId, &Clip),
    (by, other): (i64, i64),
    edge: Edge,
    (alone, stretch): (bool, bool),
) -> Edit {
    let (id, sequence, each): (ClipId, _, _) = (clip.id, sequence.id, sequence.clock.frame());
    let thousandths = (by % 100_001) as i32;
    match random.below(18) {
        0 => Edit::Trim { clip: id, edge, by, alone },
        1 => Edit::Ripple { clip: id, edge, by, alone },
        2 => Edit::Roll { clip: id, edge, by, alone },
        3 => Edit::Slide { clip: id, by, alone },
        4 => Edit::Slip { clip: id, by: RationalTime::new(by, other.unsigned_abs().clamp(1, 1 << 62) as i64), alone },
        5 => Edit::Split { clip: id, at: by, alone },
        6 => Edit::Move { clip: id, to: None, by, alone },
        7 => Edit::Lift { sequence, from: by, to: other, tracks: Vec::new() },
        8 => Edit::Extract { sequence, from: by.min(other), to: by.max(other) },
        9 => Edit::SetSpeed {
            clip: id,
            speed: Speed::Constant(Rate::new(by, 1 + other.rem_euclid(1 << 40))),
            stretch,
            alone,
        },
        10 => {
            let keys = [(0, thousandths), (other.clamp(1, limits::RAMP_TICKS), -thousandths)];
            let keys =
                keys.map(|(at, speed)| SpeedKey { at, speed: speed.clamp(-100_000, 100_000), straight: stretch });
            let speed = Ramp::new(&keys).map_or(Speed::default(), Speed::Ramp);
            Edit::SetSpeed { clip: id, speed, stretch: alone, alone }
        }
        11 => Edit::SetTransition { clip: id, edge, to: Some(Transition::new("x", by, other)) },
        12 => Edit::SetMarker { on: On::Clip(id), marker: Marker { length: other, ..Marker::new(by, "m") } },
        13 => {
            let key = |at, value| Key { at, value: Setting::Number(value), leaves: Leaves::EASE };
            let (low, high) = (by.min(other).clamp(-limits::TICKS, limits::TICKS - 1), limits::TICKS);
            let keys = Keys::new(&[key(low, f64::MIN), key(high, f64::MAX)]).expect("two keys");
            Edit::SetEffect {
                clip: id,
                effect: Effect::new("x").with("a", Param::Keyed(keys)),
                place: Some(by as usize),
            }
        }
        14 | 15 => {
            let rates = [(24, 1), (30_000, 1001), (limits::RATE, limits::RATE_DENOMINATOR), (1, 1), (1, 65_521)];
            let (num, den) = rates[random.below(rates.len())];
            let samples = [1, 8_000, 44_100, 48_000, limits::RATE][random.below(5)];
            match Clock::new(FrameRate::new(num, den), samples) {
                Ok(clock) => Edit::SetClock { sequence, clock },
                Err(_) => Edit::SetMarker { on: On::Sequence(sequence), marker: Marker::new(by, "m") },
            }
        }
        16 => {
            let length = by.max(1);
            let new = Clip { speed: clip.speed.clone(), ..Clip::new(clip.source, clip.start, length) };
            Edit::Insert { sequence, at: other, clips: vec![(track, new)] }
        }
        _ => {
            let new = Clip::new(Source::Sequence(sequence), RationalTime::new(by, 1), each);
            Edit::Overwrite { sequence, at: other, clips: vec![(track, new)] }
        }
    }
}

/// The timeline with clips trimmed at their start, by a frame or a few, as `seed` says, so that what is written has
/// heads other than 0: each trim that is refused is left out.
pub(crate) fn trimmed(timeline: &Timeline, seed: u64) -> Timeline {
    let mut random = Random::new(seed);
    let mut trimmed = timeline.clone();
    let clips: Vec<(ClipId, i64)> = timeline
        .sequences()
        .flat_map(|sequence| {
            let frame = sequence.clock.frame();
            sequence.tracks.iter().flat_map(move |track| {
                track.items.iter().filter_map(move |(_, item)| item.clip().map(|clip| (clip.id, frame)))
            })
        })
        .take(64)
        .collect();
    for (clip, frame) in clips {
        if random.chance(2) {
            continue;
        }
        let by = frame * (1 + random.below(3) as i64);
        if let Ok((next, _)) = trimmed.edited(&[Edit::Trim { clip, edge: Edge::Start, by, alone: true }]) {
            trimmed = next;
        }
    }
    trimmed
}
