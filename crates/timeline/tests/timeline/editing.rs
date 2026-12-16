//! Edits by hand: cuts where rates do not divide, linked sound, what is refused and the way out of it.

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::FrameRate;
use rocketfactory_timeline::{
    Clip, ClipId, Clock, Edge, Edit, History, Item, Kind, Media, MediaId, Ramp, Refused, Said, SequenceId, Source,
    Speed, SpeedKey, Tight, Timeline, TimelineError, TrackChange, TrackId,
};

use crate::laws::fair;
use crate::rows::Rows;
use crate::{NTSC, Noise, clips, clock, cut, film, one, speed};

const FILM: FrameRate = FrameRate::integer(24);

/// Pictures and sound of one film at 24, in a sequence at 29.97: three clips of 10 frames, each linked with its sound.
struct Linked {
    timeline: Timeline,
    clock: Clock,
    id: SequenceId,
    v: TrackId,
    a: TrackId,
    media: MediaId,
}

impl Linked {
    fn new() -> Self {
        let clock = clock(NTSC);
        let (mut timeline, id, v) = one(clock);
        let a = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
        let media = Media::of_pictures("film", FILM, Some(240)).with_sound(48_000, Some(480_000));
        let media = timeline.add_media(media).expect("media");
        let mut it = Self { timeline, clock, id, v, a, media };
        for n in 0..3 {
            let clip = cut(clock, media, FILM, 50 * n + 20, 10);
            let at = clock.frames(10 * n);
            let said = it.made(&[Edit::Overwrite { sequence: id, at, clips: vec![(v, clip.clone()), (a, clip)] }]);
            it.made(&[Edit::Link { clips: said.clips }]);
        }
        it
    }

    fn made(&mut self, edits: &[Edit]) -> Said {
        let (timeline, said) = self.timeline.edited(edits).expect("made");
        self.timeline = timeline;
        said
    }

    fn refused(&self, edits: &[Edit]) -> Refused {
        let refused = self.timeline.edited(edits).expect_err("made what must be refused");
        let sentence = refused.to_string();
        assert!(sentence.ends_with('.') && sentence.len() > 20, "{sentence}");
        refused
    }

    fn on(&self, track: TrackId) -> Vec<Clip> {
        clips(&self.timeline, self.id, track)
    }

    /// Each clip of a track as its start and its length, in frames.
    fn places(&self, track: TrackId) -> Vec<(i64, i64)> {
        let items = &self.timeline.sequence(self.id).and_then(|it| it.track(track)).expect("the track").items;
        let frame = self.clock.frame();
        let clips = items.iter().filter(|(_, item)| item.clip().is_some());
        clips.map(|(start, item)| (start / frame, item.length() / frame)).collect()
    }

    /// Every sound clip starts and ends exactly where the picture it is linked with does, and is as far in its source.
    fn in_sync(&self) {
        assert_eq!(self.places(self.v), self.places(self.a));
        for (v, a) in self.on(self.v).iter().zip(self.on(self.a)) {
            assert_eq!((v.link, v.start, v.head, v.length), (a.link, a.start, a.head, a.length));
            assert!(v.link.is_some());
        }
    }
}

fn ripple(clip: ClipId, edge: Edge, by: i64) -> Edit {
    Edit::Ripple { clip, edge, by, alone: false }
}

/// A frame at 29.97 is 1,601.6 samples, so no cut here falls on one; and sound and picture stay to the tick together.
#[test]
fn linked_sound_is_cut_where_its_picture_is() {
    let mut it = Linked::new();
    let frame = it.clock.frame();
    assert_ne!(frame % it.clock.sample(), 0);
    let [first, second, third] = [0, 1, 2].map(|n| it.on(it.v)[n].id);
    it.in_sync();
    it.made(&[ripple(first, Edge::End, 3 * frame)]);
    assert_eq!(it.places(it.v), [(0, 13), (13, 10), (23, 10)]);
    it.in_sync();
    it.made(&[ripple(second, Edge::Start, 4 * frame)]);
    assert_eq!(it.places(it.v), [(0, 13), (13, 6), (19, 10)]);
    it.in_sync();
    it.made(&[Edit::Roll { clip: second, edge: Edge::End, by: 2 * frame, alone: false }]);
    assert_eq!(it.places(it.v), [(0, 13), (13, 8), (21, 8)]);
    it.in_sync();
    it.made(&[Edit::Slide { clip: second, by: -5 * frame, alone: false }]);
    assert_eq!(it.places(it.v), [(0, 8), (8, 8), (16, 13)]);
    it.in_sync();
    it.made(&[Edit::Slip { clip: third, by: RationalTime::new(-1, 48_000), alone: false }]);
    it.in_sync();
    it.made(&[Edit::Trim { clip: second, edge: Edge::Start, by: frame, alone: false }]);
    assert_eq!(it.places(it.v), [(0, 8), (9, 7), (16, 13)]);
    it.in_sync();
    let said = it.made(&[Edit::Remove { clip: second, close: true, alone: false }]);
    assert_eq!(said.gone.len(), 2);
    assert_eq!(it.places(it.v), [(0, 8), (9, 13)]);
    it.in_sync();
}

/// Five hundred random edits of linked clips, each made to the pair: they are in sync after every one.
#[test]
fn linked_clips_stay_in_sync_through_any_edits() {
    let mut noise = Noise(107);
    let (mut it, mut made) = (Linked::new(), [0; 7]);
    for _ in 0..500 {
        let all = it.on(it.v);
        let places = it.places(it.v);
        let n = noise.below(all.len() as u64) as usize;
        let (clip, (start, length)) = (all[n].id, places[n]);
        let by = it.clock.frames(noise.within(-3, 3));
        let edge = if noise.below(2) == 0 { Edge::Start } else { Edge::End };
        let kind = noise.below(7) as usize;
        let edit = match kind {
            0 => ripple(clip, edge, by),
            1 => Edit::Trim { clip, edge, by, alone: false },
            2 => Edit::Roll { clip, edge, by, alone: false },
            3 => Edit::Slide { clip, by, alone: false },
            4 => Edit::Slip { clip, by: RationalTime::new(noise.within(-5, 5), 1_000), alone: false },
            5 => Edit::Split { clip, at: it.clock.frames(start + noise.within(0, length)), alone: false },
            _ if all.len() < 4 => continue,
            _ => Edit::Remove { clip, close: noise.below(2) == 0, alone: false },
        };
        match it.timeline.edited(std::slice::from_ref(&edit)) {
            Ok(_) => {
                it.made(&[edit]);
                made[kind] += 1;
                it.in_sync();
            }
            // The film has an end, which the sources of the other random runs have not.
            Err(refused) => {
                let past = matches!(refused.why, TimelineError::PastSource { .. });
                assert!(past || fair(&edit, &refused.why, &it.timeline), "{edit:?}: {refused}");
            }
        }
    }
    assert!(made.iter().all(|&count| count > 10), "{made:?}");
}

