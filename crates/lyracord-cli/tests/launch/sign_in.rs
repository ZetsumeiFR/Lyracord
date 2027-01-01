//! The sign-in of Lyracord's own: the client at a bus of its own, and the programs it opens at the user's.

use std::fs;
use std::io::Write;
use std::ops::ControlFlow;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};

use crate::Installation;
use crate::keyring::{self, Bus, REGULAR, write_regular};
use crate::support::Client;

const OWN: &str = "lyracord.libdiscord.storage.integrated";

impl Installation {
    fn on(&self, bus: &Bus, arguments: &[&str]) -> Command {
        let mut command = self.command(arguments);
        command.env("DBUS_SESSION_BUS_ADDRESS", bus.address());
        command
    }

    /// The sockets of proxies that exist.
    fn sockets(&self) -> Vec<PathBuf> {
        let Ok(folder) = fs::read_dir(self.home.path("runtime/lyracord")) else {
            return Vec::new();
        };
        let paths = folder.map(|entry| entry.unwrap().path());
        let is_socket = |path: &PathBuf| {
            path.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("bus-")
        };
        paths.filter(is_socket).collect()
    }

    fn add_regular_discord(&self) {
        fs::create_dir_all(self.home.path("user/.config/discord")).unwrap();
    }

    /// No proxy can have its socket there then.
    fn open_the_folder_to_others(&self) {
        self.add_open_folder("runtime/lyracord");
    }

    fn add_open_folder(&self, name: &str) -> PathBuf {
        let folder = self.home.path(name);
        fs::create_dir(&folder).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        folder
    }

