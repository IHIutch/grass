# The npm package around the engine

What someone gets who writes `"sass": "file:sass-1.109.0.tgz"` in their `package.json`: the JavaScript API and the command
`sass` of Dart Sass 1.109.0 with this engine: native in Node.js, and in WebAssembly in browsers, Cloudflare Workers and on systems
without a native build. A research package. It is not published.

Vite uses `sass-embedded` instead of this package, without saying so, if any package brings it into `node_modules`.
`npm ls sass-embedded` shows whether one does.

| File | What it does |
|---|---|
| [native](native/src) | The engine for JavaScript. `node.rs` is the addon for Node.js, made with [NAPI-RS](https://napi.rs/): a thread for each compile. `wasm.rs` is the border of the WebAssembly |
| [lib/engine.cjs](lib/engine.cjs) | Loads the addon for the system |
| [lib/disk.cjs](lib/disk.cjs) | Reads files for the WebAssembly in Node.js. The addon has [system.rs](native/src/system.rs) for that |
| [index.cjs](index.cjs), [index.mjs](index.mjs) | What Node.js loads |
| [browser.mjs](browser.mjs), [workers.mjs](workers.mjs) | What browsers and Cloudflare Workers load |
| [lib/api.cjs](lib/api.cjs) | The functions and classes of the API |
| [lib/platform.cjs](lib/platform.cjs) | What is not the same everywhere: filled by [lib/node.cjs](lib/node.cjs) or [lib/web.cjs](lib/web.cjs) |
| [lib/wasm.cjs](lib/wasm.cjs) | Runs compiles in WebAssembly, also with promises |
| [lib/options.cjs](lib/options.cjs), [lib/deprecations.cjs](lib/deprecations.cjs) | Check the arguments |
| [lib/answers.cjs](lib/answers.cjs) | Asks importers and calls functions |
| [lib/packages.cjs](lib/packages.cjs) | `NodePackageImporter`: finds the files of `pkg:` URLs |
| [lib/values.cjs](lib/values.cjs), [values.rs](native/src/values.rs) | Take the values of a call to JavaScript and back |
| [lib/value](lib/value) | The classes of Sass values, copied from `sass-embedded` with [copy-values.sh](copy-values.sh) |
| [lib/for-values.cjs](lib/for-values.cjs) | What those classes use from the rest of `sass-embedded` |
| [lib/sessions.cjs](lib/sessions.cjs) | Chooses which compile uses what an earlier one did |
| [lib/run.cjs](lib/run.cjs) | Runs compiles in Node.js, now or later |
| [lib/messages.cjs](lib/messages.cjs) | Errors and warnings |
| [types](types) | The types of `sass`, without what is missing here |

What is missing throws an error that names it: `new SassFunction()`, and the old API with `render`, `renderSync` and `types`.

## Systems

One package has all: seven addons of 2.3 to 2.6 MB and the WebAssembly. It has 9.4 MB to download and 19 MB unpacked, where `sass` has 5.9 MB unpacked.

| | Processor | What it needs |
|---|---|---|
| macOS | arm64, x64 | |
| Linux with glibc | x64, arm64 | glibc 2.17 of 2012; Node.js itself needs a newer one |
| Linux with musl, such as Alpine | x64, arm64 | `libgcc`, which Node.js needs too |
| Windows | x64 | No library of Microsoft |
| All others with Node.js, such as Windows on ARM | | The WebAssembly takes over, also if an addon doesn't load |

**In WebAssembly all works, also files on disk, but an edit costs a whole compile**, and all compiles share one core.
Nothing says so. With the environment variable `SASS_SHOW_ENGINE=1`, the package prints what it runs with. On Windows it
can't read from network drives (`\\server\folder`) there, and at most 16 compiles run at the same time, since each needs
10 to 20 MB. More of them wait.

[The workflow](../../../../.github/workflows/research-package.yml) builds all of it on GitHub and checks the packed file on each
system, with the oldest and the newest Node.js. It starts with a push to the branch that its first lines name, and with nothing else:

```bash
git push origin research/every-system   # all systems
git commit -m 'Fix paths

[only: windows]'                        # only those whose names start so; several with commas
gh run download RUN --name package      # the packed file, for a week
```

The addons stay in the cache of GitHub, so a run only builds again if [native](native), `build.sh` or the engine changed.

## The command `sass`

`npx sass`, or `sass` in a script of `package.json`, takes the same flags as that of the package `sass`, prints the same and
writes the same files: [165 of 165 situations](../../parity/README.md#the-command-line), which cover all 50 flags. [sass.js](sass.js) starts it, and
[lib/command](lib/command) has the rest. Medians on the same computer, with the start of Node.js:

| | This package | `sass` | `sass-embedded` |
|---|---:|---:|---:|
| `sass --version` | 25 ms | 127 ms | 49 ms |
| Bootstrap to a file, with a source map | 45 ms | 619 ms | 218 ms |
| An edit with `--watch`, from writing the file until the CSS is written | 43 ms | 330 ms | 224 ms |

- **Entries compile at the same time**, and what they print comes in their order.
- **`--watch` waits 25 ms after an edit**, in case more files follow. It has a compiler for all entries, so an edit only costs a rebuild.
- **`--watch` uses [chokidar](https://github.com/paulmillr/chokidar)**, which is loaded only then. `sass` uses `@parcel/watcher`
  instead if npm installed that, and then doesn't see edits of files behind symbolic links.
- **A file with an old date counts as an edit** if it is moved to where a stylesheet looks for it. `sass` compares dates and
  leaves the old CSS.
- **`--update` compiles to learn which files an entry loads**, and drops the CSS if none is newer.

What is not the same as with `sass`:

- `--trace` is accepted, but adds nothing to an error.
- With `--indented` and a file that ends in `.scss`, the warnings `fs-importer-cwd` are missing. With `--stdin` one can come twice.
- An error about a loaded file that isn't UTF-8 shows the place that loads it, not the place in the file.
- After an error, `--update` only knows the files up to that error. If a later one changes, it doesn't print the same error again.
- `--interactive` prints the prompt after a result instead of before, and words a few errors in another way.

## In browsers and Cloudflare Workers

`import * as sass from 'sass'` is all, in Vite and in `wrangler`, without a setting. Everything works that needs no files:
`compileString`, `compileStringAsync`, compilers, importers, functions, values, loggers and source maps. `compile`,
`compileAsync`, `loadPaths`, `findFileUrl` and `NodePackageImporter` throw an error that says so.

A page loads 0.68 MB of WebAssembly and 0.07 MB of JavaScript with gzip, where `sass` has 0.71 MB. Medians on the same
computer with all files in memory, `compileString` unless it says otherwise. `test/places/run.mjs --times` prints them.

| | Chromium 161 | Firefox 162 | WebKit 27.2 | Worker, whole request | Node.js 24 | native |
|---|---:|---:|---:|---:|---:|---:|
| First compile of one rule, after the page starts to load | 164 ms | 233 ms | 120 ms | | | |
| The same with `sass` | 129 ms | 284 ms | not measured | | | |
| Bootstrap for the first time, then again | 33, 11 ms | 27, 17 ms | 34, 10 ms | 42, 25 ms | 51, 12 ms | 7.8 ms |
| The same with `sass` | 309, 182 ms | 532, 376 ms | 349, 209 ms | doesn't work | 270 ms | |
| Bootstrap with promises | 11 ms | 20 ms | 11 ms | | 12 ms, without JSPI 49 ms | |
| The same with `sass` | 1,780 ms | 2,046 ms | not measured | doesn't work | | |
| USWDS | 55 ms | 84 ms | 52 ms | 87 ms | 58 ms | 39 ms |
| The same with `sass` | 3.6 s | 8.6 s | 2.1 s | doesn't work | 3.9 s | |
| USWDS with promises | 55 ms | 109 ms | 57 ms | | 58 ms, without JSPI 3.2 s | |

The memory of the WebAssembly is 25 MB with Bootstrap and 40 MB with USWDS, the same after 1 and 40 compiles. The process of
Node.js grows by 51 and 90 MB with Bootstrap, and by 203 and 446 MB with `sass`.

- **Where `sass` itself doesn't work, this does.** `sass` takes a Cloudflare Worker for Node.js or fails on `new Function`,
  and with settings that avoid both, on `Uri.base`. In browsers a text with a `file:` URL can't load anything with `sass`,
  since that looks for files first.
- **A compile can come before the WebAssembly.** The import starts to load it. `compileString` can't wait, so if it comes
  first, it loads the file at once and blocks the page for that time. `compileStringAsync` waits instead.
- **Promises need JSPI**, with which the browser keeps the stack of a compile that waits. Chromium, Firefox, WebKit, and
  Workers of today have it. Without it a compile starts over with the answers so far, up to 120 times for USWDS. It then
  asks importers in another order than `sass`, and sometimes for a file that turns out not to be needed. Functions only
  ever get the right values.
- **Each compile at the same time has WebAssembly of its own**, and so its own memory. After a crash, such as endless
  recursion, that one is thrown away.
- **Nothing is kept for the next compile.** An edit costs a whole compile, also with a compiler.
- **No wasm-bindgen.** Its JavaScript holds one instance for all, and compiles that wait need several. The border is five
  functions with JSON.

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
./build.sh                                    # the addon for this system, and engine.wasm; needs `rustup`
./build.sh x86_64-apple-darwin                # the addon for another system, or `wasm`
node test/installed.mjs PACKAGE.tgz           # what the workflow runs: installs it, then most checks below; --wasm without addons
test/in-linux.sh node:26-alpine WORK PACKAGE.tgz # the same in a container
node test/same.mjs DIRECTORY_OF_SASS          # about 2,500 cases with Dart Sass and with this package
node test/edits.mjs DIRECTORY_OF_SASS         # edits on disk, with compilers that stay
node test/life.mjs 20                         # programs that end, fail or wait while threads work
node test/beside.mjs DIRECTORY_OF_GRASS       # next to another addon with mimalloc, `ihiutch-grass@0.15.0`
node test/projects.mjs DIRECTORY_OF_SASS CORPUS # the fifteen projects of the engine; ../gates/corpus.sh fetches them
node test/same.mjs DIRECTORY_OF_SASS ./test/wasm.cjs # the same in WebAssembly, in Node.js
node test/memory.mjs DIRECTORY_OF_SASS CORPUS # three projects and 66 cases without files, in WebAssembly in Node.js
tsc --noEmit --strict --module nodenext --target esnext --typeRoots none test/types.mts
node ../../parity/js-api/run.mjs "$PWD"       # the tests of the API in sass-spec
node ../../parity/cli/run.mjs ./sass.js       # the 165 situations of the command, 35 s
node ../../parity/cli/times.mjs ./sass.js     # times of the command; without a program, of `sass` and `sass-embedded`
npm pack --pack-destination /tmp && node ../../parity/tools/use.mjs sass /tmp/sass-1.109.0.tgz # Vite, installed
node ../../parity/tools/use.mjs --functions sass /tmp/sass-1.109.0.tgz # the same with functions and pkg:
node test/places/run.mjs TOOLS CORPUS /tmp/sass-1.109.0.tgz # in browsers, a Worker and Node.js; --times for times
./copy-values.sh SASS_EMBEDDED_DIR SASS_DIR   # the classes of values of another version
```

[known.json](test/known.json) holds what the first test may find, with reasons. `ALL=1` shows it.
[../../parity](../../parity) has the tests with Vite, after its `setup.sh`. TOOLS is any directory outside of the repository
after `npm install vite@8.4.6 wrangler@4.177.0 playwright@1.66.1 && npx playwright install` in it. Workers run on this computer
only, without an account. With `node --experimental-wasm-jspi`, the two tests in Node.js wait for promises as browsers do.
