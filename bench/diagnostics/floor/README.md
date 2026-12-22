# How low could a correct compile go?

Milliseconds for one compile inside a warm process. The gap compares the high
side with the low side that reads files too, as the high side does.

| Project | Low side | Low side, reading files | High side | Gap | New engine, predicted | With overlap, predicted |
|---|---:|---:|---:|---:|---:|---:|
| Bootstrap | 0.21 | 0.81 | 15.19 | 19× | 7.8 (3.9–12.6) | 4.3 (2.1–6.7) |
| Tabler | 0.35 | 1.38 | 26.90 | 19× | 13.8 (6.9–22.3) | 7.7 (3.8–12.0) |
| Bulma | 0.25 | 0.77 | 36.57 | 48× | 18.1 (9.1–29.6) | 13.0 (6.5–21.1) |
| USWDS | 0.55 | 4.85 | 71.67 | 15× | 35.4 (17.7–57.0) | 28.3 (14.2–45.3) |
| Font Awesome | 0.12 | 0.22 | 4.36 | 20× | 2.3 (1.2–3.7) | 1.6 (0.8–2.5) |

The low side is work that seems unavoidable, done as fast as we know how. The
high side is the fastest correct compile we have: Grass itself, built with a
profile. **The truth is somewhere in a gap of 15× to 48×, so the low side does
not say where the floor is.** It is so low because almost nothing a compile does
is distinct: without any reuse, Bootstrap evaluates 1,060,572 expressions, but
only 52,523 different ones. The low side pays for those once and gets the rest
for free. Grass already reuses function results and runs numeric loops directly,
which saves some of the repeats, but no known design gets all of them for free.

The more useful targets are the predictions, and they are judgement, not
measurement. They assume an engine that loads files 2×, evaluates
2.5× and writes CSS 2× as fast as Grass (in brackets: 4×, 5×, 4× and 1.3×, 1.5×,
1.3×). They were written on 21 December 2026, before plan 007 had reported a time
to us.

## Decisions

**Plan 007 (a new engine): go on.** The rule stops it if the low side is more
than half of Grass's native time. It is 1.1% on Bootstrap (0.21 of 17.97 ms) and
0.6% on Bulma (0.25 of 43.10 ms). With reading files it is 4.5% and 1.8%.

**Plan 008 (evaluate files at the same time): the rule is met, narrowly.** It
asks for 2× on evaluation with 8 workers in two unrelated projects. Bootstrap
gets 4.5× and Font Awesome 4.0×. Know this before starting:

- **Bulma (1.6×) and USWDS (1.5×) do not pass**, and they are the two slowest
  projects here. In each, one file takes most of the time.
- Font Awesome evaluates for only 2.5 ms, so its 4× saves under 2 ms of 5.
- Splitting files into statements as well would give Bulma 4.1× and USWDS 2.1×,
  before any cost of handing over work. A design that only runs whole files at
  once would miss both.
- Evaluation is only part of a compile. With everything else unchanged, 8 workers
  would take Bootstrap from 18.0 to 9.1 ms, about 2×.

## The low side

| Project | UTF-8 | Tokens | Look up and store | Write CSS | Sum (middle 80%) | Read files | M instructions |
|---|---:|---:|---:|---:|---:|---:|---:|
| Bootstrap | 0.012 | 0.118 | 0.053 | 0.023 | **0.206** (0.202–0.257) | 0.61 | 2.58 |
| Tabler | 0.018 | 0.200 | 0.068 | 0.062 | **0.349** (0.344–0.357) | 1.04 | 4.14 |
| Bulma | 0.011 | 0.143 | 0.043 | 0.054 | **0.250** (0.245–0.260) | 0.51 | 3.07 |
| USWDS | 0.034 | 0.377 | 0.059 | 0.077 | **0.547** (0.542–0.561) | 4.30 | 5.64 |
| Font Awesome | 0.006 | 0.092 | 0.010 | 0.013 | **0.122** (0.121–0.124) | 0.09 | 1.54 |

