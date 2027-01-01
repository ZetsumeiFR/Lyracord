//! The `lyracord` command.

mod check;
mod launch;
mod links;
#[cfg(target_os = "linux")]
mod openers;
mod plugin;

use std::error::Error;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use lyracord_locate::SITES;

/// Client mod for Discord Phoenix.
#[derive(Parser)]
#[command(name = "lyracord", version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Tell which extension points a build of the client still has
    ///
    /// Exits with 0 when all sites are ready, 1 when one is not, 2 for wrong arguments, and 3 when
    /// the file cannot be read or the result cannot be printed.
    Check(check::Arguments),
    /// Start Discord with Lyracord
    ///
    /// Runs until Discord ends and exits with its code, or with 125 when it could not be started.
    Launch(launch::Arguments),
    #[command(subcommand)]
    Plugin(plugin::Command),
}

fn main() -> ExitCode {
    #[cfg(target_os = "linux")]
    if let Some(code) = openers::stand_in() {
        return code;
    }
    let result = match Cli::parse().command {
        Command::Check(arguments) => return check::execute(&arguments, &SITES),
        Command::Launch(arguments) => return launch::execute(&arguments),
        Command::Plugin(command) => command.run(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report(error.as_ref());
            ExitCode::FAILURE
        }
    }
}

/// Prints an error with everything that led to it.
fn report(error: &dyn Error) {
    eprintln!("error: {}", explained(error));
}

/// An error with everything that led to it.
fn explained(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text = format!("{text}: {cause}");
        source = cause.source();
    }
    text
}
