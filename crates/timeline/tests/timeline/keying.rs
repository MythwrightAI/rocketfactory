//! Keys and what is between them, and effects, through every edit that could move one against the picture.

use std::collections::BTreeMap;
use std::sync::Arc;

use rocketfactory_core::time::FrameRate;
use rocketfactory_core::{Curve, RationalTime, Rgba};
use rocketfactory_timeline::{
    Clip, ClipId, Clock, Edge, Edit, Effect, EffectId, Key, Keys, Leaves, Media, Param, SequenceId, Setting, Source,
    Timeline, TimelineError, TrackId, Transition, limits,
};

use crate::{NTSC, Noise, clips, clock, cut, one, speed};

const FILM: FrameRate = FrameRate::integer(24);

fn key(at: i64, value: f64, leaves: Leaves) -> Key {
    Key { at, value: Setting::Number(value), leaves }
}

fn keys(of: &[Key]) -> Keys {
    Keys::new(of).expect("keys")
}

fn number(setting: &Setting) -> f64 {
    let Setting::Number(it) = setting else { panic!("{setting:?} is no number") };
    *it
}

/// A clip of a hundred frames at 24 with one effect, whose one setting is keyed.
struct Keyed {
    timeline: Timeline,
    clock: Clock,
    id: SequenceId,
    track: TrackId,
    clip: ClipId,
    effect: EffectId,
}

impl Keyed {
    fn new() -> Self {
        let clock = clock(FILM);
        let (mut timeline, id, track) = one(clock);
        let media = timeline.add_media(Media::of_pictures("m", FILM, Some(1_000))).expect("media");
        timeline.lay(id, track, [cut(clock, media, FILM, 200, 100).into()]).expect("laid");
        let clip = clips(&timeline, id, track)[0].id;
        let of =
            [(10, 0.0, Leaves::EASE), (40, 1.0, Leaves::Held), (60, 0.25, Leaves::Straight), (90, 2.0, Leaves::Held)];
        let of = of.map(|(at, value, leaves)| key(clock.frames(at), value, leaves));
        let effect = Effect::new("video.opacity").with("amount", Param::Keyed(keys(&of)));
        let (timeline, said) = timeline.edited(&[Edit::SetEffect { clip, effect, place: None }]).expect("put");
        Self { timeline, clock, id, track, clip, effect: said.effects[0] }
    }

    fn made(&mut self, edits: &[Edit]) {
        self.timeline = self.timeline.edited(edits).expect("made").0;
    }

    /// The setting on screen at each of the first `count` frames, none where there is no clip.
    fn on(&self, count: i64) -> Vec<Option<f64>> {
        let at = |n| {
            let layers = self.timeline.shown(self.id, n).expect("shown");
            let set = layers.first()?.effects().next().expect("the effect");
            assert_eq!((set.effect.handle.as_ref(), set.settings[0].0), ("video.opacity", "amount"));
            Some(number(&set.settings[0].1))
        };
        (0..count).map(at).collect()
    }
}

/// Held, straight and along a curve; before the first key and after the last the nearest holds.
#[test]
fn between_two_keys_the_first_says_how() {
    let it = keys(&[key(10, 1.0, Leaves::Held), key(20, 5.0, Leaves::Straight), key(40, 9.0, Leaves::Straight)]);
    let at = |at| number(&it.at(at));
    assert_eq!([i64::MIN, 0, 10, 19].map(at), [1.0; 4], "a hold never shows what is between");
    assert_eq!([20, 25, 30, 39].map(at), [5.0, 6.0, 7.0, 8.8]);
    assert_eq!([40, 41, i64::MAX].map(at), [9.0; 3], "the last says nothing of after");
}

