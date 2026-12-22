# The same small Sass compiler in Rust, Go, Zig and Dart

Does the choice of language limit how fast a Sass compiler can be? Between Rust,
Go and Zig, no. They are within 6% of each other with ordinary builds. Dart is
about 1.5 times as slow, and adds 15 ms to every start.

All four versions have the same design: 16-byte values (one 64-bit word in Dart,
which has no copyable structs), flat arrays with indexes in place of pointers,
interned text, variables resolved to slots by the parser, and one output buffer.
Each compiles all inputs to the same bytes as Dart Sass 1.101.0.

## Results

Apple M1 Pro, macOS 15.6.1, 2026-12-22. Rust 1.94.0, Go 1.27.5, Zig 0.17.1, Dart 3.14.5.

**Repeated compiles in one process**, ms. The first number keeps the arrays
between compiles, the second starts with new ones.

| | utilities | functions | parsing | geometric mean |
|---|---:|---:|---:|---:|
| Go | 1.12 / 1.40 | 1.44 / 1.67 | 2.00 / 2.88 | 1.48 / 1.89 |
| Rust | 1.16 / 1.20 | 1.53 / 1.56 | 2.12 / 2.35 | 1.55 / 1.64 |
| Zig | 1.20 / 1.23 | 1.47 / 1.50 | 2.18 / 2.40 | 1.57 / 1.64 |
| Dart | 1.68 / 1.75 | 2.23 / 2.53 | 3.41 / 3.91 | 2.34 / 2.59 |
| Rust, profile-guided | 0.99 / 1.03 | 1.43 / 1.46 | 1.26 / 1.49 | **1.21 / 1.31** |
| Go, profile-guided | 1.03 / 1.34 | 1.30 / 1.53 | 1.73 / 2.62 | 1.32 / 1.75 |

Without bounds checks: Zig 1.32, Rust 1.47, Go (profile-guided) 1.29, Dart 2.14.

**One compile from the command line**, ms, startup included. `tiny` is one rule.

| | tiny | utilities | functions | parsing |
|---|---:|---:|---:|---:|
| Rust, profile-guided | 2.5 | 3.7 | 4.0 | 4.4 |
| Zig | 2.5 | 4.2 | 4.2 | 5.4 |
| Go, profile-guided | 3.2 | 4.6 | 4.9 | 6.6 |
| Dart | 17.2 | 19.2 | 19.7 | 21.7 |
| Grass at `e4ecce89`, `--quiet` | 4.1 | 11.5 | 11.3 | 12.2 |
| Dart Sass 1.97.3, native, `--quiet` | 22.6 | 69.7 | 69.2 | 59.5 |

## What we learned

- **How a value is stored matters more than the language.** The first Rust
  version stored a value as a struct of small fields. The compiler took it apart
  into bytes on the stack and put it together again, and Go was faster. Two whole
  64-bit words took about 15% off the function-heavy input in Rust, and 23% in Zig.
- **The same change helps a real engine.** On the prototype of plan 007 (branch
  `research/two-word-values`) it takes 11% off Bootstrap and 19% off Bulma. The
  small versions also return values in registers. That did not help there.
- **Go pays for new memory.** It loses its lead when each compile starts with new
  arrays, as a command-line run does.
- **Most of Dart Sass's time is not Dart.** The Dart version here takes 2 to 4 ms
  after startup. Dart Sass takes 37 to 47 ms, though it does much more.

## Limits

- The small compilers refuse most of Sass, with an error. They have no `@extend`,
  modules, colors, division, warnings or source maps. The gap to Grass is not a
  speedup to expect.
- The profile-guided builds were trained on the inputs that are timed. We did not
  set up profile-guided builds for Zig or Dart.
- One machine. No Node addon or WASM builds, and nothing larger than 400 KB.

## Run it again

```sh
python3 inputs.py                # the generated input and Dart Sass's CSS
RUSTC=rustc ZIG=zig GO=go DART=dart ./build.sh   # 40 s; skips missing languages
python3 measure.py check         # every binary against Dart Sass
lockf -k /tmp/grass-heavy.lock python3 measure.py warm
lockf -k /tmp/grass-heavy.lock python3 measure.py cold 'grass=/path/to/grass --quiet'
```

`in/utilities.scss` is Bootstrap 5's `$utilities` map with its unmodified
breakpoint and utility mixins and utilities API (MIT, © The Bootstrap Authors).
Short functions stand in for RFS, which divides. `in/functions.scss` is written
for this test. `parsing.scss` is generated: mostly text that is parsed and never used.
