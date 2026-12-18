# Reproduce the selector experiments

Run the Bash blocks in order from the repository root with Node 24,
Rust, Python 3, Git and a checkout of the pinned sass-spec submodule.
Use a quiet Mac for retired instructions. Keep the temporary directory
until the repeat and conformance checks finish.

## Prepare isolated revisions

The temporary index leaves the working tree and branch alone. Commit
IDs depend on local Git metadata. Check the source trees against the
measured trees.

```bash
set -euo pipefail
d="$PWD/bench/diagnostics/selectors"
out=$(mktemp -d /private/tmp/grass48.XXXXXXXX)
echo "$out"
base=50c50fd5cd8b3dc720c9ad9ab6ab7124bdb03be6
for project in uswds bootstrap bulma tabler; do
  bash bench/fixtures/fetch.sh "$project"
done
export CORPUS_CACHE="$PWD/bench/fixtures/fetched"
for name in lazy flag; do
  (
    export GIT_INDEX_FILE="$out/$name.index"
    git read-tree "$base"
    git apply --cached "$d/$name.patch"
    tree=$(git write-tree)
    case "$name" in
      lazy) test "$tree" = 14a2ee5ca58ad19384206ee03ad60c4a01150c3e ;;
      flag) test "$tree" = bfcbac2cb173b1d0f8604bcda3aa0c8c695d6b5e ;;
    esac
    git commit-tree "$tree" -p "$base" -m "Measure selector $name (#48)" > "$out/$name.sha"
  )
done
echo "$base" > "$out/base.sha"
for v in base lazy flag; do
  mkdir "$out/$v"
  git archive "$(cat "$out/$v.sha")" | tar -x -C "$out/$v"
done
```

## Release CLI

A temporary copy of the [routine runner](../../real-world/compare.mjs)
uses absolute imports and omits its final cleanup so the same CLI files
can be checked again. The two scratch build directories are recorded in
the reports under `builds.base.cli.path` and `builds.candidate.cli.path`. The [repeat](repeat.mjs) checks their SHA-256 digests,
compares the independent base builds, then repeats the two comparisons in
reverse order. It adds the 4k and 8k affected inputs from
[invisible-sibling-scaling.mjs](../invisible-sibling-scaling.mjs) to all
three comparisons. Those inputs exercise the same compiler through the
CLI without the original addon's pre-#69 growth assertions.

```bash
sed -e "s|from \"\./|from \"$PWD/bench/real-world/|g" -e '/^  rmSync(work,/d' \
  bench/real-world/compare.mjs > "$out/compare.mjs"
for v in lazy flag; do
  node "$out/compare.mjs" --routine --base "$base" \
    --candidate "$(cat "$out/$v.sha")" --output "$out/$v-gate"
done
# A short path, then the same depth and path length as the routine runner.
reports=("$out/lazy-gate/results.json" "$out/flag-gate/results.json")
node "$d/repeat.mjs" "${reports[@]}" "$out/repeat"
dest=$(node -p "require('path').join(require('os').tmpdir(), 'grass-compare-' + require('crypto').randomBytes(3).toString('hex'))")
node "$d/repeat.mjs" "${reports[@]}" "$dest"
mv "$dest" "$out/again"
```

For the longer 8k RSS check, reuse the same directory name after moving
the previous results. Keep the same two warmups and extend to 32 pairs.

```bash
mkdir "$dest"
cp "$out/again/siblings8000.scss" "$dest/"
node --input-type=module - "$out" "$dest" <<'JS'
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { measure } from "./bench/real-world/measure.mjs";
const [out, work] = process.argv.slice(2);
for (const label of ["flag", "control", "lazy"]) {
  const { builds, config } = JSON.parse(readFileSync(join(out, "again", label + ".json")));
  const record = { name: "siblings8000", synthetic: true, samples: [] };
  const fixture = { repo: work, entry: join(work, "siblings8000.scss"), paths: [] };
  await measure(record, fixture, work, builds, null, { ...config, runs: 32 });
  writeFileSync(join(out, label + "-rss.json"), JSON.stringify(record));
  console.log(label, record.metrics);
}
JS
mv "$dest" "$out/rss"
```

## Profiles

One expanded, quiet compile per CLI process. Use clean fixture checkouts
at the fetch pins. DHAT reports total bytes, blocks and live bytes at
the high-water mark. No tracing code is present in those builds. For the
CPU samples, use the unstripped release build before enabling DHAT.

