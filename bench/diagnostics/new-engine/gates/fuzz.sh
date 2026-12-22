#!/bin/bash
# Compares the engine with Dart Sass on random stylesheets. A minute with the
# default count. usage: fuzz.sh SEED [cases per area] [area] [case number]
lockf -k /tmp/grass-heavy.lock "$HOME/.cargo/bin/cargo" build -q --profile spec -p harness &&
exec lockf -k /tmp/grass-heavy.lock node gates/fuzz/run.mjs ./target/spec/compare "$@"
