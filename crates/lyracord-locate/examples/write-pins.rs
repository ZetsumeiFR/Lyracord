//! Writes the pins of the real programs that `LYRACORD_TEST_ELF` and `LYRACORD_TEST_MACHO` name:
//!
//! `cargo run -p lyracord-locate --release --example write-pins`
//!
//! Read the difference with git before keeping it: a pin says what is right.

use std::path::Path;
use std::process::ExitCode;

#[path = "../tests/pins/format.rs"]
mod format;

fn main() -> ExitCode {
    let mut complete = true;
    for variable in ["LYRACORD_TEST_ELF", "LYRACORD_TEST_MACHO"] {
        let Some(program) = std::env::var_os(variable) else {
            println!("SKIPPED {variable} is not set");
            complete = false;
            continue;
        };
        let program = Path::new(&program);
        let folder = format::folder(program);
        std::fs::create_dir_all(&folder).expect("a folder for the pins");
        for (name, text) in format::pins(program) {
            std::fs::write(folder.join(name), text).expect("a pin");
        }
        println!("wrote {}", folder.display());
    }
    if complete {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