```bash
echo '@forward "uswds";' > "$out/entry.scss"
inputs() {
  "$@" "$out/entry.scss" -I "$CORPUS_CACHE/uswds/packages"
  "$@" "$CORPUS_CACHE/bootstrap/scss/bootstrap.scss"
  "$@" "$CORPUS_CACHE/bulma/bulma.scss"
  "$@" "$CORPUS_CACHE/tabler/core/scss/tabler.scss"
  "$@" "$PWD/bench/fixtures/extend-synth.scss" -I "$PWD/bench/fixtures"
  "$@" "$out/repeat/siblings4000.scss"
  "$@" "$out/repeat/siblings8000.scss"
}
mkdir "$out/trace"
git archive "$base" | tar -x -C "$out/trace"
git -C "$out/trace" apply "$d/trace.patch"
(cd "$out/trace" && cargo build --locked --target-dir target --profile ci-spec -p grass)
inputs "$out/trace/target/ci-spec/grass" --quiet --no-source-map >/dev/null

(
  cd "$out/base"
  CARGO_PROFILE_RELEASE_STRIP=none cargo build --locked --target-dir target --release -p grass
  sample_project() {
    local label=$1
    shift
    samply record -s --unstable-presymbolicate --iteration-count 12 \
      -o "$out/$label.json.gz" target/release/grass "$@" --quiet --no-source-map >/dev/null
  }
  sample_project uswds "$out/entry.scss" -I "$CORPUS_CACHE/uswds/packages"
  sample_project bulma "$CORPUS_CACHE/bulma/bulma.scss"
)
heap() {
  (cd "$out/$v" && target/release/grass "$@" --quiet --no-source-map >/dev/null)
}
for v in base lazy flag; do
  (cd "$out/$v" && CARGO_PROFILE_RELEASE_STRIP=none cargo build --locked --target-dir target --release --features dhat-heap -p grass)
done
# With all three binaries ready, keep the input directories unchanged.
for v in base lazy flag; do
  echo "$v"
  inputs heap
done
```

Each DHAT call prints its summary and overwrites that export's
`dhat-heap.json`. Move it after each call to retain stack data.
Absolute paths and allocator behavior can affect small byte counts.

Count nonempty stacks across all iterations. Only the leaf frame gets a
self sample. Resolve addresses against the Grass image in samply's
sidecar, keeping other libraries in the denominator.

```bash
python3 - "$out" <<'PY'
import gzip
import json
import sys
from collections import Counter
from pathlib import Path

root = Path(sys.argv[1])
for name in ("uswds", "bulma"):
    with gzip.open(root / (name + ".json.gz")) as stream:
        profile = json.load(stream)
    symbols = json.loads((root / (name + ".json.syms.json")).read_text())
    image = next(lib for lib in symbols["data"] if lib["debug_name"] == "grass")
    by_address = {
        address: symbols["string_table"][image["symbol_table"][index]["symbol"]]
        for address, index in image["known_addresses"] if index is not None
    }
    counts = Counter()
    total = 0
    for thread in profile["threads"]:
        for stack in thread["samples"]["stack"]:
            if stack is None:
                continue
            total += 1
            leaf = thread["stackTable"]["frame"][stack]
            function = thread["frameTable"]["func"][leaf]
            resource = thread["funcTable"]["resource"][function]
            if resource < 0:
                continue
            lib = thread["resourceTable"]["lib"][resource]
            if lib is not None and profile["libs"][lib]["name"] == "grass":
                address = thread["frameTable"]["address"][leaf]
                counts[by_address.get(address, "")] += 1
    print(name, total, "nonempty stacks")
    for symbol, count in counts.items():
        if "SimpleSelector as core::hash" in symbol or "CompoundSelector::is_invisible" in symbol:
            print(count, symbol)
PY
```

## Correctness, layout and retention

Use the gate binaries for sass-spec and the two shared-selector cases.
Check expanded and compressed output. The ordering case is a known
difference from Dart Sass, so inspect that diff separately.

```bash
mkdir "$out/test-tmp"
for v in lazy flag; do
  (cd "$out/$v" && TMPDIR="$out/test-tmp" RUST_TEST_THREADS=1 cargo test --locked --target-dir target --features=macro)
  report="$out/$v-gate/results.json"
  cli=$(node -p "require('$report').builds.candidate.cli.path")
  ref=$(node -p "require('$report').builds.base.cli.path")
  GRASS_BINARY="$cli" python3 ci/check-sass-spec.py
  for f in check ordering; do
    for style in expanded compressed; do
      args=("--style=$style" --no-source-map "$d/$f.scss")
      "$ref" "${args[@]}" > "$out/base.css" 2> "$out/base.err"
      "$cli" "${args[@]}" > "$out/candidate.css" 2> "$out/candidate.err"
      cmp "$out/base.css" "$out/candidate.css"
      cmp "$out/base.err" "$out/candidate.err"
      npx -y sass@1.101.0 "${args[@]}" > "$out/dart.css"
      if [[ $f = check ]]; then
        cmp "$out/dart.css" "$out/candidate.css"
      else
        diff -u "$out/dart.css" "$out/candidate.css" || test $? = 1
      fi
    done
  done
done

for v in base lazy flag; do
  (
    cd "$out/$v"
    file=crates/compiler/src/selector/complex.rs
    cp "$file" complex.bak
    trap 'mv complex.bak "$file"' EXIT
    cat >> "$file" <<'RS'

#[test]
fn report_size() {
    println!("ComplexSelector {} B", std::mem::size_of::<ComplexSelector>());
}
RS
    cargo test --locked --target-dir target -p grass_compiler --lib report_size -- --nocapture
  )
done

for v in lazy flag; do
  (
    cd "$out/$v"
    cargo build --locked --target-dir target --profile ci-spec -p grass --lib
    rustc --edition=2021 -C opt-level=2 -C panic=abort \
      -L dependency=target/ci-spec/deps --extern grass=target/ci-spec/libgrass.rlib \
      fuzz/src/bin/leak_probe.rs -o target/ci-spec/leak_probe
    target/ci-spec/leak_probe --check
    LEAK_PROBE_ENTRY="$CORPUS_CACHE/bulma/bulma.scss" target/ci-spec/leak_probe --check
  )
done
```
