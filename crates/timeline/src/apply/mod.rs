//! How each edit is made. A timeline here is a copy its caller drops where an edit is refused, so nothing is put back.

use std::sync::Arc;

use crate::media::check_text;
use crate::{
    ClipId, Edit, Effect, EffectId, Item, LinkId, Marker, MarkerId, On, Said, Sequence, Timeline, TimelineError, Track,
    TrackChange, marker,
};

mod cuts;
mod shift;
mod work;

use work::Work;

type Done = Result<(), TimelineError>;

impl Timeline {
    /// Makes `edit`, adding to `said`.
    pub(crate) fn apply(&mut self, edit: &Edit, said: &mut Said) -> Done {
        match edit {
            Edit::AddMedia(media) => said.media.push(self.add_media(media.clone())?),
            Edit::AddSequence { name, clock } => said.sequences.push(self.add_sequence(name, *clock)?),
            Edit::AddTrack { sequence, kind, name } => said.tracks.push(self.add_track(*sequence, *kind, name)?),
            Edit::SetClock { sequence, clock } => {
                let (timeline, reclocked) = self.with_clock(*sequence, *clock)?;
                *self = timeline;
                said.gone.extend(reclocked.gone.iter().copied());
                said.transitions.extend(reclocked.transitions.iter().copied());
                said.reclocked.push((*sequence, reclocked));
            }
            Edit::RemoveTrack { sequence, track } => {
                let mut work = Work::on(self, *sequence, said)?;
                let place = work.track(*track)?;
                work.unlocked(place)?;
                let track = work.sequence.tracks.remove(place);
                work.said.gone.extend(track.items.iter().filter_map(|(_, item)| Some(item.clip()?.id)));
                return work.finish();
            }
            Edit::SetTrack { sequence, track, to } => {
                let mut work = Work::on(self, *sequence, said)?;
                let place = work.track(*track)?;
                let track = Arc::make_mut(&mut work.sequence.tracks[place]);
                match to {
                    TrackChange::Name(name) => {
                        check_text(name)?;
                        track.name = Arc::clone(name);
                    }
                    TrackChange::Enabled(on) => track.enabled = *on,
                    TrackChange::Locked(on) => track.locked = *on,
                    TrackChange::InStep(on) => track.in_step = *on,
                }
                return work.finish();
            }
            Edit::Overwrite { sequence, at, clips } => {
                let mut work = Work::on(self, *sequence, said)?.yielding();
                work.lay(*at, clips)?;
                return work.finish();
            }
            Edit::Insert { sequence, at, clips } => {
                let mut work = Work::on(self, *sequence, said)?.yielding();
                work.insert(*at, clips)?;
                return work.finish();
            }
            Edit::Lift { sequence, from, to, tracks } => {
                let mut work = Work::on(self, *sequence, said)?.yielding();
                for track in tracks {
                    let place = work.track(*track)?;
                    work.replace(place, (*from, *to), vec![Item::Gap(to.saturating_sub(*from))])?;
                }
                work.relink()?;
                return work.finish();
            }
            Edit::Extract { sequence, from, to } => {
                let mut work = Work::on(self, *sequence, said)?.yielding();
                work.extract(*from, *to)?;
                return work.finish();
            }
            Edit::Link { clips } => return self.link(clips, said),
            Edit::Name { clip, name } => {
                let (mut work, _) = Work::to(self, *clip, true, said)?;
                return work.change(*clip, |clip| clip.name = Arc::clone(name)).and_then(|()| work.finish());
            }
            Edit::Enable { clip, on, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                for member in members {
                    work.change(member.id, |clip| clip.enabled = *on)?;
                }
                return work.finish();
            }
            Edit::Remove { clip, close, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                return work.remove(&members, *close).and_then(|()| work.finish());
            }
            Edit::Trim { clip, edge, by, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                return members.iter().try_for_each(|it| work.trim(it, *edge, *by)).and_then(|()| work.finish());
            }
            Edit::Ripple { clip, edge, by, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                return work.ripple(&members, *edge, *by, *alone).and_then(|()| work.finish());
            }
            Edit::Roll { clip, edge, by, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                let mut each = members.iter().enumerate();
                return each.try_for_each(|(n, it)| work.roll(it, *edge, *by, n > 0)).and_then(|()| work.finish());
            }
            Edit::Slide { clip, by, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                return members.iter().try_for_each(|it| work.slide(it, *by)).and_then(|()| work.finish());
            }
            Edit::Slip { clip, by, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                return members.iter().try_for_each(|it| work.slip(it, *by)).and_then(|()| work.finish());
            }
            Edit::Move { clip, to, by, alone } => {
                let (work, members) = Work::to(self, *clip, *alone, said)?;
                return work.yielding().travel(&members, *clip, *to, *by);
            }
            Edit::SetSpeed { clip, speed, stretch, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                return work.speed(&members, speed, *stretch, *alone).and_then(|()| work.finish());
            }
            Edit::SetTransition { clip, edge, to } => {
                let (mut work, members) = Work::to(self, *clip, true, said)?;
                return work.transition(&members[0], *edge, to.as_ref()).and_then(|()| work.finish());
            }
            Edit::SetEffect { clip, effect, place } => {
                let mut effect = effect.clone().tidy()?;
                if effect.id == EffectId(0) {
                    effect.id = EffectId(self.id()?);
                    said.effects.push(effect.id);
                }
                self.known(effect.id.0)?;
                return self.effects(*clip, said, |effects| {
                    let was = effects.iter().position(|it| it.id == effect.id);
                    if let Some(was) = was {
                        effects.remove(was);
                    }
                    let place = place.or(was).unwrap_or(effects.len()).min(effects.len());
                    effects.insert(place, effect);
                    Ok(())
                });
            }
            Edit::RemoveEffect { clip, effect } => {
                return self.effects(*clip, said, |effects| {
                    let place = effects.iter().position(|it| it.id == *effect);
                    effects.remove(place.ok_or(TimelineError::NoSuchEffect(*effect))?);
                    Ok(())
                });
            }
            Edit::SetKey { clip, effect, name, key } => {
                return self.effect(*clip, *effect, said, |effect| effect.key(name, key.clone()));
            }
            Edit::RemoveKey { clip, effect, name, at } => {
                return self.effect(*clip, *effect, said, |effect| effect.unkey(name, *at));
            }
            Edit::SetMarker { on, marker } => {
                let mut marker = marker.clone();
                if marker.id == MarkerId(0) {
                    marker.id = MarkerId(self.id()?);
                    said.markers.push(marker.id);
                }
                self.known(marker.id.0)?;
                return self.mark(*on, said, |markers| {
                    markers.retain(|it| it.id != marker.id);
                    markers.push(marker);
                    Ok(())
                });
            }
            Edit::RemoveMarker { on, marker } => {
                return self.mark(*on, said, |markers| {
                    let place = markers.iter().position(|it| it.id == *marker);
                    markers.remove(place.ok_or(TimelineError::NoSuchMarker(*marker))?);
                    Ok(())
                });
            }
            Edit::Split { clip, at, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                return work.split(&members, *clip, *at).and_then(|()| work.finish());
            }
        }
        Ok(())
    }

