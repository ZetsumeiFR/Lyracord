From the workspace root with `wasm32-unknown-unknown` installed:

```sh
fixture=crates/lyracord-wasm/tests/rust-guest
cargo build --locked --manifest-path "$fixture/Cargo.toml" --lib --release --target wasm32-unknown-unknown
cargo run --locked --manifest-path "$fixture/Cargo.toml" --bin pack -- \
  "${CARGO_TARGET_DIR:-$fixture/target}/wasm32-unknown-unknown/release/sandbox_fixture.wasm" "$fixture/plugin.wasm"
```

The source uses the workspace WIT directly. The packer validates the component.
The host test enables the resulting binary and checks its message replacement.

To rebuild the four usefulness fixtures, repeat the build with
`--features json`, `--features unicode`, `--features lite`, or `--features table`,
and pass `"$fixture/workloads/<feature>.wasm"` as the packer's output. Each
feature is built independently; the Unicode and lite features use different
regular-expression crates.
