# Indexed CSS tree metadata after #69

[Issue #32](https://github.com/IHIutch/grass/issues/32) asks how much the
tree's three hash maps still cost with the following-sibling cache in
place. Both [experiments](reproduce.md) start at
`ca3a557e7cf31c5c2af82561749f39b9ff5dc0f8`. Neither changes a normal
build. They keep the cache, selector walks, hidden set and final output
algorithm intact.

**Recommendation.** Pursue indexed parent and position links in a
separate compiler PR. They consistently reduced peak heap, RSS and
instructions on all four projects. Keep the current child-list map.
Indexed lists made finalization cheaper but saved little overall and
increased peak heap on three projects. Keep the ordering discrepancy
below separate from either storage decision.

## Where the work remains

Twelve plain release CLI processes per input under samply. Each column
counts nonempty stacks containing the named method, at most once per
stack. Inlining can obscure work and the synthetic sample sizes are
small. Use these counts to locate costs, not to estimate a speedup.

| Input | Stacks | Any CssTree method | add_child | has_following_sibling | apply_children |
| --- | ---: | ---: | ---: | ---: | ---: |
| USWDS | 1,399 | 15 | 7 | 1 | 7 |
| Bootstrap | 421 | 11 | 8 | 1 | 2 |
| Bulma | 1,245 | 20 | 14 | 0 | 6 |
| Tabler | 580 | 34 | 25 | 2 | 7 |
| Synthetic extensions | 12 | 0 | 0 | 0 | 0 |
| Invisible siblings 4k | 69 | 9 | 5 | 3 | 1 |
| Invisible siblings 8k | 116 | 9 | 7 | 0 | 2 |

The [operation counters](counts.patch) run separately. Slots include
ROOT and tombstones. Lists count parents, including ROOT when populated.
Writes count pairs of parent and position inserts, including relinks.
Parent reads include visitor lookups and sibling misses. Position reads
count only sibling misses. These counts exclude finalization, which uses
the child lists alone for these relationships.

| Input | Slots | Declarations | Lists | Writes | Parent reads | Position reads |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| USWDS | 20,684 | 12,053 | 7,701 | 20,683 | 13,606 | 11,045 |
| Bootstrap | 8,235 | 5,371 | 2,665 | 8,234 | 4,593 | 3,927 |
| Bulma | 15,162 | 10,291 | 4,503 | 15,161 | 8,362 | 5,698 |
| Tabler | 18,174 | 12,293 | 5,362 | 18,173 | 9,125 | 7,249 |
| Synthetic extensions | 257 | 120 | 121 | 256 | 128 | 120 |
| Invisible siblings 4k | 8,002 | 4,000 | 2 | 8,001 | 4,001 | 1 |
| Invisible siblings 8k | 16,002 | 8,000 | 2 | 16,001 | 8,001 | 1 |

A position read need not examine any selectors. For example, Bulma had
5,698 position reads here and [#48](../selectors/) observed zero tree
selector walks. In the 8k case the one miss can still walk all 8,000
empty siblings. The later declarations reuse that answer.

## Two independent changes

1. [Links](links.patch) replaces the parent and position maps with a
   vector parallel to the statement slots. Each entry stores the parent
   and the offset immediately after the child in insertion order. That
   offset is nonzero, leaving a representation for ROOT and detached
   roots with no parent. Appending to the original child list determines
   the offset, including when relinking or cloning hidden nodes. The
   expected saving is in growing and querying the two maps during
   evaluation.
2. [Lists](lists.patch) keeps both original link maps. Each statement
   has an optional one-based handle into a separate vector of child
   lists. The first child creates the list. A declaration pays for
   the handle but has no vector header or child buffer. An indexed
   presence check replaces the hash lookup for each `has_children`
   during finalization. The cost is a dense handle array even when
   nearly every node is a leaf.

The two experiments change both reads and writes. Their whole-process
deltas cannot price an individual lookup or predict the result of
combining them.

### Layout on arm64

The release statement slot (`RefCell<Option<CssStmt>>`) remains 104
bytes. Node IDs and child buffer elements remain 8 bytes. These
`size_of` results exclude spare capacity, control bytes, allocator
overhead and separately allocated buffers.

| Version | CssTree header | Parent and position | Child lists |
| --- | ---: | --- | --- |
| Base | 168 B | Two 16 B key/value pairs per linked node | 32 B key/vector pair per parent |
| Links | 128 B | 16 B per slot | Same as base |
| Lists | 184 B | Same as base | 8 B per slot plus 24 B per parent |

Test builds add a recomputation counter and padding, bringing the
headers to 176, 136 and 192 bytes respectively. The operation-count
build adds separate counters and is excluded from these sizes.

## Paired release comparisons

Mac arm64, macOS 15.6.1, rustc 1.94.0 (4a4ef493e), Node 24.22.0.
The [routine runner](../../real-world/compare.mjs) rebuilt both
revisions for each experiment. The scratch commits were
`8ad8c35f4067cf887844258a1ccc16fccc7fc982` (links) and
`8190aa97a7ca296762b96dbc4fb6479375a271ea` (lists). The
[reproduction steps](reproduce.md) verify the same trees locally.

Cells are base → experiment medians of eight alternating pairs after
two warmups. Time includes process launch. Expanded CSS, maps off.
The four projects and synthetic extensions come from the initial
comparison. The repeat reuses the binaries, reverses experiment order
and adds the two sibling inputs. Controls are excluded from aggregates.

### Parent and position links

| Input | Retired instructions (M) | CLI time (ms) | Peak RSS (MiB) |
| --- | ---: | ---: | ---: |
| USWDS | 1408.459 → 1402.621 (-0.41%) | 127.298 → 123.862 | 45.406 → 44.414 |
| Bootstrap | 502.679 → 500.306 (-0.47%) | 41.028 → 40.735 | 17.063 → 16.281 |
| Bulma | 1370.126 → 1364.954 (-0.38%) | 109.013 → 108.362 | 21.469 → 20.188 |
| Tabler | 660.694 → 655.940 (-0.72%) | 55.783 → 54.668 | 27.219 → 26.047 |
| Synthetic extensions | 32.459 → 32.411 (-0.15%) | 5.677 → 5.613 | 5.266 → 5.250 |
| Invisible siblings 4k | 116.476 → 114.220 (-1.94%) | 12.459 → 11.928 | 13.844 → 13.406 |
| Invisible siblings 8k | 182.423 → 177.908 (-2.48%) | 17.049 → 16.273 | 20.133 → 18.805 |

### Child lists alone

| Input | Retired instructions (M) | CLI time (ms) | Peak RSS (MiB) |
| --- | ---: | ---: | ---: |
| USWDS | 1410.864 → 1410.405 (-0.03%) | 127.158 → 125.066 | 45.430 → 45.172 |
| Bootstrap | 502.533 → 502.091 (-0.09%) | 40.447 → 40.600 | 17.031 → 17.047 |
| Bulma | 1369.953 → 1368.920 (-0.08%) | 109.203 → 108.578 | 21.484 → 21.438 |
| Tabler | 660.798 → 660.194 (-0.09%) | 55.309 → 55.215 | 27.219 → 27.555 |
| Synthetic extensions | 32.463 → 32.458 (-0.02%) | 5.674 → 5.624 | 5.266 → 5.266 |
| Invisible siblings 4k | 116.148 → 115.888 (-0.22%) | 11.999 → 11.990 | 13.813 → 13.844 |
| Invisible siblings 8k | 182.787 → 182.085 (-0.38%) | 17.316 → 16.962 | 21.766 → 21.813 |

### Variation

[Raw pairs](samples.csv) include the warmups. The control compares
the two independent builds of the base. Compare within each run since
the same binary can yield different absolute counts between runs.

| Run | Median project instructions | Median project time | Sum of project times | Median project RSS |
| --- | ---: | ---: | ---: | ---: |
| Links | −0.44% | −1.36% | −1.65% | −4.44% |
| Lists | −0.08% | −0.37% | −0.80% | −0.06% |
| Control | +0.006% | +0.02% | −0.21% | +0.05% |
| Lists repeat | −0.08% | +0.37% | −0.04% | −0.01% |
| Links repeat | −0.43% | −1.04% | −1.18% | −4.20% |

Links reduced all three medians on each project in both comparisons.
The smallest reductions were 0.19% in instructions (USWDS), 0.18% in
time (Bulma) and 2.08% in RSS (USWDS). The control's largest absolute
project shifts were 0.034%, 0.63% and 0.18% respectively. The timing
spread makes a wall-time win on each individual project uncertain.

Lists also lowered project instructions in both comparisons, though
the smallest reduction (USWDS, 0.033%) was within the control spread.
Its worst project time increase was 0.55% on Tabler in the repeat.
Tabler also had the largest RSS increase in both runs (+1.23%, +1.42%).

### Checking Bootstrap variation and Tabler RSS

In the lists repeat, Bootstrap's base rose from under 504M instructions
in the first three measured samples to over 510M in the last five.
The prototype stayed below 505M. This made the apparent 1.64% saving
suspect. The cause of the jump is unknown. In 32 fresh measured pairs
after two warmups, the change was −0.11%, close to the original −0.09%.
The unchanged control moved more in wall time than the prototype on
Bootstrap. On Tabler, the longer run reproduced the RSS increase
(+1.16%) while the control's median stayed flat.

| Run | Instructions (M) | CLI time (ms) | Peak RSS (MiB) |
| --- | ---: | ---: | ---: |
| Bootstrap lists | 503.057 → 502.487 | 41.475 → 41.312 | 17.031 → 17.000 |
| Tabler lists | 662.666 → 662.345 | 57.550 → 56.936 | 26.844 → 27.156 |
| Bootstrap control | 503.452 → 503.487 | 41.592 → 41.263 | 16.992 → 17.000 |
| Tabler control | 663.530 → 663.468 | 56.943 → 57.455 | 27.188 → 27.188 |

## Allocation profile

DHAT attributes the following cumulative allocation requests to
`CssTree::add_child` in the unmodified compiler. The line numbers in
[the base](https://github.com/IHIutch/grass/blob/ca3a557e7cf31c5c2af82561749f39b9ff5dc0f8/crates/compiler/src/evaluate/css_tree.rs#L208-L212)
separate growth of the child-list map, growth of the lists themselves,
and growth of the two link maps. Bytes include replaced buffers. The
two link maps had identical counts, so the last column applies to
**each** of them.

| Input | List map (208) | List buffers (210) | Parent (211) or position (212) |
| --- | ---: | ---: | ---: |
| USWDS | 1,081,316 | 476,512 | 1,114,156 |
| Bootstrap | 270,292 | 176,160 | 557,092 |
| Bulma | 540,636 | 329,696 | 1,114,156 |
| Tabler | 540,636 | 360,256 | 1,114,156 |
| Synthetic extensions | 16,820 | 7,904 | 17,404 |
| Invisible siblings 4k | 140 | 131,008 | 557,092 |
| Invisible siblings 8k | 140 | 262,080 | 1,114,156 |

### Whole-process heap

Each cell gives **base / links / lists**. One quiet expanded release
compile per version and input under DHAT. These are allocator requests
and peak live heap with DHAT's allocator. The ordinary release CLI uses
mimalloc. Earlier USWDS probes interleaved with setup differed from
the final results by up to 24,354 peak bytes. We repeated all three
builds with stable input directories and compared their CSS.

| Input | Requested bytes | Blocks | Peak live bytes |
| --- | ---: | ---: | ---: |
| USWDS | 142,945,709 / 141,765,941 / 142,781,801 | 1,083,009 / 1,082,997 / 1,083,023 | 39,726,042 / 39,136,218 / 39,644,146 |
| Bootstrap | 31,774,772 / 31,184,844 / 31,963,136 | 217,155 / 217,144 / 217,169 | 9,919,562 / 9,624,650 / 10,013,794 |
| Bulma | 112,605,575 / 110,901,519 / 112,720,203 | 920,570 / 920,557 / 920,584 | 14,129,664 / 13,277,696 / 14,187,032 |
| Tabler | 56,456,432 / 55,276,664 / 56,833,204 | 403,922 / 403,910 / 403,937 | 19,258,268 / 18,668,444 / 19,446,708 |
| Synthetic extensions | 2,322,885 / 2,304,429 / 2,320,305 | 22,753 / 22,747 / 22,761 | 563,405 / 554,189 / 562,149 |
| Invisible siblings 4k | 14,922,086 / 14,070,014 / 15,053,114 | 112,430 / 112,418 / 112,443 | 6,421,127 / 5,995,143 / 6,486,651 |
| Invisible siblings 8k | 29,801,622 / 28,097,566 / 30,063,722 | 224,441 / 224,428 / 224,455 | 12,827,159 / 11,975,191 / 12,958,219 |

The links vector saved 288–832 KiB of peak live heap per project.
Lists saved 80 KiB on USWDS but added 56–184 KiB on the other three.
For Tabler the 188,440 extra live bytes are consistent in direction
with the RSS result. They do not fully explain the resident memory
change. On the 8k input only two nodes have children. The extra
131,060 peak bytes with lists are close to the cost of a 16,384-slot
handle array alone.

## Finalization and serialization

Each cell gives **base / links / lists** in millions of retired
instructions. Separate release binaries with the [macOS probe](phases.patch)
measured `CssTree::finish` after module extension, including repacking
statements and dropping tree metadata. The second interval starts after
`Visitor::finish` at the output capacity estimate and ends on return from
`Serializer::finish`. It includes final visibility checks, lookahead and
statement consumption. Import assembly and visitor teardown between
these intervals are excluded.

| Input | Tree finalization (M) | Serialization (M) |
| --- | ---: | ---: |
| USWDS | 7.3337 / 7.2689 / 6.6566 | 36.8433 / 36.8828 / 36.8501 |
| Bootstrap | 2.5242 / 2.5351 / 2.3057 | 16.5147 / 16.5147 / 16.5147 |
| Bulma | 4.8996 / 4.8893 / 4.4411 | 38.1486 / 38.1468 / 38.1390 |
| Tabler | 6.0326 / 5.9793 / 5.4381 | 38.6688 / 38.6903 / 38.4461 |
| Synthetic extensions | 0.0975 / 0.0970 / 0.0891 | 0.4222 / 0.4222 / 0.4222 |
| Invisible siblings 4k | 1.3158 / 1.2935 / 1.1732 | 5.6091 / 5.6145 / 5.6091 |
| Invisible siblings 8k | 2.5452 / 2.5692 / 2.2589 | 11.1839 / 11.2081 / 11.1823 |

[Raw rounds](phases.csv) alternate base–links–lists and the reverse.
Each input has two warmups and eight measured rounds. The back-to-back
counter reads cost 5,084 instructions in 209 of 210 invocations and
7,388 once. No subtraction was made. This overhead is especially
relevant to the small extension control. These probes perturb code
generation. Use the uninstrumented CLI for whole-process changes.

Lists reduced project finalization instructions by 8.7–9.9%. For
scale, base finalization was about 0.36–0.91% of the corresponding
routine CLI instruction count. Links changed project finalization by
less than 1% either way. The larger end-to-end savings with links are
consistent with work saved during tree construction. Both experiments
left serialization code unchanged. The largest project serialization
shift was −0.58% on Tabler with lists. The measurement includes dropping
the resulting statements and cannot isolate the reason for that shift.

## Correctness

* The four projects matched Dart Sass 1.101.0 byte for byte. Both
  prototypes matched base diagnostics and synthetic CSS. The sibling
  generator also checked the declarations-only equivalent.
* [check.scss](../selectors/check.scss) matched Dart Sass in expanded
  and compressed styles. The shared selector changes reveal both
  `:is(.real)` rules while the unused placeholder stays hidden.
* **Existing ordering bug.** Before testing the prototypes, the base
  emitted `after: 3` inside the first `.outer` rule of
  [ordering.scss](../selectors/ordering.scss). Dart Sass emits it in a
  second `.outer` rule after `.outer :is(.real)`. Both prototypes and
  both rebuilt bases preserved the original Grass bytes with empty
  diagnostics in both styles. This is a correctness difference even
  though all versions reveal the nested rule. Track parent-copy
  behavior around late extension separately from metadata storage.
* Both release prototypes passed 13,888/13,888 sass-spec cases. The
  fixed-input retention probe reported zero net live bytes for arena
  payloads, module error then success, and Bulma on both versions.
* Both Rust suites passed 4,517 tests with five ignored each. They
  cover bubbling, repeated hidden `load-css` templates, ordering,
  relinking, tombstones and explicit invalidation after changing a
  shared selector. The first links run failed
  `watch_ignores_unrelated_sibling_dir`. The full rerun passed, as did
  three isolated runs per version including base. The cause remains
  unconfirmed. [#48](../selectors/) also recorded this failure.
