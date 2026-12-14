//! `rocketfactory`: the command line. See [`rocketfactory_cli::USAGE`].

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let status = rocketfactory_cli::run(
        &args,
        rocketfactory_cli::ENGINES,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr(),
    );
    ExitCode::from(status)
}
