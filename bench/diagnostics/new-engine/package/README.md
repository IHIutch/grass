# The npm package around the engine

What someone gets who writes `"sass": "file:sass-1.109.0.tgz"` in their `package.json`: the JavaScript API of Dart Sass
1.109.0 with this engine. A research package for one system at a time. It is not published.

| File | What it does |
|---|---|
| [native](native/src) | The addon for Node.js, made with [NAPI-RS](https://napi.rs/): a thread for each compile, and files on disk |
| [index.cjs](index.cjs) | The functions and classes of the API |
| [lib/options.cjs](lib/options.cjs), [lib/deprecations.cjs](lib/deprecations.cjs) | Check the arguments |
| [lib/answers.cjs](lib/answers.cjs) | Asks importers |
| [lib/sessions.cjs](lib/sessions.cjs) | Chooses which compile uses what an earlier one did |
| [lib/run.cjs](lib/run.cjs) | Runs compiles, now or later |
| [lib/messages.cjs](lib/messages.cjs) | Errors and warnings |
| [types](types) | The types of `sass`, without what is missing here |

What is missing throws an error that names it: the option `functions`, `NodePackageImporter`, all classes of values, and
the old API with `render`.

## Commands

```bash
./build.sh                                    # engine.node for this system
node test/same.mjs DIRECTORY_OF_SASS          # about 480 cases with Dart Sass and with this package
node test/edits.mjs DIRECTORY_OF_SASS         # edits on disk, with compilers that stay
node test/life.mjs 20                         # programs that end, fail or wait while threads work
node test/projects.mjs DIRECTORY_OF_SASS CORPUS # the fifteen projects of the engine
tsc --noEmit --strict --module nodenext --target esnext --typeRoots none test/types.mts
node ../../parity/js-api/run.mjs "$PWD"       # the tests of the API in sass-spec
npm pack && node ../../parity/tools/use.mjs sass sass-1.109.0.tgz # Vite with the installed file
```

[known.json](test/known.json) holds what the first test may find, with reasons. `ALL=1` shows it.
[../../parity](../../parity) has the tests with Vite, after its `setup.sh`.
