import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir, release } from "node:os";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { build } from "./build.mjs";
import { DART_SASS } from "./measure.mjs";
import { compare } from "./suite.mjs";
import { aggregate, markdown, regressions } from "./report.mjs";

const { values } = parseArgs({ options: {
  base: { type: "string" }, candidate: { type: "string", default: "HEAD" },
  output: { type: "string" }, routine: { type: "boolean", default: false },
  "source-maps": { type: "boolean", default: false },
  cachegrind: { type: "boolean", default: false },
} });
if (!values.base || !values.output || (values["source-maps"] && !values.routine)) {
  throw new Error("Usage: node bench/real-world/compare.mjs --base REV [--candidate REV] --output NEW_DIR [--routine [--source-maps]] [--cachegrind]");
}
if (!["linux", "darwin"].includes(process.platform) || (values.cachegrind && process.platform !== "linux")) {
  throw new Error("Use macOS or Linux. Cachegrind mode requires Linux.");
}
const output = resolve(values.output);
mkdirSync(output); // Never replace a previous report.
const work = mkdtempSync(join(tmpdir(), "grass-compare-"));
const config = { warmups: 2, runs: 8, sourceMaps: values["source-maps"], routine: values.routine, cachegrind: values.cachegrind };
const report = {
  config, platform: [process.platform, release(), process.arch], node: process.version,
  counter: values.cachegrind ? "Cachegrind Ir" : process.platform === "darwin" ? "retired instructions" : "unavailable",
  dartSass: DART_SASS, builds: {}, records: [],
};
try {
  for (const role of ["base", "candidate"]) {
    report.builds[role] = build(values[role], join(work, role), !values.routine);
  }
  await compare(report, work);
  let text = markdown(report);
  if (config.sourceMaps && report.summary) {
    const records = report.records.filter(r => !r.synthetic).map(r => r.mapped);
    report.mappedSummary = aggregate(records);
    text = "## Source maps off\n\n" + text + "\n## Source maps on\n\n" +
      markdown({ ...report, records, summary: report.mappedSummary });
    if (regressions(records).length) process.exitCode = 1;
  }
  writeFileSync(join(output, "summary.md"), text);
  console.log(text);
  for (const record of regressions(report.records)) {
    console.error(record.name, "exceeds the 1% instruction threshold");
    process.exitCode = 1;
  }
  if (!report.summary) process.exitCode = 1;
} catch (error) {
  report.error = error.message;
  throw error;
} finally {
  writeFileSync(join(output, "results.json"), JSON.stringify(report, null, 2) + "\n");
  rmSync(work, { recursive: true, force: true });
}
