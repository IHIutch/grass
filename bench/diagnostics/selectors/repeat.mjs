// Repeat both routine comparisons and compare the two independent base builds.
// The retained CLI paths in the routine reports must still be available.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { sha256 } from "../../real-world/build.mjs";
import { measure } from "../../real-world/measure.mjs";
import { finishReport } from "../../real-world/report.mjs";
import { compare } from "../../real-world/suite.mjs";

const [lazyFile, flagFile, output] = process.argv.slice(2);
const work = resolve(output);
mkdirSync(work);

function load(file) {
  const report = JSON.parse(readFileSync(file));
  assert(report.config.routine && !report.config.sourceMaps && report.summary);
  for (const build of Object.values(report.builds)) {
    assert.equal(sha256(readFileSync(build.cli.path)), build.cli.hash);
  }
  return report;
}

const lazy = load(lazyFile);
const flag = load(flagFile);
assert.equal(lazy.builds.base.revision, flag.builds.base.revision);
assert.deepEqual(lazy.config, flag.config);

// Same affected(n) input as invisible-sibling-scaling.mjs, without its
// pre-#69 growth assertions. Check the declarations-only equivalent too.
for (const n of [4000, 8000]) {
  const rules = Array.from({ length: n }, (_, i) => `.x${i} {}\n`).join("");
  const declarations = "a: b;\n".repeat(n);
  const entry = join(work, `siblings${n}.scss`);
  writeFileSync(entry, `.a {\n${rules}${declarations}}\n`);
  const cli = lazy.builds.base.cli.path;
  const options = ["--style=expanded", "--no-source-map"];
  assert.deepEqual(
    execFileSync(cli, [entry, ...options]),
    execFileSync(cli, ["--stdin", ...options], { input: `.a {\n${declarations}}\n` }),
  );
}

async function repeat(label, builds) {
  const { config, counter } = lazy;
  const report = { config, counter, builds, records: [] };
  await compare(report, work);
  for (const n of [4000, 8000]) {
    const name = `siblings${n}`;
    const record = { name, synthetic: true, samples: [] };
    const fixture = { repo: work, entry: join(work, name + ".scss"), paths: [] };
    await measure(record, fixture, work, builds, null, config);
    report.records.push(record);
  }
  const { text, failed } = finishReport(report);
  writeFileSync(join(work, label + ".json"), JSON.stringify(report, null, 2) + "\n");
  console.log(label, text);
  if (failed) process.exitCode = 1;
}

await repeat("control", { base: lazy.builds.base, candidate: flag.builds.base });
await repeat("flag", flag.builds);
await repeat("lazy", lazy.builds);
