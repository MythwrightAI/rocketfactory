use rocketfactory_core::RationalTime;
use rocketfactory_core::time::FrameRate;
use rocketfactory_timeline::{Clock, Timecode, TimecodeError, TimelineError, limits};

use crate::{NTSC, Noise};

const RATES: [(i64, i64); 13] = [
    (24_000, 1001),
    (24, 1),
    (25, 1),
    (30_000, 1001),
    (30, 1),
    (48_000, 1001),
    (48, 1),
    (50, 1),
    (60_000, 1001),
    (60, 1),
    (100, 1),
    (120_000, 1001),
    (120, 1),
];
const SAMPLES: [i64; 9] = [8_000, 22_050, 32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

#[test]
fn every_usual_rate_has_a_clock_with_whole_frames_and_whole_samples() {
    let mut finest = 0;
    for (num, den) in RATES {
        for samples in SAMPLES {
            let rate = FrameRate::new(num, den);
            let clock = Clock::new(rate, samples).expect("a usual pair of rates");
            assert_eq!(clock.time(clock.frame()), rate.interval(), "{rate} {samples}");
            assert_eq!(clock.time(clock.sample()), RationalTime::new(1, samples), "{rate} {samples}");
            // It is the least: no tick is shared by both.
            assert_eq!(
                (2..1000).find(|by| clock.frame() % by == 0 && clock.sample() % by == 0),
                None,
                "{rate} {samples}"
            );
            finest = finest.max(clock.hz());
        }
    }
    assert_eq!(finest, 17_640_000, "what `limits::CLOCK` says the usual rates come to");
    let clock = Clock::new(NTSC, 48_000).expect("a clock");
    assert_eq!((clock.hz(), clock.frame(), clock.sample()), (240_000, 8_008, 5));
}

#[test]
fn a_moment_on_a_clock_is_an_exact_instant_and_back() {
    let clock = Clock::new(NTSC, 48_000).expect("a clock");
    for n in [-100_000_000, -1, 0, 1, 107_892, 100_000_000] {
        assert_eq!(clock.time(clock.frames(n)), NTSC.frame_time(n));
        assert_eq!(clock.ticks(NTSC.frame_time(n)), Some(clock.frames(n)));
        assert_eq!(clock.frame_at(clock.frames(n)), n);
        assert_eq!(clock.frame_at(clock.frames(n) - 1), n - 1);
    }
    assert_eq!(clock.ticks(RationalTime::new(1, 44_100)), None, "between two ticks");
}

#[test]
fn a_cut_in_sound_may_go_to_the_nearest_sample() {
    let clock = Clock::new(NTSC, 48_000).expect("a clock");
    let near = [(-3, -5), (-2, 0), (0, 0), (2, 0), (3, 5), (5, 5), (8_008, 8_010), (8_007, 8_005)];
    for (ticks, sample) in near {
        assert_eq!(clock.nearest_sample(ticks), sample, "{ticks}");
    }
    // Where a sample is an even number of ticks, half way goes to the later.
    let even = Clock::new(FrameRate::integer(120), 8).expect("a clock");
    assert_eq!((even.sample(), even.nearest_sample(7), even.nearest_sample(8)), (15, 0, 15));
    let half = Clock::new(FrameRate::integer(16), 8).expect("a clock");
    assert_eq!((half.sample(), half.nearest_sample(1), half.nearest_sample(-1)), (2, 2, 0));
}

#[test]
fn rates_past_their_limits_have_no_clock() {
    assert_eq!(Clock::new(FrameRate::integer(limits::RATE + 1), 48_000), Err(TimelineError::Rate));
    assert_eq!(Clock::new(FrameRate::new(1, limits::RATE_DENOMINATOR + 1), 48_000), Err(TimelineError::Rate));
    for samples in [i64::MIN, -48_000, 0, limits::RATE + 1, i64::MAX] {
        assert_eq!(Clock::new(FrameRate::integer(24), samples), Err(TimelineError::Rate), "{samples}");
    }
    assert_eq!(Clock::new(FrameRate::integer(999_983), 48_000), Err(TimelineError::ClockTooFine));
}

/// Drop-frame against a count kept as a person would keep it: every frame the next label, and at a minute that is
/// not a tenth, two labels (or four) passed over.
#[test]
fn drop_frame_labels_are_a_count_that_passes_over_the_dropped() {
    for (rate, second, dropped, mark) in
        [(NTSC, 30, 2, ';'), (FrameRate::new(60_000, 1001), 60, 4, ';'), (NTSC, 30, 0, ':')]
    {
        let timecode = if dropped > 0 { Timecode::dropping(rate).expect("drops") } else { Timecode::of(rate) };
        let (mut minutes, mut seconds, mut frames) = (0i64, 0i64, 0i64);
        for n in 0..second * 60 * 31 {
            let label = format!("{:02}:{:02}:{seconds:02}{mark}{frames:02}", minutes / 60, minutes % 60);
            if frames < 5 || frames == second - 1 {
                assert_eq!(timecode.label(n), label, "frame {n}");
                assert_eq!(timecode.frame(&label), Ok(n), "{label}");
            }
            frames += 1;
            if frames == second {
                (seconds, frames) = (seconds + 1, 0);
            }
            if seconds == 60 {
                (minutes, seconds) = (minutes + 1, 0);
                frames = if minutes % 10 == 0 { 0 } else { dropped };
            }
        }
    }
}

/// An hour by the label is an hour by the clock to within three frames, where a count that drops none is 3.6 seconds
/// out.
#[test]
fn drop_frame_keeps_the_hour() {
    let timecode = Timecode::dropping(NTSC).expect("drops");
    for hours in [1, 24, 99] {
        let frame = timecode.frame(&format!("{hours:02}:00:00;00")).expect("a label");
        assert_eq!(frame, 107_892 * hours);
        let late = (NTSC.frame_time(frame).seconds() - 3600.0 * hours as f64).abs();
        assert!(late < 0.0037 * hours as f64, "{hours} hours are {late} s out");
    }
    assert_eq!(Timecode::of(NTSC).frame("01:00:00:00"), Ok(108_000));
}

#[test]
fn every_frame_has_one_label_however_far_and_below_zero() {
    let mut noise = Noise(5);
    let rates = RATES.map(|(num, den)| Timecode::of(FrameRate::new(num, den)));
    let dropping = [30_000, 60_000, 120_000].map(|num| Timecode::dropping(FrameRate::new(num, 1001)).expect("drops"));
    for timecode in rates.into_iter().chain(dropping) {
        for _ in 0..2_000 {
            let frame = noise.within(-100_000_000, 100_000_000);
            assert_eq!(timecode.frame(&timecode.label(frame)), Ok(frame), "{}", timecode.label(frame));
        }
        assert_ne!(timecode.label(i64::MAX), timecode.label(i64::MAX - 1));
        assert!(timecode.label(i64::MIN).starts_with('-'));
    }
    assert_eq!(Timecode::of(FrameRate::integer(24)).label(-1), "-00:00:00:01");
    assert_eq!(Timecode::of(FrameRate::integer(120)).label(119), "00:00:00:119");
    assert_eq!(Timecode::of(FrameRate::new(1, 2)).label(90), "00:01:30:00", "slower than one a second");
}

#[test]
fn what_is_no_label_is_refused_in_a_sentence() {
    let drop = Timecode::dropping(NTSC).expect("drops");
    for label in
        ["", "1", "01:02:03", "01:02:03:04:05", "01:02:+3:04", "01:02::04", "01;02:03:04", "1.2:03:04:05", "--1:2:3:4"]
    {
        assert_eq!(drop.frame(label), Err(TimecodeError::NotALabel), "{label}");
    }
    assert_eq!(drop.frame("0000000001:00:00:00"), Err(TimecodeError::NotALabel), "ten digits");
    assert_eq!(drop.frame("00:60:00:00"), Err(TimecodeError::PastOne { what: "minutes", holds: 60 }));
    assert_eq!(drop.frame("00:00:60:00"), Err(TimecodeError::PastOne { what: "seconds", holds: 60 }));
    let frames = drop.frame("00:00:00:30").unwrap_err();
    assert_eq!(frames.to_string(), "A timecode's frames run from 0 to 29.");
    let left_out = drop.frame("00:01:00;01").unwrap_err();
    assert_eq!(
        left_out.to_string(),
        "Drop-frame timecode has no such label: each minute but every tenth leaves out its first 2."
    );
    assert_eq!(drop.frame("00:10:00;01"), Ok(17_983));
    for rate in [FrameRate::integer(30), FrameRate::new(24_000, 1001), FrameRate::integer(25)] {
        assert_eq!(Timecode::dropping(rate), Err(TimecodeError::NoDrop), "{rate}");
    }
}
