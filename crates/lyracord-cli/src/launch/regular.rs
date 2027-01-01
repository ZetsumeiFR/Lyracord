//! Whether this desktop has a regular Discord.

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Folders in which a Discord that was not started by Lyracord keeps its data: the usual client of
/// every channel, the one from Flatpak and Snap, and an official Phoenix. Those from Flatpak and Snap count
/// because both can be given the desktop's keyring.
const CONFIG: [&str; 5] = [
    "discord",
    "discordptb",
    "discordcanary",
    "discorddevelopment",
    "discord-phoenix",
];
const HOME: [&str; 7] = [
    ".var/app/com.discordapp.Discord",
    ".var/app/com.discordapp.DiscordPTB",
    ".var/app/com.discordapp.DiscordCanary",
    ".var/app/com.discordapp.DiscordDevelopment",
    "snap/discord",
    "snap/discord-ptb",
    "snap/discord-canary",
];

/// The first of these folders that is there, or of which that cannot be ruled out. Reads nothing in it. `own` is
/// the folder that Lyracord gives its client.
///
/// A variable can be set in a terminal and not for the desktop, or the other way round. So the folder that it
/// names counts, and the usual one as well.
pub fn profile(variable: impl Fn(&str) -> Option<OsString>, own: &Path) -> Option<PathBuf> {
    let named = |name| {
        variable(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let absolute = |name| named(name).filter(|path| path.is_absolute());
    let home = absolute("HOME");
    let bases = |name, usual| {
        let usual = home.as_ref().map(|home| home.join(usual));
        absolute(name).into_iter().chain(usual)
    };
    let config = bases("XDG_CONFIG_HOME", ".config")
        .chain(absolute("DISCORD_USER_DATA_DIR"))
        .flat_map(|base| CONFIG.map(|name| base.join(name)));
    let data = bases("XDG_DATA_HOME", ".local/share").map(|base| base.join("discord-phoenix"));
    let home = home
        .iter()
        .flat_map(|base| HOME.map(|name| base.join(name)));
    // The client takes this one as it is. Lyracord's own is there in a start from within its client.
    let chosen = named("LIBDISCORD_DATA_DIR").filter(|folder| !is_same(folder, own));
    config
        .chain(data)
        .chain(home)
        .chain(chosen)
        .find(|path| can_be_there(path))
}

fn can_be_there(folder: &Path) -> bool {
    match fs::metadata(folder) {
        Ok(found) => found.is_dir(),
        // A link to a place that is not there now, such as a drive.
        Err(error) if error.kind() == ErrorKind::NotFound => folder.is_symlink(),
        Err(error) => error.kind() != ErrorKind::NotADirectory,
    }
}

fn is_same(one: &Path, other: &Path) -> bool {
    one == other
        || fs::canonicalize(one)
            .is_ok_and(|one| fs::canonicalize(other).is_ok_and(|other| one == other))
}
