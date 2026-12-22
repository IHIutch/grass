<!--
Versioning note: `grass` (crates.io), the native Node.js binding (`ihiutch-grass-napi` on npm), and
the WASM/native npm package (`ihiutch-grass` on npm) version independently of one another. This
file tracks user-visible changes to the `grass` crate and CLI; napi/npm-specific additions are
called out explicitly where relevant.
-->

# Unreleased

## Breaking change for `grass_compiler` callers

- Replace `identifier.as_str()` and `interned_string.resolve_ref()` with
  `name.with_str(|s| ...)` for a scoped lookup or `name.to_string()` for an
  owned copy. The old methods could expose references beyond the lifetime of
  the thread-local string table. Make an owned copy before interning another
  name or passing the text to another thread.

## Breaking (npm packages only: `ihiutch-grass`, `ihiutch-grass-napi`)

- **JS API: `css` no longer ends with a trailing newline.** `compile()`,
  `compileString()`, and their async forms now return `css` exactly as dart-sass's
  JS API does — without a trailing newline. Previously grass appended one, so every
  result differed from dart-sass by a single byte. If you write `result.css` straight
  to a file and need the previous bytes, append `"\n"` yourself.

  **The CLI and the Rust API are unchanged** — both still end output with a newline,
  matching dart-sass's CLI. (dart-sass deliberately has different trailing-newline
  behavior for its CLI and its JS API; grass now matches both.)

## Source maps

- implement Source Map v3 generation end-to-end: CLI (`--no-source-map`, `--source-map-urls`,
  `--embed-sources`, `--embed-source-map`), library (`from_string_with_source_map`,
  `from_path_with_source_map`, `Options::source_map`, `SourceMapData`), the napi binding
  (`CompileOptions.sourceMap`/`sourceMapIncludeSources`, `CompileResult.sourceMap`), and the
  WASM/npm package (same options plumbed through `pkg-publish`)
- map standalone and trailing (`after-}`) comments, in addition to declarations and selectors
- emit UTF-16 code-unit columns in mappings, matching dart-sass/JS source map conventions
- map `@media`, `@font-face`, `@keyframes`, and `@import` at-rules, in addition to declarations,
  selectors, and comments
- map declaration values to their provenance (a bare `$var` value points at the variable's
  declaration site, including through `@use`d modules — which also puts no-CSS-output modules in
  `sources`), with dart-sass's same-line mapping dedup
- extend value provenance to argument bindings — a parameter used inside a mixin, function, or
  `@content` block maps to the call-site argument expression, its default expression, or (for
  rest arglists and `meta.apply`/`call()` forwarding) the invocation node, completing provenance
  for every variable-binding form

## Deprecation warnings

- implement dart-sass's full deprecation system (18 tracked IDs, e.g. `slash-div`, `import`,
  `global-builtin`, `color-functions`, `if-function`, `function-units`)
- add CLI flags `--silence-deprecation`, `--fatal-deprecation`, and `--future-deprecation`
  (repeatable and/or comma-separated); `--fatal-deprecation` additionally accepts a dart-sass
  version to fatalize every deprecation introduced at or before it
- add matching napi `CompileOptions` fields (`silenceDeprecations`, `fatalDeprecations`,
  `futureDeprecations`); `fatalDeprecations` also accepts `{major, minor, patch}` version objects
- unknown deprecation IDs passed to the napi binding now warn and continue, matching the real Sass
  JS API, instead of hard-erroring

## CLI

- implement `-w`/`--watch`: recompile a single `INPUT`/`OUTPUT` pair whenever the entry file's
  directory or a `-I`/`--load-path` directory changes, printing dart-sass-style
  `Compiled ... to ....` status lines (previously accepted but inert flags)
- add `--poll`, a polling backend for `--watch` on filesystems where native file-change events
  don't fire
- implement `--error-css`/`--no-error-css`, matching dart-sass: on a failed compile to an output
  file, a synthesized error stylesheet is written to that file by default (`--no-error-css` deletes
  the file instead); this supersedes the interim "preserve the previous output file on failure"
  behavior, which was never released

## Fixes