The first four parts run on one thread with the files already in memory. Reading
the files is separate, and leaves out finding them. Plan 006 hoped that counting
necessary work would raise the low side. **It did not raise it much**: Bootstrap
comes to 0.81 ms with reading. The earlier low side, 0.75–0.77 ms, comes from
another session and used four threads, so compare them only roughly.

This is a model of necessary work, not a proven limit. A cleverer design might
avoid some of it, and any real one has to do more. In particular it does not
parse, resolve names, match `@extend`, or find out which work is a repeat.

- *Tokens*: a run of letters, digits, `-` and `_`, a whole string, or any other
  single character. Comments and spaces are skipped. A slow, plain tokenizer
  finds the same tokens in every file.
- *Look up and store*: one 16-byte table lookup and one 16-byte write for each
  distinct function call and distinct expression.
- *Write CSS*: each line of the real CSS is copied from a shuffled pool of the
  distinct lines. The result is compared with the real CSS on every run.

100 runs per project in 4 rounds. The brackets hold the middle 80%. Bootstrap's
rounds fall into two groups, near 0.20 and 0.23 ms, also when repeated. We do not
know why, and it does not matter for the conclusions.

## The high side

| Project | Grass | Grass with PGO | M instructions | with PGO |
|---|---:|---:|---:|---:|
| Bootstrap | 17.97 (17.90–18.10) | 15.19 (15.12–15.34) | 234 | 192 |
| Tabler | 31.51 (31.27–31.93) | 26.90 (26.73–27.23) | 392 | 324 |
| Bulma | 43.10 (42.99–43.29) | 36.57 (36.45–36.74) | 572 | 469 |
| USWDS | 80.84 (80.37–83.45) | 71.67 (70.92–77.18) | 969 | 839 |
| Font Awesome | 5.14 (5.12–5.47) | 4.36 (4.30–4.66) | 77 | 62 |

40 runs per build in the same 4 rounds, reading files from disk each time, with a
warm file cache. Memory use was not measured. The profile was collected on these
same five projects, so it flatters PGO a little. Both builds give the same CSS. Instructions are per compile, in millions.
These are native times. Warm Node is slower, but was not measured here.
The only other fast compiler we tried, sasso 0.8.0, took about 104 ms for
Bootstrap in its own loop mode (5 compiles, not part of the careful timing).

How the plain build spends its time:

| Project | Load files and parse | Evaluate | After evaluation |
|---|---:|---:|---:|
| Bootstrap | 5.02 | 11.49 | 1.46 |
| Tabler | 8.83 | 19.08 | 3.60 |
| Bulma | 5.15 | 34.48 | 3.47 |
| USWDS | 23.00 | 50.27 | 7.57 |
| Font Awesome | 2.19 | 2.47 | 0.48 |

## How much could overlap

A *unit* is one file imported at the top level, or one iteration of a loop at the
top level of that file. An entry that only hands over to one other file (Tabler,
Bulma, USWDS) stands for that file. If a file has such a loop, what comes before
and after it are units of their own. A unit needs every earlier unit that wrote a
name it reads, and an iteration needs what works out its loop's list.

| Project | Units | Evaluate | Longest unit | Longest chain | 2 workers | 4 | 8 | 8, paying 10 µs a unit |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Bootstrap | 145 | 11.49 | 2.01 | 2.57 | 1.70× | 3.25× | 4.47× | 4.38× |
| Tabler | 602 | 19.08 | 2.57 | 3.63 | 1.79× | 3.26× | 5.26× | 5.16× |
| Bulma | 11 | 34.48 | 21.57 | 21.65 | 1.59× | 1.59× | 1.59× | 1.59× |
| USWDS | 44 | 50.27 | 26.61 | 32.61 | 1.54× | 1.54× | 1.54× | 1.54× |
| Font Awesome | 2029 | 2.47 | 0.35 | 0.60 | 1.76× | 2.80× | 3.97× | 3.53× |

**What holds up everything else**

