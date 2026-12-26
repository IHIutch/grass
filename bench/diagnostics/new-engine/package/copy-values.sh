#!/bin/bash
# Copies the classes of Sass values from `sass-embedded`, which has the MIT
# license, and their types from `sass`. Do this again for each version of Dart Sass:
#   ./copy-values.sh node_modules/sass-embedded node_modules/sass
# The lines change that load two other files: they load one of our own. And one more,
# see below.
set -e
code=$(cd "$1" && pwd)
types=$(cd "$2" && pwd)
cd "$(dirname "$0")"
rm -rf lib/value types/value
mkdir lib/value types/value
for file in "$code"/dist/lib/src/value/*.js; do
  sed -E 's#require\("\.\./(utils|deprecations)"\)#require("../for-values.cjs")#' "$file" > "lib/value/$(basename "$file")"
done
# `change({alpha: 0.5})` of a color warned that it names a channel of another space.
node - lib/value/color.js <<'EOF'
const fs = require('node:fs');
const file = process.argv[2];
const parts = fs.readFileSync(file, 'utf8').split('if (space !== this.space)\n            emitColor4ApiChangeSpaceDeprecation();');
if (parts.length !== 2) throw new Error('lib/value/color.js has no line that warns about another space');
fs.writeFileSync(file, parts.join('if (space && space !== this.space)\n            emitColor4ApiChangeSpaceDeprecation();'));
EOF
version=$(node -p 'require(process.argv[1]).version' "$code/package.json")
{ printf 'The files in this folder are those of sass-embedded %s. See ../../copy-values.sh.\n\n' "$version"; cat "$code/LICENSE"; } > lib/value/LICENSE
cp "$types"/types/value/*.d.ts types/value
# `new SassFunction()` is missing here.
node - types/value/function.d.ts <<'EOF'
const fs = require('node:fs');
const file = process.argv[2];
const text = fs.readFileSync(file, 'utf8');
const changed = text.replace(/  \/\*\*(?:(?!\*\/)[^])*\*\/\s*constructor\([^)]*\)[^;]*;/, '  /** Only Sass can make one: this compiler has no functions made in JavaScript. */\n  private constructor();');
if (changed === text) throw new Error('types/value/function.d.ts has no constructor');
fs.writeFileSync(file, changed);
EOF
