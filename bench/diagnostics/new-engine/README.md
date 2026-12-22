# A new engine, to see how fast a correct compile can be

A research prototype for plan 007. It will not ship. It shares no code with
Grass and compiles unmodified Bootstrap and Bulma to the same bytes as Grass and
Dart Sass 1.101.0.

| | Grass | New engine | Faster | M instructions | Memory added | Target |
|---|---:|---:|---:|---:|---:|---|
| Gate 1: Bootstrap's configuration | 2.49 ms | 0.70 ms | **3.6×** | 35.4 → 8.3 | 3.1 → 1.3 MiB | 3×: passed |
| Gate 2: Bootstrap through its helpers | 10.76 ms | 2.50 ms | **4.3×** | 141.5 → 29.8 | 8.5 → 2.9 MiB | 4×: passed |
| Gate 3: all of Bootstrap | 17.17 ms | 3.54 ms | **4.85×** | 227.5 → 46.0 | 11.3 → 3.6 MiB | 5×: **missed by 3%** |
| All of Bulma | 42.30 ms | 8.79 ms | **4.8×** | 568.9 → 127.9 | 17.8 → 8.6 MiB | none set |

"Memory added" is how far one compile raises the peak above the loaded files.

**Grass does work that the new engine skips.** The engine evaluates `@warn` and
`@debug` but does not deliver them. It has no deprecation warnings and no source maps. We
did not measure what these would cost. The [full list](#what-it-leaves-out) is
below.

## Where plan 009 starts

Plan 009 adds the skipped work. With Grass at `e4ecce89`, which has its own fix
for remembered results (#152), and the four small features added since:

| | Grass | New engine | Faster | M instructions |
|---|---:|---:|---:|---:|
| Bootstrap | 17.07 ms | 3.61 ms | 4.73× | 227.4 → 46.6 |
| Bulma | 41.41 ms | 8.90 ms | 4.65× | 558.4 → 129.1 |
| Grafana (never tuned for) | 3.25 ms | 0.91 ms | 3.58× | 44.9 → 12.0 |

## What plan 009 added

**Errors** have the text, the marked source and the stack trace of Dart Sass.
All 1,202 sass-spec cases where the engine reports an error match the expected
text in full.

**Warnings and `@debug`** also have the text, place and trace of Dart Sass, with
its limit of five deprecation warnings of a kind and the closing count. Those of
the three projects are the same to the byte, also with `--verbose`: 330 for
Bootstrap. So are those of every sass-spec case the engine accepts.

A message that points to where a variable got its value needs more than an
ordinary compile keeps. The engine then compiles once more and tracks it. None of
the three projects needs that.

| M instructions | Bootstrap | Bulma | Grafana |
|---|---:|---:|---:|
| before | 46.65 | 129.15 | 12.03 |
| positions and traces in errors | 47.97 (+2.8%) | 134.72 (+4.3%) | 12.24 (+1.8%) |
| `@warn` and `@debug` | 47.96 (0%) | 134.72 (0%) | 12.25 (0%) |
| deprecations, not collected | 49.03 (+2.2%) | 138.81 (+3.0%) | 12.50 (+2.0%) |
| deprecations, collected | 52.00 (+6.1%) | 139.31 (+0.4%) | 13.04 (+4.3%) |

Messages differ from Dart Sass in these known cases, which only random
stylesheets found:

- A color whose channels are not whole numbers can differ in the last digit.
- If a program breaks two rules, one of them an `@extend` across media queries,
  the engine may report the other one.

## Recommendation

**Grow this engine into a replacement for Grass's evaluator, in stages, and stop
if the first stage gives the speed back.**

- **The gain holds on a second project.** Bootstrap uses `@import` and Bulma uses
  modules. When Bulma first compiled, the engine was tuned only for Bootstrap and
  was 1.8× as fast as Grass (23.6 against 42.7 ms). Two changes made for Bulma,
  one id for equal colors and direct calls with named arguments, brought it to
  3.9×. A faster way to store values, which helps both projects, brought it to
  4.8×. A third project, Grafana, started at 3.6× without any work for it.
- **It cannot be moved over in pieces.** Grass already has the two ideas that are
  easiest to move, remembered function results and direct numeric loops. With all
  its reuse turned off, the new engine is still 2.6× as fast as Grass on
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
| Find and parse files | 4.2 | 1.0 | 4× | 4.3 | 1.0 | 4× |
| Evaluate | 11.2 | 2.2 | 5× | 34.0 | 6.8 | 5× |
| `@extend` and writing CSS | 1.5 | 0.3 | 5× | 3.4 | 1.0 | 3× |

These are estimates: shares from a sampling profile times the medians above. For
Grass, the last row comes from plan 006. The new engine's own profile is flat. On
Bootstrap no source line takes more than about 3%, so the last 3% to 5× has no
obvious single source.

## What each design rule is worth

Each row is a build with one rule turned off. Both projects still give the same
CSS. `gates/shares.sh` makes the table.

| Turned off | Bootstrap | | Bulma | |
|---|---:|---:|---:|---:|
| nothing | 3.56 ms | 46.0 M | 8.8 ms | 127.9 M |
| Remember function results | 4.30 ms | +27% | 20.5 ms | +163% |
| Run numeric `@while` loops directly | 4.14 ms | +28% | 8.8 ms | 0% |
| Call `map-get`, `map-has-key`, `type-of` directly | 3.79 ms | +8% | 8.8 ms | +1% |
| Print values without building them first | 3.68 ms | +2% | 9.0 ms | +1% |
| One id for equal colors | 3.61 ms | +2% | 17.1 ms | +108% |
| all five | 6.62 ms | +128% | 21.1 ms | +172% |

This run was separate from the first table, and its first row is within 0.5% of
it. The percentages are extra instructions, which are steadier than time. The colors
row on Bootstrap and all of Bulma's rows for loops, direct calls and printing are
within the noise of the times.

- **Data layout: 78% of the gain on Bootstrap, 63% on Bulma.** This is the step
  from Grass to the "all five" row. It covers the rules that cannot be turned
  off: values of two whole words, one arena, a flat syntax tree, ids for text and
  selectors, and one output buffer. Grass has its function cache and
  numeric loops on in this comparison, so the share is a low estimate.
- **How a value is stored matters more than its size.** Values were always 16
  bytes, first as an enum of small fields and now as two 64-bit words. In one
  session that took Bootstrap from 3.96 to 3.54 ms (11% less) and Bulma from
  10.76 to 8.82 ms (18% less). Instructions fell by only 3% and 8%. Memory did
  not change.
- **Reuse: 22% and 37%.** On Bulma this is nearly all remembered functions, and
  most of that needs equal colors to share an id. Without it, Bulma's luminance
  function ran 9,937 times for 188 colors. Grass's cache already compares colors
  by content, so it has this gain.
- **Allocation is only part of the layout gain.** Allocating, freeing and dropping
  takes about 12% of Grass's time on Bootstrap (2.1 ms) and 14% on Bulma
  (5.8 ms), against 2–3% here.
- **Slots for variables save little by themselves.** One extra hash lookup for
  each use of a variable, function or mixin costs 8% more instructions on
  Bootstrap and 10% on Bulma, but only 4% more time. A real lookup through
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
| Bootstrap | 7.8 ms | 3.9–12.6 | 3.54 ms | about 4.1 ms |
| Bulma | 18.1 ms | 9.1–29.6 | 8.79 ms | about 9.3 ms |

With reading files, both land just inside the fast end. The prediction assumed
evaluation 2.5× as fast as Grass, and it became about 5×.

The prediction and its ranges are in `bench/diagnostics/floor/README.md` on the
`bench/floor` branch (PR #151). The setups differ. Plan 006 reads files from disk
on every run, and here both engines get them from memory. The last column adds
the 0.61 and 0.51 ms that plan 006 measured for reading. Plan 006 also built Grass
with a profile (PGO). Neither engine has one here, so the lead over a released
Grass is probably smaller. We did not measure it.

## What a clean structure costs

**Less than 1%.** The engine was one `Engine` struct whose methods could reach
everything, in 14 modules that used each other in a circle:

```text
before:  parse ⇄ eval ⇄ calls ⇄ modules ⇄ values ⇄ selectors ⇄ @extend ⇄ output ...

now:     engine ──▶ sheet ────────┐
            │                     ▼
            ├────▶ program ─▶ vars ─▶ values
            └────▶ files ─────────────▲
```

Now each layer uses only those the arrows lead to, and the same holds for the
files inside each layer:

| Layer | Holds | What others can do with it |
|---|---|---|
| `values` | text, lists, maps, colors, calculations, built-in functions | make values, compute with them, write them |
| `files` | the source files | find what `@use` and `@import` name |
| `vars` | variables, functions, mixins, who sees them, remembered results | look up a name, read and set it, load a module |
| `program` | the syntax tree and the parser | parse a file, read the tree |
| `sheet` | selectors, media queries, `@extend`, output | open and close blocks, print in the last one |
| `engine` | runs the program | compile |

| | One `Engine` | Layers | |
|---|---:|---:|---:|
| Bootstrap | 3.65 ms, 46.0 M | 3.67 ms, 46.3 M | +0.6% time, +0.7% instructions |
| Bulma | 9.11 ms, 127.9 M | 9.11 ms, 128.5 M | 0% time, +0.4% instructions |

Medians of three runs of 60 rounds that alternate the two builds. Memory went
from 3.59 to 3.56 MiB and from 8.56 to 8.48 MiB.
The CSS and every sass-spec result are the same, and 12,900 new random
stylesheets gave no wrong CSS. Two of them, on which Dart Sass crashes, never
finish in either version. The other tables in this file are from before the split.

**Hot functions must say how to compile them.** The layers first cost 1.6% and
2.3% more instructions, because the compiler had stopped inlining a few short
functions, which nothing in the code had asked for. Hints on those brought it
back. The old version got the three that apply to it in this comparison.

**What only one layer can do, it cannot forget.** Reading a global without
noting that a function depends on it gave the wrong CSS shown under
[Checks](#checks). Only `vars` can read one now.

**Moving code is not enough.**
[deslop-please](https://github.com/deterministic-machines/deslop-please) 0.3.0
finds circles, leaking fields, wide interfaces and long files. It reported 9
problems in the old version and 19 after a first split, which gave each layer its
own data but let the others work on it directly. It reports none since the
layers offer functions for that instead, with nothing ignored or excused:

- Text is built in `values`, not in a buffer that the engine and the built-in
  functions both changed.
- `sheet` knows which block is open. Before, the engine kept eight variables about
  that and changed the output nodes itself.
- What `@use` and `@forward` mean for names is part of `vars`, and what they mean
  for output is part of `sheet`. One file held both.
- The arithmetic of calculations, the matching of arguments and the numeric loops
  no longer know the engine.
- The parser is three files: characters, expressions, statements.

**It did not make changes easier, as far as one test can tell.** Two fresh agents
of the same model added the same four features, one to each version, with the same
instructions: `list.slash()`, plain CSS `@import`, the `$module` argument, and
`@at-root` in at-rules and with queries. Neither was told of the other.

| | One `Engine` | Layers |
|---|---:|---:|
| Tool calls, tokens written | 181, 168k | 179, 177k |
| Files changed in `src/` | 10 of 17 | 20 of 33 |
| Lines, without those that only moved | +918 −173 | +1,201 −423 |
| 135 hidden cases: wrong CSS, refused | 0, 2 | 0, 1 |
| 16,800 random stylesheets that mix the features: wrong CSS | 21 | 0 |
| 10,000 random ones for syntax and comments: wrong CSS, refused | 0, 1,830 | 12, 55 |
| Instructions, Bootstrap and Bulma | +0.4%, +0.4% | +0.6%, +0.5% |

Each result has one bug of its own: an extra empty line after some `@at-root`
blocks, and a line break kept inside `selector()` in an import. In both versions
the compiler caught only slips; sass-spec and Dart Sass found the wrong CSS. The
layers did hold: no layer uses a higher one, and `eval.rs` grew by 7 lines instead
of 33. With one agent for each version, small differences here mean nothing.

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
- **Random stylesheets**, against Dart Sass, on the final engine: 12,848 made
  from new seeds. None gives wrong CSS.

  | | Made | Same CSS | Refused | Fail in both | Ran out of time |
  |---|---:|---:|---:|---:|---:|
  | `@extend`, 1,400 of them across modules | 2,338 | 943 | 872 | 522 | 1 |
  | colors | 800 | 800 | 0 | 0 | 0 |
  | nested rules, numeric loops | 910 | 368 | 162 | 380 | 0 |
  | functions that read and set globals | 2,800 | 2,337 | 388 | 0 | 75 |
  | variables in nested blocks and mixins | 6,000 | 1,002 | 4,003 | 995 | 0 |

  The generators are not in the repository.
- **Settings of every timing**: same process, one thread, files in memory,
  mimalloc for both, a fresh compile per run including cleanup, 60 rounds that
  alternate the engines after 6 warm-ups. The first table is the first of three
  runs, and the medians of the others are within 1.3% of it. Gate 3 gives 4.85×,
  4.87× and 4.85×, and Bulma 4.81×, 4.80× and 4.75×. The 95th percentiles for the
  new engine are 0.79, 2.58, 3.71 and 9.04 ms, against 2.82, 10.90, 17.78 and
  43.86 ms for Grass.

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
| [src/values](src/values) | Values, operators, calculations and built-in functions |
| [src/files.rs](src/files.rs) | Finds the files that `@use` and `@import` name |
| [src/vars](src/vars) | The names of each module, `@use` and `@forward`, and remembered results |
| [src/program/parse](src/program/parse) | Parses a file and turns variables into slots |
| [src/sheet](src/sheet) | Selectors, `@extend`, the output buffer and the order of rules |
| [src/engine/eval.rs](src/engine/eval.rs) | Runs the program |
| [src/engine/loops.rs](src/engine/loops.rs) | Runs numeric `@while` loops directly |
| [harness](harness) | Compares and times the two engines |
