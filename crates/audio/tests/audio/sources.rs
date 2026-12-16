//! The sources: every byte of a source handed in charged before it is kept, to the byte; each silent where it has no
//! sample; each generated one the same however a window is asked for; and each refusal by its origin.

use rocketfactory_audio::{AudioError, Held, Noise, Pcm, Silence, Sound, Tone, limits};
use rocketfactory_core::BLOCK;

fn window(sound: &dyn Sound, channel: usize, from: i64, len: usize) -> Vec<f32> {
    let mut out = vec![f32::NAN; len];
    sound.read(channel, from, &mut out);
    out
}

#[test]
fn a_pcm_is_charged_its_samples_and_the_allocators_rounding_to_the_byte_and_gives_them_back_as_it_is_dropped() {
    let each = BLOCK as u64;
    assert_eq!(Pcm::charge_for(2, 10), Some(2 * 10 * 4 + each));
    assert_eq!(Pcm::charge_for(1, 0), Some(each));
    // Past what u64 holds on a 64-bit target; on wasm32 the most samples a slice can hold still fit.
    let most = (usize::MAX as u64).checked_mul(8 * 4).and_then(|it| it.checked_add(each));
    assert_eq!(Pcm::charge_for(8, usize::MAX), most);
    assert_eq!(most.is_none(), size_of::<usize>() == 8);
    let held = Held::new(1_000);
    let pcm = Pcm::new(48_000, &[&[0.25; 10], &[0.5; 10]], &held).unwrap();
    assert_eq!((pcm.charged(), held.kept()), (80 + each, 80 + each));
    let other = Pcm::new(48_000, &[&[0.0; 3]], &held).unwrap();
    assert_eq!(held.kept(), 80 + 12 + 2 * each);
    drop(pcm);
    assert_eq!(held.kept(), 12 + each);
    drop(other);
    assert_eq!(held.kept(), 0);
}

#[test]
fn a_dropped_source_gives_its_bytes_back_to_its_own_holder_and_no_other() {
    let (a, b) = (Held::default(), Held::default());
    let one = Pcm::new(48_000, &[&[0.5; 1_000]], &a).unwrap();
    let two = Pcm::new(48_000, &[&[0.5; 1_000]], &b).unwrap();
    let each = 4_000 + BLOCK as u64;
    assert_eq!((a.kept(), b.kept()), (each, each));
    drop(one);
    assert_eq!((a.kept(), b.kept()), (0, each));
    drop(two);
    assert_eq!((a.kept(), b.kept()), (0, 0));
    // A source outlives its holder's handle: the count it gives back to is shared, not the handle's.
    let kept = {
        let c = Held::new(5_000);
        Pcm::new(48_000, &[&[0.5; 1_000]], &c).unwrap()
    };
    assert_eq!(kept.charged(), each);
}

#[test]
fn a_pcm_past_what_may_be_kept_is_refused_and_nothing_is_charged() {
    let need = 2 * 10 * 4 + BLOCK as u64;
    let held = Held::new(need - 1);
    assert_eq!(
        Pcm::new(48_000, &[&[0.0; 10], &[0.0; 10]], &held),
        Err(AudioError::Held { asked: need, left: need - 1 })
    );
    assert_eq!(held.kept(), 0);
    let exact = Held::new(need);
    let kept = Pcm::new(48_000, &[&[0.0; 10], &[0.0; 10]], &exact).unwrap();
    assert_eq!(exact.kept(), need);
    assert_eq!(
        Pcm::new(48_000, &[&[0.0; 1]], &exact).err(),
        Some(AudioError::Held { asked: 4 + BLOCK as u64, left: 0 })
    );
    drop(kept);
    // The limit of a holder made by default is 1 GiB: eight channels of 2^25 samples pass it by the rounding alone.
    let held = Held::default();
    let whole = Pcm::charge_for(8, 1 << 25).unwrap();
    assert_eq!(held.room(whole), Err(AudioError::Held { asked: whole, left: limits::HELD }));
    assert!(held.room(Pcm::charge_for(8, (1 << 25) - 1).unwrap()).is_ok());
    assert_eq!(held.kept(), 0);
}

#[test]
fn a_pcm_is_silent_before_its_first_sample_and_from_its_end_on() {
    let samples: Vec<f32> = (1..=6).map(|it| it as f32).collect();
    let negative: Vec<f32> = samples.iter().map(|it| -it).collect();
    let pcm = Pcm::new(44_100, &[&samples, &negative], &Held::default()).unwrap();
    assert_eq!((pcm.rate(), pcm.channels(), pcm.frames()), (44_100, 2, Some(6)));
    assert_eq!(window(&pcm, 0, -3, 5), [0.0, 0.0, 0.0, 1.0, 2.0]);
    assert_eq!(window(&pcm, 1, 4, 4), [-5.0, -6.0, 0.0, 0.0]);
    assert_eq!(window(&pcm, 0, -2, 10), [0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 0.0, 0.0]);
    assert_eq!(window(&pcm, 0, 6, 3), [0.0; 3]);
    assert_eq!(window(&pcm, 0, -limits::REACH, 3), [0.0; 3]);
    assert_eq!(window(&pcm, 0, limits::REACH, 3), [0.0; 3]);
    assert_eq!(window(&pcm, 0, i64::MAX - 2, 3), [0.0; 3]);
}

