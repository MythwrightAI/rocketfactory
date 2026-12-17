//! A timeline's own document, as `rocketfactory-timeline` writes it, read back (decision
//! 0026-an-edit-list-of-lengths-on-one-whole-clock).
//!
//! Everything in it is known by name, and a key this does not know is refused, not passed over: what it says would be
//! lost when the timeline is written again. A key left out is as it would be were it not said. What is read is then
//! held to every check the timeline has, all of it at once ([`Timeline::from_parts`]), so nothing a file says is let in
//! that an edit could not have made.

use std::sync::Arc;

use rocketfactory_core::time::{FrameRate, Rate};
use rocketfactory_core::{Curve, Format, RationalTime, Rgba, identify};
use rocketfactory_timeline::{
    BLOCK, Clip, ClipId, Clock, Effect, EffectId, Item, Items, Key, Keys, Kind, Leaves, LinkId, Marker, MarkerId,
    Media, MediaId, Param, Parts, Pictures, Ramp, Sequence, SequenceId, Setting, Sound, Source, Speed, SpeedKey,
    Timecode, Timeline, TimelineError, Track, TrackId, Transition, limits,
};

use crate::ReadError;
use crate::error::within;
use crate::json::{Json, Most};

const FORMAT: &str = "a timeline";

/// What a shared pointer's counts take beside what it points to.
pub(crate) const SHARED: usize = 2 * size_of::<usize>();

/// What a track's id takes in the set of them a timeline's checks make: a fifth of a node.
pub(crate) const TRACKED: usize = (11 * size_of::<u64>() + 16 * size_of::<usize>() + 64 + BLOCK) / 5 + 1;

/// What the sets a timeline's checks make take for each clip: its id, and its link, each a fifth of a node.
pub(crate) const CHECKED: usize = 2 * ((11 * size_of::<u64>() + 16 * size_of::<usize>() + 64 + BLOCK) / 5 + 1);

/// What reading a timeline is held to, beside what any timeline is (`rocketfactory_timeline::limits`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimelineLimits {
    /// Bytes of the file.
    pub bytes: u64,
    /// Bytes of what is kept of it as it is read, each thing charged before it is kept.
    pub kept: u64,
}

impl TimelineLimits {
    /// 256 MiB of file, and 256 MiB of what is kept of it as it is read and made a timeline. Each thing is charged
    /// before it is kept: its size, the text it keeps, the room of each list as it grows, a node of each map, a track's
    /// own blocks and each run of its items, and each copy the timeline makes of it, each block with what the allocator
    /// may round it up to. A map's node and that rounding are the standard library's and their sizes are not published,
    /// so they are estimates, made high. Measured on files just within it, what was held stayed below what was counted
    /// (decision 0026).
    pub const DEFAULT: Self = Self { bytes: Format::Timeline.limits().decompressed_bytes, kept: 1 << 28 };
}

impl Default for TimelineLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The timeline in a file, its format told by its first bytes.
///
/// # Errors
///
/// [`ReadError::NotAllowed`] for a file on no signature of the allowlist, [`ReadError::NotOfKind`] for one that is no
/// timeline, and what is wrong with the first thing in it that is.
pub fn read(bytes: &[u8]) -> Result<Timeline, ReadError> {
    read_within(bytes, &TimelineLimits::DEFAULT)
}

/// [`read`], held to other limits than the usual.
///
/// # Errors
///
/// As [`read`].
pub fn read_within(bytes: &[u8], limits: &TimelineLimits) -> Result<Timeline, ReadError> {
    let (parts, _) = parts(bytes, limits)?;
    Timeline::from_parts(parts).map_err(ReadError::Timeline)
}

