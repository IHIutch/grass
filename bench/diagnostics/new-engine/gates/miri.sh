#!/bin/bash
# Runs every test of the engine in Miri, which finds undefined behavior, under
# both models of what references may do. usage: miri.sh [TEST...]
# It is slow, so all.sh leaves it out.
cd "$(dirname "$0")/.." || exit 1
cargo=$HOME/.cargo/bin/cargo
# Results of functions such as `sin` are the usual ones, not inexact on purpose.
flags="-Zmiri-disable-isolation -Zmiri-deterministic-floats"
export flags MIRIFLAGS=$flags
tests=("$@")
# Built once, so that the tests below only run.
out=$("$cargo" +nightly miri test -q --test engine -- --list) || exit 1
if [ $# = 0 ]; then tests=($(sed -n 's/: test$//p' <<< "$out" | grep -v answers_as) $(cd cases && ls)); fi
mkdir -p target/miri-log
one() {
  export MIRIFLAGS="$flags $2" CASES=
  test=$1
  if [[ $1 = *.hrx ]]; then CASES=$1 test=answers_as_dart_sass; fi
  log=target/miri-log/$1$2
  if "$HOME/.cargo/bin/cargo" +nightly miri test -q --test engine -- --exact "$test" > "$log" 2>&1; then exit 0; fi
  echo "FAILS $1 $2"
  grep -m3 -A6 '^error\|panicked' "$log"
  exit 1
}
export -f one
# The first of these is the usual model.
for model in -Zmiri-disable-isolation -Zmiri-tree-borrows; do printf "%s $model\n" "${tests[@]}"; done | xargs -P 6 -n 2 bash -c 'one "$@"' _
status=$?
[ $status = 0 ] && echo "ok    ${#tests[@]} tests, twice"
exit $status
