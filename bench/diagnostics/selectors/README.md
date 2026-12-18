# Complex selector costs after #69

[Issue #48](https://github.com/IHIutch/grass/issues/48) asks whether to defer
component hashing or remember invisibility. These are separate experiments
on `50c50fd5cd8b3dc720c9ad9ab6ab7124bdb03be6`. Neither patch is part of
a normal build.

## Where the work happens

A release samply profile of 12 CLI invocations per project found just 3
self samples in `SimpleSelector::hash` and 5 in
`CompoundSelector::is_invisible` among 1,435 nonempty USWDS stacks.
Bulma had 4 and 2 respectively among 1,253. Hashing also serves other
callers, and inlining can hide work in the caller. These counts motivate
measuring the operations directly. They cannot resolve a speedup.

The [trace](trace.patch) gives each ordinary construction a pair of markers
shared by its clones. The first records any call to `ComplexSelector::hash`.
The second excludes calls inside another constructor's eager component
hash, which can visit nested pseudo arguments. Here “key use” counts
only observed hash calls outside construction. Reading an outer selector's
cached hash does not call `hash` on its nested selectors or mark them
as used. Both markers counted the same constructions on these inputs.
Transients are comparison-only and excluded from the denominator.
Equal values constructed separately count separately.

| Input | Ordinary | Transient | Observed key use | No observed key use |
| --- | ---: | ---: | ---: | ---: |
| USWDS | 13,402 | 0 | 123 | 13,279 (99.08%) |
| Bootstrap | 4,647 | 0 | 179 | 4,468 (96.15%) |
| Bulma | 11,608 | 24 | 153 | 11,455 (98.68%) |
| Tabler | 10,252 | 0 | 332 | 9,920 (96.76%) |
| Synthetic extensions | 1,104 | 0 | 16 | 1,088 (98.55%) |
| Invisible siblings 4k | 8,001 | 0 | 0 | 8,001 (100%) |
| Invisible siblings 8k | 16,001 | 0 | 0 | 16,001 (100%) |

Visibility cells show **complex selector walks / components visited**.
Each call stops at its first invisible component. Recursive pseudo
arguments count in the calling phase. Tree queries cover the selector
guard in `CssTree::is_stmt_visible`. Final serialization starts after
`Visitor::finish` and includes statement checks and lookahead. Other
evaluation includes extension and selector construction paths.

| Input | Tree queries | Final serialization | Other evaluation |
| --- | ---: | ---: | ---: |
| USWDS | 196 / 377 | 32,817 / 45,291 | 14,932 / 20,074 |
| Bootstrap | 30 / 30 | 11,405 / 14,650 | 5,442 / 6,928 |
| Bulma | 0 / 0 | 19,657 / 23,221 | 9,402 / 11,074 |
| Tabler | 80 / 81 | 23,002 / 32,353 | 10,937 / 15,179 |
| Synthetic extensions | 0 / 0 | 1,110 / 1,290 | 752 / 768 |
| Invisible siblings 4k | 4,000 / 8,000 | 8,003 / 16,003 | 8,002 / 16,002 |
| Invisible siblings 8k | 8,000 / 16,000 | 16,003 / 32,003 | 16,002 / 32,002 |

For [#32](https://github.com/IHIutch/grass/issues/32), keep the current
sibling cache as the baseline. The synthetic case visits two components
per empty sibling in the tree even with thousands of later declarations.
On the projects, at most 377 component visits came from tree queries.
Measure parent and position lookups and finalization independently.
These counters cannot tell us how expensive the tree's maps are.

## Experiments

[Lazy hashing](lazy.patch) computes the same Fx hash on first use. A
separate validity bit accommodates zero. A clone copies the current
cache state, so two copies made before first use can hash independently.
The counts above therefore do not predict the exact number of hashes
saved. Equality still compares components, independent of cache state,
line breaks and original status. The debug guard still rejects transient
keys.

[Cached invisibility](flag.patch) leaves hashing alone and evaluates the
existing short-circuit predicate once per construction, including transients.
It pays that cost even for selectors never queried. The bit belongs to the
complex selector. The shared `ExtendedSelector` still reads the current
list after `set_inner`, and the tree still needs its invalidation hook.
Bogus combinator filtering remains context-dependent and separate.

## Paired release measurements

[Reproduce the experiments](reproduce.md) with the pins in the
[manifest](../../real-world/manifest.json). macOS 15.6.1 arm64,
rustc 1.94.0 (4a4ef493e), Node 24.22.0. The routine runner rebuilt
the base for each patch. Scratch commits were
`7794b79b92ef69e7fdc47df3e5f8bf9cae31f94a` (lazy) and
`b085db62ea752a53aca5ae3437a109864260e349` (flag).
The reproduction checks the tree IDs so it works without those commits.

Each cell is base → prototype, medians of eight alternating pairs after
two warmups. CSS was expanded with maps off. CLI time includes launch.
The project and extension rows below use the first run. The two sibling
rows use the repeat with a working directory matching the routine path
length and depth. Synthetic inputs are excluded from project changes.

### Lazy hash

| Input | Retired instructions (M) | CLI time (ms) | Peak RSS (MiB) |
| --- | ---: | ---: | ---: |
| USWDS | 1411.374 → 1408.297 (−0.22%) | 125.489 → 125.676 | 45.422 → 45.391 |
| Bootstrap | 502.446 → 501.740 (−0.14%) | 40.484 → 40.459 | 17.031 → 17.078 |
| Bulma | 1369.111 → 1367.133 (−0.14%) | 108.503 → 108.604 | 21.492 → 21.648 |
| Tabler | 660.505 → 658.855 (−0.25%) | 55.279 → 55.319 | 27.125 → 27.250 |
| Synthetic extensions | 32.450 → 32.388 (−0.19%) | 5.580 → 5.572 | 5.266 → 5.250 |
| Invisible siblings 4k | 116.224 → 114.398 (−1.57%) | 12.107 → 12.417 | 13.844 → 13.797 |
| Invisible siblings 8k | 182.723 → 179.005 (−2.03%) | 17.209 → 17.080 | 21.781 → 21.766 |

### Cached invisibility

| Input | Retired instructions (M) | CLI time (ms) | Peak RSS (MiB) |
| --- | ---: | ---: | ---: |
| USWDS | 1409.705 → 1406.107 (−0.26%) | 125.273 → 125.174 | 45.414 → 45.445 |
| Bootstrap | 502.464 → 501.196 (−0.25%) | 40.610 → 40.602 | 17.031 → 17.109 |
| Bulma | 1369.188 → 1367.589 (−0.12%) | 108.838 → 108.878 | 21.484 → 21.617 |
| Tabler | 660.896 → 658.412 (−0.38%) | 55.487 → 55.381 | 27.102 → 27.141 |
| Synthetic extensions | 32.452 → 32.393 (−0.18%) | 5.551 → 5.539 | 5.266 → 5.266 |
| Invisible siblings 4k | 115.918 → 114.080 (−1.59%) | 11.964 → 11.841 | 13.719 → 13.680 |
| Invisible siblings 8k | 181.699 → 178.821 (−1.58%) | 17.022 → 16.993 | 20.109 → 21.750 |

### Variation

[Raw pairs](samples.csv) include warmups (pairs 1–2). The `-gate` rows
are the rebuilt comparisons. We reused those binaries after verifying
their digests, first at a shorter temporary path (`short-` rows), then
at the routine path length and depth. Absolute counts shifted between
runs, including on the base. Compare only within a pair set. The control
compares the two independent builds of the same base.

| Run | Median project instructions | Median project time | Sum of project times |
| --- | ---: | ---: | ---: |
| Lazy gate | −0.18% | +0.08% | +0.09% |
| Flag gate | −0.25% | −0.05% | −0.05% |
| Short control | +0.001% | +0.28% | +0.12% |
| Short flag | −0.27% | −0.44% | −0.66% |
| Short lazy | −0.22% | −0.27% | −0.27% |
| Control | −0.003% | +0.26% | +0.31% |
| Flag | −0.29% | −0.55% | −1.05% |
| Lazy | −0.15% | +0.26% | −0.07% |

Neither prototype increased project instructions. The smallest reduction,
lazy USWDS (0.006%), was within the same-revision spread (up to 0.024%).
Across all three runs the largest project time increases were Bootstrap
+0.97% for lazy and Bulma +0.04% for flag. Same-revision times moved by
up to 0.76%. Peak RSS rose most on Bulma (+0.73% lazy, +0.62% flag),
where the control also rose 0.65%. Wall time and RSS do not establish a
consistent project improvement. On the 4k sibling input, lazy took up to
2.56% longer and flag up to 2.06% longer despite fewer instructions.

### Investigating the 8k peak RSS

The flag's 8.16% increase reversed in a longer check with the same paths
and binaries. The `rss-` rows use two warmups and 32 measured pairs.

| 8k only | Instructions (M) | CLI time (ms) | Peak RSS (MiB) | Runs above 21 MiB |
| --- | ---: | ---: | ---: | ---: |
| Flag | 181.697 → 177.912 | 16.915 → 16.706 | 21.844 → 21.180 (−3.04%) | 21 → 16 |
| Control | 182.568 → 182.577 | 17.000 → 16.891 | 21.766 → 21.773 (+0.04%) | 19 → 20 |
| Lazy | 182.544 → 179.486 | 17.119 → 17.045 | 20.156 → 21.766 (+7.98%) | 12 → 23 |

Each binary landed on both sides of 21 MiB, including the unchanged
base builds. Moving a few observations across the middle can switch
the median between the two groups. Lazy's higher median here deserves
attention despite its flat 8k RSS in both earlier runs. The matching
heap counts below do not explain the RSS variation. Treat the effect
on peak resident memory as unresolved and recheck it before shipping
either change.

## Allocation profile

On this target, `size_of::<ComplexSelector>()` was **48 bytes** on the
base, lazy and flag builds. Both prototypes used the existing padding.

One release DHAT CLI invocation per row and version. The table applies
to **all three builds**, which agreed exactly when run back to back with
stable input directories. Initial probes interleaved with scratch file
creation differed by up to 17,625 total bytes on USWDS and 888 bytes
on Bulma. All three binaries were remeasured after setup. DHAT counts
allocator requests for the process and uses a different allocator from
the ordinary CLI. The trace's shared markers are absent.

| Input | Total bytes | Blocks | Peak live bytes |
| --- | ---: | ---: | ---: |
| USWDS | 142,942,677 | 1,082,853 | 39,722,954 |
| Bootstrap | 31,774,772 | 217,155 | 9,919,562 |
| Bulma | 112,606,463 | 920,573 | 14,130,096 |
| Tabler | 56,456,432 | 403,922 | 19,258,268 |
| Synthetic extensions | 2,322,885 | 22,753 | 563,405 |
| Invisible siblings 4k | 14,922,110 | 112,430 | 6,421,143 |
| Invisible siblings 8k | 29,801,646 | 224,441 | 12,827,175 |

## Correctness

All four projects matched Dart Sass 1.101.0 byte for byte. Both prototypes
matched base CSS on every control and base diagnostics throughout. Empty
siblings also matched the declarations-only output. Each release prototype
passed 13,888/13,888 sass-spec cases.

In [check.scss](check.scss), extending `%target` reveals both the nested
and top-level `:is(.real)` rules while `:is(%unused)` stays hidden.
Both prototypes and base matched Dart Sass in expanded and compressed
styles. The tree unit test also exercises a query before and after a
shared selector replacement and explicit cache invalidation.

[ordering.scss](ordering.scss) exposes a **pre-existing ordering difference**
in both styles. Grass places `after: 3` beside `before: 1` before the
nested rule. Dart Sass emits a second outer rule after the nested rule.
All Grass builds still reveal the nested selector and produce identical
bytes and empty diagnostics. Preserve this case for #32 when checking
parent-copy decisions around placeholder arguments. Neither experiment
fixes the discrepancy.

Both Rust suites passed with a private temporary directory and a single
test thread (4,519 lazy, 4,517 flag, five ignored each). The lazy patch
adds tests for equality, hash reuse across cache states, clone behavior
and the transient debug assertion. With the default temporary directory,
`watch_ignores_unrelated_sibling_dir` initially failed in the lazy suite
even on a single-thread rerun. All three test binaries passed it
in isolation with the default temporary directory.
The cause of the watch failure is unconfirmed.

The fixed-input `leak_probe --check` measured zero net live bytes on both
prototypes for arena payloads, a module error followed by success and
Bulma (three warmups and ten measured project compiles).

## Recommendations

* **Keep eager hashing for now.** Most constructions saw no key hash,
  yet the median project instruction saving was below 0.25% in all
  three runs. The added mutable state and potential rehashing of clones
  have no clear wall-time payoff here. Revisit if a selector-heavy user
  project spends more CPU in construction.
* **Keep the existing visibility walk for now.** The flag reduced project
  instructions slightly more consistently, with no measured heap savings.
  The main opportunity is repeated serialization checks. Reconsider the
  flag if those checks become prominent, retaining the late-extension
  and ordering cases. Do not use the larger instruction changes on empty
  siblings as an estimate for real projects.