/// Split together, the later halves are linked with each other and no more with the first; nothing on screen changes.
#[test]
fn a_split_leaves_two_linked_pairs() {
    let mut it = Linked::new();
    let before = film(&it.timeline, it.id, 31);
    let second = it.on(it.v)[1].id;
    let said = it.made(&[Edit::Split { clip: second, at: it.clock.frames(14), alone: false }]);
    assert_eq!((said.clips.len(), said.gone.len()), (2, 0));
    assert_eq!(it.places(it.v), [(0, 10), (10, 4), (14, 6), (20, 10)]);
    it.in_sync();
    let links: Vec<_> = it.on(it.v).iter().map(|clip| clip.link).collect();
    assert!(links[1] != links[2] && links[2] != links[3]);
    assert_eq!(it.on(it.v)[1].id, second, "the first half is the clip it was");
    assert_eq!(film(&it.timeline, it.id, 31), before);
    // Alone, the half that is cut off is linked with nothing.
    let mut it = Linked::new();
    it.made(&[Edit::Split { clip: second, at: it.clock.frames(14), alone: true }]);
    assert_eq!(it.on(it.v)[2].link, None);
    assert_eq!(it.places(it.a), [(0, 10), (10, 10), (20, 10)]);
    for at in [10, 20, 9, 21, 0, 500].map(|n| it.clock.frames(n)) {
        let refused = it.refused(&[Edit::Split { clip: it.on(it.a)[1].id, at, alone: true }]);
        assert_eq!(refused.why, TimelineError::NotWithin(it.on(it.a)[1].id));
    }
}

/// An insert in the middle of a pair splits it on both tracks, and everything after is as late on each.
#[test]
fn an_insert_opens_every_track_in_step() {
    let mut it = Linked::new();
    let music = it.made(&[Edit::AddTrack { sequence: it.id, kind: Kind::Sound, name: "music".into() }]).tracks[0];
    let over = Clip::new(Source::Media(it.media), RationalTime::ZERO, it.clock.frames(30));
    it.made(&[
        Edit::SetTrack { sequence: it.id, track: music, to: TrackChange::InStep(false) },
        Edit::Overwrite { sequence: it.id, at: 0, clips: vec![(music, over)] },
    ]);
    let laid = vec![(it.v, cut(it.clock, it.media, FILM, 0, 5))];
    let said = it.made(&[Edit::Insert { sequence: it.id, at: it.clock.frames(12), clips: laid }]);
    assert_eq!(it.places(it.v), [(0, 10), (10, 2), (12, 5), (17, 8), (25, 10)]);
    assert_eq!(it.places(it.a), [(0, 10), (10, 2), (17, 8), (25, 10)], "sound has nothing over the insert");
    assert_eq!(it.places(music), [(0, 30)], "what is not kept in step is as it was");
    assert_eq!(said.clips.len(), 3, "the clip laid and two later halves");
    assert_eq!(it.on(it.v)[3].link, it.on(it.a)[2].link);
    assert_ne!(it.on(it.v)[3].link, it.on(it.v)[1].link);
    // Taken out again by its range, the timeline looks as it did.
    let (from, to) = (it.clock.frames(12), it.clock.frames(17));
    it.made(&[Edit::Extract { sequence: it.id, from, to }]);
    assert_eq!(film(&it.timeline, it.id, 31), film(&Linked::new().timeline, it.id, 31));
}

/// Sound alone put in by a length that is no whole number of frames: pictures open by the next whole one.
#[test]
fn pictures_open_by_whole_frames_for_sound_of_any_length() {
    let mut it = Linked::new();
    let voice = it.made(&[Edit::AddTrack { sequence: it.id, kind: Kind::Sound, name: "voice".into() }]).tracks[0];
    let said = Clip::new(Source::Media(it.media), RationalTime::ZERO, it.clock.frames(2) + 5);
    it.made(&[Edit::Insert { sequence: it.id, at: it.clock.frames(10), clips: vec![(voice, said)] }]);
    assert_eq!(it.places(it.v), [(0, 10), (13, 10), (23, 10)]);
    it.in_sync();
    // At a place no frame starts at it cannot be, while pictures there would be cut.
    let odd = Clip::new(Source::Media(it.media), RationalTime::ZERO, 5);
    let refused = it.refused(&[Edit::Insert { sequence: it.id, at: 5, clips: vec![(voice, odd)] }]);
    assert_eq!(refused.why, TimelineError::NotWhole { ticks: 5, each: it.clock.frame() });
}

/// The refusal of a ripple names the track, what room it has, what is in the way, and what would fall out of step; and
/// each of the ways out it gives is one.
#[test]
fn a_ripple_with_no_room_says_the_way_out() {
    let mut it = Linked::new();
    let clock = it.clock;
    let frames = |n| clock.frames(n);
    let (five, frame) = (frames(5), it.clock.frame());
    let titles = Edit::AddTrack { sequence: it.id, kind: Kind::Pictures, name: "titles".into() };
    let titles = it.made(&[titles]).tracks[0];
    let title = |n| (titles, cut(it.clock, it.media, FILM, 0, n));
    // One that ends two frames before the next begins, which begins with the second clip.
    let lay = |at, length| Edit::Overwrite { sequence: it.id, at, clips: vec![title(length)] };
    let edits = [lay(0, 8), lay(frames(10), 4), lay(frames(20), 4)];
    let said = it.made(&edits);
    let first = it.on(it.v)[0].id;
    let shorter = ripple(first, Edge::End, -five);
    let refused = it.refused(std::slice::from_ref(&shorter));
    let tight = Tight {
        track: titles,
        name: "titles".into(),
        room: 2 * frame,
        asked: five,
        in_the_way: Some(said.clips[0]),
        out_of_step: said.clips[1..].to_vec(),
    };
    assert_eq!(refused.why, TimelineError::NoRoom(vec![tight]));
    assert_eq!(
        refused.to_string(),
        format!(
            "There is no room for this: track \"titles\" has 16016 of the 40040 ticks it takes, {} being in the way.",
            said.clips[0]
        )
    );
    // The most that fits.
    let mut fits = Linked { timeline: it.timeline.clone(), ..it };
    fits.made(&[ripple(first, Edge::End, -2 * frame)]);
    assert_eq!(fits.places(titles), [(0, 8), (8, 4), (18, 4)]);
    // Not kept in step: those two are then five frames late against the rest.
    let mut out = Linked { timeline: it.timeline.clone(), ..fits };
    out.made(&[Edit::SetTrack { sequence: it.id, track: titles, to: TrackChange::InStep(false) }, shorter.clone()]);
    assert_eq!(out.places(titles), [(0, 8), (10, 4), (20, 4)]);
    assert_eq!(out.places(it.v), [(0, 5), (5, 10), (15, 10)]);
    // What is in the way, out of it.
    let mut clear = Linked { timeline: it.timeline.clone(), ..out };
    let trim = Edit::Trim { clip: said.clips[0], edge: Edge::End, by: -3 * frame, alone: false };
    clear.made(&[trim, shorter]);
    assert_eq!(clear.places(titles), [(0, 5), (5, 4), (15, 4)]);
}

