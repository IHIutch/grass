#!/bin/bash
# Fetches the stylesheets of the fifteen projects as they are pinned, 60 MB in all.
# usage: corpus.sh DIRECTORY
set -e
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1" && cd "$1"
fetch() {
  git init -q "$1" && cd "$1"
  git sparse-checkout set --no-cone '*.scss' '*.sass' '*.css'
  git fetch -q --depth 1 --filter=blob:none "$2" "$3"
  git checkout -q "$3"
}
node -p 'require(process.argv[1]).projects.map(p => [p.name, p.git, p.commit].join(" ")).join("\n")' \
  "$here/../../../real-world/manifest.json" > list
echo "reveal.js https://github.com/hakimel/reveal.js a3b940695648aa1c5b0680bc9a5b905cf43020e5" >> list
while read -r name url commit; do
  [ -d "$name" ] || (fetch "$name" "$url" "$commit")
done < list
(cd adminlte && npm install --silent --no-audit --no-fund bootstrap@5.3.8)
(cd video.js && npm install --silent --no-audit --no-fund videojs-font@4.2.0)
