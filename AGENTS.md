# Working on Grass

Follow [CONTRIBUTING.md](CONTRIBUTING.md) for builds, conformance tests and
profiling. These additional rules apply to performance work.

## Choose changes from real projects

- Profile a representative project before optimizing. Record the hot path,
  workload and metric you expect to improve. Before changing architecture,
  collect fresh CPU and allocation profiles after the smaller fixes land.
- Use project results to judge user impact. Use synthetic cases to explain a
  mechanism or protect a worst case. If only the stress case improves, describe
  the input that triggers it and limit the claim to that input.
- Reprofile before choosing the next optimization. A previous ranking can go
  stale as soon as a change lands.

## Verify each performance PR

1. Fetch the target branch and compare the candidate with its merge base in
   one session, using the same toolchain, build profile and pinned inputs.
   Rebuild both revisions. Record both SHAs and the exact command.
2. Follow the [benchmark guide](bench/README.md). Include USWDS, Bootstrap,
   Bulma, Tabler and Vuetify, plus synthetic extensions as a separate control.
   Check the affected surface too, such as maps, watch edits, warm Node or
   forced WASM.
3. Report per-project instruction counts, wall time and peak RSS, including the
   worst regression. Investigate any project with over 1% more instructions.
   Repeat noisy results and resolve or explicitly review regressions before
   merging. Never hide a regression in an average. Mark unavailable metrics.
4. Check CSS bytes, diagnostics, relevant tests and sass-spec for compiler
   changes. Check retained allocations across repeated compiles and error
   recovery when changing lifetimes or caches. Treat failed or differing
   outputs as correctness findings before making speed claims.
5. Include the evidence requested by the [PR template](.github/pull_request_template.md)
   even when opening a PR through a CLI or agent.

Run the full pinned corpus weekly and before releases or broad performance
claims. Compare both the release CLI and warm native Node addon. Report the
median project change and the change in total compile time separately.

## Run the routine comparison

When the revision runner is available, commit the candidate and run this
from the repository root with a fresh output directory. On Linux, install
GNU time and Valgrind and append `--cachegrind` to collect instructions
and apply the 1% check. macOS collects retired instructions by default.

```bash
node bench/real-world/compare.mjs --routine \
  --base "$(git merge-base HEAD origin/master)" --output /tmp/grass-pr
```

On branches without that runner, follow the [performance gate](CONTRIBUTING.md#performance-gate)
on macOS. If `--workload all` omits Bulma, Tabler or Vuetify, keep the rebuilt
candidate and run the missing comparisons with the same base. The following
Bash commands fetch the manifest pins into new directories.

```bash
(
  set -eu
  base=$(git merge-base HEAD origin/master)
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  result=0
  for name in bulma tabler vuetify; do
    read -r url pin entry < <(node -e '
      const p = require("./bench/real-world/manifest.json").projects
        .find(p => p.name === process.argv[1])
      console.log(p.git, p.commit, p.entry)
    ' "$name")
    git init -q "$work/$name"
    git -C "$work/$name" fetch -q --depth=1 "$url" "$pin"
    git -C "$work/$name" checkout -q --detach "$pin"
    bash bench/scripts/perf.sh compare --base "$base" \
      --entry "$work/$name/$entry" --label "$name" || result=1
  done
  exit "$result"
)
```