- match Dart Sass 1.101.0 rounding for extreme HSL and ProPhoto RGB conversions
  and percentage values returned by `color.channel()` (#66)
- npm (`ihiutch-grass`): the Linux glibc native addons are now built against glibc 2.17 instead
  of the CI runner's glibc. 0.15.0's addons required glibc 2.34, so on RHEL 8, Amazon Linux 2,
  Debian 11, Ubuntu 20.04 and similar systems they failed to load and the package silently fell
  back to the slower WASM engine, where custom `functions`/`importers` throw. The Node entrypoint
  now exports `implementation` (`"native"` or `"wasm"`), `GRASS_DEBUG=1` logs why the fallback is
  active, and native-only option errors include that reason
- fix keyword-argument ordering to match dart-sass's insertion order (was previously unordered in
  some cases)
- fix compound-unit comparability (e.g. `1px*em` and `1em*px` were incorrectly treated as
  incompatible) to match dart-sass's order-independent unit matching
- fix `meta.inspect()` to wrap compound-unit numbers in `calc()`, matching dart-sass
- fix modern-color-space (`oklch`, `oklab`, `lab`, etc.) `$alpha` handling in
  `color.change`/`color.adjust`: percentage scaling, `$alpha: none`, and warning ordering now
  match dart-sass
- fix `color.change()` to no longer require every channel/`$alpha` to be non-missing, matching
  dart-sass (the missing-channel guard was only ever meant for `color.adjust`/`color.scale`)
- fix `@extend` occasionally skipping a style rule whose selector list equals another rule's.
  Selector identity was hashed by address but compared by value, so two such rules could be merged
  in the extension store depending on heap layout.
- **canonicalize file paths like dart-sass: symlinks are no longer resolved.** Each loaded file's
  canonical path is now made absolute and normalized lexically. On macOS and Windows each
  component is also corrected to its on-disk letter case. Previously grass called `realpath`.
  Visible effects, all matching `sass@1.101.0`:
  - a partial reached through two symlinked paths is two modules, so its CSS is emitted twice;
  - relative `@use`/`@import` inside a symlinked file resolve next to the symlink, not its target
    (this matters for pnpm-style `node_modules`);
  - source maps, `loadedUrls`, and error/warning locations keep the symlinked spelling (for
    example `/var/...` on macOS rather than `/private/var/...`).
  It is also cheaper. Case correction reuses the directory listings that import resolution
  already caches, so a compile no longer makes about 16 syscalls per loaded file. `StdFs::canonicalize`
  now returns `NotFound` for a missing path.

## Other

- expose custom builtin Sass functions from the `grass` crate itself: `Options::add_custom_fn` and
  `Builtin`/`Visitor`/`sass_value` are now re-exported behind the default-enabled
  `custom-builtin-fns` feature, rather than requiring a direct dependency on `grass_compiler`
- raise the maximum style-rule nesting depth from 128 to 1024, matching dart-sass more closely
- improve compile performance: the release CLI's USWDS benchmark has dropped from ~271ms to
  ~205ms since the `0.13.4` release
- reuse the result of a Sass function when it is called again with the same arguments in one
  compile and nothing it read has changed. Projects that call functions heavily compile faster:
  the release CLI executes 53% fewer instructions on Bulma, 36% on AdminLTE, 30% on Bootstrap,
  and 21% on USWDS. Functions that print a warning, assign a global, use `random()`, or call a
  host function still run every time
- run `@while` loops inside functions and other blocks faster if they only compute with numbers.
  Bootstrap's `divide()` has such a loop: on top of the change above, the release CLI executes
  13% fewer instructions on Bootstrap. Among the 14 projects we test, only those derived from
  Bootstrap gain anything
- release CLI binaries are now built with profile-guided optimization (PGO), trained on Bootstrap.
  Training on four projects gave no measurable benefit (see `bench/README.md`)
- npm: the macOS arm64 addon is now built with profile-guided optimization. The 14 benchmark projects
  compile about 13% faster in total than with a plain build of the same code, with identical CSS
- npm: `compileAsync`/`compileStringAsync` parallelize across concurrent calls on libuv's
  threadpool. Raise `UV_THREADPOOL_SIZE` before the first async call for multi-entry builds — on 8
  concurrent Bootstrap compiles, 3.76x vs sequential at the default pool of 4, and 6.63x at 8
- add a real-world parity/benchmark corpus: 14 projects (Bootstrap, USWDS, Bulma, Vuetify,
  Mastodon, Grafana and others), all compiling byte-identical to dart-sass 1.101.0
  (see `bench/real-world/results.md`)