- Bootstrap: `_variables.scss` (0.3 ms) must come first, then `_maps.scss` and
  `_utilities.scss`. After 0.6 ms nothing depends on anything. The limit is then
  the first breakpoint of `utilities/_api.scss`, at 2.0 ms.
- **The breakpoints of `utilities/_api.scss` do not depend on each other.** The
  six iterations take 5.6 ms, almost half of the evaluation.
- Tabler: `_config.scss` (1.1 ms), then the same loop. `_props.scss` runs late,
  after 14 ms, but 99 later units need it.
- Bulma: `themes/_index.scss` takes 21.6 of 34.5 ms. It is five `@include`s of
  the light and dark themes, which could overlap.
- USWDS: one statement, `@include render-utilities-in(...)`, takes 22.5 of
  50.3 ms. `uswds-global` (4.7 ms) must come first. The chain also holds `usa-nav`,
  but only because two private variables share the name `$our-breakpoints`.
  Without that tie the gain would be 1.6×.
- Font Awesome: `_core.scss` (0.4 ms), then 2,000 icons that need nothing else.

**Smaller units.** Every file on its own, however deep:

| Project | Units | Evaluate | Longest unit | Longest chain | 2 workers | 4 | 8 | 8, paying 10 µs a unit |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Bootstrap | 227 | 11.49 | 2.01 | 2.57 | 1.71× | 3.27× | 4.47× | 4.36× |
| Tabler | 680 | 19.08 | 2.57 | 3.61 | 1.84× | 3.51× | 5.28× | 5.18× |
| Bulma | 206 | 34.48 | 21.54 | 21.58 | 1.60× | 1.60× | 1.60× | 1.60× |
| USWDS | 742 | 50.27 | 22.52 | 25.66 | 1.88× | 1.96× | 1.96× | 1.95× |
| Font Awesome | 2032 | 2.47 | 0.33 | 0.58 | 1.77× | 2.85× | 4.10× | 3.63× |

Every top-level statement on its own:

| Project | Units | Evaluate | Longest unit | Longest chain | 2 workers | 4 | 8 | 8, paying 10 µs a unit |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Bootstrap | 2125 | 11.49 | 2.01 | 2.15 | 1.74× | 3.49× | 5.17× | – |
| Tabler | 5042 | 19.08 | 2.57 | 2.86 | 1.88× | 3.75× | 6.41× | – |
| Bulma | 1424 | 34.48 | 8.45 | 8.45 | 2.01× | 4.02× | 4.08× | – |
| USWDS | 4617 | 50.27 | 22.52 | 23.90 | 1.91× | 2.06× | 2.08× | – |
| Font Awesome | 4755 | 2.47 | 0.16 | 0.22 | 2.00× | 3.86× | 6.10× | – |

**Optimistic run**, 8 workers. Running alone up to the last write that any later
unit reads, then everything else at once, needs no second attempts. Starting
earlier and running again whatever read an old value can be faster:

| Project | Alone before the last needed write | Then at once | Best earlier start | Units run again |
|---|---:|---:|---:|---:|
| Bootstrap | 0.60 of 11.49 | 2.61 | 2.61 | 0 of 145 |
| Tabler | 14.94 of 19.08 | 15.62 | 4.18 | 99 of 602 |
| Bulma | 21.79 of 34.48 | 26.14 | 26.00 | 7 of 11 |
| USWDS | 19.55 of 50.27 | 46.16 | 46.16 | 0 of 44 |
| Font Awesome | 0.35 of 2.47 | 0.62 | 0.62 | 0 of 2029 |

### What the model leaves out

- **It covers evaluation only.** Finding, reading and parsing files is not in it.
- **Extends, warnings and CSS order.** Units would have to keep these to
  themselves until a last pass applies them in source order. The cost of that
  pass is not modeled. Bootstrap registers 63 extensions in 8 files.
  [units.csv](data/units.csv) lists them, without the `!optional` ones.
- **Old values.** Some units overwrite a name that an earlier one reads. Each unit
  would need its own version of the variables.
