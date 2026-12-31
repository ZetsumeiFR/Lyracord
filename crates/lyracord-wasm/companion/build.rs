#[path = "../build_stamp.rs"]
mod build_stamp;
fn main() -> std::io::Result<()> {
    build_stamp::stamp(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap(),
    )?;
    println!("cargo:rustc-cfg=lyracord_companion");
    Ok(())
}
