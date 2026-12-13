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
   Bulma and Tabler, plus synthetic extensions as a separate control. Check the
   affected surface too, such as maps, watch edits, warm Node or forced WASM.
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
