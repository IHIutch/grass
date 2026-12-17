# Repeated Sass collection updates (#30)

This experiment keeps the public `Value::List(Rc<Vec<Value>>, …)` and
`SassMap` representations. Both patches are opt-in diagnostics against
`73e901d0d6e69acb8dec560cdc234bd30fc39644`. Neither runs in a normal build.

## Where the copies come from

A variable read clones the collection handle. In an assignment like
`$x: map.set($x, $i, $i)`, the destination still holds the original while
the builtin runs. Even with no other readers, every iteration copies the
entries and can also copy the lookup index. List append similarly clones
the vector before pushing.

The base release CLI spent 17.87 MB in allocations under map.merge on USWDS.
On Bulma, map.merge accounted for 13.51 MB and map.set for 5.74 MB.
List append accounted for 1.12 MB on each. These are inclusive DHAT stack
totals, including index work, for one expanded compile per project. The
corresponding samply profiles had only one sample in SassMap::insert each
(138 and 115 total samples). They support no precise CPU percentage.
The experiment targets copies and scaling, with project instructions as
the check on end-to-end impact.

## What the projects actually update

The trace counts individual writes before mutation, excluding map literals.
Sizes are entry counts before the write at p50 / p95 / maximum. Shared means
more than one strong reference. The last two columns show base → experiment.
Index counts include overwrites, which leave the index intact.

| Project | Operation | Writes | Size | Shared entries | Shared index |
| --- | --- | ---: | ---: | ---: | ---: |
| USWDS | list.append on a list | 3,599 | 0 / 1 / 2 | 3,599 → 0 | — |
| USWDS | merge append | 8,337 | 27 / 460 / 594 | 710 → 20 | 318 → 1 |
| USWDS | merge overwrite | 35 | 27 / 130 / 131 | 3 → 1 | 25 → 0 |
| Bulma | list.append on a list | 1,674 | 2 / 9 / 14 | 1,674 → 0 | — |
| Bulma | merge overwrite | 30,165 | 3 / 3 / 3 | 30,165 → 10,055 | 0 → 0 |
| Bulma | set append | 882 | 10 / 19 / 20 | 840 → 0 | 504 → 0 |
| Bulma | set overwrite | 627 | 18 / 21 / 21 | 627 → 0 | 627 → 0 |

The probes cover SassMap::merge, non-nested map.set and the list arm of
list.append. They omit outer writes rebuilding nested paths. The two projects
exercise different parts of the implementation. A larger vector reservation
alone cannot help the three-entry overwrites. A persistent tree could add
overhead to the many tiny lists and maps.

## Prototype

`reuse.patch` recognizes direct assignments with the same unqualified variable
as the first positional argument. It evaluates **all** arguments first, then
releases the old binding immediately before calling the resolved append, set
or merge builtin. Remaining aliases still trigger normal copy-on-write.
The regular insertion path installs the result. Source maps, explicit
`!global`, namespaced destinations and calls through wrappers are outside
the experiment. A local assignment that would shadow a global leaves it alone.

### Native scaling

Median compile time in microseconds with the system allocator. Each binary
ran three times in alternating order. Each cell is the median of those
three [invocation medians](scaling.csv). Each invocation uses two warmups
and five measured compiles per case.
Append and set grow from empty and emit only the length or last value.
The driver generates a literal map of the indicated size before timing.
Each timed compile parses that literal, merges a single key 1,000 times
and emits its final value. Setup makes no calls to map.set.

| Operation | Sizes | Base (µs) | Reuse (µs) |
| --- | --- | --- | --- |
| list.append | 500 / 1,000 / 2,000 / 4,000 | 959 / 3,401 / 12,668 / 59,637 | 156 / 248 / 439 / 821 |
| map.set | 200 / 400 / 800 / 1,600 | 1,358 / 5,476 / 21,017 / 82,271 | 118 / 175 / 296 / 538 |
| map.merge overwrite | 4 / 8 / 32 / 128 | 463 / 498 / 744 / 1,813 | 338 / 373 / 366 / 387 |

At the last doubling, compile time grew 4.71× for append and 3.91× for set
on the base, versus 1.87× and 1.82× with reuse. This applies to direct
rebinding loops without retained aliases. Keeping every previous version
alive still requires a copy on every iteration.

### Project comparison

macOS 15 (Darwin 24.6.0), arm64, rustc 1.94.0 (4a4ef493e), Node 24.22.0.
The runner rebuilt both release CLIs with the same toolchain and manifest
pins. It alternated order over two warmups and eight measured pairs with
expanded CSS and source maps disabled.

