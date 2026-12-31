//! The `lyracord` command.

mod plugin;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Client mod for Discord Phoenix.
#[derive(Parser)]
#[command(name = "lyracord", version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(subcommand)]
    Plugin(plugin::Command),
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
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
