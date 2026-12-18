# Long-lived compiler state (#39)

On macOS 15.6.1 arm64 with rustc 1.94.0 (4a4ef493e), the compiler at
`7b8fab4dc47b8b958c1b6dd19fa910a2ea433a23` retained **826,440 bytes for
20,000 distinct variable names** on one thread. Reusing the names added
zero bytes. The separate module teardown profile below found a median
share under 1% in every project and case. Neither experiment changes the
shipped compiler.

## One new variable per iteration

The [allocation probe](../../../fuzz/src/bin/leak_probe.rs) uses a fresh
process for each row. All calls within a row run on the main thread with
the same options, virtual module and URL (`/virtual/entry.scss`). The
variable `$probe-00000` receives the result of a module function and is
read in a declaration. Each success must reproduce the reference CSS.
Recovery iterations first require the explicit `@error probe-failure`
after that declaration, then compile successfully with name 00000.
**Only the failed compile sees a new name** in the changing recovery case.

After a reference compile and 100 fixed-name iterations, the probe samples
live bytes before and after each 10,000-iteration batch. Stable rows keep
00000 throughout. Changing rows use 00001–10000, replay that set, then use
10001–20000. Samples include the constant harness and reference CSS. Each
iteration has dropped its input, result or error before sampling. Two
runs gave identical counts.

| Case | Live bytes after warmup | First Δ (B/iteration) | Replay Δ (B/iteration) | Second Δ (B/iteration) | Final live bytes |
| --- | ---: | ---: | ---: | ---: | ---: |
| stable | 11,326 | 0 | 0 | 0 | 11,326 |
| unique | 11,326 | 408,648 (40.865) | 0 | 417,792 (41.779) | 837,766 |
| stable-recovery | 11,335 | 0 | 0 | 0 | 11,335 |
| unique-recovery | 11,335 | 408,648 (40.865) | 0 | 417,792 (41.779) | 837,775 |

The probe counts outstanding Rust allocation requests in bytes. RSS,
allocator overhead and peak usage are outside this measurement. Growth
tracks new spellings even on error, consistent with
[`Identifier`](../../../crates/compiler/src/common.rs) inserting names into
the [thread-local Rodeo](../../../crates/compiler/src/interner.rs). The
counter covers the whole process and cannot attribute individual allocations.
Table capacity grows in steps. The observed 41.322 B/new name is specific
to these two batches of 11-byte names. The older `original_*_unique_explicit`
cases change only the entry URL and showed zero net growth.

As a project control, the same probe measured **zero net bytes** for each
unchanged USWDS, Bootstrap, Bulma and Tabler entry below (three warmups
and ten measured compiles per process). This does not quantify how often
an editing session introduces new names.

**Recommendation.** Treat continually generated identifiers as a retention
risk for long-lived workers. First measure distinct names per worker in
the intended host. Stable rebuilds alone give no reason to pay for a
second lookup on every identifier. For a host with sustained churn, test
a fixed builtin vocabulary with canonical keys and a per-compilation
table for other names. A builtin spelling must resolve identically whether
it came from Sass or the compiler. Keep normalization and verbatim names
distinct where required.

Clearing or swapping the thread table on return would invalidate or alias
copyable keys. A local key needs its originating table for resolution,
including during reentrant calls. Keep the owner alongside the parse arena
for escaped callables and provide ownership or promotion for independently
escaping values such as unknown units. A per-key `Rc` in arena nodes would
violate the [no-destructor rule](../../../crates/compiler/src/arena.rs).
Account for reused options, public ASTs, nested callback values and
cross-compilation equality before changing representation. Retained
callables must remain inspectable after failure or unwind, while invocation
from another compilation stays forbidden. Use the [callback
tests](../../../crates/compiler/tests/arena_callbacks.rs), the fixed and
changing probes, and project comparisons to evaluate such a prototype.
This experiment does not establish its cost or safety.

## Module teardown

