use rocketfactory_core::RationalTime;
use rocketfactory_core::time::{FrameRate, Rate};
use rocketfactory_timeline::{Clip, Clock, MediaId, Ramp, Source, Speed, SpeedKey, TimelineError, limits};

use crate::{NTSC, Noise, at, clock, speed};

fn clip(start: RationalTime, speed: Speed) -> Clip {
    Clip::new(Source::Media(MediaId(1)), start, 1).with_speed(speed)
}

fn key(at: i64, speed: i32, straight: bool) -> SpeedKey {
    SpeedKey { at, speed, straight }
}

fn ramp(keys: &[SpeedKey]) -> Speed {
    Speed::Ramp(Ramp::new(keys).expect("a ramp"))
}

/// The frames shown at each of `ticks`, in order.
fn run(clip: &Clip, clock: Clock, ticks: impl IntoIterator<Item = i64>, asked: FrameRate) -> Vec<i64> {
    ticks.into_iter().map(|into| clip.place(clock, into, asked).expect("a place")).collect()
}

#[test]
fn at_its_own_rate_every_frame_is_shown_once() {
    for (num, den) in [(24_000, 1001), (24, 1), (30_000, 1001), (60, 1)] {
        let rate = FrameRate::new(num, den);
        let clock = clock(rate);
        let hour = rate.rounded() * 3600;
        let clip = clip(at(100, rate), speed(1, 1));
        let shown = run(&clip, clock, (0..hour).map(|n| clock.frames(n)), rate);
        assert!(shown.iter().copied().eq(100..100 + hour), "{rate}");
    }
}

/// Backwards from the end of a source's hundredth frame: the hundredth, and each before it, once each.
#[test]
fn backwards_every_frame_is_shown_once_in_the_other_order() {
    let clock = clock(NTSC);
    let shown = run(&clip(at(100, NTSC), speed(-1, 1)), clock, (0..100).map(|n| clock.frames(n)), NTSC);
    assert!(shown.iter().copied().eq((0..100).rev()), "{shown:?}");
    // The same of a reversed ramp that is as fast all along.
    let steady = ramp(&[key(0, -1000, true), key(clock.frames(50), -1000, false)]);
    assert_eq!(run(&clip(at(100, NTSC), steady), clock, (0..100).map(|n| clock.frames(n)), NTSC), shown);
}

/// Each source frame is up for as many frames as the rates ask, never one more or less than the ratio's neighbours,
/// and none is passed over where the source is the slower.
#[test]
fn rates_that_do_not_divide_repeat_frames_evenly() {
    for (source, sequence) in
        [((24, 1), NTSC), ((24_000, 1001), NTSC), ((24, 1), FrameRate::integer(60)), ((25, 1), NTSC)]
    {
        let source = FrameRate::new(source.0, source.1);
        let clock = clock(sequence);
        let shown = run(&clip(RationalTime::ZERO, speed(1, 1)), clock, (0..200_000).map(|n| clock.frames(n)), source);
        let most = (sequence.fps() / source.fps()).ceil() as usize;
        let mut ups = shown.chunk_by(|a, b| a == b).map(<[i64]>::len).collect::<Vec<_>>();
        ups.pop();
        assert!(ups.iter().all(|&up| up == most || up == most - 1), "{source} in {sequence}");
        assert!(shown.windows(2).all(|pair| pair[1] - pair[0] <= 1), "{source} in {sequence} passes over a frame");
    }
    // 24 in 30: the fourth of each four is up twice.
    let clock = clock(FrameRate::integer(30));
    let shown =
        run(&clip(RationalTime::ZERO, speed(1, 1)), clock, (0..11).map(|n| clock.frames(n)), FrameRate::integer(24));
    assert_eq!(shown, [0, 0, 1, 2, 3, 4, 4, 5, 6, 7, 8]);
}

/// Sound at 44,100 in a sequence of 48,000, an hour in: the sample is the floor of the exact ratio, with no drift.
#[test]
fn sound_of_another_rate_does_not_drift() {
    let clock = clock(NTSC);
    let clip = clip(RationalTime::new(7, 44_100), speed(1, 1));
    for n in (0..3600 * 48_000).step_by(99_991) {
        let heard = clip.place(clock, n * clock.sample(), FrameRate::integer(44_100)).expect("a place");
        assert_eq!(heard, 7 + n * 147 / 160, "sample {n}");
    }
}

