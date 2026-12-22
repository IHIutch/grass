import { execFileSync } from "node:child_process";
import { prepareProject } from "./fixtures.mjs";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { cachegrindInstructions, measure } from "./measure.mjs";
import { sha256 } from "./build.mjs";
import { aggregate, finishReport, markdown, regressions, summarize, validateMetric } from "./report.mjs";
import { compare, projectRecord, ROUTINE_PROJECTS } from "./suite.mjs";

function pair(base, candidate) {
  return { base: { instructions: base }, candidate: { instructions: candidate } };
}

test("Linux CI reads the instruction column and rejects incomplete counts", () => {
  assert.equal(cachegrindInstructions("events: Ir\nsummary: 5000000000\n"), 5000000000);
  assert.equal(cachegrindInstructions("events: Dr Ir\nsummary: 1 12345\n"), 12345);
  assert.throws(() => cachegrindInstructions("events: Dr\nsummary: 32"), /Missing/);
  assert.throws(() => cachegrindInstructions("events: Ir\n"), /Missing/);
});

test("discard warmups and average the middle two samples", () => {
  const result = summarize([pair(1, 1), pair(90, 102), pair(110, 100)], 1);
  assert.deepEqual(result.instructions, { base: 100, candidate: 101, percent: 1 });
  assert.throws(() => summarize([pair(0, 1)], 0), /Invalid metric/);
  assert.deepEqual(summarize([pair(null, null)], 0), {});
});

test("reject invalid timing counters before recording the pair", () => {
  for (const key of ["rssBytes", "instructions", "cliMs", "nodeMs"]) {
    for (const value of [0, -1, NaN, Infinity, undefined]) {
      assert.throws(() => validateMetric(key, value), { message: "Invalid metric " + key });
    }
  }
});

test("a large project gain cannot hide a small project's regression", () => {
  const row = (name, base, candidate) => ({ name, metrics: summarize([pair(base, candidate)], 0) });
  const records = [row("small", 100, 102), row("large", 900, 810),
    { ...row("control", 100, 101), synthetic: true }];
  assert.deepEqual(aggregate(records).instructions, {
    medianPercent: -4, totalPercent: -8.8, worst: "small", worstPercent: 2,
  });
  assert.deepEqual(regressions(records), [records[0]]);
});

test("report base and candidate medians in measured units, preserving the instruction gate", () => {
  const builds = { base: { revision: "abc" }, candidate: { revision: "def" } };
  const records = [{
    name: "project",
    metrics: summarize([{
      base: { instructions: 1000000.5, cliMs: 10, rssBytes: 1572864, nodeMs: 2.125 },
      candidate: { instructions: 1020000, cliMs: 9.25, rssBytes: 2097152, nodeMs: 1.25 },
    }], 0),
  }];
  const summary = aggregate(records);
  assert.ok(!("totalPercent" in summary.rssBytes));
  const text = markdown({ builds, records, summary, counter: "retired instructions" });
  assert.match(text, /Base → candidate/);
  assert.match(text, /CLI time \(ms\).*Peak RSS \(MiB\).*Warm Node \(ms\)/);
  const template = readFileSync(new URL("../../.github/pull_request_template.md", import.meta.url), "utf8");
  const header = text.split("\n").find(line => line.startsWith("| Project |"));
  assert.ok(template.includes(header), "PR template must use the report's metric columns");
  assert.ok(text.includes("| project | 1,000,000.5 → 1,020,000 | 10.000 → 9.250 | 1.500 → 2.000 | 2.125 → 1.250 |"));
  assert.ok(text.includes("| Project totals | 1,000,000.5 → 1,020,000 | 10.000 → 9.250 | n/a | 2.125 → 1.250 |"));
  assert.match(text, /Review required.*project exceeded the 1% instruction threshold/);
  assert.doesNotMatch(text, /\d+\.\d+%/);
});