The [timing patch](teardown.patch) brackets only
`Visitor::teardown_module_graph()` in `Drop` with `Instant`. It includes
scope draining, cycle breaking and destruction inside that call. Later
field drops are excluded. The [driver](teardown.rs) uses a separate release
build with the system allocator and no allocation counter. It reads each
SCSS entry once and appends a fixed-width variable assignment in memory.
Stable and changing successes alternate order, then a fresh name and a
trailing `@error` exercise failure, followed by a stable recovery. The URL
stays fixed. Every success matches the untouched entry's `from_path` CSS.
Every failure must return the requested message. Logging is quiet.

After three warmup rounds, each cell shows median teardown microseconds
and the median of ten individual teardown / compile wall-time ratios
([raw nanoseconds](teardown.csv)). The denominator covers the string API
call including dependency reads and the timer, excluding input preparation,
result checks and disposal. Errors skip CSS serialization.

| Project | Stable | Changing | Error | Recovery |
| --- | ---: | ---: | ---: | ---: |
| USWDS | 1,513 (0.91%) | 1,469 (0.91%) | 1,404 (0.94%) | 1,494 (0.92%) |
| Bootstrap | 119 (0.28%) | 110 (0.26%) | 112 (0.28%) | 111 (0.26%) |
| Bulma | 113 (0.08%) | 110 (0.08%) | 105 (0.08%) | 115 (0.08%) |
| Tabler | 165 (0.25%) | 159 (0.24%) | 159 (0.26%) | 161 (0.25%) |
| Synthetic extensions (control) | 0.60 (0.04%) | 0.67 (0.05%) | 0.65 (0.04%) | 0.60 (0.04%) |

**Recommendation.** Keep the cycle-breaking walk. USWDS has a measurable
cost (about 1.5 ms), but even that full interval includes work an arena
would still need, such as releasing callable closures. The samples cannot
predict savings from module IDs or account for changed lookup costs.
Revisit if a module-heavy project shows a larger share and profile the
graph traversal separately from scope cleanup before redesigning ownership.

## Reproduce from the repository root

Use a clean checkout with the pinned fixtures. The first commands follow
the CI allocation probe build. Each case is diagnostic, separate from the
fixed-input `--check` gate.

```sh
cargo build --locked --profile ci-spec -p grass --lib
rustc --edition=2021 -C opt-level=2 -C panic=abort \
  -L dependency=target/ci-spec/deps --extern grass=target/ci-spec/libgrass.rlib \
  fuzz/src/bin/leak_probe.rs -o target/ci-spec/leak_probe
target/ci-spec/leak_probe --check
for mode in stable unique stable-recovery unique-recovery; do
  target/ci-spec/leak_probe --identifiers "$mode"
done
```

Apply the timer only to a temporary export. The fixture pins come from
[fetch.sh](../../fixtures/fetch.sh) at the measured revision.

```bash
set -euo pipefail
for project in uswds bulma bootstrap tabler; do
  bash bench/fixtures/fetch.sh "$project"
done
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git archive 7b8fab4dc47b8b958c1b6dd19fa910a2ea433a23 | tar -x -C "$work"
git -C "$work" apply "$PWD/bench/diagnostics/retention/teardown.patch"
mkdir -p "$work/crates/compiler/examples"
cp bench/diagnostics/retention/teardown.rs "$work/crates/compiler/examples/"
cargo build --locked --release --manifest-path "$work/Cargo.toml" -p grass_compiler --example teardown
bin="$work/target/release/examples/teardown"
root="$PWD/bench/fixtures/fetched"
echo '@forward "uswds";' > "$work/entry.scss"
LEAK_PROBE_ENTRY="$work/entry.scss" LEAK_PROBE_LOAD_PATH="$root/uswds/packages" \
  target/ci-spec/leak_probe --check
for entry in bootstrap/scss/bootstrap.scss bulma/bulma.scss tabler/core/scss/tabler.scss; do
  LEAK_PROBE_ENTRY="$root/$entry" target/ci-spec/leak_probe --check
done
echo project,round,case,total_ns,teardown_ns
"$bin" uswds "$work/entry.scss" "$root/uswds/packages"
"$bin" bootstrap "$root/bootstrap/scss/bootstrap.scss"
"$bin" bulma "$root/bulma/bulma.scss"
"$bin" tabler "$root/tabler/core/scss/tabler.scss"
"$bin" extensions "$PWD/bench/fixtures/extend-synth.scss"
```