/// What a document says, as the parts of a timeline, and the bytes charged for it.
fn parts(bytes: &[u8], limits: &TimelineLimits) -> Result<(Parts, u64), ReadError> {
    if identify(bytes).map_err(ReadError::NotAllowed)? != Format::Timeline {
        return Err(ReadError::NotOfKind { wanted: FORMAT });
    }
    within("bytes", u64::try_from(bytes.len()).ok(), limits.bytes)?;
    let mut json = Json::new(bytes, FORMAT, Most { text: limits::TEXT, names: limits::PARAMS, kept: limits.kept })?;
    let mut parts = Parts::default();
    json.object(|json, key| {
        match key {
            "rocketfactory-timeline" => {
                if json.whole()? != 1 {
                    return json.wrong("the document is of a version nothing here reads");
                }
            }
            "next" => parts.next = id(json)?,
            "media" => {
                parts.media = json.list(limits::MEDIA, media)?;
                // They are put in a map as the timeline is made of them.
                (0..parts.media.len()).try_for_each(|n| json.node::<MediaId, Media>(n))?;
            }
            "sequences" => {
                parts.sequences = json.list(limits::SEQUENCES, sequence)?;
                for n in 0..parts.sequences.len() {
                    json.node::<SequenceId, Arc<Sequence>>(n)?;
                    json.keeps::<Sequence>(SHARED)?;
                }
            }
            _ => return json.unknown(),
        }
        Ok(())
    })?;
    json.end()?;
    Ok((parts, json.kept()))
}

/// An id, which is never 0 and never below it.
fn id(json: &mut Json<'_>) -> Result<u64, ReadError> {
    match u64::try_from(json.whole()?) {
        Ok(id) if id > 0 => Ok(id),
        _ => json.wrong("an id should be above 0"),
    }
}

fn name(json: &mut Json<'_>) -> Result<Arc<str>, ReadError> {
    let name = json.string()?;
    json.name(name.len())?;
    Ok(name.into())
}

/// Two whole numbers as a text, the second above 0.
fn fraction(json: &mut Json<'_>) -> Result<(i64, i64), ReadError> {
    let text = json.string()?;
    let whole = |text: &str| {
        let digits = text.strip_prefix('-').unwrap_or(text);
        digits.bytes().all(|b| b.is_ascii_digit()).then(|| text.parse::<i64>().ok()).flatten()
    };
    let parts = text.split_once('/').and_then(|(a, b)| Some((whole(a)?, whole(b)?)));
    match parts {
        Some((value, rate)) if rate > 0 => Ok((value, rate)),
        _ => json.wrong("a fraction should be, as 1001/30000"),
    }
}

/// Frames a second. One that is not above zero is refused, where the type itself would correct it.
fn rate(json: &mut Json<'_>) -> Result<FrameRate, ReadError> {
    let (num, den) = fraction(json)?;
    if num > 0 { Ok(FrameRate::new(num, den)) } else { json.wrong("a rate should be above 0") }
}

/// How many there are of something, which is above 0 where it is said.
fn count(json: &mut Json<'_>) -> Result<Option<i64>, ReadError> {
    let count = json.whole()?;
    if count > 0 { Ok(Some(count)) } else { json.wrong("a count should be above 0") }
}

fn held<T>(result: Result<T, TimelineError>) -> Result<T, ReadError> {
    result.map_err(ReadError::Timeline)
}

/// A value its object must have said.
fn needed<T>(json: &Json<'_>, value: Option<T>, what: &'static str) -> Result<T, ReadError> {
    value.map_or_else(|| json.wrong(what), Ok)
}

/// Charges what a thing keeps of its own for each of its texts and lists the file left out, as if each had been said
/// empty: an empty name is a block of its own, and so is an empty shared list. So what is left out costs what is said.
fn omitted(json: &mut Json<'_>, names: &[bool], lists: &[bool]) -> Result<(), ReadError> {
    for _ in names.iter().filter(|said| !**said) {
        json.name(0)?;
    }
    for _ in lists.iter().filter(|said| !**said) {
        json.block(SHARED)?;
    }
    Ok(())
}

