# Reproduce the CSS tree measurements

Use Bash from the repository root, macOS with Xcode command line tools,
Node 24, Rust, Python 3 and samply. Initialize the pinned sass-spec
submodule. Run one job at a time on a quiet machine. The compiler changes
below only apply to scratch exports of the measured revision.

## Source and inputs

The index files are private to the experiment. The commit IDs will depend
on local Git metadata, so check the trees before building. Apply each
patch to the **same base**.

```bash
set -euo pipefail
root="$PWD"
base=ca3a557e7cf31c5c2af82561749f39b9ff5dc0f8
d="$root/bench/diagnostics/css-tree"
out=$(mktemp -d /private/tmp/grass32.XXXXXX)
echo "$out"
export CORPUS_CACHE="$root/bench/fixtures/fetched"
for p in uswds bootstrap bulma tabler; do
  bash bench/fixtures/fetch.sh "$p"
done
echo "$base" > "$out/base.sha"
for v in links lists; do
  (
    export GIT_INDEX_FILE="$out/$v.index"
    git read-tree "$base"
    git apply --cached "$d/$v.patch"
    tree=$(git write-tree)
    case "$v" in
      links) test "$tree" = 0f2dac7319da4e2f3adc36160dbaff6b892f3bef ;;
      lists) test "$tree" = 3d255c92f7b6895688e51d18606d728485aeba84 ;;
    esac
    git commit-tree "$tree" -p "$base" -m "Measure CSS tree $v (#32)" > "$out/$v.sha"
  )
done
for v in base links lists; do
  mkdir "$out/$v"
  git archive "$(cat "$out/$v.sha")" | tar -x -C "$out/$v"
done
echo '@forward "uswds";' > "$out/entry.scss"
python3 - "$out" <<'PY'
from pathlib import Path
import sys
for n in (4000, 8000):
    rules = ''.join(f'.x{i} {{}}\n' for i in range(n))
    Path(sys.argv[1], f'siblings{n}.scss').write_text('.a {\n' + rules + 'a: b;\n' * n + '}\n')
PY

inputs() {
  "$@" uswds "$out/entry.scss" -I "$CORPUS_CACHE/uswds/packages"
  "$@" bootstrap "$CORPUS_CACHE/bootstrap/scss/bootstrap.scss"
  "$@" bulma "$CORPUS_CACHE/bulma/bulma.scss"
  "$@" tabler "$CORPUS_CACHE/tabler/core/scss/tabler.scss"
  "$@" extend "$root/bench/fixtures/extend-synth.scss" -I "$root/bench/fixtures"
  "$@" siblings4000 "$out/siblings4000.scss"
  "$@" siblings8000 "$out/siblings8000.scss"
}
```

## Baseline profiles and operation counts

Use clean fixture directories and keep them fixed. Collect CPU samples
before replacing the unstripped release binary with a heap build.
Check the ordering fixture here before trying the prototypes.

```bash
(
  cd "$out/base"
  CARGO_PROFILE_RELEASE_STRIP=none cargo build --locked --release --target-dir target -p grass
)
for style in expanded compressed; do
  args=("--style=$style" --no-source-map "$d/../selectors/ordering.scss")
  "$out/base/target/release/grass" "${args[@]}" > "$out/base.$style.css"
  npx -y sass@1.101.0 "${args[@]}" > "$out/dart.$style.css"
  diff -u "$out/dart.$style.css" "$out/base.$style.css" || test $? = 1
done
sample_project() {
  local label=$1
  shift
  samply record -s --unstable-presymbolicate --iteration-count 12 \
    -o "$out/$label.json.gz" "$out/base/target/release/grass" "$@" --quiet --no-source-map >/dev/null
}
inputs sample_project
mkdir "$out/counts"
git archive "$base" | tar -x -C "$out/counts"
(
  cd "$out/counts"
  git apply "$d/counts.patch"
  cargo build --locked --profile ci-spec --target-dir target -p grass --bin grass
  count() { echo "$1"; shift; target/ci-spec/grass "$@" --quiet --no-source-map >/dev/null; }
  inputs count
)
```

