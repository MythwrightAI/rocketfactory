//! The mixer's handles: registered in core's registry, in the order of their ids, each parameter's range what the
//! mixer itself holds a value to.

use rocketfactory_audio::limits;
use rocketfactory_core::HandleRegistry;
use rocketfactory_core::handle::{Cost, Kind, ParamKind, Rung, Undo};
use rocketfactory_mix::{CROSSFADE, Desk, GAIN, HANDLES, PAN, register};
use rocketfactory_timeline::TrackId;

#[test]
fn the_mixers_handles_are_registered_in_the_order_of_their_ids_each_on_the_cpu_by_the_sample() {
    let mut registry = HandleRegistry::new();
    register(&mut registry).expect("well formed");
    let ids: Vec<&str> = registry.iter().map(|handle| handle.id).collect();
    let listed = [
        "audio.clip.gain",
        "audio.clip.pan",
        "audio.desk.gain",
        "audio.desk.mute",
        "audio.desk.pan",
        "audio.desk.solo",
        "audio.master.gain",
        "audio.transition.crossfade",
    ];
    assert_eq!(ids, listed);
    assert_eq!(HANDLES.iter().map(|handle| handle.id).collect::<Vec<_>>(), listed, "written in that order too");
    assert_eq!([GAIN, PAN, CROSSFADE], [listed[0], listed[1], listed[7]], "the ids the mixer runs");
    for handle in HANDLES {
        assert_eq!((handle.rungs, handle.cost), (&[Rung::Cpu][..], Cost::PerSample), "{}", handle.id);
        let clips = handle.id.starts_with("audio.clip.") || handle.id == CROSSFADE;
        let expected = if clips { (Kind::Adjustment, Undo::Step) } else { (Kind::Command, Undo::None) };
        assert_eq!((handle.kind, handle.undo), expected, "{}", handle.id);
        assert!(handle.params.iter().all(|param| param.accepts(&param.default_value())), "{}", handle.id);
    }
    // Registered twice, the ids are taken: all or none.
    assert!(register(&mut registry).is_err() && registry.len() == 8);
    let manifest = registry.manifest().to_json();
    assert!(manifest.contains("\"id\": \"audio.desk.solo\"") && manifest.contains("\"cost\": \"per-sample\""));
}

/// A handle's range is what the mixer holds the value to: a gain from -144 to +24 dB, a pan from -1 to 1, on a clip
/// and on the desk alike; a crossfade's curves are the two the mixer runs.
#[test]
fn each_parameters_range_is_what_the_mixer_holds_its_value_to() {
    let param = |id: &str, name: &str| {
        let handle = HANDLES.iter().find(|handle| handle.id == id).expect("a handle");
        handle.params.iter().find(|param| param.name == name).expect("a parameter").kind
    };
    for id in [GAIN, "audio.desk.gain", "audio.master.gain"] {
        let ParamKind::Scalar { min, max, default, .. } = param(id, "gain") else { panic!("{id}") };
        assert_eq!((min, max, default), (limits::GAIN_MIN, limits::GAIN_MAX, 0.0), "{id}");
    }
    for id in [PAN, "audio.desk.pan"] {
        let ParamKind::Scalar { min, max, default, .. } = param(id, "pan") else { panic!("{id}") };
        assert_eq!((min, max, default), (-1.0, 1.0, 0.0), "{id}");
    }
    let ParamKind::Choice { options, default } = param(CROSSFADE, "curve") else { panic!("a choice") };
    assert_eq!((options, default), (&["equal-power", "linear"][..], 0));
    // The desk takes each end of a range and nothing past it, by its command as by its own check.
    let mut desk = Desk::new();
    for (gain, taken) in [("-144", true), ("24", true), ("24.000001", false), ("-144.000001", false)] {
        assert_eq!(desk.command(&format!("audio.desk.gain track=2 gain={gain}")).is_ok(), taken, "{gain}");
        assert_eq!(desk.set_gain(TrackId(2), gain.parse().unwrap()).is_ok(), taken, "{gain}");
        assert_eq!(desk.command(&format!("audio.master.gain gain={gain}")).is_ok(), taken, "{gain}");
    }
    for (pan, taken) in [("-1", true), ("1", true), ("1.000001", false), ("-1.000001", false)] {
        assert_eq!(desk.command(&format!("audio.desk.pan track=2 pan={pan}")).is_ok(), taken, "{pan}");
        assert_eq!(desk.set_pan(TrackId(2), pan.parse().unwrap()).is_ok(), taken, "{pan}");
    }
    // A track's id is a whole number a double holds exactly, from 1.
    let ParamKind::Scalar { min, max, step, .. } = param("audio.desk.mute", "track") else { panic!("a number") };
    assert_eq!((min, max, step), (1.0, 9_007_199_254_740_991.0, 1.0));
    assert!(desk.command("audio.desk.mute track=9007199254740991").is_ok());
    assert!(desk.command("audio.desk.mute track=9007199254740992").is_err());
    assert!(desk.strip(TrackId(9_007_199_254_740_991)).mute);
}
