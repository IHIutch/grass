#!/bin/bash
# Changes one setting of a project at a time and compares the new engine with
# Dart Sass and with Grass. Dart Sass decides; where only Grass differs it says
# so. usage: changes.sh SCSS_DIR [settings file]
# The first line of a file in gates/changes says where the stylesheets are and
# how a setting (%) reaches them. Without one, Bootstrap's settings go before
# its entry, and Bulma's into `@use ... with`.
B=$1 list=${2:-gates/changes.txt}
entry=changed.scss load=. how=
case $list in
  *changes/*) read -r _ _ load _ how < "$list" ;;
  *bulma*) entry=bulma.scss how='@use "sass" with (%);' ;;
  *) entry=bootstrap.scss ;;
esac
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
grep -v '^#' "$list" > "$tmp/settings"
n=0
while read -r line; do
  n=$((n + 1))
  if [ -n "$how" ]; then echo "${how/\%/$line}"; else echo "$line"; cat "$B/$entry"; fi > "$tmp/$n.scss"
done < "$tmp/settings"
# Dart Sass compiles many files in one process, so four of them do it all.
for part in 0 1 2 3; do
  pairs=()
  for ((i = 1 + part; i <= n; i += 4)); do pairs+=("$tmp/$i.scss:$tmp/$i.dart"); done
  [ ${#pairs[@]} -gt 0 ] && npx -y sass@1.101.0 -q --no-source-map --load-path="$B/$load" "${pairs[@]}" 2> "$tmp/said.$part" &
done
wait
i=0 grass=0 dart=0
while read -r line; do
  i=$((i + 1))
  args=(--root "$B" --entry "$entry" --entry-text "$tmp/$i.scss" --load-path "$load")
  new=$(./target/release/compare check "${args[@]}" 2>&1 | head -c 300)
  ./target/release/compare css "${args[@]}" --a new > "$tmp/$i.new" 2> /dev/null
  case $new in same*) grass=$((grass + 1)) ;; esac
  said="Dart Sass differs"
  [ -s "$tmp/$i.dart" ] && cmp -s "$tmp/$i.new" "$tmp/$i.dart" && said="same as Dart Sass" dart=$((dart + 1))
  [ -s "$tmp/$i.dart" ] || said="Dart Sass fails: $(cat "$tmp"/said.* | grep -m 1 Error)"
  echo "$new; $said | $line"
done < "$tmp/settings"
echo "$n settings: $dart same as Dart Sass, $grass same as Grass"
[ $n -gt 0 ] && [ $dart = $n ]
