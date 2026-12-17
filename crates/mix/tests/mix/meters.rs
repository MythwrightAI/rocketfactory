//! Meters lent to a call: each checked before any sample is pushed; a strip's reading it after its fader, and the
//! mix's what the call gives back; the mix's bits and a meter's figures the same whichever strips are metered and
//! however a call is cut; their taps charged a frame and counted as they run; and a strip past 256 measured.

use rocketfactory_audio::{Block, Channel, Loudness, Sound, laws};
use rocketfactory_mix::{Ask, Desk, GAIN, Lent, METERED, MixError, Mixer, Playing, Report, Revision};
use rocketfactory_timeline::{Kind, SequenceId, Source, Timeline, TrackId};

use crate::desk::two;
use crate::{FINAL, Hashed, Sources, Steady, balanced, clip, clock, effect, media, media_sources, revision, same_bits};

const STEREO: [Channel; 2] = [Channel::Left, Channel::Right];

/// A meter of left and right at 48,000, with the true peak.
fn meter() -> Loudness {
    Loudness::new(48_000, &STEREO).expect("a meter")
}

/// Mixes with meters lent for `strips` and, where given, for the mix.
fn metered(
    mixed: (&Revision, &Sources),
    ask: &Ask,
    strips: &mut [(TrackId, &mut Loudness)],
    master: Option<&mut Loudness>,
) -> Result<(Block, Report), MixError> {
    let strips = strips.iter_mut().map(|(track, meter)| (*track, &mut **meter)).collect();
    Mixer::new(FINAL).mix_with(mixed.0, mixed.1, ask, Lent { desk: None, master, strips })
}

/// Codex's case: one strip of 1, the next, a nested sequence, of −1 and 2⁻²⁵. Its sequence, its two tracks.
fn codex() -> (Revision, Sources, SequenceId, [TrackId; 2]) {
    let mut timeline = Timeline::new();
    let k = clock(48_000);
    let (one, minus, tiny) = (media(&mut timeline, 48_000), media(&mut timeline, 48_000), media(&mut timeline, 48_000));
    let inner = timeline.add_sequence("inner", k).expect("a sequence");
    for (name, m) in [("A1", minus), ("A2", tiny)] {
        let track = timeline.add_track(inner, Kind::Sound, name).expect("a track");
        timeline.lay(inner, track, vec![clip(Source::Media(m), (0, 48_000), k, 400).into()]).expect("laid");
    }
    let top = timeline.add_sequence("top", k).expect("a sequence");
    let first = timeline.add_track(top, Kind::Sound, "A1").expect("a track");
    timeline.lay(top, first, vec![clip(Source::Media(one), (0, 48_000), k, 400).into()]).expect("laid");
    let second = timeline.add_track(top, Kind::Sound, "A2").expect("a track");
    timeline.lay(top, second, vec![clip(Source::Sequence(inner), (0, 48_000), k, 400).into()]).expect("laid");
    let steady = |value: f32| Box::new(Steady { rate: 48_000, values: vec![value, value], frames: None });
    let sources = media_sources(vec![
        (one, steady(1.0) as Box<dyn Sound>),
        (minus, steady(-1.0)),
        (tiny, steady(1.0 / (1u32 << 25) as f32)),
    ]);
    (revision(timeline), sources, top, [first, second])
}

/// Two strips of noise, the second from sample 40: bits that say something.
fn noisy() -> (Revision, Sources, SequenceId, [TrackId; 2]) {
    let mut timeline = Timeline::new();
    let k = clock(48_000);
    let (a, b) = (media(&mut timeline, 48_000), media(&mut timeline, 44_100));
    let top = timeline.add_sequence("top", k).expect("a sequence");
    let first = timeline.add_track(top, Kind::Sound, "A1").expect("a track");
    timeline.lay(top, first, vec![clip(Source::Media(a), (100, 48_000), k, 4_000).into()]).expect("laid");
    let second = timeline.add_track(top, Kind::Sound, "A2").expect("a track");
    let late =
        vec![rocketfactory_timeline::Item::Gap(40 * k.sample()), clip(Source::Media(b), (0, 44_100), k, 4_000).into()];
    timeline.lay(top, second, late).expect("laid");
    let sources = media_sources(vec![
        (a, Box::new(Hashed { rate: 48_000 }) as Box<dyn Sound>),
        (b, Box::new(Hashed { rate: 44_100 })),
    ]);
    (revision(timeline), sources, top, [first, second])
}

