//! `lyracord check` with the locators of the tests, to see every kind of answer and exit code in a
//! terminal. The texts they look for are in this program itself:
//!
//! `cargo build -p lyracord-cli --example check-fixture`, then `check-fixture check-fixture`.

use std::process::ExitCode;

use clap::Parser;

#[path = "../src/check/mod.rs"]
mod check;
#[path = "../tests/fixture/mod.rs"]
mod fixture;

#[derive(Parser)]
struct Cli {
    #[command(flatten)]
    arguments: check::Arguments,
}

fn main() -> ExitCode {
    check::execute(&Cli::parse().arguments, &fixture::SITES)
}
