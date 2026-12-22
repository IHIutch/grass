#!/bin/bash
# Compares every warning and @debug of the three projects with Dart Sass, with
# and without its limit on repeated ones. usage: messages.sh CORPUS_DIR
cd "$(dirname "$0")/.." || exit 1
engine=$PWD/target/release/compare tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
check() {
  local name=$1 mode=$2 root=$3 entry=$4 load=$5 flags=
  [ "$mode" = verbose ] && flags=--verbose
  "$engine" css --root "$root" --entry "$entry" --load-path "$load" --a new --mode "$mode" 2> "$tmp/$name.$mode.new" > /dev/null &&
    (cd "$root" && npx -y sass@1.101.0 $flags --no-unicode --no-color --no-source-map --load-path="$load" "$entry" \
      2>&1 > /dev/null | grep -v '^npm warn') > "$tmp/$name.$mode.dart"
  cmp "$tmp/$name.$mode.new" "$tmp/$name.$mode.dart" &&
    echo "$name, $mode: $(grep -c 'WARNING' "$tmp/$name.$mode.dart") the same" > "$tmp/$name.$mode.ok"
}
for mode in messages verbose; do
  check Bootstrap $mode "$1/bootstrap/scss" bootstrap.scss . &
  check Bulma $mode "$1/bulma" bulma.scss . &
  check Grafana $mode "$1/grafana" public/sass/grafana.dark.scss public/sass &
done
wait
cat "$tmp"/*.ok 2> /dev/null
[ "$(ls "$tmp"/*.ok 2> /dev/null | wc -l)" -eq 6 ] && echo "all warnings of three projects are those of Dart Sass"
