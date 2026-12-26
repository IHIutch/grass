#!/bin/bash
# Makes many random edits one after the other in small stylesheets, and compares
# each rebuild with a whole compile. Run it after changes to `watch()` and to
# what is kept between compiles.
# usage: chained-edits.sh [SEED] [SESSIONS]
# Without a seed it takes a new one. `chained-edits.sh SEED 1` repeats a session.
cd "$(dirname "$0")/.." || exit 1
seed=${1:-$((RANDOM << 15 | RANDOM))}
echo "seed $seed"
lockf -k /tmp/grass-heavy.lock "$HOME/.cargo/bin/cargo" build -q --profile spec -p harness || exit 1
exec lockf -k /tmp/grass-heavy.lock target/spec/compare chained --root target --entry "$seed" --rounds "${2:-25000}"