fn media(json: &mut Json<'_>) -> Result<(MediaId, Media), ReadError> {
    let (mut known, mut said) = (None, [false; 2]);
    let mut media = Media { name: "".into(), target: "".into(), pictures: None, sound: None, first: 0 };
    json.object(|json, key| {
        match key {
            "id" => known = Some(MediaId(id(json)?)),
            "name" => (media.name, said[0]) = (name(json)?, true),
            "target" => (media.target, said[1]) = (name(json)?, true),
            "pictures" => {
                let (mut its_rate, mut its_count) = (None, None);
                json.object(|json, key| {
                    match key {
                        "rate" => its_rate = Some(rate(json)?),
                        "count" => its_count = count(json)?,
                        _ => return json.unknown(),
                    }
                    Ok(())
                })?;
                let rate = needed(json, its_rate, "pictures have no rate")?;
                media.pictures = Some(Pictures { rate, count: its_count });
            }
            "sound" => {
                let (mut its_rate, mut its_count) = (None, None);
                json.object(|json, key| {
                    match key {
                        "rate" => its_rate = Some(json.whole()?),
                        "count" => its_count = count(json)?,
                        _ => return json.unknown(),
                    }
                    Ok(())
                })?;
                let rate = needed(json, its_rate, "sound has no rate")?;
                media.sound = Some(Sound { rate, count: its_count });
            }
            "first" => media.first = json.whole()?,
            _ => return json.unknown(),
        }
        Ok(())
    })?;
    omitted(json, &said, &[])?;
    Ok((needed(json, known, "a media has no id")?, media))
}

fn sequence(json: &mut Json<'_>) -> Result<Sequence, ReadError> {
    let (mut known, mut its_name, mut its_rate, mut samples) = (None, "".into(), None, None);
    let (mut labels, mut drop, mut first) = (None, false, 0);
    let (mut its_markers, mut tracks) = (Arc::default(), Vec::new());
    let mut said = [false; 2];
    json.object(|json, key| {
        match key {
            "id" => known = Some(SequenceId(id(json)?)),
            "name" => (its_name, said[0]) = (name(json)?, true),
            "rate" => its_rate = Some(rate(json)?),
            "samples" => samples = Some(json.whole()?),
            "labels" => labels = count(json)?,
            "drop" => drop = json.flag()?,
            "first" => first = json.whole()?,
            "markers" => (its_markers, said[1]) = (markers(json)?, true),
            "tracks" => tracks = json.list(limits::TRACKS, track)?,
            _ => return json.unknown(),
        }
        Ok(())
    })?;
    omitted(json, &said[..1], &said[1..])?;
    let id = needed(json, known, "a sequence has no id")?;
    let rate = needed(json, its_rate, "a sequence has no rate")?;
    let samples = needed(json, samples, "a sequence has no sample rate")?;
    let labels = needed(json, labels, "a sequence has no labels a second")?;
    if labels > limits::RATE {
        return json.wrong("a sequence has more labels a second than there may be");
    }
    let timecode = if drop {
        match Timecode::dropping(FrameRate::new(labels * 1000, 1001)) {
            Ok(timecode) => timecode,
            Err(_) => return json.wrong("drop-frame labels are 30 a second, or a multiple of it"),
        }
    } else {
        Timecode::of(FrameRate::integer(labels))
    };
    let clock = held(Clock::new(rate, samples))?;
    Ok(Sequence { id, name: its_name, clock, timecode, first, markers: its_markers, tracks })
}

