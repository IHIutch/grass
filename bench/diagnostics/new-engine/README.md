# A new engine, to see how fast a correct compile can be

A Sass compiler of its own that shares no code with Grass. It passes **all 14,497 cases of
sass-spec**, the shared test suite of Sass, and compiles fifteen real projects to the same bytes,
warnings and source maps as **Dart Sass 1.109.0**. What Dart Sass does is what counts as correct.
Grass is only here to show how fast the engine is. It follows Dart Sass 1.101.0, so its CSS differs
in places.

## Were we holding on to bloat?

**Yes, some: about one part in eight.** Plan 015 deleted every part that could not prove that it is
needed, and all checks still pass:

| | before | after | |
|---|---:|---:|---:|
| Tokens of Rust in `src/` | 255,969 | 222,423 | −13% |
| Lines of code | 24,878 | 21,646 | −13% |
| Program with only the engine | 1,528,440 bytes | 1,396,040 bytes | −9% |
| Lines that no check runs | 1,268 | 829 | |
| Changes to the code that no check notices | 17.3% | 7.4% | |
| Hints to the compiler about inlining | 251 | 47 | |
| `unsafe` blocks | 15 | 4 | |
| Files in `gates/` | 49 | 14 | |

Tokens are words, numbers and signs without comments, so that formatting does not count.

