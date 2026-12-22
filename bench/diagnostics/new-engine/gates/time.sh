#!/bin/bash
# Times every gate against Grass. usage: time.sh CORPUS_DIR [rounds]
one() {
  local name=$1 root=$2 entry=$3; shift 3
  echo "== $name"
  lockf -k /tmp/grass-heavy.lock ./target/release/compare time --root "$root" --entry "$entry" --rounds "$rounds" "$@"
  for e in grass new; do
    lockf -k /tmp/grass-heavy.lock ./target/release/compare peak --root "$root" --entry "$entry" --a $e "$@"
  done
}
B=$1/bootstrap/scss rounds=${2:-60}
one "gate 1: configuration" "$B" bootstrap.scss --entry-text gates/1-config.scss
one "gate 2: through helpers" "$B" bootstrap.scss --entry-text gates/2-helpers.scss
one "gate 3: all of Bootstrap" "$B" bootstrap.scss
one "Bulma" "$1/bulma" bulma.scss