/// A telephone's film keeps time in ticks, and its frames have no one rate. Asked in those ticks, every frame on
/// screen is the one whose own time had begun and whose next had not.
#[test]
fn a_source_of_no_one_rate_is_asked_in_its_own_ticks() {
    let mut noise = Noise(3);
    let mut begins = vec![0i64];
    while begins.len() < 2_000 {
        // Around 30 a second in ticks of 90,000, some long where the light was poor.
        let long = if noise.below(20) == 0 { 6_000 } else { 0 };
        begins.push(begins[begins.len() - 1] + noise.within(2_900, 3_100) + long);
    }
    let (clock, ticks) = (clock(NTSC), FrameRate::integer(90_000));
    let clip = clip(RationalTime::ZERO, speed(1, 1));
    for n in 0..1_900 {
        let tick = clip.place(clock, clock.frames(n), ticks).expect("a place");
        let frame = begins.partition_point(|&begin| begin <= tick) - 1;
        // The moment n × 1001/30000 against begin/90000, over one denominator.
        let moment = n * 1001 * 3;
        assert!(begins[frame] <= moment && moment < begins[frame + 1], "frame {n}");
    }
}

/// A ramp against its integral summed over every tick, the speed taken at the middle of each, which is exact where
/// the speed is straight: on random ramps, through turns and freezes, at rates that do not divide.
#[test]
fn a_ramp_is_where_the_sum_of_its_speeds_says() {
    let mut noise = Noise(17);
    let clock = Clock::new(FrameRate::integer(24), 24).expect("a clock of few ticks");
    assert_eq!(clock.hz(), 24);
    for round in 0..300 {
        let mut keys = vec![key(0, noise.within(-3000, 3000) as i32, noise.below(2) == 0)];
        for _ in 0..noise.below(5) {
            let last = keys[keys.len() - 1].at;
            let speed = if noise.below(4) == 0 { 0 } else { noise.within(-3000, 3000) as i32 };
            keys.push(key(last + noise.within(1, 9), speed, noise.below(3) > 0));
        }
        // One denominator for every tick's speed: twice every segment's length, multiplied.
        let over: i128 = keys.windows(2).map(|pair| 2 * i128::from(pair[1].at - pair[0].at)).product::<i128>() * 2;
        let speed_in = |tick: i64| -> i128 {
            let i = keys.partition_point(|key| key.at <= tick).max(1) - 1;
            let from = i128::from(keys[i].speed);
            match keys.get(i + 1) {
                Some(next) if keys[i].straight && tick >= 0 => {
                    let twice = 2 * i128::from(next.at - keys[i].at);
                    from * over
                        + (i128::from(next.speed) - from) * i128::from(2 * (tick - keys[i].at) + 1) * (over / twice)
                }
                _ => from * over,
            }
        };
        let (first, per) = (noise.within(-500, 500), noise.within(1, 97));
        let clip = clip(RationalTime::new(first, per), ramp(&keys));
        let asked = FrameRate::new(noise.within(1, 200), noise.within(1, 13));
        let mut sum = 0i128;
        for into in 0..60 {
            // asked × (first/per + sum/(over × 1000 × 24)), over one denominator, and half a tick further on to see
            // which side of a boundary the moment is.
            let place = |sum: i128| {
                let of = over * 24_000;
                let top = i128::from(asked.num()) * (i128::from(first) * of + sum * i128::from(per));
                (top, i128::from(asked.den()) * i128::from(per) * of)
            };
            let (top, of) = place(sum);
            let shown = clip.place(clock, into, asked).expect("a place");
            let whole = top.div_euclid(of) as i64;
            if top.rem_euclid(of) != 0 {
                assert_eq!(shown, whole, "round {round} at {into}: {keys:?}");
            } else {
                assert!(shown == whole || shown == whole - 1, "round {round} at {into}: {keys:?}");
            }
            sum += speed_in(into);
        }
    }
}

