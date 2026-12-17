import { fork, spawnSync } from "node:child_process";
import { existsSync, readFileSync, unlinkSync } from "node:fs";
import { join } from "node:path";
import { sha256 } from "./build.mjs";
import { summarize } from "./report.mjs";

export const DART_SASS = "1.101.0";

function execute(command, args, cwd) {
  const start = performance.now();
  const result = spawnSync(command, args, { cwd, timeout: 180_000, maxBuffer: 64 * 1024 * 1024 });
  const cliMs = performance.now() - start;
  return { ...result, cliMs };
}

function run(command, args, cwd) {
  const result = execute(command, args, cwd);
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(`${command} exit ${result.status ?? result.signal} — ${result.stderr.toString().slice(-1200)}`);
  }
  return result;
}

export function startNative(path) {
  const child = fork(new URL("./native.mjs", import.meta.url), [path]);
  return {
    compile(entry, paths) {
      if (!child.connected) throw new Error("Native worker disconnected");
      return new Promise((resolve, reject) => {
        function finish(error, result) {
          clearTimeout(timer);
          child.off("exit", exited).off("message", received).off("error", finish);
          if (error) reject(error);
          else resolve(result);
        }
        const exited = () => finish(new Error("Native worker exited"));
        const received = message => finish(null, message);
        const timer = setTimeout(() => child.kill("SIGKILL"), 180_000);
        child.once("exit", exited).once("message", received).once("error", finish);
        child.send({ entry, paths });
      });
    },
    stop() { child.kill(); },
  };
}

// Consume every output before the next invocation. A missing write must
// fail even when both revisions reuse the same path for stable map URLs.
function readOutput(path) {
  const bytes = readFileSync(path);
  unlinkSync(path);
  return bytes;
}

function validate(result, reference) {
  if (result.stderr.length) throw new Error("CLI diagnostics changed");
  if (reference.output && result.stdout.length) throw new Error("Unexpected CLI stdout");
  const css = reference.output ? readOutput(reference.output) : result.stdout;
  if (!css.equals(reference.css)) throw new Error("CSS differs from Dart Sass");
  if (reference.output && !reference.map && existsSync(reference.output + ".map")) {
    throw new Error("Unexpected map with --no-source-map");
  }
  if (reference.map && !readOutput(reference.output + ".map").equals(reference.map)) {
    throw new Error("Serialized source map changed");
  }
}

function timed(binary, args, repo, work, reference) {
  const stats = join(work, "time.txt");
  const mac = process.platform === "darwin";
  const flags = mac ? ["-l"] : ["-f", "%M"];
  const result = run("/usr/bin/time", [...flags, "-o", stats, binary, ...args], repo);
  validate(result, reference);
  const text = readFileSync(stats, "utf8");
  const rssBytes = mac ? Number(text.match(/(\d+)\s+maximum resident set size/)?.[1]) : Number(text) * 1024;
  const instructions = mac ? Number(text.match(/(\d+)\s+instructions retired/)?.[1]) : null;
  return { cliMs: result.cliMs, rssBytes, instructions };
}

// Hosted Linux runners lack hardware counters. Collect Cachegrind's dynamic
// instruction count separately so instrumentation never enters wall or RSS samples.
function count(binary, args, repo, work, reference) {
  const file = join(work, "cachegrind.out");
  const result = run("valgrind", ["--tool=cachegrind", "--cache-sim=no", "--quiet",
    "--log-file=" + join(work, "valgrind.log"), "--cachegrind-out-file=" + file, binary, ...args], repo);
  validate(result, reference);
  return cachegrindInstructions(readFileSync(file, "utf8"));
}

export function cachegrindInstructions(text) {
  const events = text.match(/^events:\s+(.+)$/m)?.[1].trim().split(/\s+/);
  const totals = text.match(/^summary:\s+(.+)$/m)?.[1].trim().split(/\s+/);
  const n = Number(totals?.[events?.indexOf("Ir")]);
  if (!Number.isSafeInteger(n) || n <= 0) throw new Error("Missing Cachegrind instruction count");
  return n;
}

