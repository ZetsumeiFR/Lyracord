use sha2::{Digest, Sha256};
use std::{env, fs, io, path::Path};

pub fn stamp(root: &Path) -> io::Result<String> {
    let mut stamp = Sha256::new();
    for path in [
        "../../Cargo.lock",
        "../../Cargo.toml",
        "Cargo.toml",
        "build.rs",
        "build_stamp.rs",
        "companion/Cargo.toml",
        "companion/Cargo.lock",
        "companion/build.rs",
        "companion/src/main.rs",
        "companion/src/darwin.rs",
        "companion/src/memory.rs",
        "src/admission.rs",
        "src/admission/types.rs",
        "src/error.rs",
        "src/wire.rs",
        "src/helper_main.rs",
        // Whether a component fits is found out with these, and a failure is remembered for
        // one stamp.
        "../../wit/lyracord-plugin.wit",
        "src/guest.rs",
        "src/imports.rs",
    ] {
        let file = root.join(path);
        println!("cargo:rerun-if-changed={}", file.display());
        stamp.update(fs::read(file)?);
    }
    let target = env::var("TARGET").unwrap();
    if target.ends_with("apple-darwin") {
        println!("cargo:rustc-link-lib=dylib=proc");
    }
    stamp.update(target.as_bytes());
    // The companion's compiler brings an older sha2, whose digests format differently.
    let id: String = stamp
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    println!("cargo:rustc-check-cfg=cfg(lyracord_companion)");
    println!("cargo:rustc-env=LYRACORD_COMPILER_BUILD={id}");
    Ok(id)
}