#[test]
fn a_tone_and_noise_are_the_same_however_a_window_is_asked_for() {
    let tone = Tone::new(48_000, 2, 997.0, 0.5, 0.25).unwrap();
    let noise = Noise::new(48_000, 2, 0.75, 7).unwrap();
    for sound in [&tone as &dyn Sound, &noise] {
        assert_eq!(sound.frames(), None);
        for channel in 0..2 {
            let whole = window(sound, channel, -300, 1_000);
            let mut parts = Vec::new();
            for (from, len) in [(-300, 1), (-299, 299), (0, 450), (450, 250)] {
                parts.extend(window(sound, channel, from, len));
            }
            assert_eq!(whole.iter().map(|it| it.to_bits()).collect::<Vec<_>>(), {
                parts.iter().map(|it| it.to_bits()).collect::<Vec<_>>()
            });
        }
    }
    // The tone is the same on both channels and is its formula; its quarter turn starts at its peak.
    assert_eq!(window(&tone, 0, 0, 64), window(&tone, 1, 0, 64));
    assert_eq!(window(&tone, 0, 0, 1), [0.5]);
    // The noise keeps within its amplitude, is centred, and differs between channels.
    let (left, right) = (window(&noise, 0, 0, 20_000), window(&noise, 1, 0, 20_000));
    assert!(left.iter().all(|it| it.abs() <= 0.75) && left != right);
    let mean = left.iter().map(|it| f64::from(*it)).sum::<f64>() / 20_000.0;
    assert!(mean.abs() < 0.02, "{mean}");
    assert_eq!(window(&Silence::new(8_000, 3).unwrap(), 2, -5, 4), [0.0; 4]);
}

#[test]
fn sources_are_refused_each_for_its_own_reason() {
    let held = Held::default();
    assert_eq!(Pcm::new(7_999, &[&[0.0]], &held), Err(AudioError::SoundRate(7_999)));
    assert_eq!(Tone::new(384_001, 1, 1.0, 0.5, 0.0), Err(AudioError::SoundRate(384_001)));
    // A source and a block past the same limit are refused for two reasons, told apart.
    assert_ne!(AudioError::SoundRate(384_001), AudioError::BlockRate(384_001));
    assert_eq!(Pcm::new(48_000, &[], &held), Err(AudioError::SoundChannels(0)));
    assert_eq!(Silence::new(48_000, 9), Err(AudioError::SoundChannels(9)));
    assert_eq!(Noise::new(48_000, 0, 0.5, 1), Err(AudioError::SoundChannels(0)));
    assert_eq!(
        Pcm::new(48_000, &[&[0.0; 4], &[0.0; 3]], &held),
        Err(AudioError::SoundRagged { channel: 1, frames: 3, expected: 4 })
    );
    for hertz in [-1.0, 24_000.5, f64::NAN, f64::INFINITY] {
        assert_eq!(
            Tone::new(48_000, 1, hertz, 0.5, 0.0).map_err(|it| it.to_string()),
            Err(AudioError::ToneFrequency { hertz, rate: 48_000 }.to_string())
        );
    }
    assert!(Tone::new(48_000, 1, 24_000.0, 256.0, 0.0).is_ok());
    for amplitude in [256.001, -257.0, f64::NAN, f64::NEG_INFINITY] {
        let said = AudioError::Amplitude(amplitude).to_string();
        assert_eq!(Tone::new(48_000, 1, 1.0, amplitude, 0.0).map_err(|it| it.to_string()), Err(said.clone()));
        assert_eq!(Noise::new(48_000, 1, amplitude, 0).map_err(|it| it.to_string()), Err(said));
    }
    for phase in [1.000_000_1, -1.000_000_1, 1e308, f64::INFINITY, f64::NAN] {
        assert_eq!(
            Tone::new(48_000, 1, 1.0, 0.5, phase).map_err(|it| it.to_string()),
            Err(AudioError::TonePhase(phase).to_string())
        );
    }
    assert!(Tone::new(48_000, 1, 1.0, 0.5, 1.0).is_ok() && Tone::new(48_000, 1, 1.0, 0.5, -1.0).is_ok());
    assert_eq!(held.kept(), 0);
}

#[test]
fn a_tone_keeps_its_phase_far_in() {
    // At 48,000 a tone of 24 kHz from a quarter turn is +1 at every even position, 2^53 among them.
    let nyquist = Tone::new(48_000, 1, 24_000.0, 1.0, 0.25).unwrap();
    for n in [0, 2, 1 << 40, (1 << 53) - 2, 1 << 53] {
        assert_eq!(nyquist.at(n), 1.0, "at {n}");
        assert_eq!(nyquist.at(n + 1), -1.0, "at {}", n + 1);
    }
    // A frequency that is no whole number, against its turns worked out in whole numbers: the double 440.1 is
    // `mantissa / 2^shift` exactly, so `440.1 × n / 48,000` is `mantissa × n / (48,000 × 2^shift)`.
    let hertz = 440.1f64;
    let (mantissa, shift) = (hertz * (1u64 << 44) as f64, 44);
    assert_eq!(mantissa.fract(), 0.0);
    let tone = Tone::new(48_000, 1, hertz, 1.0, -0.375).unwrap();
    for n in [1_234_567i64, 1 << 30, (1 << 40) + 17, (1 << 52) + 12_345, (1 << 53) - 1, -(1 << 53)] {
        let over = 48_000i128 << shift;
        let turns = (mantissa as i128 * i128::from(n)).rem_euclid(over) as f64 / over as f64 - 0.375;
        let want = rocketfactory_audio::math::sin_pi(2.0 * turns);
        assert!((tone.at(n) - want).abs() < 1e-9, "at {n}: {} against {want}", tone.at(n));
    }
}