fn track(json: &mut Json<'_>) -> Result<Arc<Track>, ReadError> {
    // A track holds a name, its runs and itself, each a block of its own, and an entry in the set of tracks `check` makes;
    // the name is charged as it is read, and an empty one here.
    json.keeps::<Track>(SHARED)?;
    json.charge(TRACKED)?;
    let mut said_name = false;
    let (mut known, mut its_name, mut kind) = (None, "".into(), None);
    let (mut enabled, mut locked, mut in_step, mut items) = (true, false, true, Vec::new());
    json.object(|json, key| {
        match key {
            "id" => known = Some(TrackId(id(json)?)),
            "name" => {
                said_name = true;
                its_name = name(json)?;
            }
            "kind" => {
                kind = match json.string()?.as_str() {
                    "pictures" => Some(Kind::Pictures),
                    "sound" => Some(Kind::Sound),
                    _ => return json.wrong("a track is of pictures or of sound"),
                }
            }
            "enabled" => enabled = json.flag()?,
            "locked" => locked = json.flag()?,
            "in_step" => in_step = json.flag()?,
            "items" => items = json.list(limits::ITEMS, item)?,
            _ => return json.unknown(),
        }
        Ok(())
    })?;
    let id = needed(json, known, "a track has no id")?;
    let kind = needed(json, kind, "a track does not say what it holds")?;
    // Made into runs: tidied into a list of their own, then each run's items copied beside their ids and links.
    if !items.is_empty() {
        json.block(items.len().saturating_mul(2 * size_of::<Item>() + 3 * size_of::<u64>()))?;
    }
    json.charge(Items::cost(items.len()))?;
    if !said_name {
        json.name(0)?;
    }
    let items = held(Items::new(items))?;
    Ok(Arc::new(Track { id, name: its_name, kind, enabled, locked, in_step, items }))
}

fn item(json: &mut Json<'_>) -> Result<Item, ReadError> {
    let (mut gap, mut known, mut source, mut start, mut speed) = (None, None, None, None, None);
    let mut clip = Clip::new(Source::Media(MediaId(0)), RationalTime::ZERO, 0);
    let (mut said, mut kept) = (0, [false; 3]);
    json.object(|json, key| {
        said += 1;
        match key {
            "gap" => gap = Some(json.whole()?),
            "id" => known = Some(ClipId(id(json)?)),
            "name" => (clip.name, kept[0]) = (name(json)?, true),
            "media" | "sequence" if source.is_some() => return json.wrong("a clip shows two things"),
            "media" => source = Some(Source::Media(MediaId(id(json)?))),
            "sequence" => source = Some(Source::Sequence(SequenceId(id(json)?))),
            "start" => start = Some(fraction(json)?),
            "head" => clip.head = json.whole()?,
            "length" => clip.length = json.whole()?,
            "speed" | "ramp" if speed.is_some() => return json.wrong("a clip has two speeds"),
            "speed" => {
                let (num, den) = fraction(json)?;
                speed = Some(Speed::Constant(Rate::new(num, den)));
            }
            "ramp" => {
                let keys = json.list(limits::RAMP_KEYS, speed_key)?;
                // Copied into the ramp, beside what it has run through at each and the side a freeze in each shows.
                for bytes in Ramp::blocks(keys.len()) {
                    json.block(bytes + SHARED)?;
                }
                speed = Some(Speed::Ramp(held(Ramp::new(&keys))?));
            }
            "enabled" => clip.enabled = json.flag()?,
            "link" => clip.link = Some(LinkId(id(json)?)),
            "opens" => clip.opens = Some(transition(json)?),
            "closes" => clip.closes = Some(transition(json)?),
            "markers" => (clip.markers, kept[1]) = (markers(json)?, true),
            "effects" => {
                let effects = json.list(limits::EFFECTS, effect)?;
                json.block(effects.len().saturating_mul(size_of::<Effect>()) + SHARED)?;
                (clip.effects, kept[2]) = (effects.into(), true);
            }
            _ => return json.unknown(),
        }
        Ok(())
    })?;
    if let Some(ticks) = gap {
        return if said == 1 { Ok(Item::Gap(ticks)) } else { json.wrong("a gap says more than how long it is") };
    }
    // Kept shared, and its id and link held in the sets the timeline's checks make.
    omitted(json, &kept[..1], &kept[1..])?;
    json.keeps::<Clip>(SHARED)?;
    json.charge(CHECKED)?;
    clip.id = needed(json, known, "a clip has no id")?;
    clip.source = needed(json, source, "a clip shows nothing")?;
    let (value, rate) = needed(json, start, "a clip does not say where it starts in its source")?;
    clip.start = RationalTime::new(value, rate);
    clip.speed = speed.unwrap_or_default();
    Ok(clip.into())
}

