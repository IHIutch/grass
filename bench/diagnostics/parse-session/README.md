# Owned parse session experiment (#31)

**Keep the current compiler for now.** A session saved about 8 ms on
unchanged USWDS builds and 4 ms on Bootstrap. Equal-length leaf edits
kept most of that benefit. Growing an early leaf invalidated almost the
entire graph. The session retained about 7.6 MiB and 3.1 MiB respectively
between builds, and a saved callable can pin older arenas.

For a long-lived host, first measure how often edits preserve source
offsets and how much memory the host can spare. Before shipping a
session, evaluate file-relative spans or span remapping and enforce a
byte budget for cached files. The results below do not establish
a benefit for general watch use.

## Fresh profile

Apple M1 Pro, macOS 15.6.1 arm64, rustc 1.94.0 (4a4ef493e), release
with mimalloc, no PGO. Reran the [#40 probes](../native-fs/) at
`7f16a3a3` on [pinned](../../real-world/manifest.json) USWDS
`63633877` and Bootstrap `b37afd77`. Each cell gives median exclusive
thread CPU ms from 15 processes after two warmups, then allocation
requests / bytes in a separate compile. Clocks use #40's empty-switch
correction. Allocation bytes are cumulative, including reallocations.

| Phase | USWDS | Bootstrap |
|---|---:|---:|
| Candidate construction | 1.660 · 54,054 / 5,847,697 | 0.118 · 3,198 / 289,464 |
| Other resolution | 2.641 · 34,106 / 3,437,994 | 0.167 · 1,769 / 148,681 |
| Canonicalization outside native calls | 0.660 · 11,714 / 1,524,402 | 0.065 · 1,112 / 109,505 |
| Listings | 3.452 · 4,118 / 296,110 | 0.187 · 342 / 26,017 |
| Metadata including realpath | 0.826 · 44 / 5,515 | 0.064 · 3 / 346 |
| Reads | 5.981 · 553 / 730,322 | 1.039 · 87 / 325,842 |
| Lexer construction | 1.752 · 553 / 5,842,576 | 0.822 · 87 / 2,606,736 |
| Parsing | 6.731 · 86,470 / 13,615,775 | 3.235 · 45,777 / 5,013,196 |
| Remainder | 90.660 · 890,791 / 111,537,856 | 28.367 · 165,223 / 23,368,215 |

Lexing and parsing together took 8.472 of 114.179 ms on USWDS and
4.050 of 34.127 ms on Bootstrap (medians of sums). Median per-run
shares were 7.42% and 11.87%. The existing per-compile parsed-import
cache already served 779 hits on USWDS and one on Bootstrap. There were 553 and
87 reads including the entry, one per distinct file. The session still
pays for resolution, canonicalization, reads and source registration.
Both probe builds matched the plain CLI's CSS and diagnostic bytes.

## Rebuilds

[Raw times](rebuilds.csv) are paired in one release process per project
and pass, with fresh and session order alternating by round. Discard
rounds 0 and 1, then take each side's median over the next ten rounds.
The table shows the first pass. Each round starts with an empty session. Times cover the synchronous
dependency-tracking call with maps off, including diagnostic collection.
They exclude fixture writes, output comparisons, result drops and watcher
latency. Both paths use the diagnostic binary, including the revised
arena ownership. A fresh call leaves the session unset.

| Step in order | USWDS ms, fresh → session | Hits / misses | Bootstrap ms, fresh → session | Hits / misses |
|---|---:|---:|---:|---:|
| Empty session | 117.788 → 118.587 | 0 / 553 | 32.254 → 32.020 | 0 / 87 |
| Unchanged | 119.139 → 110.694 | 553 / 0 | 32.244 → 28.165 | 87 / 0 |
| Edit leaf, same length | 118.052 → 110.482 | 552 / 1 | 32.632 → 28.503 | 86 / 1 |
| Add shadow | 119.324 → 109.881 | 552 / 1 | 32.144 → 28.510 | 86 / 1 |
| Remove shadow | 119.031 → 111.290 | 553 / 0 | 32.769 → 28.477 | 87 / 0 |
| Grow leaf | 119.133 → 117.535 | 3 / 550 | 32.173 → 32.227 | 1 / 86 |
| Syntax error | 0.413 → 0.394 | 3 / 1 | 0.179 → 0.158 | 1 / 1 |
| Restore original | 117.699 → 119.158 | 3 / 550 | 32.298 → 32.398 | 1 / 86 |

Both leaves load early. Edit the line height in USWDS
`uswds-elements/lib/_normalize.scss` or the version in Bootstrap
`mixins/_banner.scss`. Copy the original bytes into a new, higher-priority
file (relative to `uswds-global` or with the `.import.scss` suffix).
Removing it selects the edited leaf again. That version still has a
cache entry. Growing the leaf by one rule moves every subsequent file.
A failed parse leaves the longer version cached, so repair shifts the
later spans again. Edits late in the load order could invalidate fewer
files. The two chosen leaves do not estimate how often that happens.

Every pair checks CSS bytes, sorted dependencies, ordered logger messages
with locations and rendered errors. It also checks the winning path and
which states should reproduce the original CSS. The error case exits
early and its sub-millisecond timing is noisy.

On a second complete pass, unchanged and same-length edits were faster
in every measured pair again. Median reductions were 6.5% and 6.9% for
USWDS and 12.7% and 9.9% for Bootstrap. Adding and removing the shadow
saved 4.2% and 7.0% on USWDS and 9.3% and 11.9% on Bootstrap. Growing the
leaf changed medians by −0.7% and +0.6% respectively. The largest
repeat slowdown in milliseconds was initial USWDS population
(117.496 → 119.641 ms, +1.8%). USWDS repair also slowed in both passes
(+1.2% and +1.6%). Both steps populate hundreds of file arenas. The
largest percentage increase was Bootstrap's early exit (+27.6%,
0.219 → 0.279 ms), reversing the first pass with five of ten pairs
faster each time. Treat these small or inconsistent differences as
inconclusive. The times describe the experiment only.

