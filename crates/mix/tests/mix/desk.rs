//! The desk: each value checked as it is set; solo with mute; a change run over a hundredth of a second from the first
//! frame mixed after it, to the sample, from the value there; a seek's new generation with no ramp; the snapshot a call
//! names; a strip through its fader and the mix through the master's, paid; and the desk's commands.

use rocketfactory_audio::{Block, Sound, laws};
use rocketfactory_core::HashContent;
use rocketfactory_mix::{Ask, Desk, Lent, MixError, Mixer, Playing, Report, Revision, STRIPS, Snapshot, Strip};
use rocketfactory_timeline::{Item, Kind, SequenceId, Source, Timeline, TrackId};

use crate::{FINAL, Sources, Steady, balanced, clip, clock, media, media_sources, revision, same_bits};

/// Two tracks of sound at 48,000, each one clip copied from a steady source, `a` on both sides of the first from the
/// sequence's start and `b` of the second from sample `second`, 4,000 samples long.
pub(crate) fn two(a: f32, b: f32, second: i64) -> (Revision, Sources, SequenceId, [TrackId; 2]) {
    let mut timeline = Timeline::new();
    let k = clock(48_000);
    let (first, other) = (media(&mut timeline, 48_000), media(&mut timeline, 48_000));
    let top = timeline.add_sequence("top", k).expect("a sequence");
    let lower = timeline.add_track(top, Kind::Sound, "A1").expect("a track");
    timeline.lay(top, lower, vec![clip(Source::Media(first), (0, 48_000), k, 4_000).into()]).expect("laid");
    let upper = timeline.add_track(top, Kind::Sound, "A2").expect("a track");
    let mut items = vec![clip(Source::Media(other), (0, 48_000), k, 4_000).into()];
    if second > 0 {
        items.insert(0, Item::Gap(second * k.sample()));
    }
    timeline.lay(top, upper, items).expect("laid");
    let steady = |value: f32| Box::new(Steady { rate: 48_000, values: vec![value, value], frames: None });
    let sources = media_sources(vec![(first, steady(a) as Box<dyn Sound>), (other, steady(b))]);
    (revision(timeline), sources, top, [lower, upper])
}

/// Mixes `frames` frames from `from` with the desk as it plays.
fn play(mixed: (&Revision, &Sources, SequenceId), from: i64, frames: usize, desk: &Playing) -> (Block, Report) {
    let lent = Lent { desk: Some(desk), ..Lent::default() };
    Mixer::new(FINAL).mix_with(mixed.0, mixed.1, &Ask::new(mixed.2, from, frames), lent).expect("mixed")
}

/// A generation begun with `desk`, nothing moving.
fn still(desk: &Desk) -> Playing {
    Playing::new(48_000, desk.clone()).expect("a desk playing")
}

/// A fader's value `gone` frames into a ramp of 480 from `from` to `to`, as the desk's ramp is written.
fn ramped(from: f64, to: f64, gone: u64) -> f64 {
    match gone {
        0 => from,
        480.. => to,
        _ => from + (to - from) * (gone as f64 / 480.0),
    }
}

fn bits(samples: &[f32]) -> Vec<u32> {
    samples.iter().map(|sample| sample.to_bits()).collect()
}

