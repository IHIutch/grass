#!/bin/bash
# Checks Bootstrap's entry cut after each import in turn, against Grass.
# usage: steps.sh SCSS_DIR
B=$1; tmp=$(mktemp); trap 'rm -f $tmp' EXIT
lines=$(grep -n '^@import' "$B/bootstrap.scss" | cut -d: -f1)
[ -n "$lines" ] || { echo "no imports in $B/bootstrap.scss"; exit 1; }
for n in $lines; do
  head -"$n" "$B/bootstrap.scss" > "$tmp"
  r=$(./target/release/compare check --root "$B" --entry "$B/bootstrap.scss" --entry-text "$tmp" 2>&1)
  echo "$(sed -n "${n}p" "$B/bootstrap.scss") $r"
  case $r in same*) ;; *) exit 1;; esac
done
