// Plan 155: characterizes, and (with --candidate) validates the fix for,
// repeated O(N*M) invisible-sibling rescans -- N empty nested rulesets
// followed by M declarations in the same style rule repeatedly walk the
// same invisible suffix once per declaration.
//
// Usage:
//   node bench/diagnostics/invisible-sibling-scaling.mjs --base <addon.node>
//   node bench/diagnostics/invisible-sibling-scaling.mjs --base <addon.node> --candidate <addon.node>
//
// Each single compile runs in its own child process: loading two native
// addon copies in one process has segfaulted before, even for identical
// copies. Only the in-child compile duration counts toward timing --
// node startup and IPC are excluded.

import { spawnSync } from "node:child_process";
import { readFileSync, writeFileSync, unlinkSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { randomBytes } from "node:crypto";

const __filename = fileURLToPath(import.meta.url);

// ---- worker mode: load ONE addon, compile ONE input, report ms + css ----
// Hands its result back via a temp file rather than stdout: piped stdout is
// asynchronous, and this reliably truncated large results (observed at
// exactly 65536 bytes, a platform pipe-buffer size, for n=8000 -- even with
// no explicit process.exit()). A regular file write has no such limit.
if (process.argv[2] === "--worker") {
  const [, , , addonPath, style, srcPath, outPath] = process.argv;
  const { createRequire } = await import("node:module");
  const require = createRequire(import.meta.url);
  const binding = require(addonPath);
  const source = readFileSync(srcPath, "utf8");
  const t0 = process.hrtime.bigint();
  const result = binding.compileString(source, {
    style,
    sourceMap: false,
    quiet: true,
  });
  const t1 = process.hrtime.bigint();
  writeFileSync(outPath, JSON.stringify({ ms: Number(t1 - t0) / 1e6, css: result.css }));
  process.exit(0);
}

function parseArgs(argv) {
  const out = {};
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--base") out.base = argv[++i];
    else if (argv[i] === "--candidate") out.candidate = argv[++i];
  }
  return out;
}

const args = parseArgs(process.argv.slice(2));
if (!args.base) {
  console.error(
    "usage: node invisible-sibling-scaling.mjs --base <addon.node> [--candidate <addon.node>]"
  );
  process.exit(2);
}

function compileInChild(addonPath, style, source) {
  const tag = randomBytes(8).toString("hex");
  const srcPath = join(tmpdir(), `grass-155-src-${tag}.scss`);
  const outPath = join(tmpdir(), `grass-155-out-${tag}.json`);
  writeFileSync(srcPath, source);
  try {
    const res = spawnSync(
      process.execPath,
      [__filename, "--worker", addonPath, style, srcPath, outPath],
      { encoding: "utf8", maxBuffer: 256 * 1024 * 1024 }
    );
    if (res.status !== 0) {
      throw new Error(`worker failed (status ${res.status}): ${res.stderr}`);
    }
    return JSON.parse(readFileSync(outPath, "utf8"));
  } finally {
    try {
      unlinkSync(srcPath);
    } catch {}
    try {
      unlinkSync(outPath);
    } catch {}
  }
}

// ---- synthetic fixture generators ----

// The affected pattern: N empty nested rulesets, then N declarations, in
// the same style rule. Every declaration insertion re-checks whether `.a`
// has a visible following sibling; before the fix that rescans all N
// (invisible) empty-rule siblings every time.
function affected(n) {
  let src = ".a {\n";
  for (let i = 0; i < n; i++) src += `.x${i} {}\n`;
  for (let i = 0; i < n; i++) src += "a: b;\n";
  src += "}\n";
  return src;
}

// Control: N declarations, no empty rules at all -- `.a` never has a
// following sibling to check for, so this should be cheap on both base and
// candidate and serves as the noise floor.
function declarationsOnly(n) {
  let src = ".a {\n";
  for (let i = 0; i < n; i++) src += "a: b;\n";
  src += "}\n";
  return src;
}

// Control: N empty nested rulesets, no declarations -- exercises the
// nested-rule bubbling path without the repeated-query pattern.
function emptyRulesOnly(n) {
  let src = ".a {\n";
  for (let i = 0; i < n; i++) src += `.x${i} {}\n`;
  src += "}\n";
  return src;
}

// Control: one VISIBLE sibling (forces a real parent-copy split once) then
// N declarations into the copy. Following declarations must not re-pay for
// that single split.
function oneVisibleSiblingThenDeclarations(n) {
  let src = ".a {\n.visible {\ncolor: red;\n}\n";
  for (let i = 0; i < n; i++) src += "a: b;\n";
  src += "}\n";
  return src;
}

const SIZES = [1000, 2000, 4000, 8000];
const STYLES = ["expanded", "compressed"];
const WARMUPS = 2;
const REPS = 5;

function median(xs) {
  const s = [...xs].sort((a, b) => a - b);
  const mid = Math.floor(s.length / 2);
  return s.length % 2 === 0 ? (s[mid - 1] + s[mid]) / 2 : s[mid];
}

// Runs `reps` timed compiles per addon, interleaving base/candidate order
// per rep (when both are present) so systematic drift (thermal throttling,
// scheduler noise) can't bias one side. Returns { base: {ms:[], css}, candidate: {...} }.
function timeBoth(source, style) {
  const addons = args.candidate
    ? [
        ["base", args.base],
        ["candidate", args.candidate],
      ]
    : [["base", args.base]];

  const out = {};
  for (const [name] of addons) out[name] = { ms: [], css: undefined };

  for (let rep = 0; rep < WARMUPS + REPS; rep++) {
    // Interleave: even reps run base-then-candidate, odd reps the reverse.
    const order = rep % 2 === 0 ? addons : [...addons].reverse();
    for (const [name, path] of order) {
      const { ms, css } = compileInChild(path, style, source);
      if (rep >= WARMUPS) {
        out[name].ms.push(ms);
        if (out[name].css === undefined) out[name].css = css;
        else if (out[name].css !== css) {
          throw new Error(`${name}: non-deterministic CSS across reps at style=${style}`);
        }
      }
    }
  }
  return out;
}

