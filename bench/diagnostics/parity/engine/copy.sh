#!/bin/bash
# Makes a scratch copy of the engine and prints where it is. Nothing here
# changes the engine. ENGINE names the commit.
set -e
here=$(cd "$(dirname "$0")" && pwd)
commit=${ENGINE:-ee6ccd7d}
copy=${PARITY_WORK:-$HOME/.cache/grass-parity}/engine-$commit
if [ ! -d "$copy" ]; then
  mkdir -p "$copy"
  git -C "$(git -C "$here" rev-parse --show-toplevel)" archive "$commit" bench/diagnostics/new-engine crates Cargo.toml Cargo.lock | tar -x -C "$copy" ||
    { rm -rf "$copy"; exit 1; }
fi
echo "$copy/bench/diagnostics/new-engine"