/// A curve against the same cubic drawn by its parameter: at four hundred places along each of two hundred random
/// curves, the value at a time is the value the drawing has there. Its ends are its keys whatever its handles are.
#[test]
fn a_curve_is_the_cubic_its_handles_draw() {
    let mut noise = Noise(51);
    const LONG: i64 = 1 << 40;
    for round in 0..200 {
        let mut part = |low: f64, high: f64| low + (high - low) * noise.below(1_001) as f64 / 1_000.0;
        let handles = match round {
            0 => [0.0, 1.0, 1.0, 0.0],
            1 => [1.0, 0.0, 0.0, 1.0],
            2 => [0.0, 0.0, 0.0, 0.0],
            3 => [1.0, 1.0, 1.0, 1.0],
            _ => [part(0.0, 1.0), part(-1.5, 2.5), part(0.0, 1.0), part(-1.5, 2.5)],
        };
        let it = keys(&[key(0, 0.0, Leaves::Curve(handles)), key(LONG, 1.0, Leaves::Held)]);
        assert_eq!((number(&it.at(0)), number(&it.at(LONG))), (0.0, 1.0));
        for n in 1..400 {
            let t = f64::from(n) / 400.0;
            let axis = |a: f64, b: f64| ((1.0 + 3.0 * a - 3.0 * b) * t + 3.0 * b - 6.0 * a) * t * t + 3.0 * a * t;
            let (x, y) = (axis(handles[0], handles[2]), axis(handles[1], handles[3]));
            let found = number(&it.at((x * LONG as f64).round() as i64));
            // Where the curve stands upright in time, a hair of time is much of the value.
            let slope = |t: f64| {
                let u = 1.0 - t;
                3.0 * u * u * handles[0] + 6.0 * u * t * (handles[2] - handles[0]) + 3.0 * t * t * (1.0 - handles[2])
            };
            if slope(t) > 1e-3 {
                assert!((found - y).abs() < 1e-6, "{handles:?} at {t}: {found}, not {y}");
            }
        }
    }
    // Whatever handles it has, one whose values are its times is a straight line: so the time is found to the end of it,
    // where the curve stands still in time and where it stands upright among the rest.
    let fifths = [0.0, 0.25, 0.5, 0.75, 1.0];
    for (a, b) in fifths.into_iter().flat_map(|a| fifths.map(|b| (a, b))) {
        let it = keys(&[key(0, 0.0, Leaves::Curve([a, a, b, b])), key(10_000, 1.0, Leaves::Held)]);
        for n in 0..=10_000 {
            let found = number(&it.at(n));
            assert!((found - n as f64 / 10_000.0).abs() < 1e-12, "{a} and {b} at {n}: {found}");
        }
    }
    // Handles on the thirds are a straight line too.
    let thirds = Leaves::Curve([1.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0]);
    let it = keys(&[key(0, 3.0, thirds), key(1_000, 8.0, Leaves::Held)]);
    assert!((0..=1_000).all(|n| (number(&it.at(n)) - (3.0 + n as f64 / 200.0)).abs() < 1e-12));
}

/// A curve that stands upright in time at a key, and the two keys as far apart as any may be: a tick from that key it is
/// where the cubic is, though the search for it begins where the curve is all but flat and its first step goes out past
/// a million million. Kept between its bounds it comes back in time, and without them it does not.
#[test]
fn a_curve_upright_at_a_key_is_found_a_tick_from_it() {
    let far = limits::TICKS;
    for (handles, at, value) in [([0.0, 1.0, 0.0, 1.0], 1 - far, 0.0), ([1.0, 0.0, 1.0, 0.0], far - 1, 1.0)] {
        let it = keys(&[key(-far, 0.0, Leaves::Curve(handles)), key(far, 1.0, Leaves::Held)]);
        // In time the cubic is t * t * t, and a part of 2^42 has gone: t is 2^-14.
        let gone = 1.0 - (1.0 - 1.0 / 16_384.0_f64).powi(3);
        let off = (number(&it.at(at)) - value).abs() - gone;
        assert!(off.abs() < 1e-5, "{handles:?}: {off} from where the cubic is");
    }
}

