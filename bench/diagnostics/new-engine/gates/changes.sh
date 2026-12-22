#!/bin/bash
# Changes one setting of a project at a time and compares the new engine with
# Grass, and with Dart Sass. usage: changes.sh SCSS_DIR [settings file]
# Bootstrap's settings go before its entry; Bulma's go into `@use ... with`.
B=$1 list=${2:-gates/changes.txt}
entry=bootstrap.scss
case $list in *bulma*) entry=bulma.scss ;; esac
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
n=0
while read -r line; do
  n=$((n + 1))
  if [ $entry = bulma.scss ]; then echo "@use \"sass\" with ($line);"; else echo "$line"; cat "$B/$entry"; fi > "$tmp/$n.scss"
done < "$list"
# Dart Sass compiles many files in one process, so four of them do it all.
for part in 0 1 2 3; do
  pairs=()
  for ((i = 1 + part; i <= n; i += 4)); do pairs+=("$tmp/$i.scss:$tmp/$i.dart"); done
  [ ${#pairs[@]} -gt 0 ] && npx -y sass@1.101.0 -q --no-source-map --load-path="$B" "${pairs[@]}" 2> /dev/null &
done
wait
i=0 grass=0 dart=0
while read -r line; do
  i=$((i + 1))
  new=$(./target/release/compare check --root "$B" --entry "$entry" --entry-text "$tmp/$i.scss" 2>&1 | head -c 300)
  ./target/release/compare css --root "$B" --entry "$entry" --entry-text "$tmp/$i.scss" --a new > "$tmp/$i.new" 2> /dev/null
  case $new in same*) grass=$((grass + 1)) ;; esac
  said="Dart Sass differs"
  [ -s "$tmp/$i.dart" ] && cmp -s "$tmp/$i.new" "$tmp/$i.dart" && said="same as Dart Sass" dart=$((dart + 1))
  echo "$new; $said | $line"
done < "$list"
echo "$n settings: $grass same as Grass, $dart same as Dart Sass"
[ $n -gt 0 ] && [ $grass = $n ] && [ $dart = $n ]
