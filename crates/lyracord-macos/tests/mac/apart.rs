//! What the copy, its helpers and the programs that it opens can do to a regular Discord: nothing. A folder of the test
//! takes the place of the user's home, and a stand-in has invented names there.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use lyracord_guard::apart::{HELPER, WEB};
use lyracord_guard::{BACKGROUND, QA_HOME, QA_REFUSE, REFUSED, TASK};
use lyracord_macos::Copy;

use crate::Place;
use crate::support::{REGISTER, STAND_IN, built, succeed};

/// Where the regular client keeps something, for a client with the names of the stand-in.
const REGULAR: [&str; 32] = [
    "Application Support/standin-regular/file",
    "Application Support/Standin-regular/file",
    "Application Support/standin-regularcanary/file",
    "Application Support/dev.lyracord.test.regular/file",
    "Application Support/libstandin/file",
    "Application Support/dev.lyracord.teststore.storage.integrated/file",
    "Application Support/CrashReporter/Standin-regular_0.plist",
    "Application Scripts/group.dev.lyracord.test.regular.share/file",
    "Application Scripts/TESTTEAM.dev.lyracord.test/file",
    "Caches/dev.lyracord.test.regular/file",
    "Caches/dev.lyracord.test.regular.ShipIt/file",
    "Caches/libstandin/file",
    "HTTPStorages/dev.lyracord.test.regular.binarycookies",
    "HTTPStorages/dev.lyracord.teststore.a/file",
    "Cookies/dev.lyracord.test.regular.binarycookies",
    "Saved Application State/dev.lyracord.test.regular.savedState/file",
    "LaunchAgents/dev.lyracord.test.regular.plist",
    "LaunchAgents/dev.lyracord.teststore.launcher.a.plist",
    "Logs/standin-regular/file",
    "Logs/DiagnosticReports/Standin-regular-2027.ips",
    "WebKit/dev.lyracord.test.regular/file",
    "Preferences/dev.lyracord.test.regular.plist",
    "Preferences/dev.lyracord.teststore.a.plist",
    "Preferences/ByHost/dev.lyracord.test.regular.0.plist",
    "Preferences/ByHost/dev.lyracord.teststore.a.ShipIt.0.plist",
    "Containers/dev.lyracord.test.regular.share/file",
    "Group Containers/TESTTEAM.dev.lyracord.test/file",
    "Group Containers/group.dev.lyracord.test.regular.share/file",
    "Application Support/libstandin-dev/file",
    "Application Support/Standin-regularPTB/file",
    "Application%20Support/standin-regular/file",
    "Sounds/standin-regular-message1-0.m4a",
];

/// Of other programs, and the user's own.
const OTHERS: [&str; 5] = [
    "Library/Application Support/other/file",
    "Library/Caches/other/file",
    "Library/Logs/other/file",
    "Documents/file",
    "Downloads/file",
];

fn fill(place: &Place) {
    let library = place.home().join("Library");
    let regular = REGULAR.iter().map(|file| library.join(file));
    let others = OTHERS.iter().map(|file| place.home().join(file));
    for file in regular.chain(others) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "").unwrap();
    }
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// A program of the copy beside its client, such as the one for voice.
fn helper(copy: &Copy) -> PathBuf {
    copy.app
        .join("Contents/Helpers/Standin Probe.app/Contents/MacOS/Standin Probe")
}

fn web_helper(copy: &Copy) -> PathBuf {
    copy.app
        .join("Contents/Frameworks/Standin Web.app/Contents/MacOS/Standin Web")
}

/// The same steps, done by the client and by a helper of it.
fn by_both<'a>(copy: &Copy, steps: &[&'a str]) -> [Vec<String>; 2] {
    let own = |step: &&'a str| (*step).to_owned();
    let client = steps.iter().map(own).collect();
    let helper = [
        vec!["start".to_owned(), text(&helper(copy)).to_owned()],
        steps.iter().map(own).collect(),
        vec!["end".to_owned()],
    ];
    [client, helper.concat()]
}

fn run(place: &Place, copy: &Copy, steps: &[String]) -> Vec<String> {
    let steps: Vec<_> = steps.iter().map(String::as_str).collect();
    place.lines(copy, &steps)
}

/// The same program, started by nobody of the copy.
fn outside(steps: &[&str]) -> Vec<String> {
    let said = succeed(Command::new(built().program("probe")).args(steps));
    said.lines().map(str::to_owned).collect()
}