/// Keys of the most a number may be, and a curve that reaches a thousand times past them: whatever a clip is asked, its
/// setting is a number, as every setting is, and a held key gives its own to the last bit.
#[test]
fn a_setting_is_finite_whatever_its_keys_are() {
    let reach = [Leaves::Curve([0.0, 1_000.0, 1.0, -1_000.0]), Leaves::Curve([1.0, -1_000.0, 0.0, 1_000.0])];
    let ways = [Leaves::Straight, Leaves::EASE, reach[0], reach[1]];
    let numbers = [f64::MAX, f64::MIN, 1e308, -1e308, 1e305, f64::MIN_POSITIVE, 5e-324, 1.0, -0.1, 0.0];
    let places = [-5, 0, 1, 2, 250, 499, 500, 501, 998, 999];
    for a in numbers {
        for b in numbers {
            let it = keys(&[key(0, a, Leaves::Held), key(1_000, b, Leaves::Held)]);
            assert!(places.iter().all(|&at| number(&it.at(at)).to_bits() == a.to_bits()), "{a} held to {b}");
            for leaves in ways {
                let it = keys(&[key(0, a, leaves), key(1_000, b, Leaves::Held)]);
                let set = places.map(|at| number(&it.at(at)));
                assert!(set.iter().all(|it| it.is_finite()), "{a} to {b}, {leaves:?}: {set:?}");
                assert_eq!((set[0], set[1], number(&it.at(1_000))), (a, a, b));
                if leaves == Leaves::Straight {
                    assert!(set.windows(2).all(|it| if a <= b { it[0] <= it[1] } else { it[0] >= it[1] }), "{set:?}");
                    assert!(set.iter().all(|it| (a.min(b)..=a.max(b)).contains(it)), "{a} to {b}: {set:?}");
                }
            }
        }
    }
    // Half way between the most either way is nothing, and not what is no number.
    let it = keys(&[key(0, f64::MIN, Leaves::Straight), key(1_000, f64::MAX, Leaves::Held)]);
    assert_eq!(number(&it.at(500)), 0.0);
    let channels = [f32::MAX, f32::MIN, 1e36, -1e36, f32::from_bits(1), 1.0, 0.0];
    for a in channels {
        for b in channels {
            for leaves in [Leaves::Held, Leaves::Straight, reach[0], reach[1]] {
                let [from, to] = [(0, a), (1_000, b)].map(|(at, it)| Key {
                    at,
                    value: Setting::Colour(Rgba::new(it, 0.5, b, 1.0)),
                    leaves,
                });
                let it = keys(&[from.clone(), to]);
                for at in places {
                    let Setting::Colour(set) = it.at(at) else { panic!("a colour") };
                    assert!(set.to_array().iter().all(|it| it.is_finite()), "{a} to {b}, {leaves:?}: {set:?}");
                    assert!(leaves != Leaves::Held || it.at(at) == from.value);
                }
            }
        }
    }
}

/// The same numbers to the last bit on every machine, WebAssembly's among them: nothing but the four operations is in
/// them. These are what the machine that wrote this test gave.
#[test]
fn a_curves_values_are_the_same_everywhere() {
    let it = keys(&[
        key(0, 0.0, Leaves::EASE),
        key(7, 1.0, Leaves::Curve([0.1, 1.7, 0.3, 1.0])),
        key(19, -3.0, Leaves::Held),
    ]);
    let bits: Vec<u64> = [1, 3, 6, 8, 12, 18].map(|at| number(&it.at(at)).to_bits()).to_vec();
    assert_eq!(bits, GOLDEN, "{:?}", bits.iter().map(|it| f64::from_bits(*it)).collect::<Vec<_>>());
}

const GOLDEN: [u64; 6] = [
    4_586_055_737_602_481_509,
    4_600_488_831_149_234_736,
    4_606_813_986_514_599_465,
    13_835_503_296_353_603_185,
    13_838_465_667_660_394_624,
    13_837_339_532_941_317_568,
];

/// Numbers and colours have something between; the rest hold until the next, however they are left.
#[test]
fn what_has_nothing_between_holds() {
    let two = |a: Setting, b: Setting| {
        let pair = [a, b].into_iter().zip([0, 10]).map(|(value, at)| Key { at, value, leaves: Leaves::Straight });
        keys(&pair.collect::<Vec<_>>()).at(5)
    };
    let colour = |r, a| Setting::Colour(Rgba::new(r, 0.25, 0.0, a));
    assert_eq!(two(colour(0.0, 1.0), colour(1.0, 0.5)), colour(0.5, 0.75));
    let curve = |y| Setting::Curve(Curve::new(&[(0.0, 0.0), (1.0, y)]).expect("a curve"));
    for (a, b) in [
        (Setting::Flag(false), Setting::Flag(true)),
        (Setting::Text("a".into()), Setting::Text("b".into())),
        (curve(1.0), curve(0.5)),
        (Setting::Time(RationalTime::ZERO), Setting::Time(RationalTime::new(1, 1))),
    ] {
        assert_eq!(two(a.clone(), b), a);
    }
}

