//! A timeline written out as its own document, and made again from its parts.
//!
//! The document is JSON, exact, and there is one way to write one timeline: its keys in one order, what is as it would be
//! if it were not said left out, instants and rates as fractions in their lowest terms, and one line to each media,
//! track and item. So two timelines are equal where their documents are, an edit undone gives the same bytes, and what
//! an edit changed is the lines that differ. `rocketfactory-readers` reads it back; this crate reads no file.
//!
//! Its first bytes are always the same, which is what it is known by ([`rocketfactory_core::Format::Timeline`]).

use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::Arc;

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::Rate;

use crate::{
    Clip, Effect, Item, Kind, Leaves, Marker, Media, MediaId, Param, Sequence, Setting, Source, Speed, Timeline,
    TimelineError, Track, Transition,
};

/// What a timeline is made of, for one that comes from outside.
#[derive(Clone, Debug, Default)]
pub struct Parts {
    /// The next id to give, past every one there is.
    pub next: u64,
    /// Its media.
    pub media: Vec<(MediaId, Media)>,
    /// Its sequences, with their tracks and all on them.
    pub sequences: Vec<Sequence>,
}

impl Timeline {
    /// The timeline of these parts, held to everything a timeline must be ([`Timeline::check`]), each setting in its one
    /// spelling.
    ///
    /// # Errors
    ///
    /// What is wrong with the first thing that is.
    pub fn from_parts(parts: Parts) -> Result<Self, TimelineError> {
        let (media, sequences) = (parts.media.len(), parts.sequences.len());
        let timeline = Self::of(
            parts.media.into_iter().collect(),
            parts
                .sequences
                .into_iter()
                .map(|it| Ok((it.id, Arc::new(tidy(it)?))))
                .collect::<Result<_, TimelineError>>()?,
            parts.next,
        );
        if timeline.every_media().count() < media || timeline.sequences().count() < sequences {
            return Err(TimelineError::IdTwice);
        }
        timeline.check()?;
        Ok(timeline)
    }

    /// The timeline as its document.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = Out(String::new());
        out.raw("{\"rocketfactory-timeline\":1,\"next\":").whole(self.next()).raw(",\n\"media\":[");
        out.lines(self.every_media(), |out, (id, media)| out.media(id, media));
        out.raw("],\n\"sequences\":[");
        out.lines(self.sequences(), Out::sequence);
        out.raw("]}\n");
        out.0
    }
}

/// A sequence's settings in their one spelling; nothing else of one can be written two ways. Only a clip that is not
/// already is made again, and only the track it is on, so parts that come spelled, as a reader gives them, are taken as
/// they are and nothing is held twice.
fn tidy(mut sequence: Sequence) -> Result<Sequence, TimelineError> {
    let turns = |clip: &Clip| [&clip.opens, &clip.closes].into_iter().flatten().all(Transition::spelled);
    let spelled = |clip: &Clip| clip.effects.iter().all(Effect::spelled) && turns(clip);
    for track in &mut sequence.tracks {
        if track.items.iter().filter_map(|(_, item)| item.clip()).all(|clip| spelled(clip)) {
            continue;
        }
        let items = track.items.iter().map(|(_, item)| {
            let Item::Clip(clip) = item else { return Ok(item.clone()) };
            if spelled(clip) {
                return Ok(item.clone());
            }
            let effects = clip.effects.iter().cloned().map(Effect::tidy).collect::<Result<_, _>>()?;
            let turn = |it: &Option<Transition>| it.clone().map(Transition::tidy).transpose();
            let (opens, closes) = (turn(&clip.opens)?, turn(&clip.closes)?);
            Ok(Clip { effects, opens, closes, ..Clip::clone(clip) }.into())
        });
        let items = crate::Items::new(items.collect::<Result<Vec<_>, TimelineError>>()?)?;
        Arc::make_mut(track).items = items;
    }
    Ok(sequence)
}

pub(crate) struct Out(pub(crate) String);

impl Out {
    pub(crate) fn raw(&mut self, text: &str) -> &mut Self {
        self.0.push_str(text);
        self
    }

    pub(crate) fn whole(&mut self, value: impl std::fmt::Display) -> &mut Self {
        // A string takes whatever is written to it.
        let _ = write!(self.0, "{value}");
        self
    }

