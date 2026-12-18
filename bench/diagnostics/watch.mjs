// Time the diagnostic CLI from spawn to readiness and from each leaf edit
// to the first observation of the correct file.
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { parseArgs } from "node:util";
import { median } from "../real-world/report.mjs";
import { watchCounts } from "./watch-counts.mjs";

const { values: { poll, runs } } = parseArgs({ options: {
  poll: { type: "boolean", default: false },
  runs: { type: "string", default: "5" },
} });
if (!Number.isSafeInteger(+runs) || +runs < 1) throw new Error("Expected a positive number of runs");
const binary = resolve(process.env.GRASS_BINARY || "target/startup/release/grass");

const longSettleMs = 1250;
const diagnostic = "broken leaf";
const banner = "Sass is watching for changes.";
function widthPhase(phase, width, settleMs = 300) {
  return {
    phase, settleMs, source: `$size: ${width}px;`,
    matches: css => css === `.probe {\n  width: ${width}px;\n}\n`,
  };
}
const ready = widthPhase("ready", 1);
const edits = [
  widthPhase("edit", 2),
  {
    phase: "error", settleMs: longSettleMs, source: `@error "${diagnostic}";`,
    matches(css) {
      // The opening comment already contains the error. Wait for the
      // diagnostic in the content declaration and the end of the rule.
      const content = css.match(/\n  content: (["'])([^\n]*)\1;\n}\n$/);
      return css.includes(" */\n\nbody::before {\n") && content?.[2].includes(diagnostic);
    },
  },
  widthPhase("repair", 3, longSettleMs),
  widthPhase("afterRepair", 4),
];

async function session(dir) {
  // Keep output polling outside the watch set. On Linux each read emits
  // IN_OPEN, which can keep the watcher's 50 ms debounce timer restarting.
  const src = join(dir, "src");
  mkdirSync(src);
  const leaf = join(src, "_leaf.scss");
  const stagedLeaf = join(dir, "next-leaf.scss");
  const output = join(dir, "out.css");
  writeFileSync(join(src, "entry.scss"), '@use "component";\n');
  writeFileSync(join(src, "_component.scss"), '@use "leaf";\n.probe { width: leaf.$size; }\n');
  function publishLeaf({ phase, source }) {
    // Stage outside the watch set so only the atomic edit is timed.
    writeFileSync(stagedLeaf, `@debug grass-phase-${phase};\n${source}\n`);
    const editStart = performance.now();
    renameSync(stagedLeaf, leaf);
    return editStart;
  }
  publishLeaf(ready);
  const args = ["--watch", "--no-source-map", "src/entry.scss", "out.css"];
  if (poll) args.push("--poll");
  const start = performance.now();
  const child = spawn(binary, args, { cwd: dir, stdio: ["ignore", "pipe", "pipe"] });
  let stdout = "", stderr = "", stopped;
  child.stdout.setEncoding("utf8").on("data", chunk => stdout += chunk);
  child.stderr.setEncoding("utf8").on("data", chunk => stderr += chunk);
  child.on("error", error => stopped = error);
  const done = new Promise(resolve => child.on("close", code => {
    stopped ??= new Error("Watcher exited " + code);
    resolve();
  }));

  const samples = [];
  async function observe({ phase, matches, settleMs }, startedAt) {
    async function waitUntil(condition, description) {
      for (;;) {
        if (stopped) throw stopped;
        if (condition()) return;
        if (performance.now() - startedAt > 60_000) {
          throw new Error(`${phase} timed out waiting for ${description}\n${stdout}\n${stderr}`);
        }
        await delay(2);
      }
    }
    function outputMatchesPhase() {
      return existsSync(output) && matches(readFileSync(output, "utf8"));
    }
    await waitUntil(() => stdout.includes(banner) && outputMatchesPhase(), "correct output");
    const ms = performance.now() - startedAt;
    // Outside the timed interval. Let queued events drain and cross a
    // whole-second mtime boundary for notify's polling backend.
    await delay(poll ? longSettleMs : settleMs);
    // Output may precede a slow registration rescan or its pipe delivery.
    // Wait for the complete batch outside the latency measurement.
    await waitUntil(() => {
      const { completed, inProgress } = watchCounts(stderr);
      return completed.has(phase) && !inProgress;
    }, "batch completion");
    if (!outputMatchesPhase()) throw new Error("Unstable output during " + phase);
    return { phase, ms };
  }

  try {
    samples.push(await observe(ready, start));
    for (const step of edits) {
      const editStart = publishLeaf(step);
      samples.push(await observe(step, editStart));
    }
  } finally {
    child.kill("SIGKILL");
    await done;
  }
  // The close event follows pipe drainage. Include late complete batches
  // and reject a run cut short in the middle of a final rescan.
  if (!stderr.includes(diagnostic)) throw new Error("Missing error diagnostic");
  const { completed, postReadinessCompiles, inProgress } = watchCounts(stderr);
  if (inProgress) throw new Error("Incomplete watch batch at shutdown");
  for (const sample of samples) sample.compiles = completed.get(sample.phase);
  samples[0].postReadinessCompiles = postReadinessCompiles;
  return samples;
}

const sessions = [];
console.log(JSON.stringify({ binary, poll, platform: process.platform }));
for (let i = 0; i < +runs; i++) {
  const dir = mkdtempSync(join(tmpdir(), "grass-watch-"));
  try {
    const samples = await session(dir);
    sessions.push(samples);
    console.log(JSON.stringify(samples));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
console.log(JSON.stringify(sessions[0].map(({ phase }, i) => ({
  phase, medianMs: median(sessions.map(s => s[i].ms)), compiles: sessions.map(s => s[i].compiles),
}))));