/// On a boundary between two frames the frame after the moment is shown: forwards the later, backwards the earlier,
/// turning by where it turns to, and a freeze the one that was up.
#[test]
fn on_a_boundary_the_way_it_runs_decides() {
    let rate = FrameRate::integer(24);
    let clock = Clock::new(rate, 24).expect("a clock");
    let ten = at(10, rate);
    let first = |keys: &[SpeedKey]| clip(ten, ramp(keys)).place(clock, 0, rate).expect("a place");
    assert_eq!(first(&[key(0, 1000, true), key(5, 2000, false)]), 10);
    assert_eq!(first(&[key(0, -1000, true), key(5, 2000, false)]), 9);
    assert_eq!(first(&[key(0, 0, true), key(5, 1000, false)]), 10, "about to go forwards");
    assert_eq!(first(&[key(0, 0, true), key(5, -1000, false)]), 9, "about to go backwards");
    assert_eq!(first(&[key(0, 0, false), key(5, -1000, false)]), 10, "still, and come from nowhere");
    // Forwards to a boundary and held there: the last frame shown goes on, and the next never appears.
    let held = clip(RationalTime::ZERO, ramp(&[key(0, 1000, false), key(4, 0, false)]));
    assert_eq!(run(&held, clock, 0..8, rate), [0, 1, 2, 3, 3, 3, 3, 3]);
    // Backwards to a boundary and held there: the frame shown last goes on, and the one before it never appears.
    let held = clip(ten, ramp(&[key(0, -1000, false), key(4, 0, false)]));
    assert_eq!(run(&held, clock, 0..8, rate), [9, 8, 7, 6, 6, 6, 6, 6]);
    // Held, then on again: none lost and none shown twice but by the hold.
    let on = clip(RationalTime::ZERO, ramp(&[key(0, 1000, false), key(3, 0, false), key(5, 1000, false)]));
    assert_eq!(run(&on, clock, 0..9, rate), [0, 1, 2, 2, 2, 3, 4, 5, 6]);
}

/// A trim moves the head alone, so a thousand of them, each undone or not, leave the source's instant as it was.
#[test]
fn a_thousand_trims_leave_the_instant_as_it_was() {
    let mut noise = Noise(23);
    let clock = clock(NTSC);
    let start = RationalTime::new(1001 * 977, 24_000);
    let mut clip = clip(start, speed(24, 25)).trimmed(0, clock.frames(500));
    let shown = run(&clip, clock, (0..400).map(|n| clock.frames(n)), NTSC);
    for _ in 0..1_000 {
        let by = clock.frames(noise.within(-40, 40));
        clip = clip.clone().trimmed(clip.head + by, clip.length - by);
    }
    assert_eq!(clip.start, start);
    let moved = -clip.head;
    assert_eq!(run(&clip, clock, (0..400).map(|n| clock.frames(n) + moved), NTSC), shown);
}

/// A thousand changes of speed, trims between them: the frame at the head is always the one that was there, or turned
/// about the one that was at the end; the instant is exact, and what it is written at never passes the sequence's rate
/// times a thousand.
#[test]
fn a_thousand_changes_of_speed_keep_the_frame_and_the_fraction() {
    let mut noise = Noise(29);
    let (clock, film) = (clock(NTSC), FrameRate::NTSC_FILM);
    let mut clip = clip(at(50_000, film), speed(1, 1)).trimmed(0, clock.frames(50));
    let mut way = 1;
    for n in 0..1_000 {
        let to = [-1, 1][noise.below(2) as usize];
        let turned = to != way;
        let Speed::Constant(rate) = clip.speed else { panic!("a constant speed") };
        let edge = clip.head + if turned { clip.length } else { 0 };
        let shown = clip.place(clock, if turned { clip.length - 1 } else { 0 }, film).expect("a place");
        let (sped, rounded) = clip.sped(clock, speed(to * noise.within(1, 3000), 1000), film).expect("sped");
        assert!(!rounded, "change {n}");
        assert!(sped.start.rate() <= 30_000 * 1000, "change {n}: {}", sped.start);
        assert_eq!(sped.place(clock, 0, film).expect("a place"), shown, "change {n}");
        assert_eq!(sped.start, clip.start.plus(clock.time(edge).scaled(rate)), "change {n}");
        clip = sped.trimmed(clock.frames(noise.within(-20, 20)), clock.frames(50));
        way = to;
    }
}

