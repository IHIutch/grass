import { fork, spawnSync } from "node:child_process";
import { lstatSync, mkdtempSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { sha256 } from "./build.mjs";
import { compareMetric, summarize, validateMetric } from "./report.mjs";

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

const CSS_NAME = "out.css";
const MAP_NAME = CSS_NAME + ".map";

// Use sibling directories at the same depth so relative source URLs stay
// identical. No invocation can inherit a previous write. The suite removes
// the whole fixture after both modes finish, outside the timed intervals.
function fileDestination(work) {
  const dir = mkdtempSync(join(work, "output-"));
  return { css: join(dir, CSS_NAME), map: join(dir, MAP_NAME) };
}

const STDOUT = {
  flags: ["--no-source-map"],
  destination: () => null,
  expectedCss: css => css,
  checkMap(map) {
    if (map) throw new Error("Unexpected map with --no-source-map");
  },
};
const CSS_FILE = { ...STDOUT, destination: fileDestination };

// Check the structure emitted by Grass for these nonempty projects.
// The comparison below uses the original bytes, never reserialized JSON.
function validateMapStructure(bytes) {
  const map = JSON.parse(bytes);
  if (map?.version !== 3) throw new Error("Expected a version 3 source map");
  const strings = values => Array.isArray(values) && values.every(v => typeof v === "string");
  if (!strings(map.sources) || !map.sources.length) throw new Error("Invalid source map sources");
  if (!strings(map.names)) throw new Error("Invalid source map names");
  if (typeof map.mappings !== "string" || !/^[A-Za-z0-9+/,;]+$/.test(map.mappings) ||
      !/[A-Za-z0-9+/]/.test(map.mappings)) throw new Error("Invalid source map mappings");
}

const MAPPED_FILE = {
  flags: [],
  destination: fileDestination,
  expectedCss: css => Buffer.concat([css, Buffer.from(`\n/*# sourceMappingURL=${MAP_NAME} */\n`)]),
  checkMap(map, expected, preflight) {
    if (!map) throw new Error("Missing source map");
    if (preflight) validateMapStructure(map);
    if (expected && !expected.equals(map)) throw new Error("Serialized source map changed");
  },
};

function invocation(work, mode, args) {
  const output = mode.destination(work);
  return { args: output ? [...args, output.css] : args, output };
}

function collectOutput(result, output) {
  // A malformed file must not prevent collection of its sibling or the
  // other CLI's outcome. Only these two paths in the scratch tree are ours.
  const outputErrors = [];
  function readOutput(path) {
    try {
      const stat = lstatSync(path, { throwIfNoEntry: false });
      if (!stat) return null;
      if (!stat.isFile()) throw new Error("Expected a regular file at " + path);
      return readFileSync(path);
    } catch (error) {
      outputErrors.push(error.message);
      return null;
    }
  }
  const css = output ? readOutput(output.css) : result.stdout;
  const map = output ? readOutput(output.map) : null;
  return { result, css, map, output, outputErrors };
}

function validateOutput({ result, css, map, output, check, outputErrors }, reference, { preflight }) {
  if (outputErrors.length) throw new Error(outputErrors.join(", "));
  if (reference.css) {
    const matches = css?.equals(reference.css) ?? false;
    if (check) check.matchesReference = matches;
    if (!matches) throw new Error("CSS differs from " + (reference.synthetic ? "base" : "Dart Sass"));
  } else if (!css) throw new Error("Missing CSS output");
  if (output && result.stdout.length) throw new Error("Unexpected CLI stdout");
  reference.mode.checkMap(map, reference.map, preflight);
}

function validateQuiet(result, { output, reference }) {
  if (result.stderr.length) throw new Error("CLI diagnostics changed");
  validateOutput(collectOutput(result, output), reference, { preflight: false });
}

function timed(command) {
  const { binary, args, repo, counters } = command;
  const stats = join(counters, "time.txt");
  const mac = process.platform === "darwin";
  const flags = mac ? ["-l"] : ["-f", "%M"];
  const result = run("/usr/bin/time", [...flags, "-o", stats, binary, ...args], repo);
  validateQuiet(result, command);
  const text = readFileSync(stats, "utf8");
  const rssBytes = mac ? Number(text.match(/(\d+)\s+maximum resident set size/)?.[1]) : Number(text) * 1024;
  const instructions = mac ? Number(text.match(/(\d+)\s+instructions retired/)?.[1]) : null;
  return { cliMs: result.cliMs, rssBytes, instructions };
}

// Hosted Linux runners lack hardware counters. Collect Cachegrind's dynamic
// instruction count separately so instrumentation never enters wall or RSS samples.
function count(command) {
  const { binary, args, repo, counters } = command;
  const file = join(counters, "cachegrind.out");
  const result = run("valgrind", ["--tool=cachegrind", "--cache-sim=no", "--quiet",
    "--log-file=" + join(counters, "valgrind.log"), "--cachegrind-out-file=" + file, binary, ...args], repo);
  validateQuiet(result, command);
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
// options without --quiet, including file output when requested.
function capture(binary, { args, output }, repo) {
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

function revisionLabel(builds, role) {
  return `${role} ${builds[role].revision}`;
}

async function measureMode(session, record, mode) {
  const { builds, fixture: { entry, repo, paths } } = session;
  const loadPaths = paths.flatMap(p => ["-I", p]);
  const options = outputMode => ["--style=expanded", ...outputMode.flags, ...loadPaths];
  const args = [entry, ...options(mode)];
  function preflight(build) {
    try {
      return capture(build.cli.path, invocation(session.work, mode, args), repo);
    } catch (error) {
      return { check: { error: error.message } };
    }
  }
  const base = preflight(builds.base);
  const candidate = preflight(builds.candidate);
  record.checks = { base: base.check, candidate: candidate.check };
  // The Dart Sass bytes are independent of either Grass mode's success.
  let dartFailure;
  let css = record.synthetic && base.check.status === 0 ? base.css : null;
  if (!record.synthetic) {
    try {
      session.dartCss ??= run("npx", ["-y", "sass@" + DART_SASS, ...options(STDOUT), entry], repo).stdout;
      css = mode.expectedCss(session.dartCss);
    } catch (error) {
      dartFailure = `Dart Sass ${DART_SASS} preflight failed: ${error.message}`;
    }
  }
  record.cssHash = css && sha256(css);
  const reference = { css, mode, synthetic: record.synthetic };
  const errors = [];
  for (const [role, actual] of Object.entries({ base, candidate })) {
    const { check } = actual;
    const failure = revisionLabel(builds, role) + " preflight failed: ";
    if (check.error || check.status !== 0) {
      errors.push(failure + (check.error ?? "exit " + (check.status ?? check.signal)));
      continue;
    }
    try {
      validateOutput(actual, reference, { preflight: true });
    } catch (error) {
      errors.push(failure + error.message);
    }
  }
  // Only compare valid outputs. These checks need no Dart Sass reference.
  if (!errors.length) {
    const revisions = ["base", "candidate"].map(role => revisionLabel(builds, role)).join(" and ");
    // Intended warning changes land between the revisions of a full comparison,
    // so report them there. A PR must not change diagnostics unnoticed.
    if (!candidate.result.stderr.equals(base.result.stderr)) {
      if (session.config.routine) errors.push("CLI preflight diagnostics differ between " + revisions);
      else record.diagnosticsDiffer = true;
    }
    if (base.map && !base.map.equals(candidate.map)) {
      errors.push("Serialized source map bytes differ in preflight between " + revisions);
    }
  }
  if (dartFailure) errors.push(dartFailure);
  if (errors.length) throw new Error(errors.join(", "));
  reference.map = base.map;
  record.diagnosticsHash = sha256(base.result.stderr);
  await measurePairs(session, record, args, reference);
}

export async function measure(record, fixture, work, builds, workers, config) {
  const session = { fixture, work, builds, workers, config };
  if (!record.mapped) return measureMode(session, record, STDOUT);

  for (const [mode, result] of [[CSS_FILE, record], [MAPPED_FILE, record.mapped]]) {
    try {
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

  async function measureRevision(role, stage, collect) {
    const build = builds[role];
    try {
      const call = invocation(work, reference.mode, args);
      // A successful tool exit does not guarantee a fresh time or
      // Cachegrind report. Never read another invocation's counters.
      const counters = mkdtempSync(join(work, "counters-"));
      return await collect({
        binary: build.cli.path, args: [...call.args, "--quiet"], output: call.output,
        repo, counters, reference, role,
      });
    } catch (error) {
      throw new Error(`${revisionLabel(builds, role)} ${stage} failed: ${error.message}`, { cause: error });
    }
  }

  async function sample(command) {
    const metrics = timed(command);
    if (workers) {
      const native = await workers[command.role].compile(entry, paths);
      if (native.hash !== nodeHash) throw new Error("Native CSS differs from Dart Sass");
      metrics.nodeMs = native.nodeMs;
    }
    // Reject bad counters while the revision and pair are still known.
    for (const [key, value] of Object.entries(metrics)) {
      if (key === "instructions" && process.platform === "linux" && value === null) continue;
      validateMetric(key, value);
    }
    return metrics;
  }

  try {
    for (let i = 0; i < config.warmups + config.runs; i++) {
      const order = i % 2 ? roles.toReversed() : roles;
      const pair = { order };
      for (const role of order) {
        pair[role] = await measureRevision(role, `timed pair ${i + 1}`, sample);
      }
      record.samples.push(pair);
    }
  } finally {
    const completed = record.samples.length - config.warmups;
    if (completed > 0) {
      record.metrics = summarize(record.samples, config.warmups);
      if (completed < config.runs) record.partialPairs = completed;
    }
  }
  if (config.cachegrind) {
    const base = await measureRevision("base", "Cachegrind", count);
    const candidate = await measureRevision("candidate", "Cachegrind", count);
    record.metrics.instructions = compareMetric(base, candidate);
  }
}
