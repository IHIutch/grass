# What a drop-in replacement for Dart Sass needs around the compiler

A measurement for plan 014, taken on 2026-12-26. Dart Sass 1.109.0 (npm `sass`) decides what is
correct. The engine was the one at `ee6ccd7d` on `research/engine-lean`, which passes all 14,497 cases of
sass-spec. What had to be tried was tried in a scratch copy with a patch.

**Since plan 020 the engine has what this asks of it**, except for the valid Sass that it refuses, and since plan 021
[the npm package](../new-engine/package) does needs 1, 2, 4 to 10, 14 and 15, and since plan 022 also
12 and 13, and since plan 025 also 11, [the command `sass`](../new-engine/package#the-command-sass). The patch and the scratch package are gone. The text and the tables below still say what was measured with
them, and what was missing then. The last scratch package is in commit `92dffa71`.

**The design of the engine can stay.** Vite 8.4.6 and webpack 5 with sass-loader 17.2.0 already build and serve
a project with Bootstrap through a scratch package of the engine. After each of 12 edits they get the same
CSS, source maps, loaded files, warnings and errors as from Dart Sass. That took about 190 more lines in the
engine and 600 around it.

## Every need, by how many people would miss it

*Small* is up to about 300 lines, *medium* up to about 1,500, *large* is more. "Tried" means that it ran in the
scratch copy and gave what Dart Sass gives.

| | Need | Where | Size | In the engine today | Evidence |
|--:|---|---|---|---|---|
| 1 | Compile a text that has a URL and an importer of its own. Every build tool does this | engine | small | **An addition.** The entry must be a file, and only files from importers can ask an importer for their neighbors | Tried: 115 of 115 recorded compiles |
| 2 | Importers in JavaScript, also with promises. All tools pass them, and Vite always answers with promises | JavaScript layer | small | There. Each session runs on a thread of its own and waits | Tried: 61 of 70 tests without `pkg:`, 8 µs for a question |
| 3 | A package that installs on each platform, under the name `sass` | JavaScript layer | medium | – | Read: all four tools look for `sass` or `sass-embedded` by name |
| 4 | Errors with message, place and calls as data. Tools draw their error page with these | engine | small | **An addition.** They exist inside, but only come out as one text | Tried: 11 of 12 tests, 20 recorded errors |
| 5 | The list of loaded files, which tells tools what to watch | engine | small | **An addition** | Tried: 9 of 9 tests |
| 6 | Files read when needed, from `loadPaths` and next to a file | engine or native half of the package | small | **An addition.** All files must be in memory before | Tried both ways, see [Times](#times-and-memory) |
| 7 | Warnings as data, for a `logger` | engine | small | **An addition**, as for errors | Tried: 23 of 23 tests, and all 331 warnings of Bootstrap |
| 8 | `quietDeps` and `silenceDeprecations`. Projects with Bootstrap set both | engine | small | **An addition**, since the engine counts repeated warnings and stops at five | Tried with Bootstrap |
| 9 | Source maps, also with the text of the sources | JavaScript layer | small | There, except for the text, which the package adds | Tried: 3 of 3 tests |
| 10 | Fast rebuilds: a kept session for each entry | JavaScript layer | small | There, if the package can tell which session a compile belongs to | Tried, see [Kept sessions](#kept-sessions) |
| 11 | The command line `sass`, with `--watch` | command line | medium to large | Compiles and rebuilds only | [165 situations](#the-command-line) written down |
| 12 | Functions in JavaScript and Sass values: `sassOptions.functions` | JavaScript layer | large | There, for functions that answer at once. A promise can wait as in 2 | Not tried. 2,500 of the 3,099 tests, 2,191 of them about colors |
| 13 | `pkg:` URLs, `NodePackageImporter` | JavaScript layer | medium | There, as an importer | Not tried. 103 tests |
| 14 | `verbose`, `charset`, `fatalDeprecations`, `futureDeprecations`, the list of deprecations | engine and JavaScript layer | small | `verbose` is there. **An addition** for a fatal deprecation, which has to stop the compile where it happens | `verbose` and `charset` tried, the others not |
| 15 | Colors in messages for a terminal | engine | small | **An addition** | Read: `--color`, `alertColor` |
| 16 | WebAssembly, for platforms without a native build and for browsers | JavaScript layer | medium | There: it compiles without a change | Tried: 0.72 MB with gzip, 8.6 ms for Bootstrap |
| 17 | Tell the engine whether an importer looked at the file that loads | engine | small | **An addition.** Without it importers are asked a little more often | Read |
| 18 | Valid Sass that the engine refuses, [see below](#valid-sass-that-the-engine-refuses) | engine | small | **An addition** that existed before | Reproduced |
| 19 | Dart Sass 2 | engine | large | 13,231 of 14,227 cases | [See below](#dart-sass-2) |
| 20 | The old API: `render`, `renderSync` | JavaScript layer | large | – | 273 tests. No tool here calls it. Better not built |

### What must change in the engine

Only additions, in this order of use:

1. An entry that belongs to an importer: its text, its URL and its syntax.
2. The list of loaded files with the result.
3. Warnings, `@debug` and errors as data, next to the finished text.
4. `quietDeps`, `silenceDeprecations` and `fatalDeprecations`, because it counts the warnings.
5. Colors in messages.
6. Reading files from the disk as they are needed. This can also live in the native half of the package, since
   for the engine the disk is one more importer.
7. A way for an importer to say that it did not look at the file that loads.

1 to 4 were in the patch, without fatal deprecations. Now 1 to 5 and 7 are in the engine, which still passes all 14,497
cases.

**Not needed: a way for the engine to pause.** For a native package a waiting thread is enough. In WebAssembly it
depends on the platform: V8 can pause a compile for a promise (JSPI, behind a flag in Node.js 24), which costs
nothing. Without that, a worker can wait. Starting over with all answers so far works too, but it takes 292 ms
instead of 8.5 ms for Bootstrap.

## The smallest version that someone with Vite could switch to

An npm package that is installed under the name `sass`, so that no configuration changes:

```json
"devDependencies": {"sass": "npm:NAME@VERSION"}
```

It has `compileStringAsync`, `compileString`, `compileAsync`, `compile`, `initAsyncCompiler`, `initCompiler`,
`Exception`, `Logger` and `info`, with all options but `functions`. It keeps a session for each entry. It
clearly refuses `functions`, `pkg:` URLs and `render`. That is needs 1 to 10, and native builds for macOS, Linux and
Windows. The scratch package showed that nothing else is missing for Vite, and that
webpack worked with the same.

Two decisions for the user:

- **What `info` says.** sass-loader refuses a package whose `info` does not start with `dart-sass` or `sass-embedded`.
  Vite does not look. To work with webpack and Next.js it must start with `dart-sass`, a tab and a version; what
  follows can name this compiler.
- **The old API.** This suggests not to build it. gulp-sass 6 does not use it either. Older versions of the tools do.

## The plans that should follow

1. **Give the engine what a package needs**: additions 1 to 5 and 7 above. Measured by the replay, the probes and
   sass-spec. *Medium.*
2. **The first npm package, for Vite and webpack**: needs 2, 3, 6, 9 and 10, with files read on the native side.
   Measured by the groups "Compiling", "Importers", "Messages" and "Compilers" of the tests, and by Vite and webpack
   themselves. *Medium.*
3. **The rest of the JavaScript API**: values, functions, `pkg:`, the list of deprecations. The JavaScript half of
   `sass-embedded` is separate from its compiler and has the MIT license: 6,500 lines, which pass 3,082 tests and fail
   none. Most of the 2,500 tests of values and functions would come with it.
   *Large.*
4. **The command line**, measured by the 165 situations. *Medium to large.*
5. **WebAssembly for all other platforms**. *Medium.*

Before a release the user looks again at the valid Sass that is refused. Dart Sass 2 can wait for the signs below.

## Build tools

`tools/` puts a recorder in place of `sass` and lets the tools build a small project with Bootstrap 5.3.9, own files
and a Vue component. It also makes 12 edits on their dev servers. [tools/results/tools.csv](tools/results/tools.csv) has
everything they use. Next.js and Angular were read, not run.

| | Vite 8.4.6 | sass-loader 17.2.0 (webpack) | Next.js 16.5.3 | Angular 22.3.2 |
|---|---|---|---|---|
| Takes | `sass-embedded`, then `sass` | `sass-embedded`, then `sass` | `sass`, or what `sassOptions.implementation` names | its own copy, one exact version |
| Checks `info` | no | yes | yes | no |
| Calls | `initAsyncCompiler`, `compileStringAsync`, `dispose` | the same | `compileStringAsync` of the package | as Vite |
| Importers | own and in the list, always promises | in the list, also `findFileUrl` | in the list | own and in the list |
| Messages | none, so the package prints them | `logger` | `logger` | `logger` |
| Reads | `css`, `sourceMap`, `loadedUrls`; from an error `message`, `file`, `line`, `span`, `stack` and others, and sets fields | the same, and changes the map; `span` of an error | as sass-loader | also `sassMessage`, `sassStack` |
| Accepts version 2 | from 8.5, now in beta | yes | no | an open pull request |

What matters for a package:

- **Two compiles of the same entry run at the same time** in both tools, with the same text and options: Vite for a
  `<link>` and a script, webpack for two queries.
- **Two texts can have the same URL.** Every style block of a Vue component has that of the component.
- Every compile brings new importers, and nothing says which file changed or that an entry was compiled before.
- webpack passes no importer for the entry, so the package reads the files next to it from the disk itself.
- Vite adds options that Sass does not know, and puts fields on errors.

### Replaying them

`engine/replay.mjs` repeats the recorded compiles with new importers that give the recorded answers, as promises where
they were. They overlap as they did. **All 115 are the same as with `sass` 1.109.0** in CSS, source map, loaded files,
messages and errors ([engine/results/replay.csv](engine/results/replay.csv)). 81 were rebuilds. The others: 11 first
compiles, 20 with errors and 3 that started over to free memory. Five kinds of damage to the package were all noticed.

Then the tools themselves ran with the scratch package in place of `sass`: 55 of 55 results were the same. For an entry
with Bootstrap, Vite's dev server waited 27 ms at the median instead of 1.7 s, and webpack's 47 ms instead of 2.2 s,
with the recorder on. Half of these compiles repeat the one before. With an importer that answers from memory a whole
compile takes 8 ms, so most of the time left goes to the importers of the tools.

### Kept sessions

- **Which session?** The URL and the options are the same, and the text is the same as in the last compile or the most
  similar one. Nothing certain says so, but a wrong guess only costs time: every compile compares all texts and asks
  all importers again.
- **The same text while a session is busy** waits for it, and then nothing is left to do. Another text gets a session of
  its own. An importer that itself compiles the same text at the same URL and waits for it would wait forever; the
  package has to notice that.
- **When to drop one.** All of them at `dispose()`. Next.js and others never call that, so the package also needs a limit:
  drop those that were used least recently.
- **Memory.** About 9 MB for each entry with all of Bootstrap: 50 entries take 502 MB, and Dart Sass takes 337 MB after ten
  compiles in a row. One entry grows from 64 to 193 MB over 500 edits of a variable that everything uses, and then
  starts over. The engine gives everything back when a session ends (3 MB stay in use, however many there were). But the
  allocator of the scratch package keeps it for the process. The one of macOS gave back two thirds.
- A production build gains nothing from sessions. Recording costs about 10% of a compile there.

## Times and memory

Medians on one Apple computer, without PGO on either side, with Bootstrap 5.3.9. `engine/measure.mjs` and
`engine/times.mjs` print them. The [README of the npm package](../new-engine/package/README.md#times-and-memory) has its times.

| | Scratch package | `sass` 1.109.0 |
|---|---:|---:|
| `compileString`, files from the disk | 11.5 ms | 296 ms |
| `compileStringAsync`, files from the disk | 12.1 ms | 1,014 ms |
| The same with an importer that answers from memory, 174 questions | 7.7 ms | 1,013 ms |
| One question to an importer, at once and with a promise | 5.7 and 7.9 µs | 8.7 and 29.7 µs |
| Eight entries, one after the other and at once | 96 and 45 ms | 8,160 and 8,886 ms |
| An edit of a rule in the entry | 6.6 ms | 968 ms |
| An edit of `$spacer` | 8.7 ms | 999 ms |
| Memory after 1, 10 and 40 compiles in a row | 64, 79 and 90 MB | 218, 337 and 363 MB |
| The finished command | 9.6 ms | 587 ms, `sass-embedded` 198 ms |
| WebAssembly in Node.js | 8.6 ms | |

- **The scratch package looks for files in JavaScript, and that takes most of a rebuild.** In the engine the edit of a rule
  takes about 0.2 ms. The command finds and reads the same files in 1.5 ms. So the package should do it on the
  native side.
- The command: 1.8 ms to start a program, 1.5 ms for files, 5.4 ms in the engine and to print, 0.9 ms to end.
- Memory does not grow without end: 130 MB after 400 compiles.

## The JavaScript API

`js-api/run.mjs` scores any package with the 3,099 tests of sass-spec. `sass` passes 3,098 (the last one is a test of the
old API). `sass-embedded` passes all 3,082 that are meant for it. The scratch package passes 156, and what counts is where:

| Group | Tests | Scratch package |
|---|---:|---:|
| Compiling: files, loaded files, source maps, options, errors, promises | 51 | 50 |
| Messages: `logger` | 23 | 23 |
| Messages: silence, fatal, future | 21 | 7 |
| Messages: the list of deprecations | 32 | 0 |
| Compilers that stay | 26 | 7 |
| Importers, without `pkg:` | 70 | 61 |
| Importers: `pkg:` | 103 | 0 |
| Functions | 23 | 0 |
| Values | 2,477 | 5 |
| The old API | 273 | 3 |

What fails in the first six groups are checks of arguments, functions and options that the scratch package leaves
out. None of it needs more from the engine than the list above.

## The command line

`cli/run.mjs` runs a program in 165 situations, which cover all 50 flags of `sass --help`: exit codes, what it prints
and which files it writes. [cli/expected.json](cli/expected.json) has what Dart Sass does. The program of `sass-embedded` matches
151 and `sass` 2.3.0 matches 145 of the first 163.

Easy to miss: an error of usage goes to standard output with exit code 64, one in Sass gives 65, and a missing file 66.
After an error the CSS file shows the error, and with `--no-error-css` the old CSS file is deleted. Dart Sass warns about
files that are only found relative to the working directory (`fs-importer-cwd`). Not covered: colors in a real terminal,
symbolic links and Windows.

## Dart Sass 2

Versions 2.x (now 2.3.0) mostly turn deprecations into errors. The engine passes 13,231 of the 14,227 cases for 2.3.0
([dart-sass-2/results/failures-2.3.0.csv](dart-sass-2/results/failures-2.3.0.csv)). Of the 996 others, 600 are that `/` makes a list,
116 are about selectors and `@extend`, and the other 280 are 17 smaller changes. One build could follow both versions with a switch.

**Stay on 1.109.0 for now.** In the last week 1.2% of the downloads of `sass` were 2.x and 9.0% were 1.109
([dart-sass-2/results/npm.csv](dart-sass-2/results/npm.csv)). Bootstrap 5 tells its users to stay on 1.x. Move when one of these happens:
Next.js and Angular accept 2.x, Bootstrap 6 is released, or 2.x has a fifth of the downloads.

## Valid Sass that the engine refuses

Since `34f3c43f` the engine stops with an error here, and Dart Sass doesn't:

```scss
@use "library" as *; // has $n
.x { $n: 1; }        // a local $n in the same file
$n: 0;               // sets that of the library
@if true { $n: 2; }  // or in a loop
```

Dart Sass sets the `$n` of the library to 2 here. If the local one comes after `$n: 0`, it makes a local variable instead,
and the library keeps 0. It takes about 2,700 tokens to follow it in both. `engine/probe.mjs` shows both cases. It is rare, but the
error says that valid Sass is not supported, so the user looks at it again before a release.

## What this could not check

- Windows and Linux. Everything ran on one Mac. [The package](../new-engine/package/README.md#systems) is checked there now.
- Next.js, Angular and gulp-sass were read, not run. Parcel, Gatsby and esbuild were only checked for the versions they
  accept.
- Real projects. The one here is small, though it has all of Bootstrap.
- Functions in JavaScript, `pkg:` and fatal deprecations in the engine.
- WebAssembly in browsers, and with a worker that waits.
- Times inside the tools include the recorder.

## Running it again

Everything outside of git goes to `$PARITY_WORK`, or `~/.cache/grass-parity`. It takes about 2 GB. Each line is one
command; those that time something or build take the lock that other checks use.

```bash
./setup.sh                                        # sass-spec, the npm packages and the build tools
../new-engine/package/build.sh                    # the npm package, which is PACKAGE_DIR; needs `rustup`
node js-api/run.mjs PACKAGE_DIR [--failures]      # the score of any package with the API of `sass`
node cli/run.mjs PROGRAM [ARGUMENT...]            # the situations of the command line, for any program
node cli/run.mjs --save --expected FILE PROGRAM   # what a program does on Windows, to compare another with it there
lockf -k /tmp/grass-heavy.lock node cli/times.mjs [PROGRAM...] # Bootstrap to a file, and an edit with `--watch`
node tools/record.mjs && node tools/summarize.mjs # what Vite and webpack call
dart-sass-2/run.sh                                # sass-spec of 2.3.0 on the engine
node dart-sass-2/npm.mjs                          # downloads, and which versions the tools accept

node engine/replay.mjs [PACKAGE_DIR] [--show]     # the recorded compiles, against `sass`
node engine/probe.mjs [PACKAGE_DIR]               # options about messages, errors, refused Sass
lockf -k /tmp/grass-heavy.lock node engine/measure.mjs
engine/build.sh                                   # a scratch command and WebAssembly; needs Rust
lockf -k /tmp/grass-heavy.lock node engine/times.mjs

# Vite as someone uses it, with what npm installs: `sass`, `sass-embedded` or a file of `npm pack`
node tools/use.mjs sass FILE.tgz                  # what differs in builds, on the dev server, and in the terminal
node tools/use.mjs --functions sass FILE.tgz      # the same with functions and `pkg:` URLs
lockf -k /tmp/grass-heavy.lock node tools/use.mjs --times sass sass-embedded FILE.tgz

# Vite with any package and the recorder, and whether it got the same
PARITY_SASS=PACKAGE_DIR PARITY_RECORDINGS=DIR node tools/record.mjs vite-build vite-dev vite-dev-maps
node tools/compare.mjs $PARITY_WORK/recordings DIR
```
