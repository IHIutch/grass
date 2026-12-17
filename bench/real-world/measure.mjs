import { fork, spawnSync } from "node:child_process";
import { lstatSync, readFileSync, rmSync } from "node:fs";
import { basename, join } from "node:path";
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
function collectOutput(result, output) {
  // A malformed file must not prevent collection of its sibling or the
  // other CLI's outcome. Only these two paths in the scratch tree are ours.
  const outputErrors = [];
  function readOutput(path) {
    let bytes = null;
    try {
      const stat = lstatSync(path, { throwIfNoEntry: false });
      if (!stat) return null;
      if (!stat.isFile()) throw new Error("Expected a regular file at " + path);
      bytes = readFileSync(path);
    } catch (error) {
      outputErrors.push(error.message);
    }
    try {
      rmSync(path, { recursive: true, force: true });
    } catch (error) {
      outputErrors.push(error.message);
    }
    return bytes;
  }
  const css = output ? readOutput(output.css) : result.stdout;
  const map = output ? readOutput(output.map) : null;
  return { result, css, map, outputErrors };
}

function validateOutput({ result, css, map, check, outputErrors }, reference) {
  if (outputErrors.length) throw new Error(outputErrors.join(", "));
  if (reference.css) {
    const matches = css?.equals(reference.css) ?? false;
    if (check) check.matchesReference = matches;
    if (!matches) throw new Error("CSS differs from " + (reference.synthetic ? "base" : "Dart Sass"));
  }
  if (reference.output && result.stdout.length) throw new Error("Unexpected CLI stdout");
  if (!reference.mapped && map) throw new Error("Unexpected map with --no-source-map");
  if (reference.mapped && !map) throw new Error("Missing source map");
  if (reference.mapped && reference.map && !reference.map.equals(map)) throw new Error("Serialized source map changed");
}

function validateQuiet(result, reference) {
  if (result.stderr.length) throw new Error("CLI diagnostics changed");
  validateOutput(collectOutput(result, reference.output), reference);
}

function timed(binary, args, repo, work, reference) {
  const stats = join(work, "time.txt");
  const mac = process.platform === "darwin";
  const flags = mac ? ["-l"] : ["-f", "%M"];
  const result = run("/usr/bin/time", [...flags, "-o", stats, binary, ...args], repo);
  validateQuiet(result, reference);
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
  validateQuiet(result, reference);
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
  const actual = collectOutput(result, output);
  const { css, map, outputErrors } = actual;
  const check = {
    status: result.status, signal: result.signal, error: result.error?.message,
    stderr: result.stderr?.toString() ?? "", cssHash: css && sha256(css),
  };
  if (output) check.mapHash = map && sha256(map);
  if (outputErrors.length) check.outputErrors = outputErrors;
  return { ...actual, check };
}

const STDOUT = "stdout";
const CSS_FILE = "css-file";
const MAPPED_FILE = "mapped-file";

function outputFiles(work) {
  const css = join(work, "out.css");
  return { css, map: css + ".map" };
}

async function measureMode(session, record, mode) {
  const output = mode === STDOUT ? null : outputFiles(session.work);
  const mapped = mode === MAPPED_FILE;
  const { builds, fixture: { entry, repo, paths } } = session;
  const loadPaths = paths.flatMap(p => ["-I", p]);
  const options = ["--style=expanded", "--no-source-map", ...loadPaths];
  const args = mapped ? [entry, "--style=expanded", ...loadPaths] : [entry, ...options];
  if (output) args.push(output.css);
  const base = capture(builds.base.cli.path, args, repo, output);
  const candidate = capture(builds.candidate.cli.path, args, repo, output);
  record.checks = { base: base.check, candidate: candidate.check };
  // The Dart Sass bytes are independent of either Grass mode's success.
  let css = base.check.status === 0 ? base.css : null;
  if (!record.synthetic) {
    session.dartCss ??= run("npx", ["-y", "sass@" + DART_SASS, ...options, entry], repo).stdout;
    css = session.dartCss;
  }
  if (mapped) css = Buffer.concat([css, Buffer.from(`\n/*# sourceMappingURL=${basename(output.map)} */\n`)]);
  record.cssHash = css && sha256(css);
  const reference = { css, output, synthetic: record.synthetic, mapped, map: base.map };
  const errors = [];
  for (const [role, actual] of Object.entries({ base, candidate })) {
    const { check } = actual;
    if (check.error || check.status !== 0) {
      errors.push(role + " " + (check.error ?? "exit " + (check.status ?? check.signal)));
      continue;
    }
    try {
      validateOutput(actual, reference);
    } catch (error) {
      errors.push(role + " " + error.message);
    }
  }
  if (errors.length) throw new Error(errors.join(", "));
  if (!candidate.result.stderr.equals(base.result.stderr)) throw new Error("CLI diagnostics changed");
  if (mapped && !JSON.parse(base.map).mappings) throw new Error("Empty source map");
  record.diagnosticsHash = sha256(base.result.stderr);
  await measurePairs(session, record, args, reference);
}

export async function measure(record, fixture, work, builds, workers, config) {
  const session = { fixture, work, builds, workers, config };
  if (!config.sourceMaps || record.synthetic) return measureMode(session, record, STDOUT);

  // Both modes write the same destination and retain their own failures.
  record.mapped = { name: record.name, samples: [] };
  for (const [mode, result] of [[CSS_FILE, record], [MAPPED_FILE, record.mapped]]) {
    try {
      // A nonzero timed exit can leave partial output before validation.
      if (mode === MAPPED_FILE && record.error) {
        for (const path of Object.values(outputFiles(work))) rmSync(path, { recursive: true, force: true });
      }
      await measureMode(session, result, mode);
    } catch (error) {
      result.error = error.message;
    }
  }
}

async function measurePairs(session, record, args, reference) {
  const { fixture, work, builds, workers, config } = session;
  const { repo, entry, paths } = fixture;
  const roles = ["base", "candidate"];
  const { css } = reference;
  const nodeHash = sha256(css.at(-1) === 10 ? css.subarray(0, -1) : css);
  const quietArgs = [...args, "--quiet"];

  async function measureRevision(role, stage, collect) {
    const build = builds[role];
    try {
      return await collect(role);
    } catch (error) {
      throw new Error(`${role} ${build.revision} ${stage} failed: ${error.message}`, { cause: error });
    }
  }

  async function sample(role) {
    const metrics = timed(builds[role].cli.path, quietArgs, repo, work, reference);
    if (workers) {
      const native = await workers[role].compile(entry, paths);
      if (native.hash !== nodeHash) throw new Error("Native CSS differs from Dart Sass");
      metrics.nodeMs = native.nodeMs;
    }
    return metrics;
  }

  for (let i = 0; i < config.warmups + config.runs; i++) {
    const order = i % 2 ? roles.toReversed() : roles;
    const pair = { order };
    for (const role of order) {
      pair[role] = await measureRevision(role, `timed pair ${i + 1}`, sample);
    }
    record.samples.push(pair);
  }
  record.metrics = summarize(record.samples, config.warmups);
  if (config.cachegrind) {
    const instructions = role => count(builds[role].cli.path, quietArgs, repo, work, reference);
    const base = await measureRevision("base", "Cachegrind", instructions);
    const candidate = await measureRevision("candidate", "Cachegrind", instructions);
    record.metrics.instructions = { base, candidate, percent: 100 * (candidate - base) / base };
  }
}
