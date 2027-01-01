use std::ffi::OsStr;

use super::*;

#[test]
fn other_libraries_of_the_user_are_loaded_too() {
    for (inherited, alone, with_library) in [
        ("", None, "/l/liblyracord.so"),
        (
            "/a.so /b.so",
            Some("/a.so:/b.so"),
            "/l/liblyracord.so:/a.so:/b.so",
        ),
        ("/old/liblyracord.so", None, "/l/liblyracord.so"),
        (
            " /l/liblyracord.so: /a.so",
            Some("/a.so"),
            "/l/liblyracord.so:/a.so",
        ),
    ] {
        let mut preload = Preload::new(OsStr::new(inherited));
        assert_eq!(preload.list(), alone.map(OsString::from), "{inherited:?}");
        preload.add("/l/liblyracord.so".into());
        assert_eq!(preload.list(), Some(with_library.into()), "{inherited:?}");
    }
}

/// A home folder, and other folders for what the variables can name.
struct Desktop(tempfile::TempDir);

impl Desktop {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// The search with `HOME` and these variables.
    fn regular(&self, variables: &[(&str, PathBuf)]) -> Option<PathBuf> {
        let find = |name: &str| match name {
            "HOME" => Some(self.path("home").into_os_string()),
            name => {
                let found = variables.iter().find(|(known, _)| *known == name);
                found.map(|(_, value)| value.clone().into_os_string())
            }
        };
        regular::profile(find, &self.path("own"))
    }
}

#[test]
fn a_regular_discord_is_found_wherever_it_keeps_its_data() {
    let desktop = Desktop::new();
    let moved = [
        ("XDG_CONFIG_HOME", desktop.path("config")),
        ("XDG_DATA_HOME", desktop.path("data")),
        ("DISCORD_USER_DATA_DIR", desktop.path("user-data")),
    ];
    assert_eq!(desktop.regular(&[]), None);
    assert_eq!(desktop.regular(&moved), None);
    assert_eq!(regular::profile(|_| None, &desktop.path("own")), None);
    for (name, is_usual) in [
        ("home/.config/discord", true),
        ("home/.config/discordptb", true),
        ("home/.config/discordcanary", true),
        ("home/.config/discorddevelopment", true),
        ("home/.config/discord-phoenix", true),
        ("home/.local/share/discord-phoenix", true),
        ("home/.var/app/com.discordapp.Discord", true),
        ("home/.var/app/com.discordapp.DiscordPTB", true),
        ("home/.var/app/com.discordapp.DiscordCanary", true),
        ("home/snap/discord", true),
        ("home/snap/discord-canary", true),
        ("config/discord", false),
        ("config/discord-phoenix", false),
        ("data/discord-phoenix", false),
        ("user-data/discordcanary", false),
    ] {
        let profile = desktop.path(name);
        fs::create_dir_all(&profile).unwrap();
        // The variables of this start need not be those of the desktop, so the usual folder always counts.
        assert_eq!(desktop.regular(&moved), Some(profile.clone()), "{name}");
        assert_eq!(desktop.regular(&[]).is_some(), is_usual, "{name}");
        fs::remove_dir(profile).unwrap();
    }
    let relative = [("XDG_CONFIG_HOME", PathBuf::from("config"))];
    fs::create_dir_all(desktop.path("home/.config/discord")).unwrap();
    assert!(desktop.regular(&relative).is_some());
}

#[test]
fn a_folder_that_the_user_chose_counts_and_lyracords_own_does_not() {
    use std::os::unix::fs::symlink;

    let desktop = Desktop::new();
    let chosen = |name: &str| desktop.regular(&[("LIBDISCORD_DATA_DIR", desktop.path(name))]);
    assert_eq!(chosen("chosen"), None);
    for name in ["chosen", "own"] {
        fs::create_dir(desktop.path(name)).unwrap();
    }
    symlink(desktop.path("own"), desktop.path("link-to-own")).unwrap();
    assert_eq!(chosen("chosen"), Some(desktop.path("chosen")));
    assert_eq!(chosen("own"), None);
    assert_eq!(chosen("link-to-own"), None);
}

#[test]
fn what_cannot_be_looked_at_counts_as_a_regular_discord() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let desktop = Desktop::new();
    let config = desktop.path("home/.config");
    fs::create_dir_all(&config).unwrap();
    let set_mode = |mode| fs::set_permissions(&config, fs::Permissions::from_mode(mode)).unwrap();
    set_mode(0o000);
    let found = desktop.regular(&[]);
    set_mode(0o700);
    assert_eq!(found, Some(config.join("discord")));

    // Such as a folder on a drive that is not there now.
    symlink(desktop.path("drive/discord"), config.join("discordptb")).unwrap();
    assert_eq!(desktop.regular(&[]), Some(config.join("discordptb")));
    fs::remove_file(config.join("discordptb")).unwrap();

    fs::write(config.join("discord"), "").unwrap();
    assert_eq!(desktop.regular(&[]), None, "no profile is a file");
    fs::remove_dir_all(&config).unwrap();
    fs::write(&config, "").unwrap();
    assert_eq!(desktop.regular(&[]), None);
}

#[test]
fn only_a_running_client_that_was_never_healthy_is_stuck() {
    use std::sync::mpsc::channel;

    use lyracord_core::recovery::Stage;

    let folder = tempfile::tempdir().unwrap();
    let file = RecoveryFile::new(folder.path());
    let (end, ended) = channel();
    let is_stuck = |pid| slow::is_stuck(&file, pid, Duration::ZERO, &ended);
    assert!(is_stuck(7), "the library did not write a marker");
    for (stage, expected) in [
        (Stage::Loading, true),
        (Stage::Starting, true),
        (Stage::Healthy, false),
    ] {
        file.change(|state| {
            state.begin(7, "boot");
            state.set_stage(stage);
        })
        .unwrap();
        assert_eq!(is_stuck(7), expected, "{stage:?}");
    }
    assert!(is_stuck(8), "the marker is about another client");
    drop(end);
    assert!(
        !slow::is_stuck(&file, 8, Duration::MAX, &ended),
        "it has ended"
    );
}