    /// Each thing on a line of its own.
    pub(crate) fn lines<T>(&mut self, all: impl Iterator<Item = T>, mut each: impl FnMut(&mut Self, T)) {
        for (n, it) in all.enumerate() {
            self.raw(if n == 0 { "\n" } else { ",\n" });
            each(self, it);
        }
    }

    /// Things beside each other.
    pub(crate) fn list<T>(
        &mut self,
        all: impl IntoIterator<Item = T>,
        mut each: impl FnMut(&mut Self, T),
    ) -> &mut Self {
        self.raw("[");
        for (n, it) in all.into_iter().enumerate() {
            if n > 0 {
                self.raw(",");
            }
            each(self, it);
        }
        self.raw("]")
    }

    pub(crate) fn text(&mut self, text: &str) -> &mut Self {
        self.0.push('"');
        for c in text.chars() {
            match c {
                '"' => self.0.push_str("\\\""),
                '\\' => self.0.push_str("\\\\"),
                '\n' => self.0.push_str("\\n"),
                '\r' => self.0.push_str("\\r"),
                '\t' => self.0.push_str("\\t"),
                c if c < ' ' => {
                    let _ = write!(self.0, "\\u{:04x}", u32::from(c));
                }
                c => self.0.push(c),
            }
        }
        self.0.push('"');
        self
    }

    fn named(&mut self, key: &str, text: &str) -> &mut Self {
        if text.is_empty() { self } else { self.raw(",\"").raw(key).raw("\":").text(text) }
    }

    fn counted(&mut self, key: &str, value: i64) -> &mut Self {
        if value == 0 { self } else { self.raw(",\"").raw(key).raw("\":").whole(value) }
    }

    fn said(&mut self, key: &str, value: bool, usual: bool) -> &mut Self {
        if value == usual { self } else { self.raw(",\"").raw(key).raw("\":").whole(value) }
    }

    fn instant(&mut self, time: RationalTime) -> &mut Self {
        let time = time.reduced();
        self.raw("\"").whole(time.value()).raw("/").whole(time.rate()).raw("\"")
    }

    /// A float with a point or an exponent in it, as short as reads back the same.
    pub(crate) fn float(&mut self, value: impl std::fmt::Debug) -> &mut Self {
        let _ = write!(self.0, "{value:?}");
        self
    }

    fn media(&mut self, id: MediaId, media: &Media) {
        self.raw("{\"id\":").whole(id.0).named("name", &media.name).named("target", &media.target);
        if let Some(it) = media.pictures {
            self.raw(",\"pictures\":{\"rate\":\"").whole(it.rate.num()).raw("/").whole(it.rate.den()).raw("\"");
            self.counted("count", it.count.unwrap_or(0)).raw("}");
        }
        if let Some(it) = media.sound {
            self.raw(",\"sound\":{\"rate\":").whole(it.rate).counted("count", it.count.unwrap_or(0)).raw("}");
        }
        self.counted("first", media.first).raw("}");
    }

    fn sequence(&mut self, it: &Sequence) {
        let rate = it.clock.rate();
        self.raw("{\"id\":").whole(it.id.0).named("name", &it.name);
        self.raw(",\"rate\":\"").whole(rate.num()).raw("/").whole(rate.den()).raw("\"");
        self.counted("samples", it.clock.samples()).counted("labels", it.timecode.second());
        self.said("drop", it.timecode.drops(), false).counted("first", it.first).markers(&it.markers);
        self.raw(",\"tracks\":[");
        self.lines(it.tracks.iter(), |out, track| out.track(track));
        self.raw("]}");
    }

    fn track(&mut self, it: &Track) {
        let kind = if it.kind == Kind::Pictures { "pictures" } else { "sound" };
        self.raw("{\"id\":").whole(it.id.0).named("name", &it.name).named("kind", kind);
        self.said("enabled", it.enabled, true).said("locked", it.locked, false).said("in_step", it.in_step, true);
        self.raw(",\"items\":[");
        self.lines(it.items.iter(), |out, (_, item)| match item {
            Item::Gap(ticks) => {
                out.raw("{\"gap\":").whole(ticks).raw("}");
            }
            Item::Clip(clip) => out.clip(clip),
        });
        self.raw("]}");
    }

