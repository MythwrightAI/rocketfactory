//! Transitions, markers and changes of speed.

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::{FrameRate, Rate};
use rocketfactory_timeline::{
    Clip, ClipId, Clock, Edge, Edit, Item, Kind, LinkId, Marker, MarkerId, Media, MediaId, On, Ramp, Refused, Said,
    SequenceId, Source, Speed, SpeedKey, Timeline, TimelineError, TrackId, Transition, limits,
};

use crate::{NTSC, clips, clock, cut, film, frames, one, speed};

const FILM: FrameRate = FrameRate::integer(24);

/// Three clips of ten frames end to end at 24, from frames 20, 50 and 80 of a source of 100.
struct Three {
    timeline: Timeline,
    clock: Clock,
    id: SequenceId,
    track: TrackId,
    media: MediaId,
    ids: [ClipId; 3],
}

impl Three {
    fn new() -> Self {
        let clock = clock(FILM);
        let (mut timeline, id, track) = one(clock);
        let media = Media::of_pictures("m", FILM, Some(100)).with_sound(48_000, Some(200_000));
        let media = timeline.add_media(media).expect("media");
        timeline.lay(id, track, [20, 50, 80].map(|n| cut(clock, media, FILM, n, 10).into())).expect("laid");
        let ids = [0, 1, 2].map(|n| clips(&timeline, id, track)[n].id);
        Self { timeline, clock, id, track, media, ids }
    }

    fn turn(&self, before: i64, after: i64) -> Transition {
        let (before, after) = (self.clock.frames(before), self.clock.frames(after));
        Transition::new("video.transition.dissolve", before, after)
    }

    fn set(&self, n: usize, edge: Edge, before: i64, after: i64) -> Edit {
        Edit::SetTransition { clip: self.ids[n], edge, to: Some(self.turn(before, after)) }
    }

    /// With a dissolve of 2 and 3 frames between the first two clips.
    fn dissolved() -> Self {
        let mut it = Self::new();
        it.made(&[it.set(1, Edge::Start, 2, 3)]);
        it
    }

    fn made(&mut self, edits: &[Edit]) -> Said {
        let (timeline, said) = self.timeline.edited(edits).expect("made");
        self.timeline = timeline;
        said
    }

    fn refused(&self, edit: Edit) -> Refused {
        let refused = self.timeline.edited(&[edit]).expect_err("made what must be refused");
        assert!(refused.to_string().ends_with('.'), "{refused}");
        refused
    }

    /// What is on at a frame: each layer's frame, and how far through a transition it is, below zero where it leaves.
    fn on(&self, n: i64) -> Vec<(i64, Option<f64>)> {
        let through = |it: &rocketfactory_timeline::Layer<'_>| {
            it.within.map(|it| if it.leaves { -it.done.as_f64() } else { it.done.as_f64() })
        };
        self.timeline.shown(self.id, n).expect("shown").iter().map(|it| (frames(it)[0], through(it))).collect()
    }

    fn kept(&self, n: usize) -> (bool, bool) {
        let clip = clips(&self.timeline, self.id, self.track).into_iter().find(|it| it.id == self.ids[n]).expect("it");
        (clip.opens.is_some(), clip.closes.is_some())
    }
}

/// Two frames before the cut and three after: both clips on for five, each running on at its own pace, and how far
/// through it is taken at the middle of each frame.
#[test]
fn in_a_transition_both_clips_run_on() {
    let it = Three::dissolved();
    assert_eq!(it.on(7), [(27, None)]);
    for (n, done) in [0.1, 0.3, 0.5, 0.7, 0.9].into_iter().enumerate() {
        let n = n as i64;
        assert_eq!(it.on(8 + n), [(28 + n, Some(-done)), (48 + n, Some(done))], "frame {n} of it");
    }
    assert_eq!(it.on(13), [(53, None)]);
    // The same transition, said from the other side of the cut; and one of a single frame is half of each.
    let mut other = Three::new();
    other.made(&[other.set(0, Edge::End, 2, 3)]);
    assert_eq!(other.timeline, it.timeline);
    other.made(&[other.set(0, Edge::End, 0, 1)]);
    assert_eq!(other.on(10), [(30, Some(-0.5)), (50, Some(0.5))]);
    let said = other.made(&[Edit::SetTransition { clip: other.ids[0], edge: Edge::End, to: None }]);
    assert_eq!((said, &other.timeline), (Said::default(), &Three::new().timeline));
}

/// In from nothing and out to it, at the ends and at a gap; there is nothing on the other side, so no room there.
#[test]
fn a_fade_is_a_transition_with_nothing() {
    let mut it = Three::new();
    it.made(&[Edit::Remove { clip: it.ids[1], close: false, alone: true }]);
    it.made(&[it.set(0, Edge::Start, 0, 2), it.set(0, Edge::End, 4, 0), it.set(2, Edge::Start, 0, 1)]);
    assert_eq!(it.on(0), [(20, Some(0.25))]);
    assert_eq!((it.on(2), it.on(5)), (vec![(22, None)], vec![(25, None)]));
    assert_eq!((it.on(6), it.on(9)), (vec![(26, Some(-0.125))], vec![(29, Some(-0.875))]));
    assert_eq!((it.on(10), it.on(20)), (vec![], vec![(80, Some(0.5))]));
    for (n, edge, before, after) in [(0, Edge::Start, 1, 1), (0, Edge::End, 1, 1), (2, Edge::End, 0, 1)] {
        let refused = it.refused(it.set(n, edge, before, after));
        assert!(matches!(refused.why, TimelineError::TransitionRoom { .. }), "{refused}");
    }
    // Longer together than the clip they are at either end of.
    assert!(it.timeline.edited(&[it.set(0, Edge::Start, 0, 6)]).is_ok());
    let refused = it.refused(it.set(0, Edge::Start, 0, 7));
    let (asked, room) = ((0, it.clock.frames(7)), (0, it.clock.frames(6)));
    assert_eq!(refused.why, TimelineError::TransitionRoom { clip: it.ids[0], edge: Edge::Start, asked, room });
}