/// A trim against a clip, a gap too short and the start of the sequence, each with the room there is.
#[test]
fn a_trim_is_refused_with_the_room_there_is() {
    let mut it = Linked::new();
    let frame = it.clock.frame();
    let ids: Vec<_> = it.on(it.v).iter().map(|clip| clip.id).collect();
    it.made(&[Edit::Trim { clip: ids[1], edge: Edge::Start, by: 3 * frame, alone: true }]);
    let room = |it: &Linked, clip, edge, by: i64| {
        let refused = it.refused(&[Edit::Trim { clip, edge, by: by * frame, alone: true }]);
        let TimelineError::NoRoom(tight) = refused.why else { panic!("{refused}") };
        assert_eq!((tight.len(), tight[0].asked, tight[0].out_of_step.len()), (1, (by * frame).abs(), 0));
        (tight[0].room / frame, tight[0].in_the_way)
    };
    assert_eq!(room(&it, ids[0], Edge::End, 4), (3, Some(ids[1])));
    assert_eq!(room(&it, ids[1], Edge::Start, -4), (3, Some(ids[0])));
    assert_eq!(room(&it, ids[1], Edge::End, 1), (0, Some(ids[2])));
    assert_eq!(room(&it, ids[0], Edge::Start, -1), (0, None));
    let short = it.refused(&[Edit::Trim { clip: ids[0], edge: Edge::End, by: -10 * frame, alone: true }]);
    assert_eq!(short.to_string(), format!("The {} is 80080 ticks long, so it cannot be 80080 ticks shorter.", ids[0]));
    for (clip, edge) in [(ids[0], Edge::Start), (ids[2], Edge::End)] {
        let refused = it.refused(&[Edit::Roll { clip, edge, by: 0, alone: true }]);
        assert_eq!(refused.why, TimelineError::NothingBeside(clip));
    }
    // A slide is refused where a side would have nothing left, and where a gap is too short.
    let slide = |by| Edit::Slide { clip: ids[1], by: by * frame, alone: true };
    assert_eq!(
        it.refused(&[slide(10)]).why,
        TimelineError::TooShort { clip: ids[2], length: 10 * frame, by: 10 * frame }
    );
    assert!(matches!(it.refused(&[slide(-4)]).why, TimelineError::NoRoom(_)));
    it.made(&[slide(-3)]);
    assert_eq!(it.places(it.v), [(0, 10), (10, 7), (17, 13)]);
}

/// Sound cut earlier than its picture: pairs whose sound starts and ends two frames before the picture does, the first
/// from the sequence's start. And a silent title over the first, on a track of its own.
struct Early {
    it: Linked,
    ids: [[ClipId; 2]; 3],
    titles: TrackId,
    title: ClipId,
}

impl Early {
    /// `gap` frames before the first picture.
    fn new(gap: i64) -> Self {
        let mut it = Linked::new();
        let (clock, media) = (it.clock, it.media);
        let tracks = vec![it.v, it.a];
        it.made(&[Edit::Lift { sequence: it.id, from: 0, to: clock.frames(100), tracks }]);
        let clip = |from, head, length| {
            cut(clock, media, NTSC, from, length).trimmed(clock.frames(head), clock.frames(length))
        };
        let mut laid = |track, at: i64, clip| {
            let clips = vec![(track, clip)];
            it.made(&[Edit::Overwrite { sequence: it.id, at: clock.frames(at), clips }]).clips[0]
        };
        let (v, a) = (TrackId(2), TrackId(3));
        let ids = [0, 1, 2].map(|n: i64| {
            let (at, first) = (gap + 10 * n, 30 * n + 10);
            // The first's sound starts with it, and ends two frames before.
            let (early, length) = if n == 0 { (0, 8) } else { (2, 10) };
            [laid(v, at, clip(first, 0, 10)), laid(a, at - early, clip(first, -early, length))]
        });
        for pair in ids {
            it.made(&[Edit::Link { clips: pair.to_vec() }]);
        }
        let titles = Edit::AddTrack { sequence: it.id, kind: Kind::Pictures, name: "titles".into() };
        let titles = it.made(&[titles]).tracks[0];
        let clips = vec![(titles, clip(0, 0, 5))];
        let title = it.made(&[Edit::Overwrite { sequence: it.id, at: clock.frames(gap), clips }]).clips[0];
        Self { it, ids, titles, title }
    }

    /// How many frames after its picture each linked sound is.
    fn apart(&self) -> Vec<i64> {
        let zero = |track| {
            let items = &self.it.timeline.sequence(self.it.id).and_then(|it| it.track(track)).expect("it").items;
            let zeros = items.iter().filter_map(|(start, item)| Some((item.clip()?.link?, start - item.clip()?.head)));
            zeros.collect::<std::collections::BTreeMap<_, _>>()
        };
        let (v, a) = (zero(self.it.v), zero(self.it.a));
        v.iter().filter_map(|(link, at)| Some((a.get(link)? - at) / self.it.clock.frame())).collect()
    }
}

/// The council's cases. A clip linked with one that moves goes with it, though it starts before the place; and where it
/// has no room to, the edit is refused and its track named.
#[test]
fn sound_cut_earlier_moves_with_its_picture() {
    let frames = |n| clock(NTSC).frames(n);
    let tight = Early::new(0);
    assert_eq!(tight.apart(), [0, 0, 0]);
    assert_eq!((tight.it.places(tight.it.v)[1].0, tight.it.places(tight.it.a)[1].0), (10, 8));
    // Closing up over the first pair would leave the second's sound where it is, ten frames out: there are eight to go.
    let close = |of: ClipId| Edit::Remove { clip: of, close: true, alone: false };
    for named in tight.ids[0] {
        let refused = tight.it.refused(&[close(named)]);
        let TimelineError::NoRoom(why) = refused.why else { panic!("{refused}") };
        assert_eq!((why.len(), why[0].track, why[0].room, why[0].asked), (1, tight.it.a, frames(8), frames(10)));
        assert_eq!(why[0].out_of_step, [tight.ids[1][1], tight.ids[2][1]]);
    }
    // With two frames before it there is the room, and all are as far apart as they were.
    let mut room = Early::new(2);
    room.it.made(&[close(room.ids[0][1])]);
    assert_eq!((room.apart(), room.it.places(room.it.v)[0].0, room.it.places(room.it.a)[0].0), (vec![0, 0], 2, 0));
    // A title longer by three, linked with nothing: at frame 5, and at frame 9, between the second's sound and picture.
    for by in [0, 4] {
        let mut later = Early::new(0);
        later.it.made(&[ripple(later.title, Edge::End, frames(by))]);
        let before = later.it.places(later.it.v);
        later.it.made(&[ripple(later.title, Edge::End, frames(3))]);
        assert_eq!(later.apart(), [0, 0, 0], "after {by}");
        assert_eq!(later.it.places(later.it.v)[1].0, before[1].0 + 3);
        assert_eq!(later.it.places(later.titles), [(0, 8 + by)]);
    }
}

