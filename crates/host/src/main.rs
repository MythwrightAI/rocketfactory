//! `rocketfactory-host`: the native host, started beside the desktop window by the process that will speak to it.
//! It writes its socket's path and its secret on standard output, each on a line, for its starter alone, then
//! answers until asked to stop. The socket's folder is made under `XDG_RUNTIME_DIR`, else the system's temporary
//! folder. A program of its own, not a command of `rocketfactory`'s, since the command line stands beside the host
//! in the crates' layers, not above it.

use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    let under = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, std::path::PathBuf::from);
    let host = match rocketfactory_host::Host::start(&under) {
        Ok(host) => host,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let mut out = std::io::stdout().lock();
    if let Err(error) =
        writeln!(out, "socket {}\nsecret {}", host.path().display(), host.secret()).and_then(|()| out.flush())
    {
        eprintln!("rocketfactory-host could not write its socket and secret: {error}.");
        return ExitCode::FAILURE;
    }
    drop(out);
    match host.serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("The host stopped: {error}.");
            ExitCode::FAILURE
        }
    }
}
