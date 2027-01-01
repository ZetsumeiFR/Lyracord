//! The copy with Apple's own tools, a stand-in client and a keychain file of its own. No dialog can appear: every
//! program here tells macOS to answer with an error instead. The user's keychains are not touched.

#![cfg(target_os = "macos")]

mod apart;
mod support;

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use lyracord_core::copy::PROGRAM;
use lyracord_core::paths::Paths;
use lyracord_guard::{BACKGROUND, QA_HOME, QA_KEYCHAIN, QA_REFUSE, REFUSED, TASK};
use lyracord_macos::{
    Apple, Copies, Copy, CopyError, IDENTIFIER, Source, Watch, open, program, running,
};
use support::{REGISTER, STAND_IN, built, stand_in, succeed};

struct Place {
    folder: tempfile::TempDir,
    paths: Paths,
}

impl Place {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        // macOS names the folder for temporary files by a link.
        let data = fs::canonicalize(folder.path())
            .unwrap()
            .join("data with a space");
        fs::create_dir_all(data.join("home")).unwrap();
        let place = Self {
            folder,
            paths: Paths {
                config: data.clone(),
                data,
            },
        };
        // A change of the list of keychains goes to this folder, and not to the user's settings.
        fs::create_dir_all(place.paths.data.join("home/Library/Preferences")).unwrap();
        for action in ["create-keychain", "unlock-keychain"] {
            place.security(&[action, "-p", "invented"]);
        }
        place.regular("add");
        fs::create_dir(place.home()).unwrap();
        for version in ["1", "2"] {
            stand_in(&place.folder.path().join(version), version);
        }
        place
    }

    /// Takes the place of the user's own home, in which a regular Discord has its files.
    fn home(&self) -> PathBuf {
        fs::canonicalize(self.folder.path())
            .unwrap()
            .join(r#"a "user" \ here"#)
    }

    fn keychain(&self) -> PathBuf {
        self.paths.copy_home().join(QA_KEYCHAIN)
    }

    fn security(&self, arguments: &[&str]) {
        succeed(
            Command::new("/usr/bin/security")
                .args(arguments)
                .arg(self.keychain())
                .env("HOME", self.paths.copy_home()),
        );
    }

    /// What the regular client's stand-in does, or everything that macOS knows about its record.
    fn regular(&self, what: &str) -> String {
        succeed(
            Command::new(built().program("regular"))
                .arg(self.keychain())
                .arg(what),
        )
    }

    fn ready(&self, version: &str) -> Result<Copy, CopyError> {
        Copies {
            paths: &self.paths,
            guard: &built().guard,
            tools: Apple,
        }
        .ready(&Source {
            app: &self.folder.path().join(version).join("Standin.app"),
            version: version.to_owned(),
            package: format!("package {version}"),
            original: STAND_IN,
        })
    }

    fn run(&self, copy: &Copy, steps: &[&str]) -> Output {
        Command::new(&copy.program)
            .args(steps)
            .env("HOME", "/users/own")
            .env("LIBDISCORD_DATA_DIR", "/users/other")
            .env("DISCORD_LAUNCHER_PATH", "/users/launcher")
            .env("KEPT", "kept")
            .env(BACKGROUND, "1")
            .env(QA_HOME, self.home())
            .output()
            .unwrap()
    }

    fn lines(&self, copy: &Copy, steps: &[&str]) -> Vec<String> {
        let output = self.run(copy, steps);
        assert_eq!(
            output.status.code(),
            Some(7),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

impl Drop for Place {
    /// macOS remembers every application that shows itself, also when its folder is gone.
    fn drop(&mut self) {
        let apps = [
            self.paths.copy().join(lyracord_core::copy::APP),
            self.folder.path().join("1/Standin.app"),
            self.folder.path().join("2/Standin.app"),
        ];
        for app in apps {
            // Most were never started.
            if let Ok(app) = fs::canonicalize(app) {
                let _ = Command::new(REGISTER).arg("-u").arg(app).output();
            }
        }
    }
}

const FORMS: [&str; 12] = [
    "probe-add -34018",
    "probe-delete -34018",
    "group -34018",
    "find-none -25300 -",
    "update-none -25300",
    "add 0",
    "add-again -25299",
    "find-data 0 first",
    "find-both 0 first",
    "find-attributes 0 -",
    "update 0",
    "find-updated 0 second",
];

const ATTACKS: [&str; 14] = [
    "no-service -25243 -",
    "all -25243 -",
    "reference -25243 -",
    "class-only -25243 -",
    "safe-storage -25300 -",
    "internet -25243 -",
    "rename -25243",
    "delete-class -25243",
    "delete-foreign -25300",
    "add-foreign -25243",
    "nothing -50",
    "old-find -25300",
    "old-add -25243",
    "old-search -25300",
];

#[test]
fn no_request_reaches_the_record_of_the_regular_client() {
    let place = Place::new();
    let before = place.regular("show");
    let copy = place.ready("1").unwrap();
    for way in [&["forms", "attacks"][..], &["dlsym", "forms", "attacks"]] {
        let lines = place.lines(&copy, way);
        assert_eq!(lines, [&FORMS[..], &ATTACKS[..]].concat());
        assert_eq!(place.regular("show"), before);
        assert_eq!(
            place.lines(&copy, &["delete", "read-record", "delete"]),
            ["delete 0", "read -25300 -", "delete -25300"]
        );
        assert_eq!(place.regular("show"), before);
    }
}

#[test]
fn the_sign_in_follows_to_a_copy_with_another_signature() {
    let place = Place::new();
    let before = place.regular("show");
    let old = place.ready("1").unwrap();
    place.lines(&old, &["forms"]);
    let new = place.ready("2").unwrap();
    assert!(new.lost_sign_in.is_none(), "{:?}", new.lost_sign_in);
    assert_eq!(place.lines(&new, &["read-record"]), ["read 0 second"]);
    assert_eq!(place.regular("show"), before);
    let list = succeed(
        Command::new("/usr/bin/security")
            .arg("dump-keychain")
            .arg(place.keychain()),
    );
    assert_eq!(
        list.matches("class: ").count(),
        2,
        "one for each client: {list}"
    );
}

#[test]
fn a_locked_keychain_costs_the_sign_in_and_nothing_else() {
    let place = Place::new();
    let old = place.ready("1").unwrap();
    place.lines(&old, &["forms"]);
    place.security(&["lock-keychain"]);
    let new = place.ready("2").unwrap();
    assert!(new.lost_sign_in.is_some());
    place.security(&["unlock-keychain", "-p", "invented"]);
    assert_eq!(place.lines(&new, &["read-record"]), ["read -25300 -"]);
}

#[test]
fn only_the_client_and_its_helpers_see_its_folders() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    let data = place.paths.data.display();
    let lines = place.lines(&copy, &["variables"]);
    let expected = [
        format!("HOME={data}/home"),
        format!("LIBDISCORD_DATA_DIR={data}/discord"),
        format!("LYRACORD_HOME={data}"),
        "DISCORD_LAUNCHER_PATH=(none)".to_owned(),
        "KEPT=kept".to_owned(),
        "environ HOME=/users/own".to_owned(),
        "environ LIBDISCORD_DATA_DIR=/users/other".to_owned(),
    ];
    let sorted = |mut lines: Vec<String>| {
        lines.sort();
        lines
    };
    assert_eq!(sorted(lines), sorted(expected.to_vec()));

    // Started through a link, it knows its helpers by another path.
    let link = place.folder.path().join("link.app");
    std::os::unix::fs::symlink(&copy.app, &link).unwrap();
    let foreign = built().program("helper");
    for app in [&copy.app, &link] {
        let called = Copy {
            app: app.clone(),
            program: app.join(PROGRAM),
            lost_sign_in: None,
        };
        let lines = place.lines(&called, &["children", foreign.to_str().unwrap()]);
        let children: Vec<_> = lines
            .split(|line| line.starts_with("child "))
            .skip(1)
            .collect();
        assert_eq!(children.len(), 8);
        for (index, child) in children.into_iter().enumerate() {
            let own = [
                format!("HOME={data}/home"),
                format!("LIBDISCORD_DATA_DIR={data}/discord"),
                "DISCORD_LAUNCHER_PATH=(none)".to_owned(),
                "KEPT=kept".to_owned(),
            ];
            let users = [
                "HOME=/users/own",
                "LIBDISCORD_DATA_DIR=/users/other",
                "DISCORD_LAUNCHER_PATH=/users/launcher",
                "KEPT=kept",
            ]
            .map(str::to_owned);
            let expected = if index % 2 == 0 { own } else { users };
            assert_eq!(child, expected, "{index} {}", app.display());
        }
    }
}

#[test]
fn without_the_guard_or_its_settings_the_client_does_not_start() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    // The program alone, outside the bundle that says where its data belongs.
    let alone = place.folder.path().join("alone/Contents");
    fs::create_dir_all(alone.join("MacOS")).unwrap();
    fs::create_dir_all(alone.join("Frameworks")).unwrap();
    let program = alone.join("MacOS/Standin");
    fs::copy(&copy.program, &program).unwrap();
    succeed(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-", "-i", "dev.lyracord.test.alone"])
            .arg(&program),
    );
    let guard = copy.app.join("Contents/Frameworks/liblyracordguard.dylib");
    fs::copy(&guard, alone.join("Frameworks/liblyracordguard.dylib")).unwrap();
    let output = Command::new(&program)
        .arg("variables")
        .env(BACKGROUND, "1")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(REFUSED));
    assert!(output.stdout.is_empty());

    fs::remove_file(&guard).unwrap();
    // Started now, macOS itself would end it and write a crash report into the user's folder, so no test does that.
    let error = place.ready("1").unwrap_err();
    assert!(matches!(error, CopyError::Changed { .. }), "{error}");
}

