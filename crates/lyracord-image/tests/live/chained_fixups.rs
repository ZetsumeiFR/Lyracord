//! The tests of `main.rs` in a program that `build.rs` has linked with chained fixups on macOS.

#[cfg(test)]
#[path = "main.rs"]
mod live;

fn main() {}
