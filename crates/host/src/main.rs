//! `rocketfactory-host`: the native host, started beside the desktop window by the process that will speak to it. It
//! reads requests on its standard input and writes replies on its standard output ([`rocketfactory_host::protocol`]),
//! nothing else on either, and ends when its input closes. A program of its own, not a command of `rocketfactory`'s,
//! since the command line stands beside the host in the crates' layers, not above it.

use std::process::ExitCode;

fn main() -> ExitCode {
    match rocketfactory_host::serve(std::io::stdin().lock(), std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("The host stopped: its starter is gone ({error}).");
            ExitCode::FAILURE
        }
    }
}