fn speed_key(json: &mut Json<'_>) -> Result<SpeedKey, ReadError> {
    let mut key = SpeedKey { at: 0, speed: 0, straight: false };
    let mut said = false;
    json.object(|json, name| {
        match name {
            "at" => key.at = json.whole()?,
            "speed" => {
                said = true;
                let Ok(speed) = i32::try_from(json.whole()?) else { return json.wrong("a speed is too fast") };
                key.speed = speed;
            }
            "straight" => key.straight = json.flag()?,
            _ => return json.unknown(),
        }
        Ok(())
    })?;
    if said { Ok(key) } else { json.wrong("a speed of a ramp is not said") }
}

fn markers(json: &mut Json<'_>) -> Result<Arc<[Marker]>, ReadError> {
    let markers = json.list(limits::MARKERS, |json| {
        let mut marker = Marker::new(0, "");
        let mut said = [false; 3];
        json.object(|json, key| {
            match key {
                "id" => marker.id = MarkerId(id(json)?),
                "at" => marker.at = json.whole()?,
                "length" => marker.length = json.whole()?,
                "name" => (marker.name, said[0]) = (name(json)?, true),
                "note" => (marker.note, said[1]) = (name(json)?, true),
                "colour" => (marker.colour, said[2]) = (name(json)?, true),
                _ => return json.unknown(),
            }
            Ok(())
        })?;
        omitted(json, &said, &[])?;
        Ok(marker)
    })?;
    json.block(markers.len().saturating_mul(size_of::<Marker>()) + SHARED)?;
    Ok(markers.into())
}

fn transition(json: &mut Json<'_>) -> Result<Transition, ReadError> {
    let mut handle = None;
    let mut turn = Transition::new("", 0, 0);
    json.object(|json, key| {
        match key {
            "handle" => handle = Some(name(json)?),
            "before" => turn.before = json.whole()?,
            "after" => turn.after = json.whole()?,
            "settings" => {
                return json.object(|json, key| {
                    json.node::<Arc<str>, Setting>(turn.settings.len())?;
                    json.name(key.len())?;
                    turn.settings.insert(key.into(), setting(json)?);
                    Ok(())
                });
            }
            _ => return json.unknown(),
        }
        Ok(())
    })?;
    turn.handle = needed(json, handle, "a transition has no handle")?;
    held(turn.tidy())
}

fn effect(json: &mut Json<'_>) -> Result<Effect, ReadError> {
    let mut handle = None;
    let mut effect = Effect::new("");
    json.object(|json, key| {
        match key {
            "id" => effect.id = EffectId(id(json)?),
            "handle" => handle = Some(name(json)?),
            "enabled" => effect.enabled = json.flag()?,
            "params" => {
                return json.object(|json, key| {
                    json.node::<Arc<str>, Param>(effect.params.len())?;
                    json.name(key.len())?;
                    effect.params.insert(key.into(), param(json)?);
                    Ok(())
                });
            }
            _ => return json.unknown(),
        }
        Ok(())
    })?;
    effect.handle = needed(json, handle, "an effect has no handle")?;
    // In its one spelling as it is read, so that the timeline made of it need copy nothing to spell it.
    held(effect.tidy())
}

