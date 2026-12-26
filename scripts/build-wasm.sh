#!/usr/bin/env bash
# Build (or test) ocgcore for WebAssembly: wasm32-unknown-emscripten. Run inside `devenv shell` (provides emcc and node).
# Usage: scripts/build-wasm.sh [build|test] [extra cargo args]. `build` leaves target/wasm32-unknown-emscripten/release/ocgcore-wasm.{js,wasm}.
# Emscripten is required because the embedded Lua (C) needs a libc and setjmp/longjmp. The target has no prebuilt std in
# this toolchain, so std is built from source (`-Zbuild-std`); the library sources come from the active rustc's own sysroot
# (the `rust-src` component), so the compiler and the std sources are the same version. `RUST_LIB_SRC` overrides it.
set -euo pipefail
cmd=${1:-build}; shift || true
src=${RUST_LIB_SRC:-$(rustc --print sysroot)/lib/rustlib/src/rust/library}
if [ ! -d "$src" ]; then
    # Without this the failure comes from inside cargo and does not name the missing sources.
    cat >&2 <<EOF
scripts/build-wasm.sh: the Rust library sources are not here:
  $src
The wasm32-unknown-emscripten target has no prebuilt std in this toolchain, so the
build compiles std from source (-Zbuild-std) and needs them. Provide them by one of:
  - a rustup toolchain: rustup component add rust-src
  - the devenv: the fenix toolchain in devenv.nix must carry rust-src
  - anywhere: RUST_LIB_SRC=/path/to/rust/library
EOF
    exit 1
fi
export __CARGO_TESTS_ONLY_SRC_ROOT=$src RUSTC_BOOTSTRAP=1
exec cargo "$cmd" -p ocgcore -p ocgcore-wasm --release --target wasm32-unknown-emscripten -Zbuild-std=std,panic_abort "$@"