/// A transition asks frames of both sources that no one sees otherwise. Where one has too few, or a clip is shorter
/// than its part, the refusal says how many there are, and that many are let in.
#[test]
fn a_transition_past_its_room_is_refused_with_the_room() {
    let it = Three::new();
    let frames = |n| it.clock.frames(n);
    // The third ends at frame 90 of 100, so as it leaves it has ten more, and a clip after it is four long and
    // begins three frames into the source.
    let mut four = Three::new();
    let short = cut(it.clock, it.media, FILM, 3, 4);
    let said = four.made(&[Edit::Overwrite { sequence: it.id, at: frames(30), clips: vec![(it.track, short)] }]);
    let last = said.clips[0];
    let set = |before, after| Edit::SetTransition { clip: last, edge: Edge::Start, to: Some(it.turn(before, after)) };
    for (asked, room) in [((4, 1), (3, 1)), ((1, 5), (1, 4)), ((11, 11), (3, 4))] {
        let refused = four.refused(set(asked.0, asked.1));
        let TimelineError::TransitionRoom { room: has, .. } = refused.why else { panic!("{refused}") };
        assert_eq!(
            (has.0.min(frames(asked.0)), has.1.min(frames(asked.1))),
            (frames(room.0), frames(room.1)),
            "{asked:?}"
        );
        assert!(four.timeline.edited(&[set(room.0, room.1)]).is_ok(), "{room:?}");
    }
    assert_eq!(
        four.refused(set(4, 1)).to_string(),
        format!(
            "The transition at the start of the {last} takes 8000 ticks before the cut and 2000 after it, and there is room for 6000 and 2000."
        )
    );
    for to in [it.turn(0, 0), it.turn(-1, 2), Transition { before: i64::MAX, ..it.turn(0, 1) }] {
        let edit = Edit::SetTransition { clip: it.ids[1], edge: Edge::Start, to: Some(to) };
        assert_eq!(it.refused(edit).why, TimelineError::Length);
    }
    // Beside one that opens with a transition, the numbers of the next are held before its room is worked out from them.
    let mut opened = Three::new();
    opened.made(&[Edit::SetTransition { clip: it.ids[1], edge: Edge::Start, to: Some(it.turn(1, 1)) }]);
    for before in [i64::MIN, i64::MIN + 8, -1, limits::TICKS + 1, i64::MAX] {
        let to = Some(Transition { before, ..it.turn(0, 1) });
        let edit = Edit::SetTransition { clip: it.ids[2], edge: Edge::Start, to };
        assert_eq!(opened.refused(edit).why, TimelineError::Length, "{before}");
    }
    // And the clip before one that opens, given numbers past the most at its own start.
    let mut next = Three::new();
    next.made(&[Edit::SetTransition { clip: it.ids[2], edge: Edge::Start, to: Some(it.turn(1, 1)) }]);
    for after in [i64::MIN, i64::MIN + 8, -1, limits::TICKS + 1, i64::MAX] {
        let to = Some(Transition { after, ..it.turn(1, 0) });
        let edit = Edit::SetTransition { clip: it.ids[1], edge: Edge::Start, to };
        assert_eq!(next.refused(edit).why, TimelineError::Length, "{after}");
    }
    let odd = Transition { before: 1, ..it.turn(0, 1) };
    let refused = it.refused(Edit::SetTransition { clip: it.ids[1], edge: Edge::Start, to: Some(odd) });
    assert!(matches!(refused.why, TimelineError::NotWhole { .. }));
    // Laid with the clip, it is held the same.
    let mut laid = it.timeline.clone();
    let clip = Clip { opens: Some(it.turn(4, 0)), ..cut(it.clock, it.media, FILM, 3, 10) };
    let first = cut(it.clock, it.media, FILM, 0, 10);
    let refused = laid.lay(it.id, it.track, [first.into(), clip.into()]);
    assert!(matches!(refused, Err(TimelineError::TransitionRoom { .. })), "{refused:?}");
}

/// Its cut moved, or a clip at it trimmed elsewhere, a transition goes with the cut. Left too little room, the edit is
/// refused, and nothing is shortened with no word.
#[test]
fn a_transition_stays_with_its_cut() {
    let by = |n| Three::new().clock.frames(n);
    let alone = true;
    let it = Three::dissolved();
    let [first, second, third] = it.ids;
    for edit in [
        Edit::Ripple { clip: first, edge: Edge::End, by: by(-5), alone },
        Edit::Ripple { clip: first, edge: Edge::Start, by: by(5), alone },
        Edit::Ripple { clip: second, edge: Edge::Start, by: by(5), alone },
        Edit::Roll { clip: second, edge: Edge::Start, by: by(4), alone },
        Edit::Roll { clip: second, edge: Edge::Start, by: by(-4), alone },
        Edit::Slide { clip: second, by: by(3), alone },
        Edit::Slip { clip: second, by: RationalTime::new(5, 24), alone },
        Edit::Trim { clip: second, edge: Edge::End, by: by(-7), alone },
        Edit::Split { clip: second, at: by(13), alone },
        Edit::Split { clip: first, at: by(8), alone },
        Edit::SetSpeed { clip: second, speed: speed(2, 1), stretch: true, alone },
        Edit::Remove { clip: third, close: true, alone },
    ] {
        let (timeline, said) = it.timeline.edited(std::slice::from_ref(&edit)).expect("made");
        assert!(said.transitions.is_empty(), "{edit:?}");
        let keeper = clips(&timeline, it.id, it.track).into_iter().find(|it| it.id == second).expect("the second");
        assert_eq!(keeper.opens, Some(it.turn(2, 3)), "{edit:?}");
    }
    for edit in [
        // One frame left of the first, where two are in it; two of the second, where three are.
        Edit::Ripple { clip: first, edge: Edge::End, by: by(-9), alone },
        Edit::Trim { clip: second, edge: Edge::End, by: by(-8), alone },
        // To the source's last frame, where three more are asked past it.
        Edit::Ripple { clip: first, edge: Edge::End, by: by(68), alone },
        Edit::Slip { clip: second, by: RationalTime::new(-49, 24), alone },
        // Within it, on either side.
        Edit::Split { clip: second, at: by(12), alone },
        Edit::Split { clip: first, at: by(9), alone },
    ] {
        let refused = it.refused(edit.clone());
        assert!(matches!(refused.why, TimelineError::TransitionRoom { .. }), "{edit:?}: {refused}");
    }
}

