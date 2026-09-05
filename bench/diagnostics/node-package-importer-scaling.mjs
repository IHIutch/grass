// Plan 156: measures the JS-side filesystem work NodePackageImporter repeats
// for distinct pkg: subpaths within a single compile (package-root stat
// probes + package.json reads), and — once --compare-root is given — checks
// that a candidate wrapper reduces that work without changing output or
// regressing wall time.
//
// Modes:
//   node node-package-importer-scaling.mjs --package-root <dir> [--compare-root <dir>]
//     Orchestrator: spawns fresh child processes (this same file, --worker) for
//     every measurement so base/candidate native addon copies are never loaded
//     in the same process, and so fs-call counting never pollutes a timed run.
//   node node-package-importer-scaling.mjs --worker --mode counts|timing|css ...
//     Internal: one measurement, one process, prints a single JSON line.
import { mkdtempSync, rmSync, mkdirSync, writeFileSync } from "fs";
import { tmpdir } from "os";
import { join, sep, resolve } from "path";
import { pathToFileURL, fileURLToPath } from "url";
import { createRequire } from "module";
import { spawnSync } from "child_process";

const require = createRequire(import.meta.url);
const thisFile = fileURLToPath(import.meta.url);

function parseArgs(argv) {
  const args = { worker: false, ns: [10, 100, 1000] };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--package-root") args.packageRoot = argv[++i];
    else if (a === "--compare-root") args.compareRoot = argv[++i];
    else if (a === "--worker") args.worker = true;
    else if (a === "--mode") args.mode = argv[++i];
    else if (a === "--root") args.root = argv[++i];
    else if (a === "--case") args.case = argv[++i];
    else if (a === "--n") args.n = parseInt(argv[++i], 10);
    else if (a === "--batch") args.batch = parseInt(argv[++i], 10);
    else if (a === "--warmups") args.warmups = parseInt(argv[++i], 10);
    else {
      console.error(`unknown argument: ${a}`);
      process.exit(1);
    }
  }
  return args;
}

// ---------- fixtures ----------

function buildPkgScalingFixture(n) {
  const dir = mkdtempSync(join(tmpdir(), "grass-pkg-scaling-"));
  const pkgDir = join(dir, "node_modules", "scale-pkg");
  mkdirSync(join(pkgDir, "src"), { recursive: true });
  // One manifest, one pattern export: exercises N distinct subpaths without
  // making exports enumeration itself a second quadratic axis.
  writeFileSync(
    join(pkgDir, "package.json"),
    JSON.stringify({ name: "scale-pkg", exports: { "./*": { sass: "./src/*.scss" } } })
  );
  let entry = "";
  const selectors = [];
  for (let i = 0; i < n; i++) {
    writeFileSync(join(pkgDir, "src", `sub${i}.scss`), `.sub${i} { color: red; }\n`);
    entry += `@use "pkg:scale-pkg/sub${i}";\n`;
    selectors.push(`.sub${i}`);
  }
  const entryPath = join(dir, "entry.scss");
  writeFileSync(entryPath, entry);
  return { dir, entryPath, selectors };
}

function buildNoImportFixture() {
  return { dir: null, source: "a { color: red; }" };
}

function buildNonPkgImporterFixture() {
  return { dir: null, source: "a { color: red; }" };
}

// ---------- worker: one measurement per process ----------

async function loadTarget(root) {
  return import(pathToFileURL(resolve(root, "index.js")).href);
}

