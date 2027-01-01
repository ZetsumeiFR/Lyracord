use wasmtime::Config;

pub(crate) const BUILD: &str = concat!("LYRACORD-PULLEY-1 ", env!("LYRACORD_COMPILER_BUILD"), "\n");
pub(crate) const ARTIFACT_LIMIT: usize = 32 << 20;
pub(crate) const COMPONENT_BYTES: usize = 4 << 20;
// On macOS only the client uses it: it measures the helper.
#[cfg(any(target_os = "linux", not(lyracord_companion)))]
pub(crate) const MEMORY: u64 = 512 << 20;
/// Passing this ends the helper by SIGXCPU, a signal of its own. With only the hard limit it
/// would be SIGKILL, which can come from anywhere.
pub(crate) const CPU: u64 = 10;
pub(crate) const CPU_HARD: u64 = CPU + 1;
/// The component is not valid.
pub(crate) const INVALID: i32 = 65;
/// The component needs more than the helper may use. Not for a system short of memory.
pub(crate) const RESOURCES: i32 = 66;
#[cfg(lyracord_companion)]
pub(crate) const INTERNAL: i32 = 70;
pub(crate) fn config() -> wasmtime::Result<Config> {
    let mut config = Config::new();
    config
        .target("pulley64")?
        .consume_fuel(true)
        .epoch_interruption(true)
        .max_wasm_stack(256 * 1024);
    Ok(config)
}
