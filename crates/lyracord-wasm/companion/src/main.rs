#[path = "../../src/admission.rs"]
mod admission;
#[path = "../../src/error.rs"]
mod error;
#[path = "../../src/helper_main.rs"]
mod helper_main;
#[path = "../../src/wire.rs"]
mod wire;
pub use error::SandboxError;
use wire::COMPONENT_BYTES;
fn main() {
    std::process::exit(helper_main::main());
}
#[cfg(target_os = "macos")]
mod darwin;
