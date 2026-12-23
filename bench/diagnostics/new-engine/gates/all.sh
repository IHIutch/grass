#!/bin/bash
# Every correctness check: the projects, sass-spec, the tests and Clippy.
# usage: all.sh CORPUS_DIR
# They use a build that finds overflows too and is made much faster than the one
# for timing.
cd "$(dirname "$0")/.." || exit 1
if [ ! -d target/expected-spec ]; then gates/spec.sh "" names > /dev/null && node gates/expected.mjs "$1" || exit 1; fi
gates/spec.sh > target/spec.log 2>&1; spec=$?
cargo=$HOME/.cargo/bin/cargo
"$cargo" +1.88.0 clippy -q --all-targets --target-dir target/clippy -- -D warnings & clippy=$!
"$cargo" test -q --profile spec -p new-engine --test engine & tests=$!
target/spec/compare projects --root target/expected; projects=$?
wait $tests; tests=$?
wait $clippy; clippy=$?
cat target/spec.log
for check in projects spec tests clippy; do
  if [ "${!check}" = 0 ]; then echo "ok    $check"; else echo "FAILS $check"; fail=1; fi
done
exit ${fail:-0}