/// An edit that parts the two clips takes the transition away and says so; so does one that lays over a range or takes
/// one out, where what is left is too little.
#[test]
fn a_transition_goes_with_its_cut_and_is_said() {
    let it = Three::dissolved();
    let by = |n| it.clock.frames(n);
    let (alone, sequence) = (true, it.id);
    let [first, second, _] = it.ids;
    let laid = |n| vec![(it.track, cut(it.clock, it.media, FILM, 5, n))];
    for (edit, says) in [
        (Edit::Trim { clip: first, edge: Edge::End, by: by(-1), alone }, true),
        (Edit::Trim { clip: second, edge: Edge::Start, by: by(1), alone }, true),
        (Edit::Remove { clip: first, close: false, alone }, true),
        (Edit::Remove { clip: first, close: true, alone }, true),
        (Edit::Insert { sequence, at: by(10), clips: laid(3) }, true),
        (Edit::Overwrite { sequence, at: by(9), clips: laid(1) }, true),
        (Edit::Overwrite { sequence, at: by(11), clips: laid(3) }, true),
        (Edit::Lift { sequence, from: by(12), to: by(20), tracks: vec![it.track] }, true),
        (Edit::Extract { sequence, from: by(9), to: by(12) }, true),
        // Its clip gone, there is nothing more to say of it.
        (Edit::Remove { clip: second, close: true, alone }, false),
    ] {
        let (timeline, said) = it.timeline.edited(std::slice::from_ref(&edit)).expect("made");
        assert_eq!(said.transitions, if says { vec![(second, Edge::Start)] } else { vec![] }, "{edit:?}");
        let mut left = clips(&timeline, it.id, it.track).into_iter();
        assert!(left.all(|it| it.opens.is_none() && it.closes.is_none()), "{edit:?}");
    }
    // Clear of it, the same edits leave it alone.
    for edit in [
        Edit::Insert { sequence, at: by(13), clips: laid(3) },
        Edit::Overwrite { sequence, at: by(13), clips: laid(3) },
        Edit::Extract { sequence, from: by(3), to: by(8) },
    ] {
        let mut it = Three::dissolved();
        assert_eq!(it.made(std::slice::from_ref(&edit)).transitions, [], "{edit:?}");
        assert!(it.kept(1).0, "{edit:?}");
    }
    // A fade out to nothing, whose gap is then closed, has a clip there: it was not made for that.
    let mut it = Three::new();
    it.made(&[Edit::Trim { clip: it.ids[0], edge: Edge::End, by: by(-2), alone }, it.set(0, Edge::End, 3, 0)]);
    let said = it.made(&[Edit::Extract { sequence, from: by(8), to: by(10) }]);
    assert_eq!((said.transitions, it.kept(0)), (vec![(it.ids[0], Edge::End)], (false, false)));
}

/// Cut in two away from its transitions, a clip leaves each with the half it is at, and nothing on screen changes.
#[test]
fn a_split_clip_keeps_a_transition_at_each_end() {
    let mut it = Three::dissolved();
    it.made(&[it.set(2, Edge::Start, 3, 2), it.set(2, Edge::End, 2, 0)]);
    let on = |it: &Three| (0..31).map(|n| it.on(n)).collect::<Vec<_>>();
    let before = on(&it);
    for at in [15, 25] {
        let clip = it.ids[usize::from(at > 20) + 1];
        it.made(&[Edit::Split { clip, at: it.clock.frames(at), alone: true }]);
        assert_eq!(on(&it), before, "split at {at}");
    }
    let keeps: Vec<_> =
        clips(&it.timeline, it.id, it.track).iter().map(|it| (it.opens.is_some(), it.closes.is_some())).collect();
    assert_eq!(keeps, [(false, false), (true, false), (false, false), (true, false), (false, true)]);
}

/// Sound crosses in the same way, by samples: at the cut at 29.97 that falls between two of them too.
#[test]
fn sound_crosses_sample_by_sample() {
    let clock = clock(NTSC);
    let (mut timeline, id, _) = one(clock);
    let track = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
    let media = timeline.add_media(Media::of_sound("m", 48_000, Some(100_000))).expect("media");
    let clip = |from| Clip::new(Source::Media(media), RationalTime::new(from, 48_000), clock.frame());
    let cross = Transition::new("audio.transition.crossfade", 20, 20);
    let second = Clip { opens: Some(cross), ..clip(50_000) };
    timeline.lay(id, track, [clip(100).into(), second.into()]).expect("laid");
    // The cut is at tick 8,008, sample 1601.6: the cross runs from 7,988 to 8,028, so samples 1598 to 1605.
    let heard: Vec<usize> = (1_595..1_610).map(|n| timeline.heard(id, n).expect("heard").len()).collect();
    assert_eq!(heard, [1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1]);
    let layers = timeline.heard(id, 1_600).expect("heard");
    assert_eq!(layers.iter().map(|it| frames(it)[0]).collect::<Vec<_>>(), [1_700, 49_998]);
    // Tick 8,000 is 12 of 40 in, and the middle of its sample 14.5.
    assert_eq!(layers[1].within.expect("in it").done, Rate::new(29, 80));
}

/// Markers on a sequence move with what they mark, and one in a range taken out goes to where it was.
#[test]
fn markers_move_with_what_they_mark() {
    let mut it = Three::new();
    let by = |n| Three::new().clock.frames(n);
    let on = On::Sequence(it.id);
    let marks = [0, 9, 10, 15, 25].map(|n| Edit::SetMarker { on, marker: Marker::new(by(n), &n.to_string()) });
    let said = it.made(&marks);
    assert_eq!(said.markers.len(), 5);
    let long = Marker { id: said.markers[4], length: by(5), ..Marker::new(by(25), "long") };
    assert!(it.made(&[Edit::SetMarker { on, marker: long }]).markers.is_empty(), "put over the one with its id");
    let sequence = it.id;
    let places = |timeline: &Timeline| -> Vec<(i64, i64)> {
        let markers = &timeline.sequence(sequence).expect("it").markers;
        markers.iter().map(|m| (m.at / by(1), m.length / by(1))).collect()
    };
    assert_eq!(places(&it.timeline), [(0, 0), (9, 0), (10, 0), (15, 0), (25, 5)]);
    let [first, second, _] = it.ids;
    let alone = true;
    for (edit, want) in [
        (Edit::Ripple { clip: first, edge: Edge::End, by: by(2), alone }, [(0, 0), (9, 0), (12, 0), (17, 0), (27, 5)]),
        (Edit::Ripple { clip: first, edge: Edge::End, by: by(-2), alone }, [(0, 0), (8, 0), (8, 0), (13, 0), (23, 5)]),
        (
            Edit::Ripple { clip: second, edge: Edge::Start, by: by(4), alone },
            [(0, 0), (9, 0), (10, 0), (11, 0), (21, 5)],
        ),
        (Edit::Extract { sequence, from: by(12), to: by(27) }, [(0, 0), (9, 0), (10, 0), (12, 0), (12, 3)]),
        (Edit::Remove { clip: second, close: true, alone }, [(0, 0), (9, 0), (10, 0), (10, 0), (15, 5)]),
        (Edit::Roll { clip: second, edge: Edge::Start, by: by(4), alone }, [(0, 0), (9, 0), (10, 0), (15, 0), (25, 5)]),
        (
            Edit::Insert { sequence, at: by(10), clips: vec![(it.track, cut(it.clock, it.media, FILM, 0, 3))] },
            [(0, 0), (9, 0), (13, 0), (18, 0), (28, 5)],
        ),
    ] {
        assert_eq!(places(&it.timeline.edited(std::slice::from_ref(&edit)).expect("made").0), want, "{edit:?}");
    }
    let gone = Edit::RemoveMarker { on, marker: said.markers[1] };
    it.made(std::slice::from_ref(&gone));
    assert_eq!(places(&it.timeline).len(), 4);
    assert_eq!(it.refused(gone).why, TimelineError::NoSuchMarker(said.markers[1]));
    let early = Edit::SetMarker { on, marker: Marker::new(-1, "before the start") };
    assert_eq!(it.refused(early).why, TimelineError::Length);
    // At twice the rate each is at the same moment.
    let faster = Edit::SetClock { sequence, clock: clock(FrameRate::integer(48)) };
    let moment = |timeline: &Timeline| {
        let sequence = timeline.sequence(it.id).expect("it");
        sequence.markers.iter().map(|m| sequence.clock.time(m.at)).collect::<Vec<_>>()
    };
    assert_eq!(moment(&it.timeline.edited(&[faster]).expect("made").0), moment(&it.timeline));
}

