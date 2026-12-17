// Time the release CLI from spawn to readiness and from each leaf edit to
// the first observation of the correct file. Leave the compiler unmodified.
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { parseArgs } from "node:util";
import { median } from "../real-world/report.mjs";

const { values: { poll, runs } } = parseArgs({ options: {
  poll: { type: "boolean", default: false },
  runs: { type: "string", default: "5" },
} });
if (!Number.isSafeInteger(+runs) || +runs < 1) throw new Error("Expected a positive number of runs");
const binary = resolve(process.env.GRASS_BINARY || "target/release/grass");

async function session(dir) {
  // Keep output polling outside the watch set. On Linux each read emits
  // IN_OPEN, which can keep the watcher's 50 ms debounce timer restarting.
  const src = join(dir, "src");
  mkdirSync(src);
  const leaf = join(src, "_leaf.scss");
  const output = join(dir, "out.css");
  writeFileSync(join(src, "entry.scss"), '@use "component";\n');
  writeFileSync(join(src, "_component.scss"), '@use "leaf";\n.probe { width: leaf.$size; }\n');
  function edit(id) {
    // Unique messages survive watch's per-batch diagnostic deduplication,
    // including the otherwise silent second compile after a registration.
    writeFileSync(leaf, `@use "sass:string";
@debug string.unquote("probe-${id}-#{string.unique-id()}");
${id === "error" ? '@error "broken leaf";' : `$size: ${id}px;`}
`);
  }
  edit(1);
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

  function check() {
    if (stopped) throw stopped;
  }
  const samples = [];
  async function observe(phase, id, from) {
    function correct() {
      if (!existsSync(output)) return false;
      const css = readFileSync(output, "utf8");
      return id === "error" ? css.includes("body::before") && css.includes("broken leaf") :
        css === `.probe {\n  width: ${id}px;\n}\n`;
    }
    while (!stdout.includes("Sass is watching for changes.") || !correct()) {
      check();
      if (performance.now() - from > 60_000) throw new Error(`${phase} timed out\n${stdout}\n${stderr}`);
      await delay(2);
    }
    samples.push({ phase, id, ms: performance.now() - from });
    // Outside the timed interval. Let queued events drain and cross a
    // whole-second mtime boundary for notify's polling backend.
    await delay(poll || phase === "error" || phase === "repair" ? 1250 : 300);
    check();
    if (!correct()) throw new Error("Unstable output during " + phase);
  }

  try {
    await observe("ready", 1, start);
    for (const [phase, id] of [["edit", 2], ["error", "error"], ["repair", 3], ["afterRepair", 4]]) {
      const from = performance.now();
      edit(id);
      await observe(phase, id, from);
    }
    if (!stderr.includes("broken leaf")) throw new Error("Missing error diagnostic");
    for (const sample of samples) {
      sample.compiles = stderr.split("DEBUG: probe-" + sample.id + "-").length - 1;
      if (!sample.compiles) throw new Error("Missing compile marker for " + sample.phase);
    }
    return samples;
  } finally {
    child.kill("SIGKILL");
    await done;
  }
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