For CPU attribution follow the [selector profile example](../selectors/reproduce.md#profiles).
Instead of stopping at the leaf, follow `stackTable.prefix` to the root.
Count a stack at most once for each named Grass method, including recursive
calls. Keep all nonempty stacks in the denominator.

## Release CLI

Keep the routine runner's built files for subsequent checks. The temporary
copy only redirects imports and skips cleanup. Reuse the
[selector repeat](../selectors/repeat.mjs) unchanged. Its first slot
(`lazy`) now holds the links experiment and its second (`flag`) holds
the lists experiment. It checks binary hashes, measures the two bases
against one another and repeats both comparisons with sibling controls.

```bash
sed -e "s|from \"\./|from \"$PWD/bench/real-world/|g" -e '/^  rmSync(work,/d' \
  bench/real-world/compare.mjs > "$out/compare.mjs"
for v in links lists; do
  node "$out/compare.mjs" --routine --base "$base" \
    --candidate "$(cat "$out/$v.sha")" --output "$out/$v-gate"
done
dest=$(node -p "require('path').join(require('os').tmpdir(), 'grass-compare-' + require('crypto').randomBytes(3).toString('hex'))")
node "$d/../selectors/repeat.mjs" "$out/links-gate/results.json" "$out/lists-gate/results.json" "$dest"
mv "$dest" "$out/repeat"
mv "$out/repeat/lazy.json" "$out/repeat/links.json"
mv "$out/repeat/flag.json" "$out/repeat/lists.json"
```

For the longer Bootstrap and Tabler check, keep both warmups and
increase the measured sample to 32 pairs. Reuse the same exported
fixture for lists and the control.

```bash
node --input-type=module - "$out" <<'JS'
import { readFileSync, writeFileSync, mkdtempSync, rmSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { prepareProject } from "./bench/real-world/fixtures.mjs";
import { measure } from "./bench/real-world/measure.mjs";
const out = process.argv[2];
const { projects } = JSON.parse(readFileSync("bench/real-world/manifest.json"));
const work = mkdtempSync(join(tmpdir(), "grass-compare-"));
try {
  for (const name of ["bootstrap", "tabler"]) {
    const fixture = prepareProject(projects.find(p => p.name === name), join(work, "fixture"), false);
    for (const label of ["lists", "control"]) {
      const { builds, config } = JSON.parse(readFileSync(join(out, "repeat", label + ".json")));
      const record = { name, samples: [] };
      await measure(record, fixture, work, builds, null, { ...config, runs: 32 });
      writeFileSync(join(out, label + "-" + name + ".json"), JSON.stringify(record));
      console.log(label, name, record.metrics);
    }
    rmSync(join(work, "fixture"), { recursive: true });
  }
} finally { rmSync(work, { recursive: true }); }
JS
```

## Heap and phase probes

Build all three DHAT binaries before collecting the final numbers.
Avoid adding files to the directory containing the USWDS entry during
the runs. The following helper saves each profile before the next run
overwrites it. In the baseline profile
sum `pps[].tb` once per allocation site whose `fs` contains a frame
in `ftbl` for `CssTree::add_child` at the indicated base line.

```bash
for v in base links lists; do
  (
    cd "$out/$v"
    CARGO_PROFILE_RELEASE_STRIP=none cargo build --locked --target-dir target \
      --release --features dhat-heap -p grass --bin grass
  )
done
mkdir "$out/fixed"
heap() {
  local label=$1
  shift
  echo "$v $label"
  target/release/grass "$@" --quiet --no-source-map > "$out/fixed/$v-$label.css"
  cmp "$out/fixed/base-$label.css" "$out/fixed/$v-$label.css"
  mv dhat-heap.json "$out/fixed/$v-$label.dhat.json"
}
for v in base links lists; do (cd "$out/$v" && inputs heap); done
```

The separate [phase probe](phases.patch) uses the macOS process counter.
It adds the already locked libc version to the compiler's direct
dependencies in each export and restores the sources after building.

```bash
for v in base links lists; do
  (
    cd "$out/$v"
    git apply "$d/phases.patch"
    trap 'git apply -R "$d/phases.patch"' EXIT
    cargo build --locked --target-dir target --release -p grass --bin grass
    cp target/release/grass "$out/$v-phase"
  )
done
phase() {
  local label=$1
  shift
  for i in {1..10}; do
    if (( i % 2 )); then order="base links lists"; else order="lists links base"; fi
    for v in $order; do
      echo "$label $i $v"
      "$out/$v-phase" "$@" --quiet --no-source-map > "$out/out.css"
      cmp "$out/fixed/base-$label.css" "$out/out.css"
    done
  done
}
inputs phase
```

Each invocation writes the back-to-back probe, finish and serialize
counts to stderr. Discard rounds 1 and 2. Take the median of the
remaining eight counts per input, version and phase.

## Correctness and retention

Use the gate binaries for the two shared-selector cases and sass-spec.
The `ordering` check compares each compiler to its own recorded baseline.
The `check` case must agree across all compilers.

```bash
for style in expanded compressed; do
  for f in check ordering; do
    args=("--style=$style" --no-source-map "$root/bench/diagnostics/selectors/$f.scss")
    npx -y sass@1.101.0 "${args[@]}" > "$out/dart-$f-$style.css"
    for v in links lists; do
      for role in base candidate; do
        cli=$(node -p "require('$out/$v-gate/results.json').builds.$role.cli.path")
        "$cli" "${args[@]}" > "$out/$v-$role-$f-$style.css" 2> "$out/$v-$role-$f-$style.err"
        test ! -s "$out/$v-$role-$f-$style.err"
        if [[ $f = check ]]; then
          cmp "$out/dart-$f-$style.css" "$out/$v-$role-$f-$style.css"
        else
          cmp "$out/dart.$style.css" "$out/dart-$f-$style.css"
          cmp "$out/base.$style.css" "$out/$v-$role-$f-$style.css"
        fi
      done
    done
    echo "ok $style $f"
  done
done
for v in links lists; do
  report="$out/$v-gate/results.json"
  cli=$(node -p "require('$report').builds.candidate.cli.path")
  GRASS_BINARY="$cli" python3 ci/check-sass-spec.py
  r=$(dirname "$cli")
  rustc --edition=2021 -C opt-level=2 -C panic=abort -L dependency="$r/deps" \
    --extern grass="$r/libgrass.rlib" fuzz/src/bin/leak_probe.rs -o "$out/$v-probe"
  "$out/$v-probe" --check
  LEAK_PROBE_ENTRY="$CORPUS_CACHE/bulma/bulma.scss" "$out/$v-probe" --check
  mkdir -p "$out/test-tmp"
  (cd "$out/$v" && TMPDIR="$out/test-tmp" RUST_TEST_THREADS=1 \
    cargo test --locked --target-dir target --features=macro --no-fail-fast)
done
```

For the isolated watch reruns use the same private temporary directory
and single test thread. Run `cargo test --locked --target-dir target
--features=macro -p grass --test cli -- watch_ignores_unrelated_sibling_dir --exact`
three times in each export, including base.

Check release sizes without the test-only field. The assertions below
are specific to the measured target and compiler.

```bash
for v in base links lists; do
  case "$v" in
    base) bytes=168 ;;
    links) bytes=128 ;;
    lists) bytes=184 ;;
  esac
  (
cd "$out/$v"
file=crates/compiler/src/evaluate/css_tree.rs
cp "$file" backup
trap 'mv backup "$file"' EXIT
cat >> "$file" <<RS

const _: () = {
    assert!(size_of::<CssTree>() == $bytes);
    assert!(size_of::<RefCell<Option<CssStmt>>>() == 104);
    assert!(size_of::<CssTreeIdx>() == 8);
    assert!(size_of::<Vec<CssTreeIdx>>() == 24);
    assert!(size_of::<Option<(CssTreeIdx, std::num::NonZeroUsize)>>() == 16);
    assert!(size_of::<Option<std::num::NonZeroUsize>>() == 8);
    assert!(size_of::<(CssTreeIdx, CssTreeIdx)>() == 16);
    assert!(size_of::<(CssTreeIdx, Vec<CssTreeIdx>)>() == 32);
};
RS
cargo check --locked --release -p grass --target-dir target
  )
done
```

For test layout, append this test temporarily to
`crates/compiler/src/evaluate/css_tree.rs` in each export. Run
`cargo test --locked --target-dir target -p grass_compiler --lib report_layout -- --nocapture`
and restore the file. Use the uninstrumented exports because the
operation counters enlarge the tree.

```rust
#[test]
fn report_layout() {
    use std::mem::size_of;
    println!("tree={} slot={} index={} list={} link={} handle={} parent_bucket={} children_bucket={}",
        size_of::<CssTree>(), size_of::<RefCell<Option<CssStmt>>>(), size_of::<CssTreeIdx>(),
        size_of::<Vec<CssTreeIdx>>(), size_of::<Option<(CssTreeIdx, std::num::NonZeroUsize)>>(),
        size_of::<Option<std::num::NonZeroUsize>>(), size_of::<(CssTreeIdx, CssTreeIdx)>(),
        size_of::<(CssTreeIdx, Vec<CssTreeIdx>)>());
}
```

Once done, remove the temporary build directories listed under
`builds.*.cli.path` in the two gate reports and the disposable exports.
Keep the JSON reports and profiles for inspection.
