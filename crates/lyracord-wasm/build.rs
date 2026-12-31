//! Build the companion separately: enabling Cranelift here must not enable
//! it in the runtime loaded by the client. Pin the exact executable, not just
//! an executable name or a self-reported version.
use sha2::{Digest, Sha256};
mod build_stamp;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let target = env::var("TARGET")?;
    build_stamp::stamp(&root)?;
    let base = env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("../../target"));
    let base = if base.is_absolute() {
        base
    } else {
        root.join("../..").join(base)
    };
    let build = base.join("lyracord-companion");
    let status = Command::new(env::var_os("CARGO").unwrap())
        .current_dir(root.join("companion"))
        .args([
            "build",
            "--locked",
            "--release",
            "--bin",
            "lyracord-wasm-compiler",
            "--target",
            &target,
            "--target-dir",
        ])
        .arg(&build)
        .args(["-j", "2"])
        .env_remove("CARGO_MAKEFLAGS")
        .env_remove("MAKEFLAGS")
        .status()?;
    if !status.success() {
        return Err(io::Error::other("could not build the pinned compiler companion").into());
    }
    let helper = fs::canonicalize(
        build
            .join(&target)
            .join(Path::new("release/lyracord-wasm-compiler")),
    )?;
    // Keep a packaging copy paired with this client build, even if a later
    // invocation rebuilds the companion target directory.
    let packaged = out.join("lyracord-wasm-compiler");
    fs::copy(&helper, &packaged)?;
    let hash = Sha256::digest(fs::read(&packaged)?);
    fs::write(out.join("helper.sha256"), hash)?;
    println!(
        "cargo:rustc-env=LYRACORD_BUILT_HELPER={}",
        packaged.display()
    );
    Ok(())
}