/// The mix's bits are the same with no strip metered, either one, or both, and with the mix metered too: a meter only
/// reads. On codex's case that is nothing at every sample, since each strip is summed alone first; on two strips of
/// noise it is whatever the unmetered call gives. And a meter's own figures are the same whichever others are lent.
#[test]
fn the_mix_and_each_meters_figures_are_the_same_whichever_strips_are_metered() {
    for (revision, sources, top, [first, second]) in [codex(), noisy()] {
        let mixed = (&revision, &sources);
        let ask = Ask::new(top, 0, 400);
        let (plain, unmetered) = Mixer::new(FINAL).mix(&revision, &sources, &ask).expect("mixed");
        let (mut a, mut b, mut both_a, mut both_b, mut all_a, mut all_b, mut mix) =
            (meter(), meter(), meter(), meter(), meter(), meter(), meter());
        let (with_a, _) = metered(mixed, &ask, &mut [(first, &mut a)], None).expect("mixed");
        let (with_b, _) = metered(mixed, &ask, &mut [(second, &mut b)], None).expect("mixed");
        // In the other order too: the order meters are lent in is not the order of the sums.
        let (with_both, _) =
            metered(mixed, &ask, &mut [(second, &mut both_b), (first, &mut both_a)], None).expect("mixed");
        let (with_all, report) =
            metered(mixed, &ask, &mut [(first, &mut all_a), (second, &mut all_b)], Some(&mut mix)).expect("mixed");
        balanced(&report);
        for other in [&with_a, &with_b, &with_both, &with_all] {
            same_bits(other, &plain);
        }
        assert_eq!((&a, &b), (&both_a, &both_b));
        assert_eq!((&a, &b), (&all_a, &all_b));
        assert_eq!((a.given(), b.given(), mix.given()), (400, 400, 400));
        // The mix's meter read what the call gave back.
        let mut fed = meter();
        fed.push(&plain).expect("measured");
        assert_eq!(mix, fed);
        assert_eq!(unmetered.counts.metered, 0);
    }
    // Codex's case to the figure: the first strip is 1 on both sides; the second is −1, the 2⁻²⁵ lost as the strip is
    // summed alone; and the mix is nothing.
    let (revision, sources, top, [first, second]) = codex();
    let (mut a, mut b, mut mix) = (meter(), meter(), meter());
    let ask = Ask::new(top, 0, 400);
    let (block, _) =
        metered((&revision, &sources), &ask, &mut [(first, &mut a), (second, &mut b)], Some(&mut mix)).expect("mixed");
    assert!(block.channel(0).iter().chain(block.channel(1)).all(|x| x.to_bits() == 0));
    assert_eq!((a.sample_peak(), b.sample_peak(), mix.sample_peak()), (&[1.0f32; 2][..], &[1.0; 2][..], &[0.0; 2][..]));
}

/// A strip's meter reads the strip after its fader: what the mix is with that strip soloed. A muted strip's reads
/// silence, every frame; so does a metered strip nothing is heard on. However the call is cut, the same figures.
#[test]
fn a_strips_meter_reads_it_after_its_fader_every_frame_however_the_call_is_cut() {
    let (revision, sources, top, [first, second]) = noisy();
    let ask = Ask::new(top, 0, 400);
    let mut desk = Desk::new();
    desk.set_gain(first, -6.0).unwrap();
    desk.set_pan(second, 0.5).unwrap();
    let playing = Playing::new(48_000, desk.clone()).unwrap();
    let (mut a, mut b) = (meter(), meter());
    let lent = Lent { desk: Some(&playing), master: None, strips: vec![(first, &mut a), (second, &mut b)] };
    let (whole, report) = Mixer::new(FINAL).mix_with(&revision, &sources, &ask, lent).expect("mixed");
    balanced(&report);
    for (track, read) in [(first, &a), (second, &b)] {
        let mut soloed = desk.clone();
        soloed.set_solo(track, true).unwrap();
        let alone = Playing::new(48_000, soloed).unwrap();
        let lent = Lent { desk: Some(&alone), ..Lent::default() };
        let (strip, _) = Mixer::new(FINAL).mix_with(&revision, &sources, &ask, lent).expect("mixed");
        let mut fed = meter();
        fed.push(&strip).expect("measured");
        assert_eq!(read, &fed, "{track}");
    }
    // Cut into calls, the same meters lent each, the desk told what was mixed: the same figures, and the same bits.
    let (mut cut_a, mut cut_b, mut cut) = (meter(), meter(), playing.clone());
    let (mut at, mut left, mut right) = (0, Vec::new(), Vec::new());
    for frames in [1, 7, 31, 33, 328] {
        let lent = Lent { desk: Some(&cut), master: None, strips: vec![(second, &mut cut_b), (first, &mut cut_a)] };
        let (piece, _) =
            Mixer::new(FINAL).mix_with(&revision, &sources, &Ask::new(top, at, frames), lent).expect("mixed");
        left.extend_from_slice(piece.channel(0));
        right.extend_from_slice(piece.channel(1));
        cut.advance(frames as u64);
        at += frames as i64;
    }
    same_bits(&Block::from_channels(48_000, &[&left, &right]).unwrap(), &whole);
    assert_eq!((&cut_a, &cut_b), (&a, &b));
    // Muted, the first strip's meter reads silence for every frame; the second's, whose clip begins at frame 40, read
    // silence before it; and a track of a clip that is never heard reads silence throughout.
    let mut muted = desk.clone();
    muted.set_mute(first, true).unwrap();
    let playing = Playing::new(48_000, muted).unwrap();
    let (mut a, mut b) = (meter(), meter());
    let lent = Lent { desk: Some(&playing), master: None, strips: vec![(first, &mut a), (second, &mut b)] };
    Mixer::new(FINAL).mix_with(&revision, &sources, &Ask::new(top, 0, 30), lent).expect("mixed");
    let mut silent = meter();
    silent.push(&Block::silent(48_000, 2, 30).unwrap()).unwrap();
    assert_eq!((&a, &b), (&silent, &silent));
}