#[test]
fn the_files_of_the_regular_client_are_out_of_reach() {
    let place = Place::new();
    fill(&place);
    let copy = place.ready("1").unwrap();
    let library = place.home().join("Library");
    for file in REGULAR {
        let file = library.join(file);
        let new = file.with_file_name("dev.lyracord.test.regular.new");
        let steps = [
            "look",
            text(&file),
            "pass",
            text(&file),
            "read",
            text(&file),
            "write",
            text(&file),
            "create",
            text(&new),
        ];
        for steps in by_both(&copy, &steps) {
            let said = run(&place, &copy, &steps);
            assert_eq!(
                said,
                [
                    "look refused",
                    "pass refused",
                    "read refused",
                    "write refused",
                    "create refused"
                ],
                "{}",
                file.display()
            );
        }
        assert_eq!(
            outside(&steps),
            ["look ok", "pass ok", "read ok", "write ok", "create ok"]
        );
        // On this disk the next name can mean the same folder.
        fs::remove_file(new).unwrap();
    }
    // Under another name, it is still the same folder.
    let link = place.home().join("link");
    std::os::unix::fs::symlink(library.join("Application Support/standin-regular"), &link).unwrap();
    assert_eq!(
        place.lines(&copy, &["read", text(&link.join("file"))]),
        ["read refused"]
    );
}

/// The system's folders cannot be replaced by others, so these are invented names in the real ones.
#[test]
fn what_the_system_keeps_for_the_regular_client_is_out_of_reach() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    let regular = STAND_IN.identifier;
    for folder in ["DARWIN_USER_CACHE_DIR", "DARWIN_USER_TEMP_DIR"] {
        let folder = PathBuf::from(succeed(Command::new("/usr/bin/getconf").arg(folder)).trim());
        for (name, answer) in [
            (format!("{regular}.apart"), "refused"),
            (format!("com.apple.WebKit.GPU+{regular}.apart"), "refused"),
            ("dev.lyracord.test.other.apart".to_owned(), "ok"),
        ] {
            // Removed again in any case.
            let folder = tempfile::Builder::new()
                .prefix(&name)
                .tempdir_in(&folder)
                .unwrap();
            let file = folder.path().join("file");
            fs::write(&file, "").unwrap();
            let steps = ["read", text(&file), "write", text(&file)];
            for steps in by_both(&copy, &steps) {
                let expected = [format!("read {answer}"), format!("write {answer}")];
                assert_eq!(run(&place, &copy, &steps), expected, "{}", file.display());
            }
        }
    }
}

/// The client names its sign-in store and its folders the same everywhere, but looks for them in `HOME`, where the
/// guard answers with the copy's own. By default that is in the same library.
#[test]
fn the_copys_own_folders_of_the_same_names_stay_open() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    let own = place
        .home()
        .join("Library/Application Support/Lyracord/home/Library");
    for folder in [
        "Application Support/dev.lyracord.teststore.storage.integrated",
        "Application Support/libstandin",
        "Caches/libstandin",
        "Application Support/standin-regular",
        "LaunchAgents",
    ] {
        let folder = own.join(folder);
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("dev.lyracord.teststore.file");
        let steps = [
            "create",
            text(&file),
            "read",
            text(&file),
            "write",
            text(&file),
        ];
        for steps in by_both(&copy, &steps) {
            let said = run(&place, &copy, &steps);
            assert_eq!(
                said,
                ["create ok", "read ok", "write ok"],
                "{}",
                file.display()
            );
            fs::remove_file(&file).unwrap();
        }
    }
}

/// Whoever asks the copy's program for a web helper gets one only with the switch of a helper that sets up a sandbox of
/// its own.
#[test]
fn the_way_out_needs_the_switch_of_the_web_framework() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    let helper = web_helper(&copy);
    let ask = |helper: &Path, switch: &[&str]| {
        let mut command = Command::new(&copy.program);
        command.arg("sandboxed").args(switch);
        command
            .env(TASK, WEB)
            .env(HELPER, helper)
            .env(BACKGROUND, "1");
        command.stdin(Stdio::null()).output().unwrap()
    };
    // Its rules come from the standard input, which has none.
    let output = ask(&helper, &["--seatbelt-client=0"]);
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(said.starts_with("web helper sandboxed 0"), "{said}");
    for switch in [&[][..], &["--seatbelt-client"], &["seatbelt-client=0"]] {
        let output = ask(&helper, switch);
        assert_eq!(output.status.code(), Some(REFUSED), "{switch:?}");
        assert!(output.stdout.is_empty(), "{switch:?}");
    }
}

