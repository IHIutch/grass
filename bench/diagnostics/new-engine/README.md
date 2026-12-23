# A new engine, to see how fast a correct compile can be

A Sass compiler of its own, written for plans 007 and 009 to 012. It will not ship as
it is. It shares no code with Grass and compiles ten unmodified projects to the same
bytes, warnings and source maps as **Dart Sass 1.109.0**. What Dart Sass does is what
counts as correct. Grass is only here to show how fast the engine is: it follows Dart Sass
1.101.0, so its CSS differs in places.

Plans 007 to 011 followed Dart Sass 1.101.0 as well. Their results below are as they
were then. Plan 012 moved it to 1.109.0 and [taught it every color](#what-plan-012-adds).

## Recommendation

**Finish this engine.** Seven projects that
nobody had tuned it for did not break the design, and it is about three to five times as
fast as Grass:

| Times as fast as Grass | CSS only | with warnings | with warnings and map |
|---|---:|---:|---:|
| Bootstrap | 4.41× | 4.12× | 3.96× |
| Bulma | 4.54× | 4.52× | 4.73× |
| Grafana | 3.55× | 3.37× | 3.07× |
| Tabler | 3.78× | 3.70× | 3.54× |
| Font Awesome | 3.22× | 3.19× | **2.96×** |
| GOV.UK | 4.33× | 4.31× | 4.03× |
| Mastodon | 3.57× | 3.51× | 3.19× |
| USWDS | 3.17× | 3.14× | 3.29× |
| Vuetify | 4.52× | 4.50× | 4.29× |
| Quasar | 3.70× | 3.67× | 3.67× |
| **median** | **3.74×** | **3.68×** | **3.60×** |
| target for the median | | 3.5× | 3.5× |
| target for each project | | 3× | 3× |

Font Awesome with a source map is the only target missed, by [about 1%](#the-targets).

- **The lead held on projects it was not made for.** Before any tuning, four of the
  seven were already 3.2 to 4.6 times as fast. Three were not: USWDS 1.6×,
  Quasar 2.1× and Font Awesome 2.2×. Each had [one cause](#what-the-tuning-changed)
  that had nothing to do with the design.
- **No project needed a special case**, for its CSS or for its speed.
- **The work it used to skip is cheap.** Positions, warnings and source maps
  (plan 009) cost 6 to 8% more instructions for CSS only. The seven hardest parts of
  the language (plan 010) cost 3 to 4%, and less after tuning.
- **What is missing does not touch the core.** The engine passes 12,604 of the 14,497
  cases of sass-spec, the shared test suite of Sass, and refuses the
  other 1,893. It has to pass all of them before anyone can use it. The largest group,
  [`sass:selector`](#what-is-left-for-sass-spec), builds on the `@extend` that is already
  there. A rough estimate for all of it is 18 to 21 hours of an agent's work.
- **It cannot be moved over in pieces.** The gain comes from how everything is
  stored, and that is one design. Copying parts into Grass is not a cheaper way.

What speaks against it:

- **The next project can be slow again.** Three of seven had a slow spot that no
  earlier project showed. Each took less than an hour to fix, but expect more.
- **Font Awesome and Grafana with a source map have no room**: one is 1% under the target
  for each project, the other 2% above it.
- **New kinds of random stylesheets still find wrong CSS.** Two generators written
  after the tuning found five old mistakes within a few thousand cases, three of them
  wrong CSS. All are fixed.
- **sass-spec is not the whole way.** The Node addon, WebAssembly, the command line
  and watching files would have to move to the new engine too. Nobody has estimated
  that.

## Seven projects nobody tuned it for

Plan 011 adds Tabler, Font Awesome, GOV.UK, Mastodon, USWDS, Vuetify and Quasar.
The CSS, every warning and every source mapping of all ten projects are those of
Dart Sass, printed normally and compressed. So are the CSS of 70 changed settings, ten
for each of the seven, and of the 78 that Bootstrap and Bulma already had.

"Untuned" is at `7fa14cb6`, the first commit that compiles all of them, and "tuned" at
`9d95faf9`. Bootstrap, Bulma and Grafana were tuned in earlier plans.

| Times as fast as Grass | CSS only | | with warnings | | with warnings and map | |
|---|---:|---:|---:|---:|---:|---:|
| | untuned | tuned | untuned | tuned | untuned | tuned |
| Tabler | 3.83× | 3.83× | 3.75× | 3.78× | 3.58× | 3.60× |
| Font Awesome | 2.26× | 3.26× | 2.25× | 3.21× | 2.19× | 3.01× |
| GOV.UK | 4.20× | 4.34× | 4.18× | 4.34× | 3.92× | 4.09× |
| Mastodon | 3.61× | 3.58× | 3.54× | 3.52× | 3.17× | 3.20× |
| USWDS | 1.57× | 3.17× | 1.57× | 3.14× | 1.73× | 3.30× |
| Vuetify | 4.54× | 4.61× | 4.51× | 4.57× | 4.30× | 4.35× |
| Quasar | 2.15× | 3.74× | 2.14× | 3.70× | 2.24× | 3.70× |
| median of all ten | 3.72× | 3.78× | 3.65× | 3.74× | 3.37× | 3.65× |

In detail, tuned. These are the medians of 60 rounds of `gates/times.mjs`, without a
profile-guided build on either side. A run just before the last fixes gave ratios within 2%. "p95" is the
time that 95% of the rounds stay under, and "memory" is how far one compile raises
the peak above the loaded files.

| | | Grass | New engine | Faster | p95 | M instructions | Memory (MiB) |
|---|---|---:|---:|---:|---:|---:|---:|
| CSS only | Bootstrap | 17.10 ms | 3.84 ms | 4.45× | 17.48 → 3.91 | 227.2 → 50.5 | 11.3 → 3.9 |
| | Bulma | 42.20 ms | 9.27 ms | 4.55× | 42.76 → 9.62 | 558.3 → 134.7 | 17.9 → 9.0 |
| | Grafana | 3.24 ms | 0.90 ms | 3.61× | 3.27 → 0.91 | 44.9 → 12.6 | 4.4 → 1.8 |
| | Tabler | 30.07 ms | 7.86 ms | 3.83× | 31.65 → 8.15 | 381.5 → 100.4 | 22.8 → 8.1 |
| | Font-Awesome | 4.98 ms | 1.53 ms | 3.26× | 5.12 → 1.62 | 74.9 → 22.0 | 8.0 → 3.6 |
| | GOV.UK | 9.23 ms | 2.13 ms | 4.34× | 9.40 → 2.18 | 127.0 → 24.3 | 7.7 → 2.4 |
| | Mastodon | 10.56 ms | 2.94 ms | 3.58× | 11.59 → 3.29 | 134.7 → 36.0 | 11.6 → 4.2 |
| | USWDS | 69.31 ms | 21.87 ms | 3.17× | 70.86 → 22.19 | 905.5 → 300.9 | 41.4 → 27.2 |
| | Vuetify | 19.77 ms | 4.29 ms | 4.61× | 20.01 → 4.50 | 260.9 → 72.1 | 11.6 → 4.7 |
| | Quasar | 15.49 ms | 4.15 ms | 3.74× | 15.78 → 4.29 | 215.9 → 61.5 | 10.9 → 4.2 |
| | **median** | | | **3.78×** | | | |
| with warnings | Bootstrap | 17.19 ms | 4.11 ms | 4.18× | 17.51 → 4.24 | 228.2 → 53.6 | 11.5 → 3.9 |
| | Bulma | 41.63 ms | 9.19 ms | 4.53× | 42.57 → 9.55 | 558.3 → 135.2 | 17.9 → 9.0 |
| | Grafana | 3.25 ms | 0.95 ms | 3.41× | 3.30 → 0.97 | 45.0 → 13.1 | 4.4 → 1.8 |
| | Tabler | 30.04 ms | 7.95 ms | 3.78× | 30.45 → 8.12 | 382.1 → 102.3 | 22.9 → 8.1 |
| | Font-Awesome | 4.97 ms | 1.55 ms | 3.21× | 5.11 → 1.61 | 74.9 → 22.3 | 8.0 → 3.6 |
| | GOV.UK | 9.20 ms | 2.12 ms | 4.34× | 9.41 → 2.19 | 127.0 → 24.4 | 7.7 → 2.4 |
| | Mastodon | 10.53 ms | 2.99 ms | 3.52× | 10.71 → 3.07 | 134.7 → 36.7 | 11.6 → 4.2 |
| | USWDS | 69.59 ms | 22.17 ms | 3.14× | 71.83 → 23.35 | 907.4 → 303.3 | 41.4 → 27.4 |
| | Vuetify | 19.57 ms | 4.28 ms | 4.57× | 19.98 → 4.45 | 260.9 → 72.3 | 11.6 → 4.7 |
| | Quasar | 15.49 ms | 4.18 ms | 3.70× | 15.71 → 4.28 | 216.0 → 62.0 | 11.1 → 4.2 |
| | **median** | | | **3.74×** | | | |
| with warnings and map | Bootstrap | 19.44 ms | 4.82 ms | 4.03× | 19.84 → 4.93 | 261.3 → 61.5 | 12.0 → 4.3 |
| | Bulma | 48.82 ms | 10.44 ms | 4.68× | 49.39 → 10.63 | 671.7 → 152.2 | 18.3 → 9.7 |
| | Grafana | 3.62 ms | 1.17 ms | 3.10× | 3.72 → 1.23 | 50.7 → 15.8 | 5.1 → 2.1 |
| | Tabler | 34.08 ms | 9.46 ms | 3.60× | 34.23 → 9.61 | 442.1 → 118.7 | 23.2 → 8.4 |
| | Font-Awesome | 5.39 ms | 1.79 ms | 3.01× | 5.48 → 1.84 | 81.7 → 25.7 | 8.3 → 3.8 |
| | GOV.UK | 10.71 ms | 2.62 ms | 4.09× | 11.76 → 2.87 | 146.1 → 29.4 | 8.1 → 2.7 |
| | Mastodon | 11.91 ms | 3.72 ms | 3.20× | 12.24 → 3.82 | 155.0 → 45.4 | 12.2 → 4.6 |
| | USWDS | 81.47 ms | 24.72 ms | 3.30× | 83.25 → 25.19 | 1086.6 → 332.2 | 41.7 → 28.4 |
| | Vuetify | 22.55 ms | 5.19 ms | 4.35× | 23.08 → 5.41 | 307.9 → 84.0 | 11.8 → 5.2 |
| | Quasar | 17.51 ms | 4.73 ms | 3.70× | 18.08 → 4.87 | 246.8 → 68.3 | 11.2 → 4.6 |
| | **median** | | | **3.65×** | | | |

**Grass does not do the same work**, so the ratios are not exact comparisons. Grass
gives the same CSS for all ten. But it prints every repeated warning, where Dart Sass
and the engine stop after five of a kind, and it leaves out the marked source and the
stack trace. Its source maps have fewer mappings. (The closing line that counts what was
left out is not counted here.)

| | Warnings: Grass | Engine and Dart Sass | Mappings: Grass | Engine and Dart Sass |
|---|---:|---:|---:|---:|
| Bootstrap | 330 | 20 | 8,500 | 8,674 |
| Bulma | 0 | 0 | 15,002 | 15,452 |
| Grafana | 7 | 7 | 4,116 | 4,297 |
| Tabler | 146 | 5 | 18,685 | 19,313 |
| Font Awesome | 0 | 0 | 4,647 | 4,688 |
| GOV.UK | 0 | 0 | 5,378 | 5,418 |
| Mastodon | 0 | 0 | 11,644 | 12,331 |
| USWDS | 92 | 6 | 20,492 | 23,679 |
| Vuetify | 0 | 0 | 12,283 | 12,292 |
| Quasar | 90 | 5 | 7,984 | 8,063 |

### What the tuning changed

One profile of each slow project showed one cause, and one round of fixes was enough:

- **USWDS** spent 35% of its time emptying tables. For each module the engine remembers
  where a name comes from, and it emptied all of these tables whenever any module was
  used. Now they have an age instead. After that, 15% went to passing on names: USWDS has
  over 500 `@forward`s, most of them of the same 1,500 names. Each module now has its
  own small table, and a file that only forwards copies it whole.
- **Font Awesome** has a map with about 1,900 entries. To find a repeated key, the
  engine compared each key with all before it, which took 43% of the time. Maps with
  over 16 entries now use a hash table for that.
- **Quasar** spent 60% on asking, for `@extend`, whether one selector covers another. For
  most pairs the answer is no, because the first contains a class that the second does
  not. That is now a single comparison of two numbers.

USWDS uses 2.7 MiB more memory than before for it, and still a third less than Grass.

### What is left for sass-spec

Every refused case, by the feature it stops at. The engine stops at the first thing it
does not know, so some cases need a second group too. The hours are an estimate for one
agent, from the commit times of the last plans: plan 009 took 5.5 hours, plan 010 took
4.7 and plan 011 about 5.

| Cases | What they need | Hours |
|---:|---|---:|
| 778 | **`sass:selector`**: `is-superselector()`, `extend()`, `unify()` and `replace()`. `@extend` already does all three things inside | 2–3 |
| 231 | **`if()` with CSS conditions** such as `if(media(print): 1)`. Only `sass()` conditions work now | 2–3 |
| 226 | **`sass:meta` and `call()`**: `get-module()`, `load()`, lists of a module's members, `calc-args()`, `feature-exists()`, `content-exists()`, `call()` with a string | 2 |
| 187 | **Special CSS values**: `element()`, `progid:`, odd forms of `url()`, unicode ranges, `%` alone, `=`, and functions named like these. 39 of them are in the tests of color functions | 2 |
| 173 | **Plain CSS files**, which allow nesting but nothing else of Sass | 2–3 |
| 91 | **Selectors** with a namespace, and `&` at the top level | 2 |
| 63 | **Other functions**: `string.split()`, `random()`, `unique-id()`, a few named arguments, lists nested in brackets | 1 |
| 61 | **At-rules and comments**: nested media conditions, some `@supports` conditions, interpolation in the name of an at-rule | 2 |
| 57 | **Calculations** in capitals or with a vendor prefix, and lists in them | 1 |
| 26 | **Modules**: import-only files, `@forward` of a built-in module | 2 |
| **1,893** | | **18–21** |

## What plan 012 adds

Dart Sass 1.109.0 instead of 1.101.0, and every color it knows: all 16 color spaces,
missing channels (`none`), and all functions of `sass:color`, old and new.

| sass-spec of Dart Sass 1.109.0 | All | Colors (`core_functions/color`) |
|---|---:|---:|
| after the move to 1.109.0 | 7,125 of 14,497 | 1,007 of 6,471 |
| with every color | **12,604** of 14,497 | **6,431** of 6,471 |

No case is refused for a color function, a space or a channel. The 40 that are left among
the colors stop at syntax that has nothing to do with them: 35 at `%` alone, in
`attr(c, %)`, four at the `=` in `alpha(opacity=50)`, and one at an argument without a name
after one with a name.

**How it works.** A color is its space, three channels, its transparency and one bit for each
part that is missing. There is one way from any space to any other: to the linear light of the
first, through one matrix, and into the second. The matrices are those of Dart Sass, digit
for digit. Between RGB, HSL and HWB, which are the same light, that part is left out. The old functions, such as `lighten()` and `red()`, which
Dart Sass 2 removes, are in a file of their own, `values/builtins/legacy_colors.rs`. A function of
the host gets and returns colors of every space, with a missing channel as `None`.

### What it costs

**Nothing.** These are millions of instructions, before any color was added and after, and the plan
allowed 1% more:

| | with warnings | | with warnings and map | |
|---|---:|---:|---:|---:|
| Bootstrap | 54.1 → 54.4 | +0.5% | 62.1 → 62.3 | +0.5% |
| Bulma | 135.5 → 135.1 | −0.3% | 152.8 → 152.1 | −0.5% |
| Grafana | 13.2 → 13.2 | 0% | 15.9 → 15.9 | 0% |
| Tabler | 103.7 → 103.5 | −0.2% | 120.0 → 119.8 | −0.2% |
| Font Awesome | 22.4 → 22.3 | −0.7% | 25.8 → 25.7 | −0.6% |
| GOV.UK | 24.5 → 24.5 | 0% | 29.5 → 29.5 | 0% |
| Mastodon | 37.1 → 37.1 | 0% | 45.8 → 45.8 | −0.1% |
| USWDS | 303.6 → 302.7 | −0.3% | 332.4 → 331.3 | −0.4% |
| Vuetify | 72.8 → 72.6 | −0.2% | 84.8 → 84.6 | −0.2% |
| Quasar | 62.5 → 62.5 | 0% | 68.9 → 69.0 | 0% |

Storing the colors and computing with them were built together, so this is the price of both.
Bulma, which makes thousands of colors, first took 7% more. What helped was a remainder
that only runs for a hue outside of 0 to 360 degrees, not making the text `none` when nothing
is missing, and one hint to the compiler. The table of texts also grows
without computing their hashes again.

`src/` has 27,052 lines, 1,194 more than before the colors. 218 of them are the
matrices.

### The targets

The medians of 60 rounds of `gates/times.mjs`, as in plan 011. Grass follows Dart Sass 1.101.0,
so its CSS now differs for all projects but Font Awesome, Mastodon and Vuetify.

| | | Grass | New engine | Faster | p95 | M instructions | Memory (MiB) |
|---|---|---:|---:|---:|---:|---:|---:|
| CSS only | Bootstrap | 17.12 ms | 3.88 ms | 4.41× | 17.43 → 4.05 | 227.3 → 51.3 | 11.3 → 3.9 |
| | Bulma | 41.44 ms | 9.13 ms | 4.54× | 41.94 → 9.36 | 558.2 → 134.5 | 17.9 → 9.0 |
| | Grafana | 3.25 ms | 0.92 ms | 3.55× | 3.33 → 0.93 | 44.9 → 12.7 | 4.4 → 1.8 |
| | Tabler | 29.97 ms | 7.92 ms | 3.78× | 32.10 → 8.80 | 381.4 → 101.3 | 22.8 → 8.1 |
| | Font Awesome | 4.99 ms | 1.55 ms | 3.22× | 5.08 → 1.64 | 74.9 → 22.0 | 8.0 → 3.6 |
| | GOV.UK | 9.23 ms | 2.13 ms | 4.33× | 10.22 → 2.29 | 127.0 → 24.4 | 7.7 → 2.5 |
| | Mastodon | 10.53 ms | 2.95 ms | 3.57× | 10.95 → 3.11 | 134.7 → 36.3 | 11.6 → 4.2 |
| | USWDS | 69.13 ms | 21.82 ms | 3.17× | 70.58 → 22.03 | 905.6 → 300.1 | 41.4 → 26.4 |
| | Vuetify | 19.53 ms | 4.33 ms | 4.52× | 19.86 → 4.57 | 260.9 → 72.4 | 11.6 → 4.7 |
| | Quasar | 15.49 ms | 4.18 ms | 3.70× | 15.71 → 4.28 | 215.9 → 62.0 | 10.9 → 4.2 |
| | **median** | | | **3.74×** | | | |
| with warnings | Bootstrap | 17.18 ms | 4.17 ms | 4.12× | 17.46 → 4.24 | 228.3 → 54.4 | 11.5 → 3.9 |
| | Bulma | 41.51 ms | 9.18 ms | 4.52× | 41.86 → 9.46 | 558.2 → 135.1 | 17.9 → 9.0 |
| | Grafana | 3.26 ms | 0.97 ms | 3.37× | 3.31 → 0.98 | 45.0 → 13.2 | 4.4 → 1.8 |
| | Tabler | 30.06 ms | 8.13 ms | 3.70× | 30.76 → 8.50 | 382.0 → 103.7 | 22.9 → 8.2 |
| | Font Awesome | 5.01 ms | 1.57 ms | 3.19× | 5.10 → 1.62 | 74.9 → 22.3 | 8.0 → 3.6 |
| | GOV.UK | 9.21 ms | 2.14 ms | 4.31× | 9.35 → 2.18 | 127.0 → 24.5 | 7.7 → 2.5 |
| | Mastodon | 10.52 ms | 3.00 ms | 3.51× | 10.80 → 3.11 | 134.7 → 37.0 | 11.6 → 4.2 |
| | USWDS | 69.26 ms | 22.02 ms | 3.14× | 71.09 → 22.37 | 906.8 → 302.7 | 41.4 → 26.6 |
| | Vuetify | 19.50 ms | 4.34 ms | 4.50× | 19.83 → 4.54 | 260.9 → 72.6 | 11.6 → 4.7 |
| | Quasar | 15.47 ms | 4.22 ms | 3.67× | 15.62 → 4.31 | 216.0 → 62.5 | 11.1 → 4.2 |
| | **median** | | | **3.68×** | | | |
| with warnings and map | Bootstrap | 19.34 ms | 4.88 ms | 3.96× | 19.82 → 4.96 | 261.3 → 62.3 | 12.0 → 4.3 |
| | Bulma | 48.93 ms | 10.35 ms | 4.73× | 50.04 → 10.67 | 671.5 → 152.1 | 18.3 → 9.7 |
| | Grafana | 3.62 ms | 1.18 ms | 3.07× | 3.66 → 1.20 | 50.7 → 15.9 | 5.1 → 2.1 |
| | Tabler | 34.09 ms | 9.63 ms | 3.54× | 39.27 → 10.80 | 442.3 → 119.9 | 23.2 → 8.5 |
| | Font Awesome | 5.39 ms | 1.82 ms | 2.96× | 5.87 → 2.02 | 81.7 → 25.7 | 8.3 → 3.8 |
| | GOV.UK | 10.63 ms | 2.64 ms | 4.03× | 10.98 → 2.77 | 146.1 → 29.5 | 8.1 → 2.7 |
| | Mastodon | 11.89 ms | 3.73 ms | 3.19× | 12.23 → 3.88 | 155.0 → 45.8 | 12.2 → 4.6 |
| | USWDS | 81.22 ms | 24.65 ms | 3.29× | 85.22 → 25.09 | 1086.6 → 331.2 | 41.7 → 27.5 |
| | Vuetify | 22.42 ms | 5.23 ms | 4.29× | 22.96 → 5.40 | 308.0 → 84.4 | 11.8 → 5.2 |
| | Quasar | 17.52 ms | 4.78 ms | 3.67× | 17.77 → 4.88 | 246.7 → 69.0 | 11.2 → 4.6 |
| | **median** | | | **3.60×** | | | |

**Every project should be three times as fast, and 19 of 20 are.** Font Awesome with a
source map took 1.82 ms, and 1.80 would do. Twelve more runs of 300 rounds each gave 2.97× to
3.00×, and the build from before the colors gave 2.97× to 2.99× in four, so the colors did not cause
it. One round of tuning found no single cause: the largest parts are parsing the file with its
5,000 variables and looking up their names. The **medians are above 3.5×** in both modes.

## What plan 010 adds

The results are [below](#what-plan-010-showed).

Seven features that might not have fitted. This is how Dart Sass does each, and
what changes here. Everything was written down before the first of them was
built. `tests/engine.rs` has the examples.

Two things in the engine are at stake. A variable becomes a numbered slot while
the file is parsed, so no name is looked up while the program runs. And each
part of the CSS is written once, as finished text. Three ideas serve several
rows:

- **A list of slots.** Where the parser can't tell which variable is meant, it
  lists the slots that may hold it, from the innermost block outwards. The
  program takes the first that holds something. Where it can tell, the code
  stays as it was. (A, B and D)
- **Compile again.** A few cases need more bookkeeping than an ordinary
  stylesheet should pay for. When the engine meets one it starts over with that
  bookkeeping on. Plan 009 does the same for some messages. (A and E)
- **Copy finished rules.** The rules of a module can be printed again somewhere
  else, with their `@extend`s applied. (B and C)

### A. Variables that may or may not exist

```scss
$size: 1;
.a {
  @each $i in 1 2 {
    now: inspect($size) variable-exists(late);   // 1 false, then 3 true
    @if $i == 1 { $size: 2 !global; }
    @if $i == 1 { $late: here; }
    $late: $i;
    $size: 3;
  }
  after: $size;                                  // 2
}
```

*Dart Sass* keeps a map of variables for each open block. It looks from the
innermost block outwards, and remembers in which block it found a name. If
`!global` runs before anything has looked up a name, it remembers the global one
and no longer sees a local variable that exists.

*Here* the name becomes a list of slots, and an assignment sets the first one
that holds something, or else that of the innermost block. `variable-exists()`
gets the lists of the variables in sight where it is called. What Dart Sass
remembers matters only after `!global` with a local variable of that name in
sight. Then the engine starts over and keeps, for that one name, a slot with what
Dart Sass would remember.

### B. `@import` inside a block, and `meta.load-css()`

```scss
// _b-part.scss: $size: 2px; $color: green; p { color: $color; }
// _b-module.scss: $color: black !default; q { color: $color; }
//                 @media print { q { color: $color; } }
$color: red;
.theme { @import "b-part"; size: $size; }
.other { @include meta.load-css("b-module", $with: (color: blue)); }
```
```css
.theme p { color: green; }
.theme { size: 2px; }

.other q { color: blue; }
@media print { .other q { color: blue; } }
```

*Dart Sass* runs an imported file as if its text stood in the block, so its
variables are local ones there. `load-css()` runs a module once, by itself, and
then copies its finished rules into the block.

*Here* an `@import` in a block is parsed when the block is, as a part of it. Its
variables get slots of that block, and the code after it knows them. What goes
wrong in the file is reported only if the `@import` runs, as in Dart Sass. For
`load-css()` a module needs its own list of printed nodes, so that they can be
left out of the main output and copied.

### C. `@import` of a file that uses modules

```scss
// _c-lib.scss: $color: blue !default; @function double($n) { @return $n * 2; }
//              .lib { color: $color; }
// _c-old.scss: @use "c-lib"; @forward "c-lib"; .old { color: c-lib.$color; }
$color: red;
@import "c-old";
.a { color: $color; width: double(2px); }        // blue, 4px
```

*Dart Sass* gives such a file its own list of modules but shares the variables of
the file that imports it. The variables in sight configure what it forwards, and
what it forwards then hides members of the same name. The CSS of its modules goes
where the `@import` stands.

*Here* a namespace belongs to a module. It has to belong to a file run, of which
one module can have several. The slots of variables stay where they are. The CSS
is copied as for `load-css()`.

### D. Mixins and functions defined in a block

```scss
.a {
  $n: 1;
  @mixin show($x) { value: $n + $x; @content; }
  $n: 5;
  @include show(4);                                                    // 9
  @include meta.apply(meta.get-mixin("show"), 1) { extra: yes; }       // 6
}
.b { exists: mixin-exists(show); }                                     // false
```

*Dart Sass* treats them like variables of the block. Each remembers the blocks
around it and sees later changes in them.

*Here* they get slots like variables, and a call goes through the same lists. One
that is defined in a block also remembers where the variables of that block are on
the stack. Their results are never remembered. If one is called after its block
has ended, which takes `get-function()` and a global variable, the engine refuses.

### E. `@extend` that depends on where a selector was written

```scss
.c { x: y; }
.a.b { @extend .c; }
.a.b.d { @extend .c; }
.a { @extend .b; }
```
```css
.c, .a.b.d, .a.d, .a.b, .a { x: y; }
```

*Dart Sass* drops a selector that another one covers, unless it is more specific
than the rule it came from. It knows that rule for each place where a class was
written: the two `.a` here count differently.

*Here* equal selectors share one number, so the places are lost. The engine goes on
with the highest specificity of any place. If that is enough to decide, the
places don't matter. If not, it does the `@extend`s again with numbers that also
say the place.

### F. Functions and importers of the host

```scss
@use "host:colors";                              // the host says: $main: teal;
@function twice($x) { @return next() + $x; }     // the host counts up
.a { color: colors.$main; b: twice(1) twice(1) next(); }
```
```css
.a { color: teal; b: 2 3 3; }
```

*Dart Sass* calls them whenever the stylesheet does, and never remembers a result.

*Here* the engine remembers results of functions in the stylesheet, which must not
include `twice()`. It counts as one that has an effect, like one with `@warn`. The
host implements the Rust traits in `src/host.rs`. When the engine starts over, it
gives the host's first answers again instead of asking twice.

Three things a host may notice: values are copied on the way in and out, so a
function that gets a large map pays for its size. An `@import` in a block asks an
importer while the engine reads the block, even if it never runs. And an importer
that answers with a `file:` URL has to load that file itself, because there is
nothing yet like `findFileUrl` of Dart Sass.

### G. Compressed output

```scss
/* gone */
/*! kept */
$list: 0.50px, 1.0px;
.a > .b,
.c { margin: $list; color: #ff0000; background: rgba(0, 0, 0, 0.5); }
@media screen and (min-width: 1px), print { .d { color: hsl(120, 50%, 50%); } }
```
```css
/*! kept */.a>.b,.c{margin:.5px,1px;color:red;background:rgba(0,0,0,.5)}@media screen and (min-width: 1px),print{.d{color:hsl(120,50%,50%)}}
```

*Dart Sass* prints values, selectors and queries in another way, but only in the
output. In `"#{$list}"` they keep their usual form.

*Here* the text of a declaration is written once, so whether it is the final text
has to be known at that point. It is: only the value of a declaration is. The
printer writes the rest, such as selectors and `@media`, when all is known. The
compressed CSS and source maps of Bootstrap, Bulma and Grafana are the same as
those of Dart Sass to the byte.

## What plan 010 showed

| | | Instructions, compared with the start | | | Random stylesheets refused |
|---|---|---:|---:|---:|---:|
| | | Bootstrap | Bulma | Grafana | |
| A | variables that may not exist | +0.5% | 0.0% | +1.2% | 0% |
| B | `@import` in a block, `load-css()` | +0.2% | +0.3% | +0.6% | 0% |
| C | `@import` of a file that uses modules | +0.4% | +0.4% | +0.6% | 3.3% |
| D | mixins and functions in a block | +0.6% | +0.6% | +0.4% | 0.6% |
| E | `@extend` by place | +0.4% | +1.0% | +0.3% | 2.1% |
| F | functions and importers of the host | +0.1% | −0.1% | +0.1% | 4.2% |
| G | compressed output | +0.6% | +0.4% | +0.8% | 3.3% |
| | **all seven** | **+2.7%** | **+2.6%** | **+3.9%** | |
| | after one round of tuning | +1.9% | +1.6% | −3.6% | |
| | target | 2% | 2% | 2% | 5% |

The refusals are those of the last full run. Dart Sass compiles more than three
quarters of the stylesheets made for each row. None gives wrong CSS.

Instructions are those of a compile to CSS only. With warnings or a source map
they grow a little less. Grafana with a source map stayed at 3.00× to 3.04× after
every row.

- **The seven features alone miss the 2% target**, by 0.6 to 1.9 points. The
  total meets it because of the tuning, and most of that made something faster
  that was already there: about 40% of quotients with many decimals took the slow way
  to print a number, because the test for "too close to a tie to round quickly" was far too
  careful. That would have made the engine of plan 009 faster too.
- **Nothing in the design had to change.** Variables are still slots, and the CSS
  is still written once. No feature needed a special case for a project.
- **The random stylesheets again found what the projects and sass-spec do not.**
  The late ones: a crash with source maps for a function in a block, an endless
  loop after an error in a selector with a comment, and wrong CSS for a name that
  two modules forward to an `@import`. All are fixed.
- **Some forms are refused on purpose**, where Dart Sass's result depends on what it
  happened to run or look up before. [The list](#what-it-leaves-out) has them.

In detail, with Grass at `e4ecce89`, 100 rounds, and no profile-guided build on
either side. A second run gave ratios within 1.5% of these. "p95" is the time that
95% of the rounds stay under, and "memory" is how far one compile raises the peak
above the loaded files.

| | | Grass | New engine | Faster | p95 | M instructions | Memory (MiB) |
|---|---|---:|---:|---:|---:|---:|---:|
| CSS only | Bootstrap | 18.89 ms | 4.15 ms | 4.55× | 19.71 → 4.56 | 227.6 → 50.6 | 11.3 → 3.8 |
| | Bulma | 42.37 ms | 9.81 ms | 4.32× | 45.17 → 10.49 | 558.4 → 142.6 | 17.9 → 9.1 |
| | Grafana | 3.27 ms | 0.89 ms | 3.67× | 3.46 → 0.93 | 44.9 → 12.3 | 4.4 → 1.8 |
| with warnings | Bootstrap | 17.34 ms | 4.13 ms | **4.20×** | 19.90 → 4.64 | 228.6 → 53.4 | 11.5 → 3.8 |
| | Bulma | 42.15 ms | 9.71 ms | **4.34×** | 45.31 → 10.32 | 558.4 → 142.8 | 17.9 → 9.1 |
| | Grafana | 3.28 ms | 0.95 ms | **3.47×** | 3.32 → 0.99 | 45.0 → 12.7 | 4.4 → 1.8 |
| with warnings and map | Bootstrap | 19.48 ms | 4.83 ms | **4.03×** | 21.57 → 5.38 | 261.3 → 61.2 | 12.0 → 4.3 |
| | Bulma | 49.10 ms | 10.86 ms | **4.52×** | 51.08 → 11.34 | 671.5 → 159.5 | 18.2 → 9.8 |
| | Grafana | 3.65 ms | 1.16 ms | **3.16×** | 3.87 → 1.26 | 50.7 → 15.3 | 5.1 → 2.1 |

Compressed output is as fast: Bootstrap takes 50.7 million instructions, against
50.6 for expanded CSS.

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
All 1,207 sass-spec cases where the engine reports an error match the expected
text in full.

**Warnings and `@debug`** also have the text, place and trace of Dart Sass, with
its limit of five deprecation warnings of a kind and the closing count. Those of
the three projects are the same to the byte, also with `--verbose`: 330 for
Bootstrap. So are those of every sass-spec case the engine accepts.

**Source maps** are those of Dart Sass: the same files, and each of the 8,674
mappings of Bootstrap, 15,452 of Bulma and 4,297 of Grafana.

A message or a mapping that points to where a variable got its value needs more
than an ordinary compile keeps. The engine tracks it for a source map, and for a
message it compiles once more. None of the three projects needs that.

| M instructions | Bootstrap | Bulma | Grafana |
|---|---:|---:|---:|
| before | 46.65 | 129.15 | 12.03 |
| positions and traces in errors | 47.97 (+2.8%) | 134.72 (+4.3%) | 12.24 (+1.8%) |
| `@warn` and `@debug` | 47.96 (0%) | 134.72 (0%) | 12.25 (0%) |
| deprecations, not collected | 49.03 (+2.2%) | 138.81 (+3.0%) | 12.50 (+2.0%) |
| source maps, not made | 49.65 (+1.3%) | 140.06 (+0.9%) | 12.77 (+2.1%) |
| **all of it, for CSS only** | **+6.4%** | **+8.4%** | **+6.1%** |
| warnings, collected | 52.52 (+5.8%) | 140.43 (+0.3%) | 13.15 (+3.0%) |
| and the source map, made | 60.17 (+14.6%) | 156.77 (+11.6%) | 15.71 (+19.5%) |

Each percentage is against the row before it. For Grass, collecting costs 0 to
0.4% and the source map 13 to 20%.

### How close it is to the targets

These are the numbers at the end of plan 009. Grass at `e4ecce89`, 100 rounds, no
profile-guided build on either side. "p95" is the time that 95% of the rounds stay under, and "memory" is how far one
compile raises the peak above the loaded files. "Target" says how far above it
the result is.

| | | Grass | New engine | Faster | Target | p95 | M instructions | Memory (MiB) |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| CSS only | Bootstrap | 17.92 ms | 3.93 ms | 4.55× | | 18.85 → 4.13 | 227.6 → 49.7 | 11.3 → 3.8 |
| | Bulma | 43.72 ms | 9.92 ms | 4.41× | | 45.66 → 10.45 | 558.5 → 140.1 | 17.9 → 8.9 |
| | Grafana | 3.38 ms | 0.96 ms | 3.51× | | 3.59 → 1.05 | 44.9 → 12.8 | 4.4 → 1.7 |
| with warnings | Bootstrap | 18.00 ms | 4.24 ms | **4.25×** | +21% | 18.63 → 4.51 | 228.6 → 52.5 | 11.5 → 3.8 |
| | Bulma | 43.66 ms | 9.87 ms | **4.43×** | +27% | 45.09 → 10.25 | 558.5 → 140.4 | 17.9 → 8.9 |
| | Grafana | 3.36 ms | 1.01 ms | **3.32×** | +11% | 3.58 → 1.10 | 45.0 → 13.2 | 4.4 → 1.8 |
| with warnings and map | Bootstrap | 20.11 ms | 4.88 ms | **4.12×** | +18% | 20.90 → 5.13 | 261.3 → 60.2 | 12.0 → 4.2 |
| | Bulma | 50.50 ms | 10.88 ms | **4.64×** | +33% | 51.91 → 11.41 | 671.7 → 156.8 | 18.2 → 9.6 |
| | Grafana | 3.80 ms | 1.25 ms | **3.05×** | +2% | 4.44 → 1.45 | 50.7 → 15.7 | 5.1 → 2.0 |

What this showed:

- **Positions and warnings are cheap** when nobody reads them. They need a table
  next to the syntax tree, and no change to how values are stored.
- **Source maps cost the most**, and Grafana is the closest to its target because
  it has the most to map for the work it does: 336 mappings per million
  instructions of the CSS alone, against 175 for Bootstrap and 110 for Bulma.
- **The first version of source maps was far slower**: 3.29× for Bootstrap, 3.94×
  for Bulma and 2.03× for Grafana. Each mapping into another file had scanned that
  whole file for text that is not ASCII. Remembering the answer and finding line
  breaks 8 bytes at a time gave most of the gain. Profiles of Grafana showed
  both, so it is no longer a project that nothing was tuned for, but neither
  change is specific to it. This was the one round of fixes the plan allows.

**The two engines do not give the same messages and maps**, so the ratios are not
exact comparisons:

- Grass passes on the text and place of a warning. The engine also draws the
  marked source and the stack trace.
- Grass has no limit of five. It gives all 330 warnings of Bootstrap, where the
  engine gives 21 like Dart Sass. If the engine also makes all 330 in full, it is
  **3.37×** as fast on Bootstrap (3.34× with a source map), 4 to 5% under the
  target. The other two projects do not change. Each of these warnings costs
  about 47,000 instructions. We have not tried to lower that.
- Grass's source maps are marked as a prototype. They lack 3 to 5% of Dart
  Sass's mappings, and up to 55 per project point somewhere else.

### Known differences from Dart Sass

Only random stylesheets found these:

- A color whose channels are not whole numbers can differ in the last digit in a
  message.
- "Target selector" in the error about `@extend` across media queries can be one
  character longer under the source, if the extending selector was itself
  extended. In a file that is imported in a block, that error can name another
  place.
- If a selector starts with an interpolation that is empty, as in `#{""}a`, the
  source map leads to that and not to what follows it.
- On a stylesheet that is broken in an unusual way, or in two ways, the engine may
  give another error than Dart Sass. In the last 42,000 random stylesheets this
  happened once, and the first difference above once.
- In a warning about combinators in wrong places, the marked part can be another one if
  a rule repeats its parent or a mixin runs several times. If one rule gives several such
  warnings, their order can differ.
- `@forward ... as a-* show ...` of a module that is already loaded, and is then configured:
  both report an error, but not the same one. The same goes for a map literal with two
  repeated keys, of which one is in a nested map.
- The last digits of `math.sin()` and similar functions, and of `math.log()`, can differ from
  the JavaScript build of Dart Sass.
- A few selectors that extend each other can give more results than anyone can
  wait for. Dart Sass then runs on or stops with "Bad state: No element", which is
  a crash. The engine refuses above 100,000 steps. Bulma needs 584.

## What plan 007 measured

The sections from here to [Other projects](#other-projects) are from before
plan 009, when the engine skipped positions, warnings and source maps. Grass was
at `66bd5692`.

| | Grass | New engine | Faster | M instructions | Memory added | Target |
|---|---:|---:|---:|---:|---:|---|
| Gate 1: Bootstrap's configuration | 2.49 ms | 0.70 ms | **3.6×** | 35.4 → 8.3 | 3.1 → 1.3 MiB | 3×: passed |
| Gate 2: Bootstrap through its helpers | 10.76 ms | 2.50 ms | **4.3×** | 141.5 → 29.8 | 8.5 → 2.9 MiB | 4×: passed |
| Gate 3: all of Bootstrap | 17.17 ms | 3.54 ms | **4.85×** | 227.5 → 46.0 | 11.3 → 3.6 MiB | 5×: **missed by 3%** |
| All of Bulma | 42.30 ms | 8.79 ms | **4.8×** | 568.9 → 127.9 | 17.8 → 8.6 MiB | none set |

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

Plan 009 added `report`, which draws the source a message is about, and `restate`,
which prints an expression as warnings quote it. Only `engine` and the parser use
them. The source maps are in `sheet`.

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

Tried without tuning. The engine stops at the first thing it does not support.

| Project | First stop in plan 007 | First stop after plan 009 |
|---|---|---|
| Bulma | modules | same CSS as Grass |
| Grafana | modules | same CSS as Grass |
| Tabler | `if(sass(...): ...; else: ...)` | a selector that ends with a combinator |
| Font Awesome | modules | a line break inside `:is(...)` |
| govuk-frontend | modules | an escape in an identifier |
| Mastodon | modules | a custom property over several lines |
| reveal.js | not tried | `meta.load-css()` |
| Vuetify, Quasar | not tried | the indented syntax |

[Plan 011](#seven-projects-nobody-tuned-it-for) made all of these work but reveal.js, and
USWDS. AdminLTE, video.js, Minimal Mistakes and Just the Docs need files that the corpus
cache did not have, and fail in both engines.

## What it leaves out

Nothing is skipped silently. The engine refuses these with an "unsupported" error,
so that it does not guess:

- files: plain CSS, import-only files, `file:` URLs without an importer, URLs that would
  have to be normalized, UTF-16, `@forward` of a `sass:` module
- modules: `meta.module-variables()` and its relatives, `meta.get-module()` and `meta.load()`
- `%` alone and `=` as in `alpha(opacity=50)`
- in `sass:selector`: `is-superselector()`, `extend()`, `unify()` and `replace()`
- `random()`, `unique-id()`, `string.split()`, and `call()` with a string
- calculations in capitals, with a vendor prefix, or with a list
- the CSS conditions of `if()`, and some `@supports` and `@media` forms
- selectors with namespaces, `&` at the top level, and an escape in the argument of
  `:nth-child()`
- a few warnings about combinators in wrong places: where an `@extend` changes the
  selector, or where its parent ends with a combinator
- an `@extend` that Dart Sass itself crashes at, or that needs over 100,000 steps
- where Dart Sass's result depends on what it ran or looked up before, if modules
  and `@import` in a block come together: a variable of the block that a file also
  forwards, a mixin or function that is defined again by such an import, and a hidden
  rule after an at-rule next to such a file
- a file that forwards by importing, above one that replaces what it forwards
- hosts: a default value in a function's signature that uses a variable or a call

`tests/engine.rs` has a case for each group, not for every form.

## Checks

Every check compares with Dart Sass 1.109.0.

- **Bootstrap** (276,927 bytes) and **Bulma** (763,799 bytes) are identical.
- **Changed settings**, one at a time: 48 of 48 for Bootstrap, 30 of 30 for Bulma and ten
  for each of the seven projects of plan 011 are identical.
- **CSS, messages and source maps** of all ten projects are those of Dart Sass.
- **Compressed CSS** of the ten projects, with its source map, is that of Dart
  Sass.
- **sass-spec** of Dart Sass 1.109.0: 12,604 of 14,497 cases pass, 10,417 with the expected
  CSS and 2,187 with the expected error text. 1,893 are
  refused, which counts as a failure. None gives wrong CSS, accepts invalid input or
  rejects valid input.
  `gates/spec-passing.txt` names those that pass, and losing one fails the check.
- **Random stylesheets**: CSS, every message and every mapping. This check is not part
  of `gates/all.sh`. The last full run, against Dart Sass 1.101.0, made 60,000 cases, 2,000 for each of 30 areas, from a new seed;
  59,590 are distinct. No CSS or mapping is wrong. Dart Sass compiles 47,084 of the
  cases, the engine refuses 2,546, and in 1,349 Dart Sass ran out of time, most of them
  with `@extend`. Nine differ: six in the text of an error, one in a warning, and two
  took longer than the quarter of a second that the check allows. One of these two does so
  every time, with the right result in 0.09 seconds. Runs before it found the bugs named
  above, so there may be more that are as rare.
- **Settings of every timing**: same process, one thread, files in memory,
  mimalloc for both, a fresh compile per run including cleanup, 60 rounds or more
  that alternate the engines after 6 warm-ups. The table of plan 007 is the first
  of three runs, and the medians of the others are within 1.3% of it. Gate 3 gives 4.85×,
  4.87× and 4.85×, and Bulma 4.81×, 4.80× and 4.75×. The 95th percentiles for the
  new engine are 0.79, 2.58, 3.71 and 9.04 ms, against 2.82, 10.90, 17.78 and
  43.86 ms for Grass.

**The checks can still miss something.** In plan 007, Bootstrap, Bulma, every
setting and sass-spec all passed while the engine still gave wrong CSS for these:

```scss
@while $i <= 3 { $last: $i; $i: $i + 1 }              // $last kept its old value
@function f() { $x: 5 !default !global; @return 1 }   // remembered, so later calls did not set $x
@each $q in a { $z: 6 } $y: 7 !default;               // $y got the 6
```

Random stylesheets found them, the last two only after a generator was written
for functions and globals. In plan 009 they found two more: `-4 % 0.5` gave `-0`,
and `.a\g` kept its backslash. Plan 010 has [its own list](#what-plan-010-showed).
In plan 011 two new generators, for large maps and for files that forward each other, found
that `1in` and `96px` did not count as the same key of a map, and that whoever forwards a
file could get the wrong one of a member that this file replaces.
The generators are part of the repository.

## Run it again

Measured on an Apple M1 Pro with macOS 15.6.1. The scripts
need macOS for `lockf` and its instruction counts. Builds and timings wait for
`/tmp/grass-heavy.lock`, so that no two of them run at once. Do not run the
checks while something is being timed.

```sh
cd bench/diagnostics/new-engine
corpus=/path/to/bench/real-world/.cache
gates/all.sh $corpus target/sass-spec/spec     # builds, fetches sass-spec, then every check (1 min)
gates/fuzz.sh 7 1000                           # random stylesheets from seed 7 (1 min)
./check.sh                                     # builds what the timings use (1 min)
node gates/times.mjs $corpus                   # the ten projects in three modes (70 s)
gates/time.sh $corpus                          # the table of plan 007 (20 s)
./target/release/compare time --mode map --root $corpus/bulma --entry bulma.scss
gates/shares.sh $corpus                        # what each rule is worth (6 min)
```

`--mode` is `quiet`, `messages`, `map` or `verbose` (every warning). Grafana's
entry is `public/sass/grafana.dark.scss`, with `--load-path public/sass`.

| File | What it does |
|---|---|
| [src/values](src/values) | Values, operators, calculations and built-in functions |
| [src/files.rs](src/files.rs) | Finds the files that `@use` and `@import` name |
| [src/vars](src/vars) | The names of each module, `@use` and `@forward`, and remembered results |
| [src/program/parse](src/program/parse) | Parses a file and turns variables into slots |
| [src/sheet](src/sheet) | Selectors, `@extend`, the output buffer, the order of rules and source maps |
| [src/engine/eval.rs](src/engine/eval.rs) | Runs the program |
| [src/engine/loops.rs](src/engine/loops.rs) | Runs numeric `@while` loops directly |
| [src/engine/messages.rs](src/engine/messages.rs) | Warnings and `@debug` |
| [src/report.rs](src/report.rs) | Draws the marked source and the stack trace |
| [gates/fuzz](gates/fuzz) | Makes random stylesheets and compares them with Dart Sass |
| [harness](harness) | Runs the engine for the checks, and times it against Grass |
