#!/bin/bash
# Puts links to the projects of a corpus in an empty directory. Two of them have
# no entry that is Sass as it is, so they get the one that gates/entries has.
# The other scripts take such a directory.
# usage: corpus.sh CORPUS_DIR NEW_DIR
entries=$(cd "$(dirname "$0")/entries" && pwd) && corpus=$(cd "$1" && pwd) || exit 1
mkdir -p "$2" && cd "$2" || exit 1
for project in "$corpus"/*; do
  name=$(basename "$project")
  if [ -f "$entries/$name.scss" ]; then
    mkdir "$name" && cp -R "$project/_sass" "$name" && cp "$entries/$name.scss" "$name/entry.scss" || exit 1
  else
    ln -s "$project" "$name"
  fi
done
