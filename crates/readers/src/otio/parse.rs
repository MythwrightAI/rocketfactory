//! The objects of a file in OpenTimelineIO's shape, read as they come: each one a [`Thing`] with what any kind of one
//! says that is read here. The rest is passed over, held to JSON's form, and noted where it is other tools' metadata.

use rocketfactory_timeline::limits;

use super::DEEP;
use crate::ReadError;
use crate::json::Json;

/// A time as the schema says one: a value at a rate.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Time {
    pub(super) value: f64,
    pub(super) rate: f64,
}

/// A start and a length.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Range {
    pub(super) start: Time,
    pub(super) duration: Time,
}

/// What the timeline crate writes beside the schema, for itself.
#[derive(Debug, Default)]
pub(super) struct Meta {
    pub(super) rate: Option<String>,
    pub(super) samples: Option<i64>,
    pub(super) labels: Option<i64>,
    pub(super) drop: bool,
    pub(super) rates: Vec<String>,
    pub(super) sequence: Option<String>,
    /// A reference's first frame, at its rate.
    pub(super) first: Option<i64>,
    /// Which media a reference shows, as the timeline that wrote it numbered them.
    pub(super) media: Option<i64>,
}

/// Any object of the schema, with what each kind of one says that is read here; the rest is passed over.
#[derive(Debug, Default)]
pub(super) struct Thing {
    pub(super) schema: String,
    pub(super) name: String,
    pub(super) kind: String,
    pub(super) enabled: Option<bool>,
    pub(super) source_range: Option<Range>,
    pub(super) available_range: Option<Range>,
    pub(super) global_start_time: Option<Time>,
    pub(super) target: String,
    pub(super) references: Vec<(String, Thing)>,
    pub(super) reference: Option<Box<Thing>>,
    pub(super) active: String,
    pub(super) effects: Vec<Thing>,
    pub(super) effect_name: String,
    pub(super) time_scalar: Option<f64>,
    pub(super) markers: Vec<Thing>,
    pub(super) marked_range: Option<Range>,
    pub(super) color: String,
    pub(super) comment: String,
    pub(super) children: Vec<Thing>,
    pub(super) tracks: Option<Box<Thing>>,
    pub(super) in_offset: Option<Time>,
    pub(super) out_offset: Option<Time>,
    pub(super) transition_type: String,
    pub(super) meta: Meta,
    /// Whether it, or anything within it, has metadata of other tools, which is passed over.
    pub(super) foreign: bool,
}

/// A text, or a null, which is an empty one; an empty text is no block.
pub(super) fn text(json: &mut Json<'_>) -> Result<String, ReadError> {
    if json.null() {
        return Ok(String::new());
    }
    let text = json.string()?;
    if !text.is_empty() {
        json.block(text.len())?;
    }
    Ok(text)
}

pub(super) fn thing(json: &mut Json<'_>, depth: usize) -> Result<Thing, ReadError> {
    if depth > DEEP {
        return json.wrong("things are within each other deeper than there may be");
    }
    json.keeps::<Thing>(0)?;
    let mut it = Thing::default();
    let deeper = depth + 1;
    json.object(|json, key| {
        match key {
            "OTIO_SCHEMA" => it.schema = text(json)?,
            "name" => it.name = text(json)?,
            "kind" => it.kind = text(json)?,
            "enabled" => it.enabled = Some(json.flag()?),
            "source_range" => it.source_range = range_or_none(json)?,
            "available_range" => it.available_range = range_or_none(json)?,
            "marked_range" => it.marked_range = range_or_none(json)?,
            "global_start_time" => it.global_start_time = if json.null() { None } else { Some(time(json)?) },
            "in_offset" => it.in_offset = Some(time(json)?),
            "out_offset" => it.out_offset = Some(time(json)?),
            "target_url" => it.target = text(json)?,
            "media_references" => {
                return json.object(|json, key| {
                    json.block(key.len())?;
                    // The room the list of references grows into, as any list's is charged.
                    if it.references.len() == it.references.capacity() {
                        let room = (2 * it.references.capacity()).max(4);
                        json.block(room * size_of::<(String, Thing)>())?;
                        it.references.try_reserve_exact(room - it.references.len())?;
                    }
                    let reference = thing(json, deeper)?;
                    it.references.push((crate::error::copied(key)?, reference));
                    Ok(())
                });
            }
            "media_reference" => {
                it.reference = if json.null() { None } else { Some(Box::new(thing(json, deeper)?)) };
            }
            "active_media_reference_key" => it.active = text(json)?,
            "effects" => it.effects = json.list(limits::EFFECTS + 2, |json| thing(json, deeper))?,
            "effect_name" => it.effect_name = text(json)?,
            "time_scalar" => it.time_scalar = Some(json.number()?),
            "markers" => it.markers = json.list(limits::MARKERS, |json| thing(json, deeper))?,
            "color" => it.color = text(json)?,
            "comment" => it.comment = text(json)?,
            "children" => it.children = json.list(2 * limits::ITEMS, |json| thing(json, deeper))?,
            "tracks" => it.tracks = Some(Box::new(thing(json, deeper)?)),
            "transition_type" => it.transition_type = text(json)?,
            "metadata" if json.null() => {}
            "metadata" => {
                return json.object(|json, key| {
                    if key == "rocketfactory" {
                        meta(json, &mut it.meta)
                    } else {
                        it.foreign = true;
                        json.skip()
                    }
                });
            }
            _ => return json.skip(),
        }
        Ok(())
    })?;
    let within = it.children.iter().chain(&it.effects).chain(&it.markers).chain(it.references.iter().map(|it| &it.1));
    let within = within.chain(it.reference.as_deref()).chain(it.tracks.as_deref());
    it.foreign = it.foreign || within.clone().any(|it| it.foreign);
    Ok(it)
}

fn meta(json: &mut Json<'_>, meta: &mut Meta) -> Result<(), ReadError> {
    json.object(|json, key| {
        match key {
            "rate" => meta.rate = Some(text(json)?),
            "samples" => meta.samples = Some(json.whole()?),
            "labels" => meta.labels = Some(json.whole()?),
            "drop" => meta.drop = json.flag()?,
            "rates" => meta.rates = json.list(limits::MEDIA + limits::SEQUENCES, text)?,
            "sequence" => meta.sequence = Some(text(json)?),
            "first" => meta.first = Some(json.whole()?),
            "media" => meta.media = Some(json.whole()?),
            _ => return json.skip(),
        }
        Ok(())
    })
}

fn time(json: &mut Json<'_>) -> Result<Time, ReadError> {
    let (mut value, mut rate) = (None, None);
    json.object(|json, key| {
        match key {
            "value" => value = Some(json.number()?),
            "rate" => rate = Some(json.number()?),
            _ => return json.skip(),
        }
        Ok(())
    })?;
    match (value, rate) {
        (Some(value), Some(rate)) => Ok(Time { value, rate }),
        _ => json.wrong("a time has no value or no rate"),
    }
}

fn range_or_none(json: &mut Json<'_>) -> Result<Option<Range>, ReadError> {
    if json.null() {
        return Ok(None);
    }
    let (mut start, mut duration) = (None, None);
    json.object(|json, key| {
        match key {
            "start_time" => start = Some(time(json)?),
            "duration" => duration = Some(time(json)?),
            _ => return json.skip(),
        }
        Ok(())
    })?;
    match (start, duration) {
        (Some(start), Some(duration)) => Ok(Some(Range { start, duration })),
        _ => json.wrong("a range has no start or no duration"),
    }
}
