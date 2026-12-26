# The npm package around the engine

What someone gets who writes `"sass": "file:sass-1.109.0.tgz"` in their `package.json`: the JavaScript API of Dart Sass
1.109.0 with this engine. A research package for one system at a time. It is not published.

| File | What it does |
|---|---|
| [native](native/src) | The addon for Node.js, made with [NAPI-RS](https://napi.rs/): a thread for each compile, and files on disk |
| [index.cjs](index.cjs) | The functions and classes of the API |
| [lib/options.cjs](lib/options.cjs), [lib/deprecations.cjs](lib/deprecations.cjs) | Check the arguments |
| [lib/answers.cjs](lib/answers.cjs) | Asks importers and calls functions |
| [lib/packages.cjs](lib/packages.cjs) | `NodePackageImporter`: finds the files of `pkg:` URLs |
| [lib/values.cjs](lib/values.cjs), [values.rs](native/src/values.rs) | Take the values of a call to JavaScript and back |
| [lib/value](lib/value) | The classes of Sass values, copied from `sass-embedded` with [copy-values.sh](copy-values.sh) |
| [lib/for-values.cjs](lib/for-values.cjs) | What those classes use from the rest of `sass-embedded` |
| [lib/sessions.cjs](lib/sessions.cjs) | Chooses which compile uses what an earlier one did |
| [lib/run.cjs](lib/run.cjs) | Runs compiles, now or later |
| [lib/messages.cjs](lib/messages.cjs) | Errors and warnings |
| [types](types) | The types of `sass`, without what is missing here |

What is missing throws an error that names it: `new SassFunction()`, and the old API with `render`, `renderSync` and `types`.

## Times and memory

With Bootstrap 5.3.9 on one Apple computer with 10 cores, medians, without profile-guided optimization.
[measure.mjs](../../parity/engine/measure.mjs) and `use.mjs --times` print them.

| | This package | `sass-embedded` 1.109.0 | `sass` 1.109.0 |
|---|---:|---:|---:|
| Loading the package with `require`, and with `import` | 4, 17 ms | 72, 73 ms | 96, 98 ms |
| A whole compile, `compileString` | 7.5 ms | 204 ms | 282 ms |
| The same, `compileStringAsync` | 7.4 ms | 184 ms | 989 ms |
| The same with an importer that answers from memory with promises | 7.4 ms | 187 ms | 978 ms |
| One question to an importer, at once and with a promise | 6.0, 8.5 µs | 88, 55 µs | 6.2, 26 µs |
| One call of a function with a number, and with a list of 100 | 6.8, 68 µs | 60, 159 µs | 1.1, 3 µs |
| Eight entries, one after the other and at once | 62, 13 ms | 1,478, 280 ms | 7,848, 9,291 ms |
| An edit of a rule in the entry | 2.5 ms | 155 ms | 982 ms |
| An edit of `$spacer`, which much depends on | 4.3 ms | 158 ms | 971 ms |
| A stylesheet of one rule | 0.07 ms | 24 ms | 0.19 ms |
| **Vite's dev server**, from writing an edited file until the page has the style | 180 ms | 330 ms | 1,100 ms |
| Of that after Vite saw the edit | 63 ms | 215 ms | 995 ms |
| Memory after 1, 10 and 40 whole compiles | 23, 24, 21 MB | 38, 40, 42 MB | 195, 243, 248 MB |
| Memory of a compiler after 1, 10 and 50 entries with an edit each | 29, 105, 200 MB | 108, 96, 100 MB | 272, 282, 331 MB |
| After its `dispose()` | 33 MB | 43 MB | 331 MB |

- **What is left in Vite is mostly Vite.** It takes about 115 ms to see an edit. Of the 63 ms after that a compile takes
  32, and 26 of them are Vite's own importers, which read and rewrite 90 files each time. The rest works on the CSS.
- **A call of a function costs more than in `sass`**, since its values go to another thread and back: 7 µs, and 0.6 µs for each
  value in a list. That is felt from about a thousand calls on.
- `sass-embedded` starts a process for each compile without a compiler. This package needs none.

## Choices

- **Only compilers keep sessions** (`initCompiler`, `initAsyncCompiler`), as only they end. Plain functions compile all.
- **The second compile of an entry starts its session.** A production build compiles each entry once, so it pays nothing:
  +0.2%, where sessions from the first compile on cost 11%. The price is that the first edit takes a whole compile.
- **Which session?** One with the same URL and options that is idle and shares more than half of the lines of the text.
  A wrong choice costs time only: each compile compares all files again and asks all importers.
- **Two sessions for one entry**, since Vite compiles it twice at once for a `<link>` and a script. An edit then takes 4 ms
  for both, and 10 with one session.
- **A limit of 256 MB**, estimated from the size of the texts and the CSS. Whoever was used least recently goes first.
- **As many compiles at once as there are cores.** Those that wait for a promise don't count, so they can't block others.
- **The allocator is mimalloc.** That of macOS makes compiles 20% slower. On macOS it is version 2: version 3 keeps its data in
  two fixed places of each thread, so two addons that contain it overwrite each other, and Node.js crashes.

- **The classes of values are those of `sass-embedded`**, which has the MIT license. The lines that load two other files are
  changed, and one that made `change({alpha: 0.5})` of a color print a deprecation. Where else they differ from `sass`, this
  package does too: deprecations like that of `color.red` go to the console, not to the `logger`, and without the place in
  the stylesheet.
- **Nobody pays for the classes without functions.** `require` loads them when someone asks for the first one. `import`
  can't wait for that, so it always loads them.
- **A value goes to JavaScript as one flat list** with those of the whole call, not as an object for each.
- **Messages call a file by the URL that loaded it**, such as `pkg:library/_colors.scss`, only where `sass` does: if no importer
  looked at the URL of the stylesheet that loads it. `NodePackageImporter` always looks, so that is only for a text
  without a `url`. Otherwise a message has the path.
- **`package.json` files are read again in each compile**, so an edit or an `npm install` counts at once.

## Commands

```bash
./build.sh                                    # engine.node for this system
node test/same.mjs DIRECTORY_OF_SASS          # about 2,500 cases with Dart Sass and with this package
node test/edits.mjs DIRECTORY_OF_SASS         # edits on disk, with compilers that stay
node test/life.mjs 20                         # programs that end, fail or wait while threads work
node test/beside.mjs DIRECTORY_OF_GRASS       # next to another addon with mimalloc, `ihiutch-grass@0.15.0`
node test/projects.mjs DIRECTORY_OF_SASS CORPUS # the fifteen projects of the engine
tsc --noEmit --strict --module nodenext --target esnext --typeRoots none test/types.mts
node ../../parity/js-api/run.mjs "$PWD"       # the tests of the API in sass-spec
npm pack --pack-destination /tmp && node ../../parity/tools/use.mjs sass /tmp/sass-1.109.0.tgz # Vite, installed
node ../../parity/tools/use.mjs --functions sass /tmp/sass-1.109.0.tgz # the same with functions and pkg:
./copy-values.sh SASS_EMBEDDED_DIR SASS_DIR   # the classes of values of another version
```

[known.json](test/known.json) holds what the first test may find, with reasons. `ALL=1` shows it.
[../../parity](../../parity) has the tests with Vite, after its `setup.sh`.
