#!/bin/bash
# Runs the cases of sass-spec and prints the score.
# usage: spec.sh [path filter] [all|names|update]
# "all" also lists the cases that are not wrong, "names" only prints the name
# of each case, and "update" stores which cases pass. Fails on anything wrong,
# or if a case of gates/spec-passing.txt no longer passes.
# It uses the sass-spec of Dart Sass 1.109.0, and fetches it if it is missing.
cd "$(dirname "$0")/.." || exit 1
version=bcf90e2b5364d07ec9e1d92546b2d04df6031133
if [ ! -d target/sass-spec ]; then
  mkdir -p target/sass-spec && git -C target/sass-spec init -q &&
    git -C target/sass-spec fetch -q --depth 1 https://github.com/sass/sass-spec.git $version &&
    git -C target/sass-spec checkout -q FETCH_HEAD || exit 1
fi
# Only macOS has it.
command -v lockf > /dev/null || lockf() { "${@:3}"; }
lockf -k /tmp/grass-heavy.lock "$HOME/.cargo/bin/cargo" build -q --profile spec -p harness &&
exec target/spec/compare spec --root target/sass-spec/spec --entry "${1:-}" --a "${2:-wrong}"