test("summarize project changes in raw units and exclude the synthetic control", () => {
  const builds = { base: { revision: "abc" }, candidate: { revision: "def" } };
  const row = (name, base, candidate) => ({
    name, metrics: summarize([{ base: { cliMs: base }, candidate: { cliMs: candidate } }], 0),
  });
  const records = [row("small", 1, 2), row("large", 100, 103), row("medium", 50, 40),
    { ...row("control", 5, 500), synthetic: true }];
  const summary = aggregate(records);
  assert.equal(summary.cliMs.worst, "small");
  assert.equal(summary.cliMs.totalPercent, 100 * (145 - 151) / 151);
  const text = markdown({ builds, records, summary, counter: "unavailable" });
  assert.ok(text.includes("| control (synthetic) | n/a | 5.000 → 500.000 | n/a | n/a |"));
  assert.ok(text.includes("| Project totals | n/a | 151.000 → 145.000 | n/a | n/a |"));
  assert.ok(text.includes("| Median project change | n/a | +1.000 | n/a | n/a |"));
  assert.match(text, /CLI time.*large.*\+3.000 ms/);
  assert.doesNotMatch(text, /%|NaN/);
});

test("a failed fixture suppresses the aggregate", () => {
  const records = [{ name: "failed", error: "CSS mismatch" }];
  const summary = aggregate(records);
  assert.equal(summary, null);
  const text = markdown({ builds: { base: {}, candidate: {} }, records, summary });
  assert.match(text, /ERROR/);
  assert.doesNotMatch(text, /Median project change|Project totals|Largest increases/);
});

test("reject mismatched compilers and accidental binary reuse", async () => {
  const base = { rustc: "one", cli: { path: "grass" } };
  const run = candidate => compare({ config: { routine: true }, builds: { base, candidate } });
  await assert.rejects(run({ rustc: "two" }), /Toolchains differ/);
  await assert.rejects(run(base), /Reused build path/);
});

