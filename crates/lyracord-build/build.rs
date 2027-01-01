//! Hashes everything in the workspace that ends up in the program or in the library.

#[path = "src/hash.rs"]
mod hash;

fn main() -> std::io::Result<()> {
    let short = hash::hash(&["../../Cargo.lock", "../../Cargo.toml", "../../wit", ".."])?;
    println!("cargo::rustc-env=LYRACORD_SOURCES={short}");
    Ok(())
}