#[test]
fn a_desk_checks_each_value_as_it_is_set_and_one_past_its_range_is_refused_and_changes_nothing() {
    let track = TrackId(7);
    let mut desk = Desk::new();
    assert_eq!(desk.strip(track), Strip::default());
    assert!(!desk.holds(track) && desk.heard(track) && desk.sides(track) == (1.0, 1.0));
    for gain in [24.0, -144.0, 0.0] {
        assert_eq!(desk.set_gain(track, gain), Ok(()));
        assert_eq!(desk.set_master(gain), Ok(()));
    }
    for pan in [-1.0, 1.0, 0.75] {
        assert_eq!(desk.set_pan(track, pan), Ok(()));
    }
    // A pan of 0.75 turns the left down to √(1 − 0.75), a half, and leaves the right.
    assert_eq!(desk.sides(track), (0.5, 1.0));
    let before = desk.clone();
    for gain in [24.000_001, -144.000_001, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX] {
        let refused = desk.set_gain(track, gain);
        assert!(
            matches!(refused, Err(MixError::DeskGain { strip: Some(t), gain: g }) if t == track && g.to_bits() == gain.to_bits())
        );
        let refused = desk.set_master(gain);
        assert!(matches!(refused, Err(MixError::DeskGain { strip: None, gain: g }) if g.to_bits() == gain.to_bits()));
    }
    for pan in [1.000_001, -1.000_001, f64::NAN, f64::INFINITY] {
        let refused = desk.set_pan(track, pan);
        assert!(
            matches!(refused, Err(MixError::DeskPan { strip, pan: p }) if strip == track && p.to_bits() == pan.to_bits())
        );
    }
    assert_eq!(desk, before);
    // A gain as a factor is the gain law's, and the master's is no strip's.
    assert_eq!(laws::gain(0.0), Ok(1.0));
    desk.set(track, Strip { gain: 12.0, pan: -1.0, mute: false, solo: false }).expect("set");
    assert_eq!(desk.sides(track), (laws::gain(12.0).unwrap(), 0.0));
    assert_eq!(desk.master(), 0.0);
    // A desk holds as many strips as a sequence holds tracks, and no more; one it holds can still be set.
    let mut full = Desk::new();
    for id in 1..=STRIPS as u64 {
        full.set_mute(TrackId(id), true).expect("a strip");
    }
    assert_eq!(full.set_gain(TrackId(STRIPS as u64 + 1), 0.0), Err(MixError::DeskStrips { most: 1_000 }));
    assert_eq!(full.set_gain(TrackId(5), -3.0), Ok(()));
    assert_eq!(full.remove(TrackId(5)), Some(Strip { gain: -3.0, mute: true, ..Strip::default() }));
    assert_eq!(full.set_gain(TrackId(STRIPS as u64 + 1), 0.0), Ok(()));
    assert_eq!(full.strips().count(), STRIPS);
    // A rate the audio engine does not take is no desk's.
    for rate in [7_999, 384_001, 0] {
        assert_eq!(Playing::new(rate, Desk::new()).err(), Some(MixError::DeskRate { desk: rate, sequence: None }));
    }
}

/// While any strip is soloed only soloed strips are heard, a track with no strip among those silenced; a muted strip
/// is not heard, soloed or not. Each case is a generation of its own, nothing moving, mixed to the sum of what is
/// heard: 0.5 on the first track, 0.25 on the second.
#[test]
fn solo_silences_every_strip_not_soloed_and_a_muted_strip_is_not_heard_soloed_or_not() {
    let (revision, sources, top, [a, b]) = two(0.5, 0.25, 0);
    let mixed = (&revision, &sources, top);
    let heard = |set: &dyn Fn(&mut Desk)| {
        let mut desk = Desk::new();
        set(&mut desk);
        let (block, report) = play(mixed, 0, 64, &still(&desk));
        balanced(&report);
        assert_eq!(report.desk.map(|named| (named.hash, named.still)), Some((desk.content_hash(), true)));
        let (left, right) = (block.channel(0), block.channel(1));
        assert!(left.iter().all(|x| *x == left[0]) && right.iter().all(|x| *x == right[0]));
        (left[0], right[0])
    };
    assert_eq!(heard(&|_| {}), (0.75, 0.75));
    assert_eq!(heard(&|desk| desk.set_solo(a, true).unwrap()), (0.5, 0.5), "the second has no strip, and is silenced");
    assert_eq!(heard(&|desk| desk.set_solo(b, true).unwrap()), (0.25, 0.25));
    let both = |desk: &mut Desk| {
        desk.set_solo(a, true).unwrap();
        desk.set_solo(b, true).unwrap();
    };
    assert_eq!(heard(&both), (0.75, 0.75));
    let muted_solo = |desk: &mut Desk| {
        desk.set_solo(a, true).unwrap();
        desk.set_mute(a, true).unwrap();
    };
    assert_eq!(heard(&muted_solo), (0.0, 0.0), "muted, the soloed strip is not heard, nor is the other");
    assert_eq!(heard(&|desk| desk.set_mute(b, true).unwrap()), (0.5, 0.5));
    let ended = |desk: &mut Desk| {
        desk.set_solo(a, true).unwrap();
        desk.set_solo(a, false).unwrap();
    };
    assert_eq!(heard(&ended), (0.75, 0.75));
    // A solo on a strip of no track of the sequence is still a solo: the desk is the player's, to keep to its tracks.
    assert_eq!(heard(&|desk| desk.set_solo(TrackId(999), true).unwrap()), (0.0, 0.0));
    // Pan turns down the side panned away from; gain is its law's factor, and the master's is over the whole mix.
    assert_eq!(heard(&|desk| desk.set_pan(a, -1.0).unwrap()), (0.75, 0.25));
    assert_eq!(heard(&|desk| desk.set_pan(b, 0.75).unwrap()), (0.5 + 0.125, 0.75));
    let up = laws::gain(6.0).unwrap();
    let louder = (0.5f64 * up) as f32 + 0.25;
    assert_eq!(heard(&|desk| desk.set_gain(a, 6.0).unwrap()), (louder, louder));
    let down = (0.75f64 * laws::gain(-20.0).unwrap()) as f32;
    assert_eq!(heard(&|desk| desk.set_master(-20.0).unwrap()), (down, down));
}