## Watch

Ran [#29's three-file diagnostic](../../README.md#watch-startup-and-leaf-edits)
with Node 24.22.0 and instrumented release CLIs. Each cell gives fresh →
session median ms across five new processes. Repeated native in reverse
binary order. Readiness includes spawn. Edits include event delivery,
debounce and waiting for correct output.

| Backend | Ready | Leaf edit | Error | Repair | Next edit |
|---|---:|---:|---:|---:|---:|
| Native | 19.24 → 15.90 | 73.75 → 68.90 | 72.21 → 73.65 | 74.04 → 74.15 | 67.10 → 76.62 |
| Native repeat | 18.35 → 19.26 | 76.16 → 75.26 | 74.90 → 76.11 | 74.57 → 78.55 | 76.14 → 72.55 |
| Poll | 10.19 → 13.65 | 819.65 → 814.98 | 761.26 → 765.53 | 756.37 → 758.73 | 763.68 → 757.79 |

Every startup compiled once before readiness (#25), so there is no
mandatory second compile to accelerate. One of ten native fresh sessions
(the last repeat) also compiled the initial version once after readiness.
All other post-readiness counts were zero. Edit, error, repair and next
edit took 1 / 2 / 2 / 1 compiles in every run. Recovery still reconciles
registrations. The native post-repair difference reversed on repeat.
This fixture shows no clear end-to-end benefit and cannot predict watch
latency on either project.

## Lifetime and correctness

A separate mimalloc build counted outstanding requested Rust bytes after
results and logs dropped. The baseline includes the initial fresh compile,
reference output and harness. Deltas include the second options object.
The counting run kept **one** session over all twelve rounds, skipping
the empty-cache step after the first round. No retained values escaped
from these projects. These are live bytes, excluding allocator overhead
and retained pages.

| Point | USWDS bytes | Bootstrap bytes |
|---|---:|---:|
| Fresh baseline | 0 | 0 |
| First populated session | 7,930,399 | 3,237,580 |
| After removing shadow | 7,968,689 | 3,240,038 |
| After each syntax error | 7,968,713 | 3,240,094 |
| After each repair | 7,968,689 | 3,240,038 |
| After dropping session and options | 0 | 0 |

The removed path stays cached. Repeating this finite sequence produced
zero growth between repairs. A workload with many new paths or large
sources could retain more. The cap can also flush useful entries mid-build.

**Changing names.** Repeated the [#39](../retention/) pattern at one URL
in four processes (fresh and cached, success and failure followed by
recovery). After 100 fixed-name warmups, each process added zero bytes
for 10,000 uses of the same name, 408,648 for the first 10,000 distinct names,
zero for replay and 417,792 for the next 10,000. Recovery changed names
only in the failing input. All four grew by 826,440 bytes before clearing.
Clearing the session freed 2,194 bytes in the cached cases. The common
growth is consistent with thread-local interning. Session eviction
doesn't solve it.

[Tests](session_tests.rs) compare fresh results when toggling source maps
(including embedded sources), moving a warning, changing syntax, making
a replayed deprecation fatal and varying module configuration, extensions
and importer results. They check a weak reference to an imported arena
after successful and failed evaluation on cache hits. After clearing,
a saved function or mixin keeps the arena alive, remains inspectable and
cannot run in a new compile. The arena is released after the last
reference drops. Recovery compiles call both declarations successfully.

## What the session owns

Apply [session.patch](session.patch) only to an export. The diagnostic
CLI opts into a [session](session.rs) for its lifetime. The Rust driver
can select fresh or cached compilation in the same executable. The
shipped compiler and bindings are unchanged.

- Each compile builds its own code map and visitor. The ordinary resolution,
  directory, canonicalization and parsed-import caches still operate first.
  Re-read the entry and each distinct filesystem dependency. Register the
  current text in the new map before consulting the session.
- Keep one immutable source file, stylesheet and bump arena per canonical
  path. Require the same display name, exact source bytes, syntax, source-map
  flag and absolute file span. With a canonical URL supplied, the parser
  consults the map flag for argument and default-value spans. Absolute
  offsets make reuse conservative when an earlier input changes size.
  Drop the cache at 1,024 paths on admission of a new path. This limits
  entries only. Unvisited paths can survive until a flush.
- Publish only successful parses. An evaluation error can leave a valid
  parse in the session. Replay the sheet's parse warnings through the
  current visitor, including its fatal and silence policies. Resolve
  importers again and keep synthetic importer results local. Each run
  evaluates modules, configuration, extensions and side effects anew.
- The driver and scope pool retain all file arenas used by that compile,
  alongside a fresh scratch arena for dynamic signatures and evaluation.
  An escaped function or mixin can therefore pin an entire build after
  eviction. Invocation still checks pool identity. Mixin equality also
  checks it because the parser's declaration ID can now recur across
  compiles. The experiment never calls the leaking public parse helper.

## Reproduce on macOS

From the repository root, use Bash and the pinned compiler below. Use the
[native filesystem recipe](../native-fs/#reproduce-on-macos) with this
same base for the CPU and allocation profile. It uses separate allocation
and clock builds and checks output against the clean CLI.

```bash
set -euo pipefail
base=7f16a3a3e0e48ce552f8523544d0e1371f1c1f9c
w=$(mktemp -d)
p="$PWD/bench/diagnostics/parse-session"
unset CARGO_TARGET_DIR COUNT_LIVE GRASS_BENCH_STARTUP
bash bench/fixtures/fetch.sh uswds
bash bench/fixtures/fetch.sh bootstrap
mkdir "$w/proto"
git archive "$base" | tar -xf - -C "$w/proto"
(
  cd "$w/proto"
  GRASS_BENCH_STARTUP=1 cargo build --locked --release -p grass
  cp target/release/grass "$w/fresh-watch"
  git apply "$p/session.patch"
  cp "$p"/session*.rs crates/compiler/src/
  mkdir -p crates/lib/examples
  cp "$p/rebuild.rs" crates/lib/examples/
  cargo test --locked -p grass_compiler --lib session::tests
  cargo test --locked -p grass_compiler --test arena_callbacks
  cargo build --locked --release -p grass --example rebuild
  cp target/release/examples/rebuild "$w/timer"
  COUNT_LIVE=1 cargo build --locked --release -p grass --example rebuild
  cp target/release/examples/rebuild "$w/meter"
  GRASS_BENCH_STARTUP=1 cargo build --locked --release -p grass
  cp target/release/grass "$w/session-watch"
  cargo build --locked --release -p grass
  RUST_TEST_THREADS=1 cargo test --locked --features=macro
)
# With the pinned sass-spec submodule initialized in the main checkout.
GRASS_BINARY="$w/proto/target/release/grass" python3 ci/check-sass-spec.py
bash "$p/measure.sh" "$w/timer" "$w/time"
bash "$p/measure.sh" "$w/timer" "$w/repeat"
bash "$p/measure.sh" "$w/meter" "$w/live"
for mode in fresh cached; do
  "$w/meter" "$mode"
  "$w/meter" "$mode" recovery
done
for mode in fresh session; do
  GRASS_BINARY="$w/$mode-watch" node bench/diagnostics/watch.mjs
  GRASS_BINARY="$w/$mode-watch" node bench/diagnostics/watch.mjs --poll
done
for mode in session fresh; do
  GRASS_BINARY="$w/$mode-watch" node bench/diagnostics/watch.mjs
done
echo "$w"
```

[measure.sh](measure.sh) exports fresh copies of the two pinned source
trees. Run [rebuild.rs](rebuild.rs) through that script because it edits
the leaf and creates and removes a shadow file. The script keeps CSV
samples and stderr in the supplied new output directory.