/// Trimmed, rippled, split, rolled and slid, a clip has at every picture the setting it had there: its keys are in its
/// own time. Slipped, the settings stay at their places and the picture moves under them.
#[test]
fn no_trim_moves_a_key_against_its_picture() {
    let mut it = Keyed::new();
    let whole = it.on(101);
    assert_eq!((whole[0], whole[10], whole[40], whole[59], whole[75], whole[95]), {
        let some = Some;
        (some(0.0), some(0.0), some(1.0), some(1.0), some(1.125), some(2.0))
    });
    let (clip, alone) = (it.clip, true);
    let by = |n| clock(FILM).frames(n);
    for edit in [
        Edit::Split { clip, at: by(25), alone },
        Edit::Split { clip, at: by(50), alone },
        Edit::Slip { clip, by: RationalTime::new(-70, 24), alone },
    ] {
        let (timeline, _) = it.timeline.edited(std::slice::from_ref(&edit)).expect("made");
        assert_eq!(Keyed { timeline, ..it }.on(101), whole, "{edit:?}");
    }
    let starts = Edit::Trim { clip, edge: Edge::Start, by: by(15), alone };
    let ends = Edit::Trim { clip, edge: Edge::End, by: by(-30), alone };
    it.made(&[starts, ends]);
    let trimmed = it.on(101);
    assert!(
        trimmed.iter().zip(&whole).enumerate().all(|(n, (now, was))| *now == was.filter(|_| (15..70).contains(&n)))
    );
    it.made(&[Edit::Ripple { clip, edge: Edge::Start, by: by(5), alone }]);
    assert_eq!(it.on(101)[15..65], whole[20..70], "the cut came earlier, and each setting with its picture");
    // At another speed they stay as far into what is on screen as they were.
    it.made(&[Edit::SetSpeed { clip, speed: speed(2, 1), stretch: false, alone }]);
    assert_eq!(it.on(101)[15..65], whole[20..70]);
}

/// Where a clip is on before its start or after its end, in a transition, its settings are those of that moment too.
#[test]
fn in_a_transition_each_clip_has_its_own_settings() {
    let mut it = Keyed::new();
    let media = it.timeline.every_media().next().expect("media").0;
    let next = cut(it.clock, media, FILM, 600, 20).trimmed(it.clock.frames(30), it.clock.frames(20));
    let of = [key(0, 0.0, Leaves::Straight), key(it.clock.frames(100), 100.0, Leaves::Held)];
    let param = Param::Keyed(keys(&of));
    let off = Effect { enabled: false, ..Effect::new("video.blur") };
    let effects: Arc<[Effect]> = [off, Effect::new("video.opacity").with("amount", param)].into();
    let turn = Transition::new("video.transition.dissolve", it.clock.frames(5), 0);
    let next = Clip { effects, opens: Some(turn), ..next };
    let edit = Edit::Overwrite { sequence: it.id, at: it.clock.frames(100), clips: vec![(it.track, next)] };
    it.made(&[edit]);
    let layers = it.timeline.shown(it.id, 97).expect("shown");
    let values: Vec<f64> =
        layers.iter().map(|it| number(&it.effects().next().expect("one on").settings[0].1)).collect();
    assert_eq!(values, [2.0, 27.0], "three frames before its start, its head being at 30");
    assert_eq!(layers[1].effects().count(), 1, "one that is off is not among them");
}

