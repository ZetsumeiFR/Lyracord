//! A library loaded into a separate program at start (`LD_PRELOAD`, or `DYLD_INSERT_LIBRARIES`
//! into an ad hoc signed app on macOS) hooks a compiled function of that program before `main`.

use std::path::PathBuf;
use std::process::Command;

use crate::native::{compile, example, function_len, run, source};

/// Where the app is built: on macOS inside the synced checkout, elsewhere in the scratch directory.
fn scratch() -> tempfile::TempDir {
    let base = if cfg!(target_os = "macos") {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    } else {
        PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
    };
    tempfile::Builder::new()
        .prefix("lyracord-hook-app")
        .tempdir_in(base)
        .expect("a scratch folder")
}

#[test]
fn library_loaded_at_start_hooks_a_compiled_function_of_the_program() {
    let dir = scratch();
    let app = dir.path().join("app");
    let extra: &[&str] = if cfg!(target_os = "linux") {
        &["-rdynamic"]
    } else {
        &[]
    };
    compile(&source("app.c"), &app, extra);
    if cfg!(target_os = "macos") {
        run(Command::new("codesign")
            .args(["--force", "--sign", "-"])
            .arg(&app));
        run(Command::new("codesign").arg("--verify").arg(&app));
    }
    let len = function_len(&app, "lyracord_app_compute");
    assert_eq!(run(Command::new(&app).arg("5")), "16\n", "unhooked");
    let variable = if cfg!(target_os = "macos") {
        "DYLD_INSERT_LIBRARIES"
    } else {
        "LD_PRELOAD"
    };
    let hooked = run(Command::new(&app)
        .arg("5")
        .env(variable, example("inject"))
        .env("LYRACORD_HOOK_LEN", len.to_string()));
    assert_eq!(hooked, "1016\n", "the detour ran and called the original");
}