/// Every meter is checked before any sample is pushed, so a call refused for one has advanced none: another rate,
/// other channels or their order, a track twice, more than 64, a track the sequence does not have, a nested
/// sequence's among them. A call refused for its budget has pushed nothing either, and its prefix pushes its frames.
#[test]
fn every_meter_is_checked_before_any_sample_is_pushed_and_a_call_refused_advances_none() {
    let (revision, sources, top, [first, second]) = codex();
    let mixed = (&revision, &sources);
    let ask = Ask::new(top, 0, 100);
    let fresh = meter();
    let mut good = meter();
    let refused = |good: &mut Loudness, bad: &mut Loudness, track: TrackId| {
        metered(mixed, &ask, &mut [(first, good), (track, bad)], None).expect_err("refused")
    };
    let mut slow = Loudness::new(44_100, &STEREO).unwrap();
    assert_eq!(
        refused(&mut good, &mut slow, second),
        MixError::MeterRate { strip: Some(second), meter: 44_100, mix: 48_000 }
    );
    for layout in
        [&[Channel::Right, Channel::Left][..], &[Channel::Mono], &[Channel::Left, Channel::Right, Channel::Centre]]
    {
        let mut other = Loudness::new(48_000, layout).unwrap();
        assert_eq!(refused(&mut good, &mut other, second), MixError::MeterLayout { strip: Some(second), channels: 2 });
    }
    assert_eq!(refused(&mut good, &mut meter(), first), MixError::MeteredTwice(first));
    // A track the sequence does not have: none at all, and the nested sequence's own.
    let inner = revision.timeline().sequences().find(|sequence| &*sequence.name == "inner").expect("it").tracks[0].id;
    for track in [TrackId(9_999), inner] {
        assert_eq!(refused(&mut good, &mut meter(), track), MixError::NoSuchStrip(track));
    }
    // The mix's meter: left and right for two channels, mono for one, at the sequence's rate.
    let mut mono = Loudness::new(48_000, &[Channel::Mono]).unwrap();
    let mut stereo = meter();
    let layout = |channels| MixError::MeterLayout { strip: None, channels };
    assert_eq!(metered(mixed, &ask, &mut [(first, &mut good)], Some(&mut mono)).err(), Some(layout(2)));
    assert_eq!(metered(mixed, &ask.channels(1), &mut [(first, &mut good)], Some(&mut stereo)).err(), Some(layout(1)));
    assert_eq!(
        metered(mixed, &ask, &mut [(first, &mut good)], Some(&mut slow)).err(),
        Some(MixError::MeterRate { strip: None, meter: 44_100, mix: 48_000 })
    );
    // More than 64 strips metered.
    let mut many: Vec<Loudness> =
        (0..=METERED).map(|_| Loudness::without_true_peak(48_000, &STEREO).unwrap()).collect();
    let mut lent: Vec<(TrackId, &mut Loudness)> =
        many.iter_mut().enumerate().map(|(index, meter)| (TrackId(index as u64 + 1), meter)).collect();
    assert_eq!(metered(mixed, &ask, &mut lent, None).err(), Some(MixError::Meters(65)));
    // A call past its budget, and one in which nothing fits: nothing was pushed.
    let (_, report) = metered(mixed, &ask, &mut [(first, &mut meter())], Some(&mut meter())).expect("mixed");
    let under = ask.budget(report.charge - 1);
    let refused = metered(mixed, &under, &mut [(first, &mut good)], Some(&mut stereo));
    let Err(MixError::PastBudget { fits, .. }) = refused else { panic!("{refused:?}") };
    let nothing = metered(mixed, &ask.budget(10), &mut [(first, &mut good)], Some(&mut stereo));
    assert_eq!(nothing.err(), Some(MixError::NothingFits { most: 10 }));
    assert_eq!(
        (&good, &stereo, &mono, &slow),
        (&fresh, &fresh, &Loudness::new(48_000, &[Channel::Mono]).unwrap(), &Loudness::new(44_100, &STEREO).unwrap())
    );
    // The frames that fit are mixed, and pushed: those and no more.
    let prefix = Ask::new(top, 0, fits).budget(report.charge - 1);
    metered(mixed, &prefix, &mut [(first, &mut good)], Some(&mut stereo)).expect("it fits");
    assert_eq!((fits, good.given(), stereo.given()), (99, 99, 99));
    // A mix of one channel is metered as mono: the fold of left and right.
    let (revision, sources, top, _) = two(0.5, 0.25, 0);
    let (block, _) =
        metered((&revision, &sources), &Ask::new(top, 0, 64).channels(1), &mut [], Some(&mut mono)).expect("mixed");
    let mut fed = Loudness::new(48_000, &[Channel::Mono]).unwrap();
    fed.push(&block).unwrap();
    assert_eq!((&mono, mono.sample_peak()), (&fed, &[0.75f32][..]));
}

