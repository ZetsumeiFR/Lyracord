//! Whether this desktop has a regular Discord.

use std::ffi::OsString;
use std::path::PathBuf;

/// Folders in which a Discord that was not started by Lyracord keeps its data: the usual client of
/// every channel, the one from Flatpak and Snap, and an official Phoenix.
const CONFIG: [&str; 5] = [
    "discord",
    "discordptb",
    "discordcanary",
    "discorddevelopment",
    "discord-phoenix",
];
const HOME: [&str; 4] = [
    ".var/app/com.discordapp.Discord",
    ".var/app/com.discordapp.DiscordPTB",
    ".var/app/com.discordapp.DiscordCanary",
    "snap/discord",
];

/// The first of these folders that exists. Only looks at whether it is there.
pub fn profile(variable: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let absolute = |name| {
        variable(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let home = absolute("HOME");
    let base = |name, fallback| absolute(name).or_else(|| Some(home.as_ref()?.join(fallback)));
    let config = base("XDG_CONFIG_HOME", ".config");
    let data = base("XDG_DATA_HOME", ".local/share");
    let config = config
        .iter()
        .flat_map(|base| CONFIG.map(|name| base.join(name)));
    let data = data.iter().map(|base| base.join("discord-phoenix"));
    let home = home
        .iter()
        .flat_map(|base| HOME.map(|name| base.join(name)));
    config.chain(data).chain(home).find(|path| path.is_dir())
}
