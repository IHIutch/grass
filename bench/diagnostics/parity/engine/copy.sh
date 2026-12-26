#!/bin/bash
# Makes a scratch copy of the engine with `engine.patch` and the scratch crates next to it, and
# prints where it is. Nothing here changes the engine. ENGINE names the commit.
set -e
here=$(cd "$(dirname "$0")" && pwd)
commit=${ENGINE:-ee6ccd7d}
copy=${PARITY_WORK:-$HOME/.cache/grass-parity}/engine-$commit
engine=$copy/bench/diagnostics/new-engine
if [ ! -d "$copy" ]; then
  mkdir -p "$copy"
  {
    git -C "$(git -C "$here" rev-parse --show-toplevel)" archive "$commit" bench/diagnostics/new-engine crates Cargo.toml Cargo.lock |
      tar -x -C "$copy"
    patch -s -p1 -d "$copy" <"$here/engine.patch"
    sed -i.old 's/^members = .*/members = ["harness", "addon", "command", "wasm"]/' "$engine/Cargo.toml"
  } || { rm -rf "$copy"; exit 1; }
fi
# Only what differs, so that a build knows what is new.
rsync -r --checksum "$here/addon" "$here/command" "$here/wasm" "$engine/"
echo "$engine"