/// The meters' taps are charged a frame and counted as they run: 212 units a frame for a meter of two channels with
/// the true peak at 48,000 (ten of the K-weighting and 96 of the true peak's three phases, a channel), 20 without.
/// Each track of the sequence is stepped over once to find the metered strips' own, and each strip heard is opened a
/// piece at a time. Work and what was left unspent come to the charge, to the unit, with meters on.
#[test]
fn the_meters_taps_are_charged_a_frame_and_work_and_unspent_come_to_the_charge_with_meters_on() {
    assert_eq!(meter().units(), 212);
    assert_eq!(Loudness::without_true_peak(48_000, &STEREO).unwrap().units(), 20);
    assert_eq!(Loudness::new(96_000, &STEREO).unwrap().units(), 2 * (10 + 32));
    assert_eq!(Loudness::new(192_000, &[Channel::Mono]).unwrap().units(), 10);
    // The second track's clip begins at frame 40 of 100: pieces of one strip to 32 and to 40, of two to 64, 96 and 100.
    let (revision, sources, top, [first, second]) = two(0.5, 0.25, 40);
    let mixed = (&revision, &sources);
    let ask = Ask::new(top, 0, 100);
    let (_, plain) = Mixer::new(FINAL).mix(&revision, &sources, &ask).expect("mixed");
    let (mut a, mut mix) = (meter(), Loudness::without_true_peak(48_000, &STEREO).unwrap());
    let (_, report) = metered(mixed, &ask, &mut [(first, &mut a)], Some(&mut mix)).expect("mixed");
    balanced(&report);
    assert_eq!(report.counts.metered, 100 * (212 + 20));
    assert_eq!(report.counts.tracks - plain.counts.tracks, 2);
    assert_eq!((report.counts.strips, report.counts.faded), (2 * (1 + 1 + 2 + 2 + 2), 0));
    assert_eq!(report.charge - plain.charge, 100 * 232 + 2 * 16 + 16 * 64);
    // The mix's meter alone: no strip is opened, and no track stepped over for one.
    let (_, report) = metered(mixed, &ask, &mut [], Some(&mut meter())).expect("mixed");
    balanced(&report);
    assert_eq!((report.counts.metered, report.counts.strips), (100 * 212, 0));
    assert_eq!(report.charge - plain.charge, 100 * 212);
    // With a desk and both strips metered, every kind at once.
    let playing = Playing::new(48_000, Desk::new()).unwrap();
    let (mut a, mut b) = (meter(), meter());
    let lent = Lent { desk: Some(&playing), master: None, strips: vec![(first, &mut a), (second, &mut b)] };
    let (_, report) = Mixer::new(FINAL).mix_with(&revision, &sources, &ask, lent).expect("mixed");
    balanced(&report);
    assert_eq!((report.counts.metered, report.counts.faded, report.counts.strips), (100 * 424, 520, 16));
    assert_eq!(report.charge - plain.charge, 100 * 424 + 520 + 16 * 64 + 2 * 16);
}

