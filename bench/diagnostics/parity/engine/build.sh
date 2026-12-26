#!/bin/bash
# Builds the scratch package `sass` out of the engine and prints where it is, and
# next to it the command and the WebAssembly. Without profile-guided optimization.
set -e
here=$(cd "$(dirname "$0")" && pwd)
engine=$("$here/copy.sh")
package=${PARITY_WORK:-$HOME/.cache/grass-parity}/package/sass
mkdir -p "$package"
cd "$engine"
cargo build --release -q -p addon -p command
# Without places for a debugger, which only a file of its own could hold.
RUSTFLAGS="-C link-arg=-zstack-size=8388608" cargo build --release -q -p wasm \
  --target wasm32-unknown-unknown --config profile.release.debug=false
case $(uname) in Darwin) end=dylib ;; *) end=so ;; esac
# A new file, since a program may run the old one.
cp "$engine/target/release/libaddon.$end" "$package/engine.node.new"
mv "$package/engine.node.new" "$package/engine.node"
cp "$here"/package/* "$package/"
cp target/release/command "$package/../command"
cp target/wasm32-unknown-unknown/release/wasm.wasm "$package/../engine.wasm"
echo "$package"
