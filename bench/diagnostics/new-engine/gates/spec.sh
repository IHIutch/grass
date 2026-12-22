#!/bin/bash
# Runs the sass-spec cases that Grass is checked on and prints the score.
# usage: spec.sh SPEC_DIR [path filter] [all|names|update]
# "all" also lists the cases that are not wrong, "names" only prints the name
# of each case, and "update" stores which cases pass. Fails on anything wrong,
# or if a case of gates/spec-passing.txt no longer passes.
lockf -k /tmp/grass-heavy.lock "$HOME/.cargo/bin/cargo" build -q --profile spec -p harness &&
exec lockf -k /tmp/grass-heavy.lock ./target/spec/compare spec --root "$1" --entry "${2:-}" --a "${3:-wrong}"
