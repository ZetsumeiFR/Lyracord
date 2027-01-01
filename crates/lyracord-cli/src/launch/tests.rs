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

#[test]
fn a_regular_discord_is_found_wherever_it_keeps_its_data() {
    let folder = tempfile::tempdir().unwrap();
    let (home, config) = (folder.path().join("home"), folder.path().join("config"));
    let plain = |name: &str| (name == "HOME").then(|| home.clone().into_os_string());
    let moved = |name: &str| match name {
        "XDG_CONFIG_HOME" => Some(config.clone().into_os_string()),
        // Relative ones do not count.
        "XDG_DATA_HOME" => Some("data".into()),
        name => plain(name),
    };
    assert_eq!(regular::profile(plain), None);
    assert_eq!(regular::profile(|_| None), None);
    for name in [
        ".config/discord",
        ".config/discordcanary",
        ".config/discord-phoenix",
        ".local/share/discord-phoenix",
        ".var/app/com.discordapp.Discord",
        "snap/discord",
    ] {
        let profile = home.join(name);
        fs::create_dir_all(&profile).unwrap();
        assert_eq!(regular::profile(plain), Some(profile.clone()));
        let is_config = name.starts_with(".config");
        assert_eq!(regular::profile(moved).is_none(), is_config, "{name}");
        fs::remove_dir(profile).unwrap();
    }
    fs::create_dir_all(config.join("discord")).unwrap();
    assert_eq!(regular::profile(moved), Some(config.join("discord")));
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
