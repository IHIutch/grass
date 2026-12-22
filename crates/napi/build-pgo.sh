#!/usr/bin/env bash
set -euo pipefail

# Profile-guided optimization build of the Node addon for the host platform.
#
# The profile is collected through the addon itself, in Node. In a trial, a
# profile from the same compiler in a plain Rust program gave the addon only
# 2%, so don't reuse the CLI's (../../build-pgo.sh). That script also has to
# drop mimalloc while training; the addon trains with it and has not faulted.
#
# Like the CLI, this trains on Bootstrap alone. On the 14 pinned projects that
# beat adding USWDS, and beat adding USWDS, Vuetify, compileString and a custom
# function (2026-12-21, darwin-arm64).
#
# Usage, after `npm ci` here and `bash bench/fixtures/fetch.sh pgo`:
#   ./build-pgo.sh      # writes grass.<platform>.node next to this script

NAPI_DIR="$(cd "$(dirname "$0")" && pwd)"
source "$NAPI_DIR/../../bench/fixtures/resolve.sh"
cd "$NAPI_DIR"

WORK="$(mktemp -d "${TMPDIR:-/tmp}/grass-napi-pgo.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

HOST="$(rustc -vV | sed -n 's/host: //p')"
PROFDATA="$(rustc --print sysroot)/lib/rustlib/$HOST/bin/llvm-profdata"
if [ ! -x "$PROFDATA" ]; then
    echo "Error: llvm-profdata not found. Run: rustup component add llvm-tools-preview" >&2
    exit 1
fi

ENTRY="$(resolve_fixture_root bootstrap)/scss/bootstrap.scss"
[ -f "$ENTRY" ] || { echo "Error: training entry is missing: $ENTRY" >&2; exit 1; }

# Usage: build <RUSTFLAGS> <output dir>
# The explicit target keeps RUSTFLAGS away from build scripts and proc macros.
# Print the full log on failure, or if the profile doesn't match the code.
build() {
    local log
    if ! log=$(RUSTFLAGS="$1" npx napi build --manifest-path Cargo.toml --platform \
        --profile release-napi --target "$HOST" --target-dir "$WORK/target" \
        --output-dir "$2" 2>&1) || grep -q "hash mismatch" <<< "$log"; then
        printf '%s\n' "$log" >&2
        echo "Error: addon build failed or its profile does not match the code" >&2
        exit 1
    fi
    grep -E "^warning|Finished" <<< "$log" || true
}

echo "=== Step 1/4: Building instrumented addon ==="
build "-Cprofile-generate=$WORK/profiles" "$WORK/instrumented"

echo "=== Step 2/4: Collecting profile data ==="
node pgo-train.cjs "$WORK"/instrumented/*.node "$ENTRY"

echo "=== Step 3/4: Merging profile data ==="
# With no profiles the glob stays literal and llvm-profdata fails.
"$PROFDATA" merge -o "$WORK/merged.profdata" "$WORK"/profiles/*.profraw

echo "=== Step 4/4: Building optimized addon ==="
build "-Cprofile-use=$WORK/merged.profdata" "$NAPI_DIR"