function fakeCommands(t) {
  const dir = mkdtempSync(join(tmpdir(), "grass-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const script = (name, body) => {
    const path = join(dir, name);
    writeFileSync(path, "#!/bin/sh\n" + body + "\n", { mode: 0o755 });
    return { revision: name, cli: { path } };
  };
  script("npx", "echo css");
  const path = process.env.PATH;
  process.env.PATH = dir + ":" + path;
  t.after(() => { process.env.PATH = path; });
  return { dir, script };
}

test("an invalid worker time identifies the revision and retains earlier valid pairs", async t => {
  const { dir, script } = fakeCommands(t);
  const builds = { base: script("abc", "echo css"), candidate: script("def", "echo css") };
  const record = { samples: [] };
  const worker = (...times) => ({ compile: () => ({ hash: sha256("css"), nodeMs: times.shift() }) });
  const workers = { base: worker(1, 1), candidate: worker(2, NaN) };
  await assert.rejects(measure(record, { repo: dir, paths: [], entry: "entry" }, dir,
    builds, workers, { warmups: 0, runs: 3 }), /candidate def timed pair 2 failed: Invalid metric nodeMs/);
  assert.equal(record.samples.length, 1);
  assert.equal(record.partialPairs, 1);
  assert.deepEqual(record.metrics.nodeMs, { base: 1, candidate: 2, percent: 100 });
});

test("check diagnostics, exit status and every timed output", async t => {
  const { dir, script } = fakeCommands(t);
  const base = script("base", "echo css");
  async function run(body) {
    const candidate = script("candidate", body);
    return measure({ synthetic: true, samples: [] }, { repo: dir, paths: [], entry: "entry" },
      dir, { base, candidate }, null, { routine: true, warmups: 1, runs: 1 });
  }
  for (const code of [0, 3]) {
    const record = { samples: [] };
    const failing = script("bad-base", "echo old >&2; exit 42");
    const candidate = script("candidate", "echo new >&2; echo css; exit " + code);
    await assert.rejects(measure(record, { repo: dir, paths: [], entry: "entry" },
      dir, { base: failing, candidate }, null, { warmups: 1, runs: 1 }), /exit 42/);
    assert.equal(record.checks.base.status, 42);
    assert.equal(record.checks.base.stderr, "old\n");
    assert.equal(record.checks.candidate.status, code);
    assert.equal(record.checks.candidate.stderr, "new\n");
    if (!code) assert.equal(record.checks.candidate.matchesReference, true);
    assert.deepEqual(record.samples, []);
    assert.equal(record.metrics, undefined);
  }
  const mismatch = { samples: [] };
  await assert.rejects(measure(mismatch, { repo: dir, entry: "entry", paths: [] }, dir,
    { base: script("wrong", "echo wrong"), candidate: base }, null, {}), /base wrong preflight failed: CSS differs/);
  assert.equal(mismatch.checks.base.matchesReference, false);
  assert.equal(mismatch.checks.candidate.matchesReference, true);
  assert.deepEqual(mismatch.samples, []);
  await assert.rejects(run("echo css; echo warning >&2"), /diagnostics/);
  await assert.rejects(run("exit 2"), /exit 2/);
  await assert.rejects(run('case " $* " in *" --quiet "*) echo changed;; *) echo css;; esac'), /CSS differs/);
});

test("changed diagnostics fail a PR run, while a full run reports them and keeps measuring", async t => {
  const { dir, script } = fakeCommands(t);
  const warn = text => `case " $* " in *" --quiet "*) ;; *) printf '${text}' >&2;; esac`;
  async function run(routine, body = "echo css") {
    const config = { routine, warmups: 0, runs: 1 };
    const builds = { base: script("abc", warn("old\\n") + "; echo css"),
      candidate: script("def", warn("new\\ntext\\n") + "; " + body) };
    // Both CLIs share one Node result because only their stderr differs.
    const worker = { compile: () => ({ hash: sha256("css"), nodeMs: 1 }) };
    const record = projectRecord({ name: "project" }, config);
    try {
      await measure(record, { repo: dir, paths: [], entry: "entry" }, dir, builds,
        routine ? null : { base: worker, candidate: worker }, config);
    } catch (error) {
      record.error = error.message;
    }
    return { record, ...finishReport({ config, builds, records: [record] }) };
  }

  const pr = await run(true);
  assert.equal(pr.failed, true);
  assert.match(pr.record.error, /preflight diagnostics differ between base abc and candidate def/);
  assert.deepEqual(pr.record.samples, []);
  assert.match(pr.text, /project \*\*ERROR\*\* \| n\/a/);

  const full = await run(false);
  assert.equal(full.record.error, undefined);
  assert.equal(full.record.samples.length, 1);
  assert.equal(full.record.checks.base.stderr, "old\n");
  assert.equal(full.record.checks.candidate.stderr, "new\ntext\n");
  assert.match(full.text, /\| project \(diagnostics differ\) \| .* → /);
  assert.match(full.text, /\*\*Diagnostics differ\*\* — project printed 1 → 2 lines/);
  assert.match(full.text, /Project totals/);
  assert.doesNotMatch(full.text, /ERROR|Incomplete/);

  for (const routine of [true, false]) {
    const css = await run(routine, "echo wrong");
    assert.equal(css.failed, true);
    assert.match(css.record.error, /candidate def preflight failed: CSS differs/);
  }
});

test("dirty, staged and untracked files cannot change a pinned fixture", t => {
  const dir = mkdtempSync(join(tmpdir(), "grass-cache-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const cache = join(dir, "fixture");
  const git = (...args) => execFileSync("git", ["-C", cache, ...args], { encoding: "utf8" }).trim();
  mkdirSync(cache);
  git("init", "-q");
  const input = join(cache, "input.scss");
  writeFileSync(input, "pinned");
  git("add", ".");
  git("-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "-qm", "pin");
  const project = { name: "fixture", commit: git("rev-parse", "HEAD"), entry: "input.scss" };
  writeFileSync(input, "staged");
  git("add", ".");
  writeFileSync(input, "dirty");
  writeFileSync(join(cache, "_override.scss"), "shadow");
  const { repo, entry } = prepareProject(project, join(dir, "work"), false, dir);
  assert.equal(readFileSync(entry, "utf8"), "pinned");
  assert.ok(!existsSync(join(repo, "_override.scss")));
  assert.equal(readFileSync(input, "utf8"), "dirty");
  assert.equal(git("show", ":input.scss"), "staged");
});

test("the local gate validates pinned checkouts and falls back without Node.js", t => {
  const dir = mkdtempSync(join(tmpdir(), "grass-resolve-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const cache = join(dir, "bench/real-world/.cache/bootstrap");
  const fetched = join(dir, "bench/fixtures/fetched/bootstrap");
  const manifest = join(dir, "bench/real-world/manifest.json");
  mkdirSync(join(cache, "scss"), { recursive: true });
  writeFileSync(join(cache, "scss/bootstrap.scss"), "pinned");
  const git = (...args) => execFileSync("git", ["-C", cache, ...args], { encoding: "utf8" }).trim();
  git("init", "-q");
  git("add", ".");
  git("-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "-qm", "pin");
  git("clone", "-q", cache, fetched);
  // Limit the resolver to the legacy gate's prerequisites, even on Node CI.
  const bin = join(dir, "bin");
  mkdirSync(bin);
  execFileSync("bash", ["-c", 'for tool in bash dirname git python3; do ln -s "$(command -v "$tool")" "$1/$tool"; done',
    "bash", bin]);
  const resolveRoot = commit => {
    writeFileSync(manifest, JSON.stringify({ projects: [{ name: "bootstrap", commit }] }));
    return execFileSync("bash", ["-c", 'source "$1"; REPO_ROOT="$2"; unset PERF_FIXTURE_DIR; resolve_fixture_root bootstrap',
      "bash", join(import.meta.dirname, "../fixtures/resolve.sh"), dir],
      { encoding: "utf8", stdio: "pipe", env: { ...process.env, PATH: bin } }).trim();
  };
  const head = git("rev-parse", "HEAD");
  assert.equal(resolveRoot(head), cache);
  writeFileSync(join(cache, "scss/bootstrap.scss"), "modified");
  assert.equal(resolveRoot(head), fetched);
  git("-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "-qam", "stale");
  assert.equal(resolveRoot(head), fetched);
  writeFileSync(join(fetched, "scss/bootstrap.scss"), "also modified");
  assert.throws(() => resolveRoot(head), /modified or stale/);

  const legacy = join(dir, "bench/fixtures");
  mkdirSync(join(legacy, "bootstrap-bench/scss"), { recursive: true });
  writeFileSync(join(legacy, "bootstrap-bench/scss/bootstrap.scss"), "legacy");
  assert.equal(resolveRoot(head), legacy);
  rmSync(fetched, { recursive: true });
  assert.equal(resolveRoot(head), legacy);
  git("clone", "-q", cache, fetched);
  git("-C", fetched, "checkout", "-q", "--detach", head);
  rmSync(cache, { recursive: true });
  assert.equal(resolveRoot(head), fetched);
  writeFileSync(join(fetched, "scss/bootstrap.scss"), "modified");
  assert.equal(resolveRoot(head), legacy);
});

test("retrying a failed initial fetch completes checkout and preserves later edits", t => {
  const dir = mkdtempSync(join(tmpdir(), "grass-retry-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const origin = join(dir, "origin");
  const cache = join(dir, "cache");
  const source = join(origin, "input.scss");
  const cached = join(cache, "fixture/input.scss");
  const git = (...args) => execFileSync("git", ["-C", origin, ...args], { encoding: "utf8" }).trim();
  mkdirSync(origin);
  git("init", "-q");
  writeFileSync(source, "pinned");
  git("add", ".");
  git("-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "-qm", "pin");
  const project = { name: "fixture", entry: "input.scss", git: origin, commit: "0".repeat(40) };
  const prepare = work => prepareProject(project, join(dir, work), false, cache);
  assert.throws(() => prepare("first"), /unavailable/);
  assert.equal(existsSync(cached), false);
  project.commit = git("rev-parse", "HEAD");
  assert.equal(readFileSync(prepare("retry").entry, "utf8"), "pinned");
  assert.equal(readFileSync(cached, "utf8"), "pinned");
  writeFileSync(cached, "local edit");
  assert.equal(readFileSync(prepare("again").entry, "utf8"), "pinned");
  assert.equal(readFileSync(cached, "utf8"), "local edit");
});

test("the PR template and the local gate cover every routine project", () => {
  const read = path => readFileSync(new URL("../../" + path, import.meta.url), "utf8");
  const rows = [...read(".github/pull_request_template.md").matchAll(/^\| (\w+) \| \| /gm)];
  assert.deepEqual(rows.map(row => row[1].toLowerCase()), ROUTINE_PROJECTS);
  const all = read("bench/scripts/perf.sh").match(/WORKLOAD_ARG" = all \]; then\s+kinds=\((.+)\)/)[1];
  assert.deepEqual(all.split(" "), [...ROUTINE_PROJECTS, "extend"]);
});

test("only real projects in a source map comparison get a second measurement", () => {
  const project = { name: "project" };
  assert.equal(projectRecord(project, { sourceMaps: false }).mapped, undefined);
  assert.equal(projectRecord({ ...project, synthetic: true }, { sourceMaps: true }).mapped, undefined);
  assert.deepEqual(projectRecord(project, { sourceMaps: true }).mapped, { name: "project", samples: [] });
});

test("CLI file comparisons with source maps off and on", async t => {
  const { dir, script } = fakeCommands(t);
  const sourceMap = { version: 3, sources: ["entry.scss"], names: [], mappings: "AAAA" };
  function cli(name, { mapsOn = ":", mapsOff = ":" }) {
    return script(name, `
stage=preflight
maps=on
css=
for arg do
  case "$arg" in
    --quiet) stage=timed ;;
    --no-source-map) maps=off ;;
    *.css) css="$arg" ;;
  esac
done
[ -n "$css" ] || exit 2
map="$css.map"
if [ "$maps" = off ]; then
  echo css > "$css"
  ${mapsOff}
else
  printf 'css\\n\\n/*# sourceMappingURL=%s */\\n' "\${map##*/}" > "$css"
  echo '${JSON.stringify(sourceMap)}' > "$map"
  ${mapsOn}
fi`);
  }
  async function run({ baseMapsOn, candidateMapsOn, candidateMapsOff, cachegrind = false } = {}) {
    const config = { routine: true, sourceMaps: true, warmups: 0, runs: 2, cachegrind };
    const record = projectRecord({ name: "project" }, config);
    const builds = {
      base: cli("abc", { mapsOn: baseMapsOn }),
      candidate: cli("def", { mapsOn: candidateMapsOn, mapsOff: candidateMapsOff }),
    };
    await measure(record, { repo: dir, entry: "entry", paths: [] }, dir, builds, null, config);
    return record;
  }
  const record = await run();

  await t.test("every preflight and timed invocation owns a fresh output directory", () => {
    const outputs = readdirSync(dir).filter(name => name.startsWith("output-"));
    // Two revisions, two modes, one preflight and two samples each.
    assert.equal(outputs.length, 2 * 2 * 3);
    for (const name of outputs) {
      assert.ok(readdirSync(join(dir, name)).some(file => file.endsWith(".css")));
    }
  });

  await t.test("both modes alternate the revisions and mapped hashes agree", () => {
    assert.equal(record.mapped.checks.base.mapHash, record.mapped.checks.candidate.mapHash);
    for (const mode of [record, record.mapped]) {
      assert.deepEqual(mode.samples.map(s => s.order), [["base", "candidate"], ["candidate", "base"]]);
    }
  });

  await t.test("a maps-off preflight diagnostic leaves the mapped run intact", async () => {
    const warning = await run({ candidateMapsOff: 'if [ "$stage" = preflight ]; then echo file-only >&2; fi' });
    assert.match(warning.error, /preflight diagnostics differ between base abc and candidate def/);
    assert.equal(warning.checks.base.stderr, "");
    assert.equal(warning.checks.candidate.stderr, "file-only\n");
    assert.equal(warning.checks.candidate.cssHash, record.cssHash);
    assert.deepEqual(warning.samples, []);
    assert.deepEqual(warning.mapped.checks, record.mapped.checks);
    assert.equal(warning.mapped.samples.length, 2);
  });

  await t.test("maps-off output validation applies to preflight and timed invocations", async () => {
    for (const stage of ["preflight", "timed"]) {
      const inject = command => run({ candidateMapsOff: `if [ "$stage" = ${stage} ]; then ${command}; fi` });
      assert.match((await inject("echo extra")).error, /Unexpected CLI stdout/, stage);
      assert.match((await inject('echo wrong > "$css"')).error, /CSS differs/, stage);
      assert.match((await inject('echo stray > "$map"')).error, /Unexpected map/, stage);
    }
  });

  await t.test("a timed maps-off exit identifies the revision and isolates partial output", async () => {
    const aborted = await run({ candidateMapsOff: 'if [ "$stage" = timed ]; then mkdir "$map"; exit 7; fi' });
    assert.match(aborted.error, /candidate def timed pair 1 failed: .*exit 7/);
    assert.equal(aborted.mapped.samples.length, 2);
  });

  await t.test("mapped preflight rejects differences in CSS, diagnostics and serialized bytes", async () => {
    const changed = await run({ candidateMapsOn: 'echo changed > "$css"' });
    assert.match(changed.mapped.error, /candidate def preflight failed: CSS differs/);
    assert.match((await run({ candidateMapsOn: 'echo warning >&2' })).mapped.error, /diagnostics/);
    const different = await run({ candidateMapsOn: 'echo >> "$map"' });
    assert.match(different.mapped.error, /Serialized source map bytes differ in preflight between base abc and candidate def/);
  });

  await t.test("timed map changes and missing files identify the failing revision", async () => {
    const changed = await run({ candidateMapsOn: 'if [ "$stage" = timed ]; then echo >> "$map"; fi' });
    assert.match(changed.mapped.error, /candidate def timed pair 1 failed: Serialized source map/);
    assert.deepEqual(changed.mapped.checks, record.mapped.checks);
    const removed = await run({ baseMapsOn: 'if [ "$stage" = timed ]; then rm "$map"; fi' });
    assert.match(removed.mapped.error, /base abc timed pair 1 failed: Missing source map/);
  });

  await t.test("Cachegrind failures preserve completed timing pairs in both modes", async () => {
    script("valgrind", "exit 23");
    const counter = await run({ cachegrind: true });
    for (const mode of [counter, counter.mapped]) {
      assert.match(mode.error, /base abc Cachegrind failed: valgrind exit 23/);
      assert.equal(mode.samples.length, 2);
    }
  });

  await t.test("missing Cachegrind reports cannot reuse a count across revisions or modes", async () => {
    // Only the first invocation writes a report. All three CLIs still
    // produce correct output and exit successfully.
    script("valgrind", `
while [ "$#" -gt 0 ]; do
  case "$1" in
    --cachegrind-out-file=*) report="\${1#*=}" ;;
    --*) ;;
    *) break ;;
  esac
  shift
done
if mkdir first-counter 2>/dev/null; then
  printf 'events: Ir\\nsummary: 100\\n' > "$report"
fi
exec "$@"`);
    const counter = await run({ cachegrind: true });
    assert.match(counter.error, /candidate def Cachegrind failed: ENOENT.*cachegrind.out/);
    assert.match(counter.mapped.error, /base abc Cachegrind failed: ENOENT.*cachegrind.out/);
  });

  await t.test("a late timed failure retains the first complete measured pair", async () => {
    const { mapped } = await run({ candidateMapsOn: 'if [ "$stage" = timed ]; then mkdir once || exit 7; fi' });
    assert.match(mapped.error, /candidate def timed pair 2 failed: .*exit 7/);
    assert.equal(mapped.partialPairs, 1);
    assert.deepEqual(mapped.metrics, summarize(mapped.samples, 0));
  });

  await t.test("a failed base preflight preserves both outcomes and partial CSS hashes", async () => {
    const failed = await run({
      baseMapsOn: 'echo old >&2; echo partial > "$css"; exit 42',
      candidateMapsOn: "echo new >&2",
    });
    assert.match(failed.mapped.error, /base abc preflight failed: exit 42/);
    const { base, candidate } = failed.mapped.checks;
    assert.equal(base.status, 42);
    assert.equal(base.stderr, "old\n");
    assert.equal(candidate.status, 0);
    assert.equal(candidate.stderr, "new\n");
    assert.notEqual(base.cssHash, candidate.cssHash);
    assert.equal(candidate.cssHash, record.mapped.cssHash);
    assert.deepEqual(failed.mapped.samples, []);
  });

  await t.test("a missing base map still records the candidate map hash", async () => {
    const missing = await run({ baseMapsOn: 'rm "$map"' });
    assert.match(missing.mapped.error, /base abc preflight failed: Missing source map/);
    assert.equal(missing.mapped.checks.base.mapHash, null);
    assert.equal(missing.mapped.checks.candidate.mapHash, record.mapped.checks.candidate.mapHash);
  });

  await t.test("only the revision with invalid map content fails preflight", async () => {
    const invalidMaps = [
      "broken", { mappings: "AAAA" }, { ...sourceMap, version: 2 },
      { ...sourceMap, sources: undefined }, { ...sourceMap, sources: [] },
      { ...sourceMap, names: 1 }, { ...sourceMap, mappings: [] }, { ...sourceMap, mappings: "!" },
    ];
    for (const invalid of invalidMaps) {
      const bytes = typeof invalid === "string" ? invalid : JSON.stringify(invalid);
      const command = `echo '${bytes}' > "$map"`;
      const { mapped } = await run({ baseMapsOn: command });
      assert.match(mapped.error, /^base abc preflight failed/);
      assert.doesNotMatch(mapped.error, /candidate|Serialized source map/);
      assert.equal(mapped.checks.candidate.mapHash, record.mapped.checks.candidate.mapHash);
      const badCandidate = await run({ candidateMapsOn: command });
      assert.match(badCandidate.mapped.error, /^candidate def preflight failed/);
      assert.doesNotMatch(badCandidate.mapped.error, /base abc|Serialized source map/);
    }
  });

  await t.test("identical maps without sources fail on both revisions", async () => {
    const missingSources = `echo '{"version":3,"names":[],"mappings":"AAAA"}' > "$map"`;
    const { mapped } = await run({ baseMapsOn: missingSources, candidateMapsOn: missingSources });
    assert.match(mapped.error, /base abc preflight failed: Invalid source map sources/);
    assert.match(mapped.error, /candidate def preflight failed: Invalid source map sources/);
    assert.deepEqual(mapped.samples, []);
  });

  await t.test("malformed CSS or map paths preserve the other file and both outcomes", async () => {
    for (const bad of ["base", "candidate"]) {
      for (const file of ["css", "map"]) {
        const path = file === "css" ? '"$css"' : '"$map"';
        const malformed = `rm ${path}; mkdir ${path}; echo malformed >&2`;
        const good = "echo valid >&2";
        const { mapped } = await run({
          baseMapsOn: bad === "base" ? malformed : good,
          candidateMapsOn: bad === "candidate" ? malformed : good,
        });
        assert.match(mapped.error, /Expected a regular file/);
        assert.deepEqual(mapped.samples, []);
        for (const [role, check] of Object.entries(mapped.checks)) {
          assert.equal(check.status, 0);
          assert.equal(check.stderr, role === bad ? "malformed\n" : "valid\n");
          assert.equal(check.cssHash, role === bad && file === "css" ? null : record.mapped.cssHash);
          assert.equal(check.mapHash, role === bad && file === "map" ? null : record.mapped.checks.base.mapHash);
          if (role === bad) assert.match(check.outputErrors[0], /Expected a regular file/);
          else assert.equal(check.outputErrors, undefined);
        }
      }
    }
  });

  await t.test("Dart Sass failure preserves independent errors from both Grass revisions", async subtest => {
    script("npx", "exit 23");
    subtest.after(() => script("npx", "echo css"));
    const { mapped } = await run({ baseMapsOn: "exit 7", candidateMapsOn: 'rm "$map"' });
    assert.match(mapped.error, /Dart Sass .* preflight failed: npx exit 23/);
    assert.match(mapped.error, /base abc preflight failed: exit 7/);
    assert.match(mapped.error, /candidate def preflight failed: Missing source map/);
    assert.equal(mapped.cssHash, null);
    assert.equal(mapped.checks.candidate.matchesReference, undefined);
    assert.deepEqual(mapped.samples, []);

    const changed = await run({ candidateMapsOn: 'echo warning >&2; echo >> "$map"' });
    assert.match(changed.mapped.error, /Dart Sass .* preflight failed/);
    assert.match(changed.mapped.error, /diagnostics differ between base abc and candidate def/);
    assert.match(changed.mapped.error, /Serialized source map bytes differ/);
  });
});

function mapsReport(records) {
  return { config: { sourceMaps: true }, builds: { base: {}, candidate: {} }, records };
}

test("incomplete comparisons report each mode's completed rows, worst changes and warnings", () => {
  const project = { name: "project", metrics: summarize([{ base: { cliMs: 1 }, candidate: { cliMs: 2 } }], 0) };
  const failure = { name: "project", error: "CSS mismatch" };
  const report = mapsReport([{ ...project, mapped: failure }, {
    name: "slow", metrics: summarize([pair(100, 100)], 0),
    mapped: { name: "slow", metrics: summarize([pair(100, 102)], 0) },
  }]);
  const { text, failed: rejected } = finishReport(report);
  assert.equal(rejected, true);
  const [off, on] = text.split("## Source maps on");
  assert.match(off, /\| project \| .* → /);
  assert.doesNotMatch(off, /ERROR/);
  assert.match(on, /\| project \*\*ERROR\*\* \| n\/a/);
  assert.match(on, /slow \| 100 → 102/);
  assert.match(on, /Review required.*slow exceeded/);
  assert.match(off, /Largest observed.*[\s\S]*CLI time — project/);
  assert.match(on, /Largest observed.*[\s\S]*Instructions — slow \(\+2\)/);
  assert.doesNotMatch(text, /Project totals/);
  assert.equal(report.summary, null);
  assert.equal(report.mappedSummary, null);
  const reverse = finishReport(mapsReport([{ ...failure, mapped: project }])).text.split("## Source maps on");
  assert.match(reverse[0], /project \*\*ERROR\*\* \| n\/a/);
  assert.doesNotMatch(reverse[1], /ERROR/);
  assert.match(reverse[1], /CLI time — project/);
});

test("a mapped regression alone fails the comparison", () => {
  const project = { name: "project", metrics: summarize([pair(100, 100)], 0) };
  const mapped = { name: "project", metrics: summarize([pair(100, 102)], 0) };
  const report = mapsReport([{ ...project, mapped }]);
  assert.equal(finishReport(report).failed, true);
});

test("partial medians retain instruction warnings and omit aggregates", () => {
  const metrics = summarize([pair(100, 102)], 0);
  const record = { name: "partial", metrics, partialPairs: 1, error: "timed pair 2 failed" };
  const { text, failed } = finishReport(mapsReport([{ name: "partial", metrics, mapped: record }]));
  const mapped = text.split("## Source maps on")[1];
  assert.equal(failed, true);
  assert.ok(mapped.includes("partial **ERROR** (1 measured pair) | 100 → 102"));
  assert.match(mapped, /Review required.*partial exceeded/);
  assert.doesNotMatch(text, /Project totals|Median project change/);
});

test("a fixture setup failure appears in both tables", () => {
  const report = mapsReport([]);
  const record = projectRecord({ name: "unavailable" }, report.config);
  record.error = "fixture setup failed";
  report.records.push(record);
  const row = "| unavailable **ERROR** | n/a | n/a | n/a | n/a |";
  assert.equal(finishReport(report).text.split("\n").filter(line => line === row).length, 2);
});
