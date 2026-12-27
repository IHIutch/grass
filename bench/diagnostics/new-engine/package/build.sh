#!/bin/bash
# Builds the native half of the package, and the same in WebAssembly.
# Without profile-guided optimization.
# usage: build.sh [TARGET|wasm] [CARGO ARGUMENT...]
# TARGET is what Rust calls a system, such as `x86_64-unknown-linux-musl`. Without
# the first argument, it builds for this system and WebAssembly.
set -e
cd "$(dirname "$0")"
export PATH=$HOME/.cargo/bin:$PATH
case ${1:-} in
  wasm | *-*-*) targets=$1 only=1; shift ;;
  *) targets="$(rustc -vV | sed -n 's/^host: //p') wasm" ;;
esac

# Moves in a new file, since a program may run the old one. It must not have a path
# of the computer that builds it.
take() {
  cp "$1" "$2.new"
  for place in "${HOME:?}" "$PWD" ${USERPROFILE:+"$USERPROFILE" "$(cygpath -w "$PWD")"}; do
    if LC_ALL=C grep -aqF -- "$place" "$2.new"; then echo "$2 contains $place" >&2; exit 1; fi
  done
  mv "$2.new" "$2"
}

for target in $targets; do
  case $target in
    # 8 MB for what Rust keeps on a stack, instead of 1. Overflowing it is an error.
    wasm) target=wasm32-unknown-unknown; library=native.wasm; file=engine.wasm; flags='-C link-arg=-zstack-size=8388608' ;;
    # A library loads the C library that Node.js has already.
    *-linux-musl) system=linux; library=libnative.so; end=-musl; flags='-C target-feature=-crt-static' ;;
    *-linux-gnu) system=linux; library=libnative.so ;;
    *-apple-darwin) system=darwin; library=libnative.dylib ;;
    # Not all computers have the C library of Microsoft.
    *-windows-*) system=win32; library=native.dll; flags='-C target-feature=+crt-static' ;;
    *) echo "No package for $target" >&2; exit 1 ;;
  esac
  case $target in aarch64-*) processor=arm64 ;; *) processor=x64 ;; esac
  RUSTFLAGS=${flags:-} cargo build --release -q --manifest-path native/Cargo.toml --target "$target" "$@"
  take "native/target/$target/release/$library" "${file:-engine.$system-$processor${end:-}.node}"
  unset file end flags
done
# What npm installs next to the package for others.
[ -n "${only:-}" ] || [ -d node_modules ] || npm install --silent --no-package-lock --no-audit --no-fund
