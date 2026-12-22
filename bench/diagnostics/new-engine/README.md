# A new engine, to see how fast a correct compile can be

A research prototype for plan 007. It will not ship. It shares no code with
Grass and compiles unmodified Bootstrap and Bulma to the same bytes as Grass and
Dart Sass 1.101.0.

| | Grass | New engine | Faster | M instructions | Peak memory | Target |
|---|---:|---:|---:|---:|---:|---|
| Gate 1: Bootstrap's configuration | 2.50 ms | 0.73 ms | **3.4×** | 35.4 → 8.4 | 3.1 → 1.3 MiB | 3×: passed |
| Gate 2: Bootstrap through its helpers | 10.82 ms | 2.70 ms | **4.0×** | 141.5 → 30.3 | 8.5 → 2.9 MiB | 4×: on the line |
| Gate 3: all of Bootstrap | 17.15 ms | 3.98 ms | **4.3×** | 227.3 → 47.0 | 11.3 → 3.6 MiB | 5×: **missed** |
| All of Bulma | 42.58 ms | 10.40 ms | **4.1×** | 568.9 → 133.1 | 17.8 → 8.5 MiB | none set |

**Grass does work that the new engine skips.** The engine evaluates `@warn` and
`@debug` but does not deliver them. It has no deprecation warnings, no source
positions or stack traces in errors, no source maps and no plain CSS imports. We
did not measure what these would cost. The [full list](#what-it-leaves-out) is
below.

## Recommendation

**Grow this engine into a replacement for Grass's evaluator, in stages, and stop
if the first stage gives the speed back.**

- **The gain is broad.** It is above 4× on two projects that share nothing: one
  uses `@import`, the other modules. Bulma was not used to design the engine.
- **It cannot be moved over in pieces.** Grass already has the two ideas that are
  easiest to move, remembered function results and direct numeric loops. With all
  its reuse turned off, the new engine is still 2.1× as fast as Grass on
  Bootstrap. What remains is how everything is stored, and that is one design.
- **The first stage must be the omitted work that touches everything**: source
  positions, deprecation warnings with stack traces, and source maps. Go on only
  if Bootstrap and Bulma both stay at 3.5× or more. That limit is a judgement.
- **It is far from complete.** It refuses 8,700 of the 13,490 sass-spec cases.
  Most need more built-in functions, above all color spaces, which add work but
  should not change the design.

If a rewrite of that size is not wanted, the answer is to stop, not to copy parts.

## How the time compares

| ms | Bootstrap: Grass | New | | Bulma: Grass | New | |
|---|---:|---:|---:|---:|---:|---:|
| Find and parse files | 4.3 | 1.0 | 4× | 4.4 | 1.2 | 4× |
| Evaluate | 11.4 | 2.6 | 4× | 34.6 | 8.4 | 4× |
| `@extend` and writing CSS | 1.5 | 0.3 | 5× | 3.5 | 0.8 | 4× |

These are estimates: shares from a sampling profile times the medians above. For
Grass, the last row comes from plan 006. The new engine's own profile is flat. On
Bootstrap no source line takes more than about 3%, so there is no single next
step to 5×.

## What each design rule is worth

Each row is a build with one rule turned off. Both projects still give the same
CSS. `gates/shares.sh` makes the table.

| Turned off | Bootstrap | | Bulma | |
|---|---:|---:|---:|---:|
| nothing | 3.97 ms | 47.0 M | 10.4 ms | 133.1 M |
| Remember function results | 5.27 ms | +28% | 26.9 ms | +171% |
| Run numeric `@while` loops directly | 4.75 ms | +29% | 10.2 ms | 0% |
| Call `map-get`, `map-has-key`, `type-of` directly | 4.30 ms | +10% | 10.5 ms | +1% |
| Print values without building them first | 4.14 ms | +2% | 10.5 ms | +1% |
| One id for equal colors | 4.10 ms | +3% | 21.7 ms | +115% |
| all five | 8.11 ms | +134% | 27.5 ms | +182% |

The percentages are extra instructions, which are steadier than time. The colors
row on Bootstrap and all of Bulma's rows for loops, direct calls and printing are
within the noise of the times.

- **Data layout: 69% of the gain on Bootstrap, 47% on Bulma.** This is the step
  from Grass to the "all five" row. It covers the rules that cannot be turned
  off: 16-byte values that copy freely, one arena, a flat syntax tree, ids for
  text and selectors, and one output buffer. Grass has its function cache and
  numeric loops on in this comparison, so the share is a low estimate.
- **Reuse: 31% and 53%.** On Bulma this is nearly all remembered functions, and
  most of that needs equal colors to share an id. Without it, Bulma's luminance
  function ran 9,937 times for 188 colors. Grass's cache already compares colors
  by content, so it has this gain.
- **Allocation is only part of the layout gain.** Allocating, freeing and dropping
  takes about 12% of Grass's time on Bootstrap (2.1 ms) and 14% on Bulma
  (5.8 ms), against 2–3% here.
- **Slots for variables save little by themselves.** One extra hash lookup for
  each use of a variable, function or mixin costs 7% more instructions on
  Bootstrap and 10% on Bulma, but only 1–3% more time. A real lookup through
  nested scopes costs more. This agrees with Grass's own trials (3–5%).
- **Not measured:** the share of structured selectors, of the flat syntax tree
  and of writing selectors last.

**One rule is broken.** Lists and maps do not get one id per content. It would
avoid at most 37 of 1,156 function runs on Bootstrap and 81 of 3,781 on Bulma,
and would cost a comparison for each list built.

## Against plan 006's prediction

| | Predicted | Range | New engine | With reading files |
|---|---:|---:|---:|---:|
| Bootstrap | 7.8 ms | 3.9–12.6 | 3.98 ms | about 4.6 ms |
| Bulma | 18.1 ms | 9.1–29.6 | 10.40 ms | about 10.9 ms |

Both land near the fast end. The prediction assumed evaluation 2.5× as fast as
Grass, and it became about 4×.

The setups differ. Plan 006 reads files from disk on every run. Here both engines
get them from memory, so the last column adds plan 006's 0.61 and 0.51 ms.
Neither engine is built with a profile (PGO) here. Plan 006 measured Grass with
one, at 15.19 ms on Bootstrap and 36.57 ms on Bulma. Against that the lead would
be about 3.3× and 3.4×, before any PGO for the new engine.

## Other projects

Tried without tuning, in the state after gate 3. "Now" is where each one stops
after the work for Bulma.

| Project | First stop | Now |
|---|---|---|
| Bulma | modules | same CSS as Grass |
| Tabler | `if(sass(...): ...; else: ...)` | a plain CSS `@import` |
| Font Awesome | modules | a line break inside `:is(...)` |
| govuk-frontend, Grafana | modules | `list.slash()` |
| Mastodon | modules | a custom property over several lines |
| Vuetify, Quasar | not tried | the indented syntax |

USWDS, AdminLTE, video.js, Minimal Mistakes and Just the Docs need files that the
corpus cache did not have, and fail in both engines.

## What it leaves out

**Skipped silently**, so the times above do not include it:

- deprecation warnings
- the text of `@warn` and `@debug` (the values are evaluated)
- source positions and stack traces in errors
- source maps

**Refused with an "unsupported" error.** The engine never guesses:

- files: indented syntax, plain CSS, import-only files, `pkg:` URLs, `@import` in
  a block or of a file that uses modules, `@forward` of a `sass:` module
- modules: `meta.load-css()`, `meta.apply()`, `$module` arguments, and two rare
  forms of comments and assignments
- color spaces other than RGB, HSL and HWB, missing channels, relative colors
- `sass:selector`, `math.pow()` and other advanced math, `list.slash()`,
  `map.deep-merge()`, `random()`, `unique-id()`, `call()` with a string
- calculations: `round()` with a step, and all but the common functions
- the CSS conditions of `if()`, some `@supports` and `@media` forms, `@at-root`
  queries, mixins and functions defined in a block
- selectors with namespaces, line breaks in the argument of an extended
  pseudo-class, and extending a rule that names a selector twice

`tests/engine.rs` checks that these are refused.

## Checks

- **Bootstrap**: identical to Grass after each of its imports. The whole output
  (273,592 bytes) is also identical to Dart Sass 1.101.0.
- **Bulma**: identical to Grass and Dart Sass (763,884 bytes).
- **Changed settings**, one at a time: 48 of 48 for Bootstrap and 30 of 30 for
  Bulma are identical to both.
- **sass-spec**: 13,490 cases run in both engines. None is wrong: 3,660 give the
  same CSS, 593 the same error, 537 another error than Grass, and 8,700 are
  refused.
- **Settings of every timing**: same process, one thread, files in memory,
  mimalloc for both, a fresh compile per run including cleanup, 60 rounds that
  alternate the engines after 6 warm-ups. The first table is the first of two
  runs. The medians of the second are within 1%, and give gate 2 as 3.99× where
  the first gives 4.01×. The 95th percentiles for the new engine are 0.89, 2.81,
  4.06 and 10.85 ms, against 3.02, 11.00, 17.40 and 44.09 ms for Grass.

Two bugs in Grass turned up:

- When `@extend` changes a rule that names a selector twice, Grass sometimes
  prints it twice. Dart Sass prints it once.
- `inspect()` of a color prints ten decimals (`253.8`) where Dart Sass prints all
  (`253.79999999999998`). The new engine copies this one, because gate 1 compares
  with Grass. In ordinary CSS the colors match.

## Run it again

Measured on an Apple M1 Pro with macOS 15.6.1, Grass at `66bd5692`. The scripts
wait for `/tmp/grass-heavy.lock`, so that no two of them time at once.

```sh
cd bench/diagnostics/new-engine
corpus=/path/to/bench/real-world/.cache
./check.sh                                                # build
gates/all.sh $corpus/bootstrap/scss /path/to/sass-spec/spec  # each import, sass-spec
gates/changes.sh $corpus/bootstrap/scss                   # changed settings
gates/changes.sh $corpus/bulma gates/bulma-changes.txt
gates/time.sh $corpus                                     # the first table
gates/shares.sh $corpus                                   # what each rule is worth
cargo test -p new-engine
```

| File | What it does |
|---|---|
| [src/parse.rs](src/parse.rs) | Parses a file and turns variables into slots |
| [src/eval.rs](src/eval.rs) | Runs it, and remembers function results |
| [src/modules.rs](src/modules.rs) | `@use`, `@forward` and `with` |
| [src/loops.rs](src/loops.rs) | Runs numeric `@while` loops directly |
| [src/sel.rs](src/sel.rs), [src/extend.rs](src/extend.rs) | Selectors and `@extend` |
| [src/out.rs](src/out.rs) | The output buffer and the order of rules |
| [src/builtins.rs](src/builtins.rs), [src/calc.rs](src/calc.rs), [src/color.rs](src/color.rs) | Built-in functions |
| [harness](harness) | Compares and times the two engines |
