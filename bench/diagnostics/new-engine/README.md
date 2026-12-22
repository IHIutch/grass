# A new engine, to see how fast a correct compile can be

A research prototype for plan 007. It will not ship. It shares no code with
Grass and compiles unmodified Bootstrap and Bulma to the same bytes as Grass and
Dart Sass 1.101.0.

| | Grass | New engine | Faster | M instructions | Memory added | Target |
|---|---:|---:|---:|---:|---:|---|
| Gate 1: Bootstrap's configuration | 2.54 ms | 0.75 ms | **3.4×** | 35.4 → 8.4 | 3.1 → 1.3 MiB | 3×: passed |
| Gate 2: Bootstrap through its helpers | 10.96 ms | 2.77 ms | **4.0×** | 141.5 → 30.7 | 8.5 → 2.9 MiB | 4×: on the line |
| Gate 3: all of Bootstrap | 17.48 ms | 4.06 ms | **4.3×** | 227.5 → 47.4 | 11.3 → 3.6 MiB | 5×: **missed** |
| All of Bulma | 43.09 ms | 11.04 ms | **3.9×** | 568.9 → 138.8 | 17.8 → 8.6 MiB | none set |

"Memory added" is how far one compile raises the peak above the loaded files.

**Grass does work that the new engine skips.** The engine evaluates `@warn` and
`@debug` but does not deliver them. It has no deprecation warnings, no source
positions or stack traces in errors, no source maps and no plain CSS imports. We
did not measure what these would cost. The [full list](#what-it-leaves-out) is
below.

## Recommendation

**Grow this engine into a replacement for Grass's evaluator, in stages, and stop
if the first stage gives the speed back.**

- **The gain holds on a second project.** Bootstrap uses `@import` and Bulma uses
  modules. When Bulma first compiled, the engine was tuned only for Bootstrap and
  was 1.8× as fast as Grass (23.6 against 42.7 ms). Two changes made for Bulma,
  one id for equal colors and direct calls with named arguments, brought it to
  3.9×. Expect other projects to start near 2× and need their own work.
- **It cannot be moved over in pieces.** Grass already has the two ideas that are
  easiest to move, remembered function results and direct numeric loops. With all
  its reuse turned off, the new engine is still 2.1× as fast as Grass on
  Bootstrap. What remains is how everything is stored, and that is one design.
- **The first stage must be the omitted work that touches everything**: source
  positions, deprecation warnings with stack traces, and source maps. Go on only
  if Bootstrap and Bulma both stay at 3.5× or more. That limit is a judgement.
- **It is far from complete.** It refuses 8,703 of the 13,490 sass-spec cases.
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
| nothing | 3.98 ms | 47.4 M | 10.7 ms | 138.8 M |
| Remember function results | 4.94 ms | +28% | 27.9 ms | +164% |
| Run numeric `@while` loops directly | 4.78 ms | +28% | 10.7 ms | 0% |
| Call `map-get`, `map-has-key`, `type-of` directly | 4.29 ms | +10% | 10.9 ms | +1% |
| Print values without building them first | 4.12 ms | +2% | 10.9 ms | +1% |
| One id for equal colors | 4.07 ms | +3% | 22.0 ms | +110% |
| all five | 8.11 ms | +132% | 28.0 ms | +174% |

This run was separate from the first table, and its first row is 2–3% faster. The
percentages are extra instructions, which are steadier than time. The colors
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
  each use of a variable, function or mixin costs 8% more instructions on
  Bootstrap and 10% on Bulma, but only 2–4% more time. A real lookup through
  nested scopes costs more. This agrees with Grass's own trials (3–5%).
- **Not measured:** the share of structured selectors, of the flat syntax tree
  and of writing selectors last.

**Two rules are not followed in full:**

- **Lists and maps do not get one id per content.** It would avoid at most 37 of
  1,156 function runs on Bootstrap and 81 of 3,781 on Bulma, and would cost a
  comparison for each list built.
- **Selectors and media queries are parsed from text.** Sass requires that when
  they contain `#{...}`. The engine does it for all of them, once for each
  distinct text. We did not measure what parsing them with the file would save.

## Against plan 006's prediction

| | Predicted | Range | New engine | With reading files |
|---|---:|---:|---:|---:|
| Bootstrap | 7.8 ms | 3.9–12.6 | 4.06 ms | about 4.7 ms |
| Bulma | 18.1 ms | 9.1–29.6 | 11.04 ms | about 11.6 ms |

Both land near the fast end. The prediction assumed evaluation 2.5× as fast as
Grass, and it became about 4×.

The prediction and its ranges are in `bench/diagnostics/floor/README.md` on the
`bench/floor` branch (PR #151). The setups differ. Plan 006 reads files from disk
on every run, and here both engines get them from memory. The last column adds
the 0.61 and 0.51 ms that plan 006 measured for reading. Plan 006 also built Grass
with a profile (PGO). Neither engine has one here, so the lead over a released
Grass is probably smaller. We did not measure it.

## Its structure is a prototype's

[deslop-please](https://github.com/deterministic-machines/deslop-please) 0.3.0, a
linter for deep modules with narrow interfaces, reports 9 problems here and 38 in
the rest of the repository, which is much larger. Most of the 9 have one cause:
all but a few modules add methods to one `Engine` and can reach everything in it.
Fourteen modules use each other in a circle.

That has a cost. Reading a global without noting that a function depends on it
gave the wrong CSS shown under [Checks](#checks), and nothing stopped the code
from doing so. `src/slots.rs` now hides the values, at no measurable cost: 0.1%
more instructions.

A full version should have layers that know only those below: text and values,
then the parsed program, then variables and remembered results, then selectors
and output. Splitting `Engine` like that was not tried, so its effect on speed is
not known.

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

**Refused with an "unsupported" error**, so that the engine does not guess:

- files: indented syntax, plain CSS, import-only files, `pkg:` URLs, `@import` in
  a block or of a file that uses modules, `@forward` of a `sass:` module
- modules: `meta.load-css()`, `meta.apply()`, `$module` arguments, and two rare
  forms of comments and assignments
- `hwb()` and color spaces other than RGB and HSL, missing channels, relative
  colors
- `sass:selector`, `math.pow()` and other advanced math, `list.slash()`,
  `map.deep-merge()`, `random()`, `unique-id()`, `call()` with a string
- calculations: `round()` with a step, and all but the common functions
- the CSS conditions of `if()`, some `@supports` and `@media` forms, `@at-root`
  queries, mixins and functions defined in a block
- selectors with namespaces, line breaks in the argument of an extended
  pseudo-class, and extending a rule that names a selector twice
- an `@extend` whose result depends on where in the source a selector was
  written, which Dart Sass keeps track of and this engine does not, and a rule
  that extends itself and something else
- variables whose block Dart Sass picks by what ran before: some assignments in
  a block inside a loop, `!global` where a local one is in sight, and `@if` around
  a variable of a module used with `as *`
- UTF-16 files, and errors that Dart Sass reports only if the code runs, such as
  `calc(1px+2px)`

`tests/engine.rs` has a case for each group, not for every form.

## Checks

- **Bootstrap**: identical to Grass after each of its imports. The whole output
  (273,592 bytes) is also identical to Dart Sass 1.101.0.
- **Bulma**: identical to Grass and Dart Sass (763,884 bytes).
- **Changed settings**, one at a time: 48 of 48 for Bootstrap and 30 of 30 for
  Bulma are identical to both.
- **sass-spec**, against the results it expects of Dart Sass: of 13,490 cases,
  3,659 give the expected CSS and 1,121 fail where an error is expected (600 with
  the same message). 8,703 are refused, and Dart Sass itself does not pass 7. None
  gives wrong CSS, accepts invalid input or rejects valid input.
- **Random stylesheets**, against Dart Sass, on the final engine: 12,892 made
  from new seeds. None gives wrong CSS.

  | | Made | Same CSS | Refused | Fail in both | Ran out of time |
  |---|---:|---:|---:|---:|---:|
  | `@extend`, 1,400 of them across modules | 2,382 | 952 | 888 | 540 | 2 |
  | colors | 800 | 800 | 0 | 0 | 0 |
  | nested rules, numeric loops | 910 | 372 | 149 | 389 | 0 |
  | functions that read and set globals | 2,800 | 2,303 | 408 | 0 | 89 |
  | variables in nested blocks and mixins | 6,000 | 895 | 4,057 | 1,048 | 0 |

  The generators are not in the repository.
- **Settings of every timing**: same process, one thread, files in memory,
  mimalloc for both, a fresh compile per run including cleanup, 60 rounds that
  alternate the engines after 6 warm-ups. The first table is the first of three
  runs, and the medians of the others are within 1.1% of it. Gate 2 gives 3.96×,
  3.98× and 3.97×. The 95th percentiles for the new engine are 0.83, 2.86, 4.25
  and 11.28 ms, against 2.72, 11.30, 17.79 and 44.21 ms for Grass.

**The checks can still miss something.** Bootstrap, Bulma, every setting and
sass-spec all passed while the engine still gave wrong CSS for these:

```scss
@while $i <= 3 { $last: $i; $i: $i + 1 }              // $last kept its old value
@function f() { $x: 5 !default !global; @return 1 }   // remembered, so later calls did not set $x
@each $q in a { $z: 6 } $y: 7 !default;               // $y got the 6
```

Random stylesheets found them, the last two only after a generator was written
for functions and globals. A real replacement needs such a check from the start.

## Where Grass differs from Dart Sass

Found on the way, and not fixed here:

- `a { b: c; d { } f: g }` gives one `a` rule. Dart Sass gives two.
- `.nav > %btn, %btn { ... }` with `.d { @extend %btn }` gives `.nav > .d, .d`.
  Dart Sass gives `.d`. Grass also prints some selectors twice when a rule names
  one twice.
- `@extend .zz; @extend .zz;` in one rule hides the error that `.zz` does not exist.
- `inspect()` prints ten decimals. Dart Sass prints all.
- `adjust-color()` and `change-color()` lose the HSL form of a color when they
  change an RGB channel, and colors outside the RGB range are clamped in `mix()`.
- `0.1 + 0.2 > 0.3` is true. In Dart Sass it is false, as the two are equal.
- `x:is(.a, .e) { @extend .c }`, used from another module on
  `.c + x.a { @extend .c }`, also prints `.c + x.a + x.a`.

## Run it again

Measured on an Apple M1 Pro with macOS 15.6.1, Grass at `66bd5692`. The scripts
need macOS for `lockf` and its instruction counts. Builds and timings wait for
`/tmp/grass-heavy.lock`, so that no two of them run at once. Do not run the
checks while something is being timed.

```sh
cd bench/diagnostics/new-engine
corpus=/path/to/bench/real-world/.cache
gates/all.sh $corpus /path/to/sass-spec/spec   # builds, then every check (25 s)
gates/time.sh $corpus                          # the first table (20 s)
gates/shares.sh $corpus                        # what each rule is worth (6 min)
```

| File | What it does |
|---|---|
| [src/parse.rs](src/parse.rs) | Parses a file and turns variables into slots |
| [src/eval.rs](src/eval.rs) | Runs it, and remembers function results |
| [src/slots.rs](src/slots.rs) | The names of each module and what they hold |
| [src/modules.rs](src/modules.rs) | `@use`, `@forward` and `with` |
| [src/loops.rs](src/loops.rs) | Runs numeric `@while` loops directly |
| [src/sel.rs](src/sel.rs), [src/extend.rs](src/extend.rs) | Selectors and `@extend` |
| [src/out.rs](src/out.rs) | The output buffer and the order of rules |
| [src/builtins.rs](src/builtins.rs), [src/calc.rs](src/calc.rs), [src/color.rs](src/color.rs) | Built-in functions |
| [harness](harness) | Compares and times the two engines |