#[test]
fn everything_else_of_the_user_stays_open() {
    let place = Place::new();
    fill(&place);
    let copy = place.ready("1").unwrap();
    for (number, file) in OTHERS.into_iter().enumerate() {
        let file = place.home().join(file);
        let new = file.with_file_name(format!("new{number}"));
        let steps = [
            "read",
            text(&file),
            "write",
            text(&file),
            "create",
            text(&new),
        ];
        for steps in by_both(&copy, &steps) {
            assert_eq!(
                run(&place, &copy, &steps),
                ["read ok", "write ok", "create ok"],
                "{}",
                file.display()
            );
            fs::remove_file(&new).unwrap();
        }
    }
    // What the file chooser, the camera, the clipboard and links need is the same as without a sandbox.
    let original = place
        .folder
        .path()
        .join("1/Standin.app/Contents/MacOS/Standin");
    let free = succeed_with(&original, &["frameworks"]);
    assert_eq!(place.lines(&copy, &["frameworks"]), [free.trim()]);
}

/// The stand-in client always ends with this code.
fn succeed_with(program: &Path, steps: &[&str]) -> String {
    let output = Command::new(program).args(steps).output().unwrap();
    assert_eq!(output.status.code(), Some(7));
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn applications_and_other_programs_are_left_alone() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    let mut outsider = Command::new("/bin/sleep")
        .arg("600")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let pid = outsider.id().to_string();
    // Only asks, so nothing would be left there.
    let steps = ["writable", "/Applications", "signal", &pid];
    for steps in by_both(&copy, &steps) {
        assert_eq!(
            run(&place, &copy, &steps),
            ["writable refused", "signal refused"]
        );
    }
    assert!(outsider.try_wait().unwrap().is_none());
    assert_eq!(
        outside(&["writable", "/Applications", "signal", &pid]),
        ["writable ok", "signal ok"]
    );
    outsider.wait().unwrap();
}

/// Settings go through a service of the system, so these are invented ones in the user's real settings.
#[test]
fn only_the_settings_of_the_copy_can_be_written() {
    const OWN: &str = "dev.lyracord.phoenix.test-probe";
    const OTHER: &str = "dev.lyracord.test.other";
    let regular = format!("{}.probe", STAND_IN.identifier);
    struct Forget<'a>([&'a str; 3]);
    impl Drop for Forget<'_> {
        fn drop(&mut self) {
            for domain in self.0 {
                let _ = Command::new("/usr/bin/defaults")
                    .args(["delete", domain])
                    .output();
                let settings = std::env::home_dir().unwrap().join("Library/Preferences");
                let _ = fs::remove_file(settings.join(format!("{domain}.plist")));
            }
        }
    }
    let _forget = Forget([OWN, OTHER, &regular]);
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    assert_eq!(
        outside(&["setting", &regular, "setting-of", &regular]),
        ["setting ok", "setting-of ok"]
    );
    // With the user's own home: the service obeys only when the rules refuse the setting and its file.
    let run = |steps: &[String]| {
        let steps: Vec<_> = steps.iter().map(String::as_str).collect();
        succeed_with(&copy.program, &steps)
    };
    let steps = [
        "setting",
        OWN,
        "setting-of",
        OWN,
        "setting",
        OTHER,
        "setting",
        &regular,
    ];
    let expected = "setting ok\nsetting-of ok\nsetting refused\nsetting refused\n";
    for steps in by_both(&copy, &steps) {
        assert_eq!(run(&steps), expected);
    }
    for steps in by_both(&copy, &["setting-of", &regular]) {
        assert_eq!(run(&steps), "setting-of nothing\n");
    }
    assert_eq!(outside(&["setting-of", OTHER]), ["setting-of nothing"]);
}

