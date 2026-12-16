//! What a lookup costs in a long sequence (decision next-an-edit-list-of-lengths-on-one-whole-clock).
//!
//! `cargo run --release --offline --locked -p rocketfactory-timeline --example long`
//!
//! A sequence at 30000/1001 of one track of 10,000 clips of media at 24, 24000/1001 and 60 frames a second, a tenth
//! of them ramped, then of four such tracks; then a sequence that shows the first through two more. Timed: 200,000
//! frames at random, and each frame in order.

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    run::main();
}

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod run {
    use std::hint::black_box;
    use std::time::Instant;

    use rocketfactory_core::RationalTime;
    use rocketfactory_core::time::FrameRate;
    use rocketfactory_timeline::{Clip, Clock, Item, Kind, Media, Ramp, SequenceId, Source, Speed, SpeedKey, Timeline};

    const CLIPS: u64 = 10_000;
    const LOOKUPS: u64 = 200_000;

    fn next(state: &mut u64) -> u64 {
        *state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        *state >> 33
    }

    fn timeline(tracks: usize) -> (Timeline, SequenceId) {
        let mut timeline = Timeline::new();
        let clock = Clock::new(FrameRate::new(30_000, 1001), 48_000).expect("a clock");
        let rates = [FrameRate::integer(24), FrameRate::NTSC_FILM, FrameRate::integer(60)];
        let media =
            rates.map(|rate| timeline.add_media(Media::of_pictures("film", rate, Some(1 << 30))).expect("media"));
        let id = timeline.add_sequence("long", clock).expect("a sequence");
        let ramp = [(0, 1000), (clock.frames(20), 250), (clock.frames(60), 2000)].map(|(at, speed)| SpeedKey {
            at,
            speed,
            straight: true,
        });
        let ramp = Speed::Ramp(Ramp::new(&ramp).expect("a ramp"));
        let mut state = 7;
        for _ in 0..tracks {
            let track = timeline.add_track(id, Kind::Pictures, "V").expect("a track");
            let items = (0..CLIPS).map(|n| {
                let source = Source::Media(media[(next(&mut state) % 3) as usize]);
                let start = RationalTime::new((next(&mut state) % 100_000) as i64, 24);
                let clip = Clip::new(source, start, clock.frames(20 + (next(&mut state) % 100) as i64));
                Item::from(if n % 10 == 0 { clip.with_speed(ramp.clone()) } else { clip })
            });
            timeline.lay(id, track, items).expect("laid");
        }
        (timeline, id)
    }

    fn timed(what: &str, timeline: &Timeline, id: SequenceId) {
        let frames = timeline.sequence(id).expect("the sequence").frames();
        let mut state = 11;
        let started = Instant::now();
        for _ in 0..LOOKUPS {
            let frame = (next(&mut state) % frames as u64) as i64;
            black_box(timeline.shown(id, black_box(frame)).expect("shown"));
        }
        let random = started.elapsed().as_nanos() as f64 / LOOKUPS as f64;
        let started = Instant::now();
        for frame in 0..frames {
            black_box(timeline.shown(id, black_box(frame)).expect("shown"));
        }
        let each = started.elapsed().as_nanos() as f64 / frames as f64;
        println!("| {what} | {frames} | {random:.0} ns | {each:.0} ns |");
    }

    pub(super) fn main() {
        println!("| Sequence | Frames | A frame at random | Each in order |\n|---|---|---|---|");
        let started = Instant::now();
        let (one, id) = timeline(1);
        let built = started.elapsed();
        timed("10,000 clips on one track", &one, id);
        let (four, four_id) = timeline(4);
        timed("40,000 clips on four tracks", &four, four_id);
        let (mut nested, mut within) = (one, id);
        for rate in [24, 60] {
            let clock = Clock::new(FrameRate::integer(rate), 48_000).expect("a clock");
            let id = nested.add_sequence("outer", clock).expect("a sequence");
            let track = nested.add_track(id, Kind::Pictures, "V").expect("a track");
            let clip = Clip::new(Source::Sequence(within), RationalTime::ZERO, clock.frames(500_000));
            nested.lay(id, track, [clip.into()]).expect("laid");
            within = id;
        }
        timed("the first, shown through two more", &nested, within);
        println!("\nThe first was built and checked in {:.1} ms.", built.as_secs_f64() * 1000.0);
    }
}