The measured local commit was `1266124a9d7e6780f6877135ff23af66ff2b6d2a`.
[Reproduce](#reproduce) builds the same tree from the published patch.

| Project | Retired instructions (millions) | Wall time (ms) | Peak RSS (MiB) |
| --- | ---: | ---: | ---: |
| USWDS | 1399.21 → 1397.18 (−0.15%) | 124.52 → 125.04 (+0.42%) | 45.37 → 44.89 (−1.05%) |
| Bootstrap | 496.28 → 496.51 (+0.05%) | 40.39 → 40.34 (−0.13%) | 16.98 → 16.98 (0%) |
| Bulma | 1363.70 → 1355.55 (−0.60%) | 108.84 → 108.30 (−0.50%) | 21.66 → 21.61 (−0.22%) |
| Tabler | 653.90 → 653.88 (≈0%) | 55.47 → 55.48 (+0.01%) | 27.11 → 27.06 (−0.17%) |
| Synthetic extensions (control) | 32.31 → 32.31 (−0.01%) | 5.53 → 5.51 (−0.45%) | 5.27 → 5.23 (−0.59%) |

A repeat through the same suite with hash-checked copies of the two builds
again put Bulma at −0.60% instructions. The worst project increases across
both runs were Bootstrap instructions (+0.12%) and peak RSS (+3.22%, flat
on the first run), and USWDS wall time (+0.43%). The short extension
control varied from −0.45% to +4.42% time with instructions within 0.01%.
[Raw paired samples](samples.csv) include warmups. Median project time
changed −0.06% then −0.07%, and total time −0.02% then +0.03%. Treat
project wall time as flat. Neither run crossed the 1% instruction gate.

Both runs matched Dart Sass 1.101.0 CSS for the four projects, base CSS for
the control and base diagnostics throughout. The experimental build passed
`cargo test --features=macro`, `cargo clippy --features=macro -- -D warnings`
and `python3 ci/check-sass-spec.py` (13,888/13,888). The [leak probe](../../README.md)
reported zero net live bytes after warmup for arena payloads, module failure
then recovery, and Bulma. The checked fixture covers ordered iteration,
equivalent numeric keys in an indexed map, aliases, self-reference
and local shadowing. No binding or public value type changes were made.

## Recommendation

Keep the existing representation. Investigate destination reuse for workloads
that repeatedly rebind a growing collection. The project results give little
reason to change storage globally. Do not ship this patch as-is. It uses
function addresses to recognize builtins, duplicates scope selection and
temporarily writes null on a path that assumes errors abort the compile.
A production version should use explicit builtin metadata, share assignment
resolution with the environment and validate before releasing the binding.
Test recovery within a live environment and source-map provenance before
expanding coverage.

## Reproduce

Run these Bash blocks in order from the PR checkout with the base commit
available locally. The temporary Git index creates a scratch commit without
changing your branch, staged files or working tree. Its SHA can vary with
author and date, so check the tree against the measured source.

```bash
set -eu
d="$PWD/bench/diagnostics/collections"
out=$(mktemp -d)
base=73e901d0d6e69acb8dec560cdc234bd30fc39644
candidate=$(
  set -e
  export GIT_INDEX_FILE="$out/index"
  git read-tree "$base"
  git apply --cached "$d/reuse.patch"
  tree=$(git write-tree)
  test "$tree" = 2efa3402f4144d7a746950afed2fe2c16967390d
  git commit-tree "$tree" -p "$base" -m "Benchmark collection reuse"
)
echo "$out $candidate"
```

### Run the project comparison

Use the scratch SHA in the routine runner. The output directory must be new.

```bash
node bench/real-world/compare.mjs --routine --base "$base" \
  --candidate "$candidate" --output "$out/projects"
```

### Run the scaling driver

Build both revisions from their archives with the same toolchain. The
driver uses the system allocator and checks the full CSS on every compile.

```bash
for role in base reuse; do
  revision=$base
  if [ "$role" = reuse ]; then revision=$candidate; fi
  mkdir "$out/$role-src"
  git archive "$revision" | tar -xf - -C "$out/$role-src"
  (
    cd "$out/$role-src"
    cargo build --locked --release -p grass --target-dir target
    rustc --edition 2021 -C opt-level=3 -C panic=abort -C lto \
      -L dependency=target/release/deps --extern grass=target/release/libgrass.rlib \
      "$d/scaling.rs" -o "$out/$role"
    target/release/grass --stdin < "$d/check.scss" > "$out/$role.css"
    diff -u "$d/check.css" "$out/$role.css"
  )
done
npx --yes sass@1.101.0 --stdin < "$d/check.scss" | diff -u "$d/check.css" -
```

Alternate the starting binary across three pairs and take the median of
each row's three invocation medians.

```bash
python3 - "$out" <<'PY'
import csv
import statistics
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

out = Path(sys.argv[1])
samples = defaultdict(list)
for order in [("base", "reuse"), ("reuse", "base"), ("base", "reuse")]:
    for role in order:
        result = subprocess.check_output([out / role], text=True)
        for row in csv.DictReader(result.splitlines()):
            key = row["operation"], row["size"], role
            samples[key].append(int(row["median_us"]))

print("operation,size,role,median_us,run1,run2,run3")
for key, values in samples.items():
    assert len(values) == 3
    print(*key, statistics.median(values), *values, sep=",")
PY
```

### Sharing counts

Use the manifest pins in the routine runner's cache. Verify the checkouts
before tracing. Run this last so instrumentation stays out of timed builds.

```bash
cache=${CORPUS_CACHE:-"$PWD/bench/real-world/.cache"}
for project in uswds bulma; do
  pin=$(node -p "require('./bench/real-world/manifest.json').projects.find(p => p.name === '$project').commit")
  test "$(git -C "$cache/$project" rev-parse HEAD)" = "$pin"
done
echo '@forward "uswds";' > "$out/entry.scss"
for role in base reuse; do
  (
    cd "$out/$role-src"
    git apply "$d/trace.patch"
    cargo build --profile ci-spec -p grass --target-dir target
    target/ci-spec/grass "$out/entry.scss" -I "$cache/uswds/packages" \
      > "$out/$role-uswds.css" 2> "$out/$role-uswds.trace"
    target/ci-spec/grass "$cache/bulma/bulma.scss" \
      > "$out/$role-bulma.css" 2> "$out/$role-bulma.trace"
    for project in uswds bulma; do
      echo "$role $project"
      python3 "$d/trace.py" < "$out/$role-$project.trace"
    done
  )
done
```