/// What is pulled along pulls in turn: each sound is linked with the picture after the next, so one clip moved moves
/// them all; and where that comes round to what stands at or before the clip edited, the edit is refused by its name.
#[test]
fn what_is_pulled_pulls_in_turn() {
    let clock = clock(NTSC);
    let (mut timeline, id, v) = one(clock);
    let a = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
    let media = Media::of_pictures("m", NTSC, None).with_sound(48_000, None);
    let media = timeline.add_media(media).expect("media");
    let row = |n: i64| (0..n).map(|it| cut(clock, media, NTSC, 100 * it, 5).into()).collect::<Vec<Item>>();
    timeline.lay(id, v, row(8)).expect("laid");
    timeline.lay(id, a, [Item::Gap(clock.frames(2))].into_iter().chain(row(8))).expect("laid");
    let on = |timeline: &Timeline, track| clips(timeline, id, track).iter().map(|it| it.id).collect::<Vec<_>>();
    let (pictures, sounds) = (on(&timeline, v), on(&timeline, a));
    // The sound two before each picture is linked with it: 3 with 1, 4 with 2, and so on.
    let links: Vec<Edit> = (3..8).map(|n| Edit::Link { clips: vec![pictures[n], sounds[n - 2]] }).collect();
    let (linked, _) = timeline.edited(&links).expect("linked");
    let starts = |timeline: &Timeline, track| -> Vec<i64> {
        let items = &timeline.sequence(id).and_then(|it| it.track(track)).expect("it").items;
        items.iter().filter(|it| it.1.clip().is_some()).map(|it| it.0 / clock.frame()).collect()
    };
    // The last picture moves; its sound, 5, starts at 27 and goes along, and so 6 and 7.
    let longer = |clip| Edit::Ripple { clip, edge: Edge::End, by: clock.frames(1), alone: true };
    let (last, _) = linked.edited(&[longer(pictures[6])]).expect("made");
    assert_eq!((starts(&last, v)[7], starts(&last, a)), (36, vec![2, 7, 12, 17, 22, 28, 33, 38]));
    // Picture 4 and after: sound 2, at 12, goes, and all after it. Sound 1 stays, its picture 3 being the one edited.
    let (middle, _) = linked.edited(&[longer(pictures[3])]).expect("made");
    assert_eq!(starts(&middle, v), [0, 5, 10, 15, 21, 26, 31, 36]);
    assert_eq!(starts(&middle, a), [2, 7, 13, 18, 23, 28, 33, 38]);
    // A third track: the clip after sound 2, at 17, is linked with one at 9 there, so that goes too, and what follows it.
    let mut third = linked.clone();
    let b = third.add_track(id, Kind::Sound, "A2").expect("a track");
    third.lay(id, b, [Item::Gap(clock.frames(4))].into_iter().chain(row(8))).expect("laid");
    let others = on(&third, b);
    let turn = [Edit::Link { clips: vec![sounds[3], others[1]] }];
    let (third, _) = third.edited(&turn).expect("linked");
    let (turned, _) = third.edited(&[longer(pictures[3])]).expect("made");
    assert_eq!(starts(&turned, a), [2, 7, 13, 18, 23, 28, 33, 38]);
    assert_eq!(starts(&turned, b), [4, 10, 15, 20, 25, 30, 35, 40]);
    // And a sound linked with a picture before the one edited: it would have to go, and its picture cannot.
    let back = Edit::Link { clips: vec![pictures[1], sounds[6]] };
    let (round, _) = linked.edited(&[back]).expect("linked");
    let nothing = Edit::Ripple { clip: pictures[3], edge: Edge::End, by: 0, alone: true };
    assert_eq!(round.edited(&[nothing]).expect("nothing to move, so nothing held").0, round);
    let refused = round.edited(&[longer(pictures[3])]).expect_err("made what must be refused");
    assert_eq!(refused.why, TimelineError::HeldByLink { clip: pictures[1], track: v, with: sounds[6] });
    assert_eq!(
        refused.to_string(),
        format!(
            "This would move the {} and not the {} on the {v}, which is linked with it and cannot go along.",
            sounds[6], pictures[1]
        )
    );
}

/// Links that cross for a long way, each sound linked with a picture three before it or three after, so what is pulled
/// along goes back a step at a time to the first: as the oracle has it, which looks at every clip each time.
#[test]
fn links_that_cross_are_followed_to_the_end() {
    let clock = clock(NTSC);
    let (mut timeline, id, v) = one(clock);
    let [a, t] = ["A1", "titles"].map(|name| timeline.add_track(id, Kind::Sound, name).expect("a track"));
    let media = Media::of_pictures("m", NTSC, None).with_sound(48_000, None);
    let media = timeline.add_media(media).expect("media");
    let row = |n: i64| (0..n).map(|it| cut(clock, media, NTSC, 100 * it, 5).into()).collect::<Vec<Item>>();
    timeline.lay(id, v, row(90)).expect("laid");
    timeline.lay(id, a, [Item::Gap(clock.frames(2))].into_iter().chain(row(90))).expect("laid");
    timeline.lay(id, t, [cut(clock, media, NTSC, 0, 400).into()]).expect("laid");
    let on = |track| clips(&timeline, id, track).iter().map(|it| it.id).collect::<Vec<_>>();
    let (pictures, sounds, title) = (on(v), on(a), on(t)[0]);
    let links: Vec<Edit> = (3..84)
        .map(|n| if n % 2 == 0 { (n, n + 3) } else { (n, n - 3) })
        .map(|(v, a)| Edit::Link { clips: vec![pictures[v], sounds[a]] })
        .collect();
    let (linked, _) = timeline.edited(&links).expect("linked");
    for by in [1, 7] {
        let edit = Edit::Ripple { clip: title, edge: Edge::End, by: clock.frames(by), alone: true };
        let (moved, _) = linked.edited(std::slice::from_ref(&edit)).expect("made");
        let want = Rows::of_timeline(&linked, id).made(&edit, clock).expect("made");
        Rows::of_timeline(&moved, id).same(&want).expect("as the oracle has it");
        let items = &moved.sequence(id).and_then(|it| it.track(v)).expect("it").items;
        let first = items.iter().position(|(_, item)| item.clip().is_none());
        assert_eq!(first, Some(4), "pulled to the fourth, from the eightieth");
    }
}

