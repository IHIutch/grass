// Diagnoses (and, with --candidate, proves the fix for) the quadratic
// source-line scan in source-map generation (Plan 154): every recorded
// mapping position scanned the line prefix once for an unused Unicode
// scalar column (`codemap::File::find_line_col`, via `look_up_pos`) and
// again for the needed UTF-16 column (`utf16_column`). A stylesheet with
// many rules on one long source line makes both scans, and therefore
// mapped compilation, quadratic in the number of mapped positions on that
// line.
//
// Usage:
//   node bench/diagnostics/source-map-scaling.mjs --base <absolute .node path>
//   node bench/diagnostics/source-map-scaling.mjs --base <absolute .node path> --candidate <absolute .node path>
//
// --base only (reproduction mode): runs the full n/layout/style/maps sweep
// against one addon, prints medians, and prints the single-line maps-on
// 4k->8k growth ratio so a human can confirm quadratic-shaped growth is
// present before any optimization work starts.
//
// --base and --candidate (comparison mode): runs both addons, asserts
// identical CSS and deep-equal `sourceMap` objects for every shared input,
// then checks the Plan 154 Step 4 acceptance thresholds:
//   - candidate's median 8k single-line maps-on time is at least 2x
//     faster than base's
//   - candidate's 4k->8k single-line maps-on growth factor is <= 2.7x
//   - candidate's multiline maps-on timings stay within 5% of base's,
//     checked HERE (not by `bench/scripts/perf.sh`, which only exercises
//     maps-off workloads and so cannot adjudicate a maps-on regression)
// Every timed compile alternates which addon runs first, both within a
// single case's repetitions and across cases, to cancel systematic drift
// (thermal throttling, background load) rather than let it consistently
// favor one addon. Maps-off timings are printed for visibility only:
// perf.sh's instruction-count gate is the one that adjudicates those.
//
// The candidate addon runs in a forked child process (this same script,
// re-invoked with `--child`), NOT required into this process alongside the
// base addon. Loading two separate builds of this napi crate into ONE
// process crashes (SIGSEGV) at the second `require()` on this repo's
// setup -- reproduces even with two copies of the SAME .node file, so it
// is unrelated to any Plan 154 code change: `crates/napi/src/lib.rs`
// installs `mimalloc` as the process's `#[global_allocator]`, and a
// second dylib doing the same in one process is a known-hostile
// combination on macOS (duplicate malloc-zone registration). The child
// self-times each compile with `performance.now()` and reports only the
// elapsed milliseconds back over IPC, so cross-process message latency
// never pollutes a measurement.
//
// Prints a final PASS/FAIL line and exits nonzero on any correctness
// mismatch or threshold failure.

import { createRequire } from "node:module";
import { fork } from "node:child_process";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const SELF_PATH = fileURLToPath(import.meta.url);

async function main() {
  const args = parseArgs(process.argv.slice(2));
  if (!args.base) {
    console.error(
      "usage: node source-map-scaling.mjs --base <absolute .node path> [--candidate <absolute .node path>]",
    );
    process.exit(1);
  }

  // The base addon is required directly into this process, same as ever.
  // The candidate (when given) runs in a child process -- see module doc
  // comment. `compileBase`/`compileCandidate` below give both a uniform
  // `(source, options) => Promise<{css, sourceMap, ms}>` shape regardless
  // of which side is in-process vs. cross-process.
  const baseAddon = require(args.base);
  const compileBase = (source, options) => {
    const t0 = performance.now();
    const result = baseAddon.compileString(source, options);
    const ms = performance.now() - t0;
    return Promise.resolve({ css: result.css, sourceMap: result.sourceMap ?? null, ms });
  };

  let candidateChild = null;
  let compileCandidate = null;
  if (args.candidate) {
    candidateChild = fork(SELF_PATH, ["--child", args.candidate], { stdio: ["ignore", "inherit", "inherit", "ipc"] });
    compileCandidate = (source, options) =>
      new Promise((resolve, reject) => {
        const onMessage = (msg) => {
          candidateChild.off("message", onMessage);
          if (msg.error) reject(new Error(`candidate child: ${msg.error}`));
          else resolve(msg);
        };
        candidateChild.on("message", onMessage);
        candidateChild.send({ cmd: "compile", source, options });
      });
  }

  try {
    const failures = await run(compileBase, compileCandidate);
    console.log(`\n${failures === 0 ? "PASS" : "FAIL"}: ${failures} failure(s)`);
    process.exitCode = failures === 0 ? 0 : 1;
  } finally {
    if (candidateChild) {
      candidateChild.send({ cmd: "exit" });
      await new Promise((resolve) => candidateChild.once("exit", resolve));
    }
  }
}

