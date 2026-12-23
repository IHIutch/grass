#!/bin/bash
# Compares every warning and @debug of the projects in projects.txt with Dart
# Sass, with and without its limit on repeated ones.
# usage: messages.sh CORPUS_DIR, as corpus.sh makes it, [project...]
cd "$(dirname "$0")/.." || exit 1
corpus=$1; shift
engine=$PWD/target/spec/compare tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export engine tmp corpus
check() {
  local name=$1 root=$corpus/$2 entry=$3 load=$4 mode=$5 flags=
  [ "$mode" = verbose ] && flags=--verbose
  "$engine" css --root "$root" --entry "$entry" --load-path "$load" --a new --mode "$mode" 2> "$tmp/$name.$mode.new" > /dev/null &&
    (cd "$root" && npx -y sass@1.109.0 $flags --no-unicode --no-color --no-source-map --load-path="$load" "$entry" \
      2>&1 > /dev/null | grep -v '^npm warn') > "$tmp/$name.$mode.dart"
  cmp "$tmp/$name.$mode.new" "$tmp/$name.$mode.dart" &&
    echo "$name, $mode: $(grep -c 'WARNING' "$tmp/$name.$mode.dart") the same" > "$tmp/$name.$mode.ok"
}
export -f check
while read -r name rest; do
  [ $# -gt 0 ] && [[ " $* " != *" $name "* ]] && continue
  echo "$name $rest messages"
  echo "$name $rest verbose"
done < gates/projects.txt > "$tmp/runs"
xargs -P 6 -L 1 bash -c 'check "$@"' _ < "$tmp/runs"
cat "$tmp"/*.ok 2> /dev/null
runs=$(wc -l < "$tmp/runs")
[ "$runs" -gt 0 ] && [ "$(ls "$tmp"/*.ok 2> /dev/null | wc -l)" -eq "$runs" ] &&
  echo "all warnings of $((runs / 2)) projects are those of Dart Sass"