/// A cut through a picture whose sound is on a locked track links the two anew, and changes nothing else there.
#[test]
fn a_cut_may_link_a_locked_clip_anew() {
    let mut it = Linked::new();
    it.made(&[Edit::SetTrack { sequence: it.id, track: it.a, to: TrackChange::Locked(true) }]);
    let (picture, sound) = (it.on(it.v)[1].clone(), it.on(it.a));
    it.made(&[Edit::Split { clip: picture.id, at: it.clock.frames(13), alone: true }]);
    // The sound starts before the cut, so it stays with the first half, and the later is linked with nothing.
    assert_eq!((it.on(it.v)[1].link, it.on(it.v)[2].link, it.on(it.a)), (picture.link, None, sound.clone()));
    // Laid over all but the end of the first half, the picture is cut again before where a later sound would start.
    let late = it.timeline.edited(&[
        Edit::SetTrack { sequence: it.id, track: it.a, to: TrackChange::Locked(false) },
        Edit::Trim { clip: sound[1].id, edge: Edge::Start, by: it.clock.frames(2), alone: true },
        Edit::SetTrack { sequence: it.id, track: it.a, to: TrackChange::Locked(true) },
    ]);
    it.timeline = late.expect("made").0;
    let before = it.on(it.a);
    let half = it.made(&[Edit::Split { clip: picture.id, at: it.clock.frames(11), alone: true }]).clips[0];
    let after = it.on(it.a);
    let later = it.on(it.v).into_iter().find(|it| it.id == half).expect("the later half");
    assert!(after[1].link.is_some() && after[1].link != before[1].link && after[1].link == later.link);
    let bare = |clips: &[Clip]| clips.iter().map(|it| Clip { link: None, ..it.clone() }).collect::<Vec<_>>();
    assert_eq!(bare(&after), bare(&before), "its link alone is changed");
    let by_hand = it.refused(&[Edit::Link { clips: vec![after[1].id] }]);
    assert_eq!(by_hand.why, TimelineError::Locked(it.a));
}

/// A cut through one of a pair leaves the picture linked with the sound that runs under it, not with the sliver before.
#[test]
fn a_cut_links_the_picture_with_its_own_sound() {
    let frames = |n| clock(NTSC).frames(n);
    let sequence = Early::new(0).it.id;
    let laid = |it: &Linked| vec![(it.v, cut(it.clock, it.media, NTSC, 0, 3))];
    let new = Early::new(0).it;
    for (edit, sliver) in [
        (Edit::Split { clip: Early::new(0).ids[1][1], at: frames(9), alone: false }, 1),
        (Edit::Insert { sequence, at: frames(10), clips: laid(&new) }, 2),
        (Edit::Extract { sequence, from: frames(9), to: frames(10) }, 1),
    ] {
        let mut early = Early::new(0);
        early.it.made(std::slice::from_ref(&edit));
        assert_eq!(early.apart(), [0, 0, 0], "{edit:?}");
        let picture = early.it.on(early.it.v).into_iter().find(|it| it.id == early.ids[1][0]).expect("the picture");
        let sounds = early.it.on(early.it.a);
        let under = sounds.iter().find(|it| it.link == picture.link).expect("its sound");
        assert!(under.length >= frames(8) && under.id != early.ids[1][1], "{edit:?}: {} long", under.length);
        let left = sounds.iter().find(|it| it.id == early.ids[1][1]).expect("the sliver");
        assert_eq!((left.length, left.link), (frames(sliver), None), "{edit:?}");
    }
}

/// With the pictures' track not kept in step and two others in step, an edit of the pair moves both, whichever clip it
/// names; and a place and a length that differ are the picture's.
#[test]
fn an_edit_is_the_same_whichever_clip_it_names() {
    let frames = |n| clock(NTSC).frames(n);
    for in_step in [true, false] {
        let mut early = Early::new(2);
        let it = &mut early.it;
        let effects =
            it.made(&[Edit::AddTrack { sequence: it.id, kind: Kind::Sound, name: "effects".into() }]).tracks[0];
        let effect = vec![(effects, cut(it.clock, it.media, NTSC, 0, 4))];
        it.made(&[
            Edit::Overwrite { sequence: it.id, at: frames(13), clips: effect },
            Edit::SetTrack { sequence: it.id, track: it.v, to: TrackChange::InStep(in_step) },
        ]);
        // The first pair's picture ends at 12 and its sound at 10, so what starts at 11 would tell which was asked.
        let edits = |clip| [ripple(clip, Edge::End, frames(3)), Edit::Remove { clip, close: true, alone: false }];
        for (picture, sound) in edits(early.ids[0][0]).into_iter().zip(edits(early.ids[0][1])) {
            let (a, _) = early.it.timeline.edited(std::slice::from_ref(&picture)).expect("made");
            let (b, _) = early.it.timeline.edited(std::slice::from_ref(&sound)).expect("made");
            assert_eq!(a, b, "{picture:?}");
            let moved = Linked { timeline: a, ..early.it };
            assert_ne!(moved.places(effects), [(13, 4)], "{picture:?}");
            early.it = Linked { timeline: early.it.timeline.clone(), ..moved };
        }
    }
    // Sound alone: the lowest track's clip stands for both.
    let mut it = Linked::new();
    let other = it.made(&[Edit::AddTrack { sequence: it.id, kind: Kind::Sound, name: "A2".into() }]).tracks[0];
    let long = cut(it.clock, it.media, FILM, 0, 12);
    let long = it.made(&[Edit::Overwrite { sequence: it.id, at: 0, clips: vec![(other, long)] }]).clips[0];
    let short = it.on(it.a)[0].id;
    let pictures = Edit::Lift { sequence: it.id, from: 0, to: it.clock.frames(100), tracks: vec![it.v] };
    it.made(&[pictures, Edit::Link { clips: vec![short, long] }]);
    let close = |clip| it.timeline.edited(&[Edit::Remove { clip, close: true, alone: false }]);
    assert_eq!(close(short).expect("by the lower's length"), close(long).expect("the same"));
    let closed = Linked { timeline: close(long).expect("closed").0, ..it };
    assert_eq!(closed.places(closed.a), [(0, 10), (10, 10)], "ten frames, not twelve");
}