/// A setting, or the keys of one.
fn param(json: &mut Json<'_>) -> Result<Param, ReadError> {
    let mut param = None;
    json.object(|json, key| {
        if param.is_some() {
            return json.wrong("a setting is of two kinds");
        }
        param = Some(if key == "keys" {
            let keys = json.list(limits::KEYS, setting_key)?;
            // Checked into a list of their own, and that kept shared.
            json.block(keys.len().saturating_mul(size_of::<Key>()))?;
            json.block(keys.len().saturating_mul(size_of::<Key>()) + SHARED)?;
            Param::Keyed(held(Keys::new(&keys))?)
        } else {
            Param::Fixed(value(json, key)?)
        });
        Ok(())
    })?;
    needed(json, param, "a setting says nothing")
}

fn setting_key(json: &mut Json<'_>) -> Result<Key, ReadError> {
    let (mut at, mut value, mut leaves) = (None, None, None);
    json.object(|json, key| {
        match key {
            "at" => at = Some(json.whole()?),
            "value" => value = Some(setting(json)?),
            "leaves" if json.begins_list() => {
                let Ok(handles) = <[f64; 4]>::try_from(json.list(4, Json::number)?) else {
                    return json.wrong("a curve has two handles, of two numbers each");
                };
                leaves = Some(Leaves::Curve(handles));
            }
            "leaves" => {
                leaves = match json.string()?.as_str() {
                    "held" => Some(Leaves::Held),
                    "straight" => Some(Leaves::Straight),
                    _ => return json.wrong("a key is left held, straight or along a curve"),
                }
            }
            _ => return json.unknown(),
        }
        Ok(())
    })?;
    Ok(Key {
        at: needed(json, at, "a key has no place")?,
        value: needed(json, value, "a key has no value")?,
        leaves: needed(json, leaves, "a key does not say how it is left")?,
    })
}

fn setting(json: &mut Json<'_>) -> Result<Setting, ReadError> {
    let mut setting = None;
    json.object(|json, key| {
        if setting.is_some() {
            return json.wrong("a setting is of two kinds");
        }
        setting = Some(value(json, key)?);
        Ok(())
    })?;
    needed(json, setting, "a setting says nothing")
}