/// The guard answers for the client. A helper has no guard, and macOS itself lets any program write over the record.
#[test]
fn no_helper_reaches_the_keychain() {
    let place = Place::new();
    let before = place.regular("show");
    let copy = place.ready("1").unwrap();
    let keychain = place.keychain();
    let steps: Vec<_> = ["read", "update", "delete"]
        .iter()
        .flat_map(|action| ["keychain", text(&keychain), action])
        .collect();
    let helper = helper(&copy);
    let said = place.lines(
        &copy,
        &[&["start", text(&helper)], &steps[..], &["end"]].concat(),
    );
    assert_eq!(
        said,
        [
            "keychain-read -25300",
            "keychain-update -25300",
            "keychain-delete -25300"
        ]
    );
    assert_eq!(place.regular("show"), before);
    let free = outside(&steps);
    assert_eq!(free[1], "keychain-update 0", "why this is needed: {free:?}");
}

/// Has to be able to start, and to write to the standard output. Like the ones of Chromium, it allows nothing else.
const OWN_PROFILE: &str = "(version 1)(deny default)(allow file-read-metadata)(allow sysctl-read)(allow signal (target self))";

#[test]
fn a_web_helper_gets_its_own_sandbox_and_every_other_one_ours() {
    let place = Place::new();
    fill(&place);
    let copy = place.ready("1").unwrap();
    let file = place.home().join("Library").join(REGULAR[0]);
    let profile = place.folder.path().join("profile");
    fs::write(&profile, OWN_PROFILE).unwrap();
    let steps = ["sandboxed", "read", text(&file)];
    let web = |program: &Path| {
        place.lines(
            &copy,
            &[
                &["web", text(program), text(&profile)],
                &steps[..],
                &["end"],
            ]
            .concat(),
        )
    };
    assert_eq!(
        web(&web_helper(&copy)),
        [
            "web helper sandboxed 0",
            "own sandbox 0",
            "sandboxed 1",
            "read refused"
        ]
    );
    // Without the switch it sets up none, and with it only the web framework's helpers are let out.
    let without = place.lines(
        &copy,
        &[&["start", text(&web_helper(&copy))], &steps[..], &["end"]].concat(),
    );
    assert_eq!(without, ["sandboxed 1", "read refused"]);
    for other in [helper(&copy), built().program("probe")] {
        let said = web(&other);
        assert!(
            !said.contains(&"web helper sandboxed 0".to_owned()),
            "{}: {said:?}",
            other.display()
        );
        assert!(
            !said.contains(&"read ok".to_owned()),
            "{}: {said:?}",
            other.display()
        );
    }
}

/// A browser, or a regular Discord that a link opens.
#[test]
fn a_program_that_the_client_opens_is_free() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    let app = place.folder.path().join("Opened.app");
    fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    fs::copy(built().program("probe"), app.join("Contents/MacOS/Opened")).unwrap();
    let info = "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>dev.lyracord.test.opened</string>\
                <key>CFBundleExecutable</key><string>Opened</string><key>CFBundlePackageType</key><string>APPL</string>\
                <key>LSBackgroundOnly</key><true/></dict></plist>";
    fs::write(app.join("Contents/Info.plist"), info).unwrap();
    succeed(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-"])
            .arg(&app),
    );
    let mark = app.with_extension("app.opened");
    // By the system itself, and with its program for that, as the client does it for its launcher.
    let program = ["start", "/usr/bin/open", "-g", "-n", text(&app), "end"];
    for way in [&["open-app", text(&app)][..], &program] {
        let output = place.run(&copy, way);
        let started = Instant::now();
        while fs::read_to_string(&mark).map_or(true, |text| text.is_empty()) {
            // It is opened, but need not have written yet.
            assert!(started.elapsed() < Duration::from_secs(20), "{output:?}");
            std::thread::yield_now();
        }
        assert_eq!(fs::read_to_string(&mark).unwrap(), "sandboxed 0");
        fs::remove_file(&mark).unwrap();
    }
    succeed(Command::new(REGISTER).arg("-u").arg(&app));
}

#[test]
fn without_the_sandbox_there_is_no_client() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    for task in [None, Some("check"), Some("give")] {
        let mut command = Command::new(&copy.program);
        command
            .arg("sandboxed")
            .env(QA_REFUSE, "files")
            .env(QA_HOME, place.home())
            .env(BACKGROUND, "1");
        if let Some(task) = task {
            command.env(TASK, task);
        }
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(REFUSED), "{task:?}");
        assert!(output.stdout.is_empty(), "nothing of the client ran");
        let errors = String::from_utf8(output.stderr).unwrap();
        assert!(
            errors.contains("does not let it be kept away from the files of a regular Discord"),
            "{errors}"
        );
    }
}