/// Speeds written as finely as they may be, each of another denominator, would need a longer fraction than is kept.
/// The clip is then put to the start of the frame its head shows, and that is said.
#[test]
fn past_the_longest_fraction_the_head_goes_to_the_start_of_its_frame() {
    let (clock, film) = (clock(NTSC), FrameRate::NTSC_FILM);
    let mut clip = clip(at(1_000, film), speed(1, 1));
    let mut rounded = 0;
    for (n, den) in [99_991, 99_989, 99_971, 99_961, 99_929, 99_923].into_iter().enumerate() {
        let before = clip.place(clock, 0, film).expect("a place");
        let (sped, put) = clip.sped(clock, speed(den - 1, den), film).expect("sped");
        assert!(sped.start.rate() <= limits::SOURCE_RATE, "change {n}");
        assert_eq!(sped.place(clock, 0, film).expect("a place"), before, "change {n}");
        if put {
            rounded += 1;
            assert_eq!(sped.start, at(before, film), "change {n}");
        }
        clip = sped.trimmed(clock.frames(7), clock.frames(100));
    }
    assert!(rounded > 0, "the fractions were never too long, so this showed nothing");
}

/// A clip whose instant at the head is too fine to keep, by the denominators of the speeds it has had.
fn too_fine(clock: Clock, film: FrameRate) -> Clip {
    let mut clip = clip(at(1_000, film), speed(1, 1));
    for den in [99_991, 99_989] {
        clip = clip.sped(clock, speed(den - 1, den), film).expect("sped").0.trimmed(clock.frames(7), clock.frames(100));
    }
    clip
}

/// Put to the edge of a frame, a clip shows that frame, whichever way it then runs: the one at its head, or turned
/// about the one at its end. Backwards it begins at the frame's end, and so does a ramp that begins at nothing and goes
/// backwards.
#[test]
fn put_to_a_frames_edge_the_head_shows_that_frame_either_way() {
    let (clock, film) = (clock(NTSC), FrameRate::NTSC_FILM);
    let fine = too_fine(clock, film);
    let [shown, last] = [0, fine.length - 1].map(|into| fine.place(clock, into, film).expect("a place"));
    let to = |speeds: [i32; 2]| ramp(&[key(0, speeds[0], true), key(clock.frames(50), speeds[1], false)]);
    for (speed, edge) in [
        (speed(1, 1), shown),
        (speed(-1, 1), last + 1),
        (speed(0, 1), shown),
        (to([500, 2000]), shown),
        (to([-500, 2000]), last + 1),
        (to([0, 2000]), shown),
        (to([0, -2000]), last + 1),
    ] {
        let (sped, put) = fine.sped(clock, speed.clone(), film).expect("sped");
        assert!(put, "{speed:?}: the instant was kept, so this showed nothing");
        assert_eq!(sped.place(clock, 0, film), Ok(if edge > last { last } else { shown }), "{speed:?}");
        assert_eq!(sped.start, at(edge, film), "{speed:?}");
    }
}

/// Backwards and come to a boundary between two frames, a clip shows the earlier. Frozen there it still does, though
/// the instant held would show the later; anywhere else the instant is kept.
#[test]
fn a_reversed_clip_is_frozen_on_the_frame_it_shows() {
    let clock = clock(NTSC);
    let back = clip(at(100, NTSC), speed(-1, 1)).trimmed(clock.frames(3), clock.frames(20));
    assert_eq!(back.place(clock, 0, NTSC), Ok(96));
    let still = ramp(&[key(0, 0, false), key(clock.frames(2), 1000, false)]);
    for speed in [speed(0, 1), still] {
        let (frozen, put) = back.sped(clock, speed, NTSC).expect("frozen");
        assert_eq!((frozen.place(clock, 0, NTSC), frozen.start, put), (Ok(96), at(96, NTSC), true));
    }
    // Half way through a frame there is nothing to choose between.
    let half = Clip { start: RationalTime::new(2 * 1001 * 100 + 1001, 60_000), ..back.clone() };
    let (frozen, put) = half.sped(clock, speed(0, 1), NTSC).expect("frozen");
    assert_eq!((frozen.place(clock, 0, NTSC), put), (half.place(clock, 0, NTSC), false));
    assert_eq!(frozen.start, RationalTime::new(2 * 1001 * 97 + 1001, 60_000));
    // Turned about, it starts from the boundary it ended on, and shows the same frames.
    let (turned, put) = back.sped(clock, speed(1, 1), NTSC).expect("turned");
    assert_eq!((turned.start, turned.place(clock, 0, NTSC), put), (at(77, NTSC), Ok(77), false));
}

