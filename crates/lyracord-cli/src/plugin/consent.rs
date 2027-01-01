//! Turning on a plugin of another author: what the user sees and agrees to.
//!
//! The consent is for one exact file and its permissions. The client compares the file's hash at every
//! start, and refuses a `plugin.toml` that differs from the one inside the file. So the hash stands for
//! everything that is shown here.

use std::collections::BTreeSet;
use std::io::{self, BufRead, IsTerminal, Write};

use lyracord_api::Permission;
use lyracord_core::settings::Settings;
use lyracord_wasm::{PluginFiles, hexadecimal, quoted};
use thiserror::Error;

use super::page;

#[derive(Debug, Error)]
pub enum Refusal {
    #[error("{0} was not turned on. Nothing was changed.")]
    Declined(String),
    #[error(
        "{id} needs your consent, and there is no terminal that shows the question and takes the \
         answer. If you agree to what was printed, run: lyracord plugin enable {id} --accept {hash}"
    )]
    NoTerminal { id: String, hash: String },
    #[error("the terminal is too narrow to show the plugin. Make it wider and try again")]
    NarrowTerminal,
    #[error(
        "--accept names another file. The installed one has the hash {0}. Look at the plugin again, and \
         agree only if you expect this file"
    )]
    OtherFile(String),
    #[error("the question could not be asked")]
    Terminal(#[from] io::Error),
}

/// What a plugin may do with a permission, in the words of the question.
fn allows(permission: Permission) -> &'static str {
    match permission {
        Permission::MessageSend => "read, change and stop new messages that you send",
        Permission::MessageEdit => "read, change and stop edits of your messages",
        Permission::UploadName => {
            "read and change the names of files you upload, and stop the upload"
        }
        Permission::Typing => "see and stop typing notices",
        Permission::Telemetry => "stop usage and crash reports",
        Permission::Storage => "keep data of its own on this computer",
    }
}

/// Everything that the consent is about. What the plugin says comes first and has a limit; what it may do
/// stands right above the question.
fn describe(files: &PluginFiles, earlier: Option<&BTreeSet<Permission>>) -> String {
    let manifest = files.manifest();
    let mut text = page::own(
        "",
        "This plugin is not part of Lyracord, and nobody of Lyracord has checked it. Its name, \
         version, author and description, in quotation marks, are its own words.",
    );
    text.push('\n');
    text += &page::foreign("  Name     ", &quoted(&manifest.name, 60));
    text += &page::foreign("  Version  ", &quoted(&manifest.version.to_string(), 60));
    if !manifest.description.is_empty() {
        text += &page::foreign("  About    ", &quoted(&manifest.description, 300));
    }
    if !manifest.authors.is_empty() {
        text += &page::foreign("  Author   ", &quoted(&manifest.authors.join(", "), 120));
    }
    text += &page::foreign("  Id       ", &quoted(manifest.id.as_str(), 64));
    // In one piece, because it is copied and compared.
    text += &format!("  File     {}\n\n", hexadecimal(&files.sha256()));
    text += &page::own(
        "",
        "It runs in a sandbox, without files, network or other programs. Your consent is only for this \
         file and these permissions. A changed plugin asks again.",
    );
    if earlier.is_some() {
        text += &page::own(
            "",
            "You agreed to an earlier file or to other permissions of this plugin before.",
        );
    }
    text.push('\n');
    if manifest.permissions.is_empty() {
        text += &page::own(
            "",
            "It asks for no permission, so it cannot see or change anything of yours.",
        );
    } else {
        text += "It asks to:\n";
        for permission in &manifest.permissions {
            let is_new = earlier.is_some_and(|known| !known.contains(permission));
            let start = if is_new { "  - new: " } else { "  - " };
            text += &page::own(start, allows(*permission));
        }
    }
    text
}

/// Whether the user already agreed to this file with everything that it asks for now.
pub fn is_given(files: &PluginFiles, settings: &Settings) -> bool {
    let id = &files.manifest().id;
    settings.wasm_sha256(id) == Some(files.sha256())
        && settings
            .granted(id)
            .is_superset(&files.manifest().permissions)
}

/// Shows the plugin and asks, or compares it with the hash that `accepted` names.
///
/// # Errors
/// Without consent.
pub fn obtain(
    files: &PluginFiles,
    settings: &Settings,
    accepted: Option<&str>,
) -> Result<(), Refusal> {
    let (id, hash) = (&files.manifest().id, hexadecimal(&files.sha256()));
    let has_agreed = settings.wasm_sha256(id).is_some();
    let earlier = has_agreed.then(|| settings.granted(id));
    let mut output = io::stdout().lock();
    output.write_all(describe(files, earlier.as_ref()).as_bytes())?;
    if let Some(accepted) = accepted {
        return if accepted.eq_ignore_ascii_case(&hash) {
            Ok(())
        } else {
            Err(Refusal::OtherFile(hash))
        };
    }
    let input = io::stdin();
    if !input.is_terminal() || !output.is_terminal() {
        return Err(Refusal::NoTerminal {
            id: id.to_string(),
            hash,
        });
    }
    if page::columns().is_some_and(|columns| columns < page::NARROWEST) {
        return Err(Refusal::NarrowTerminal);
    }
    write!(output, "\nTurn it on? [y/N] ")?;
    output.flush()?;
    let mut answer = String::new();
    input.lock().read_line(&mut answer)?;
    if matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        Ok(())
    } else {
        Err(Refusal::Declined(id.to_string()))
    }
}