- **Shared files.** A file that several units `@use` counts for the one that loads
  it first, and the others then wait for that whole unit.
- **Handing over work.** The last column charges 10 µs for each unit and joins
  short iterations into pieces of 0.1 ms. That number is an assumption.
- **Sharing.** Each worker starts without the function results of the others,
  which is in the numbers. Copying variables between threads is not.
- **One set of inputs.** The dependencies are those of this run. A different
  configuration can have others.

## Counts

|  | Bootstrap | Tabler | Bulma | USWDS | Font Awesome |
|---|---:|---:|---:|---:|---:|
| files | 87 | 146 | 74 | 553 | 13 |
| source bytes | 325,842 | 484,698 | 289,478 | 730,326 | 188,943 |
| tokens | 54,049 | 96,948 | 61,534 | 111,134 | 37,839 |
| user calls | 3,708 | 4,293 | 67,020 | 71,704 | 0 |
| distinct user calls | 1,138 | 1,434 | 3,777 | 5,102 | 0 |
| builtin calls | 29,963 | 41,930 | 236,568 | 194,908 | 2,001 |
| includes | 996 | 1,207 | 6,602 | 7,910 | 7 |
| declarations | 5,371 | 12,293 | 10,291 | 12,044 | 2,423 |
| rules | 2,664 | 5,361 | 4,502 | 7,694 | 2,202 |
| selectors | 2,955 | 6,030 | 5,092 | 8,533 | 2,091 |
| distinct selectors | 2,753 | 5,422 | 4,867 | 7,439 | 2,070 |
| extends | 61 | 75 | 57 | 27 | 0 |
| extends matched | 61 | 75 | 57 | 27 | 0 |
| CSS bytes | 273,592 | 672,042 | 763,884 | 746,357 | 104,579 |
| expressions evaluated | 1,060,572 | 1,111,568 | 2,164,944 | 1,341,937 | 22,091 |
| distinct expressions | 52,523 | 60,910 | 36,558 | 34,344 | 12,043 |
| distinct, by place in the source | 83,544 | 104,262 | 72,799 | 79,953 | 16,291 |

The build that counts turns off Grass's function cache and its fast path for
numeric `@while` loops, so evaluated expressions and calls are those of a plain
interpreter. The distinct ones do not depend on that.

Two expressions count as the same if they do the same to the same values. Two
function calls count as the same if the function, the arguments and every
variable read are the same.

## Checks

- **Same CSS.** Every instrumented build gives the same CSS as the plain one on
  all five projects. That CSS is byte-identical to Dart Sass 1.101.0, checked by
  hand with `npx sass@1.101.0 --no-source-map`.
- **Unit times add up.** They are within 1% of a single timer around the whole
  evaluation, which includes loading:

  | Project | Segments | Whole | Difference |
  |---|---:|---:|---:|
  | Bootstrap | 16.58 | 16.57 | +0.1% |
  | Tabler | 28.02 | 28.00 | +0.1% |
  | Bulma | 39.67 | 39.61 | +0.1% |
  | USWDS | 73.63 | 73.15 | +0.6% |
  | Font Awesome | 4.64 | 4.59 | +1.0% |

- **Loops.** Iterations share a scope, which the trace cannot see into. Emptying
  it between iterations leaves the CSS unchanged on all five projects.
- **Other orders.** Three Bootstrap cases and one Font Awesome case move units that
  the analysis calls independent. The two `@use` cases go further. Some of their
  units are tied together, by a file that they share or a name used twice, and
  still give the same rules in reverse. The tables are cautious there. The controls
  must fail:

  ```
  ok   bootstrap: swap tables and buttons: same rules, text moved, 2664 rules
  ok   bootstrap: reverse everything after utilities: same rules, text moved, 2664 rules
  ok   bootstrap: reverse the breakpoints of utilities/api: same rules, text moved, 2664 rules
  ok   bulma: @use: reverse everything after themes: same rules, text moved, 4502 rules
  ok   font-awesome: reverse everything after core: same rules, text moved, 2202 rules
  ok   uswds: @use: reverse the components: same rules, text moved, 7694 rules
  ok   bootstrap: control: maps before variables: does not compile, 2664 rules
  ok   bootstrap: control: utilities/api before utilities: does not compile, 2664 rules
  ok   bootstrap: control: another value for $spacer: other rules, text moved, 2664 rules
  ```

