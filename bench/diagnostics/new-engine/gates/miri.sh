#!/bin/bash
# Runs every test of the engine in Miri, which finds undefined behavior, under
# both models of what references may do. usage: miri.sh [TEST...]
# It is slow, so all.sh leaves it out.
cd "$(dirname "$0")/.." || exit 1
cargo=$HOME/.cargo/bin/cargo
export MIRIFLAGS=-Zmiri-disable-isolation
tests=("$@")
out=$("$cargo" +nightly miri test -q --test engine -- --list) || exit 1
if [ $# = 0 ]; then tests=($(sed -n 's/: test$//p' <<< "$out")); fi
mkdir -p target/miri-log
one() {
  export MIRIFLAGS="$MIRIFLAGS $2"
  log=target/miri-log/$1$2
  if "$HOME/.cargo/bin/cargo" +nightly miri test -q --test engine -- --exact "$1" > "$log" 2>&1; then exit 0; fi
  echo "FAILS $1 $2"
  grep -m3 -A6 '^error\|panicked' "$log"
  exit 1
}
export -f one
for model in "" -Zmiri-tree-borrows; do printf '%s\n' "${tests[@]}" | sed "s/$/ $model/"; done | xargs -P 6 -L 1 bash -c 'one "$@"' _
status=$?
[ $status = 0 ] && echo "ok    ${#tests[@]} tests, twice"
exit $status
