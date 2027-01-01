//! The `lyracord` command.

mod check;
mod plugin;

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
    #[command(subcommand)]
    Plugin(plugin::Command),
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Check(arguments) => return check::execute(&arguments, &SITES),
        Command::Plugin(command) => command.run(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
