# grass benchmarking

`bench/` contains performance tooling and parity corpora. It is separate from
`ci/`, which owns spec conformance and the USWDS byte-zero gate. Source trees
are fetched at pinned commits; the extend synthetic is tracked.

## Measurement rules

- Run on a quiet machine and record a same-session control when comparing
  numbers. Do not compare absolute milliseconds across sessions.
- Published benchmark measurements run on Node 24 LTS; peak memory uses
  dart-sass's native sass-embedded binary, not the pure-JS npm `sass` CLI.
- `perf.sh compare` builds git-revision bases with the default toolchain,
  refuses unknown or mismatched rustc fingerprints, alternates base/candidate
  pairs in both orders, and reports raw `/usr/bin/time -l` instruction counts.
  It drops pair 1 as the deterministic cold-start rule and uses hyperfine
  (`--warmup 3 --runs 10`) for secondary wall medians. It has no absolute
  baseline.
- `cross-engine.mjs` preserves the old engine semantics: the native, napi,
  WASM, and sass-embedded modes use a fresh worker under hyperfine (1 warmup,
  5 runs), `wasm-string` performs one warmup followed by five in-process timed
  compiles, and `breakdown` uses two warmups plus ten timed reps per engine.
- The real-world runner interleaves each project’s two engines, performs two
  warmups and five measured runs, captures stderr to files, uses quiet machine
  output, disables source maps, and compares raw bytes with no
  canonicalization. Wall-time medians are informational rather than a
  like-for-like speed comparison; the corpus verifies byte-exact parity.

