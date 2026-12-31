//! The `lyracord` command.

use clap::Parser;

/// Client mod for Discord Phoenix.
#[derive(Parser)]
#[command(name = "lyracord", version, arg_required_else_help = true)]
struct Cli {}

fn main() {
    Cli::parse();
}
