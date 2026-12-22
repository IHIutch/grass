#!/bin/bash
# Changes one setting of a project at a time and compares the new engine with
# Grass, and with Dart Sass. usage: changes.sh SCSS_DIR [settings file]
# Bootstrap's settings go before its entry; Bulma's go into `@use ... with`.
B=$1 list=${2:-gates/changes.txt}
export ENTRY=bootstrap.scss
case $list in *bulma*) ENTRY=bulma.scss ;; esac
root=$(git rev-parse --show-toplevel)
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
one() {
  n=$1 line=$2 entry="$3/$ENTRY" t="$4/$1"
  if [ "$ENTRY" = bulma.scss ]; then echo "@use \"sass\" with ($line);"; else echo "$line"; cat "$entry"; fi > "$t.scss"
  new=$(./target/release/compare check --root "$3" --entry "$entry" --entry-text "$t.scss" 2>&1 | head -c 300)
  ./target/release/compare css --root "$3" --entry "$entry" --entry-text "$t.scss" --a new > "$t.new" 2>/dev/null
  (cd "$5" && npx --no-install sass@1.101.0 -q --no-source-map --load-path="$3" "$t.scss" > "$t.dart" 2>/dev/null)
  dart="Dart Sass differs"; [ -s "$t.dart" ] && cmp -s "$t.new" "$t.dart" && dart="same as Dart Sass"
  echo "$new; $dart | $line"
}
export -f one
n=0
while read -r line; do n=$((n + 1)); printf '%s\0%s\0' $n "$line"; done < "$list" |
  xargs -0 -n 2 -P 4 bash -c 'one "$3" "$4" "$0" "$1" "$2"' "$B" "$tmp" "$root" | tee "$tmp/all"
echo "$(wc -l < "$list" | tr -d ' ') settings: $(grep -c '^same' "$tmp/all") same as Grass, $(grep -c 'same as Dart' "$tmp/all") same as Dart Sass"
