#!/bin/bash
# Checks the entry cut after each import in turn. usage: steps.sh SCSS_DIR [last import]
B=$1; tmp=$(mktemp); trap 'rm -f $tmp' EXIT
for n in $(grep -n '^@import' $B/bootstrap.scss | cut -d: -f1 | tail -n +7); do
  head -$n $B/bootstrap.scss > $tmp; name=$(sed -n "${n}p" $B/bootstrap.scss)
  r=$(./target/release/compare check --root $B --entry $B/bootstrap.scss --entry-text $tmp 2>&1); echo "$name $r"
  case $r in same*) ;; *) exit 1;; esac
  [ "$name" = "@import \"$2\";" ] && break
done
exit 0
