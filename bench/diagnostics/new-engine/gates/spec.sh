#!/bin/bash
# Compares the engines on every sass-spec case. usage: spec.sh SPEC_DIR [path filter] [all]
# "all" also lists the cases that are not wrong.
lockf -k /tmp/grass-heavy.lock "$HOME/.cargo/bin/cargo" build -q --profile spec -p harness &&
exec lockf -k /tmp/grass-heavy.lock ./target/spec/compare spec --root "$1" --entry "${2:-}" --a "${3:-wrong}"
