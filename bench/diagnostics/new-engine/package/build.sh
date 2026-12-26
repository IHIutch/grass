#!/bin/bash
# Builds the native half of the package for this system, and the same in WebAssembly.
# Without profile-guided optimization. More arguments go to Cargo.
set -e
cd "$(dirname "$0")"
cargo +1.88.0 build --release -q --manifest-path native/Cargo.toml "$@"
case $(uname) in Darwin) library=libnative.dylib ;; Linux) library=libnative.so ;; *) library=native.dll ;; esac
# A new file, since a program may run the old one.
cp "native/target/release/$library" engine.node.new
mv engine.node.new engine.node
# 8 MB for what Rust keeps on a stack, instead of 1. Overflowing it is an error.
RUSTFLAGS="-C link-arg=-zstack-size=8388608" \
  cargo +1.88.0 build --release -q --manifest-path native/Cargo.toml --target wasm32-unknown-unknown "$@"
cp native/target/wasm32-unknown-unknown/release/native.wasm engine.wasm
# What npm installs next to the package for others.
[ -d node_modules ] || npm install --silent --no-package-lock --no-audit --no-fund