/// Frozen and run backwards again and again, a reversed clip stays on its frame, and comes back to the instant it was at.
#[test]
fn a_freeze_left_backwards_stays_on_its_frame() {
    let clock = clock(NTSC);
    let mut clip = clip(at(100, NTSC), speed(-1, 1)).trimmed(0, clock.frames(20));
    for round in 0..5 {
        assert_eq!(clip.place(clock, 0, NTSC), Ok(99), "round {round}");
        assert_eq!(clip.start, at(100, NTSC), "round {round}");
        let (still, put) = clip.sped(clock, speed(0, 1), NTSC).expect("frozen");
        assert_eq!((still.place(clock, 0, NTSC), still.start, put), (Ok(99), at(99, NTSC), true), "round {round}");
        // Forwards from the freeze there is nothing to put right.
        let (on, put) = still.sped(clock, speed(1, 1), NTSC).expect("run");
        assert_eq!((on.place(clock, 0, NTSC), on.start, put), (Ok(99), at(99, NTSC), false), "round {round}");
        let (back, put) = still.sped(clock, speed(-1, 1), NTSC).expect("run");
        assert!(put, "round {round}");
        clip = back;
    }
}

/// A head in a ramp's later hold, which was come to forwards and so shows the frame before its boundary: run on from
/// there, no frame is passed over.
#[test]
fn a_later_hold_is_left_on_the_frame_it_shows() {
    let rate = FrameRate::integer(24);
    let clock = Clock::new(rate, 24).expect("a clock");
    let held = clip(RationalTime::ZERO, ramp(&[key(0, 1000, false), key(4, 0, false)])).trimmed(6, 10);
    assert_eq!(held.place(clock, 0, rate), Ok(3));
    for (speed, start) in [(speed(1, 1), 3), (speed(-1, 1), 4), (speed(0, 1), 3)] {
        let (run, _) = held.sped(clock, speed.clone(), rate).expect("run");
        assert_eq!((run.place(clock, 0, rate), run.start), (Ok(3), at(start, rate)), "{speed:?}");
    }
}

/// Before its first key a ramp holds that key's speed. One that begins at nothing stands still there, straight though
/// it goes after, so a head below zero is in a freeze.
#[test]
fn a_head_before_a_ramp_that_begins_at_nothing_stands_still() {
    let rate = FrameRate::integer(24);
    let clock = Clock::new(rate, 24).expect("a clock");
    for to in [2000, -2000] {
        let still = clip(at(10, rate), ramp(&[key(0, 0, true), key(8, to, false)])).trimmed(-5, 20);
        assert_eq!(still.place(clock, 0, rate), Ok(10), "to {to}");
        for speed in [speed(1, 1), speed(-1, 1), speed(0, 1)] {
            let (run, _) = still.sped(clock, speed.clone(), rate).expect("run");
            assert_eq!(run.place(clock, 0, rate), Ok(10), "to {to}, then {speed:?}");
        }
    }
}

/// Which way a speed runs just after a place, by its keys alone: 0 where it stands still.
fn way_after(speed: &Speed, at: i64) -> i64 {
    let ramp = match speed {
        Speed::Constant(rate) => return rate.num().signum(),
        Speed::Ramp(ramp) => ramp.keys(),
    };
    let next = ramp.iter().position(|key| key.at > at).unwrap_or(ramp.len());
    match (next.checked_sub(1).map(|it| ramp[it]), ramp.get(next)) {
        (Some(from), Some(to)) if from.straight => {
            // Twice its length into the segment, the speed there against nothing, and then where it is going.
            let (a, b) = (i64::from(from.speed), i64::from(to.speed));
            let now = a * (to.at - from.at) + (b - a) * (at - from.at);
            if now == 0 { (b - a).signum() } else { now.signum() }
        }
        (from, _) => i64::from(from.unwrap_or(ramp[0]).speed).signum(),
    }
}

