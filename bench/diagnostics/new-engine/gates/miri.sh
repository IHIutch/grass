#!/bin/bash
# Runs every test of the engine in Miri, which finds undefined behavior, under
# both models of what references may do. usage: miri.sh [TEST...]
# It splits cases/ into parts of eight, which are named by numbers.
# It is slow, so all.sh leaves it out. The nightly may be older than our Rust.
cd "$(dirname "$0")/.." || exit 1
cargo=$HOME/.cargo/bin/cargo
# Results of functions such as `sin` are the usual ones, not inexact on purpose.
flags="-Zmiri-disable-isolation -Zmiri-deterministic-floats"
export flags MIRIFLAGS=$flags
tests=("$@")
# Built once, so that the tests below only run.
out=$("$cargo" +nightly miri test -q --ignore-rust-version --test engine -- --list) || exit 1
rm -rf target/miri-cases; mkdir -p target/miri-cases target/miri-log
cat cases/*.hrx | awk '/^<===> /{
  split($2, name, "/")
  if (name[1] != last) { last = name[1]; dir = "target/miri-cases/" int(n++ / 8); system("mkdir -p " dir) }
}
{ print > (dir "/part.hrx") }'
if [ $# = 0 ]; then tests=($(sed -n 's/: test$//p' <<< "$out" | grep -v answers_as) $(ls target/miri-cases)); fi
one() {
  export MIRIFLAGS="$flags $2"
  test=$1
  if [[ $1 = [0-9]* ]]; then export CASES=$PWD/target/miri-cases/$1; test=answers_as_dart_sass; fi
  log=target/miri-log/$1$2
  if "$HOME/.cargo/bin/cargo" +nightly miri test -q --ignore-rust-version --test engine -- --exact "$test" > "$log" 2>&1; then exit 0; fi
  echo "FAILS $1 $2"
  grep -m3 -A6 '^error\|panicked' "$log"
  exit 1
}
export -f one
# The first of these is the usual model.
for model in -Zmiri-disable-isolation -Zmiri-tree-borrows; do printf "%s $model\n" "${tests[@]}"; done | xargs -P 8 -n 2 bash -c 'one "$@"' _
status=$?
[ $status = 0 ] && echo "ok    ${#tests[@]} tests, twice"
exit $status
