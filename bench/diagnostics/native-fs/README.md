# Cold native imports after #57

Keep the current per-compile filesystem caches. On USWDS every listing
was reused and every file was read once. Building candidate vectors
accounted for about 1.45% of measured compile CPU.
Investigate reuse across builds in [#31](https://github.com/IHIutch/grass/issues/31)
before adding another cold-build cache. This is a profile for
[#40](https://github.com/IHIutch/grass/issues/40), with no compiler change
or measured speedup.

## Results

Apple M1 Pro, macOS 15.6.1 arm64, rustc 1.94.0 (`4a4ef493e`), plain
Cargo release with mimalloc and no PGO. Grass `49946491` includes #57.
USWDS `63633877` and Bootstrap `b37afd77` are the pinned local gate
fixtures. The numbers below are specific to this machine, path layout
and warm OS cache.

| Per fresh compile | USWDS | Bootstrap |
| --- | ---: | ---: |
| Import resolution hits / misses | 0 / 1,331 | 0 / 87 |
| Parsed import hits / misses | 779 / 552 | 1 / 86 |
| Directory listing hits / misses | 18,492 / 336 | 780 / 6 |
| Canonicalization hits / misses | 3,441 / 553 | 1 / 87 |
| Absolute and ancestor lookup hits / misses | 509 / 762 | 84 / 93 |
| Native `read_dir` calls (unavailable) | 336 (126) | 6 (0) |
| Native `std::fs::canonicalize` calls | 44 | 3 |
| Direct `is_file` / `is_dir` / `symlink_metadata` | 0 / 0 / 0 | 0 / 0 / 0 |
| Native reads including entry | 553 | 87 |

Each native call occurred once per distinct path for that operation.
The outer canonical cache saw 3,994 USWDS requests. The much smaller
number of realpath calls reflects case correction using existing listings
and cached parents. No direct `StdFs::canonicalize` bypasses occurred.
The import cache includes the containing URL and import mode, so repeated
requests for the same text can miss even when the parsed file is reused.

**Directory reuse.** Of 210 successful USWDS listings, the lowest hit
counts were `packages/uswds-elements/lib` (4), `packages/usa-list` and
`packages/uswds-elements` (5 each), and the temporary entry directory (6).
Another 69 `src` directories had seven hits each, including
`packages/usa-accordion/src`. At the other extreme,
`packages/uswds-core/src/styles` had 1,851. Of 126 unavailable listings,
97 had six hits each. The three paths starting at
`packages/uswds-utilities/src/styles/rules/uswds-core` and continuing
through `src` and `src/styles` each had 811 hits. All 126 negative entries
together accounted for 5,383 hits. Bootstrap's lowest reuse
was eight hits each in `scss/utilities` and `scss/vendor`. Hits include
multiple candidate probes within one resolution. They do not count
distinct importers or prove how many syscalls a different strategy would save.

### System calls by path

A second, single-threaded CLI build sampled Darwin task counters around
each native operation. All 15 runs agreed on the Unix call count for
every operation/path pair. The driver also verified the paths against
the original cache trace and the CSS and diagnostics against the plain CLI.

| Operation | USWDS Unix calls | USWDS kernel CPU ms | Bootstrap Unix calls | Bootstrap kernel CPU ms |
| --- | ---: | ---: | ---: | ---: |
| Directory traversal | 972 | 2.882 | 26 | 0.134 |
| Native canonicalization | 575 | 0.731 | 36 | 0.054 |
| File reads | 2,780 | 5.635 | 438 | 0.925 |
| Total | 4,327 | 9.276 | 500 | 1.114 |

Each unavailable USWDS directory took one Unix call. Successful
listings took four (206 paths), five (two paths) or six (two paths).
For example, the `packages` listing took six. Whole-file reads took
five calls for 538 paths and six for 15, including
`packages/uswds-elements/lib/_normalize.scss`. The 44 canonicalizations
took 6–16 each. Checkout depth and filesystem layout can change these
counts. The columns describe calls during the operation on the requested
path. They do not identify individual syscall names or the ancestor
paths the OS visited internally.

Kernel CPU excludes user-mode work such as hashing directory entries
and constructing candidate paths. It includes any incidental kernel
work within those boundaries, such as servicing a page fault. It measures
neither time blocked on I/O nor physical disk activity. The table gives
medians of per-compile sums from this separate pass. Do not add them to
or subtract them from the phase measurements below.

### Exclusive costs

Values are median CPU / elapsed milliseconds and single-compile
allocation requests / bytes. See the [USWDS](uswds-samples.csv) and
[Bootstrap](bootstrap-samples.csv) raw clocks. Totals and shares use
per-run sums before taking medians.

| Phase | USWDS ms | USWDS allocations | Bootstrap ms | Bootstrap allocations |
| --- | ---: | ---: | ---: | ---: |
| Candidates | 1.678 / 1.684 | 54,054 / 5,847,697 | 0.119 / 0.118 | 3,198 / 289,464 |
| Resolve | 2.686 / 2.683 | 34,106 / 3,437,994 | 0.165 / 0.161 | 1,769 / 148,681 |
| Canonical | 0.702 / 0.700 | 11,714 / 1,524,402 | 0.066 / 0.066 | 1,112 / 109,505 |
| List | 3.561 / 3.586 | 4,118 / 296,110 | 0.204 / 0.204 | 342 / 26,017 |
| Metadata | 0.837 / 0.841 | 44 / 5,515 | 0.067 / 0.067 | 3 / 346 |
| Read | 6.033 / 6.114 | 553 / 730,322 | 1.040 / 1.041 | 87 / 325,842 |
| Lex | 1.778 / 1.782 | 553 / 5,842,576 | 0.822 / 0.824 | 87 / 2,606,736 |
| Parse | 6.835 / 6.846 | 86,470 / 13,615,775 | 3.279 / 3.283 | 45,777 / 5,013,196 |
| Other | 91.702 / 91.817 | 890,791 / 111,537,856 | 28.731 / 28.847 | 165,223 / 23,368,215 |
| Compile | 115.592 / 115.951 | 1,082,403 / 142,838,247 | 34.523 / 34.643 | 217,598 / 31,888,002 |

On USWDS, candidates plus the rest of resolution took 3.76% of CPU
(range 3.65–3.96%). Native listing, metadata and read phases together
took 8.90% (8.61–10.33%). Listing includes building the in-memory index.
The largest individual filesystem cost was reading distinct inputs
(5.23%). Another per-compile memo would have no repeated reads to remove.
A future path-buffer experiment could target candidate allocation volume,
but must preserve conflict detection and ordering. The small CPU share
and Bootstrap's 0.34% candidate share limit the case for that work.

For #31, lexing plus parsing accounted for 7.42% of USWDS CPU and
11.85% of Bootstrap CPU. A session keyed by content may still pay for
reads, resolution and validation. Measure these separately on untouched
and edited builds, including changes that alter which file wins. These
cold shares cannot predict the benefit or retained memory of a session.

### Correctness

The instrumented and clean CLIs agreed on all 746,357 CSS bytes and
50,209 diagnostic bytes for USWDS and 273,592 and 113,174 respectively
for Bootstrap. Diagnostic lengths include local paths. Additional macOS
checks compared case variants through a symlink, a syntax error reported
through the link and an ambiguous partial against the plain CLI. The
`canonicalize`, `imports` and `custom_importer` integration suites passed
(84 passed, one existing ignored test). The measurements cover native
files only. The same suites passed on the exported copy with
`trace.patch` applied, including all seven custom importer tests.
Node WASM is tracked separately in #50.

## Reproduce on macOS

The [patch](trace.patch) targets Grass `49946491a42425621c8d6cc7823bf5537f05ef34`.
It runs only in an exported copy. The clock IDs are Darwin-specific. From
the repository root with the matching [fixture pins](../../real-world/manifest.json),
run the following in Bash.

```bash
set -euo pipefail
base=49946491a42425621c8d6cc7823bf5537f05ef34
work=$(mktemp -d)
p="$PWD/bench/diagnostics/native-fs"
source bench/fixtures/resolve.sh
for name in uswds bootstrap; do
  bash bench/fixtures/fetch.sh "$name"
  fixture_matches_pin "bench/fixtures/fetched/$name" "$(fixture_pin "$name")"
done
mkdir "$work/src"
git archive "$base" | tar -xf - -C "$work/src"
(
  cd "$work/src"
  unset GRASS_COUNT_ALLOCATIONS CARGO_TARGET_DIR
  cargo build --locked --release -p grass
  cp target/release/grass "$work/plain"
  git apply "$p/trace.patch"
  cp "$p/probe.rs" crates/compiler/src/
  cp "$p/alloc.rs" crates/lib/src/
  cargo build --locked --release -p grass
  cp target/release/grass "$work/timed"
  GRASS_COUNT_ALLOCATIONS=1 cargo build --locked --release -p grass
  cp target/release/grass "$work/counted"
)
python3 "$p/profile.py" "$work"
echo "Path counts and raw timing samples in $work"
```

For the separate system counters, continue in the same shell with
Python 3.10 or newer. Use another clean export. [kernel.patch](kernel.patch)
adds a direct dependency on the already locked libc version in that export.
Its Mach timebase bindings carry deprecation warnings in libc 0.2.186.

```bash
mkdir "$work/kernel"
git archive "$base" | tar -xf - -C "$work/kernel"
(
  cd "$work/kernel"
  unset CARGO_TARGET_DIR
  git apply "$p/kernel.patch"
  cp "$p/kernel.rs" crates/compiler/src/
  cargo build --locked --release -p grass
  cp target/release/grass "$work/system"
)
python3 "$p/system.py" "$work"
```

The `*-system.csv` files retain per-path Unix call counts and system
nanoseconds for 15 fresh processes after two warmups. Each interval
uses `proc_pidinfo(PROC_PIDTASKINFO)` on the current process. The probe
requires one thread and checks that two consecutive snapshots differ
by exactly one Unix syscall. It subtracts that call from the observed
`pti_syscalls_unix` delta and the adjacent empty interval from the
`pti_total_system` delta, converting Mach ticks with the host timebase.
Keep signed estimates when summing. Calibration noise made 34 of
13,995 USWDS intervals negative, so avoid interpreting individual
path timings.

Each CLI invocation gets a fresh process, entry read, visitor and caches.
The OS page cache stays warm. Inputs follow the local performance gate
(expanded CSS, no maps, `@use "uswds";` with `packages` on the load path,
and Bootstrap's `scss/bootstrap.scss` with `scss` on the load path).
The driver compares stdout and diagnostic bytes against the plain CLI
on every run after removing the probe lines from stderr.

- One trace counts operations by requested spelling in `*-paths.csv`.
  `listing_hit` includes cached `None`. `unavailable` marks a failed
  listing attempt. `canonical_*` counts the outer memo lookup and
  `real_path_*` counts the absolute lookup and recursive parents.
  These are separate lookups in the same map. Import cache outcomes
  are grouped by requested URL even when the containing file differs.
  Native calls are Rust filesystem API invocations. A directory traversal
  or a single `std::fs::canonicalize` can issue multiple kernel calls.
- A separate build counts requests to the CLI's mimalloc allocator.
  Reallocation counts once at the full new size. Bytes measure cumulative
  Rust requests, excluding frees, allocator internals and OS allocations.
  Absolute path lengths affect byte totals.
- Timing uses thread CPU (including kernel work) and monotonic wall time.
  Each phase switch charges the previous phase and pauses it. The raw
  `*-samples.csv` files include a calibration row per process. Subtract
  the mean of 10,000 empty switches times the phase's interval count
  before taking each median. Two warmups precede 15 measured processes.
  For shares, divide the sum of the adjusted phases of interest by
  the sum of all nine adjusted phases in each run. Take the median
  and range of those 15 ratios. Calibration estimates clock and empty
  phase-switch bookkeeping costs. Instrumentation can change
  inlining and CPU frequency, and short intervals are noisy.

## Phase boundaries

- **Candidates** covers non-CSS conflict vector construction, explicit
  extension partial pairs and CSS candidate groups, including path formatting.
- **Resolve** covers the rest of `find_import`, including cache lookup and
  insertion, base paths, index joins, explicit import suffixes, cached
  directory probes, conflict checks and candidate destruction.
- **Canonical** covers canonicalization and parent recursion outside native
  calls. **List** includes opening, iterating and indexing a directory.
  **Metadata** covers direct file, directory, symlink and realpath checks.
  **Read** covers the whole-file reads, including the entry.
- **Lex** covers `Lexer::new_from_file` and **Parse** covers stylesheet
  `__parse`. **Other** is the remainder of `from_path_with_source_map`,
  including source registration, parsed-file cache checks, evaluation,
  serialization and teardown. CLI startup and writing CSS are outside it.