/// In one list a clip may be taken away, laid again and covered: what is said at the end is what is gone then and was
/// there before, and what is there then and was not.
#[test]
fn what_a_list_comes_to_is_said() {
    let it = Linked::new();
    let clip = it.on(it.v)[0].clone();
    let (x, at) = (clip.id, it.clock.frames(40));
    let remove = || Edit::Remove { clip: x, close: false, alone: true };
    let lay = |clip: &Clip| Edit::Overwrite { sequence: it.id, at, clips: vec![(it.v, clip.clone())] };
    let other = cut(it.clock, it.media, FILM, 0, 10);
    let said = |edits: &[Edit]| {
        let (after, said) = it.timeline.edited(edits).expect("made");
        let left: Vec<ClipId> = clips(&after, it.id, it.v).iter().map(|it| it.id).collect();
        (said.gone, said.clips.len(), left.contains(&x))
    };
    assert_eq!(said(&[remove(), lay(&clip)]), (vec![], 0, true), "moved");
    assert_eq!(said(&[remove(), lay(&clip), remove()]), (vec![x], 0, false));
    assert_eq!(said(&[remove(), lay(&clip), lay(&other)]), (vec![x], 1, false), "moved and covered");
    let (after, said) = it.timeline.edited(&[lay(&other)]).expect("laid");
    let new = clips(&after, it.id, it.v)[3].clone();
    let (_, passing) =
        it.timeline.edited(&[lay(&new), Edit::Remove { clip: new.id, close: false, alone: true }]).expect("made");
    assert_eq!((said.clips, passing), (vec![new.id], Said::default()), "laid and taken away, it was never there");
}

/// Another clock as an edit says all that it did: cuts moved, a clip gone, a ramp bent; and to a locked track too.
#[test]
fn another_clock_says_all_it_did() {
    let old = clock(FrameRate::integer(60));
    let (mut timeline, id, track) = one(old);
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    let keys = [(0, 1000), (old.frames(3) + 1, 2000)].map(|(at, speed)| SpeedKey { at, speed, straight: true });
    let ramp = Speed::Ramp(Ramp::new(&keys).expect("a ramp"));
    let items =
        [cut(old, media, FILM, 0, 11), cut(old, media, FILM, 0, 1), cut(old, media, FILM, 0, 8).with_speed(ramp)];
    timeline.lay(id, track, items.map(Item::from)).expect("laid");
    let was = clips(&timeline, id, track);
    let new = Clock::new(FILM, 8_000).expect("a clock");
    let lock = Edit::SetTrack { sequence: id, track, to: TrackChange::Locked(true) };
    let (changed, said) = timeline.edited(&[lock, Edit::SetClock { sequence: id, clock: new }]).expect("another clock");
    let want = timeline.with_clock(id, new).expect("the same").1;
    assert_eq!((want.gone.as_slice(), want.bent.as_slice()), ([was[1].id].as_slice(), [was[2].id].as_slice()));
    assert_eq!(want.moved.iter().map(|it| it.clip).collect::<Vec<_>>(), [was[0].id, was[2].id]);
    assert_eq!((&said.gone, &said.reclocked), (&want.gone, &vec![(id, want.clone())]));
    assert_eq!(clips(&changed, id, track).len(), 2, "a locked track is cut again with the rest");
}

/// How far into their sources a picture and its sound are at frame 15 of the sequence, in samples, the picture counted
/// as if it were sound.
fn heard(it: &Linked, ids: [ClipId; 2]) -> [i64; 2] {
    let at = |track, id| {
        let items = &it.timeline.sequence(it.id).and_then(|it| it.track(track)).expect("the track").items;
        let found = items.iter().find_map(|(start, item)| Some((start, item.clip().filter(|it| it.id == id)?)));
        let (start, clip) = found.expect("the clip");
        clip.place(it.clock, it.clock.frames(15) - start, FrameRate::integer(48_000)).expect("a place")
    };
    [at(it.v, ids[0]), at(it.a, ids[1])]
}

/// Where a change of speed puts the picture to the edge of a frame, its sound is put as far: frozen where it ran
/// backwards to a boundary, and left in the middle of a ramp, at a place no fraction kept here can say.
#[test]
fn sound_is_put_as_far_as_its_picture() {
    let set = |clip, speed| Edit::SetSpeed { clip, speed, stretch: false, alone: false };
    for from in [Some(speed(-1, 1)), None] {
        let mut early = Early::new(0);
        let pair = early.ids[1];
        let by = early.it.clock.frames(1);
        let keys = [(0, 501, true), (by * 7 + 1, 1499, false)];
        let ramp = Ramp::new(&keys.map(|(at, speed, straight)| SpeedKey { at, speed, straight })).expect("a ramp");
        early.it.made(&[set(pair[0], from.clone().unwrap_or(Speed::Ramp(ramp)))]);
        // The picture's head within the ramp, whose zero it was at.
        early.it.made(&[Edit::Trim { clip: pair[0], edge: Edge::Start, by, alone: true }]);
        if from.is_some() {
            // Slipped so that it has run back to where a frame of its source begins, at 24.
            let clip = early.it.on(early.it.v).into_iter().find(|it| it.id == pair[0]).expect("the picture");
            let at = clip.start.minus(early.it.clock.time(clip.head));
            let by = RationalTime::new(at.frames_at(24), 24).minus(at);
            early.it.made(&[Edit::Slip { clip: pair[0], by, alone: false }]);
        }
        let still = if from.is_some() { speed(0, 1) } else { speed(1, 1) };
        let before = heard(&early.it, pair);
        assert!((before[0] - before[1]).abs() <= 1, "{from:?}: {before:?}");
        let said = early.it.made(&[set(pair[0], still)]);
        assert_eq!(said.rounded, pair, "{from:?}: both were put, so both are said");
        let after = heard(&early.it, pair);
        assert!((after[0] - after[1]).abs() <= 1, "{from:?}: {after:?}");
    }
}

/// Sound that starts before its picture keeps its place under it through any change of speed: slowed, run faster, turned
/// about, frozen and ramped, and back. What is on at a moment is worked out again for both from one place, the
/// picture's head, or its end where they turn about.
#[test]
fn another_speed_keeps_early_sound_under_its_picture() {
    let frames = |n| clock(NTSC).frames(n);
    let ramp = |speeds: [i32; 2]| {
        let keys = [(0, speeds[0]), (frames(6), speeds[1])].map(|(at, speed)| SpeedKey { at, speed, straight: true });
        Speed::Ramp(Ramp::new(&keys).expect("a ramp"))
    };
    let changes = [
        speed(1, 2),
        speed(2, 1),
        speed(-1, 1),
        speed(0, 1),
        ramp([500, 1500]),
        ramp([900, 300]),
        speed(-3, 2),
        ramp([-400, -1600]),
        speed(1, 1),
    ];
    let mut early = Early::new(0);
    let pair = early.ids[1];
    let first = heard(&early.it, pair);
    assert_eq!(first[0], first[1], "as they were cut");
    let (cut, mut made) = (early.it.timeline.clone(), 0);
    // Each change on the pair as it was cut, and then each on the pair as the one before left it.
    for (n, speed) in changes.iter().chain(&changes).enumerate() {
        if n < changes.len() {
            early.it.timeline = cut.clone();
        }
        let set = |clip| [Edit::SetSpeed { clip, speed: speed.clone(), stretch: false, alone: false }];
        let edited = early.it.timeline.edited(&set(pair[0]));
        assert_eq!(edited, early.it.timeline.edited(&set(pair[1])), "{speed:?}: the same by either");
        // The sound starts before the picture's head and may be asked for what is before its source.
        let Ok((timeline, _)) = edited else { continue };
        early.it.timeline = timeline;
        made += 1;
        let [picture, sound] = heard(&early.it, pair);
        // Both are put alike where the picture is, so they are one instant, down to the sample.
        assert!((picture - sound).abs() <= 1, "change {n}, {speed:?}: {picture} and {sound}");
    }
    assert!(made > 14, "only {made} of {} were made", 2 * changes.len());
}