/// A clip's markers are in its own time: at the same picture whatever is trimmed, and moved only with its zero.
#[test]
fn a_clips_markers_stay_at_their_pictures() {
    let mut it = Three::new();
    let by = |n| Three::new().clock.frames(n);
    let clip = it.ids[0];
    let marker = it.made(&[Edit::SetMarker { on: On::Clip(clip), marker: Marker::new(by(4), "here") }]).markers[0];
    let alone = true;
    let picture = |it: &Three| {
        let clip = &clips(&it.timeline, it.id, it.track)[0];
        let marker = &clip.markers[0];
        clip.place(it.clock, marker.at - clip.head, FILM).expect("a place")
    };
    assert_eq!(picture(&it), 24);
    it.made(&[Edit::Ripple { clip, edge: Edge::Start, by: by(6), alone }]);
    assert_eq!(picture(&it), 24, "kept, though it is trimmed past");
    it.made(&[Edit::Ripple { clip, edge: Edge::Start, by: by(-9), alone }]);
    assert_eq!(picture(&it), 24);
    it.made(&[Edit::SetSpeed { clip, speed: speed(3, 1), stretch: false, alone }]);
    let marked = clips(&it.timeline, it.id, it.track)[0].markers[0].clone();
    assert_eq!((marked.at, marked.id), (by(7), marker), "as far into what is on screen as it was");
    it.made(&[Edit::RemoveMarker { on: On::Clip(clip), marker }]);
    assert!(clips(&it.timeline, it.id, it.track)[0].markers.is_empty());
    let none = it.refused(Edit::RemoveMarker { on: On::Clip(clip), marker: MarkerId(0) });
    assert_eq!(none.why, TimelineError::NoSuchMarker(MarkerId(0)));
}

/// A change of speed shows at the head what was there; turned about, the same frames the other way; frozen, the frame
/// at the head; and turned about twice it is the clip as it was on screen.
#[test]
fn another_speed_begins_where_the_clip_did() {
    let it = Three::new();
    let clip = it.ids[1];
    let at = |speed: Speed, stretch| {
        let (timeline, said) =
            it.timeline.edited(&[Edit::SetSpeed { clip, speed, stretch, alone: true }]).expect("made");
        assert!(said.rounded.is_empty());
        (film(&timeline, it.id, 32), timeline)
    };
    let shown = |range: std::ops::Range<i64>| range.map(Some).collect::<Vec<_>>();
    let (half, _) = at(speed(1, 2), false);
    assert_eq!(half[10..20], [50, 50, 51, 51, 52, 52, 53, 53, 54, 54].map(Some));
    let (back, reversed) = at(speed(-1, 1), false);
    assert_eq!(back[10..20], (50..60).rev().map(Some).collect::<Vec<_>>());
    let again = Edit::SetSpeed { clip, speed: speed(1, 1), stretch: false, alone: true };
    assert_eq!(film(&reversed.edited(&[again]).expect("made").0, it.id, 32), film(&it.timeline, it.id, 32));
    let still = Edit::SetSpeed { clip, speed: speed(0, 1), stretch: false, alone: true };
    assert_eq!(
        film(&reversed.edited(std::slice::from_ref(&still)).expect("made").0, it.id, 32)[10..20],
        [Some(59); 10]
    );
    assert_eq!(film(&it.timeline.edited(&[still]).expect("made").0, it.id, 32)[10..20], [Some(50); 10]);
    // Fitted to the same stretch, it is shorter or longer, and what follows moves.
    let (fast, _) = at(speed(2, 1), true);
    assert_eq!(fast[10..15], [50, 52, 54, 56, 58].map(Some));
    assert_eq!(fast[15..25], shown(80..90)[..]);
    let (slow, _) = at(speed(-4, 5), true);
    assert_eq!(
        (slow[10], slow[21], slow[22]),
        (Some(59), Some(51), Some(80)),
        "twelve frames of twelve and a half: {slow:?}"
    );
}

