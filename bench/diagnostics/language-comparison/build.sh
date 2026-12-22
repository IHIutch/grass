#!/bin/bash
# Builds every version into bin/. Set RUSTC, ZIG, GO and DART to the compilers;
# a language whose compiler is missing is skipped.
cd "$(dirname "$0")" && mkdir -p bin build || exit 1
RUSTC=${RUSTC:-rustc} ZIG=${ZIG:-zig} GO=${GO:-go} DART=${DART:-dart}
export GOCACHE=$PWD/build/go GOPATH=$PWD/build/gopath GOTOOLCHAIN=local
have() { command -v "$1" >/dev/null || { echo "skipped: no $1"; return 1; }; }
train() { for f in utilities functions parsing; do "$1" in/$f.scss "$2" keep >/dev/null || exit 1; done; }

have "$RUSTC" && (
  set -e
  F="--edition 2021 -A warnings -C opt-level=3 -C codegen-units=1 -C lto=fat -C panic=abort"
  $RUSTC $F -o bin/rust src/mini.rs &
  $RUSTC $F --cfg unchecked -o bin/rust-unchecked src/mini.rs &
  $RUSTC $F -C profile-generate="$PWD/build/rust-profile" -o build/rust-train src/mini.rs & wait
  rm -rf build/rust-profile; train build/rust-train 300 2>/dev/null
  "$(find "$($RUSTC --print sysroot)" -name llvm-profdata | head -1)" merge -o build/rust.profdata build/rust-profile/*.profraw
  $RUSTC $F -C profile-use="$PWD/build/rust.profdata" -o bin/rust-pgo src/mini.rs
)
have "$ZIG" && (
  Z() { $ZIG build-exe src/mini.zig -lc -mcpu=native -fstrip -fsingle-threaded --cache-dir build/zig --global-cache-dir build/zig "$@"; }
  Z -OReleaseSafe -femit-bin=bin/zig; Z -OReleaseFast -femit-bin=bin/zig-unchecked
)
have "$GO" && (
  set -e
  R=$PWD; G() { (cd src/go && $GO build -ldflags='-s -w' -o "$R/bin/$1" "${@:2}" .); }
  G go -pgo=off
  for f in utilities functions parsing; do MINI_PROFILE=build/$f.prof bin/go in/$f.scss 2000 keep >/dev/null; done
  $GO tool pprof -proto -output=build/go.prof build/{utilities,functions,parsing}.prof >/dev/null 2>&1
  G go-pgo -pgo="$R/build/go.prof"; G go-pgo-unchecked -pgo="$R/build/go.prof" -gcflags=-B
)
have "$DART" && (
  # Dart turns bounds checks off per function, so that version is made from the first.
  python3 - <<'P'
import re
s = open('src/mini.dart').read()
def mark(m):
    line, rest = m[0], m[2]
    return line if '= ' in rest.split('(')[0] or 'main(' in rest else f"{m[1]}@pragma('vm:unsafe:no-bounds-checks')\n{line}"
s = re.sub(r'^((?:  )?)((?:Never|void|int|bool|double|Uint8List) (?:get )?\w+(?:\(|;| =>| =|\s)[^\n]*(?:\{|=>)[^\n]*)$', mark, s, flags=re.M)
open('build/unchecked.dart', 'w').write(s)
P
  $DART compile exe -o bin/dart src/mini.dart >/dev/null & $DART compile exe -o bin/dart-unchecked build/unchecked.dart >/dev/null & wait
)
true
