#!/usr/bin/env bash
# From the repository root. Keep all edits inside disposable fixture exports.
set -euo pipefail
source bench/fixtures/resolve.sh
binary=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
output=$2
mkdir "$output"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

for name in uswds bootstrap; do
  tree="bench/fixtures/fetched/$name"
  pin=$(fixture_pin "$name")
  fixture_matches_pin "$tree" "$pin"
  mkdir "$work/$name"
  subtree=scss
  if [[ "$name" == uswds ]]; then
    subtree=packages
    echo '@use "uswds";' > "$work/$name/input.scss"
  fi
  git -C "$tree" archive "$pin" "$subtree" | tar -xf - -C "$work/$name"
  echo "$name" > "$work/$name/.parse-session-fixture"
  (cd "$work/$name" && "$binary" "$name") > "$output/$name.csv" 2> "$output/$name.log"
done