// Capture both revisions before checking either one. Use the timed CLI's
// exact arguments without --quiet, including the file destination if any.
function capture(binary, args, repo, output) {
  const result = execute(binary, args, repo);
  const file = path => existsSync(path) ? readOutput(path) : null;
  const css = output ? file(output) : result.stdout;
  const map = output ? file(output + ".map") : null;
  const check = {
    status: result.status, signal: result.signal, error: result.error?.message,
    stderr: result.stderr?.toString() ?? "", cssHash: css && sha256(css),
  };
  if (output) check.mapHash = map && sha256(map);
  return { result, css, map, check };
}

async function measureMode(session, record, options, output, mappedCss) {
  const { builds, fixture: { entry, repo } } = session;
  const args = [entry, ...options];
  if (output) args.push(output);
  const base = capture(builds.base.cli.path, args, repo, output);
  const candidate = capture(builds.candidate.cli.path, args, repo, output);
  record.checks = { base: base.check, candidate: candidate.check };
  const css = mappedCss ?? (record.synthetic ? base.css :
    run("npx", ["-y", "sass@" + DART_SASS, ...options, entry], repo).stdout);
  record.cssHash = css && sha256(css);
  const errors = [];
  for (const [role, { result, check, map, css: actual }] of Object.entries({ base, candidate })) {
    if (check.error || check.status !== 0) {
      errors.push(role + " " + (check.error ?? "exit " + (check.status ?? check.signal)));
      continue;
    }
    if (output && result.stdout.length) errors.push("Unexpected CLI stdout for " + role);
    if (css && (!record.synthetic || base.check.status === 0)) {
      check.matchesReference = actual?.equals(css) ?? false;
      if (!check.matchesReference) {
        errors.push(role + " CSS differs from " + (record.synthetic ? "base" : "Dart Sass"));
      }
    }
    if (mappedCss && (!map || !JSON.parse(map).mappings)) errors.push("Missing or empty source map for " + role);
    if (!mappedCss && map) errors.push("Unexpected map with --no-source-map for " + role);
  }
  if (errors.length) throw new Error(errors.join(", "));
  if (!candidate.result.stderr.equals(base.result.stderr)) throw new Error("CLI diagnostics changed");
  if (mappedCss && !candidate.map.equals(base.map)) throw new Error("Serialized source map changed");
  record.diagnosticsHash = sha256(base.result.stderr);
  await measurePairs(session, record, args, { css, output, map: base.map });
  return css;
}

export async function measure(record, fixture, work, builds, workers, config) {
  const session = { fixture, work, builds, workers, config };
  const paths = fixture.paths.flatMap(p => ["-I", p]);
  const output = config.sourceMaps && !record.synthetic ? join(work, "out.css") : undefined;
  const options = ["--style=expanded", "--no-source-map", ...paths];
  const css = await measureMode(session, record, options, output);
  if (!output) return;

  // File output enables external maps by default. Keep both the output
  // filename and the directory identical across revisions and modes.
  const mapped = { name: record.name, samples: [] };
  record.mapped = mapped;
  const expected = Buffer.concat([css, Buffer.from("\n/*# sourceMappingURL=out.css.map */\n")]);
  try {
    await measureMode(session, mapped, ["--style=expanded", ...paths], output, expected);
  } catch (error) {
    // Preserve the completed maps-off measurement on this project.
    mapped.error = error.message;
  }
}

async function measurePairs(session, record, options, reference) {
  const { fixture, work, builds, workers, config } = session;
  const { repo, entry, paths } = fixture;
  const roles = ["base", "candidate"];
  const { css } = reference;
  const nodeHash = sha256(css.at(-1) === 10 ? css.subarray(0, -1) : css);
  const args = [...options, "--quiet"];
  for (let i = 0; i < config.warmups + config.runs; i++) {
    const order = i % 2 ? roles.toReversed() : roles;
    const pair = { order };
    for (const role of order) {
      pair[role] = timed(builds[role].cli.path, args, repo, work, reference);
      if (workers) {
        const native = await workers[role].compile(entry, paths);
        if (native.hash !== nodeHash) throw new Error(role + " native CSS differs from Dart Sass");
        pair[role].nodeMs = native.nodeMs;
      }
    }
    record.samples.push(pair);
  }
  record.metrics = summarize(record.samples, config.warmups);
  if (config.cachegrind) {
    const base = count(builds.base.cli.path, args, repo, work, reference);
    const candidate = count(builds.candidate.cli.path, args, repo, work, reference);
    record.metrics.instructions = { base, candidate, percent: 100 * (candidate - base) / base };
  }
}