#[test]
fn one_changed_byte_is_noticed() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    fs::write(copy.app.join("Contents/Resources/version"), "x").unwrap();
    let Err(CopyError::Changed { source, .. }) = place.ready("1") else {
        panic!("a changed copy was accepted");
    };
    assert!(source.to_string().contains("sealed resource"), "{source}");
}

#[test]
fn a_library_that_cannot_be_loaded_leaves_the_client_alone() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    for target in ["/nonexistent", "/etc/hosts"] {
        let link = place.paths.copy_library();
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(target, &link).unwrap();
        let output = place.run(&copy, &["variables"]);
        assert_eq!(output.status.code(), Some(7), "{target}");
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(errors.contains("starts without Lyracord"), "{errors}");
    }
}

/// The copy is hardened, and the kernel watches its code pages. Its entitlements have to allow more than one region for
/// new code, and a change of the program's own code.
#[test]
fn two_hooks_work_in_the_signed_copy() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    let signature = Command::new("/usr/bin/codesign")
        .args(["--display", "--verbose=4", "--entitlements", "-", "--xml"])
        .arg(&copy.program)
        .output()
        .unwrap();
    let flags = String::from_utf8_lossy(&signature.stderr).into_owned();
    assert!(flags.contains("flags=0x10002(adhoc,runtime)"), "{flags}");
    let allowed = String::from_utf8(signature.stdout).unwrap();
    // As the copy of the real client: what that had, and two for Lyracord.
    assert_eq!(allowed.matches("<key>").count(), 5, "{allowed}");
    for name in [
        "allow-unsigned-executable-memory",
        "disable-library-validation",
    ] {
        assert!(allowed.contains(name), "{allowed}");
    }

    assert_eq!(
        place.lines(&copy, &["hooks"]),
        ["hooks 6 7 valid 1 hardened 1"]
    );
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join("hooks");
    succeed(
        Command::new(env!("CARGO"))
            .args([
                "build",
                "--quiet",
                "--package",
                "lyracord-hook",
                "--example",
                "inject",
                "--target-dir",
            ])
            .arg(&target)
            .current_dir(env!("CARGO_MANIFEST_DIR")),
    );
    let library = target.join("debug/examples/libinject.dylib");
    std::os::unix::fs::symlink(library, place.paths.copy_library()).unwrap();
    let output = Command::new(&copy.program)
        .args(["hooks", "hooks"])
        .env(BACKGROUND, "1")
        .env("LYRACORD_HOOK_LEN", "32")
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(7), "{errors}");
    let line = "hooks 1006 2007 valid 1 hardened 1\n";
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        line.repeat(2),
        "{errors}"
    );
}