/// The golden case, to the sample. A strip of 0.5 is muted after 100 frames of a generation: frame 100, the first
/// mixed after the change, is still 0.5, the value there; the fader then falls in a straight line, and frame 580, a
/// hundredth of a second on, is nothing, exactly. However the frames are cut into calls, the bits are the same.
#[test]
fn a_change_runs_from_the_first_frame_mixed_after_it_over_a_hundredth_of_a_second_to_the_sample() {
    let (revision, sources, top, [a, _]) = two(0.5, 0.0, 0);
    let mixed = (&revision, &sources, top);
    let mut playing = still(&Desk::new());
    let (before, report) = play(mixed, 0, 100, &playing);
    assert!(before.channel(0).iter().all(|x| *x == 0.5));
    let named = Snapshot { hash: Desk::new().content_hash(), generation: 0, mixed: 0, still: true };
    assert_eq!(report.desk, Some(named));
    playing.advance(100);
    assert_eq!(playing.command(&format!("audio.desk.mute track={}", a.0)), Ok(format!("Set the strip of {a} muted.")));
    assert!(!playing.still() && playing.desk().strip(a).mute);
    let (falling, report) = play(mixed, 100, 600, &playing);
    balanced(&report);
    let expected: Vec<f32> = (0..600).map(|gone| (0.5f64 * ramped(1.0, 0.0, gone)) as f32).collect();
    for channel in 0..2 {
        assert_eq!(bits(falling.channel(channel)), bits(&expected), "channel {channel}");
    }
    let left = falling.channel(0);
    assert_eq!((left[0], left[480], left[599]), (0.5, 0.0, 0.0));
    assert!(left[1] < 0.5 && left[1] > 0.498 && left[479] > 0.0 && left[479] < 0.002, "{} {}", left[1], left[479]);
    let named = report.desk.expect("named");
    assert_eq!((named.hash, named.generation, named.mixed, named.still), (playing.hash(), 0, 100, false));
    // Cut into calls, each saying what it mixed, the same bits; and once the ramp has ended the desk is still.
    let mut cut = playing.clone();
    let (mut at, mut left, mut right) = (100, Vec::new(), Vec::new());
    for frames in [1, 31, 32, 200, 215, 1, 120] {
        let (piece, report) = play(mixed, at, frames, &cut);
        assert_eq!(report.desk.map(|named| named.still), Some(at >= 580), "from {at}");
        left.extend_from_slice(piece.channel(0));
        right.extend_from_slice(piece.channel(1));
        cut.advance(frames as u64);
        at += frames as i64;
    }
    same_bits(&Block::from_channels(48_000, &[&left, &right]).unwrap(), &falling);
    assert!(cut.still() && cut.mixed() == 700);
}

