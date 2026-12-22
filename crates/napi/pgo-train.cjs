// Collects a PGO profile by compiling through an instrumented addon.
// Run by build-pgo.sh; the profile is written when this process exits.
// Usage: node pgo-train.cjs <addon.node> <entry> <load path> [<entry> <load path>...]
const { resolve } = require("node:path");

const RUNS = 3;
const [addon, ...workloads] = process.argv.slice(2);
if (!addon || !workloads.length || workloads.length % 2) {
  throw new Error("usage: pgo-train.cjs <addon.node> <entry> <load path> [...]");
}
const { compile } = require(resolve(addon));

for (let i = 0; i < workloads.length; i += 2) {
  const [entry, loadPath] = workloads.slice(i, i + 2);
  for (const sourceMap of [false, true]) {
    for (let run = 0; run < RUNS; run++) {
      const result = compile(entry, { loadPaths: [loadPath], quiet: true, sourceMap });
      if (!result.css) throw new Error(`empty CSS from ${entry}`);
      if (sourceMap && !result.sourceMap?.mappings) throw new Error(`empty source map from ${entry}`);
    }
  }
  console.log(`Trained on ${entry}`);
}