/// Pictures and sound of one length are stretched to one length, though what is exact for one is not whole for the
/// other; linked with a clip of another length, or to a freeze or a ramp, there is no one length to give.
#[test]
fn linked_clips_are_stretched_alike() {
    let clock = clock(NTSC);
    let (mut timeline, id, v) = one(clock);
    let a = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
    let media = Media::of_pictures("m", FILM, Some(100)).with_sound(48_000, Some(200_000));
    let media = timeline.add_media(media).expect("media");
    let pair = |from, n| [v, a].map(|track| (track, cut(clock, media, FILM, from, n))).to_vec();
    let lay = |at, clips| Edit::Overwrite { sequence: id, at: clock.frames(at), clips };
    let (timeline, said) = timeline.edited(&[lay(0, pair(10, 10)), lay(10, pair(40, 10))]).expect("laid");
    let (timeline, _) = timeline.edited(&[Edit::Link { clips: said.clips[..2].to_vec() }]).expect("linked");
    let clip = said.clips[0];
    let set = |speed, stretch| Edit::SetSpeed { clip, speed, stretch, alone: false };
    let (fast, _) = timeline.edited(&[set(speed(3, 1), true)]).expect("made");
    for track in [v, a] {
        let lengths: Vec<i64> = clips(&fast, id, track).iter().map(|it| it.length).collect();
        assert_eq!(lengths, [clock.frames(3), clock.frames(10)]);
    }
    // A title over the second clip, on a track of its own in step, goes with it.
    let titles = Edit::AddTrack { sequence: id, kind: Kind::Pictures, name: "titles".into() };
    let (titled, made) = timeline.edited(&[titles]).expect("added");
    let over = vec![(made.tracks[0], cut(clock, media, FILM, 0, 4))];
    let over = Edit::Overwrite { sequence: id, at: clock.frames(12), clips: over };
    let (titled, _) = titled.edited(&[over, set(speed(3, 1), true)]).expect("made");
    let items = &titled.sequence(id).and_then(|it| it.track(made.tracks[0])).expect("it").items;
    assert_eq!(items.iter().next(), Some((0, &Item::Gap(clock.frames(5)))));
    let fits = |why: TimelineError, edit: Edit| assert_eq!(timeline.edited(&[edit]).expect_err("refused").why, why);
    let ramp = [(0, 1000), (9_000, 2000)].map(|(at, speed)| SpeedKey { at, speed, straight: true });
    let ramp = Speed::Ramp(Ramp::new(&ramp).expect("a ramp"));
    fits(TimelineError::NoOneLength(clip), set(speed(0, 1), true));
    fits(TimelineError::NoOneLength(clip), set(ramp.clone(), true));
    fits(TimelineError::Speed, set(speed(101, 1), true));
    assert!(timeline.edited(&[set(ramp, false)]).is_ok());
    let trim = Edit::Trim { clip: said.clips[1], edge: Edge::End, by: -5, alone: true };
    let (unalike, _) = timeline.edited(&[trim]).expect("trimmed");
    let refused = unalike.edited(&[set(speed(3, 1), true)]).expect_err("refused");
    assert_eq!(refused.why, TimelineError::Unalike(said.clips[1]));
    // Past its source: nine times as fast for as long, the second would show frames to 104 of 100.
    let faster = Edit::SetSpeed { clip: said.clips[2], speed: speed(9, 1), stretch: false, alone: true };
    let refused = timeline.edited(&[faster]).expect_err("refused").why;
    assert!(matches!(refused, TimelineError::PastSource { .. }), "{refused}");
}

/// A ramp on a clip that has one is read in the same time, so its speeds can be dragged without the clip moving under
/// them; and leaving a ramp, the frame at the head stays, its place put to the frame's edge and that said.
#[test]
fn a_ramps_speeds_are_changed_in_place() {
    let mut it = Three::new();
    let clip = it.ids[1];
    let by = |n| Three::new().clock.frames(n);
    let ramp = |middle: i32| {
        let keys =
            [(0, 1000), (by(5), middle), (by(11), 900)].map(|(at, speed)| SpeedKey { at, speed, straight: true });
        Speed::Ramp(Ramp::new(&keys).expect("a ramp"))
    };
    let set = |speed| Edit::SetSpeed { clip, speed, stretch: false, alone: true };
    let alone = true;
    it.made(&[Edit::Ripple { clip, edge: Edge::Start, by: by(1), alone }, set(ramp(1700))]);
    it.made(&[Edit::Ripple { clip, edge: Edge::Start, by: by(3), alone }]);
    let was = clips(&it.timeline, it.id, it.track)[1].clone();
    assert_eq!(was.head, by(3));
    let said = it.made(&[set(ramp(1300))]);
    let now = clips(&it.timeline, it.id, it.track)[1].clone();
    assert_eq!((now.start, now.head, now.length), (was.start, was.head, was.length));
    assert!(said.rounded.is_empty());
    let head = film(&it.timeline, it.id, 11)[10];
    for to in [speed(1, 1), speed(0, 1)] {
        let (timeline, said) = it.timeline.edited(&[set(to.clone())]).expect("made");
        assert_eq!(film(&timeline, it.id, 11)[10], head, "{to:?}");
        let exact = clips(&timeline, it.id, it.track)[1].start.rate() != 24;
        assert_eq!(said.rounded, if to == speed(0, 1) || exact { vec![] } else { vec![clip] });
    }
}

/// Given another rate, a transition keeps its cut and the whole frames it has there; left with none, or with a clip
/// beside it gone, it is taken away and said.
#[test]
fn another_rate_keeps_transitions_that_fit() {
    let sixty = clock(FrameRate::integer(60));
    let (mut timeline, id, track) = one(sixty);
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    let turn = |before, after| {
        let (before, after) = (sixty.frames(before), sixty.frames(after));
        Some(Transition::new("x", before, after))
    };
    let clip = |n| cut(sixty, media, FILM, 50, n);
    let items = [
        clip(30).into(),
        // 11 frames of 60 are 4.4 of 24, and 7 are 2.8: the whole ones are kept.
        Clip { opens: turn(11, 7), ..clip(30) }.into(),
        Clip { opens: turn(1, 1), ..clip(31) }.into(),
        clip(1).into(),
        Clip { opens: turn(0, 20), closes: turn(10, 0), ..clip(40) }.into(),
        Item::Gap(sixty.frames(4)),
        Clip { closes: turn(20, 0), ..clip(60) }.into(),
    ];
    timeline.lay(id, track, items).expect("laid");
    let was = clips(&timeline, id, track);
    let (changed, said) = timeline.with_clock(id, clock(FILM)).expect("another clock");
    assert_eq!(said.gone, [was[3].id]);
    assert_eq!(said.transitions, [(was[2].id, Edge::Start), (was[4].id, Edge::Start)]);
    let now = clips(&changed, id, track);
    let each = changed.sequence(id).expect("it").clock.frame();
    let kept: Vec<_> = now.iter().flat_map(|it| [&it.opens, &it.closes]).flatten().collect();
    let kept: Vec<_> = kept.iter().map(|it| (it.before / each, it.after / each)).collect();
    assert_eq!(kept, [(4, 2), (4, 0), (8, 0)]);
    // Twice as fast, every one is as it was.
    let (twice, said) = timeline.with_clock(id, clock(FrameRate::integer(120))).expect("another clock");
    assert!(said.transitions.is_empty());
    assert_eq!(clips(&twice, id, track).iter().filter(|it| it.opens.is_some()).count(), 3);
}