/// A change in the middle of a ramp runs from the value the fader has there, not from either end; and a seek begins a
/// new generation with the desk as it is and no ramp, so a fader never goes back to an old value.
#[test]
fn a_change_in_the_middle_of_a_ramp_runs_from_the_value_there_and_a_seek_begins_a_generation_with_no_ramp() {
    let (revision, sources, top, [a, _]) = two(0.5, 0.0, 0);
    let mixed = (&revision, &sources, top);
    let mut playing = still(&Desk::new());
    playing.advance(100);
    playing.command(&format!("audio.desk.mute track={}", a.0)).expect("muted");
    // 200 frames into the fall, the strip is let be heard again: the fader turns where it stands.
    let (fall, _) = play(mixed, 100, 200, &playing);
    playing.advance(200);
    let there = ramped(1.0, 0.0, 200);
    assert_eq!(fall.channel(0)[199].to_bits(), ((0.5f64 * ramped(1.0, 0.0, 199)) as f32).to_bits());
    playing.command(&format!("audio.desk.mute track={} mute=false", a.0)).expect("heard again");
    let (rise, _) = play(mixed, 300, 600, &playing);
    let expected: Vec<f32> = (0..600).map(|gone| (0.5f64 * ramped(there, 1.0, gone)) as f32).collect();
    assert_eq!(bits(rise.channel(0)), bits(&expected));
    assert_eq!(rise.channel(0)[0].to_bits(), ((0.5f64 * there) as f32).to_bits(), "no step where it turns");
    assert_eq!(rise.channel(0)[480], 0.5);
    // Muted again, and sought 50 frames into the fall: the new generation is muted from its first frame.
    playing.advance(600);
    playing.command(&format!("audio.desk.mute track={}", a.0)).expect("muted");
    let (_, report) = play(mixed, 900, 50, &playing);
    assert_eq!(report.desk.map(|named| (named.generation, named.mixed, named.still)), Some((0, 900, false)));
    playing.advance(50);
    playing.seek().expect("a seek");
    assert_eq!((playing.generation(), playing.mixed(), playing.still()), (1, 0, true));
    let (sought, report) = play(mixed, 2_000, 64, &playing);
    assert!(sought.channel(0).iter().chain(sought.channel(1)).all(|x| x.to_bits() == 0), "muted at once");
    assert_eq!(report.desk.map(|named| (named.generation, named.mixed, named.still)), Some((1, 0, true)));
    // A change and then a seek before anything is mixed: the change is whole in the new generation, with no ramp.
    playing.command(&format!("audio.desk.mute track={} mute=false", a.0)).expect("heard again");
    playing.seek().expect("a seek");
    let (sought, _) = play(mixed, 10, 64, &playing);
    assert!(sought.channel(0).iter().all(|x| *x == 0.5) && playing.generation() == 2);
}

/// Every fader a change moves runs alike: a track the desk holds no strip for, silenced by another's solo; the
/// master; and a strip's two sides apart, by its pan. A strip first set while another is soloed starts from the
/// silence it stood in, with no step; a strip taken off the desk is the default strip at once.
#[test]
fn the_master_a_track_with_no_strip_and_each_side_of_a_strip_run_alike() {
    let (revision, sources, top, [a, b]) = two(0.5, 0.25, 0);
    let mixed = (&revision, &sources, top);
    let mut playing = still(&Desk::new());
    playing.advance(40);
    // The first is soloed: it stays where it is, and the second, of no strip, falls to nothing.
    playing.command(&format!("audio.desk.solo track={}", a.0)).expect("soloed");
    let (solo, _) = play(mixed, 40, 500, &playing);
    let expected: Vec<f32> = (0..500).map(|gone| 0.5 + (0.25f64 * ramped(1.0, 0.0, gone)) as f32).collect();
    assert_eq!(bits(solo.channel(0)), bits(&expected));
    assert_eq!(bits(solo.channel(1)), bits(&expected));
    playing.advance(500);
    // The second is given a strip while it is silenced: it stays silent, with no step.
    playing.command(&format!("audio.desk.gain track={} gain=0", b.0)).expect("a strip");
    assert!(playing.still() && playing.desk().holds(b));
    let (held, _) = play(mixed, 540, 32, &playing);
    assert!(held.channel(0).iter().all(|x| *x == 0.5));
    playing.advance(32);
    // The master falls 20 dB and the first is panned hard left, in one change: left and right run apart.
    let mut desk = playing.desk().clone();
    desk.set_master(-20.0).unwrap();
    desk.set_pan(a, -1.0).unwrap();
    playing.set(desk).expect("set");
    let (both, _) = play(mixed, 572, 500, &playing);
    let master = laws::gain(-20.0).unwrap();
    let side = |to: f64| -> Vec<f32> {
        let sample = |gone| (f64::from((0.5f64 * ramped(1.0, to, gone)) as f32) * ramped(1.0, master, gone)) as f32;
        (0..500).map(sample).collect()
    };
    assert_eq!(bits(both.channel(0)), bits(&side(1.0)));
    assert_eq!(bits(both.channel(1)), bits(&side(0.0)));
    playing.advance(500);
    // A strip taken off the desk, its gain 12 dB down, is the default strip at once: its fader does not run home.
    let mut desk = Desk::new();
    desk.set_gain(b, -12.0).unwrap();
    let mut playing = still(&desk);
    playing.advance(10);
    playing.set(Desk::new()).expect("set");
    let (off, report) = play(mixed, 10, 8, &playing);
    assert!(off.channel(0).iter().all(|x| *x == 0.75), "at once");
    assert_eq!(report.desk.map(|named| named.still), Some(true));
}