let failures = 0;
function check(cond, msg) {
  if (!cond) {
    console.error(`FAIL: ${msg}`);
    failures++;
  } else {
    console.log(`ok: ${msg}`);
  }
}

console.log(`base    = ${args.base}`);
console.log(`candidate = ${args.candidate || "(none -- characterization/reproduction mode only)"}`);
console.log(`sizes   = ${SIZES.join(", ")}`);
console.log(`styles  = ${STYLES.join(", ")}, maps=off, quiet=true, warmups=${WARMUPS}, reps=${REPS}`);
console.log("");

// Semantic control, independent of size/style: the affected pattern's
// final CSS must exactly equal the declarations-only pattern's CSS for
// every size (the empty rules contribute nothing to output).
for (const n of SIZES) {
  const a = compileInChild(args.base, "expanded", affected(n));
  const d = compileInChild(args.base, "expanded", declarationsOnly(n));
  check(a.css === d.css, `n=${n}: affected CSS === declarations-only CSS (base)`);
}
console.log("");

const results = { affected: {}, declarationsOnly: {}, emptyRulesOnly: {}, oneVisibleSiblingThenDeclarations: {} };

for (const style of STYLES) {
  for (const n of SIZES) {
    const cases = {
      affected: affected(n),
      declarationsOnly: declarationsOnly(n),
      emptyRulesOnly: emptyRulesOnly(n),
      oneVisibleSiblingThenDeclarations: oneVisibleSiblingThenDeclarations(n),
    };
    for (const [caseName, source] of Object.entries(cases)) {
      const timed = timeBoth(source, style);
      results[caseName][`${style}:${n}`] = timed;

      const baseMedian = median(timed.base.ms);
      let line = `${caseName.padEnd(34)} style=${style.padEnd(10)} n=${n}: base=${baseMedian.toFixed(2)}ms src=${source.length}B out=${timed.base.css.length}B`;
      if (args.candidate) {
        const candMedian = median(timed.candidate.ms);
        const speedup = baseMedian / candMedian;
        line += ` candidate=${candMedian.toFixed(2)}ms speedup=${speedup.toFixed(2)}x`;
        check(
          timed.base.css === timed.candidate.css,
          `${caseName} style=${style} n=${n}: base CSS === candidate CSS`
        );
      }
      console.log(line);
    }
  }
  console.log("");
}

// Growth-shape check on `affected`: base should show worse-than-linear
// (roughly quadratic) growth from 4k->8k, reproducing the finding.
{
  const baseAt4k = median(results.affected[`expanded:4000`].base.ms);
  const baseAt8k = median(results.affected[`expanded:8000`].base.ms);
  const baseGrowth = baseAt8k / baseAt4k;
  console.log(`base affected 4k->8k growth (expanded): ${baseGrowth.toFixed(2)}x`);
  check(baseGrowth > 2.7, `base reproduces worse-than-linear 4k->8k growth (>2.7x, got ${baseGrowth.toFixed(2)}x)`);
}

if (args.candidate) {
  // Acceptance thresholds from Plan 155's Done criteria.
  const candAt4k = median(results.affected[`expanded:4000`].candidate.ms);
  const candAt8k = median(results.affected[`expanded:8000`].candidate.ms);
  const candGrowth = candAt8k / candAt4k;
  console.log(`candidate affected 4k->8k growth (expanded): ${candGrowth.toFixed(2)}x`);
  check(candGrowth <= 2.7, `candidate 4k->8k growth <= 2.7x (got ${candGrowth.toFixed(2)}x)`);

  const baseAt8k = median(results.affected[`expanded:8000`].base.ms);
  const speedup8k = baseAt8k / candAt8k;
  console.log(`candidate speedup at 8k affected (expanded): ${speedup8k.toFixed(2)}x`);
  check(speedup8k >= 2, `candidate is >= 2x faster than base at n=8000 affected (got ${speedup8k.toFixed(2)}x)`);

  // Controls must not regress by more than 5% in either direction of noise.
  // Below ~1ms absolute, timer/scheduler jitter alone routinely swings a
  // relative comparison past 5% either way regardless of REPS -- these are
  // reported for visibility but don't fail the gate.
  const NOISE_FLOOR_MS = 1;
  for (const caseName of ["declarationsOnly", "emptyRulesOnly", "oneVisibleSiblingThenDeclarations"]) {
    for (const style of STYLES) {
      for (const n of SIZES) {
        const timed = results[caseName][`${style}:${n}`];
        const b = median(timed.base.ms);
        const c = median(timed.candidate.ms);
        const regressionPct = (c / b - 1) * 100;
        const label = `${caseName} style=${style} n=${n}: candidate within 5% of base (${regressionPct.toFixed(1)}%, base=${b.toFixed(2)}ms)`;
        if (b < NOISE_FLOOR_MS) {
          console.log(`info (below ${NOISE_FLOOR_MS}ms noise floor, not gated): ${label}`);
        } else {
          check(regressionPct < 5, label);
        }
      }
    }
  }
}

console.log("");
if (failures > 0) {
  console.error(`${failures} check(s) FAILED`);
  process.exit(1);
}
console.log("ALL CHECKS PASSED");