    fn clip(&mut self, it: &Clip) {
        self.raw("{\"id\":").whole(it.id.0).named("name", &it.name);
        match it.source {
            Source::Media(id) => self.raw(",\"media\":").whole(id.0),
            Source::Sequence(id) => self.raw(",\"sequence\":").whole(id.0),
        };
        self.raw(",\"start\":").instant(it.start).counted("head", it.head).counted("length", it.length);
        match &it.speed {
            Speed::Constant(rate) if *rate == Rate::ONE => {}
            Speed::Constant(rate) => {
                self.raw(",\"speed\":\"").whole(rate.num()).raw("/").whole(rate.den()).raw("\"");
            }
            Speed::Ramp(ramp) => {
                self.raw(",\"ramp\":").list(ramp.keys(), |out, key| {
                    out.raw("{\"at\":").whole(key.at).raw(",\"speed\":").whole(key.speed);
                    out.said("straight", key.straight, false).raw("}");
                });
            }
        }
        self.said("enabled", it.enabled, true).counted("link", it.link.map_or(0, |link| link.0 as i64));
        for (key, turn) in [("opens", &it.opens), ("closes", &it.closes)] {
            let Some(turn) = turn else { continue };
            self.raw(",\"").raw(key).raw("\":{\"handle\":").text(&turn.handle);
            self.counted("before", turn.before).counted("after", turn.after);
            self.map("settings", &turn.settings, Self::setting).raw("}");
        }
        self.markers(&it.markers);
        if !it.effects.is_empty() {
            self.raw(",\"effects\":").list(it.effects.iter(), Self::effect);
        }
        self.raw("}");
    }

    fn markers(&mut self, markers: &[Marker]) -> &mut Self {
        if markers.is_empty() {
            return self;
        }
        self.raw(",\"markers\":").list(markers, |out, it| {
            out.raw("{\"id\":").whole(it.id.0).counted("at", it.at).counted("length", it.length);
            out.named("name", &it.name).named("note", &it.note).named("colour", &it.colour).raw("}");
        })
    }

    fn effect(&mut self, it: &Effect) {
        self.raw("{\"id\":").whole(it.id.0).raw(",\"handle\":").text(&it.handle).said("enabled", it.enabled, true);
        self.map("params", &it.params, |out, param| match param {
            Param::Fixed(setting) => out.setting(setting),
            Param::Keyed(keys) => {
                out.raw("{\"keys\":").list(keys.all(), |out, key| {
                    out.raw("{\"at\":").whole(key.at).raw(",\"value\":").setting(&key.value);
                    match key.leaves {
                        Leaves::Held => {
                            out.named("leaves", "held");
                        }
                        Leaves::Straight => {
                            out.named("leaves", "straight");
                        }
                        Leaves::Curve(handles) => {
                            out.raw(",\"leaves\":").list(handles, |out, it| {
                                out.float(it);
                            });
                        }
                    }
                    out.raw("}");
                });
                out.raw("}");
            }
        });
        self.raw("}");
    }

    fn map<T>(&mut self, key: &str, all: &BTreeMap<Arc<str>, T>, mut each: impl FnMut(&mut Self, &T)) -> &mut Self {
        if all.is_empty() {
            return self;
        }
        self.raw(",\"").raw(key).raw("\":{");
        for (n, (name, it)) in all.iter().enumerate() {
            if n > 0 {
                self.raw(",");
            }
            self.text(name).raw(":");
            each(self, it);
        }
        self.raw("}")
    }

    fn setting(&mut self, it: &Setting) {
        match it {
            Setting::Number(value) => {
                self.raw("{\"number\":").float(value);
            }
            Setting::Colour(it) => {
                self.raw("{\"colour\":").list(it.to_array(), |out, it| {
                    out.float(it);
                });
            }
            Setting::Flag(on) => {
                self.raw("{\"flag\":").whole(on);
            }
            Setting::Text(text) => {
                self.raw("{\"text\":").text(text);
            }
            Setting::Curve(curve) => {
                self.raw("{\"curve\":").list(curve.points(), |out, &(x, y)| {
                    out.list([x, y], |out, it| {
                        out.float(it);
                    });
                });
            }
            Setting::Time(time) => {
                self.raw("{\"time\":").instant(*time);
            }
        }
        self.raw("}");
    }
}