/// What a call lent a desk and meters has charged after `k` frames is what a call of `k` frames is charged, at every
/// `k` of a call that changes often; and under the charge of `k` frames the whole call is refused with the frames
/// that fit, the most whose own charge fits.
#[test]
fn with_a_desk_and_meters_lent_the_charge_after_k_frames_is_that_of_a_call_of_k() {
    let (revision, sources, top) = crate::budget::busy();
    let track = revision.timeline().sequence(top).expect("it").tracks[0].id;
    let mut desk = Desk::new();
    desk.set_gain(track, -3.0).unwrap();
    let playing = Playing::new(48_000, desk).unwrap();
    let call = |frames: usize, budget: u64| {
        let (mut strip, mut mix) = (meter(), meter());
        let lent = Lent { desk: Some(&playing), master: Some(&mut mix), strips: vec![(track, &mut strip)] };
        let ask = Ask::new(top, 0, frames).budget(budget);
        Mixer::new(crate::INTERACTIVE).mix_with(&revision, &sources, &ask, lent).map(|(_, report)| report)
    };
    let charges: Vec<u64> =
        (1..=100).map(|k| call(k, rocketfactory_mix::units::BUDGET).expect("mixed").charge).collect();
    assert!(charges.windows(2).all(|pair| pair[0] < pair[1]), "each frame costs its meters at least");
    for (i, &charge) in charges.iter().enumerate() {
        let fits = charges.iter().rposition(|&c| c <= charge).expect("itself") + 1;
        assert_eq!(fits, i + 1);
        match call(100, charge) {
            Ok(report) => assert_eq!((fits, report.charge), (100, charge)),
            Err(MixError::PastBudget { fits: said, .. }) => assert_eq!(said, fits, "under the charge of {fits} frames"),
            Err(other) => panic!("{other}"),
        }
    }
}

/// A strip past 256 is measured, not refused, with every gain of the desk at its bound: a source at 256, its clip 24 dB
/// up, its strip 24 dB up again and the master 24 dB up on that, is about 64,000 at the strip's meter and about a
/// million at the mix's, finite at both. A source is held to 256; a meter is there to say how far past it a mix goes.
#[test]
fn a_strip_past_what_a_sources_samples_are_held_to_is_measured_not_refused() {
    let mut timeline = Timeline::new();
    let k = clock(48_000);
    let m = media(&mut timeline, 48_000);
    let loud = clip(Source::Media(m), (0, 48_000), k, 400);
    let loud = rocketfactory_timeline::Clip { effects: vec![effect(GAIN, "gain", 24.0)].into(), ..loud };
    let top = timeline.add_sequence("top", k).expect("a sequence");
    let track = timeline.add_track(top, Kind::Sound, "A1").expect("a track");
    timeline.lay(top, track, vec![loud.into()]).expect("laid");
    let sources: Sources =
        media_sources(vec![(m, Box::new(Steady { rate: 48_000, values: vec![256.0, -256.0], frames: None }))]);
    let revision = revision(timeline);
    let mut desk = Desk::new();
    desk.set_gain(track, 24.0).unwrap();
    desk.set_master(24.0).unwrap();
    let playing = Playing::new(48_000, desk).unwrap();
    let (mut strip, mut mix) = (meter(), meter());
    let lent = Lent { desk: Some(&playing), master: Some(&mut mix), strips: vec![(track, &mut strip)] };
    let (block, report) = Mixer::new(FINAL).mix_with(&revision, &sources, &Ask::new(top, 0, 400), lent).expect("mixed");
    balanced(&report);
    let up = laws::gain(24.0).unwrap();
    let faded = (f64::from((256.0 * up) as f32) * up) as f32;
    let most = (f64::from(faded) * up) as f32;
    assert!(faded > 64_000.0 && faded < 64_400.0 && most > 1_000_000.0 && most < 1_030_000.0, "{faded} {most}");
    assert_eq!((block.channel(0)[7], block.channel(1)[7]), (most, -most));
    assert_eq!((strip.sample_peak(), mix.sample_peak()), (&[faded; 2][..], &[most; 2][..]));
    assert_eq!((strip.given(), mix.given(), report.over), (400, 400, 800));
    let read = |meter: &Loudness| meter.momentary().is_none() && meter.true_peak_ended().unwrap()[0].is_finite();
    assert!(read(&strip) && read(&mix));
}
