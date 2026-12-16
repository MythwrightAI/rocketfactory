//! What a lookup costs in a long sequence (decision 0026).
//!
//! `cargo run --release --offline --locked -p rocketfactory-timeline --example long`
//!
//! A sequence at 30000/1001 of one track of 10,000 clips of media at 24, 24000/1001 and 60 frames a second, a tenth
//! of them ramped, then of four such tracks; then a sequence that shows the first through two more. Timed: 200,000
//! frames at random, and each frame in order. Then each edit, 2,000 times on clips at random of the four tracks, and
//! of 20,000 linked pairs; and what 1,000 steps of undo hold.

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
    use rocketfactory_timeline::{
        Clip, ClipId, Clock, Edge, Edit, History, Item, Kind, LinkId, Media, Ramp, SequenceId, Source, Speed, SpeedKey,
        Timeline,
    };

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

    /// Two tracks of 10,000 pictures and two of their sound, each sound linked with its picture and cut up to three frames
    /// before it. The links are numbered in order, as they are by cutting from the start, or at random.
    fn pairs(shuffled: bool) -> (Timeline, SequenceId) {
        let mut timeline = Timeline::new();
        let rate = FrameRate::new(30_000, 1001);
        let clock = Clock::new(rate, 48_000).expect("a clock");
        let media = Media::of_pictures("film", rate, None).with_sound(48_000, None);
        let media = timeline.add_media(media).expect("media");
        let id = timeline.add_sequence("pairs", clock).expect("a sequence");
        let mut state = 23;
        let mut links: Vec<u64> = (1..=2 * CLIPS).map(|n| 1_000_000 + n).collect();
        if shuffled {
            (1..links.len()).rev().for_each(|n| links.swap(n, (next(&mut state) % (n as u64 + 1)) as usize));
        }
        for pair in 0..2 {
            let mut cuts: Vec<(i64, i64)> = vec![(0, 0)];
            for _ in 0..CLIPS {
                let last = cuts[cuts.len() - 1].0;
                cuts.push((last + 20 + (next(&mut state) % 100) as i64, (next(&mut state) % 4) as i64));
            }
            for (kind, early) in [(Kind::Pictures, 0), (Kind::Sound, 1)] {
                let track = timeline.add_track(id, kind, "t").expect("a track");
                let items =
                    cuts.windows(2).zip(&links[pair * CLIPS as usize..]).enumerate().map(|(n, (cut, &link))| {
                        let (from, to) = (cut[0].0 - early * cut[0].1, cut[1].0 - early * cut[1].1);
                        let start = rate.frame_time(1_000 * n as i64 + 10);
                        let head = clock.frames(-early * cut[0].1);
                        let clip = Clip::new(Source::Media(media), start, 1).trimmed(head, clock.frames(to - from));
                        Item::from(Clip { link: Some(LinkId(link)), ..clip })
                    });
                timeline.lay(id, track, items).expect("laid");
            }
        }
        (timeline, id)
    }

    /// One track of pictures and one of sound, `clips` on each, each sound linked with a picture three before it or three
    /// after, and a title over them all but the last few on a track of its own: what its ripple moves pulls along every
    /// clip there is, a step at a time. No one cuts so, but a file may say it.
    fn crossed(clips: u64) -> f64 {
        let mut timeline = Timeline::new();
        let rate = FrameRate::new(30_000, 1001);
        let clock = Clock::new(rate, 48_000).expect("a clock");
        let media = Media::of_pictures("film", rate, None).with_sound(48_000, None);
        let media = timeline.add_media(media).expect("media");
        let id = timeline.add_sequence("crossed", clock).expect("a sequence");
        let clip = |length| Clip::new(Source::Media(media), RationalTime::ZERO, clock.frames(length));
        let n = clips as i64;
        for (track, first) in [(0, 0), (1, 2)] {
            let on = timeline.add_track(id, [Kind::Pictures, Kind::Sound][track], "t").expect("a track");
            let items = (0..n).map(|it| {
                // Every other picture is linked with the sound three after it, and the rest with the sound three before.
                let picture = if track == 0 { it } else { it + if it % 2 == 0 { 3 } else { -3 } };
                Item::from(Clip { link: Some(LinkId((1_000_000 + picture) as u64)), ..clip(5) })
            });
            let gap = (first > 0).then(|| Item::Gap(clock.frames(first)));
            timeline.lay(id, on, gap.into_iter().chain(items)).expect("laid");
        }
        let titles = timeline.add_track(id, Kind::Pictures, "titles").expect("a track");
        timeline.lay(id, titles, [Clip { id: ClipId(1 << 40), ..clip(5 * n - 40) }.into()]).expect("laid");
        let edit = [Edit::Ripple { clip: ClipId(1 << 40), edge: Edge::End, by: clock.frames(1), alone: true }];
        let mut times: Vec<f64> = (0..5)
            .map(|_| {
                let started = Instant::now();
                black_box(timeline.edited(black_box(&edit)).expect("made"));
                started.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        times[2]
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

    /// Each edit of a clip at random, from asking for it to having the new timeline, the old one kept; what it costs to
    /// let one go is in it, as each is let go before the next.
    fn edits(what: &str, timeline: &Timeline, id: SequenceId, alone: bool) {
        let sequence = timeline.sequence(id).expect("the sequence");
        let clock = sequence.clock;
        let track = &sequence.tracks[0];
        let clips: Vec<_> =
            track.items.iter().filter_map(|(start, item)| Some((start, Clip::clone(item.clip()?)))).collect();
        let by = clock.frames(2);
        type Make<'a> = &'a dyn Fn(i64, &Clip) -> Edit;
        let laid = |clip: &Clip| vec![(track.id, Clip { id: ClipId(0), link: None, ..clip.clone() })];
        let kinds: [(&str, Make); 8] = [
            ("a trim that leaves a gap", &|_, it| Edit::Trim { clip: it.id, edge: Edge::End, by: -by, alone }),
            ("a ripple, all four tracks in step", &|_, it| Edit::Ripple { clip: it.id, edge: Edge::End, by, alone }),
            ("a roll", &|_, it| Edit::Roll { clip: it.id, edge: Edge::Start, by, alone }),
            ("a slide", &|_, it| Edit::Slide { clip: it.id, by, alone }),
            ("a split", &|at, it| Edit::Split { clip: it.id, at: at + by, alone }),
            ("an overwrite", &|at, it| Edit::Overwrite { sequence: id, at: at + by, clips: laid(it) }),
            ("an insert, all four tracks opened", &|at, it| Edit::Insert {
                sequence: id,
                at: at + by,
                clips: laid(it),
            }),
            ("an extract of 20 frames of four tracks", &|at, _| Edit::Extract {
                sequence: id,
                from: at,
                to: at + clock.frames(20),
            }),
        ];
        println!("\n| Edit, {what} | The middle | 95 in 100 | The worst | Refused |\n|---|---|---|---|---|");
        let mut state = 13;
        for (what, make) in kinds {
            let (mut times, mut refused) = (Vec::new(), 0);
            while times.len() < 2_000 {
                let (at, clip) = &clips[1 + (next(&mut state) % (CLIPS - 2)) as usize];
                let edit = [make(*at, clip)];
                let started = Instant::now();
                let made = black_box(timeline.edited(black_box(&edit)));
                times.push(started.elapsed().as_secs_f64() * 1e6);
                refused += usize::from(made.is_err());
            }
            times.sort_by(f64::total_cmp);
            let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize];
            println!("| {what} | {:.0} µs | {:.0} µs | {:.0} µs | {refused} |", at(0.5), at(0.95), at(1.0));
        }
    }

    /// The process's own memory, where the system says it.
    fn resident() -> Option<u64> {
        let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
        Some(statm.split(' ').nth(1)?.parse::<u64>().ok()? * 4096)
    }

    fn steps(timeline: Timeline, id: SequenceId) {
        let sequence = timeline.sequence(id).expect("the sequence");
        let by = sequence.clock.frames(1);
        let clips: Vec<_> = sequence.tracks[0].items.iter().filter_map(|(_, item)| Some(item.clip()?.id)).collect();
        let mut history = History::new(timeline);
        let before = resident();
        let mut state = 17;
        for _ in 0..History::STEPS {
            let clip = clips[(next(&mut state) % CLIPS) as usize];
            history.edit("ripple", &[Edit::Ripple { clip, edge: Edge::End, by, alone: true }]).expect("made");
        }
        if let (Some(before), Some(after)) = (before, resident()) {
            println!(
                "\n1,000 ripples over the four tracks hold {:.1} MiB more.",
                (after - before) as f64 / (1 << 20) as f64
            );
        }
        let started = Instant::now();
        while history.undo().is_some() {}
        println!("Undoing all of them took {:.2} ms.", started.elapsed().as_secs_f64() * 1000.0);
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
        edits("in 40,000 clips on four tracks", &four, four_id, true);
        let (linked, id) = pairs(false);
        edits("of 20,000 pairs, sound cut up to 3 frames early", &linked, id, false);
        let (linked, id) = pairs(true);
        edits("of the same, their links numbered at random", &linked, id, false);
        steps(four, four_id);
        println!("\n| Clips a track, every link crossed | A ripple that pulls them all |\n|---|---|");
        for clips in [8_000, 16_000, 128_000, 1_000_000] {
            println!("| {clips} | {:.1} ms |", crossed(clips));
        }
    }
}
