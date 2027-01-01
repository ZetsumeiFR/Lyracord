//! Marks the library with a hash of its own sources. The client's copy is made and signed again only when that
//! changes, because macOS then forgets the permissions that the user gave it.

fn main() -> std::io::Result<()> {
    let sources = lyracord_build::hash(&["Cargo.toml", "src", "../lyracord-guard"])?;
    println!("cargo::rustc-env=LYRACORD_GUARD_SOURCES={sources}");
    Ok(())
}