async function runWorkerCounts(root, n) {
  const { dir, entryPath, selectors } = buildPkgScalingFixture(n);
  try {
    const fsMod = require("fs");
    const { syncBuiltinESMExports } = require("module");
    const originalStat = fsMod.statSync;
    const originalRead = fsMod.readFileSync;
    const counts = { statSync: 0, readFileSync: 0 };
    fsMod.statSync = function (p, ...rest) {
      if (typeof p === "string" && p.includes(`${sep}node_modules${sep}`)) counts.statSync++;
      return originalStat.call(this, p, ...rest);
    };
    fsMod.readFileSync = function (p, ...rest) {
      if (typeof p === "string" && p.includes(`${sep}node_modules${sep}`) && p.endsWith(`${sep}package.json`)) {
        counts.readFileSync++;
      }
      return originalRead.call(this, p, ...rest);
    };
    syncBuiltinESMExports();
    let css = null;
    let error = null;
    try {
      const mod = await loadTarget(root);
      const importer = new mod.NodePackageImporter(dir);
      css = mod.compile(entryPath, { importers: [importer] }).css;
    } catch (e) {
      error = String((e && e.stack) || e);
    } finally {
      fsMod.statSync = originalStat;
      fsMod.readFileSync = originalRead;
      syncBuiltinESMExports();
    }
    const cssOk = error === null && css !== null && selectors.every((s) => css.includes(s));
    process.stdout.write(JSON.stringify({ ok: error === null, cssOk, counts, error }));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

async function runWorkerCss(root, n) {
  const { dir, entryPath, selectors } = buildPkgScalingFixture(n);
  try {
    const mod = await loadTarget(root);
    const importer = new mod.NodePackageImporter(dir);
    const css = mod.compile(entryPath, { importers: [importer] }).css;
    const cssOk = selectors.every((s) => css.includes(s));
    process.stdout.write(JSON.stringify({ ok: true, cssOk, css }));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

async function runWorkerTiming(root, caseName, n, batch, warmups) {
  let fixture;
  if (caseName === "no-import") fixture = buildNoImportFixture();
  else if (caseName === "non-pkg-importer") fixture = buildNonPkgImporterFixture();
  else fixture = buildPkgScalingFixture(n);

  try {
    const mod = await loadTarget(root);
    let doCompile;
    if (caseName === "no-import") {
      doCompile = () => mod.compileString(fixture.source).css;
    } else if (caseName === "non-pkg-importer") {
      const importer = { findFileUrl() { return null; } };
      doCompile = () => mod.compileString(fixture.source, { importers: [importer] }).css;
    } else {
      const importer = new mod.NodePackageImporter(fixture.dir);
      doCompile = () => mod.compile(fixture.entryPath, { importers: [importer] }).css;
    }

    let lastCss = null;
    for (let i = 0; i < warmups; i++) lastCss = doCompile();

    const t0 = performance.now();
    for (let i = 0; i < batch; i++) lastCss = doCompile();
    const t1 = performance.now();

    process.stdout.write(
      JSON.stringify({ ok: true, perOpMs: (t1 - t0) / batch, cssLength: lastCss ? lastCss.length : 0 })
    );
  } finally {
    if (fixture.dir) rmSync(fixture.dir, { recursive: true, force: true });
  }
}

// ---------- orchestrator ----------

function spawnWorker(argv) {
  const r = spawnSync(process.execPath, [thisFile, "--worker", ...argv], { encoding: "utf8" });
  if (r.status !== 0) {
    throw new Error(`worker failed (${argv.join(" ")}):\n${r.stderr}`);
  }
  const line = r.stdout.trim().split("\n").pop();
  return JSON.parse(line);
}

function median(values) {
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

function label(root, packageRoot) {
  return root === packageRoot ? "base" : "candidate";
}

async function main() {
  const args = parseArgs(process.argv.slice(2));

  if (args.worker) {
    if (args.mode === "counts") return runWorkerCounts(args.root, args.n);
    if (args.mode === "css") return runWorkerCss(args.root, args.n);
    if (args.mode === "timing") return runWorkerTiming(args.root, args.case, args.n, args.batch, args.warmups);
    console.error(`unknown worker mode: ${args.mode}`);
    process.exit(1);
  }

  if (!args.packageRoot) {
    console.error("usage: node node-package-importer-scaling.mjs --package-root <dir> [--compare-root <dir>]");
    process.exit(1);
  }

  const compareMode = Boolean(args.compareRoot);
  const roots = compareMode ? [args.packageRoot, args.compareRoot] : [args.packageRoot];
  const ns = args.ns;
  let ok = true;

  console.log("=== fs-call counts (single compile per row) ===");
  const countsByRoot = {};
  for (const root of roots) {
    countsByRoot[root] = {};
    for (const n of ns) {
      const parsed = spawnWorker(["--mode", "counts", "--root", root, "--n", String(n)]);
      countsByRoot[root][n] = parsed.counts;
      console.log(
        `root=${label(root, args.packageRoot)} n=${n} statSync=${parsed.counts.statSync} readFileSync=${parsed.counts.readFileSync} cssOk=${parsed.cssOk}`
      );
      if (!parsed.ok || !parsed.cssOk) {
        ok = false;
        console.error(`  FAIL: ${parsed.error || "css missing expected selectors"}`);
      }
    }
  }

  // Base must show N reads / N probes for N distinct subpaths — this is the
  // baseline redundant-work reproduction the plan requires before caching.
  for (const n of ns) {
    const base = countsByRoot[args.packageRoot][n];
    if (base.readFileSync !== n || base.statSync !== n) {
      ok = false;
      console.error(
        `BASELINE REPRODUCTION FAILED at n=${n}: expected readFileSync=${n} statSync=${n}, got readFileSync=${base.readFileSync} statSync=${base.statSync}`
      );
    }
  }

  if (compareMode) {
    for (const n of ns) {
      const cand = countsByRoot[args.compareRoot][n];
      if (cand.readFileSync !== 1) {
        ok = false;
        console.error(`CANDIDATE COUNT FAILED at n=${n}: expected 1 manifest read, got ${cand.readFileSync}`);
      }
      if (cand.statSync !== 1) {
        ok = false;
        console.error(`CANDIDATE COUNT FAILED at n=${n}: expected 1 root probe, got ${cand.statSync}`);
      }
    }

    console.log("\n=== CSS byte-equality (base vs candidate) ===");
    for (const n of ns) {
      const baseCss = spawnWorker(["--mode", "css", "--root", args.packageRoot, "--n", String(n)]);
      const candCss = spawnWorker(["--mode", "css", "--root", args.compareRoot, "--n", String(n)]);
      const equal = baseCss.ok && candCss.ok && baseCss.cssOk && candCss.cssOk && baseCss.css === candCss.css;
      console.log(`n=${n}: byte-equal=${equal}`);
      if (!equal) {
        ok = false;
        console.error(`  CSS MISMATCH at n=${n}`);
      }
    }
  }

  console.log("\n=== timing (median of 5 reps, alternating roots per rep, per-op ms) ===");
  const cases = [
    { case: "no-import", n: 0, batch: 2000, warmups: 5, tag: "no-import" },
    { case: "non-pkg-importer", n: 0, batch: 2000, warmups: 5, tag: "non-pkg-importer" },
    { case: "pkg", n: 1, batch: 500, warmups: 5, tag: "one-pkg-import" },
    { case: "pkg", n: 10, batch: 100, warmups: 3, tag: "pkg-10" },
    { case: "pkg", n: 100, batch: 20, warmups: 3, tag: "pkg-100" },
    { case: "pkg", n: 1000, batch: 3, warmups: 2, tag: "pkg-1000" },
  ];
  const REPS = 5;
  const timingResults = [];
  for (const c of cases) {
    const perRoot = {};
    for (const root of roots) perRoot[root] = [];
    for (let rep = 0; rep < REPS; rep++) {
      for (const root of roots) {
        const parsed = spawnWorker([
          "--mode", "timing",
          "--root", root,
          "--case", c.case,
          "--n", String(c.n),
          "--batch", String(c.batch),
          "--warmups", String(c.warmups),
        ]);
        if (!parsed.ok) { ok = false; console.error(`timing FAILED for ${c.tag} root=${label(root, args.packageRoot)}`); }
        perRoot[root].push(parsed.perOpMs);
      }
    }
    const medians = {};
    for (const root of roots) medians[root] = median(perRoot[root]);
    const line = roots.map((r) => `${label(r, args.packageRoot)}=${medians[r].toFixed(4)}ms`).join(" ");
    console.log(`${c.tag}: ${line} raw(base)=[${perRoot[args.packageRoot].map((v) => v.toFixed(4)).join(",")}]${
      compareMode ? ` raw(candidate)=[${perRoot[args.compareRoot].map((v) => v.toFixed(4)).join(",")}]` : ""
    }`);
    timingResults.push({ tag: c.tag, medians });

    if (compareMode) {
      const baseMs = medians[args.packageRoot];
      const candMs = medians[args.compareRoot];
      const regression = (candMs - baseMs) / baseMs;
      if (regression > 0.05) {
        ok = false;
        console.error(
          `REGRESSION at ${c.tag}: candidate ${candMs.toFixed(4)}ms vs base ${baseMs.toFixed(4)}ms (+${(regression * 100).toFixed(1)}%) exceeds 5% tolerance`
        );
      } else {
        const speedup = baseMs / candMs;
        console.log(`  ${c.tag}: candidate/base = ${(candMs / baseMs).toFixed(3)}x time (${speedup.toFixed(2)}x speedup), within 5% tolerance`);
      }
    }
  }

  console.log(`\n${ok ? "PASS" : "FAIL"}`);
  process.exit(ok ? 0 : 1);
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
