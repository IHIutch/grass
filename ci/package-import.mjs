// Compare wrappers against the same bundled Linux addons. Run from the
// directory containing base/ and candidate/ in each libc environment.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";

const libc = process.argv[2];
assert.ok(["gnu", "musl"].includes(libc));
function run(cwd, source) {
  return execFileSync(process.execPath, ["-e", source], { cwd, encoding: "utf8" });
}

const samples = { base: [], candidate: [] };
for (const cwd of Object.keys(samples)) {
  const reportCalls = run(cwd, `
    const report = process.report.getReport;
    let calls = 0;
    process.report.getReport = (...args) => { calls++; return report.apply(process.report, args); };
    const grass = require("ihiutch-grass");
    const assert = require("node:assert/strict");
    assert.equal(grass.implementation, "native");
    assert.ok(Object.keys(require.cache).some(p => p.endsWith("/grass.linux-x64-${libc}.node")));
    assert.equal(grass.compileString("a{b:c}", { style: "compressed" }).css, "a{b:c}");
    console.log(calls);
  `);
  console.log(cwd, libc, process.version, "getReport calls", reportCalls.trim());
  if (cwd === "candidate") assert.equal(Number(reportCalls), 0);
}

// Two warmup pairs, then 20 pairs alternating order. Every sample includes
// Node startup and shutdown. The timing is informational.
for (let i = 0; i < 22; i++) {
  for (const cwd of i % 2 ? ["candidate", "base"] : ["base", "candidate"]) {
    const start = performance.now();
    run(cwd, 'require("ihiutch-grass")');
    if (i >= 2) samples[cwd].push(performance.now() - start);
  }
}
for (const [label, times] of Object.entries(samples)) {
  const sorted = [...times].sort((a, b) => a - b);
  console.log(libc, label, "median ms", (sorted[9] + sorted[10]) / 2, JSON.stringify(times));
}