function parseArgs(argv) {
  const out = {};
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--base") out.base = argv[++i];
    else if (argv[i] === "--candidate") out.candidate = argv[++i];
  }
  return out;
}

function genSource(n, singleLine) {
  return Array.from({ length: n }, (_, i) => `.x${i}{a:b}`).join(singleLine ? "" : "\n");
}

function median(xs) {
  const sorted = [...xs].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

function deepEqual(a, b) {
  if (a === b) return true;
  if (typeof a !== typeof b || a === null || b === null) return false;
  if (typeof a !== "object") return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  const aKeys = Object.keys(a);
  const bKeys = Object.keys(b);
  if (aKeys.length !== bKeys.length) return false;
  return aKeys.every((k) => Object.prototype.hasOwnProperty.call(b, k) && deepEqual(a[k], b[k]));
}

function compileOptions(style, sourceMap) {
  return { style, quiet: true, sourceMap, url: "file:///audit.scss" };
}

const SIZES = [1000, 2000, 4000, 8000];
const WARMUPS = 2;
const REPS = 5;
const MIN_8K_SPEEDUP = 2;
const MAX_4K_TO_8K_GROWTH = 2.7;
const MAX_MULTILINE_MAPS_ON_DRIFT_PCT = 5;

// Single-side reproduction mode: `warmups` untimed compiles, then `reps`
// timed compiles, returning the median wall time and the last result
// (compiles with identical source/options are deterministic, so any rep's
// result is representative).
async function measure(compile, source, options) {
  for (let i = 0; i < WARMUPS; i++) await compile(source, options);
  const timings = [];
  let result;
  for (let i = 0; i < REPS; i++) {
    result = await compile(source, options);
    timings.push(result.ms);
  }
  return { medianMs: median(timings), result };
}

// Comparison mode: measures both sides on the SAME case, alternating which
// one goes first on every single repetition (not just once per case) so a
// systematic drift over the run's wall-clock time cannot consistently
// favor one side -- e.g. running "all base reps, then all candidate reps"
// would let thermal throttling make every candidate rep look slower than
// it is, no matter which side is objectively faster. `startWithBase`
// carries the alternation across cases too (see call site). Each side
// self-times its own compile (`result.ms`), so this works whether that
// side is the in-process base or the cross-process candidate.
async function measureInterleaved(compileBase, compileCandidate, startWithBase, source, options) {
  for (let i = 0; i < WARMUPS; i++) {
    if ((i % 2 === 0) === startWithBase) {
      await compileBase(source, options);
      await compileCandidate(source, options);
    } else {
      await compileCandidate(source, options);
      await compileBase(source, options);
    }
  }

  const baseTimings = [];
  const candidateTimings = [];
  let baseResult;
  let candidateResult;

  for (let i = 0; i < REPS; i++) {
    if ((i % 2 === 0) === startWithBase) {
      baseResult = await compileBase(source, options);
      baseTimings.push(baseResult.ms);
      candidateResult = await compileCandidate(source, options);
      candidateTimings.push(candidateResult.ms);
    } else {
      candidateResult = await compileCandidate(source, options);
      candidateTimings.push(candidateResult.ms);
      baseResult = await compileBase(source, options);
      baseTimings.push(baseResult.ms);
    }
  }

  return {
    baseMedianMs: median(baseTimings),
    candidateMedianMs: median(candidateTimings),
    baseResult,
    candidateResult,
  };
}

async function run(compileBase, compileCandidate) {
  let failures = 0;
  const records = [];
  let comboIndex = 0;

  for (const n of SIZES) {
    for (const singleLine of [true, false]) {
      const layout = singleLine ? "single-line" : "multiline";
      const source = genSource(n, singleLine);
      for (const style of ["expanded", "compressed"]) {
        for (const maps of [true, false]) {
          const options = compileOptions(style, maps);
          const record = { n, layout, style, maps };

          if (compileCandidate) {
            // Carries the per-repetition alternation (see
            // measureInterleaved) across cases too, so consecutive cases
            // don't happen to always start with the same side.
            const startWithBase = comboIndex % 2 === 0;
            comboIndex++;

            const { baseMedianMs, candidateMedianMs, baseResult, candidateResult } = await measureInterleaved(
              compileBase,
              compileCandidate,
              startWithBase,
              source,
              options,
            );

            record.baseMs = baseMedianMs;
            record.candidateMs = candidateMedianMs;
            record.speedup = baseMedianMs / candidateMedianMs;
            // Percent change of candidate relative to base: positive =
            // candidate is SLOWER (regression), negative = candidate is
            // FASTER (improvement). Not the same quantity as `speedup`.
            record.percentChange = (candidateMedianMs / baseMedianMs - 1) * 100;

            if (baseResult.css !== candidateResult.css) {
              console.error(`MISMATCH (css) n=${n} layout=${layout} style=${style} maps=${maps}`);
              failures++;
            }
            if (maps && !deepEqual(baseResult.sourceMap, candidateResult.sourceMap)) {
              console.error(`MISMATCH (sourceMap) n=${n} layout=${layout} style=${style} maps=${maps}`);
              failures++;
            }
          } else {
            const baseRun = await measure(compileBase, source, options);
            record.baseMs = baseRun.medianMs;
          }

          records.push(record);
          console.log(
            `n=${String(n).padStart(4)} layout=${layout.padEnd(11)} style=${style.padEnd(10)} maps=${String(maps).padEnd(5)} ` +
              `base=${record.baseMs.toFixed(2)}ms` +
              (compileCandidate
                ? ` candidate=${record.candidateMs.toFixed(2)}ms speedup=${record.speedup.toFixed(2)}x`
                : ""),
          );
        }
      }
    }
  }

  // Correctness controls: multiline (dedup path without the single-line
  // quadratic scan), repeated-source/mixin provenance (backwards/repeated
  // position lookups within one file), and non-ASCII (2/3/4-byte UTF-8
  // boundaries feeding the UTF-16 column correction). Run once each, not
  // timed, always under maps-on.
  const controls = [
    { name: "multiline-1000", source: genSource(1000, false) },
    {
      name: "mixin-provenance",
      source:
        "@mixin m($v) {\n  a: $v;\n  b: $v;\n}\n" +
        Array.from({ length: 200 }, (_, i) => `.m${i} { @include m(${i}); }`).join("\n"),
    },
    {
      name: "non-ascii-mixed",
      source:
        '// café \u{1F600} résumé\n' +
        '.x { content: "café \u{1F600} done"; a: b; }\n' +
        ".yé { c: d; }\n",
    },
  ];

  for (const control of controls) {
    for (const style of ["expanded", "compressed"]) {
      const options = compileOptions(style, true);
      const baseResult = await compileBase(control.source, options);
      console.log(`control=${control.name} style=${style} base css.length=${baseResult.css.length}`);
      if (compileCandidate) {
        const candidateResult = await compileCandidate(control.source, options);
        if (baseResult.css !== candidateResult.css) {
          console.error(`MISMATCH (css) control=${control.name} style=${style}`);
          failures++;
        }
        if (!deepEqual(baseResult.sourceMap, candidateResult.sourceMap)) {
          console.error(`MISMATCH (sourceMap) control=${control.name} style=${style}`);
          failures++;
        }
      }
    }
  }

  // Single-line maps-on growth ratio, always printed: this is the shape
  // that motivated this plan (quadratic ~= 4x growth when n doubles; the
  // pre-fix diagnostic measured 97ms -> 383ms, a 3.95x ratio, at 4000/8000).
  const findRecord = (n) =>
    records.find((r) => r.n === n && r.layout === "single-line" && r.maps === true && r.style === "expanded");

  const at4k = findRecord(4000);
  const at8k = findRecord(8000);
  const baseGrowth = at8k.baseMs / at4k.baseMs;
  console.log(
    `\nsingle-line maps-on base growth 4k->8k: ${baseGrowth.toFixed(2)}x (base ${at4k.baseMs.toFixed(2)}ms -> ${at8k.baseMs.toFixed(2)}ms)`,
  );
  if (baseGrowth < 3.0) {
    console.warn(
      `WARNING: base growth ratio ${baseGrowth.toFixed(2)}x is below the quadratic-shaped range (~3.5x-4x expected for a doubling of n); reproduction may be weak or absent`,
    );
  }

  if (compileCandidate) {
    const candidateGrowth = at8k.candidateMs / at4k.candidateMs;
    console.log(
      `single-line maps-on candidate growth 4k->8k: ${candidateGrowth.toFixed(2)}x (candidate ${at4k.candidateMs.toFixed(2)}ms -> ${at8k.candidateMs.toFixed(2)}ms)`,
    );
    console.log(`single-line maps-on 8k speedup (base/candidate): ${at8k.speedup.toFixed(2)}x`);

    if (at8k.speedup < MIN_8K_SPEEDUP) {
      console.error(
        `THRESHOLD FAIL: 8k single-line maps-on speedup ${at8k.speedup.toFixed(2)}x is below the required ${MIN_8K_SPEEDUP}x`,
      );
      failures++;
    }
    if (candidateGrowth > MAX_4K_TO_8K_GROWTH) {
      console.error(
        `THRESHOLD FAIL: candidate 4k->8k single-line maps-on growth ${candidateGrowth.toFixed(2)}x exceeds the required max ${MAX_4K_TO_8K_GROWTH}x`,
      );
      failures++;
    }

    // Multiline maps-on is a HARD gate here, not informational: perf.sh's
    // instruction-count workloads are all maps-off, so nothing else in the
    // repo's gate set would catch a maps-on multiline regression from the
    // new UTF-16 index (e.g. building it costing more than the old scan
    // ever did on a file with no long single line to amortize it over).
    // Only a REGRESSION (candidate slower) can fail this gate -- a large
    // improvement is not a problem to catch, and at these sub-2ms
    // magnitudes a double-digit percent swing is easily just timer-
    // resolution noise on whichever side happened to be faster this run.
    console.log("\nmultiline maps-on (hard gate here -- perf.sh does not cover maps-on):");
    for (const r of records) {
      if (r.layout !== "multiline" || !r.maps) continue;
      const direction = r.percentChange >= 0 ? "regression" : "improvement";
      const pct = Math.abs(r.percentChange).toFixed(1);
      console.log(
        `  n=${r.n} style=${r.style}: candidate ${direction} ${pct}% (base=${r.baseMs.toFixed(2)}ms candidate=${r.candidateMs.toFixed(2)}ms)`,
      );
      if (r.percentChange > MAX_MULTILINE_MAPS_ON_DRIFT_PCT) {
        console.error(
          `THRESHOLD FAIL: multiline maps-on n=${r.n} style=${r.style} candidate regression ${pct}% exceeds the required max ${MAX_MULTILINE_MAPS_ON_DRIFT_PCT}%`,
        );
        failures++;
      }
    }

    // Informational only: maps-off timings (any layout) are adjudicated by
    // the repo's instruction-count perf gate, not this script.
    console.log("\nmaps-off (informational -- adjudicated by bench/scripts/perf.sh, not this script):");
    for (const r of records) {
      if (r.maps) continue;
      const direction = r.percentChange >= 0 ? "regression" : "improvement";
      console.log(
        `  n=${r.n} layout=${r.layout} style=${r.style}: candidate ${direction} ${Math.abs(r.percentChange).toFixed(1)}% ` +
          `(base=${r.baseMs.toFixed(2)}ms candidate=${r.candidateMs.toFixed(2)}ms)`,
      );
    }
  }

  console.log(`\n${records.length} records, ${controls.length} correctness controls checked`);
  return failures;
}

// ---- Entry point ----
//
// Child mode: loads exactly one addon, serves `compile` requests over IPC
// until told to exit. See the module doc comment for why this exists
// (avoiding two builds of this napi crate in one process).
if (process.argv[2] === "--child") {
  const addon = require(process.argv[3]);
  process.on("message", (msg) => {
    if (msg.cmd === "exit") {
      process.exit(0);
    } else if (msg.cmd === "compile") {
      try {
        const t0 = performance.now();
        const result = addon.compileString(msg.source, msg.options);
        const ms = performance.now() - t0;
        process.send({ css: result.css, sourceMap: result.sourceMap ?? null, ms });
      } catch (err) {
        process.send({ error: String((err && err.message) || err) });
      }
    }
  });
} else {
  await main();
}