/// A timeline of a child of 80 tracks shown by each of 50 tracks of a parent, which is 4,050 layers: a transition
/// anywhere in the child is 50 more, and one more than may be. Gives the child, its first track with two clips end to
/// end, and the parent.
fn nearly_too_many() -> (Timeline, SequenceId, TrackId, SequenceId, MediaId) {
    let clock = clock(FILM);
    let mut timeline = Timeline::new();
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    let mut sequence = |name: &str, tracks: usize, source: Source| {
        let id = timeline.add_sequence(name, clock).expect("a sequence");
        let tracks: Vec<TrackId> =
            (0..tracks).map(|_| timeline.add_track(id, Kind::Pictures, "V").expect("a track")).collect();
        for &track in &tracks {
            let clip = || Clip::new(source, RationalTime::new(20, 24), clock.frames(10)).into();
            timeline.lay(id, track, [clip(), clip()]).expect("within the limit");
        }
        (id, tracks[0])
    };
    let (child, track) = sequence("child", 80, Source::Media(media));
    let (parent, _) = sequence("parent", 50, Source::Sequence(child));
    assert_eq!(timeline.check(), Ok(()));
    (timeline, child, track, parent, media)
}

/// What an edit would leave with too many layers is refused, whichever way it comes to it, and the timeline is as it was:
/// a transition set, one laid with its clip, over others or as the whole of a track, and a clip that shows a sequence
/// moved to where none did.
#[test]
fn no_edit_leaves_too_many_layers() {
    let (timeline, child, track, parent, media) = nearly_too_many();
    let clock = clock(FILM);
    let turn = || Some(Transition::new("x", clock.frames(2), clock.frames(2)));
    let held = |edits: &[Edit], timeline: &Timeline| {
        let before = timeline.clone();
        let refused = timeline.edited(edits).expect_err("made what must be refused").why;
        assert!(matches!(refused, TimelineError::TooManyLayers(_)), "{refused}");
        assert_eq!((timeline, timeline.check()), (&before, Ok(())));
    };
    let second = clips(&timeline, child, track)[1].id;
    held(&[Edit::SetTransition { clip: second, edge: Edge::Start, to: turn() }], &timeline);
    let plain = Clip::new(Source::Media(media), RationalTime::new(20, 24), clock.frames(5));
    let crossing = Clip { opens: turn(), ..plain.clone() };
    held(
        &[Edit::Overwrite { sequence: child, at: clock.frames(10), clips: vec![(track, crossing.clone())] }],
        &timeline,
    );
    let mut laid = timeline.clone();
    let refused = laid.lay(child, track, [plain.clone().into(), crossing.into()]);
    assert!(matches!(refused, Err(TimelineError::TooManyLayers(_))), "{refused:?}");
    assert_eq!(laid, timeline, "what is refused changes nothing");
    // A track of the parent with nothing nested on it, and one more of its clips moved there.
    let mut wide = timeline.clone();
    let empty = wide.add_track(parent, Kind::Pictures, "V51").expect("one more");
    let first = wide.sequence(parent).expect("it").tracks[0].id;
    let clip = clips(&wide, parent, first)[0].id;
    held(&[Edit::Move { clip, to: Some(empty), by: 0, alone: true }], &wide);
    // What makes it no wider is not looked at again, and is let in.
    let trim = Edit::Trim { clip: second, edge: Edge::End, by: clock.frames(-2), alone: true };
    assert_eq!(timeline.edited(&[trim]).expect("made").0.check(), Ok(()));
}

/// From 29.97 to 30, whose clock has another number of ticks to a frame, two dissolves at either end of a clip of ten
/// frames keep their two frames each side: each is held to its room by the other as it is now, not as it was.
#[test]
fn another_rate_holds_transitions_to_each_other_as_they_are_now() {
    let old = clock(NTSC);
    let (mut timeline, id, track) = one(old);
    let media = timeline.add_media(Media::of_pictures("m", NTSC, None)).expect("media");
    let turn = Some(Transition::new("x", old.frames(2), old.frames(2)));
    let clip = |opens| Item::from(Clip { opens, ..cut(old, media, NTSC, 50, 10) });
    timeline.lay(id, track, [clip(None), clip(turn.clone()), clip(turn)]).expect("laid");
    for rate in [FrameRate::integer(30), FrameRate::integer(60), FrameRate::new(60_000, 1001)] {
        let (changed, said) = timeline.with_clock(id, clock(rate)).expect("another clock");
        assert_eq!((said.transitions, changed.check()), (vec![], Ok(())), "{rate}");
        let frame = changed.sequence(id).expect("it").clock.frame();
        let twice = if rate.rounded() == 60 { 2 } else { 1 };
        for clip in &clips(&changed, id, track)[1..] {
            let turn = clip.opens.as_ref().expect("its dissolve");
            assert_eq!((turn.before, turn.after), (2 * twice * frame, 2 * twice * frame), "{rate}");
        }
    }
}

/// At a finer rate a transition may ask for a frame past its source's last, though it has as many whole frames: it has no
/// room for it then, so it is taken away and said.
#[test]
fn another_rate_takes_away_what_the_source_is_short_of() {
    let old = clock(FILM);
    let (mut timeline, id, track) = one(old);
    let media = Media::of_pictures("nine", FrameRate::integer(30), Some(9));
    let nine = timeline.add_media(media).expect("media");
    let other = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    // Six frames at 24 and two more to leave by: the eighth starts at 7/24 s, in the ninth frame of thirty.
    let turn = Some(Transition::new("x", 0, old.frames(2)));
    let next = Clip { opens: turn, ..cut(old, other, FILM, 50, 10) };
    timeline.lay(id, track, [cut(old, nine, FILM, 0, 6).into(), next.into()]).expect("laid");
    let next = clips(&timeline, id, track)[1].id;
    // At 60 the last of them starts at 19/60 s, in the tenth.
    let (changed, said) = timeline.with_clock(id, clock(FrameRate::integer(60))).expect("another clock");
    assert_eq!((said.transitions, changed.check()), (vec![(next, Edge::Start)], Ok(())));
    assert!(clips(&changed, id, track)[1].opens.is_none());
}