/// A setting's value, its kind already read.
fn value(json: &mut Json<'_>, kind: &str) -> Result<Setting, ReadError> {
    Ok(match kind {
        "number" => Setting::Number(json.number()?),
        "colour" => {
            let Ok([r, g, b, a]) = <[f32; 4]>::try_from(json.list(4, Json::narrow)?) else {
                return json.wrong("a colour has four numbers");
            };
            Setting::Colour(Rgba::new(r, g, b, a))
        }
        "flag" => Setting::Flag(json.flag()?),
        "text" => Setting::Text(name(json)?),
        "curve" => {
            let points = json.list(Curve::MAX_POINTS, |json| {
                let Ok([x, y]) = <[f64; 2]>::try_from(json.list(2, Json::number)?) else {
                    return json.wrong("a point of a curve has two numbers");
                };
                Ok((x, y))
            })?;
            json.block(points.len().saturating_mul(size_of::<(f64, f64)>()) + SHARED)?;
            let Ok(curve) = Curve::new(&points) else {
                return json.wrong("a curve has from 2 to 256 points, each further on than the one before");
            };
            Setting::Curve(curve)
        }
        "time" => {
            let (value, rate) = fraction(json)?;
            Setting::Time(RationalTime::new(value, rate))
        }
        _ => return json.unknown(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAPS: &str = "{\"rocketfactory-timeline\":1,\"next\":9,\"media\":[],\"sequences\":[{\"id\":2,\"rate\":\"24/1\",\
                        \"samples\":48000,\"labels\":24,\"tracks\":[{\"id\":3,\"kind\":\"pictures\",\"items\":[";

    fn charged(text: &str) -> (Parts, u64) {
        parts(text.as_bytes(), &TimelineLimits::DEFAULT).unwrap_or_else(|why| panic!("{why}"))
    }

    /// A ramp is charged the room its list of speeds grew into, and each of the three blocks the ramp keeps, to the byte:
    /// what is kept beyond the same clip at a constant speed.
    #[test]
    fn a_ramp_is_charged_each_block_it_keeps() {
        let clip = |speed: &str| {
            let clip = format!("{{\"id\":10,\"sequence\":2,\"start\":\"0/1\",\"length\":2000,{speed}}}");
            charged(&format!("{GAPS}{clip}]}}]}}]}}").replace("\"next\":9", "\"next\":2000")).1
        };
        let keys: Vec<String> = (0..5).map(|i| format!("{{\"at\":{},\"speed\":1000}}", 10 * i)).collect();
        let ramp = clip(&format!("\"ramp\":[{}]", keys.join(",")));
        let constant = clip("\"speed\":\"1/1\"");
        let grown = [4, 8].map(|room| room * size_of::<SpeedKey>() + BLOCK);
        let kept = Ramp::blocks(5).map(|bytes| bytes + SHARED + BLOCK);
        assert_eq!(Ramp::blocks(5), [5 * size_of::<SpeedKey>(), 5 * 16, 5]);
        assert_eq!(ramp - constant, (grown.iter().sum::<usize>() + kept.iter().sum::<usize>()) as u64);
    }

    /// A track's items are charged again as they are made into runs: tidied, then copied beside their ids and links.
    #[test]
    fn a_tracks_runs_are_charged() {
        let gaps = vec!["{\"gap\":2000}"; 1_000].join(",");
        let (_, kept) = charged(&format!("{GAPS}{gaps}]}}]}}]}}"));
        assert!(kept >= 1_000 * (2 * size_of::<Item>() + 3 * size_of::<u64>()) as u64, "{kept}");
    }

    /// A clip is charged its size, its shared pointer's counts, and its part of the sets the timeline's checks make.
    #[test]
    fn a_clip_is_charged() {
        let clip = |n| format!("{{\"id\":{n},\"sequence\":2,\"start\":\"0/1\",\"length\":2000}}");
        let clips: Vec<String> = (10..1_010).map(clip).collect();
        let (_, kept) = charged(&format!("{GAPS}{}]}}]}}]}}", clips.join(",")).replace("\"next\":9", "\"next\":2000"));
        let items = 1_000 * (2 * size_of::<Item>() + 3 * size_of::<u64>() + 2 * size_of::<Item>()) as u64;
        assert!(kept >= items + 1_000 * (size_of::<Clip>() + SHARED + CHECKED) as u64, "{kept}");
    }

    /// A track's items are charged by the run as well as by the item: the step in what is charged from one more clip
    /// is larger where it starts a run of 128. At 385 clips one does, and the list's own room does not grow there, as it
    /// does at 129, which would hide a run left uncharged.
    #[test]
    fn a_tracks_runs_are_charged_each_as_it_is_started() {
        let kept = |n: usize| {
            let clip = |n| format!("{{\"id\":{n},\"sequence\":2,\"start\":\"0/1\",\"length\":2000}}");
            let clips: Vec<String> = (10..10 + n).map(clip).collect();
            charged(&format!("{GAPS}{}]}}]}}]}}", clips.join(",")).replace("\"next\":9", "\"next\":2000")).1
        };
        let (before, at, after) = (kept(384) - kept(383), kept(385) - kept(384), kept(386) - kept(385));
        assert_eq!(before, after);
        assert!(at >= before + (Items::cost(385) - Items::cost(384)) as u64, "{before} {at}");
        assert!(Items::cost(385) > Items::cost(384));
    }

    /// A track is charged itself, the blocks of its name and of its list of runs, and its place in the checks' set, an
    /// empty name too: one more empty track costs all of that.
    #[test]
    fn a_track_is_charged_its_own_blocks_and_its_name() {
        let kept = |n: usize| {
            let tracks: Vec<String> = (0..n).map(|t| format!("{{\"id\":{},\"kind\":\"pictures\"}}", 3 + t)).collect();
            let text = GAPS.replace("{\"id\":3,\"kind\":\"pictures\",\"items\":[", "");
            charged(&format!("{text}{}]}}]}}", tracks.join(","))).1
        };
        let name = 2 * size_of::<usize>() + BLOCK;
        let one = (size_of::<Track>() + SHARED + BLOCK + TRACKED + name + Items::cost(0)) as u64;
        assert_eq!(kept(2) - kept(1), one);
    }

    /// A curve of two points is charged exactly its blocks: the list of its points as it grows, each point's list of two
    /// numbers, and the curve's own copy of them, each with its rounding.
    /// A text or a list a file leaves out is kept as an empty one, and costs what an empty one said does: the media's two
    /// names, a sequence's name and markers, a clip's name, markers and effects, a marker's three texts.
    #[test]
    fn what_is_left_out_costs_what_is_said_empty() {
        let media = |more: &str| {
            let text = GAPS.replace("\"media\":[]", &format!("\"media\":[{{\"id\":1{more}}}]"));
            charged(&format!("{text}]}}]}}]}}")).1
        };
        assert_eq!(media(""), media(",\"name\":\"\",\"target\":\"\""));
        let sequence =
            |more: &str| charged(&format!("{}]}}]}}]}}", GAPS.replace("{\"id\":2,", &format!("{{\"id\":2{more},")))).1;
        assert_eq!(sequence(""), sequence(",\"name\":\"\",\"markers\":[]"));
        let clip = |more: &str| {
            let clip = format!("{{\"id\":4,\"sequence\":2,\"start\":\"0/1\",\"length\":2000{more}}}");
            charged(&format!("{GAPS}{clip}]}}]}}]}}")).1
        };
        assert_eq!(clip(""), clip(",\"name\":\"\",\"markers\":[],\"effects\":[]"));
        let marker = |more: &str| {
            let marked = GAPS.replace("{\"id\":2,", &format!("{{\"id\":2,\"markers\":[{{\"id\":5{more}}}],"));
            charged(&format!("{marked}]}}]}}]}}")).1
        };
        assert_eq!(marker(""), marker(",\"name\":\"\",\"note\":\"\",\"colour\":\"\""));
    }

    #[test]
    fn a_curve_is_charged_its_blocks() {
        let kept = |setting: &str| {
            let clip = format!(
                "{{\"id\":4,\"sequence\":2,\"start\":\"0/1\",\"length\":2000,\"effects\":[{{\"id\":5,\"handle\":\"x\",\
                 \"params\":{{\"a\":{setting}}}}}]}}"
            );
            charged(&format!("{GAPS}{clip}]}}]}}]}}")).1
        };
        let point = size_of::<(f64, f64)>();
        let curve = (4 * point + BLOCK) + 2 * (2 * size_of::<f64>() + BLOCK) + (2 * point + SHARED + BLOCK);
        assert_eq!(kept("{\"curve\":[[0,0],[1,1]]}") - kept("{\"flag\":true}"), curve as u64);
    }

    /// A setting is in its one spelling as it is read, so the timeline made of it need copy nothing to spell it.
    #[test]
    fn an_effect_is_spelled_as_it_is_read() {
        let clip = "{\"id\":4,\"sequence\":2,\"start\":\"0/1\",\"length\":2000,\"effects\":[{\"id\":5,\"handle\":\"x\",\
                    \"params\":{\"a\":{\"number\":-0.0}}}]}";
        let (parts, _) = charged(&format!("{GAPS}{clip}]}}]}}]}}"));
        let items = &parts.sequences[0].tracks[0].items;
        let clip = items.iter().find_map(|(_, it)| it.clip()).expect("the clip");
        let Param::Fixed(Setting::Number(it)) = clip.effects[0].params["a"] else { panic!("a number") };
        assert_eq!(it.to_bits(), 0.0f64.to_bits());
    }
}