/// What its source has not is refused through every edit that would reach for it, and said in frames.
#[test]
fn no_edit_reaches_past_the_source() {
    let it = Linked::new();
    // The third clip shows frames 120 to 127 of 240, the first 20 to 27.
    let (first, third) = (it.on(it.v)[0].id, it.on(it.v)[2].id);
    let past = |edit| {
        let refused = it.refused(&[edit]);
        assert!(matches!(refused.why, TimelineError::PastSource { .. }), "{refused}");
        refused.to_string()
    };
    let long = it.clock.frames(200);
    assert_eq!(
        past(ripple(third, Edge::End, long)),
        "The clip would show frames 120 to 287 of its source, which has 240, counted from 0."
    );
    past(Edit::Trim { clip: third, edge: Edge::End, by: long, alone: false });
    past(ripple(first, Edge::Start, -it.clock.frames(26)));
    past(Edit::Slip { clip: first, by: RationalTime::new(-21, 24), alone: false });
    past(Edit::Slip { clip: third, by: RationalTime::new(113, 24), alone: false });
    // Ten frames at 29.97 are a little longer than eight at 24, so the last eight pictures fill them and their sound,
    // which has no more, does not: it is said of the sound, and the pictures alone may go.
    let slip = |by, alone| Edit::Slip { clip: third, by: RationalTime::new(by, 24), alone };
    assert!(past(slip(112, false)).contains("samples 464000 to 480015"));
    for edit in [slip(112, true), slip(111, false)] {
        it.timeline.edited(&[edit]).expect("within the source");
    }
    let far = it.refused(&[Edit::Slip { clip: first, by: RationalTime::new(i64::MAX, 1), alone: true }]);
    assert_eq!(far.why, TimelineError::SourceInstant);
}

/// Edits that would change a locked track are refused and name it, a ripple of another among them; what is after the
/// last clip of it changes nothing there, and is let in.
#[test]
fn a_locked_track_is_not_changed() {
    let mut it = Linked::new();
    it.made(&[Edit::SetTrack { sequence: it.id, track: it.a, to: TrackChange::Locked(true) }]);
    let ids: Vec<_> = it.on(it.v).iter().map(|clip| clip.id).collect();
    let frame = it.clock.frame();
    let by = -frame;
    let one = (it.a, cut(it.clock, it.media, FILM, 0, 1));
    for edit in [
        ripple(ids[0], Edge::End, frame),
        Edit::Ripple { clip: ids[0], edge: Edge::End, by: frame, alone: true },
        Edit::Trim { clip: ids[0], edge: Edge::End, by, alone: false },
        Edit::Enable { clip: ids[0], on: false, alone: false },
        Edit::Extract { sequence: it.id, from: 0, to: frame },
        Edit::Lift { sequence: it.id, from: 0, to: frame, tracks: vec![it.a] },
        Edit::Overwrite { sequence: it.id, at: 0, clips: vec![one] },
        Edit::RemoveTrack { sequence: it.id, track: it.a },
    ] {
        assert_eq!(it.refused(std::slice::from_ref(&edit)).why, TimelineError::Locked(it.a), "{edit:?}");
    }
    it.made(&[Edit::Trim { clip: ids[0], edge: Edge::End, by, alone: true }]);
    it.made(&[Edit::Ripple { clip: ids[2], edge: Edge::End, by: frame, alone: true }]);
    it.made(&[
        Edit::SetTrack { sequence: it.id, track: it.a, to: TrackChange::Locked(false) },
        ripple(ids[0], Edge::End, by),
    ]);
}

/// A list of edits is made whole or not at all, and the refusal says which of them it was.
#[test]
fn a_list_of_edits_is_one_step() {
    let it = Linked::new();
    let mut history = History::new(it.timeline.clone()).with_steps(2);
    let ids: Vec<_> = it.on(it.v).iter().map(|clip| clip.id).collect();
    let remove = |clip| Edit::Remove { clip, close: true, alone: false };
    let refused = history.edit("twice", &[remove(ids[0]), remove(ids[0])]).expect_err("gone by then");
    assert_eq!((refused.edit, &refused.why), (1, &TimelineError::NoSuchClip(ids[0])));
    assert_eq!(history.now(), &it.timeline);
    // Moved: taken from one place and laid in another, it is the same clip, so it is neither new nor gone.
    let moved = it.on(it.v)[0].clone();
    let alone = Edit::Remove { clip: ids[0], close: false, alone: true };
    let to = Edit::Overwrite { sequence: it.id, at: it.clock.frames(40), clips: vec![(it.v, moved.clone())] };
    assert_eq!(history.edit("move", &[alone, to.clone()]).expect("moved"), Said::default());
    assert_eq!(clips(history.now(), it.id, it.v)[2], moved);
    let twice = history.edit("again", &[to]).expect_err("there already");
    assert_eq!(twice.why, TimelineError::ClipTwice(ids[0]));
    for n in 0..3 {
        history.edit(&n.to_string(), &[Edit::Name { clip: ids[0], name: n.to_string().into() }]).expect("named");
    }
    let labels = |history: &History| {
        let (past, future) = history.steps();
        (past.map(|it| it.label.clone()).collect::<Vec<_>>(), future.map(|it| it.label.clone()).collect::<Vec<_>>())
    };
    assert_eq!(labels(&history), (vec!["2".into(), "1".into()], vec![]), "two steps kept");
    for label in [Some("2"), Some("1"), None] {
        assert_eq!(history.undo(), label);
    }
    assert_eq!(labels(&history).1, ["1", "2"]);
    history.edit("other", &[Edit::Enable { clip: ids[0], on: false, alone: true }]).expect("off");
    assert_eq!(history.redo(), None, "another step lets go what could be redone");
}

