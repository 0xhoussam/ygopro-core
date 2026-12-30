# Fuzz targets

`cargo-fuzz` targets for the pure-argument entry points of the core. The crate is
outside the workspace (its own `[workspace]`), so `cargo test --workspace` never
builds it.

Requirements: a nightly Rust (`cargo-fuzz` drives `-Z` flags) and the `cargo-fuzz`
driver. Inside `devenv shell` the fenix nightly toolchain is the compiler and
`pkgs.cargo-fuzz` is the driver, so plain `cargo fuzz` works; the `+nightly` form
needs rustup, which the shell does not have. Outside a devenv, install the driver
with `cargo install cargo-fuzz` on a nightly toolchain.

```
cd fuzz
cargo fuzz run decode_record            # one target, default corpus
cargo fuzz run decode_record -- -max_total_time=60
```

`decode_record` feeds arbitrary bytes to `DuelRecord::decode` (the save/restore
record reader). A panic or an out-of-bounds read ends the run with a crashing
input under `fuzz/artifacts/`.