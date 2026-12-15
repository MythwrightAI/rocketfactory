//! `rocketfactory-host`: the native host, started beside the desktop window by the process that will speak to it.
//! It writes its socket's path and its secret on standard output, each on a line, for its starter alone, then
//! answers until asked to stop, or until its standard input closes: its starter holds that pipe open, and when the
//! starter is gone, crashed or not, so is the host, with the document nobody else could reach. The socket's folder is
//! made under `XDG_RUNTIME_DIR`, else the system's temporary folder. A program of its own, not a command of `rocketfactory`'s, since the command line stands beside the host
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
    let path = host.path().to_owned();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        let _ = std::fs::remove_file(&path);
        if let Some(folder) = path.parent() {
            let _ = std::fs::remove_dir(folder);
        }
        std::process::exit(0);
    });
    match host.serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("The host stopped: {error}.");
            ExitCode::FAILURE
        }
    }
}