/// Twenty thousand changes at random, of speeds, freezes and ramps with holds among them, the head before the clip's
/// zero, within its ramp and after it, the source most often on a boundary: the frame at the head is the one it was. A
/// clip that ran one way and is to run the other begins with the last frame it showed. And one that turns about within
/// itself, at a boundary at its head, shows the frame on the side it is now to run to.
#[test]
fn the_head_keeps_its_frame_through_any_change_of_speed() {
    let mut noise = Noise(37);
    let rate = FrameRate::integer(24);
    let clock = Clock::new(rate, 24).expect("a clock");
    let any = |noise: &mut Noise| match noise.below(5) {
        0 => speed(0, 1),
        1 => speed(noise.within(-2, 2), 1),
        2 => speed(noise.within(-3000, 3000), 1000),
        _ => {
            let mut keys = Vec::new();
            let mut at = 0;
            for _ in 0..=noise.below(4) {
                keys.push(key(at, 1000 * noise.within(-2, 2) as i32, noise.below(2) == 0));
                at += noise.within(1, 6);
            }
            ramp(&keys)
        }
    };
    let (mut turned, mut stood, mut whole) = (0, 0, 0);
    for n in 0..20_000 {
        let start = at(noise.within(-50, 50) * 2 + i64::from(noise.below(4) == 0), FrameRate::integer(48));
        let clip = clip(start, any(&mut noise)).trimmed(noise.within(-8, 25), 10);
        let to = any(&mut noise);
        let (before, after) = (way_after(&clip.speed, clip.head), way_after(&to, 0));
        let about = before * after < 0 && before == way_after(&clip.speed, clip.head + clip.length - 1);
        let ramps = matches!((&clip.speed, &to), (Speed::Ramp(_), Speed::Ramp(_)));
        if ramps {
            continue;
        }
        whole += i32::from(about);
        let shown = match clip.speed {
            // Turned about, the last of the stretch it showed, though at twice the speed no frame of its own was on it.
            Speed::Constant(speed) if about => {
                let end = clip.start.plus(clock.time(clip.head + clip.length).scaled(speed)).scaled(Rate::new(24, 1));
                let end = end.reduced();
                let whole = end.value().div_euclid(end.rate());
                if before > 0 && end.rate() == 1 { whole - 1 } else { whole }
            }
            // A ramp's last moment is within a frame or two of its end.
            Speed::Ramp(_) if about => {
                let (sped, _) = clip.sped(clock, to.clone(), rate).expect("sped");
                let last = clip.place(clock, clip.length - 1, rate).expect("a place");
                let shows = sped.place(clock, 0, rate).expect("a place");
                assert!((shows - last).abs() <= 2, "change {n}: {clip:?} to {to:?}");
                continue;
            }
            _ => clip.place(clock, 0, rate).expect("a place"),
        };
        let (sped, _) = clip.sped(clock, to.clone(), rate).expect("sped");
        let shows = sped.place(clock, 0, rate).expect("a place");
        if shows == shown {
            stood += i32::from(before == 0 || after == 0);
            continue;
        }
        turned += 1;
        assert!(before * after < 0 && !about, "change {n}: {clip:?} to {to:?} went from {shown} to {shows}");
        assert_eq!(shows - shown, after, "change {n}: {clip:?} to {to:?}");
        assert_eq!(sped.start.scaled(Rate::new(24, 1)).reduced().rate(), 1, "change {n}: not on a boundary");
    }
    assert!(turned > 100 && stood > 4_000 && whole > 1_000, "{turned}, {stood} and {whole}");
}