/// A range that ends where a clip does: it grows with the clip, as its end is rippled or it is stretched, and not for
/// what is put in after it or comes before the next clip's start.
#[test]
fn a_range_grows_with_what_it_marks() {
    let mut it = Three::new();
    let by = |n| Three::new().clock.frames(n);
    let (on, alone, sequence) = (On::Sequence(it.id), true, it.id);
    let range = |at, length| Edit::SetMarker { on, marker: Marker { length: by(length), ..Marker::new(by(at), "r") } };
    it.made(&[range(0, 10), range(10, 10)]);
    let [first, second, _] = it.ids;
    let laid = vec![(it.track, cut(it.clock, it.media, FILM, 0, 5))];
    let half = Edit::SetSpeed { clip: first, speed: speed(1, 2), stretch: true, alone };
    for (edit, want) in [
        (Edit::Ripple { clip: first, edge: Edge::End, by: by(5), alone }, [(0, 15), (15, 10)]),
        (Edit::Ripple { clip: first, edge: Edge::End, by: by(-4), alone }, [(0, 6), (6, 10)]),
        (half, [(0, 20), (20, 10)]),
        (Edit::Insert { sequence, at: by(10), clips: laid }, [(0, 10), (15, 10)]),
        (Edit::Ripple { clip: second, edge: Edge::Start, by: by(-4), alone }, [(0, 10), (14, 10)]),
    ] {
        let (timeline, _) = it.timeline.edited(std::slice::from_ref(&edit)).expect("made");
        let markers = timeline.sequence(it.id).expect("it").markers.iter().map(|m| (m.at / by(1), m.length / by(1)));
        assert_eq!(markers.collect::<Vec<_>>(), want, "{edit:?}");
    }
}

/// Two markers of a clip a tick apart, the later with the lower id, come to one tick of a clock with fewer: they are then
/// in the order of their ids, and the change is made. So do two a frame apart at 96,000 frames a second, whose frames
/// are ticks.
#[test]
fn two_markers_may_come_to_one_tick() {
    for (from, to, apart) in [(NTSC, FILM, 1), (FrameRate::integer(96_000), FILM, 1)] {
        let old = clock(from);
        let (mut timeline, id, track) = one(old);
        let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
        let mut met = 0;
        for at in 0..40 {
            let marker = |id, at| Marker { id: MarkerId(id), ..Marker::new(at, "m") };
            let markers = [marker(900, at), marker(800, at + apart)].into();
            let clip = Clip { markers, ..Clip::new(Source::Media(media), RationalTime::ZERO, old.frames(60_000)) };
            timeline.lay(id, track, [clip.into()]).expect("laid");
            let (changed, _) = timeline.with_clock(id, clock(to)).unwrap_or_else(|why| panic!("at {at}: {why}"));
            assert_eq!(changed.check(), Ok(()), "at {at}");
            let markers = clips(&changed, id, track)[0].markers.clone();
            if markers[0].at == markers[1].at {
                met += 1;
                assert_eq!((markers[0].id, markers[1].id), (MarkerId(800), MarkerId(900)), "at {at}");
            }
        }
        assert!(met > 10, "{met} of forty came to one tick");
    }
}

/// A link of 0 is none, by each way to lay a clip: the clip is linked with nothing, two on a track are not linked with
/// each other, and the whole passes its checks.
#[test]
fn a_link_of_nothing_is_none() {
    let it = Three::new();
    let clip = || Clip { link: Some(LinkId(0)), ..cut(it.clock, it.media, FILM, 5, 2) };
    let mut laid = it.timeline.clone();
    laid.lay(it.id, it.track, [clip().into(), clip().into()]).expect("laid");
    let (sequence, clips_laid) = (it.id, vec![(it.track, clip())]);
    let over = Edit::Overwrite { sequence, at: 0, clips: clips_laid.clone() };
    let insert = Edit::Insert { sequence, at: it.clock.frames(5), clips: clips_laid };
    let edited = |edits: &[Edit]| it.timeline.edited(edits).expect("made").0;
    let (one, other) = (edited(std::slice::from_ref(&over)), edited(std::slice::from_ref(&insert)));
    for timeline in [laid, one, other, edited(&[over, insert])] {
        assert_eq!(timeline.check(), Ok(()));
        assert!(clips(&timeline, it.id, it.track).iter().all(|it| it.link.is_none()));
    }
}

/// A clip laid with markers of its own, in any order and with no ids: they are put in order and each given one, as the
/// clip is, by either way to lay it; and two of one id are refused.
#[test]
fn a_clip_is_laid_with_its_markers() {
    let it = Three::new();
    let with = |ids: [u64; 3]| {
        let marker = |(n, id): (usize, u64)| Marker { id: MarkerId(id), ..Marker::new([9, -4, 2][n], "m") };
        let markers = ids.into_iter().enumerate().map(marker).collect();
        Clip { markers, ..cut(it.clock, it.media, FILM, 0, 1) }
    };
    let over = |clip| Edit::Overwrite { sequence: it.id, at: 0, clips: vec![(it.track, clip)] };
    let mut laid = it.timeline.clone();
    laid.lay(it.id, it.track, [with([0, 700, 0]).into()]).expect("laid");
    for timeline in [laid.clone(), it.timeline.edited(&[over(with([0, 700, 0]))]).expect("laid").0] {
        assert_eq!(timeline.check(), Ok(()));
        let markers = clips(&timeline, it.id, it.track)[0].markers.clone();
        assert_eq!(markers.iter().map(|it| it.at).collect::<Vec<_>>(), [-4, 2, 9]);
        assert!(markers[0].id == MarkerId(700) && markers[1].id.0 > 700 && markers[2].id.0 > 700, "{markers:?}");
    }
    assert_eq!(it.refused(over(with([0, 700, 700]))).why, TimelineError::MarkerTwice);
    assert_eq!(laid.lay(it.id, it.track, [with([7, 7, 0]).into()]), Err(TimelineError::MarkerTwice));
}

/// A marker at the last tick there may be: what would move it past that is refused, by a finer clock and by a ripple,
/// and it is not left where its sequence could take no other marker.
#[test]
fn no_marker_goes_past_the_limit() {
    let mut it = Three::new();
    let on = On::Sequence(it.id);
    it.made(&[Edit::SetMarker { on, marker: Marker::new(limits::TICKS, "far") }]);
    let finer = Edit::SetClock { sequence: it.id, clock: clock(NTSC) };
    let longer = Edit::Ripple { clip: it.ids[0], edge: Edge::End, by: it.clock.frames(1), alone: true };
    for edit in [finer, longer] {
        assert_eq!(it.refused(edit).why, TimelineError::Length);
    }
    it.made(&[Edit::SetMarker { on, marker: Marker::new(0, "near") }]);
    assert_eq!(it.timeline.check(), Ok(()));
}

