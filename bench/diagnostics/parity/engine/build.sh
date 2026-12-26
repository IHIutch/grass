#!/bin/bash
# Builds a scratch command and the WebAssembly out of the engine for times.mjs, and
# prints where they are. Without profile-guided optimization.
set -e
here=$(cd "$(dirname "$0")" && pwd)
engine=$("$here/copy.sh")
built=${PARITY_WORK:-$HOME/.cache/grass-parity}/built
mkdir -p "$built"
cd "$engine"
cargo build --release -q -p command
# Without places for a debugger, which only a file of its own could hold.
RUSTFLAGS="-C link-arg=-zstack-size=8388608" cargo build --release -q -p wasm \
  --target wasm32-unknown-unknown --config profile.release.debug=false
cp target/release/command "$built/command"
cp target/wasm32-unknown-unknown/release/wasm.wasm "$built/engine.wasm"
echo "$built"
