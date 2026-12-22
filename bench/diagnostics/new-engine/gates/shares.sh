#!/bin/bash
# Turns off one design rule at a time and times Bootstrap and Bulma, to show
# what each is worth. usage: shares.sh CORPUS_DIR [feature...]
# Names of variants: the features of Cargo.toml, "all-on", and "all-off", which
# has every rule off but looks no names up.
C=$1; shift
features=("$@")
[ $# = 0 ] && features=(all-on no-memo no-numeric-loops no-quick-calls no-direct-printing no-color-ids all-off name-lookups)
bin=$(mktemp -d); trap 'rm -rf "$bin"' EXIT
flags() {
  case $1 in
    all-on) ;;
    all-off) printf -- '--features new-engine/%s ' no-memo no-numeric-loops no-quick-calls no-direct-printing no-color-ids ;;
    *) echo "--features new-engine/$1" ;;
  esac
}
for f in "${features[@]}"; do
  lockf -k /tmp/grass-heavy.lock "$HOME/.cargo/bin/cargo" build --release -q -p harness $(flags "$f") && cp target/release/compare "$bin/$f"
done
for p in "bootstrap/scss bootstrap.scss" "bulma bulma.scss"; do
  set -- $p
  for f in "${features[@]}"; do
    printf '%-10s %-20s ' "${1%%/*}" "$f"
    lockf -k /tmp/grass-heavy.lock "$bin/$f" time --root "$C/$1" --entry "$2" --rounds "${ROUNDS:-30}" | sed -n 's/^new  *median/median/p'
  done
done
./check.sh  # leaves the normal build in target
