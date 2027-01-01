//! Stand-ins for Discord's client, built and signed here.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use lyracord_macos::Original;

/// Makes macOS forget an application.
pub const REGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";

pub fn succeed(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// Programs that every test shares.
pub struct Built {
    folder: tempfile::TempDir,
    /// With the feature `qa`, so that it uses a keychain file of the test.
    pub guard: PathBuf,
}

/// What the real client's program is allowed, as far as no certificate is needed (read in 2.0.102170).
const ENTITLEMENTS: [&str; 3] = ["device.audio-input", "device.camera", "network.client"];

pub fn built() -> &'static Built {
    static BUILT: OnceLock<Built> = OnceLock::new();
    BUILT.get_or_init(|| {
        let folder = tempfile::tempdir().unwrap();
        for source in ["client.m", "regular.m", "helper.c", "probe.m"] {
            let name = source.split('.').next().unwrap();
            let source = format!("{SOURCES}/{source}");
            succeed(
                Command::new("/usr/bin/clang")
                    .args(["-fobjc-arc", "-Wno-deprecated-declarations", &source, "-o"])
                    .arg(folder.path().join(name))
                    .args(
                        ["AppKit", "Security", "AVFoundation", "Metal"]
                            .map(|name| ["-framework", name])
                            .concat(),
                    )
                    // The space that a signed program of a linker leaves is enough, as in the client.
                    .arg("-Wl,-headerpad,0x1000"),
            );
        }
        // Beside the folder of these tests, because the feature must not reach any other build.
        let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join("guard-qa");
        succeed(
            Command::new(env!("CARGO"))
                .args([
                    "build",
                    "--quiet",
                    "--package",
                    "lyracord-guard-library",
                    "--features",
                    "qa",
                    "--target-dir",
                ])
                .arg(&target)
                .current_dir(env!("CARGO_MANIFEST_DIR")),
        );
        Built {
            folder,
            guard: target.join("debug/liblyracordguard.dylib"),
        }
    })
}

const SOURCES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../lyracord-macos/tests/mac");

impl Built {
    pub fn program(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }
}

/// Whose bundle this is. Never the real client's: macOS files crashes, permissions and links by such names.
pub const STAND_IN: Original<'static> = Original {
    identifier: "dev.lyracord.test.regular",
    name: "Standin",
    signer: None,
};

/// Puts `Standin.app` with this version into the folder.
pub fn stand_in(folder: &Path, version: &str) -> PathBuf {
    let app = folder.join("Standin.app");
    let helper = app.join("Contents/Frameworks/Standin Helper.app");
    let other = app.join("Contents/Helpers/Standin Probe.app");
    let web = app.join("Contents/Frameworks/Standin Web.app");
    let bundles = [
        (&helper, ".helper", "Standin Helper", "helper"),
        (&other, ".probe", "Standin Probe", "probe"),
        (&web, ".helper.web", "Standin Web", "probe"),
        (&app, "", "Standin", "client"),
    ];
    for (bundle, id, name, program) in bundles {
        fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        let id = format!("{}{id}", STAND_IN.identifier);
        let info = format!(
            "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{id}</string>\
             <key>CFBundleName</key><string>{name}</string><key>CFBundleExecutable</key><string>{name}</string>\
             <key>CFBundlePackageType</key><string>APPL</string><key>LSBackgroundOnly</key><true/>\
             <key>CFBundleURLTypes</key><array/></dict></plist>"
        );
        fs::write(bundle.join("Contents/Info.plist"), info).unwrap();
        let place = bundle.join("Contents/MacOS").join(name);
        fs::copy(built().program(program), place).unwrap();
    }
    fs::create_dir(app.join("Contents/Resources")).unwrap();
    fs::write(app.join("Contents/Resources/version"), version).unwrap();
    let entitled = ENTITLEMENTS.map(|name| format!("<key>com.apple.security.{name}</key><true/>"));
    let entitlements = folder.join("entitlements.plist");
    let text = format!(
        "<plist version=\"1.0\"><dict>{}</dict></plist>",
        entitled.concat()
    );
    fs::write(&entitlements, text).unwrap();
    for bundle in [&helper, &other, &web, &app] {
        succeed(
            Command::new("/usr/bin/codesign")
                .args([
                    "--force",
                    "--sign",
                    "-",
                    "--options",
                    "runtime",
                    "--entitlements",
                ])
                .args([&entitlements, bundle]),
        );
    }
    app
}