/// A desk lent is paid for: each strip heard is opened a piece at a time, 64 units before its fader is looked up, in
/// both passes; and a frame through a fader is two units, a strip's and the master's. A desk of no strips gives the
/// bits of a call lent none, which pays none of this. Here the second track's clip begins at frame 40 of 100, so the
/// pieces are 0 to 32 and to 40 with one strip, then to 64, to 96 and to 100 with two.
#[test]
fn a_strip_through_its_fader_and_the_mix_through_the_masters_are_paid_and_a_desk_of_no_strips_changes_no_bit() {
    let (revision, sources, top, _) = two(0.5, 0.25, 40);
    let ask = Ask::new(top, 0, 100);
    let (plain, without) = Mixer::new(FINAL).mix(&revision, &sources, &ask).expect("mixed");
    assert_eq!((without.counts.strips, without.counts.faded, without.counts.metered, without.desk), (0, 0, 0, None));
    let (desked, with) = play((&revision, &sources, top), 0, 100, &still(&Desk::new()));
    same_bits(&plain, &desked);
    balanced(&with);
    assert_eq!(with.counts.strips, 2 * (1 + 1 + 2 + 2 + 2));
    assert_eq!(with.counts.faded, 2 * (40 * 2 + 60 * 3));
    assert_eq!(with.charge - without.charge, 16 * 64 + 520);
    assert_eq!(with.work - without.work, 16 * 64 + 520);
    // One unit under its charge, the call is refused with the frames that fit, and those mix to the same bits.
    let playing = still(&Desk::new());
    let lent = || Lent { desk: Some(&playing), ..Lent::default() };
    let refused = Mixer::new(FINAL).mix_with(&revision, &sources, &ask.budget(with.charge - 1), lent());
    let Err(MixError::PastBudget { fits, .. }) = refused else { panic!("{refused:?}") };
    assert_eq!(fits, 99);
    let prefix = Ask::new(top, 0, fits).budget(with.charge - 1);
    let (head, _) = Mixer::new(FINAL).mix_with(&revision, &sources, &prefix, lent()).expect("it fits");
    assert_eq!(bits(head.channel(0)), bits(&plain.channel(0)[..fits]));
    // A desk playing at another rate than the sequence is refused before anything is charged.
    let other = Playing::new(44_100, Desk::new()).unwrap();
    let refused = Mixer::new(FINAL).mix_with(&revision, &sources, &ask, Lent { desk: Some(&other), ..Lent::default() });
    assert_eq!(refused.err(), Some(MixError::DeskRate { desk: 44_100, sequence: Some(48_000) }));
}

/// A desk is named by its content: what is heard, however it was set. A strip at the default is none; nothing below
/// nothing is nothing; and the hash is one constant on every target.
#[test]
fn a_desk_is_named_by_its_content_hash_the_same_however_it_was_set() {
    let (a, b) = (TrackId(3), TrackId(4));
    let mut one = Desk::new();
    one.set_gain(a, -6.0).unwrap();
    one.set_solo(b, true).unwrap();
    one.set_master(3.0).unwrap();
    let mut other = Desk::new();
    other.set_master(3.0).unwrap();
    other.set_solo(b, true).unwrap();
    other.set_pan(a, 0.5).unwrap();
    other.set_gain(a, -6.0).unwrap();
    other.set_pan(a, -0.0).unwrap();
    other.set_mute(TrackId(9), true).unwrap();
    other.set_mute(TrackId(9), false).unwrap();
    assert_eq!(one.content_hash(), other.content_hash());
    assert_eq!(still(&other).hash(), one.content_hash());
    let changes: [&dyn Fn(&mut Desk); 5] = [
        &|desk| desk.set_gain(a, -6.5).unwrap(),
        &|desk| desk.set_pan(a, 0.01).unwrap(),
        &|desk| desk.set_mute(a, true).unwrap(),
        &|desk| desk.set_solo(b, false).unwrap(),
        &|desk| desk.set_master(0.0).unwrap(),
    ];
    for change in changes {
        let mut changed = one.clone();
        change(&mut changed);
        assert_ne!(changed.content_hash(), one.content_hash());
    }
    let listed: Vec<(TrackId, Strip)> = one.strips().collect();
    assert_eq!(listed, [(a, Strip { gain: -6.0, ..Strip::default() }), (b, Strip { solo: true, ..Strip::default() })]);
    assert_eq!(Desk::new().content_hash().to_string(), EMPTY);
    assert_eq!(one.content_hash().to_string(), NAMED);
}

