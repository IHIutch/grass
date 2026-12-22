// Collects a PGO profile by compiling through an instrumented addon.
// Run by build-pgo.sh; the profile is written when this process exits.
// Usage: node pgo-train.cjs <addon.node> <entry>
const { resolve } = require("node:path");

const RUNS = 3;
const [addon, entry] = process.argv.slice(2);
const { compile } = require(resolve(addon));

for (const sourceMap of [false, true]) {
  for (let run = 0; run < RUNS; run++) {
    const result = compile(entry, { quiet: true, sourceMap });
    if (!result.css) throw new Error(`empty CSS from ${entry}`);
    if (sourceMap && !result.sourceMap?.mappings) throw new Error(`empty source map from ${entry}`);
  }
}
console.log(`Trained on ${entry}`);
