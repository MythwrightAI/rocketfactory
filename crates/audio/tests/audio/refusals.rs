//! Each refusal, told apart by where it comes from, in its sentence; and a refused block changes nothing.

use rocketfactory_audio::{AudioError, Block, Channel, Loudness, limits};

#[test]
fn blocks_past_their_limits_are_refused_each_for_its_own_reason() {
    assert_eq!(Block::silent(7_999, 1, 1), Err(AudioError::BlockRate(7_999)));
    assert_eq!(Block::silent(384_001, 1, 1), Err(AudioError::BlockRate(384_001)));
    assert_eq!(Block::silent(48_000, 0, 1), Err(AudioError::BlockChannels(0)));
    assert_eq!(Block::silent(48_000, 9, 1), Err(AudioError::BlockChannels(9)));
    assert_eq!(Block::silent(48_000, 1, 65_537), Err(AudioError::Frames(65_537)));
    assert!(Block::silent(8_000, 8, 65_536).is_ok() && Block::silent(384_000, 1, 0).is_ok());
    let (a, b) = ([0.0f32; 4], [0.0f32; 3]);
    assert_eq!(Block::from_channels(48_000, &[&a, &b]), Err(AudioError::Ragged { channel: 1, frames: 3, expected: 4 }));
}

#[test]
fn meters_past_their_limits_are_refused_each_for_its_own_reason() {
    // A block and a meter at the same rate past the same limit are refused for two reasons, told apart.
    assert_eq!(Loudness::new(384_001, &[Channel::Mono]).err(), Some(AudioError::MeterRate(384_001)));
    assert_ne!(AudioError::MeterRate(384_001), AudioError::BlockRate(384_001));
    assert_eq!(Loudness::new(48_000, &[]).err(), Some(AudioError::MeterChannels(0)));
    assert_eq!(Loudness::new(48_000, &[Channel::Mono; 9]).err(), Some(AudioError::MeterChannels(9)));
    assert_eq!(
        Loudness::new(48_000, &[Channel::Left, Channel::Right, Channel::Left]).err(),
        Some(AudioError::ChannelTwice(Channel::Left))
    );
}

#[test]
fn a_block_unlike_the_meter_or_holding_a_bad_sample_is_refused_and_changes_nothing() {
    let mut meter = Loudness::new(48_000, &[Channel::Left, Channel::Right]).unwrap();
    meter.push(&Block::from_channels(48_000, &[&[0.5; 30_000], &[0.25; 30_000]]).unwrap()).unwrap();
    let before = meter.clone();
    assert_eq!(
        meter.push(&Block::silent(44_100, 2, 10).unwrap()),
        Err(AudioError::OtherRate { block: 44_100, meter: 48_000 })
    );
    assert_eq!(
        meter.push(&Block::silent(48_000, 1, 10).unwrap()),
        Err(AudioError::OtherChannels { block: 1, meter: 2 })
    );
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let left = [0.1, 0.2, bad, 0.3];
        let block = Block::from_channels(48_000, &[&[0.0; 4], &left]).unwrap();
        match meter.push(&block) {
            Err(AudioError::NotFinite { channel: 1, frame: 2, value }) => {
                assert!(value.to_bits() == bad.to_bits(), "{value}");
            }
            other => panic!("{bad}: {other:?}"),
        }
    }
    assert_eq!(meter, before);
}

/// A meter takes any finite sample: a mix of many voices passes the 256 a source's samples are held to, and a meter is
/// there to say how far. A source's own check still refuses what is past 256.
#[test]
fn a_meter_takes_any_finite_sample_and_a_sources_check_still_holds_256() {
    let mut meter = Loudness::new(48_000, &[Channel::Left, Channel::Right]).unwrap();
    for loud in [limits::SAMPLE, 256.001, -257.0, 1e30, f32::MAX, f32::MIN] {
        let left = [0.1, 0.2, loud, 0.3];
        let block = Block::from_channels(48_000, &[&[0.0; 4], &left]).unwrap();
        assert_eq!(block.check_finite(), Ok(()));
        assert_eq!(meter.push(&block), Ok(()), "{loud}");
        let within = loud.abs() <= limits::SAMPLE;
        let held = block.check_samples();
        assert_eq!(held.is_ok(), within, "{loud}");
        if !within {
            assert_eq!(held, Err(AudioError::Sample { channel: 1, frame: 2, value: loud }));
        }
    }
    assert_eq!(meter.given(), 24);
    assert_eq!(meter.sample_peak(), [0.0, f32::MAX]);
}

#[test]
fn every_refusal_is_one_sentence_naming_its_number() {
    let refusals = [
        (AudioError::BlockRate(7_999), "7999"),
        (AudioError::MeterRate(384_001), "384001"),
        (AudioError::BlockChannels(9), "9"),
        (AudioError::MeterChannels(0), "0"),
        (AudioError::Frames(65_537), "65537"),
        (AudioError::Ragged { channel: 1, frames: 3, expected: 4 }, "3"),
        (AudioError::ChannelTwice(Channel::LeftSurround), "left surround"),
        (AudioError::OtherRate { block: 44_100, meter: 48_000 }, "44100"),
        (AudioError::OtherChannels { block: 1, meter: 2 }, "1"),
        (AudioError::Sample { channel: 1, frame: 2, value: f32::NAN }, "NaN"),
        (AudioError::NotFinite { channel: 1, frame: 2, value: f32::INFINITY }, "inf"),
        (AudioError::BinPower(-1.0), "-1"),
        (AudioError::SoundRate(7_999), "7999"),
        (AudioError::SoundChannels(9), "9"),
        (AudioError::SoundRagged { channel: 1, frames: 3, expected: 4 }, "3"),
        (AudioError::Held { asked: 1_073_741_856, left: 12 }, "1073741856"),
        (AudioError::ToneFrequency { hertz: 24_000.5, rate: 48_000 }, "24000.5"),
        (AudioError::TonePhase(f64::INFINITY), "inf"),
        (AudioError::Amplitude(256.5), "256.5"),
        (AudioError::Position(9_007_199_254_740_993), "9007199254740993"),
        (AudioError::Fraction(1.0), "1"),
        (AudioError::Ratio(16.5), "16.5"),
        (AudioError::OutputChannels { block: 1, sound: 2 }, "2"),
        (AudioError::OutputFrames { block: 4, asked: 3 }, "4"),
        (AudioError::Gain(24.5), "24.5"),
        (AudioError::Pan(-1.5), "-1.5"),
        (AudioError::RampRate(7_999), "7999"),
        (AudioError::RampValue(f64::NAN), "NaN"),
    ];
    for (refusal, number) in refusals {
        let said = refusal.to_string();
        assert!(said.ends_with('.') && said.contains(number), "{said}");
        assert!(said.chars().next().is_some_and(char::is_uppercase), "{said}");
    }
}
