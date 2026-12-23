#!/bin/bash
# Compiles damaged stylesheets of sass-spec and of the projects for a while and
# looks for crashes and hangs. It says nothing about the CSS.
# usage: crash.sh SEED [SECONDS]
cd "$(dirname "$0")/.." || exit 1
lockf -k /tmp/grass-heavy.lock "$HOME/.cargo/bin/cargo" build -q --profile spec -p harness || exit 1
exec target/spec/compare crash --root target --entry "${1:?a seed}" --rounds "${2:-60}"