/// Effects are put, put over, moved among the others and taken off, and keys on their settings, each by an edit.
#[test]
fn effects_and_keys_are_changed_by_edits() {
    let mut it = Keyed::new();
    let (clip, opacity) = (it.clip, it.effect);
    let put = |effect, place| Edit::SetEffect { clip, effect, place };
    let blur = it.timeline.edited(&[put(Effect::new("video.blur"), None)]).expect("put").1.effects;
    it.made(&[put(Effect::new("video.blur"), None), put(Effect::new("video.grain"), Some(0))]);
    let order = |it: &Keyed| {
        let effects = clips(&it.timeline, it.id, it.track)[0].effects.clone();
        effects.iter().map(|it| it.handle.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(order(&it), ["video.grain", "video.opacity", "video.blur"]);
    let off = Effect { id: blur[0], enabled: false, ..Effect::new("video.blur") };
    it.made(&[put(off.clone(), None)]);
    assert_eq!(order(&it), ["video.grain", "video.opacity", "video.blur"], "put over the one there, in its place");
    let over = Effect { id: opacity, ..Effect::new("video.opacity") };
    let same = Keyed { timeline: it.timeline.edited(&[put(over, None)]).expect("put").0, ..it };
    assert_eq!(order(&same), ["video.grain", "video.opacity", "video.blur"], "though others come after it");
    it.made(&[put(off, Some(0)), put(Effect::new("video.lut"), Some(99))]);
    assert_eq!(order(&it), ["video.blur", "video.grain", "video.opacity", "video.lut"]);
    it.made(&[Edit::RemoveEffect { clip, effect: blur[0] }]);
    assert_eq!(order(&it), ["video.grain", "video.opacity", "video.lut"]);
    let gone = it.timeline.edited(&[Edit::RemoveEffect { clip, effect: blur[0] }]).expect_err("gone").why;
    assert_eq!(gone, TimelineError::NoSuchEffect(blur[0]));

    let frames = |n| clock(FILM).frames(n);
    let name: Arc<str> = "radius".into();
    let set = |at, value| {
        let key = key(frames(at), value, Leaves::Straight);
        Edit::SetKey { clip, effect: opacity, name: name.clone(), key }
    };
    let unset = |at| Edit::RemoveKey { clip, effect: opacity, name: name.clone(), at: frames(at) };
    let radius = |it: &Keyed, at: i64| {
        let effect = clips(&it.timeline, it.id, it.track)[0].effects.iter().find(|it| it.id == opacity).cloned();
        number(&effect.expect("it").params["radius"].at(frames(at)))
    };
    it.made(&[set(20, 4.0)]);
    assert_eq!(radius(&it, 0), 4.0, "one key holds everywhere");
    it.made(&[set(10, 2.0), set(20, 6.0)]);
    assert_eq!((radius(&it, 15), radius(&it, 25)), (4.0, 6.0), "put over the one at its place");
    it.made(&[unset(10), unset(20)]);
    assert_eq!(radius(&it, 15), 6.0, "the last leaves the setting as it was");
    let none = it.timeline.edited(&[unset(20)]).expect_err("none").why;
    assert_eq!(none, TimelineError::NoSuchKey { name: name.clone(), at: frames(20) });
    // A key of another kind is refused: among keys, on a setting that has none, and over the only key there is.
    let odd = |name: &str| {
        let key = Key { value: Setting::Flag(true), ..key(frames(20), 0.0, Leaves::Held) };
        Edit::SetKey { clip, effect: opacity, name: name.into(), key }
    };
    for edits in [vec![odd("amount")], vec![odd("radius")], vec![set(20, 4.0), odd("radius")]] {
        let why = it.timeline.edited(&edits).expect_err("of two kinds").why;
        assert_eq!(why, TimelineError::Keys("One setting's keys are all of one kind."));
    }
}

/// Given another clock, a key is at the same moment where the clock has a tick for it, and the clip is said to be bent
/// where it has not.
#[test]
fn another_clock_keeps_keys_at_their_moments() {
    let it = Keyed::new();
    let whole = it.on(100);
    let (twice, said) = it.timeline.with_clock(it.id, clock(FrameRate::integer(48))).expect("another clock");
    assert!(said.bent.is_empty());
    let twice = Keyed { timeline: twice, ..it };
    let on = twice.on(200);
    assert!((0..100).all(|n| on[2 * n] == whole[n]), "{on:?}");
    // At 96,000 samples there are twice the ticks, and each key is at twice the tick it was.
    let finer = Clock::new(FILM, 96_000).expect("a clock");
    let (finer, said) = twice.timeline.with_clock(it.id, finer).expect("another clock");
    assert!(said.bent.is_empty());
    assert_eq!(Keyed { timeline: finer, ..it }.on(100), whole);
    // 8,000 samples at 24 have 24,000 ticks, half as many, and an odd one is not there.
    let mut odd = Keyed::new();
    let key = key(odd.clock.frames(20) + 1, 0.5, Leaves::Held);
    odd.made(&[Edit::SetKey { clip: odd.clip, effect: odd.effect, name: "amount".into(), key }]);
    let new = Clock::new(FILM, 8_000).expect("a clock");
    let (_, said) = odd.timeline.with_clock(odd.id, new).expect("another clock");
    assert_eq!(said.bent, [odd.clip]);
}

/// A fade that comes up for a hundred frames and drops a tick later, on a clock of half the ticks, where both come to
/// one: the drop goes to the next tick, and the fade is the one it was. Were one of the two let go, all of it would go.
#[test]
fn a_fade_keeps_its_shape_where_two_keys_meet() {
    let mut it = Keyed::new();
    let top = it.clock.frames(90) + 1;
    let fade = [
        key(0, 0.0, Leaves::Straight),
        key(top - 1, 1.0, Leaves::Held),
        key(top, 0.0, Leaves::Held),
        key(top + 1, 0.25, Leaves::Held),
        key(top + 3, 0.5, Leaves::Held),
    ];
    let effect = Effect { id: it.effect, ..Effect::new("video.opacity") };
    it.made(&[Edit::SetEffect {
        clip: it.clip,
        effect: effect.with("amount", Param::Keyed(keys(&fade))),
        place: None,
    }]);
    let was = it.on(100);
    assert_eq!([0, 45, 90, 91].map(|n| was[n]), [0.0, 0.5, 1.0, 0.5].map(Some));
    // 96,000 ticks a second to 48,000 and to 24,000, with what each has to say of it.
    let finer = it.timeline.with_clock(it.id, Clock::new(FILM, 96_000).expect("a clock")).expect("another clock").0;
    for (from, samples, lost) in [(&finer, 48_000, false), (&it.timeline, 24_000, true), (&finer, 24_000, true)] {
        let (changed, said) =
            from.with_clock(it.id, Clock::new(FILM, samples).expect("a clock")).expect("another clock");
        assert_eq!(changed.check(), Ok(()));
        assert_eq!(said.lost, if lost { vec![it.clip] } else { vec![] }, "{samples}: {said:?}");
        let is = Keyed { timeline: changed, clock: it.clock, effect: it.effect, ..it }.on(100);
        assert_eq!(is, was, "{samples}");
    }
}

/// Each key goes to the first tick after the one before it that is less than a tick from where it was. Only where none is
/// left does it take that one's place, and the clip is said to have lost one.
#[test]
fn keys_are_lost_only_where_there_is_no_tick_for_them() {
    let it = Keyed::new();
    // Ten ticks of the old clock are one of the new.
    let new = Clock::new(FILM, 4_800).expect("a clock");
    let cases: [(&[i64], &[i64], &[usize]); 7] = [
        (&[10, 20], &[1, 2], &[]),
        (&[13, 17], &[1, 2], &[]),
        (&[-17, -13], &[-2, -1], &[]),
        (&[13, 17, 19, 21], &[1, 2, 3], &[1]),
        (&[14, 15, 16], &[1, 2], &[1]),
        (&[13, 17, 20], &[1, 2], &[1]),
        (&[1, 2, 3], &[0, 1], &[1]),
    ];
    for (at, want, gone) in cases {
        let set: Vec<_> = at.iter().zip(0..).map(|(&at, n)| key(at, f64::from(n), Leaves::Straight)).collect();
        let effect = Effect { id: it.effect, ..Effect::new("video.opacity") }.with("amount", Param::Keyed(keys(&set)));
        let edit = Edit::SetEffect { clip: it.clip, effect, place: None };
        let (timeline, _) = it.timeline.edited(&[edit]).expect("put");
        let (changed, said) = timeline.with_clock(it.id, new).expect("another clock");
        let effects = clips(&changed, it.id, it.track)[0].effects.clone();
        let Param::Keyed(left) = &effects[0].params["amount"] else { panic!("keys") };
        let left: Vec<_> = left.all().iter().map(|key| (key.at, number(&key.value))).collect();
        let stays = (0..at.len()).filter(|n| !gone.contains(n)).map(|n| n as f64);
        assert_eq!(left, want.iter().copied().zip(stays).collect::<Vec<_>>(), "{at:?}");
        assert_eq!(said.lost, if gone.is_empty() { vec![] } else { vec![it.clip] }, "{at:?}");
        assert_eq!(said.bent.is_empty(), at.iter().all(|it| it % 10 == 0), "{at:?}");
    }
}

/// Keys and settings that cannot be, each refused in a sentence; and one spelling for what is one thing.
#[test]
fn what_is_no_setting_is_refused() {
    let many: Vec<Key> = (0..=limits::KEYS as i64).map(|at| key(at, 0.0, Leaves::Held)).collect();
    let curve = |handles| key(0, 0.0, Leaves::Curve(handles));
    for of in [
        &[][..],
        &many,
        &[key(5, 0.0, Leaves::Held), key(5, 1.0, Leaves::Held)],
        &[key(5, 0.0, Leaves::Held), key(i64::MIN, 1.0, Leaves::Held)],
        &[key(i64::MIN, 0.0, Leaves::Held)],
        &[key(limits::TICKS + 1, 0.0, Leaves::Held)],
        &[curve([-0.1, 0.0, 1.0, 1.0])],
        &[curve([0.0, 0.0, 1.1, 1.0])],
        &[curve([f64::NAN, 0.0, 1.0, 1.0])],
        &[curve([0.0, f64::INFINITY, 1.0, 1.0])],
        &[curve([0.0, 0.0, 1.0, f64::NAN])],
        &[key(0, 0.0, Leaves::Held), Key { value: Setting::Flag(true), ..key(1, 0.0, Leaves::Held) }],
    ] {
        let Err(TimelineError::Keys(why)) = Keys::new(of) else { panic!("{of:?} were keys") };
        assert!(why.ends_with('.'), "{why}");
    }
    assert!(Keys::new(&many[..limits::KEYS]).is_ok());
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(Keys::new(&[key(0, value, Leaves::Held)]), Err(TimelineError::NotANumber));
    }

    let it = Keyed::new();
    let put = |effect| it.timeline.edited(&[Edit::SetEffect { clip: it.clip, effect, place: None }]);
    let fixed = |setting| Effect::new("x").with("y", Param::Fixed(setting));
    let bad = Rgba::new(0.0, f32::NAN, 0.0, 1.0);
    for setting in [Setting::Number(f64::NAN), Setting::Colour(bad)] {
        assert_eq!(put(fixed(setting)).expect_err("no number").why, TimelineError::NotANumber);
    }
    let long = "n".repeat(limits::TEXT + 1);
    for effect in [
        Effect::new(&long),
        fixed(Setting::Text(long.as_str().into())),
        Effect::new("x").with(&long, Param::Fixed(Setting::Flag(true))),
    ] {
        assert!(matches!(put(effect).expect_err("too long").why, TimelineError::TooMany { .. }));
    }
    let params: BTreeMap<Arc<str>, _> =
        (0..=limits::PARAMS).map(|n| (n.to_string().into(), Param::Fixed(Setting::Flag(true)))).collect();
    let many = put(Effect { params, ..Effect::new("x") }).expect_err("too many settings").why;
    assert!(matches!(many, TimelineError::TooMany { .. }));

    // Nothing below zero is nothing, and an instant is in its lowest terms.
    let settings = |timeline: &Timeline| {
        let effects = clips(timeline, it.id, it.track)[0].effects.clone();
        format!("{:?}", effects.last().expect("it").params)
    };
    for (a, b) in [
        (Setting::Number(-0.0), Setting::Number(0.0)),
        (Setting::Colour(Rgba::new(-0.0, 0.0, -0.0, 1.0)), Setting::Colour(Rgba::new(0.0, 0.0, 0.0, 1.0))),
        (Setting::Time(RationalTime::new(2, 4)), Setting::Time(RationalTime::new(1, 2))),
    ] {
        assert_eq!(settings(&put(fixed(a)).expect("put").0), settings(&put(fixed(b)).expect("put").0));
    }
}

/// Laid with effects and markers of its own, a clip is given the ids it has not; two things of one id are refused.
#[test]
fn a_clip_is_laid_with_its_effects() {
    let clock = clock(NTSC);
    let (mut timeline, id, track) = one(clock);
    let media = timeline.add_media(Media::of_pictures("m", NTSC, None)).expect("media");
    let with = |ids: [u64; 2]| {
        let effects = ids.map(|id| Effect { id: EffectId(id), ..Effect::new("x") });
        Clip { effects: effects.into(), ..Clip::new(Source::Media(media), RationalTime::ZERO, clock.frame()) }
    };
    timeline.lay(id, track, [with([0, 0]).into(), with([500, 0]).into()]).expect("laid");
    let ids: Vec<Vec<u64>> =
        clips(&timeline, id, track).iter().map(|it| it.effects.iter().map(|it| it.id.0).collect()).collect();
    assert!(ids[0][0] != 0 && ids[0][0] != ids[0][1] && ids[1][0] == 500 && ids[1][1] > 500, "{ids:?}");
    assert_eq!(timeline.lay(id, track, [with([7, 7]).into()]), Err(TimelineError::EffectTwice));
}
