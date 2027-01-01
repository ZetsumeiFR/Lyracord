//! What the guard of the client's copy on macOS decides, and what it and the launcher agree on. The guard itself is the
//! library `lyracord-guard-library`, which only the copy loads.

pub mod apart;
pub mod records;
pub mod rule;

/// How macOS knows the copy.
pub const IDENTIFIER: &str = "dev.lyracord.phoenix";

/// The exit code of a program that was not started, because its sign-in could not be kept apart.
pub const REFUSED: i32 = 117;

/// How the mark begins that stands in the library. Equal marks mean that a copy need not be made again.
pub const PREFIX: &str = "lyracord-guard:";

/// The entry of the copy's `Info.plist` that is for the guard, and what is in it.
pub mod settings {
    pub const ENTRY: &str = "Lyracord";
    /// Variables with the values that the client gets.
    pub const VARIABLES: &str = "Variables";
    /// Variables that the client does not get to see.
    pub const HIDDEN: &str = "Hidden";
    /// The path of Lyracord's library.
    pub const LIBRARY: &str = "Library";
}

/// Tells the copy's program to do something else than to start the client. See [`records`].
pub const TASK: &str = "LYRACORD_TASK";

/// When it is set, no window comes up or to the front, and the text of a notice goes to the terminal. For scripts and
/// tests.
pub const BACKGROUND: &str = "LYRACORD_BACKGROUND";

/// Lets a guard with the feature `qa` refuse, as on a macOS that no longer lets it stand in for the keychain. With
/// `files`, as on one that no longer has the sandbox.
pub const QA_REFUSE: &str = "LYRACORD_QA_REFUSE";

/// A guard with the feature `qa` takes this folder for the user's home when it keeps the client away from the files there.
pub const QA_HOME: &str = "LYRACORD_QA_HOME";

/// A guard with the feature `qa` uses this file in the copy's `HOME` in place of the user's keychain.
pub const QA_KEYCHAIN: &str = "qa.keychain-db";