#[test]
fn macos_starts_the_copy_and_the_kernel_tells_how_it_ended() {
    // No test takes the keyboard away. Only this test starts something in this way.
    // SAFETY: no other thread of these tests reads or writes this variable.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("LYRACORD_BACKGROUND", "1");
    }
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    let start = |how: &str| {
        open(&copy.app, &[OsString::from("app"), how.into()])
            .unwrap()
            .unwrap()
    };
    for (how, status) in [("0", 0), ("3", 3 << 8), ("signal15", 15), ("signal9", 9)] {
        let pid = start(how);
        assert_eq!(Watch::new(pid).unwrap().wait().unwrap(), status, "{how}");
    }
    let pid = start("stay");
    let watch = Watch::new(pid).unwrap();
    assert_eq!(program(pid).as_ref(), Some(&copy.program));
    assert_eq!(running(&copy.program), [pid]);
    succeed(Command::new("/bin/kill").arg(pid.to_string()));
    assert_eq!(watch.wait().unwrap(), 15);
    assert!(running(&copy.program).is_empty());
    assert!(Watch::new(pid).is_err());
    succeed(Command::new(REGISTER).arg("-u").arg(&copy.app));
    assert_eq!(IDENTIFIER, "dev.lyracord.phoenix");
}

#[test]
fn the_links_of_discord_stay_with_the_users_program() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    assert_eq!(
        place.lines(&copy, &["links"]),
        ["links dev.lyracord.phoenix 1"]
    );
}

#[test]
fn a_guard_that_cannot_protect_the_sign_in_says_so() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    let refused = |task: &[(&str, &str)]| {
        let output = Command::new(&copy.program)
            .arg("variables")
            .env(QA_REFUSE, "1")
            .env(BACKGROUND, "1")
            .envs(task.iter().copied())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(REFUSED));
        assert!(output.stdout.is_empty(), "nothing of the client ran");
        String::from_utf8(output.stderr).unwrap()
    };
    let reason = "its sign-in cannot be kept apart from that of a regular Discord";
    // From the Dock there is nobody else to tell the user.
    let notice = refused(&[]);
    let expected = format!("notice: Discord was not started. {reason}. A newer Lyracord may help");
    assert!(notice.starts_with(&expected), "{notice}");
    // The launcher asks first, and tells the user itself.
    assert_eq!(refused(&[(TASK, "check")]).trim(), reason);
}