- benchmarks and CI standardized on Node 24 LTS (Node 20 reached end of life in April 2026)

# 0.13.4

- support `...$keys` argument to `map-has-key(..)`/`map.has-key(..)`
- parse [aliased colors](https://developer.mozilla.org/en-US/docs/Web/CSS/named-color#description) (e.g. `cyan` for `aqua`) as colors rather than identifiers

# 0.13.3

- implement builtin string-module function `string.split(..)` (#96) by @xpe
- implement functionality for intercepting logs (#93) by cryocz

# 0.13.2

- update rustix dependency to silence security warning
- fix @forward statement altering the scope of the forwarded module (#85) by @kketch
- bump MSRV to 1.70.0

# 0.13.1

- update `clap` dependency to 4.x.x to silence `atty` security warning
- bump MSRV to 1.64.0 for new `clap` version
- fix bug in which `--no-charset` flag wasn't respected

# 0.13.0

- fix various module system bugs when combined with `@import`. this is potentially breaking in rare cases where users were relying on the incorrect behavior
- expose more AST internals in `grass_compiler`
- allow building docs with stable/beta rust compiler
- support `...$keys` argument to `map-get(..)`/`map.get(..)` (#83)

# 0.12.4

- implement builtin map-module functions `map.deep-merge(..)` and `map.deep-remove(..)`

# 0.12.3

No visible changes for users of the `grass` crate

Exposes more internals of the `grass_compiler` crate, allowing for custom functions implemented in rust to be accessed from Sass.

# 0.12.2

- implement an import cache, significantly improving the performance of certain pathological cases
- slash lists can be compared using `==`
- resolve rounding errors for extremely large numbers
- potentially breaking bug fixes in certain color functions
  - `color.hwb(..)` no longer allows whiteness or blackness values outside the bounds 0% to 100%
  - `scale-color(..)` no longer allows the `$hue` argument. previously it was ignored
  - `scale-color(..)`, `change-color(..)`, and `adjust-color(..)` no longer allow invalid combinations of arguments or unknown named arguments
  - many functions that accept hues now convert other angle units (`rad`, `grad`, `turn`) to `deg`. previously the unit was ignored
- improve compressed output of selectors containing newlines and `rgba(..)` colors
- improve resolution of imports containing explicit file extensions, e.g. `@import "foo.scss"`
- fix bug in which whitespace was not emitted between `+` or `-` inside calc for compressed output ([#71](https://github.com/connorskees/grass/pull/71) by @ModProg)

# 0.12.1

- add `grass::include!` macro to make it easier to include CSS at compile time
- various optimizations improving the bootstrap benchmark by ~30% and the bulma benchmark by ~15%
- improve error message for complex units in calculations
- more accurate formatting of named arguments in arglists when passed to `inspect(..)`
- more accurate formatting of nested lists with different separators when passed to `inspect(..)`
- support `$whiteness` and `$blackness` as arguments to `scale-color(..)`
- more accurate list separator from `join(..)`
- resolve unicode edge cases in `str-index(..)`
- more robust support for `@forward` prefixes
- allow strings as the first argument to `call(..)`
- bug fix: add back support for the `$css` argument to `get-function(..)`. regressed in 0.12.0

# 0.12.0

- complete rewrite of parsing, evaluation, and serialization steps
- **implement the indented syntax**
- **implement plain CSS imports**
- support for custom properties
- represent all numbers as f64, rather than using arbitrary precision
- implement media query merging
- implement builtin function `keywords`
- implement Infinity and -Infinity
- implement the `@forward` rule
- feature complete parsing of `@supports` conditions
- support media queries level 4
- implement calculation simplification and the calculation value type
- implement builtin fns `calc-args`, `calc-name`
- add builtin math module variables `$epsilon`, `$max-safe-integer`, `$min-safe-integer`, `$max-number`, `$min-number`
- allow angle units `turn` and `grad` in builtin trigonometry functions
- implement `@at-root` conditions
- implement `@import` conditions
- remove dependency on `num-rational` and `beef`
- support control flow inside declaration blocks
  For example:

```scss
a {
  -webkit-: {
    @if 1 == 1 {
      scrollbar: red;
    }
  }
}
```

will now emit

```css
a {
  -webkit-scrollbar: red;
}
```

- always emit `rgb`/`rgba`/`hsl`/`hsla` for colors declared as such in expanded mode
- more efficiently compress colors in compressed mode
- treat `:where` the same as `:is` in extension
- support "import-only" files
- treat `@elseif` the same as `@else if`
- implement division of non-comparable units and feature complete support for complex units
- support 1 arg color.hwb()

# 0.11.2

- make `grass::Error` a `Send` type
- expose more internals of `grass::Error`, allowing for custom formatting
- fix WASM builds

# 0.11.1

- fix load path bug in which paths were searched for relative to the SCSS file, not the executable (#57)

# 0.11.0

- `fs` option added to allow interception and reimplementation of all file system operations (such as imports)
- `wasm` feature renamed to/replaced with `wasm-exports`, which no longer materially alters the API: `from_path` is reinstated, and `from_string` once again returns the full error type; but the WASM export `from_string` (which returns a string error) is now a new function `from_string_js`. (It was renamed from `wasm` to `wasm-exports` because the name was misleading; Rust code that uses grass doesn’t need this feature, it’s solely to get this `from_string` WASM export.)

# 0.10.8

- bugfix: properly emit the number `0` in compressed mode (#53)

# 0.10.7

- special case plain CSS fn `clamp`
- support more uses of plain CSS fns inside `rgb`/`rgba`/`hsl`/`hsla`
- better support for `@at-root` at the toplevel and inside media queries
- bugfixes for the module system
- more robust handling of load paths that are directories

# 0.10.6

- **feature complete, byte-for-byte support for bootstrap**
  - add bootstrap v5.0.2 to ci
  - run script to verify output against the last 2,500 commits to bootstrap
- feature complete `min`/`max` support -- special functions and `min`/`max` are now allowed as arguments
- removed dependency on `peekmore`, which sped up parsing and simplified lookahead
- emit comments inside the `@if` rule body
- fix bug in `hue(...)` function in which the value would be incorrect when the `red` channel was the highest and the green channel was lower than the blue channel
- no longer round output from `saturation(...)` function
- improve handling of newlines for `@media`, `@supports`, `@at-root`, placeholder selectors, unrelated style rules, and unknown @-rules
- arglists can be equal to comma separated lists
- throw error for invalid uses of `@charset`
- more robustly parse `@else if`, allowing escaped and uppercase characters
- resolve two `@extend` bugs -- one in which we would incorrectly emit `a b, a > b` as a selector, even though `a b` is a superselector of `a > b`, and a feature called "three-level extend loop", in which a stylesheet where `a` extends `b`, `b` extends `c`, and `c` extends `a` would fail to include all 3 selectors in certain places
- support compressed values for comma separated lists and numbers
- more robustly parse unknown @-rules

# 0.10.5

- support compressed output
- support new builtin functions `math.div`, `map.set`
- support the HWB colorspace and builtin functions `color.hwb`, `color.blackness`, `color.whiteness`
- `:is` pseudo selector is now considered an alias of `:matches` in `@extend`
- support `$keys...` argument in `map.merge`
- `%` now implements the modulo operation, rather than finding the remainder. this largely affects negative numbers
- fix parsing bug in which `/***/` in a selector would miss the closing `/`

# 0.10.4

- plain css `invert(..)` accepts numbers with any unit
- plain css imports (e.g. `@import url(foo)` or `@import "foo.css"`) are now emitted at the top of documents

# 0.10.3

- hyphen followed by interpolation is not treated as subtraction, e.g. `10-#{10}` => `10 -10` rather than `0`
- function arguments do not affect variables in outer scopes (fixes [#37](https://github.com/connorskees/grass/issues/37))
- improve error messages for NaN with units passed to builtin functions

# 0.10.2

- use `std::fs::OpenOptions` to open files ([#35](https://github.com/connorskees/grass/pull/35) by [@MidasLamb](https://github.com/MidasLamb))

# 0.10.1

- **implement `@use` and the module system**
- support the filter syntax for function arguments, e.g. `alpha(opacity=1)`
- disallow certain at-rules in functions, resolving several panics
- allow vendor-prefixed special CSS functions, e.g. `-webkit-calc(...)`
- allow decimal percent selectors inside `@keyframes`
- allow vendor-prefixed `@keyframes`
- resolve parsing bug for maps involving silent comments
- allow escaped `!` in selectors
- allow multiline comments in functions
- resolve several panics on malformed input when parsing bracketed lists
- support NaN in all contexts
- add support for unicode ranges
- recognize plain CSS imports beginning with `//`, e.g. `@import "//fonts.googleapis.com/css?family=Droid+Sans";`
- resolve integer overflows in `@for` when bounds were equal to `i32::MIN` and `i32::MAX`
- allow quoted strings in default function arguments

# 0.10.0

- bugfixes for `@media` query regressions
- bugfixes for maps, arglists, and `@each`
- implement string interning for identifiers and style properties
- implement spec-compliant variable scoping
- emit `@import` when importing `url(...)` or `*.css`
- resolve all panics for malformed `@import`
- various optimizations that now allow us to compile bootstrap 10% faster than `libsass`
- errors inside builtin functions use `inspect` to print values
- bugfixes for color and map equality (e.g. `red` == `#ff0000`)
- hide unimplemented command line flags
- implement CLI options for `--quiet`, `--load-path` ([#22](https://github.com/connorskees/grass/pull/22) by @JosephLing), `--no-charset`, `--stdin`, and `--no-unicode`
- use unicode characters in error messages by default
- allow comma separated `@import` statements ([#23](https://github.com/connorskees/grass/pull/23) by @JosephLing)
- implement and correctly parse `!optional` in `@extend`
- lazily evaluate `!default` variable values
- disallow interpolation in mixin and function names
- improve parsing for `@supports` and unknown at-rules

## Breaking

- functions now take an `Options` struct

# 0.9.5

A small release fixing potential build issues and improving documentation.

This release is not published to NPM due to [a bug](https://github.com/rustwasm/wasm-pack/issues/837)
in `wasm-pack`.

# 0.9.4

- implement `@keyframes`
- don't strip newlines following comments in selectors

# 0.9.3

- fix parsing bugs for empty bracketed lists
- partially implement inverse units
- remove all remaining `todo!()`s from binary and unary ops
- parse keywords case sensitively
- various optimizations that make bulma about _6x faster_ to compile

# 0.9.2

- implement builtin functions `min` and `max`
- bugfixes for `@extend` and `selector-unify`
- allow `@content` to take arguments
- bugfixes for `@content`, for example it will no longer infinitely recurse for chained mixins
- better support queries in `@media`
- bugfixes for `@media`
- add support for splats, e.g. `rgba([1, 2, 3, 4]...)`
- resolve a number of parsing bugs for `@for`, variable declarations, selectors, and maps
- completely rewrite how styles are evaluated, allowing short circuiting of values like `false and unit(foo)` and `if(true, foo, unit(foo)`

# 0.9.1

This release is largely focused on `@extend`, but it also resolves some regressions resulting from the new parser.

- **implement `@extend`**
- properly document new API
- MVP implementation of `@supports`
- fix regression in which `@at-root` would panic when placed after a ruleset
- fix regression related to `@mixin` and `@function` scoping when combined with outer, local variables
- remove most remaining `unwrap`s that could result in a panic

# 0.9.0

This release is focused on setting up the groundwork for implementing `@extend` as well
as being able to compile Bootstrap.

- implement all builtin selector functions
  - `selector-append`
  - `selector-extend`
  - `selector-nest`
  - `selector-parse`
  - `selector-replace`
  - `selector-unify`
  - `simple-selectors`
  - `is-superselector`
- implement builtin function `content-exists`
- allow `@import`, `@warn`, and `@debug` in all contexts, such as inside `@mixin`
- refactor control flow evaluation, resolving some issues blocking Bootstrap

#### Breaking Changes

- remove the `StyleSheet` struct in favor of freestanding functions, `from_string` and `from_path`

# 0.8.3

This release is largely focused on performance and robustness

- implement smallint optimization for numbers, making some benchmarks 50% faster
- remove `bimap` as a dependency for storing named colors in favor of an ad hoc, more specialized data structure
- remove _dozens_ of panics on malformed input
- use `beef::Cow` instead of `std::borrow::Cow`
- increase code coverage to 80%

# 0.8.2

This release contains significant (>10x) improvements for WASM speed.
Performance is now comparable to libsass bindings with `node-sass` as
well as `dart-sass` with dart2js. It is, however, roughly 4x slower than
native `grass`.
