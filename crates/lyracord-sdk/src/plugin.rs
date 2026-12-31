use std::convert::Infallible;

use lyracord_api::{MessageSend, Typing, UploadName, Verdict};

/// What a plugin does. Every method is optional; one that is left out lets its event pass.
///
/// Each event method needs its permission in `plugin.toml`. Lyracord makes one call at a time
/// and gives each only a short time. A panic, a call that runs too long or too much memory stops
/// the plugin until the user turns it off and on; the event then goes on as if the plugin were
/// not there.
///
/// Lyracord creates the plugin with [`Default`] each time it is turned on. What has to survive
/// belongs into [`storage`](crate::storage).
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a Lyracord plugin",
    note = "add `#[lyracord_sdk::export] impl lyracord_sdk::Plugin for {Self} {{}}`"
)]
pub trait Plugin: Default + 'static {
    /// Called once before the first event. Prepare here what takes long, such as a regular
    /// expression: starting may take longer than an event.
    fn enable(&mut self) {}

    /// Called when the user turns the plugin off.
    fn disable(&mut self) {}

    /// At least one setting changed; read the new values from [`settings`](crate::settings).
    fn settings_changed(&mut self) {}

    /// The user sends a message (`message-send`) or saves an edit (`message-edit`). A
    /// replacement is the new text.
    fn message_send(&mut self, _message: &MessageSend) -> Verdict<String> {
        Verdict::Pass
    }

    /// The user uploads a file (`upload-name`). A replacement is the new name.
    fn upload_name(&mut self, _upload: &UploadName) -> Verdict<String> {
        Verdict::Pass
    }

    /// Discord is about to tell a channel that the user is typing (`typing`). It can only pass
    /// or be blocked.
    fn typing(&mut self, _typing: &Typing) -> Verdict<Infallible> {
        Verdict::Pass
    }
}