    /// Programs that open links, as the system has them. Each says at which bus it is and ends with 3.
    fn add_openers(&self, names: &[&str]) -> String {
        let folder = self.home.path("system");
        fs::create_dir(&folder).unwrap();
        for name in names {
            let path = folder.join(name);
            let script = "#!/bin/sh\necho $(basename $0) $* bus=[${DBUS_SESSION_BUS_ADDRESS-unset}] \
                          path=[$PATH] own=[${LYRACORD_BUS-unset}]\nexit 3\n";
            fs::write(&path, script).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        format!("{}:/usr/bin:/bin", folder.display())
    }
}

/// Lets a program with the libraries of the desktop store or look up a sign-in at an address.
fn secret_tool(bus: &Bus, address: &str, arguments: &[&str], secret: &str) -> Option<String> {
    let mut tool = bus
        .command("secret-tool")
        .env("DBUS_SESSION_BUS_ADDRESS", address)
        .args(arguments)
        .args(["service", REGULAR, "username", "1:token"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    tool.stdin
        .take()
        .unwrap()
        .write_all(secret.as_bytes())
        .unwrap();
    let output = tool.wait_with_output().unwrap();
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).unwrap())
}

fn sign_in(bus: &Bus, address: &str, secret: &str) {
    secret_tool(bus, address, &["store", "--label=Discord"], secret).unwrap();
}

#[test]
fn every_start_keeps_a_sign_in_of_its_own() {
    let bus = Bus::with_keyring();
    let regular = write_regular(&bus);
    for (number, arguments) in [&[][..], &["--vanilla"], &["--recovery"], &["--normal"], &[]]
        .into_iter()
        .enumerate()
    {
        let installed = Installation::new();
        installed.add_regular_discord();
        // The last one has no library that could be used.
        if number == 4 {
            fs::remove_file(installed.home.path("lib/liblyracord.so")).unwrap();
        }
        let mut client = Client::start(installed.on(&bus, arguments));
        let address = client.learn("bus", "bus");
        assert_ne!(address, bus.address(), "{arguments:?}");
        let secret = format!("copy {number}");
        sign_in(&bus, &address, &secret);
        let found = secret_tool(&bus, &address, &["lookup"], "");
        assert_eq!(found.as_deref(), Some(&*secret), "{arguments:?}");
        assert_eq!(installed.sockets().len(), 1);
        assert_eq!(
            client.end("exit 7").code(),
            Some(7),
            "the client's own code"
        );
        assert_eq!(installed.sockets(), Vec::<PathBuf>::new());
        let (_, errors) = client.output();
        assert!(!errors.contains("regular Discord has its data"), "{errors}");
    }
    let mut direct = bus.client();
    assert_eq!(direct.records(REGULAR), regular);
    assert_eq!(direct.records(OWN).len(), 1);
}

#[test]
fn a_client_that_restarts_itself_stays_signed_in() {
    let bus = Bus::with_keyring();
    for way in ["helper", "in-place"] {
        for mode in [&[][..], &["--vanilla"]] {
            let installed = Installation::new();
            let mut client = Client::start(installed.on(&bus, mode));
            let before = client.learn("bus", "bus");
            sign_in(&bus, &before, "kept");
            client.say(&format!("restart {way}"));
            client.wait_for("main");
            assert_eq!(client.learn("bus", "bus"), before, "{way}");
            let found = secret_tool(&bus, &before, &["lookup"], "");
            assert_eq!(found.as_deref(), Some("kept"), "{way} {mode:?}");
            assert!(client.end("exit 0").success());
            assert_eq!(installed.sockets(), Vec::<PathBuf>::new());
        }
    }
}

#[test]
fn a_start_that_is_handed_over_is_protected_too() {
    let bus = Bus::with_keyring();
    let installed = Installation::new();
    installed.add_regular_discord();
    let mut first = Client::start(installed.on(&bus, &[]));
    first.wait_for("main");
    let before = first.learn("bus", "bus");
    crate::several::started_long_ago(&installed);
    let mut second = Client::start(installed.on(&bus, &["discord://-/channels/1"]));
    let address = second.learn("bus", "bus");
    assert!(address != bus.address() && address != before, "{address}");
    assert!(second.end("exit 0").success());
    sign_in(&bus, &before, "still there");
}

/// What a client gets that must not reach any keyring and has no proxy either.
const NO_BUS: &str = "unix:path=/dev/null/bus";

/// The desktops of KWallet and KeePassXC, without the name that only gnome-keyring has. The keyring tells of every
/// question that it gets.
fn another_keyring() -> (Bus, Receiver<String>) {
    let bus = Bus::start();
    let (report, questions) = channel();
    keyring::serve_other_keyring(&bus, move |service, call| {
        // The test may have ended.
        drop(report.send(format!("{call:?}")));
        keyring::answer(service, call, &());
        ControlFlow::Continue(())
    });
    (bus, questions)
}

/// The table in `src/launch/sign_in.rs`, line by line.
#[test]
fn no_start_reaches_a_keyring_that_is_not_proven() {
    enum Desktop {
        Gnome,
        NoKeyring,
        Another,
        NoBus,
    }
    use Desktop::*;
    for (desktop, is_proxied, beside, reason) in [
        (Gnome, true, true, ""),
        (NoKeyring, true, true, ""),
        (Another, true, false, "only proven with gnome-keyring"),
        (NoBus, false, false, "the session bus cannot be reached"),
    ] {
        let (bus, questions) = match desktop {
            Gnome => (Bus::with_keyring(), None),
            Another => {
                let (bus, questions) = another_keyring();
                (bus, Some(questions))
            }
            NoKeyring | NoBus => (Bus::start(), None),
        };
        let installed = Installation::new();
        let command = |arguments: &[&str]| {
            let mut command = installed.on(&bus, arguments);
            if matches!(desktop, NoBus) {
                command.env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus");
            }
            command
        };
        for arguments in [&[][..], &["--vanilla"]] {
            let mut client = Client::start(command(arguments));
            let address = client.learn("bus", "bus");
            if is_proxied {
                assert!(address.contains("/lyracord/bus-"), "{address} {reason}");
                let mut connection = keyring::Client::connect(&address);
                if matches!(desktop, Gnome) {
                    connection.session();
                }
                let found = connection.search(&keyring::attributes(REGULAR, "1:token"));
                assert_eq!(found.is_ok(), matches!(desktop, Gnome), "{reason}");
            } else {
                assert_eq!(address, NO_BUS);
            }
            assert!(client.end("exit 0").success());
        }
        installed.add_regular_discord();
        for arguments in [&[][..], &["--vanilla"], &["--recovery"]] {
            let mut client = Client::start(command(arguments));
            if beside {
                assert!(client.learn("bus", "bus").contains("/lyracord/bus-"));
                assert!(client.end("exit 0").success());
            } else {
                refused(client, reason);
            }
        }
        let asked: Vec<_> = questions.iter().flat_map(Receiver::try_iter).collect();
        assert_eq!(asked, Vec::<String>::new());
    }
}

/// A client that starts all the same is an error at once, and nothing waits for its end.
fn refused(mut client: Client, reason: &str) {
    assert!(!client.try_wait_for("main"), "it was started");
    assert_eq!(client.wait().code(), Some(125));
    let (lines, errors) = client.output();
    assert_eq!(lines, Vec::<String>::new(), "nothing was started");
    assert!(
        errors.contains("a regular Discord has its data in"),
        "{errors}"
    );
    assert!(errors.contains(reason), "{errors}");
}

/// The variables of a terminal need not be those of the desktop on which the regular Discord was started.
#[test]
fn a_regular_discord_is_noticed_wherever_it_is() {
    let (bus, _questions) = another_keyring();
    for (folder, variable, value) in [
        ("user/.config/discord", "XDG_CONFIG_HOME", "other"),
        (
            "user/.local/share/discord-phoenix",
            "XDG_DATA_HOME",
            "other",
        ),
        ("chosen", "LIBDISCORD_DATA_DIR", "chosen"),
        ("config/discordcanary", "XDG_CONFIG_HOME", "config"),
    ] {
        let installed = Installation::new();
        fs::create_dir_all(installed.home.path(folder)).unwrap();
        let mut command = installed.on(&bus, &[]);
        command.env(variable, installed.home.path(value));
        refused(Client::start(command), "only proven with gnome-keyring");
    }
    let installed = Installation::new();
    let config = installed.home.path("user/.config");
    fs::create_dir(&config).unwrap();
    fs::set_permissions(&config, fs::Permissions::from_mode(0o000)).unwrap();
    let client = Client::start(installed.on(&bus, &[]));
    refused(client, "only proven with gnome-keyring");
    fs::set_permissions(&config, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn a_client_without_a_proxy_gets_no_bus() {
    let bus = Bus::with_keyring();
    let installed = Installation::new();
    installed.open_the_folder_to_others();
    let mut client = Client::start(installed.on(&bus, &[]));
    assert_eq!(client.learn("bus", "bus"), NO_BUS);
    let seen = client.learn("sessions spawn", "bus=");
    assert!(seen.starts_with(&format!("[{}]", bus.address())), "{seen}");
    assert!(client.end("exit 0").success());
    assert!(client.output().1.contains("is not a private folder"));
}

#[test]
fn programs_that_the_client_starts_are_at_the_bus_of_the_user() {
    let bus = Bus::with_keyring();
    let installed = Installation::new();
    let mut client = Client::start(installed.on(&bus, &[]));
    let own = client.learn("bus", "bus");
    let path = std::env::var("PATH").unwrap();
    for way in [
        "spawn",
        "spawn-changed",
        "fork",
        "fork-changed",
        "posix-spawn",
    ] {
        let seen = client.learn(&format!("sessions {way}"), "bus=");
        let expected = format!("[{}] path=[{path}] own=[unset] errors=[]", bus.address());
        assert_eq!(seen, expected, "{way}");
        assert_eq!(client.learn("bus", "bus"), own, "the client keeps its own");
    }
    client.ask("children missing", "missing");
    assert_eq!(client.learn("bus", "bus"), own);
}

/// Without the library, what opens links still finds the bus that outlives the client.
#[test]
fn openers_are_at_the_bus_of_the_user_with_and_without_lyracord() {
    let bus = Bus::with_keyring();
    for arguments in [&[][..], &["--vanilla"], &["--recovery"]] {
        let installed = Installation::new();
        let path = installed.add_openers(&["xdg-open", "gio", "kde-open6"]);
        let mut command = installed.on(&bus, arguments);
        command.env("PATH", &path);
        let mut client = Client::start(command);
        for (opener, name) in [
            ("xdg-open https://a.b", "xdg-open https://a.b"),
            ("gio open x", "gio open x"),
            ("kde-open6", "kde-open6"),
        ] {
            let seen = client.learn(&format!("open {opener}"), "opened");
            let expected = format!(
                "Some(3) {name} bus=[{}] path=[{path}] own=[unset]",
                bus.address()
            );
            assert_eq!(seen, expected, "{arguments:?}");
        }
        // What the system does not have is missing for the client as well, so it tries the next one.
        client.ask("open gnome-open x", "not opened: NotFound");
        assert!(client.end("exit 0").success());
    }
}

/// With and without a proxy and the library, for the first client, one that it starts itself, and a start that is
/// handed over.
#[test]
fn an_opened_browser_is_at_the_bus_of_the_user_in_every_start() {
    enum Proxy {
        Works,
        NoPrivateFolder,
        PathTooLong,
        NoBus,
    }
    use Proxy::*;
    let bus = Bus::with_keyring();
    for proxy in [Works, NoPrivateFolder, PathTooLong, NoBus] {
        for (arguments, has_library) in [
            (&[][..], true),
            (&["--normal"], true),
            (&["--vanilla"], true),
            (&["--recovery"], true),
            (&[], false),
        ] {
            let installed = Installation::new();
            let path = installed.add_openers(&["xdg-open"]);
            if !has_library {
                fs::remove_file(installed.home.path("lib/liblyracord.so")).unwrap();
            }
            let users_bus = match proxy {
                NoBus => "unix:path=/nonexistent/bus".to_owned(),
                _ => bus.address(),
            };
            let long = installed.home.path(&"long".repeat(25));
            match proxy {
                NoPrivateFolder => installed.open_the_folder_to_others(),
                PathTooLong => fs::create_dir(&long).unwrap(),
                Works | NoBus => {}
            }
            let start = |arguments: &[&str]| {
                let mut command = installed.on(&bus, arguments);
                command
                    .env("DBUS_SESSION_BUS_ADDRESS", &users_bus)
                    .env("PATH", &path);
                if matches!(proxy, PathTooLong) {
                    command.env("XDG_RUNTIME_DIR", &long);
                }
                Client::start(command)
            };
            let check = |client: &mut Client, which: &str| {
                let own = client.learn("bus", "bus");
                let is_proxied = own.contains("/lyracord/bus-");
                assert_eq!(is_proxied, matches!(proxy, Works), "{own}");
                assert!(is_proxied || own == NO_BUS, "{own}");
                let seen = client.learn("open xdg-open https://a.b", "opened");
                let expected = format!(
                    "Some(3) xdg-open https://a.b bus=[{users_bus}] path=[{path}] own=[unset]"
                );
                assert_eq!(seen, expected, "{arguments:?} {has_library} {which}");
            };
            let mut client = start(arguments);
            client.wait_for("main");
            check(&mut client, "first");
            if arguments.is_empty() {
                crate::several::started_long_ago(&installed);
                let mut second = start(&["discord://-/channels/1"]);
                check(&mut second, "handed over");
                assert!(second.end("exit 0").success());
            }
            client.say("restart helper");
            client.wait_for("main");
            check(&mut client, "restarted");
            assert!(client.end("exit 0").success());
        }
    }
}

/// Whoever can change the folder with the links decides what the client starts.
#[test]
fn links_are_only_made_where_nobody_else_can_change_them() {
    let bus = Bus::with_keyring();
    let installed = Installation::new();
    let path = installed.add_openers(&["xdg-open"]);
    let open = |temporary: &str| {
        let mut command = installed.on(&bus, &["--vanilla"]);
        command
            .env("PATH", &path)
            .env("TMPDIR", installed.home.path(temporary));
        let mut client = Client::start(command);
        let seen = client.learn("open xdg-open", "opened");
        assert!(client.end("exit 0").success());
        (seen, client.output().1)
    };
    let expected = format!(
        "Some(3) xdg-open bus=[{}] path=[{path}] own=[unset]",
        bus.address()
    );
    let has_links = |name: &str| fs::symlink_metadata(installed.home.path(name)).is_ok();

    installed.open_the_folder_to_others();
    let foreign = installed.add_open_folder("run").join("lyracord-openers");
    fs::create_dir(&foreign).unwrap();
    symlink("/bin/false", foreign.join("xdg-open")).unwrap();
    assert_eq!(open("temporary").0, expected);
    assert!(has_links("run.1/lyracord-openers/xdg-open"));

    // A link to a private folder is none: its owner can let it lead elsewhere.
    fs::remove_dir_all(installed.home.path("run.1")).unwrap();
    symlink(installed.home.path("user"), installed.home.path("run.1")).unwrap();
    for number in 2..10 {
        installed.add_open_folder(&format!("run.{number}"));
    }
    assert_eq!(open("temporary").0, expected);
    let uid = rustix::process::getuid().as_raw();
    assert!(has_links(&format!(
        "temporary/lyracord-{uid}/lyracord-openers/xdg-open"
    )));

    // Nowhere. The client is still kept from the keyring, and the user learns what is missing.
    fs::write(installed.home.path("file"), "").unwrap();
    let (seen, errors) = open("file");
    assert!(seen.contains(&format!("bus=[{NO_BUS}]")), "{seen}");
    assert!(errors.contains("has no session bus"), "{errors}");
}

/// Links to Lyracord in the user's own `PATH`, and copies of it.
#[test]
fn a_link_never_opens_itself_for_ever() {
    let installed = Installation::new();
    let real = installed.add_openers(&["xdg-open"]);
    let lyracord = installed.home.path("bin/lyracord");
    let [linked, copied] = ["linked", "copied"].map(|name| installed.home.path(name));
    for folder in [&linked, &copied] {
        fs::create_dir(folder).unwrap();
    }
    symlink(&lyracord, linked.join("xdg-open")).unwrap();
    crate::support::copy_program(&lyracord, &copied.join("xdg-open"));
    let (linked, copied) = (linked.display(), copied.display());
    for (path, code) in [
        (format!("{linked}:{real}"), 3),
        (format!("{copied}:{real}"), 3),
        ("/usr/bin/nothing".to_owned(), 126),
        (format!("{linked}"), 126),
        (format!("{linked}:{copied}"), 126),
        (format!("{copied}:{linked}"), 126),
    ] {
        // It ends with 124 when the time is over.
        let output = Command::new("/usr/bin/timeout")
            .args(["20", "xdg-open", "x"])
            .env("PATH", format!("{linked}:{path}"))
            .output()
            .unwrap();
        let errors = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(code), "{path} {errors}");
    }
}

#[test]
fn a_bus_that_no_variable_names_is_found_and_stays_unnamed() {
    let bus = Bus::with_keyring();
    let installed = Installation::new();
    let path = installed.add_openers(&["xdg-open"]);
    symlink(bus.path(), installed.home.path("runtime/bus")).unwrap();
    for arguments in [&[][..], &["--vanilla"]] {
        let mut command = installed.on(&bus, arguments);
        command
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env("PATH", &path);
        let mut client = Client::start(command);
        assert!(client.learn("bus", "bus").contains("/lyracord/bus-"));
        let seen = client.learn("open xdg-open", "opened");
        assert!(
            seen.contains("bus=[unset]") && seen.contains("own=[unset]"),
            "{seen}"
        );
        assert!(client.end("exit 0").success());
    }
}

#[test]
fn the_user_is_told_once_why_discord_asks_for_the_sign_in() {
    let with_keyring = Bus::with_keyring();
    let without = Bus::start();
    let (another, _questions) = another_keyring();
    let moved = "Discord may ask you to sign in once more";
    let not_kept = "Discord cannot remember your sign-in here";
    let told = |installed: &Installation, bus: &Bus, arguments: &[&str]| {
        let mut client = Client::start(installed.on(bus, arguments));
        client.wait_for("main");
        assert!(client.end("exit 0").success());
        let errors = client.output().1;
        [moved, not_kept].map(|title| errors.contains(title))
    };
    let use_it = |installed: &Installation| {
        fs::write(installed.home.path("discord/settings.json"), "{}").unwrap();
    };
    let used = Installation::new();
    fs::create_dir(used.home.path("discord")).unwrap();
    use_it(&used);
    assert_eq!(told(&used, &with_keyring, &["--vanilla"]), [true, false]);
    assert_eq!(told(&used, &with_keyring, &[]), [false, false]);

    let new = Installation::new();
    let said = told(&new, &with_keyring, &[]);
    assert_eq!(said, [false, false], "there was no sign-in before");
    use_it(&new);
    assert_eq!(told(&new, &with_keyring, &[]), [false, false]);

    // Nothing may be said of a sign-in that is kept where none is, and the user learns why, also in a new client.
    for bus in [&without, &another] {
        let forgetful = Installation::new();
        assert_eq!(told(&forgetful, bus, &[]), [false, true]);
        use_it(&forgetful);
        assert_eq!(told(&forgetful, bus, &[]), [false, false]);
        // With a keyring later, one more sign-in is needed.
        assert_eq!(told(&forgetful, &with_keyring, &[]), [true, false]);
        assert_eq!(told(&forgetful, &with_keyring, &[]), [false, false]);
    }
}

/// Desktops find out by the process id which program a message comes from. They see the launcher, which is the
/// parent of the client and in the same control group.
#[test]
fn the_bus_sees_the_launcher_in_the_place_of_the_client() {
    let bus = Bus::with_keyring();
    let installed = Installation::new();
    let mut client = Client::start(installed.on(&bus, &["--vanilla"]));
    let address = client.learn("bus", "bus");
    let mut connection = keyring::Client::connect(&address);
    let own = connection.name.clone();
    let reply = connection.bus("GetConnectionUnixProcessID", &own).unwrap();
    assert_eq!(reply.body().deserialize::<u32>().unwrap(), client.pid());
    let children =
        fs::read_to_string(format!("/proc/{0}/task/{0}/children", client.pid())).unwrap();
    let group = |pid: &str| fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap();
    assert_eq!(group(children.trim()), group(&client.pid().to_string()));
}

/// From a program that the client started in a way that nothing stands in for.
#[test]
fn a_start_with_the_environment_of_another_client_goes_to_the_users_bus() {
    for has_proxy in [true, false] {
        let bus = Bus::with_keyring();
        let installed = Installation::new();
        if !has_proxy {
            installed.open_the_folder_to_others();
        }
        let mut command = installed.on(&bus, &["--vanilla"]);
        command
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/gone/bus-1-0")
            .env("LYRACORD_BUS", bus.address())
            .env("PATH", "/gone/lyracord-openers:/usr/bin:/bin");
        let mut client = Client::start(command);
        let address = client.learn("bus", "bus");
        let seen = client.learn("sessions spawn", "bus=");
        let own = format!("own=[{}]", bus.address());
        assert!(seen.contains(&own) && !seen.contains("/gone"), "{seen}");
        if has_proxy {
            sign_in(&bus, &address, "found");
        } else {
            assert_eq!(address, NO_BUS);
        }
        assert!(client.end("exit 0").success());
    }
}