| Question | Tool |
|---|---|
| Did this compiler change regress against its base? | `perf.sh compare` |
| Does one binary compile the smoke workload? | `perf.sh quick` |
| Where do native/WASM/N-API timings differ? | `cross-engine.mjs` |
| Do N-API `compileAsync` calls scale across libuv workers? | `napi-concurrent.mjs` |
| Does the shipped WASM surface match the other engines? | `wasm-compare.mjs` |
| How did a revision change real project performance? | [real-world/compare.mjs](#compare-two-grass-revisions) |
| Do real projects still compile and match bytes? | `real-world/run.mjs` |
| Where is compiler time or memory spent? | `profile.sh` and `diagnostics/` |
| What does a cold native import graph cost on macOS? | [Filesystem calls, cache reuse and candidate construction](diagnostics/native-fs/) |
| How much can a parse session save across rebuilds? | [Edits, resolution changes and retained memory](diagnostics/parse-session/) |
| How low could a correct compile go, and how much could overlap? | [Necessary work and dependencies in five projects](diagnostics/floor/) |

## Commands

Build the release CLI first:

```sh
~/.cargo/bin/cargo build --release
```

Fetch the pinned sources, then run the base-vs-candidate gate:

```sh
bash bench/fixtures/fetch.sh all
bash bench/scripts/perf.sh compare --base "$(git merge-base HEAD origin/HEAD)" --workload all
```

The default comparison and `--workload all` include USWDS, Bootstrap, Bulma,
Tabler, Vuetify and synthetic extensions. Bulma exercises collection and argument
binding costs. Tabler catches module extension costs that the synthetic
fixture misses. Vuetify had the largest instruction increase of the pinned
projects when function results began to be reused (#139). Select a subset
with `--workload bulma,tabler`.

The [selector experiments](diagnostics/selectors/) measure lazy hashing
and cached invisibility separately, with project and invisible-sibling
controls after the CSS tree sibling cache landed.
The [CSS tree experiments](diagnostics/css-tree/) isolate parent and
position indexing from child-list storage and measure tree finalization
separately from serialization.

CI also checks live Rust allocations after warmup on successful compiles and
on failures followed by recovery. Run the same fixed inputs locally or pass a
real project to check ten compiles after three warmups. Positive net growth
fails `--check`. Without the flag the probe remains diagnostic.

```sh
cargo run --release --manifest-path fuzz/Cargo.toml --bin leak_probe -- --check
LEAK_PROBE_ENTRY=bench/fixtures/fetched/bulma/bulma.scss fuzz/target/release/leak_probe --check
```

For changing Sass variable names at a fixed URL, run the probe with
`--identifiers unique`. The [retention experiment](diagnostics/retention/)
includes stable, replay and error-recovery controls and a separate profile
of module teardown on pinned projects.

For a one-binary smoke measurement with no verdict:

```sh
bash bench/scripts/perf.sh quick
```

Fixture resolution is `PERF_FIXTURE_DIR` → the matching pinned tree in the
real-world corpus cache → fetched pinned tree → legacy tree. The local gate
skips either automatic checkout if its commit differs from the manifest
or Git reports local changes. An explicit override must contain the requested
fixture. The USWDS
workload always generates a temporary `input.scss` containing `@use "uswds";`
and compiles it through the upstream package entry; no custom benchmark entry
is committed.

### Rebuild the local Node addon

From the repository root, run this before measuring the native binding and
again after changing compiler or binding code or running `build-debug`:

```sh
(cd crates/napi && npm ci && npm run build && node test.mjs)
```

On Apple Silicon, `real-world/run.mjs`, `scripts/cross-engine.mjs`,
`scripts/wasm-compare.mjs` and `scripts/napi-concurrent.mjs` all load
`crates/napi/grass.darwin-arm64.node` directly. These scripts expect that
specific platform file and do not rebuild it. The npm build uses the shipped
`release-napi` profile so Rust panics can unwind to the binding and become
JavaScript exceptions. Plain `--release` aborts the Node process on panic.
Record the profile with the results and use `release-napi` for both training
and measurement in [addon PGO experiments](https://github.com/IHIutch/grass/issues/28).
The full revision comparison builds its own addons with this profile.
See the [paired profile measurements](real-world/release-napi.md#cost-of-matching-the-shipped-profile)
for the effect on Bootstrap and USWDS.

### Cross-engine benchmarks

Run the consolidated engines. Use `--fixture bootstrap` or `--fixture uswds`;
`breakdown` also accepts `--diagnose-fs` for its explicitly non-surface shim
diagnostic.

```sh
node bench/scripts/cross-engine.mjs --engine native --fixture uswds
node bench/scripts/cross-engine.mjs --engine sass-embedded --fixture uswds
node bench/scripts/cross-engine.mjs --engine wasm --fixture uswds
node bench/scripts/cross-engine.mjs --engine napi --fixture uswds
node bench/scripts/cross-engine.mjs --engine wasm-string --fixture uswds
node bench/scripts/cross-engine.mjs --engine breakdown --fixture bootstrap
```

For the shipped WASM comparison, use the Bootstrap fixture:

```sh
PERF_FIXTURE_DIR=/path/to/bootstrap node bench/scripts/wasm-compare.mjs
```

For N-API async concurrency, point `PERF_FIXTURE_DIR` at the Bootstrap tree:

```sh
PERF_FIXTURE_DIR=/path/to/bootstrap node bench/scripts/napi-concurrent.mjs
UV_THREADPOOL_SIZE=8 PERF_FIXTURE_DIR=/path/to/bootstrap node bench/scripts/napi-concurrent.mjs
```

It reports warmup/median wall times, speedups, callback counts, and callback CPU for same/distinct Bootstrap, custom-function, and importer workloads.

`bench/scripts/bench.sh` is a compatibility wrapper for the four ordinary
USWDS engine modes. Run `npm ci` in `bench/` before sass-embedded or package
benchmarks. `profile.sh cpu|heap` retains the CPU and dhat workflows; it writes
profiles under `/tmp/grass-profile` and automatically rebuilds the plain
`target/release/grass` binary before exiting, including after a profiling
failure. The diagnostics are deliberately kept
separate: `memory-plateau-check.mjs`, `multi-compile-stress.mjs`, and
`wasm-spec-runner.mjs` are correctness/memory investigations, not published
speed numbers.

The pinned sources can be recreated with `bash bench/fixtures/fetch.sh all`.

## Fixtures

The performance fixtures intentionally cover different Sass workload shapes:

- **USWDS** is the upstream `@use "uswds";` entry, `@use`-module-heavy, with a deep graph of roughly 90 partials;
  it stresses import-graph and filesystem resolution.
- **Bootstrap v5.0.2** is legacy `@import`-heavy and `@each`-heavy, generating
  CSS through evaluator, value, and serialization paths.

Using both prevents a performance change from being tuned to only one import
graph shape. `bench/fixtures/fetch.sh all` recreates the pinned source trees.

## PGO training and held-out validation

`build-pgo.sh` defaults to the pinned Bootstrap project (legacy `@import` and
`@each` control flow), and collects it three times before merging the generated
profiles. This is the deliberate single-project choice: it is what CI already
shipped, it was the best profile on two of three held-out projects, and it was
the fastest candidate to profile. Set `PGO_TRAINING_SET=uswds,bootstrap,tabler,font-awesome`
or another comma-separated subset to rerun the experiment. The individual
project handlers, `bench/fixtures/fetch.sh all`, and
`PGO_WORKLOAD`/`PGO_WORKLOAD_FLAGS` remain escape hatches for experiments.

For a held-out corpus project, use the same interleaved gate with its manifest
entry and load path. This preserves the gate's same-toolchain check, paired
ordering, instruction-primary result, and cold-pair discard:

```sh
bash bench/scripts/perf.sh compare \
  --base /path/to/plain-release/grass \
  --candidate /path/to/pgo/grass \
  --entry bench/real-world/.cache/mastodon/app/javascript/styles/application.scss \
  --load-path bench/real-world/.cache/mastodon/app/javascript/styles \
  --label mastodon
```

The `--entry`/`--load-path` form is intentionally an escape hatch for corpus
entries that are not built-in workloads. Record the raw `perf.sh` `RAW:`,
`SUMMARY:`, `PERF:`, and `WALL:` lines for each regime; do not substitute
standalone shell timing.

The 2026-07-14 measurement used the pinned plain-release reference binary and
the same default rustc fingerprint on a loaded machine. Values below are the
raw `perf.sh` median summaries after pair 1 was discarded; wall values are the
secondary hyperfine medians.

| Project | In training set? | Plain instructions / wall | PGO instructions / wall | Delta |
|---|---|---:|---:|---:|
| Mastodon | No | 188.7M / 19.634 ms | 160.5M / 18.214 ms | −14.97% |
| Vuetify | No | 365.5M / 33.352 ms | 310.0M / 29.919 ms | −15.19% |
| Grafana | No | 86.1M / 10.758 ms | 76.4M / 9.513 ms | −11.35% |

The four-project experiment's trained entries measured as follows:

| Project | In training set? | Plain instructions / wall | PGO instructions / wall | Delta |
|---|---|---:|---:|---:|
| USWDS | Yes | 1910.6M / 169.982 ms | 1663.3M / 150.444 ms | −12.95% |
| Bootstrap | Yes | 628.0M / 51.942 ms | 539.7M / 45.563 ms | −14.06% |
| Tabler | Yes | 1165.4M / 109.341 ms | 1044.8M / 100.542 ms | −10.35% |
| Font Awesome | Yes | 117.9M / 11.809 ms | 100.9M / 10.803 ms | −14.38% |

The full three-regime comparison on the same held-out entries was:

| Project | USWDS-only | Bootstrap-only | Multi-project (4) |
|---|---|---|---|
| Mastodon | 188.6M→161.2M, −14.54% (17.938→16.854 ms) | 188.6M→158.6M, **−15.90%** (17.876→16.529 ms) | 188.7M→160.5M, −14.97% (19.634→18.214 ms) |
| Vuetify | 365.2M→309.0M, **−15.36%** (31.569→27.338 ms) | 365.3M→312.6M, −14.42% (32.353→28.699 ms) | 365.5M→310.0M, −15.19% (33.352→29.919 ms) |
| Grafana | 86.0M→76.7M, −10.77% (9.337→8.533 ms) | 86.0M→76.1M, **−11.58%** (10.655→8.664 ms) | 86.1M→76.4M, −11.35% (10.758→9.513 ms) |

The three training sets all generalized: every held-out project improved on
both instructions and wall time. The training set therefore does not matter
measurably for this corpus and machine. The four-project profile was
marginally worse than Bootstrap-only on Mastodon (−15.90% vs −14.97%) and
Grafana (−11.58% vs −11.35%); it won only on Vuetify (−15.19% vs −14.42%).
Bootstrap-only is consequently the deliberate default, avoiding CI cost for a
scheme that buys nothing while preserving the training-set escape hatches.

The PGO binary passed the USWDS byte-zero gate. A full corpus runner attempt
produced 12 PASS projects and setup ERRORs for `govuk-frontend` and `adminlte`
because their project-local `npm ci` steps failed; isolated reruns of both
projects passed, and no corpus byte-diff was reported. The CI workflow was not
executed locally; its added fetch/build wall time is therefore unverified. The
local four-project build took 175.43 s wall, including both release
compilations.

The held-out gains are within the trained-entry range, and all three held-out
projects were faster on instructions and wall time in this run. This supports
generalization for this corpus and machine, but is not evidence for every Sass
project.

CI fetches the same pinned Bootstrap project with `bash
bench/fixtures/fetch.sh pgo` before invoking the default `build-pgo.sh` path,
so CI and local release profiles use the same training set.

## Reference values

These are plain-release, same-session measurements on the pinned fixtures.
They are documentation only; future gates compare base and candidate binaries
in the same run.

| Workload | Base instructions | Candidate instructions | Base wall median | Candidate wall median |
|---|---:|---:|---:|---:|
| USWDS upstream | 1,911.7M | 1,911.0M (-0.04%) | 183.205 ms | 182.342 ms |
| Bootstrap | 627.9M | 628.3M (+0.07%) | 56.525 ms | 56.510 ms |
| Extend synthetic | 33.3M | 33.0M (-0.85%) | 5.766 ms | 5.733 ms |

Measured with 10 interleaved pairs, pair 1 discarded, three hyperfine warmups,
and 10 hyperfine wall runs on 2026-07-13. The machine load was elevated but
below the logical-CPU warning threshold; rerun on a quiet machine before using
these as an adjudication.

N-API async concurrency, distinct Bootstrap, N=8:

| UV_THREADPOOL_SIZE | Sequential median | Concurrent median | Speedup |
|---:|---:|---:|---:|
| 4 (default) | 347.6 ms | 92.4 ms | 3.76x |
| 8 | 346.3 ms | 52.3 ms | 6.63x |

Measured with 2 warmups and 5 reps on 2026-07-14 on Node 24.14.0; medians are same-session, machine-load-sensitive reference values.

The previous USWDS reference used the retired component-flat entry: 1,825.9M
base instructions / 1,826.0M candidate instructions and 174.876 ms / 174.153
ms wall medians. The upstream-entry values above are a correction to measure
the workload users actually compile, not a regression.

## Compare two Grass revisions

Run from the repository root with Node 24, npm, Rust, Git, tar and
`/usr/bin/time` on macOS or Linux. Use a fresh output directory each time.
The runner builds committed revisions in isolated directories. Local edits
are excluded. Only compare revisions you trust to build and execute.

```sh
git fetch origin
base=$(git merge-base HEAD origin/master)
node bench/real-world/compare.mjs --base "$base" --routine --output /tmp/grass-pr
node bench/real-world/compare.mjs --base "$base" --candidate HEAD --output /tmp/grass-full
```

- **Routine** runs the release CLI on USWDS, Bootstrap, Bulma, Tabler and
  Vuetify, then synthetic extensions. The control is excluded from project
  aggregates.
- **Full** runs the CLI and two long-lived Node processes, each loading its own
  freshly built `release-napi` addon, on every pinned project. It shares
  fixture preparation, load paths and locked npm installs with the parity
  runner. Both runners export each pinned Git commit to a fresh directory
  before installing dependencies or compiling. Local edits and untracked
  files in the cache are excluded. Set `CORPUS_CACHE` to use a separate cache.
- **Controls** can use the same commit twice. To check sensitivity, compare
  `--base aabb4279 --candidate aa225151` and inspect Tabler alongside
  Bootstrap. Record the actual results rather than assuming a fixed speedup.

Each real project must match Dart Sass 1.101.0 and both CLIs must exit
successfully. A routine run also fails if the two CLIs print different
diagnostics. A full run compares revisions that may include an intended
warning change, so it marks the project in `summary.md`, keeps measuring and
can still pass. Read both versions in `results.json` and confirm the change
was intended. The JSON report records each CLI's preflight status, stderr and
CSS hash even when the base fails. Timing starts only after these checks.
Timed and Cachegrind calls use quiet mode and check every output. A failed
invocation identifies its revision and stage in the error message. The
preflight results stay unchanged. The native API omits the CLI's final
newline. Each pair alternates order, with two warmups followed by eight
measured pairs. CLI wall time includes process startup and output capture.
Warm Node time covers the synchronous compile call.

macOS reports retired instructions and peak RSS. On Linux, install GNU time
and add `--cachegrind` with Valgrind installed to count executed instructions
once per revision and fixture, outside the wall-time and RSS samples. Without
this flag Linux omits instructions. Each measurement uses a fresh directory
for its counters. A missing report fails that invocation. Compare counts
only within the same mode.

Read `summary.md` for each project's base → candidate medians. The report
shows instruction counts, CLI and warm Node times in ms, and peak RSS in
MiB. An even sample count can produce a fractional median instruction count.
The totals sum project medians for each revision. Peak RSS has no total.
The median project change takes the median of candidate minus base across
projects. The largest increase uses the same units. Both calculations use
unrounded values and exclude the synthetic control, as do the totals.
`results.json` retains raw pairs, percentage comparisons, revisions,
toolchains, binary hashes and errors. The report leaves
the published parity baseline untouched. Failures suppress aggregate claims.
If timing stops early, a row with completed measurements shows their
medians and pair count. Each revision's metrics must be valid before the
pair is recorded. Warmups and unfinished pairs never contribute.
Instruction warnings still apply to the completed measurements.
An instruction increase over 1% on any fixture fails the comparison. Check
the raw results and reproduce any regression before merging. Confirm small
gains on an idle machine alongside a same-revision control. If a control
moves by a similar amount, report the result as inconclusive. Wall time and
RSS are secondary signals on shared runners.

[Project performance](../.github/workflows/performance.yml) runs the routine
comparison with `--source-maps` on PRs touching compiler, package or benchmark
code. Every Monday the full run compares the default branch to its
first-parent history seven days earlier. **Before tagging a release**,
run the same workflow manually on
the candidate branch, supplying the previous release tag as `base`. Review
the summary and download the `project-performance` artifact within 30 days.
Publishing workflows remain separate.

### Source maps on pinned projects

```sh
node bench/real-world/compare.mjs --routine --source-maps \
  --base "$(git merge-base HEAD origin/master)" --output /tmp/grass-maps
```

This CLI comparison gives the five real projects separate maps-off and
maps-on tables and instruction gates. Each invocation writes the same file
names in a fresh sibling directory, keeping relative URLs stable without
reusing another invocation's files. The fixture is removed after both modes.
The ordinary routine run captures stdout, so use the maps-off measurements
from **this invocation** as the control. Synthetic extensions stay on stdout
with maps off. Add `--cachegrind` on Linux for instruction counts.

Every file compile must reproduce the Dart Sass CSS, plus the exact map link
when enabled. Preflight checks each map's version, source and name arrays,
and nonempty mappings with the expected character set. It does not decode
individual segments. Each external map must match the base CLI's serialized
bytes, including whitespace and URL spelling. Each project's `mapped.checks` records
both CLI outcomes and file hashes from the maps-on preflight, even if one
compile fails. Missing or unreadable files have null hashes. Preflight
collection errors appear in the affected CLI's `outputErrors`. Later
measurement failures appear in `mapped.error`. Both modes run independently
once the fixture is prepared. An incomplete comparison omits totals and median
changes. The project name carries the error label and missing metrics read
`n/a`. Each table still reports completed measurements, their largest
observed changes and any instruction warnings. This checks stability
across Grass revisions, not map equivalence with Dart Sass. The cost includes
file I/O and the alternate argument handling from #75. With maps enabled,
positional calls in projects such as Bulma and USWDS use the general binder.
Use the synthetic source-map scaling diagnostic to isolate line length.

### Watch startup and leaf edits

The [CLI diagnostics workflow](../.github/workflows/diagnostics.yml) runs
the watch and startup experiments separately from the sass-spec conformance
check on changes to the compiler, CLI, Cargo workspace, diagnostics,
shared runner or sass-spec pin.

The local recipe uses `release` with LTO and one codegen unit. CI uses
`ci-spec` without LTO and with 16 codegen units. To reproduce CI, use the
`ci-spec` build below and set `GRASS_BINARY=target/startup/ci-spec/grass`.
Compare latency only within the same profile.

```sh
GRASS_BENCH_STARTUP=1 cargo build --locked --release -p grass --target-dir target/startup
node bench/diagnostics/watch.mjs
node bench/diagnostics/watch.mjs --poll
```

Use the same three-file fixture for #25 and edit measurements. Each of five
fresh sessions loads an entry, a component and a leaf partial. The script
times spawn to the readiness banner and correct CSS. It stages each complete
replacement outside the watched directory. Edit timing starts immediately
before the atomic rename over the leaf and ends at the first correct output,
including event delivery and debounce. The script checks an
ordinary edit, error CSS through the final content declaration and closing
brace, the error diagnostic, repair, and a further edit. Times
are in ms with a 2 ms output polling interval. Change the session count with
`--runs N` or select an instrumented CLI with `GRASS_BINARY`.

The diagnostic build writes one stderr marker per compiler invocation
and one at the end of each batch, after registration rescans. The leaf's
`@debug` message identifies its version on that same stream. The first
batch completes before the readiness banner. Later batches reading the
initial leaf count toward `postReadinessCompiles`. Edit counts include silent rescans.
The fixture waits for batch completion outside the timed interval and
rejects completed batches with missing or mixed leaf versions. The counts
include completed batches drained from stderr during shutdown. An incomplete
final batch invalidates the session. Normal builds omit the markers.
Report native and poll results separately. This small fixture measures
watcher behavior.
Keep the registration-race and retry tests (`cargo test -p grass --bin grass`
and `cargo test -p grass --test cli watch`) as the correctness gate.

### Measuring sass-spec subprocess launches

Run `python3 -B bench/diagnostics/test_sass_spec_startup.py` to check
overlapping intervals, cancellation, baseline handling and failed launches.
The tests use temporary HRX and disk cases with the real per-case timeout.

```sh
git submodule update --init sass-spec
GRASS_BENCH_STARTUP=1 cargo build --locked --profile ci-spec -p grass --target-dir target/startup
GRASS_BINARY=target/startup/ci-spec/grass python3 bench/diagnostics/sass-spec-startup.py
```

Each repetition uses the conformance runner's scheduler, HRX and disk jobs,
CLI arguments, output checks, failure baseline and per-case timeouts.
The diagnostic counts known failures with valid timing intervals in
`baseline_failures`. It rejects missing markers, timeouts, signals and
exit statuses other than 0 or 1 even on expected-error cases. A failed
measurement stops the current fixture and requests cancellation of
pending futures. Jobs already dispatched to the process pool can still
run during shutdown. Each interval starts just before Python launches
Grass and ends in the child immediately before the call to
`from_path_with_source_map`. It includes pipe setup, process
creation, scheduling delays, loading, argument parsing and CLI setup.

The build-time flag adds a timestamp to stderr. The diagnostic removes it
before checking results. Normal builds omit the marker. Python and Rust
use Unix epoch nanoseconds across processes. The parent checks elapsed time
against its own monotonic clock and rejects a discrepancy over 10 ms.

The denominator is elapsed time from job discovery through pool shutdown,
including marker output and transfer of timing samples. JSON lines report
seconds, case and worker counts, and two percentages with medians over
three repetitions.

- `launch_wall_percent` counts the time during which at least one worker
  is launching Grass. Overlapping intervals count once. Other workers may
  be compiling at the same time.
- `launch_capacity_percent` divides the sum of all worker launch durations
  by elapsed seconds times the configured worker count. This includes idle
  capacity in the denominator.

Neither percentage predicts the speedup from reusing processes. Use them
to decide whether to investigate a persistent worker. The independent CLI
conformance gate is unchanged. Use `--category callable --runs 1` for a
smoke test and `GRASS_BINARY` to select the executable.

## Real-world parity corpus

For a separate compressed CSS check, build the release CLI and run
`node bench/real-world/compressed.mjs all` or replace `all` with a project
name such as `tabler`. Set `GRASS_BINARY` to select another CLI. This
compares raw CSS bytes with Dart Sass 1.101.0 and leaves the expanded results
and timing baseline untouched. Exit code 1 reports byte differences, which
currently occur across the corpus. Tabler also checks the complete
`.bg-pattern-transparent` rule against Dart Sass independently of earlier
differences. A missing or changed rule, a setup error or a compile failure
sets exit code 2, even when other projects also differ.

The manifest is [manifest.json](real-world/manifest.json), seeded from sasso’s
Apache-2.0/MIT project list:
<https://raw.githubusercontent.com/momiji-rs/sasso/master/bench/real-world/projects.json>.
Every active project is shallow-cloned at a commit re-pinned on 2026-07-13.
The cache is gitignored.

```sh
GRASS_NAPI_PROFILE=release-napi node bench/real-world/run.mjs all
GRASS_NAPI_PROFILE=release-napi node bench/real-world/run.mjs --project uswds
```

The runner has three separate legs. First, it compiles each entry once through
the Grass and `npx -y sass@1.101.0` CLIs and byte-compares the raw outputs as a
parity gate. Then it times module-level compile calls in a warm Node process
through the N-API binding and `sass-embedded` 1.100.0 (two warmups and five
measured calls). Each Sass Embedded call includes starting and disposing
of its compiler subprocess. Third, it repeats the
same warm method through the shipped `crates/lib/pkg-publish` JS API with
`GRASS_FORCE_WASM=1` — the runner aborts if the native binding loads instead —
and byte-compares the WASM output against the dart-sass CLI reference (modulo
the single trailing newline the CLI adds and the JS API omits). `quietDeps` and
silent logging keep diagnostics out of the timing loops.

Each run replaces [results.md](real-world/results.md), leaving the
[published native results](real-world/release-napi.md) intact. The report identifies
the loaded addon by its SHA-256 prefix. `GRASS_NAPI_PROFILE` records the
profile you built with and defaults to `unspecified`. It does not select
or rebuild the addon.
The historical [timing baseline](real-world/BASELINE.json) predates the
switch to `release-napi`. Treat timing warnings across profiles or machines
as a reason to rerun a paired comparison.

The WASM leg measures `crates/lib/pkg-publish/grass_bg.wasm`, which is
gitignored and never rebuilds on checkout or merge — rebuild it first
(`wasm-pack build --release --target web --out-name grass
--no-default-features --features wasm-exports,random` in `crates/lib`, then
copy `pkg/grass_bg.wasm`, `pkg/grass_bg.wasm.d.ts`, `pkg/grass.d.ts`, and
`pkg/grass.js` into `crates/lib/pkg-publish/`). The runner prints a loud
warning when the binary is older than `crates/compiler/src`; a stale binary
has produced false parity failures.

The current active corpus is 14/14 PASS and byte-identical. The generated
results retain all projects and never silently drop a project after an API or
parity failure. Dropped projects and their setup requirements are recorded in
the manifest.

To re-pin, update each project’s commit from its repository’s default HEAD,
verify the detached checkout, repeat the full corpus command above twice,
inspect the raw diff signatures and errors, then update `BASELINE.json` only
when the change is understood. Do not add this corpus to the per-PR pipeline;
it is a local/manual gate.

## Layout and ownership

- `fixtures/`: pinned-source fetcher/resolvers and the deterministic extend
  synthetic. Workloads use upstream project entry points; no hand-modified
  entries are benchmark fixtures.
- `scripts/`: executable perf gate, profiling, the compatibility wrapper, and the
  consolidated cross-engine runner.
- `diagnostics/`: memory, repeated-compile, and persistent-WASM spec tools.
- `real-world/`: manifest, runner, committed baseline, and generated results.
- `package.json`: local sass-embedded and package benchmark dependencies.

The corpus attribution is to sasso’s `bench/real-world/projects.json`; its
license metadata and exclusions are preserved in the manifest rather than
silently copied into the working tree.