    /// Where a clip is: its sequence, its track's place in it, and its own place on that.
    pub(crate) fn find(&self, id: ClipId) -> Option<(&Sequence, usize, usize)> {
        self.sequences().find_map(|sequence| {
            let found = |(place, track): (usize, &Arc<Track>)| Some((sequence, place, track.items.find(id)?));
            sequence.tracks.iter().enumerate().find_map(found)
        })
    }

    /// Changes a clip's effects.
    fn effects(&mut self, id: ClipId, said: &mut Said, change: impl FnOnce(&mut Vec<Effect>) -> Done) -> Done {
        let (mut work, members) = Work::to(self, id, true, said)?;
        let mut effects = members[0].clip.effects.to_vec();
        change(&mut effects)?;
        work.change(id, |clip| clip.effects = effects.into())?;
        work.finish()
    }

    /// Changes one effect of a clip.
    fn effect(
        &mut self,
        clip: ClipId,
        id: EffectId,
        said: &mut Said,
        change: impl FnOnce(&mut Effect) -> Done,
    ) -> Done {
        self.effects(clip, said, |effects| {
            change(effects.iter_mut().find(|it| it.id == id).ok_or(TimelineError::NoSuchEffect(id))?)
        })
    }

    /// Changes the markers of a sequence or of a clip.
    fn mark(&mut self, on: On, said: &mut Said, change: impl FnOnce(&mut Vec<Marker>) -> Done) -> Done {
        match on {
            On::Sequence(id) => {
                let mut work = Work::on(self, id, said)?;
                let mut markers = work.sequence.markers.to_vec();
                change(&mut markers)?;
                work.sequence.markers = marker::sorted(markers, true)?;
                work.finish()
            }
            On::Clip(id) => {
                let (mut work, members) = Work::to(self, id, true, said)?;
                let mut markers = members[0].clip.markers.to_vec();
                change(&mut markers)?;
                let markers = marker::sorted(markers, false)?;
                work.change(id, |clip| clip.markers = markers)?;
                work.finish()
            }
        }
    }

    fn link(&mut self, clips: &[ClipId], said: &mut Said) -> Done {
        let Some(first) = clips.first() else { return Ok(()) };
        let link = if clips.len() > 1 { Some(LinkId(self.id()?)) } else { None };
        let (mut work, _) = Work::to(self, *first, true, said)?;
        let mut tracks: Vec<usize> = Vec::new();
        for &clip in clips {
            let (track, _) = work.find(clip).ok_or(TimelineError::NoSuchClip(clip))?;
            if tracks.contains(&track) {
                return Err(TimelineError::LinkedOnOneTrack(work.sequence.tracks[track].id));
            }
            tracks.push(track);
            work.change(clip, |clip| clip.link = link)?;
        }
        work.finish()
    }
}