const EMPTY: &str = "sha256:64ebf6f997afad757cfc051d02813bf0a68301649fbdadee0f9eddb4eaa13f42";
const NAMED: &str = "sha256:d7f20ca9cfd2d7abc90595c1bb21c2a5736d3f370f0b59577bc573ab148ef892";

#[test]
fn the_desks_commands_run_as_their_handles_say_and_one_refused_changes_nothing() {
    let mut desk = Desk::new();
    assert_eq!(
        desk.command("audio.desk.gain track=3 gain=-6.5"),
        Ok("Set the strip of track 3 to -6.5 dB.".to_owned())
    );
    assert_eq!(
        desk.command("audio.desk.pan pan=0.25 track=3"),
        Ok("Set the strip of track 3 to a pan of 0.25.".to_owned())
    );
    assert_eq!(desk.command("audio.desk.mute track=4"), Ok("Set the strip of track 4 muted.".to_owned()));
    assert_eq!(desk.command("audio.desk.solo track=3 solo=true"), Ok("Set the strip of track 3 soloed.".to_owned()));
    assert_eq!(
        desk.command("audio.desk.solo track=4 solo=false"),
        Ok("Set the strip of track 4 not soloed.".to_owned())
    );
    assert_eq!(desk.command("audio.master.gain gain=24"), Ok("Set the master to 24 dB.".to_owned()));
    assert_eq!(desk.strip(TrackId(3)), Strip { gain: -6.5, pan: 0.25, mute: false, solo: true });
    assert_eq!(desk.strip(TrackId(4)), Strip { mute: true, ..Strip::default() });
    assert_eq!(desk.master(), 24.0);
    let before = desk.clone();
    for (line, said) in [
        ("", "A command names a handle, and this one is empty."),
        ("audio.desk.fade track=3", "audio.desk.fade is no command of the desk's: the manifest lists what it offers."),
        ("audio.clip.gain gain=3", "audio.clip.gain is no command of the desk's: the manifest lists what it offers."),
        ("audio.desk.gain gain=3", "audio.desk.gain changes one track's strip: give its track, as track=3."),
        ("audio.desk.gain track=3 gain=24.01", "\"24.01\" is not a value audio.desk.gain's gain takes."),
        ("audio.desk.gain track=3 gain=NaN", "\"NaN\" is not a value audio.desk.gain's gain takes."),
        ("audio.desk.gain track=3 gain=inf", "\"inf\" is not a value audio.desk.gain's gain takes."),
        ("audio.desk.pan track=3 pan=-1.5", "\"-1.5\" is not a value audio.desk.pan's pan takes."),
        ("audio.desk.pan track=1.5 pan=0", "\"1.5\" is not a value audio.desk.pan's track takes."),
        ("audio.desk.pan track=0 pan=0", "\"0\" is not a value audio.desk.pan's track takes."),
        ("audio.desk.mute track=3 mute=maybe", "\"maybe\" is not a value audio.desk.mute's mute takes."),
        ("audio.desk.mute track=3 track=4", "audio.desk.mute's track is given twice: give it once."),
        ("audio.desk.mute track=3 solo=true", "audio.desk.mute has no parameter \"solo\"."),
        ("audio.desk.mute track", "\"track\" is not a parameter: write it as name=value."),
        ("audio.master.gain gain=-144.5", "\"-144.5\" is not a value audio.master.gain's gain takes."),
        ("audio.master.gain track=3", "audio.master.gain has no parameter \"track\"."),
    ] {
        assert_eq!(desk.command(line), Err(said.to_owned()), "{line}");
    }
    assert_eq!(desk, before);
    // On a desk that is playing a command moves its faders, and one refused leaves it playing as it was.
    let mut playing = still(&desk);
    let was = playing.clone();
    assert!(playing.command("audio.desk.gain track=3 gain=99").is_err());
    assert_eq!(playing, was);
    assert!(playing.command("audio.desk.gain track=3 gain=0").is_ok());
    assert!(!playing.still() && playing.desk().strip(TrackId(3)).gain == 0.0);
}