/// A track that crosses two clips at once counts for two layers, so nesting through transitions is held to its limit.
#[test]
fn a_transition_counts_for_two_layers() {
    let clock = clock(FILM);
    let mut timeline = Timeline::new();
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    let mut source = Source::Media(media);
    for level in 1..=12 {
        let id = timeline.add_sequence("s", clock).expect("a sequence");
        let track = timeline.add_track(id, Kind::Pictures, "V").expect("a track");
        let clip = Clip::new(source, RationalTime::new(10, 24), clock.frames(20));
        let cross = Transition::new("x", clock.frames(4), clock.frames(4));
        let laid = timeline.lay(id, track, [clip.clone().into(), Clip { opens: Some(cross), ..clip }.into()]);
        // 2, 6, 14: twice what is inside and one more.
        if 2 * ((1u64 << level) - 1) > 4_096 {
            assert_eq!(laid, Err(TimelineError::TooManyLayers(id)), "level {level}");
            return;
        }
        laid.expect("within the limit");
        source = Source::Sequence(id);
    }
    panic!("twelve levels were let in");
}

/// A move is one edit: the clip lifted from one place and laid in another, the same clip, its linked sound with it.
#[test]
fn a_move_is_one_edit() {
    let mut it = Three::new();
    let by = |n| Three::new().clock.frames(n);
    let [first, second, third] = it.ids;
    let said = it.made(&[
        Edit::AddTrack { sequence: it.id, kind: Kind::Pictures, name: "V2".into() },
        Edit::AddTrack { sequence: it.id, kind: Kind::Sound, name: "A1".into() },
    ]);
    let (above, sound) = (said.tracks[0], said.tracks[1]);
    let heard = cut(it.clock, it.media, FILM, 20, 10);
    let laid = it.made(&[Edit::Overwrite { sequence: it.id, at: 0, clips: vec![(sound, heard)] }]).clips[0];
    it.made(&[Edit::Link { clips: vec![first, laid] }]);
    let places = |it: &Three, track| -> Vec<(ClipId, i64, i64)> {
        let items = &it.timeline.sequence(it.id).and_then(|it| it.track(track)).expect("the track").items;
        let clips = items.iter().filter_map(|(at, item)| Some((item.clip()?.id, at / by(1), item.length() / by(1))));
        clips.collect()
    };
    let (track, alone) = (it.track, false);
    // Along its own track, over part of itself and of the next.
    let mut along = Three { timeline: it.timeline.clone(), ..it };
    assert_eq!(along.made(&[Edit::Move { clip: first, to: None, by: by(4), alone }]), Said::default());
    assert_eq!(places(&along, track), [(first, 4, 10), (second, 14, 6), (third, 20, 10)]);
    assert_eq!(places(&along, sound), [(laid, 4, 10)], "what is linked goes as far");
    // To the track above, over the whole of another: that one is gone, and is said.
    let mut up = Three { timeline: along.timeline.clone(), ..it };
    up.made(&[Edit::Move { clip: second, to: Some(above), by: 0, alone }]);
    assert_eq!((places(&up, track).len(), places(&up, above)), (2, vec![(second, 14, 6)]));
    let said = up.made(&[Edit::Move { clip: third, to: Some(above), by: by(-10), alone }]);
    assert_eq!((said.gone, places(&up, above)), (vec![second], vec![(third, 10, 10)]));
    // Refused as a move: with the room there is, or why the track has no place for it.
    let refused = it.refused(Edit::Move { clip: third, to: None, by: by(-21), alone });
    let (asked, room) = (by(21), by(20));
    assert_eq!(refused.why, TimelineError::MovedBeforeStart { clip: third, asked, room });
    let refused = it.refused(Edit::Move { clip: first, to: Some(sound), by: by(40), alone: true });
    let why = Box::new(TimelineError::LinkedOnOneTrack(sound));
    assert_eq!(refused.why, TimelineError::NoMove { clip: first, track: sound, why });
    // Onto the track of one it is linked with, though it would lie on that one whole and leave one clip there.
    let twin = vec![(above, cut(it.clock, it.media, FILM, 70, 10))];
    let mut twins = Three { timeline: it.timeline.clone(), ..it };
    let twin = twins.made(&[Edit::Overwrite { sequence: it.id, at: by(20), clips: twin }]).clips[0];
    twins.made(&[Edit::Link { clips: vec![third, twin] }]);
    let refused = twins.refused(Edit::Move { clip: third, to: Some(above), by: 0, alone });
    let why = Box::new(TimelineError::LinkedOnOneTrack(above));
    assert_eq!(refused.why, TimelineError::NoMove { clip: third, track: above, why });
    let mut silent = it.timeline.clone();
    let media = silent.add_media(Media::of_pictures("silent", FILM, None)).expect("media");
    silent.lay(it.id, above, [cut(it.clock, media, FILM, 0, 5).into()]).expect("laid");
    let clip = clips(&silent, it.id, above)[0].id;
    let refused = silent.edited(&[Edit::Move { clip, to: Some(sound), by: 0, alone }]).expect_err("no sound");
    assert_eq!(
        refused.to_string(),
        format!("The {clip} cannot be moved to the {sound}: The {media} has no sound, so it has no place there.")
    );
    for far in [i64::MIN, i64::MAX] {
        it.refused(Edit::Move { clip: first, to: None, by: far, alone });
    }
    assert!(matches!(
        it.refused(Edit::Move { clip: first, to: None, by: 5, alone }).why,
        TimelineError::NotWhole { .. }
    ));
}

/// A fade goes with the clip that is moved, unless it comes to stand beside another; a dissolve stays behind.
#[test]
fn a_move_takes_its_fades_with_it() {
    let mut it = Three::dissolved();
    let by = |n| Three::new().clock.frames(n);
    let [first, second, third] = it.ids;
    it.made(&[it.set(2, Edge::End, 3, 0), it.set(0, Edge::Start, 0, 2)]);
    let mut away = Three { timeline: it.timeline.clone(), ..it };
    let said = away.made(&[Edit::Move { clip: third, to: None, by: by(5), alone: true }]);
    assert_eq!((said, away.kept(2)), (Said::default(), (false, true)));
    let said = away.made(&[Edit::Move { clip: second, to: None, by: by(2), alone: true }]);
    assert_eq!((said.transitions, away.kept(1)), (vec![(second, Edge::Start)], (false, false)));
    // Put right after the third, the first's fade in from nothing would be a dissolve from it.
    let said = away.made(&[Edit::Move { clip: first, to: None, by: by(35), alone: true }]);
    assert_eq!(said.transitions, [(third, Edge::End), (first, Edge::Start)]);
    assert_eq!((away.kept(0), away.kept(2)), ((false, false), (false, false)));
}
