//! rocketfactory's command line, as a library the binary and its tests share.
//!
//! `rocketfactory handles` writes the manifest of every handle the engines built in offer: TOML for a person, JSON
//! (`--json`) for a program, an agent or moonglass. `render` and `export` come with the engines that do them.

use rocketfactory_core::{HandleError, HandleRegistry};
use std::io::Write;

/// How each engine built in registers its handles. An engine's crate offers a function of this shape, and it is
/// listed in [`ENGINES`] when the engine joins the command line.
pub type Register = fn(&mut HandleRegistry) -> Result<(), HandleError>;

/// Every engine built in: the raster engine's session (host M1), the first, and the mixer (audio M1).
pub const ENGINES: &[Register] =
    &[rocketfactory_session::register, rocketfactory_mix::register, rocketfactory_player::register];

/// The registry of every engine in `engines`, each checked as it registers.
///
/// # Errors
///
/// The first [`HandleError`]: a handle that is not well formed, or an id two engines both claim.
pub fn registry(engines: &[Register]) -> Result<HandleRegistry, HandleError> {
    let mut registry = HandleRegistry::new();
    for register in engines {
        register(&mut registry)?;
    }
    Ok(registry)
}

/// What `rocketfactory help` says.
pub const USAGE: &str = "\
Usage: rocketfactory <command>

Commands:
  handles          Write the manifest of every handle the engines offer, as TOML.
  handles --json   The same manifest, as JSON.
  help             Say this.
";

/// The exit status when the command line is not one rocketfactory knows.
pub const USAGE_ERROR: u8 = 2;

/// Runs the command line `args` (without the program's name) against `engines`, writing to `out` and `err`, and
/// gives the exit status: 0 when it did what was asked, 1 when it could not, [`USAGE_ERROR`] when it was not asked
/// anything it knows.
pub fn run(args: &[String], engines: &[Register], out: &mut impl Write, err: &mut impl Write) -> u8 {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let json = match args.as_slice() {
        ["handles"] => false,
        ["handles", "--json"] => true,
        ["help" | "--help" | "-h"] => return finish(out.write_all(USAGE.as_bytes()), err),
        [] => return refuse(err, "rocketfactory needs a command."),
        [command, ..] if *command == "handles" => {
            return refuse(err, "rocketfactory handles takes no argument but --json.");
        }
        [command, ..] => {
            return refuse(err, &format!("rocketfactory has no command {command:?}."));
        }
    };
    let registry = match registry(engines) {
        Ok(registry) => registry,
        Err(error) => {
            let _ = writeln!(err, "{error}");
            return 1;
        }
    };
    let manifest = registry.manifest();
    let text = if json { manifest.to_json() } else { manifest.to_toml() };
    finish(out.write_all(text.as_bytes()).and_then(|()| out.flush()), err)
}

fn refuse(err: &mut impl Write, sentence: &str) -> u8 {
    let _ = write!(err, "{sentence}\n\n{USAGE}");
    USAGE_ERROR
}

fn finish(written: std::io::Result<()>, err: &mut impl Write) -> u8 {
    match written {
        Ok(()) => 0,
        Err(error) => {
            let _ = writeln!(err, "rocketfactory could not write its output: {error}.");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rocketfactory_core::handle::{Cost, Kind, Param, Port, Rung, Undo};
    use rocketfactory_core::{Curve, Handle, ValueTypeId};

    const LAYER: ValueTypeId = ValueTypeId("raster.layer");

    const CURVES: Handle = Handle {
        id: "raster.adjust.curves",
        kind: Kind::Adjustment,
        title: "Curves",
        summary: "Remaps each channel's tones through a curve.",
        takes: &[Port::required("layer", LAYER)],
        gives: Some(LAYER),
        params: &[Param::curve("points", "Points", Curve::IDENTITY)],
        rungs: &[Rung::Cpu],
        cost: Cost::PerPixel,
        undo: Undo::Step,
        cases: &[],
    };

    fn engine(registry: &mut HandleRegistry) -> Result<(), HandleError> {
        registry.register(CURVES)
    }

    fn broken_engine(registry: &mut HandleRegistry) -> Result<(), HandleError> {
        registry.register(Handle { id: "raster.adjust.curves", rungs: &[], ..CURVES })
    }

    fn call(args: &[&str], engines: &[Register]) -> (u8, String, String) {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let status = run(&args, engines, &mut out, &mut err);
        (status, String::from_utf8(out).expect("utf-8"), String::from_utf8(err).expect("utf-8"))
    }

    #[test]
    fn handles_writes_the_manifest_as_toml_or_json() {
        let (status, out, err) = call(&["handles"], &[engine]);
        assert_eq!((status, err.as_str()), (0, ""));
        assert!(out.contains("manifest = 1\n\n[[handle]]\nid = \"raster.adjust.curves\"\n"), "{out}");
        let (status, out, err) = call(&["handles", "--json"], &[engine]);
        assert_eq!((status, err.as_str()), (0, ""));
        assert!(
            out.starts_with("{\n  \"manifest\": 1,\n  \"handle\": [\n    {\n      \"id\": \"raster.adjust.curves\"")
        );
    }

    #[test]
    fn the_engines_built_in_offer_the_raster_sessions_handles() {
        let (status, out, _) = call(&["handles", "--json"], ENGINES);
        assert_eq!(status, 0);
        for id in ["raster.document.open-test-image", "raster.history.redo", "raster.history.undo", "raster.layer.add"]
        {
            assert!(out.contains(&format!("\"id\": \"{id}\"")), "{id} is not in {out}");
        }
        // And the mixer's, in the same manifest, in the order of the ids: `audio` before `paint` and `raster`.
        for id in [
            "audio.clip.gain",
            "audio.desk.solo",
            "audio.master.gain",
            "audio.loudness.measure",
            "audio.transition.crossfade",
        ] {
            assert!(out.contains(&format!("\"id\": \"{id}\"")), "{id} is not in {out}");
        }
        assert!(out.find("audio.transition.crossfade") < out.find("paint.brush"), "{out}");
    }

    #[test]
    fn an_engine_with_a_handle_not_well_formed_fails_in_a_sentence() {
        let (status, out, err) = call(&["handles"], &[broken_engine]);
        assert_eq!((status, out.as_str()), (1, ""));
        assert_eq!(
            err,
            "The handle \"raster.adjust.curves\" was not registered: it does not run on the CPU, the oracle every \
             other rung is held to.\n"
        );
        let (status, _, err) = call(&["handles"], &[engine, engine]);
        assert_eq!(status, 1);
        assert!(err.contains("a handle with this id is already registered"), "{err}");
    }

    #[test]
    fn a_command_it_does_not_know_is_refused_with_the_usage() {
        for (args, said) in [
            (&[][..], "rocketfactory needs a command."),
            (&["render"][..], "rocketfactory has no command \"render\"."),
            (&["handles", "--yaml"][..], "rocketfactory handles takes no argument but --json."),
            (&["\u{1b}[2J"][..], "rocketfactory has no command \"\\u{1b}[2J\"."),
        ] {
            let (status, out, err) = call(args, &[engine]);
            assert_eq!((status, out.as_str()), (USAGE_ERROR, ""), "{args:?}");
            assert!(err.starts_with(said), "{args:?}: {err}");
            assert!(err.ends_with(USAGE), "{args:?}");
        }
        let (status, out, _) = call(&["help"], &[]);
        assert_eq!((status, out.as_str()), (0, USAGE));
    }
}
