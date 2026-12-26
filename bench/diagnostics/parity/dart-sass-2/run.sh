#!/bin/bash
# Runs sass-spec for Dart Sass 2.3.0 on the engine and groups what fails.
# usage: run.sh   (in the repository; PARITY_WORK as in ../setup.sh)
set -e
here=$(cd "$(dirname "$0")" && pwd)
work=${PARITY_WORK:-$HOME/.cache/grass-parity}
engine=$("$here/../engine/copy.sh")
if [ ! -d "$work/sass-spec-2/spec" ]; then
  git init -q "$work/sass-spec-2"
  git -C "$work/sass-spec-2" fetch -q --depth 1 https://github.com/sass/sass-spec.git 281a59e76822af1a79883e060eeebbe56d91afdb
  git -C "$work/sass-spec-2" checkout -q FETCH_HEAD
fi
cd "$engine"
lockf -k /tmp/grass-heavy.lock "$HOME/.cargo/bin/cargo" build -q --profile spec -p harness
# The tool also compares exact bytes with files that only exist for 1.109.0.
mkdir -p target/expected-spec && [ -f target/expected-spec/exact ] || : > target/expected-spec/exact
target/spec/compare spec --root "$work/sass-spec-2/spec" --entry "" --a all > "$work/spec-2.txt" || true
python3 -I "$here/group.py" "$work/spec-2.txt" "$here/results/failures-2.3.0.csv"
