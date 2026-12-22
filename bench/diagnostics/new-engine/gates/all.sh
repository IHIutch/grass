#!/bin/bash
# Every correctness check. usage: all.sh SCSS_DIR SPEC_DIR
cd "$(dirname "$0")/.." && ./check.sh || exit 1
fail=0
gates/steps.sh "$1" > /dev/null || { echo "steps.sh: a Bootstrap import differs"; gates/steps.sh "$1" | tail -8; fail=1; }
gates/spec.sh "$2" || { echo "spec.sh: wrong results"; fail=1; }
exit $fail
