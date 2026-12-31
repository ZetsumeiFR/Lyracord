//! Why a guest call ended badly, in fixed words: nothing here repeats what the guest said.
use lyracord_api::PluginError;
use wasmtime::Trap;

/// Part of the reason when a call used up its fuel or its time. Which of the two comes first
/// depends on the computer, so they share one text.
pub const RAN_TOO_LONG: &str = "ran longer than a plugin may";

#[derive(Debug, thiserror::Error)]
#[error("text limit")]
pub(super) struct TextLimit;

pub(super) fn describe(error: &wasmtime::Error) -> PluginError {
    let text = match error.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel | Trap::Interrupt) => RAN_TOO_LONG,
        Some(Trap::StackOverflow) => "needed more than 256 KiB of stack",
        Some(_) => "crashed",
        None if error.is::<TextLimit>() => "a text was longer than 64 KiB",
        // Wasmtime has no type for this one.
        None if error
            .root_cause()
            .to_string()
            .starts_with("forcing trap when growing memory") =>
        {
            "needed more than 16 MiB of memory"
        }
        None => "broke the plugin contract or a limit",
    };
    PluginError(text.into())
}