/// Links are between tracks, one clip of each.
#[test]
fn clips_are_linked_across_tracks() {
    let mut it = Linked::new();
    let (v, a) = (it.on(it.v), it.on(it.a));
    assert_eq!(it.refused(&[Edit::Link { clips: vec![v[0].id, v[1].id] }]).why, TimelineError::LinkedOnOneTrack(it.v));
    let gone = ClipId(9_999);
    assert_eq!(it.refused(&[Edit::Link { clips: vec![v[0].id, gone] }]).why, TimelineError::NoSuchClip(gone));
    let copy = Clip { id: ClipId(0), ..v[0].clone() };
    let lay = Edit::Overwrite { sequence: it.id, at: it.clock.frames(50), clips: vec![(it.v, copy.clone())] };
    assert_eq!(it.refused(&[lay]).why, TimelineError::LinkedOnOneTrack(it.v));
    let mut laid = it.timeline.clone();
    assert_eq!(laid.lay(it.id, it.v, [copy.clone().into(), copy.into()]), Err(TimelineError::LinkedOnOneTrack(it.v)));
    it.made(&[Edit::Link { clips: vec![v[0].id] }, Edit::Link { clips: vec![a[0].id] }]);
    it.made(&[ripple(v[0].id, Edge::End, it.clock.frame())]);
    assert_eq!((it.on(it.v)[0].length, it.on(it.a)[0].length), (it.clock.frames(11), it.clock.frames(10)));
    assert_eq!(it.places(it.a)[1], (11, 10), "what follows is in step all the same");
    it.made(&[Edit::Link { clips: vec![] }]);
}

/// Sequences, tracks and media come and go as edits too, and a nested sequence is checked as one is laid.
#[test]
fn everything_is_made_by_an_edit() {
    let clock = clock(FILM);
    let mut history = History::new(Timeline::new());
    let media = Media::of_pictures("m", FILM, None);
    let sequence = |name: &str| Edit::AddSequence { name: name.into(), clock };
    let said = history.edit("start", &[Edit::AddMedia(media), sequence("a"), sequence("b")]).expect("added");
    let (a, b) = (said.sequences[0], said.sequences[1]);
    let track = |sequence| Edit::AddTrack { sequence, kind: Kind::Pictures, name: "V".into() };
    let said = history.edit("tracks", &[track(a), track(b)]).expect("added");
    let shows = |id| Clip::new(Source::Sequence(id), RationalTime::ZERO, clock.frames(4));
    let lay = |sequence, track, clip| Edit::Overwrite { sequence, at: 0, clips: vec![(track, clip)] };
    history.edit("nest", &[lay(a, said.tracks[0], shows(b))]).expect("nested");
    let loops = history.edit("loop", &[lay(b, said.tracks[1], shows(a))]).expect_err("inside itself");
    assert!(matches!(loops.why, TimelineError::InsideItself(_)));
    let named = Edit::SetTrack { sequence: a, track: said.tracks[0], to: TrackChange::Name("titles".into()) };
    let off = Edit::SetTrack { sequence: a, track: said.tracks[0], to: TrackChange::Enabled(false) };
    let faster = Edit::SetClock { sequence: a, clock: crate::clock(FrameRate::integer(48)) };
    history.edit("set", &[named, off, faster]).expect("set");
    assert_eq!(history.now().sequence(a).expect("a").tracks[0].name.as_ref(), "titles");
    assert!(history.now().shown(a, 0).expect("shown").is_empty());
    assert_eq!(history.now().sequence(a).expect("a").frames(), 8);
    let gone = history.edit("less", &[Edit::RemoveTrack { sequence: a, track: said.tracks[0] }]).expect("removed").gone;
    assert_eq!(gone.len(), 1);
    while history.undo().is_some() {}
    assert_eq!(history.now(), &Timeline::new());
}

/// Places and amounts a hostile list of edits could give, each refused before it is worked with.
#[test]
fn amounts_past_any_sequence_are_refused() {
    let it = Linked::new();
    let clip = it.on(it.v)[1].id;
    let (sequence, alone) = (it.id, false);
    let laid = |length| vec![(it.v, Clip { length, ..cut(it.clock, it.media, FILM, 0, 1) })];
    for far in [i64::MIN, i64::MIN + 1, -(1 << 50), 1 << 50, i64::MAX - 1, i64::MAX] {
        for edge in [Edge::Start, Edge::End] {
            for edit in [
                Edit::Ripple { clip, edge, by: far, alone },
                Edit::Trim { clip, edge, by: far, alone },
                Edit::Roll { clip, edge, by: far, alone },
            ] {
                it.refused(&[edit]);
            }
        }
        for edit in [
            Edit::Slide { clip, by: far, alone },
            Edit::Split { clip, at: far, alone },
            Edit::Insert { sequence, at: far, clips: laid(8_008) },
            Edit::Overwrite { sequence, at: far, clips: laid(8_008) },
            Edit::Insert { sequence, at: 0, clips: laid(far) },
            Edit::Overwrite { sequence, at: 0, clips: laid(far) },
            Edit::Lift { sequence, from: 0, to: far, tracks: vec![it.v] },
            Edit::Lift { sequence, from: far, to: 8_008, tracks: vec![it.v] },
            Edit::Extract { sequence, from: far, to: 8_008 },
            Edit::Extract { sequence, from: 0, to: far },
        ] {
            it.refused(&[edit]);
        }
    }
    let back = it.refused(&[Edit::Lift { sequence, from: 8_008, to: 0, tracks: vec![it.v] }]);
    assert_eq!(back.why, TimelineError::NoSuchPlace);
    assert_eq!(it.refused(&[Edit::Split { clip: ClipId(0), at: 5, alone }]).why, TimelineError::NoSuchClip(ClipId(0)));
}

/// A reversed clip and a slowed one, trimmed, split and slid: each frame it shows is the one it would have shown.
#[test]
fn edits_do_not_know_which_way_a_clip_runs() {
    let clock = clock(NTSC);
    let (mut timeline, id, track) = one(clock);
    let media = timeline.add_media(Media::of_pictures("m", FILM, Some(200))).expect("media");
    let laid =
        [speed(1, 1), speed(-1, 2), speed(5, 3)].map(|it| Item::from(cut(clock, media, FILM, 100, 20).with_speed(it)));
    timeline.lay(id, track, laid).expect("laid");
    let all = film(&timeline, id, 60);
    let middle = clips(&timeline, id, track)[1].id;
    let by = clock.frames(5);
    let edits = [
        Edit::Trim { clip: middle, edge: Edge::Start, by, alone: true },
        Edit::Trim { clip: middle, edge: Edge::End, by: -by, alone: true },
    ];
    let (trimmed, _) = timeline.edited(&edits).expect("trimmed");
    let shown = film(&trimmed, id, 60);
    for (n, was) in all.iter().enumerate() {
        assert_eq!(shown[n], was.filter(|_| !(20..25).contains(&n) && !(35..40).contains(&n)), "frame {n}");
    }
    let (slid, _) = trimmed.edited(&[Edit::Slide { clip: middle, by: -by, alone: true }]).expect("slid");
    assert_eq!(film(&slid, id, 60)[20..30], all[25..35]);
    let back = edits.map(|edit| match edit {
        Edit::Trim { clip, edge, by, alone } => Edit::Trim { clip, edge, by: -by, alone },
        other => other,
    });
    assert_eq!(trimmed.edited(&back).expect("put back").0, timeline, "a trim put back is the clip as it was");
}