Plans 017 to 020 added 12% again: 249,475 tokens, 24,037 lines of code and a program of 1,511,832 bytes. Most of
that is [compiling again after an edit](#compiling-again-after-an-edit), which only the tests and
`compare rebuild` run, and [what a package needs](#using-it-from-a-package). So 1,918 lines run in no case of sass-spec
and in no project.

**Two targets for the size are missed.** The plan wanted 30% fewer tokens, and under 5% for the changes that
nobody notices. [About half of those](#the-bloat-rate) cannot be noticed at all. The user accepted these
misses on 2026-12-24, and those of the speed below.

**What is still large, and why:**

- `engine/eval.rs` (22,844 tokens) runs the program. A quarter of it is variables, functions and
  `@import` in blocks, where Sass itself has many rules.
- `sheet/extend.rs` (18,691) holds `@extend`, `selector.unify()` and their relatives. The CSS alone
  would need about two thirds of it. The rest finds the places that warnings and errors point to.
- The parser (41,830) reads four languages: SCSS, the indented syntax, plain CSS and the old forms of
  each that Dart Sass still takes with a warning.
- `values/` (58,293) is mostly about 150 built-in functions and 16 color spaces, each with its own messages.
- **Messages cost about as much as CSS.** The engine knows 22 kinds of deprecations and about
  200 errors, each with a marked place. The checks compare every byte of them.

Writing the three largest files again at half their size did not work. They have few helpers that
repeat each other. Nearly every branch is one rule of Sass that some case of sass-spec tests.

| Largest files, in tokens | before | after |
|---|---:|---:|
| `engine/eval.rs` | 27,677 | 22,844 |
| `sheet/extend.rs` | 22,036 | 18,691 |
| `program/parse/expr.rs` | 17,768 | 13,700 |
| `program/parse/stmt.rs` | 17,758 | 15,021 |
| `sheet/sel.rs` | 12,119 | 10,114 |
| `values/builtins.rs` | 10,825 | 10,596 |
| `vars/modules.rs` | 8,861 | 7,780 |
| `values/builtins/colors.rs` | 8,354 | 7,803 |

## How fast it is

Times as fast as Grass, without profile-guided builds on either side:

| | CSS only | with warnings | with warnings and map |
|---|---:|---:|---:|
| Bootstrap | 4.05× | 3.86× | 3.77× |
| Bulma | 5.97× | 5.92× | 6.07× |
| Grafana | 3.34× | 3.21× | **2.99×** |
| Tabler | 3.59× | 3.52× | 3.44× |
| Font Awesome | 3.35× | 3.30× | 3.10× |
| GOV.UK | 4.35× | 4.32× | 4.16× |
| Mastodon | 3.54× | 3.49× | 3.25× |
| USWDS | 3.25× | 3.23× | 3.41× |
| Vuetify | 4.36× | 4.36× | 4.20× |
| Quasar | 3.69× | 3.66× | 3.71× |
| AdminLTE | 4.05× | 3.91× | 3.79× |
| Video.js | 3.34× | 3.14× | 3.04× |
| Reveal.js | 3.16× | 3.14× | **2.95×** |
| Minimal Mistakes | 3.47× | 3.09× | 3.11× |
| Just the Docs | 3.97× | 3.74× | 3.37× |
| **median** | **3.59×** | **3.52×** | **3.41×** |

The targets were 3× for each project and 3.5× for the median. With a source map the
median misses it by 3%, Reveal.js by 2% and Grafana by a hair. Everything else meets them.

Plan 017 looked for more speed. With warnings, Bulma compiles 27% faster than before it, Video.js and
GOV.UK 7 to 8%, USWDS 6% and Minimal Mistakes 5%. The others changed by up to 3%, and none became over
1% slower. What helped:

| | Most for | Time |
|---|---|---:|
| Repeat what a mixin without parameters printed, if all that it read is still the same | Bulma | −27% |
| Remember mixins that print nothing too | Minimal Mistakes | −4 to −8% |
| Find files by an index of their names | GOV.UK | −6% |
| Extend selectors with fewer allocations | Video.js | −5% |
| Keep results of functions when another one is defined | Video.js | −3% |
| Keep one table of what modules used with `as *` supply | Vuetify | −3% |
| Read names 8 bytes at a time | most projects | −1% |

Plan 020 gave the engine what a package needs. Next to the commit before it, Vuetify takes 1.8% more time with warnings,
GOV.UK 1.1%, and all others at most 1%. The message texts are not in that, since nobody has to draw them now.

Plan 015, which made the engine smaller, made seven projects 3 to 6% slower with warnings. Its target was
at most 3% more instructions, which are steadier than time. In millions, before and after plan 015:

| | with warnings | | | with map | | |
|---|---:|---:|---:|---:|---:|---:|
| | before | after | | before | after | |
| Bootstrap | 56.4 | 58.2 | **+3.2%** | 64.9 | 66.3 | +2.2% |
| Bulma | 138.1 | 140.2 | +1.5% | 156.5 | 158.3 | +1.2% |
| Grafana | 13.9 | 14.0 | +0.9% | 16.7 | 16.7 | +0.2% |
| Tabler | 110.4 | 109.1 | −1.1% | 127.7 | 125.8 | −1.6% |
| Font Awesome | 22.9 | 22.5 | −1.7% | 26.5 | 26.0 | −2.0% |
| GOV.UK | 25.9 | 25.9 | +0.0% | 31.4 | 30.9 | −1.5% |
| Mastodon | 38.7 | 37.7 | −2.8% | 48.0 | 46.4 | −3.4% |
| USWDS | 308.7 | 309.3 | +0.2% | 338.7 | 337.8 | −0.2% |
| Vuetify | 73.7 | 74.2 | +0.7% | 85.8 | 86.3 | +0.6% |
| Quasar | 64.5 | 63.8 | −1.1% | 71.4 | 70.2 | −1.6% |
| AdminLTE | 67.5 | 69.5 | +3.0% | 78.5 | 80.2 | +2.0% |
| Video.js | 7.4 | 7.7 | +2.8% | 8.7 | 8.9 | +2.6% |
| Reveal.js | 7.5 | 7.6 | +1.5% | 8.9 | 9.1 | +1.2% |
| Minimal Mistakes | 24.4 | 24.9 | +2.3% | 27.6 | 27.9 | +0.9% |
| Just the Docs | 12.0 | 12.3 | +2.3% | 15.5 | 15.5 | +0.1% |

Bootstrap misses it by 0.2 points with warnings.

Instructions do not show everything. Three deleted routes saved few or none and still a lot of time,
since the CPU cannot guess where a line or a name ends. All of them are back: finding lines 8 bytes at
a time, trying the next lines first in a source map, and reading names 8 bytes at a time. Without the
first two Mastodon takes 9% longer with a map.

## Special routes

Code that only exists for speed, as measured after plan 015 and without what plan 017 added. Each row says
what happens without it on the project that needs it most. "Tokens" are roughly what the route takes.

**Needed by themselves**: without one, some project needs at least 2% more instructions.

| Route | Without it | Tokens |
|---|---|---:|
| Place the arguments of built-in functions without lists | +214% Bootstrap | 240 |
| Remember results of functions | +188% Bulma | 750 |
| Follow the places of rules only, unless a map needs more | +187% Bulma, map | 10 |
| One id for equal colors | +123% Bulma | 40 |
| A table of the keys of large maps | +67% Font Awesome | 260 |
| Skip rules without the target of any `@extend` | +49% Grafana | 160 |
| Compare what selectors contain before the selectors | +43% Quasar | 130 |
| Remember who has a name used with `as *` | +22% USWDS | 65 |
| Run numeric `@while` loops directly | +21% Bootstrap | 2,400 |
| The 47 hints about inlining | +19% Bulma | 330 |
| Hash ids with one multiplication | +17% USWDS | 130 |
| Round numbers without writing all their digits first | +17% Just the Docs | 80 |
| See from its letters that a text is no color | +16% Mastodon | 60 |
| Print plain text without looking for escapes | +12% Bulma | 20 |
| A table of texts of our own | +10% Font Awesome | 350 |
| Evaluate variables and literals in place | +9% Bulma | 90 |
| One table for what each character can be | +8% Reveal.js | 180 |
| Look for a character 8 bytes at a time | +7% Video.js, map | 160 |
| Remember parsed media queries | +7% Just the Docs | 40 |
| Call `map-get`, `map-has-key` and `type-of` directly | +6% Vuetify | 240 |
| Read a selector that is one class without the parser | +6% Font Awesome | 120 |
| Print values without making them first | +5% Just the Docs | 830 |
| Copy short text without a call (`unsafe`) | +5% Just the Docs | 400 |
| Copy the names of a forwarded module at once | +4% USWDS | 120 |
| Stop reading a value at the character after it | +4% Font Awesome | 20 |
| Remember parsed selectors | +3% Mastodon | 30 |
| Remember which plain name is a text | +3% Just the Docs | 60 |
| Use lists of the parser again | +2.5% Grafana, map | 35 |
| Remember where a variable with a namespace is | +2.4% Font Awesome | 20 |
| Make room in lists before they grow | +2.3% GOV.UK | 200 |

**Needed together**, for the target of 3% in total: without one, a project needs less than 2% more.

| Route | Without it | Tokens |
|---|---|---:|
| Remember where a function with a namespace is | +2.0% Bulma | 35 |
| Remember the last key looked up at a place | +1.9% AdminLTE | 80 |
| Quote plain text without looking for escapes | +1.8% Bootstrap | 60 |
| Check text 8 bytes at a time | +1.8% Bulma | 110 |
| Look for import-only files only if there are any | +1.8% Video.js | 40 |
| Skip spaces 8 at a time | +1.7% Mastodon | 65 |
| Print functions of CSS without making a value | +1.6% Mastodon | 170 |
| Hash text 8 bytes at a time | +1.5% GOV.UK | 250 |
| Compare text without a call | +1.3% Mastodon | 170 |
| Use literal text as it is | +1.3% Mastodon | 15 |
| Store a sum in a loop straight into the variable | +1.1% Bootstrap | 25 |
| Find lines 8 bytes at a time, and try the next ones first in a source map | 9% more time for Mastodon, map | 270 |
| Remember where a rule was written | +1.0% Quasar | 30 |
| Keep a line of the file before in source maps | +0.8% Just the Docs, map | 40 |
| Know which files are ASCII | +0.8% Just the Docs, map | 15 |
| Print numbers of one digit directly | +0.7% Tabler | 40 |
| Skip the table when few entries are merged | +0.5% Bulma | 10 |
| Run `abs()` of a variable directly | +0.5% AdminLTE | 100 |

**Deleted**: a separate loop for counting, lists of up to eight items without memory of their own, a
direct table of slots, writing whole numbers and indentation in their own ways, copying ids in
place, a printer built twice for maps, a first pass over rules before `@extend`, a filter of compounds,
four decimals at once, and 205 of 251 hints. Each saved less than 2% of the instructions on every
project.

## Jobs that are done one way now

| Job | before | now |
|---|---|---|
| Run `@extend` | once for the CSS, and again with places for messages | once, with places |
| Find a variable that may not exist | separate code for blocks, functions, mixins and imports | one list of candidates |
| Call a function or mixin | own code for few and for many arguments | one |
| Divide | when a value is made, and when it is printed | when it is made |
| Write a number | for whole, short and long numbers | one, after rounding |
| Hold text that is being written | bytes, checked with `unsafe` code | `String` |
| Start a compile again | for three reasons | for two: a source map needs more places, or an `@extend` fails across `@media` |
| Compare with Dart Sass | six scripts, and generators of random stylesheets | `expected.mjs` and `answer.mjs` ask once, `all.sh` compares |

## Memory safety

Four `unsafe` blocks are left. Miri runs all of them in every test, under both of its models.

| Block | Why |
|---|---|
| `Bump::str` in `values/base.rs` | Text in the arena, which is how nothing is freed one by one |
| `in_arena` in `values/value.rs` | The same for lists and maps |
| `grown` in `values/value.rs` | Adds to a list in place. Without it, adding 10,000 items in a loop takes 800 MB |
| `put` in `values/base.rs` | Copies short text. Without it, Just the Docs needs 5% more instructions |

`gates/crash.sh` damages stylesheets of sass-spec and of the projects and looks for crashes and hangs.
The last seeds, 113 to 115, tried 8.5 million of them without a finding, after all crashes that others
had found were fixed. One stylesheet never ends: its mixin includes itself inside of a rule with
two selectors, and Dart Sass runs out of memory on it.

## The bloat rate

`gates/bloat.mjs` changes the code in random places, one at a time, such as `<` to `<=` or a function
to one that returns nothing. A change counts if sass-spec, the projects, the tests and
the instructions all stay as they were.

Before plan 015 it was 17.3% (27 of 156 changes). Now it is **7.4%** (22 of 299), or 7.0% without the
shortcuts that are only needed together. About ten of the 22 cannot be noticed, since they only change a
limit, a random number or how much memory is taken at once, or since `|` and `^` do the same there. About
nine are in code for rare input that no check covers. So the target of 5% is missed.

After plan 015, 829 lines ran in no case of sass-spec and in no project. The tests ran all but 101 of them:

- 38 run while the engine is built: they make its tables of functions and color channels.
- About 20 refuse what the engine does not support, or stop at a limit.
- The others are ends of `match`es that the compiler asks for, and spots for odd input, such as
  an unclosed string in the text that a warning recommends.

## How it is built

```text
engine ──▶ sheet ────────┐
       │                 ▼
       ├────▶ program ─▶ vars ─▶ values
       └────▶ files ─────────────▲
```

| Layer | What it does |
|---|---|
| [src/values](src/values) | Values, operators, calculations and built-in functions |
| [src/host.rs](src/host.rs) | Functions and importers of whoever calls the engine |
| [src/files.rs](src/files.rs), [src/url.rs](src/url.rs) | Finds the files that `@use` and `@import` name |
| [src/vars](src/vars) | The names of each module, `@use` and `@forward`, and remembered results |
| [src/program](src/program) | Parses a file into flat lists and turns variables into slots |
| [src/sheet](src/sheet) | Selectors, media queries, `@extend`, the output, the order of rules and source maps |
| [src/engine](src/engine) | Runs the program, and makes warnings and errors |
| [src/report.rs](src/report.rs), [src/restate.rs](src/restate.rs) | Draw the marked source, and write code again as a warning recommends |

Most of the speed comes from how things are stored: values of two 64-bit words, one arena for a
whole compile, a flat syntax tree, numbers for text and selectors, and one buffer for the output.
That was 78% of the gain over Grass on Bootstrap and 63% on Bulma. It is one design, so it cannot be
copied into Grass in parts.

## Using it from a package

An npm package that takes the place of `sass` needs more than CSS. [`Options`](src/lib.rs) has what it can ask for,
and who asks for none of it pays nothing. [package](package) is the npm package that does it all.

| What the JavaScript API has | What to give the engine |
|---|---|
| `compileString` with `url` and `importer` | `entry`: an importer. The path that `compile` and `watch` take is the URL then, or empty. The engine never asks for that URL, only `load`s it |
| `importers`, `loadPaths` | `importers`, `load_paths` |
| `containingUrl` | `Context::containing_url`. If the importer is in another language, send it `Context::peek` with the question, and call `containing_url` when the answer says that someone looked |
| `nonCanonicalScheme` | `Importer::is_non_canonical`. For an importer with `findFileUrl` that is every scheme but `file` |
| `quietDeps`, `verbose` | `quiet_deps`, `messages: Messages::All` |
| `silenceDeprecations`, `fatalDeprecations` | `silence`, `fatal`: names such as `slash-div`. The engine ignores others. A package has to check them, warn about them, and turn a version into names |
| `futureDeprecations` | Nothing. Dart Sass 1.109.0 has no deprecation of that kind, so a package only checks the names |
| `alertAscii`, `alertColor` | `Style::ascii`, `Style::color`. The engine does not look whether there is a terminal |
| `loadedUrls` | `Output::loaded`, which starts with the URL of the entry |
| `logger` | `Output::messages`, or `Failure::messages` if there is an error, all at once at the end |
| `Exception` | `Failure::error`. Its kind is `Unsupported` if [the engine lacks something](#what-it-leaves-out) |
| `sourceMap` | `source_map`. `Loaded::source_map_url` is the name of a file in it, also for the entry. Without that the map holds the text |

A [`Message`](src/report.rs) has its text, the places it is about, and the calls that led there. Lines, columns and offsets
count from zero and in UTF-16 units, as in JavaScript. The first place is the `span`. Others only have a label, for the drawing.
`Message::text` draws all that Dart Sass prints, and `Message::stack` only the calls. Nothing is drawn before someone calls
these.

A dependency is what `quietDeps` means by it: a file that was not found relative to the one that loads it, and all that
such a file loads. As in Dart Sass, `@warn` in it is reported anyway, and a fatal deprecation in it is no error. The one
about selectors without white space is reported there too, and can be fatal.

An importer that looks at the containing URL is asked again for each load, and any other one only once for each URL.
[Two things differ from Dart Sass](#known-differences-from-dart-sass) in what importers are asked.

## Compiling again after an edit

`watch` in [src/lib.rs](src/lib.rs) keeps everything that a compile found out, for as long as it runs. The
first compile records what each statement at the top level of a file reads, sets, says and prints. The
next one goes through the whole program from the start and loads all files again, but parses only what changed.
It runs a statement only if that is new or read something that is different now. For all others it repeats
what they set, said and printed ([src/engine/watch.rs](src/engine/watch.rs)). So an error may stop it
anywhere, and files may come and go. `@extend` runs again if its rules changed, and the CSS before the first
and after the last change is copied.

**Importers get the same questions as in a whole compile, in the same order**, since they may answer something
else each time. So whoever calls `watch` need not know what an importer found or that its files changed: it gets
all of them again, and the engine compares their text. To give each compile an importer of its own, pass one that
hands the questions on. A statement that calls a function of the host, `random()` or `unique-id()` runs in every
compile, and what uses the result only if that is another one.

Milliseconds with warnings. The edits are those of [gates/edits.txt](gates/edits.txt), and each number is the
average with taking the edit back:

| | Whole | Recorded | Value | New rule | Shared variable | New name | Mixin | New load | Error | Its repair | It keeps |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Bootstrap | 4.7 | 5.2 | 0.21 | 0.16 | 3.5 | 0.35 | 0.63 | 0.20 | 2.7 | 0.21 | 5.6 MiB |
| Bulma | 7.3 | 7.9 | 0.21 | 0.20 | 5.4 | 0.28 | 0.21 | 0.76 | 3.9 | 0.26 | 10.1 MiB |
| Grafana | 0.97 | 1.06 | 0.18 | 0.12 | 0.08 | 0.19 | 0.20 | 0.15 | 0.09 | 0.18 | 2.3 MiB |
| Tabler | 8.8 | 9.5 | 0.32 | 0.30 | 6.0 | 0.47 | 0.42 | 0.33 | 7.6 | 0.41 | 11.0 MiB |
| Font-Awesome | 1.53 | 1.70 | 0.08 | 0.08 | 0.79 | 0.25 | 0.08 | 0.08 | 0.74 | 0.08 | 4.2 MiB |
| GOV.UK | 2.2 | 2.4 | 0.14 | 0.11 | 0.26 | 0.17 | 0.47 | 0.27 | 2.3 | 0.15 | 3.3 MiB |
| Mastodon | 3.0 | 3.2 | 0.08 | 0.06 | 0.30 | 0.07 | 0.11 | 0.12 | 2.6 | 0.10 | 4.4 MiB |
| USWDS | 23 | 25 | 0.92 | 0.90 | 2.1 | 2.0 | 2.2 | 2.5 | 17.6 | 1.18 | 28.2 MiB |
| Vuetify | 4.6 | 4.8 | 0.05 | 0.06 | 3.7 | 0.07 | 0.05 | 0.06 | 0.88 | 0.05 | 5.3 MiB |
| Quasar | 4.4 | 4.6 | 0.15 | 0.15 | 0.27 | 0.19 | 0.47 | 0.30 | 0.34 | 0.16 | 5.0 MiB |
| AdminLTE | 5.6 | 6.3 | 0.24 | 0.21 | 0.21 | 0.22 | 0.22 | 0.59 | 5.2 | 0.28 | 6.7 MiB |
| Video.js | 0.59 | 0.62 | 0.04 | 0.04 | 0.06 | 0.05 | 0.05 | 0.10 | 0.42 | 0.04 | 1.3 MiB |
| Reveal.js | 0.60 | 0.62 | 0.06 | 0.06 | 0.12 | 0.06 | 0.12 | 0.49 | 0.28 | 0.08 | 1.3 MiB |
| Minimal-Mistakes | 2.1 | 2.5 | 0.13 | 0.10 | 0.57 | 0.16 | 0.21 | 0.33 | 1.20 | 0.13 | 3.1 MiB |
| Just-the-Docs | 0.89 | 0.95 | 0.04 | 0.06 | 0.09 | 0.08 | 0.09 | 0.07 | 0.32 | 0.06 | 2.1 MiB |
| Bulma with `@import` | 7.3 | 7.9 | 0.40 | 0.40 | 0.39 | 0.63 | 0.42 | 0.95 | 3.6 | 0.45 | 11.6 MiB |
| USWDS with `@import` | 22 | 25 | 1.5 | 1.4 | 2.5 | 2.7 | 2.8 | 2.8 | 17 | 1.5 | 30.8 MiB |

The same with an importer like that of Vite, which loads all files but the entry. Its own time is left out:

| | Whole | Value | New rule |
|---|---:|---:|---:|
| Bootstrap | 4.5 | 0.27 | 0.23 |
| Bulma | 7.0 | 0.40 | 0.40 |
| Grafana | 0.97 | 0.18 | 0.12 |
| Tabler | 8.5 | 0.44 | 0.42 |
| Font-Awesome | 1.5 | 0.10 | 0.10 |
| GOV.UK | 2.4 | 0.50 | 0.48 |
| Mastodon | 3.0 | 0.12 | 0.10 |
| USWDS | 23 | 2.4 | 2.3 |
| Vuetify | 4.4 | 0.12 | 0.12 |
| Quasar | 4.3 | 0.24 | 0.21 |
| AdminLTE | 5.5 | 0.36 | 0.32 |
| Video.js | 0.60 | 0.07 | 0.07 |
| Reveal.js | 0.58 | 0.07 | 0.06 |
| Minimal-Mistakes | 2.1 | 0.19 | 0.16 |
| Just-the-Docs | 0.92 | 0.07 | 0.08 |
| Bulma with `@import` | 7.5 | 0.62 | 0.61 |
| USWDS with `@import` | 24 | 3.0 | 2.9 |

`compare rebuild --edit everywhere` changes digits, takes lines away, and adds rules, names, `@use` and files,
in all files of the projects, and in stylesheets that load Bulma and USWDS with `@import`. It takes each of
these 11,662 edits back and compares CSS, warnings and source map with those of a whole compile. With `--importer yes`
it also compares what the importer was asked. **It tests rebuilds in all of them**: 85% of the 23,324 results
come from a rebuild, with and without the importer. The others are 3,066 edits that make an error, and about 350
fresh starts to free memory. In Font Awesome, Grafana and Reveal.js it is only 48 to 135 rebuilds each, as they have
few files that count.

`gates/chained-edits.sh` finds what single edits miss: errors that take several edits in a row. It writes small
stylesheets that load each other, changes them at random up to 31 times, and compares every rebuild with a whole compile:
CSS, errors, warnings, source map, the list of loaded files and what an importer was asked. The entry and the other files come
from importers or not, and warnings about dependencies or `@import` are wanted or not. It shrinks what is wrong to a small
example. **Run it after
changes to the rebuild code**, which is `watch()` and all that is kept between compiles. Other changes don't need it, so
`all.sh` leaves it out.

**What still takes a whole compile:**

- **An edit that makes an error.** A rebuild runs until it finds the error, and then a compile without
  records words it. The edit that repairs it is a normal rebuild.
- **What many edits left behind.** Old values and old output stay in memory. If they take twice as much as after the
  first compile, it starts from nothing. On Bootstrap that is one of 12 edits of all kinds, on USWDS one of 90.
  Over 5,000 edits a rebuild does not get slower. The whole process grows to 3.5 times what the first compile
  keeps on Bootstrap (20 MiB) and 2.3 times on USWDS (64 MiB), and up to 33 MiB on Bootstrap if only values change.
- **A message that needs more places than were kept**, once. From then on they are kept.
- **A function with the name of a built-in one** that an edit brings in sight, replaces or takes away.
- **An error that a compile without records does not give.** That would be a bug of the rebuild. No check met it.

With these in the program every edit takes a whole compile, since something would have to be known that nobody records:

- a function or mixin in a block, which keeps the variables around it alive
- a variable that a module gets only after it ran, as a name can then mean something else to all who use it
- a warning about combinators in an `@extend`, which depends on all rules at the end

After an edit, a file that starts with a byte order mark is always parsed as a whole. A statement always runs again
that calls `meta.load-css()`, or has `@import` in a block of a file that uses modules. If an `@import` brings other
names than before in sight, or the same ones from another file, all statements after it run again.

## What it leaves out

Nothing is skipped silently. The engine refuses these with an "unsupported" error, so that it does
not guess. No case of sass-spec and none of the fifteen projects needs one:

- **Too much for the stack**: blocks or parentheses nested over 800 deep, and calls nested over
  400 deep. Dart Sass as an npm package overflows its own stack at about 300 calls.
- **An `@extend` that Dart Sass fails at**, by a crash or by never finishing, or that needs over
  100,000 steps. (Bulma needs 584.)
- **An empty `url()` in a compressed `@import`**: Dart Sass crashes.
- **What depends on the names that Dart Sass looked up before**:
  - after `$x: 1` at the top level, where `@use "m" as *` gives another `$x`: setting `$x` in `@if` or `@each`,
    if a block of the file also has a local `$x` or sets it with `!global`
  - `@import` in a block, of a file that forwards a variable, mixin or function that the block also has, or
    next to `!global` or a mixin in the block
  - a mixin or function of a block that runs again, if something refers to it
  - a hidden rule after an at-rule next to a file imported like that
- **A media query of a module inside of nested properties** (`font: { … }`). Dart Sass reports an error.
- **URLs** with a user, a port that the scheme implies or brackets in the host, and `@import "./b:c"`.
- **Hosts**: a default value in a function's signature that uses a variable.

## Known differences from Dart Sass

**Importers are asked about an `@import` in a block when its file is read**, and Dart Sass asks when the block runs. So the order
of questions can differ, and so can their number: a block that runs twice asks once, and one that never runs asks too.
An importer can only change the CSS that way if it answers something else each time. The user accepted this on 2026-12-26.
All other loads ask in the order of Dart Sass and as often, with one exception: if the entry has no URL, and an importer
looks at the containing URL, Dart Sass can ask once more for what another file loaded too.

Only odd input shows these:

- The last digits of colors far outside of what a screen can show, of `math.sin()` and similar functions, and
  of `math.log()`.
- An escape in the name of an unknown at-rule is resolved, an escaped space before the end of a line of a
  custom property or before `{` loses a space, and the recommendation in a warning keeps escapes.
- `if($condition, $rest...)` evaluates all arguments, which shows if one of them warns or fails.
- Line numbers in messages, if a file mixes `\n` with a lone `\r`.
- On a stylesheet that is broken in two ways, or in an unusual one, the error can be another one, or be marked
  in another place. That goes for errors about `@extend` across `@media` and for warnings about combinators too.
- If a selector starts with an interpolation that is empty, as in `#{""}a`, the source map leads to that.

**The two engines do not do the same work**, so the ratios above are not exact. Grass draws no marked
source and gives all 330 warnings of Bootstrap, where the engine gives 21 like Dart Sass. Grass's
source maps lack 3 to 5% of the mappings.

## Checks

Every check compares with Dart Sass 1.109.0.

- **sass-spec**: 11,923 cases with the expected CSS and 2,574 with the expected error, and their warnings.
- **The fifteen projects**: CSS, messages and source maps, printed normally and compressed, and loaded in
  ten ways, such as with `@use`, with `@import` in a rule and with `meta.load-css()`. With two stylesheets that import Bulma
  and USWDS it is 297 in all.
- **`cases/`**: 1,083 stylesheets of our own with the answers of Dart Sass, for what sass-spec does not cover, such as
  colors and silent or fatal deprecations.
- **The 500 most used stylesheets of npm packages**, once: the same CSS for all of them. They come from 75
  packages. 271 give no CSS by themselves, as they only define variables and mixins.

## Run it again

Measured on an Apple M1 Pro with macOS 15.6.1. The scripts need macOS for `lockf` and its instruction
counts. [rust-toolchain.toml](rust-toolchain.toml) says which Rust everything here takes, and `rustup` fetches it.
Builds and timings wait for `/tmp/grass-heavy.lock`, so that no two of them run at once. Do
not run the checks while something is being timed.

```sh
cd bench/diagnostics/new-engine
gates/all.sh /path/to/bench/real-world/.cache  # sass-spec, projects, tests, Clippy (1 min, first time 5)
gates/crash.sh 7 60                            # damaged stylesheets from seed 7 for 60 seconds
gates/chained-edits.sh                         # after changes to rebuilds only: random edits from a new seed (1 min)
gates/miri.sh                                  # memory safety; needs nightly Rust (45 min, and 35 more for the tests of rebuilds)
gates/size.sh                                  # tokens, lines, program and lines that no check runs; needs `rustup component add llvm-tools`
gates/bloat.mjs 7 200                          # 200 changes from seed 7; needs cargo-mutants (5 min)
./check.sh && node gates/times.mjs             # the times above (2 min)
target/release/compare cost --root target/expected   # the instructions above
```

```sh
target/release/compare rebuild --root target/expected             # the edits of gates/edits.txt
target/release/compare rebuild --root target/expected --edit everywhere --mode map --importer yes
```

The second is [described above](#compiling-again-after-an-edit) (1 min). `--a pause` waits half a second before each
compile, and `--a long --rounds 5000` makes many edits in one go and prints what they take and keep.

`gates/expected.mjs` asks Dart Sass about the projects in `gates/projects.txt`; `all.sh` runs it the first
time. `gates/entries` has entry files for two of them, and those that load Bulma and USWDS with `@import`. `gates/spec.sh` runs sass-spec alone, and
`gates/spec-passing.txt` names the cases that must pass. `gates/answer.mjs cases/NAME.hrx` fills in what
Dart Sass answers to new cases. `examples/compile.rs` is the smallest program that uses the engine.

How the engine came about, with the numbers of plans 007 to 013, is in this file at commit `20a38a17`.
