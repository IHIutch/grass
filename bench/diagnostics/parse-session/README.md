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

## Cold CLI with the patch applied

Ran the routine comparison with source maps against the same base.
The local experimental commit was `59c4af1db26f10e62a44b9de90050eca216ecfae`
(tree `4e7c01e45988c42bf40f6c9e7f18351c0223ccd2`). See the recipe below
to recreate it. Both release CLIs used the same toolchain. Each timed
process starts with an empty session. All project CSS matched Dart Sass
1.101.0. Diagnostics and serialized maps matched the base CLI. Values
are base → prototype medians over eight alternating pairs after two
warmups.

| Maps off | Retired instructions | Time (ms) | Peak RSS (MiB) |
|---|---:|---:|---:|
| uswds | 1,410,461,414.5 → 1,414,330,841.5 | 127.204 → 127.420 | 45.352 → 46.242 |
| bootstrap | 503,548,270 → 504,493,315 | 41.130 → 40.956 | 16.953 → 16.836 |
| bulma | 1,372,063,989.5 → 1,371,946,114 | 109.943 → 111.277 | 21.438 → 23.031 |
| tabler | 661,864,297 → 663,461,888 | 56.443 → 56.525 | 26.945 → 28.945 |
| extend (synthetic) | 32,457,546.5 → 32,400,976.5 | 5.639 → 5.623 | 5.266 → 5.188 |

| Maps on | Retired instructions | Time (ms) | Peak RSS (MiB) |
|---|---:|---:|---:|
| uswds | 1,698,984,991 → 1,702,696,763.5 | 147.465 → 148.020 | 46.039 → 46.555 |
| bootstrap | 562,911,043.5 → 563,828,286.5 | 45.000 → 44.925 | 17.305 → 17.914 |
| bulma | 1,636,384,992.5 → 1,639,762,123 | 126.843 → 128.699 | 22.531 → 24.023 |
| tabler | 800,726,034.5 → 750,401,320 | 66.465 → 62.396 | 29.594 → 30.320 |

The largest instruction increase was 0.27% on USWDS without maps.
Bulma with maps had the largest time increase (+1.857 ms). Tabler without
maps had the largest RSS increase (+2 MiB). These are costs to weigh
against potential reuse. Tabler with maps used about 6.3% fewer
instructions across the measured pairs. The cause is unclear. A new
CLI process has no previous build to reuse, so that difference cannot
be credited to warm caching.

## Watch

Ran [#29's three-file diagnostic](../../README.md#watch-startup-and-leaf-edits)
with Node 24.22.0 and instrumented release CLIs. Each cell gives fresh →
session median ms across five new processes. Each backend ran both
binaries consecutively. Native also has a separate reverse-order pair.
Readiness includes spawn. Edits include event delivery,
debounce and waiting for correct output.

| Backend | Ready | Leaf edit | Error | Repair | Next edit |
|---|---:|---:|---:|---:|---:|
| Native | 16.46 → 18.42 | 67.78 → 74.84 | 71.30 → 68.01 | 71.58 → 69.73 | 70.82 → 73.65 |
| Native, reverse order | 18.35 → 19.26 | 76.16 → 75.26 | 74.90 → 76.11 | 74.57 → 78.55 | 76.14 → 72.55 |
| Poll | 13.64 → 13.98 | 821.37 → 817.08 | 756.48 → 766.10 | 763.06 → 760.54 | 758.88 → 763.22 |

Every startup compiled once before readiness (#25), so there is no
mandatory second compile to accelerate. Two of ten native fresh sessions and one
of ten native prototype sessions also compiled the initial version once
after readiness. No poll session did. Edit, error, repair and next
edit took 1 / 2 / 2 / 1 compiles in every run. Recovery still reconciles
registrations. Native edit differences changed sign with run order.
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
on cache hits in both successful and failing evaluations. After saving
a callable, a late import admits the 1,025th path and flushes the active
sheets. The test seeds unused slots with shared fixture data to keep
the real admission threshold practical under Miri. Both declarations
still work within the compile. A saved function or mixin keeps the
evicted arena alive, remains inspectable and cannot run in a new compile.
The arena is released after the last reference drops. Recovery compiles
call both declarations successfully.

Miri (1.96.0-nightly, 3b1b0ef4d) passed all three session tests and the
six existing callback tests in the export. The [ownership guide](../../../docs/design/arena-lifetimes.md)
also calls out the general release leak probe. With bumpalo 3.20.4 in
the fuzz workspace it reported zero net live bytes in all 30 cases,
including saved callables after success and failure. That control uses
the patched compiler with the session unset. The measurements above
exercise an active session. Neither check proves safety for all inputs.

## What the session owns

Apply [session.patch](session.patch) only to an export. The diagnostic
CLI opts into a [session](session.rs) for its lifetime. The Rust driver
can select fresh or cached compilation in the same executable. The
shipped compiler and bindings are unchanged.

The project and watch measurements use filesystem inputs. The diagnostic
entry check accepts immutable text supplied with a local filesystem too.
That lets the #39 control vary source strings at a fixed URL and lets
sass-spec exercise the same parser on stdin. One-shot CLI calls start
with an empty session. Neither control measures reuse from a binding.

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
  for target in "--test arena_callbacks" "--lib session::tests"; do
    MIRIFLAGS=-Zmiri-disable-isolation cargo +nightly miri test -p grass_compiler \
      --no-default-features --features custom-builtin-fns $target
  done
  cargo run --release --manifest-path fuzz/Cargo.toml --bin leak_probe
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
done
for mode in fresh session; do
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

To measure the applied prototype with the revision runner, continue in
the same Bash shell from the repository root. The temporary index below
creates an unreferenced local commit and leaves the checkout and branch
unchanged. The commit ID depends on author and date. Compare tree IDs
to check the inputs.

```bash
prototype=$(
  set -e
  export GIT_INDEX_FILE="$w/prototype.index"
  git read-tree "$base"
  git apply --cached "$p/session.patch"
  for f in session.rs session_tests.rs; do
    git update-index --add --cacheinfo "100644,$(git hash-object -w "$p/$f"),crates/compiler/src/$f"
  done
  git update-index --add --cacheinfo "100644,$(git hash-object -w "$p/rebuild.rs"),crates/lib/examples/rebuild.rs"
  git commit-tree "$(git write-tree)" -p "$base" -m 'Local-only session gate for #31'
)
git rev-parse "$prototype^{tree}"
node bench/real-world/compare.mjs --routine --source-maps \
  --base "$base" --candidate "$prototype" --output "$w/protogate"
```