/// Every number at its limit, in debug, where an overflow is a panic; and the place within a hair of the float's.
#[test]
fn the_limits_hold_the_arithmetic() {
    let clock = Clock::new(FrameRate::integer(1 << 20), (1 << 20) / 32).expect("a clock");
    let finest = Clock::new(FrameRate::new(524_288, 65_521), 262_144).expect("a clock");
    let fine = Clock::new(FrameRate::integer(48_000), 44_100).expect("a clock");
    for clock in [clock, finest, fine, Clock::new(FrameRate::integer(1), 1).expect("a clock")] {
        for sign in [-1, 1] {
            let start =
                RationalTime::new(sign * (limits::SOURCE_SECONDS * limits::SOURCE_RATE - 1), limits::SOURCE_RATE);
            let fastest = speed(sign * (limits::SPEED * limits::SPEED_DENOMINATOR - 1), limits::SPEED_DENOMINATOR);
            let far = limits::RAMP_TICKS;
            let keys: Vec<_> =
                (0..30).map(|i| key(i * far, if i % 2 == 0 { 100_000 } else { 99_999 } * sign as i32, true)).collect();
            for speed in [fastest, ramp(&keys)] {
                for into in [-limits::TICKS, -1, 0, far - 1, far * 29, limits::TICKS] {
                    let clip = clip(start, speed.clone()).trimmed(into.signum() * limits::TICKS, 1);
                    for asked in [
                        FrameRate::integer(limits::ASKED),
                        FrameRate::new(limits::ASKED - 1, limits::RATE_DENOMINATOR - 1),
                    ] {
                        let place = clip.place(clock, into, asked).expect("a place") as f64;
                        let run = (clip.head + into) as f64 / clock.hz() as f64 * 99.9995 * sign as f64;
                        let want = ((start.seconds() + run) * asked.fps()).clamp(i64::MIN as f64, i64::MAX as f64);
                        assert!(
                            (place - want).abs() <= want.abs() * 1e-4 + 2.0,
                            "{place} {want} {clock:?} {into} {asked}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn what_passes_a_limit_has_no_place() {
    let clock = clock(NTSC);
    let place = |clip: &Clip, into, asked| clip.place(clock, into, asked).unwrap_err();
    let plain = clip(RationalTime::ZERO, speed(1, 1));
    assert_eq!(place(&plain, 0, FrameRate::integer(limits::ASKED + 1)), TimelineError::Rate);
    assert_eq!(place(&plain, 0, FrameRate::new(1, limits::RATE_DENOMINATOR + 1)), TimelineError::Rate);
    assert_eq!(place(&plain, i64::MIN, NTSC), TimelineError::Length);
    assert_eq!(place(&plain.clone().trimmed(i64::MAX, 1), 0, NTSC), TimelineError::Length);
    for start in [
        RationalTime::new(1, limits::SOURCE_RATE + 1),
        RationalTime::new(limits::SOURCE_SECONDS + 1, 1),
        RationalTime::new(i64::MIN, 1),
        RationalTime::new(i64::MIN, -1),
    ] {
        assert_eq!(place(&clip(start, speed(1, 1)), 0, NTSC), TimelineError::SourceInstant, "{start}");
    }
    for rate in [Rate::new(1, limits::SPEED_DENOMINATOR + 1), Rate::new(101, 1), Rate::new(i64::MIN, 1)] {
        assert_eq!(place(&clip(RationalTime::ZERO, Speed::Constant(rate)), 0, NTSC), TimelineError::Speed, "{rate}");
    }
}

#[test]
fn what_is_no_ramp_is_refused() {
    let many: Vec<_> = (0..=limits::RAMP_KEYS as i64).map(|i| key(i, 1000, true)).collect();
    for keys in [
        &[][..],
        &many,
        &[key(1, 1000, true)],
        &[key(0, 100_001, true)],
        &[key(0, i32::MIN, true)],
        &[key(0, 1000, true), key(0, 1000, true)],
        &[key(0, 1000, true), key(i64::MIN, 1000, true)],
        &[key(0, 1000, true), key(i64::MAX, 1000, true)],
        &[key(0, 1000, true), key(limits::RAMP_TICKS + 1, 1000, true)],
    ] {
        let Err(TimelineError::Ramp(why)) = Ramp::new(keys) else { panic!("{keys:?} made a ramp") };
        assert!(why.ends_with('.'), "{why}");
    }
    assert!(Ramp::new(&many[..limits::RAMP_KEYS]).is_ok());
}
