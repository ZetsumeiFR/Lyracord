//! Links one program of the tests with chained fixups, as current programs for macOS are. All
//! others keep the older form, which is what Rust's default macOS version gets.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|system| system == "macos") {
        println!("cargo::rustc-link-arg-examples=-Wl,-fixup_chains");
    }
}