- **Again from nothing.** Building every program with the commands below and
  measuring again gave the same CSS and the same instructions within 1%, apart
  from the USWDS case noted there. The low sides differ by up to 9%, the high
  sides and the gains for 8 workers by up to 4%.
- **Names.** The trace records names, not which module a name belongs to. The
  tables use the cautious answer: a unit needs every earlier writer of a name.
  The exact answer, if every name had one meaning, changes no gain by more than
  2%. Mixin lookups are not reported either, so they come from the syntax and
  include some that never ran.

## Run it again

Measured on an Apple M1 Pro with macOS 15.6.1 and Rust 1.94.0, at `66bd5692`. The
projects are the ones plan 006 names, at the commits pinned in
[manifest.json](../../real-world/manifest.json). Vuetify and the synthetic
extension control, which performance PRs need, are not among them.

Use a worktree you can throw away. The patches apply to `66bd5692`, whose
`crates/` this branch leaves unchanged. From the root of the repository:

```sh
export CORPUS_CACHE=/path/to/bench/real-world/.cache
export CARGO_TARGET_DIR=$PWD/target
floor=bench/diagnostics/floor
bin=$PWD/target/floor/bin out=$PWD/target/floor/out  # not mktemp: see below
mkdir -p "$bin" "$out"

build() { cargo build --release --locked --manifest-path $floor/Cargo.toml; }
build && cp target/release/{native,probe} "$bin"
for patch in counts units; do
  git apply $floor/patches/$patch.patch
  build && cp target/release/native "$bin/$patch"
  git apply -R $floor/patches/$patch.patch
done

# The same program with a profile of these projects.
export RUSTFLAGS="-Cprofile-generate=$out/profile"
build
python3 - "$out" <<'EOF'
import subprocess, sys
sys.path.insert(0, "bench/diagnostics/floor")
import projects
for entry, paths in projects.load(sys.argv[1]).values():
    subprocess.run(["target/release/native", "time", "3", entry, *paths], check=True)
EOF
"$(rustc --print target-libdir)/../bin/llvm-profdata" merge -o $out/profile.data $out/profile
RUSTFLAGS="-Cprofile-use=$out/profile.data" build && cp target/release/native "$bin/native-pgo"
unset RUSTFLAGS

cd $floor
python3 trace.py "$bin" "$out" data      # counts and traces
python3 overlap.py "$out" data           # step 2
python3 run.py "$bin" "$out" data        # times: nothing else may be running
python3 bracket.py "$out" data           # the tables above
python3 reorder.py "$bin/native" "$out/orders"  # other orders
```

Do not put `$out` in a folder from `mktemp`. USWDS's entry file is written there,
and spelled `/var/folders/...` it costs Grass 5% more instructions (1,018 instead
of 969 million) and about 4 ms. The same folder spelled `/private/var/...` does
not, and neither do four other folders. We did not look for the cause.

| File | What it holds |
|---|---|
| [bracket.csv](data/bracket.csv) | The first table, with its parts |
| [low-samples.csv](data/low-samples.csv), [high-samples.csv](data/high-samples.csv) | Every timed run |
| [counts.json](data/counts.json), [probe.json](data/probe.json) | Counts. Each kind of expression: evaluated, distinct, distinct by place |
| [overlap.csv](data/overlap.csv) | Every variant of the overlap model |
| [units.csv](data/units.csv) | Each unit, without loop iterations under 0.01 ms |
| [needs.csv](data/needs.csv) | Which unit needs which, and the first names that tie them |
| [chains.csv](data/chains.csv) | The units on each longest chain |
