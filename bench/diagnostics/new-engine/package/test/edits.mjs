// Edits files on disk and compiles after each edit, with compilers that stay and
// with Dart Sass, which has to give the same:
//   node test/edits.mjs DIRECTORY_OF_SASS [PACKAGE]
import {subscribe} from 'node:diagnostics_channel';
import fs from 'node:fs';
import {createRequire} from 'node:module';
import os from 'node:os';
import path from 'node:path';
import {pathToFileURL} from 'node:url';
import {isDeepStrictEqual} from 'node:util';

const require = createRequire(import.meta.url);
const sass = require(path.resolve(process.argv[2]));
const ours = require(path.resolve(process.argv[3] ?? path.join(import.meta.dirname, '..')));
const directory = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'edits~'));
process.on('exit', () => {
  // Windows keeps the directory that a program is in.
  process.chdir('/');
  fs.rmSync(directory, {recursive: true});
});
process.chdir(directory);

const main = '@use "colors";\n@use "theme/buttons";\n@import "old";\n.main {\n  color: colors.$one;\n}\n';
const start = {
  'main.scss': main,
  'lib/_colors.scss': '$one: red !default;\n$two: blue;\n',
  'lib/theme/_buttons.scss': '@use "../colors";\n.button { color: colors.$two; }\n',
  'lib/_old.scss': '.old { color: $c; }\n'.replace('$c', 'green'),
  'lib/_size.scss': '$start: size(2);\n@function twice($x) { @return size($x, $by: 2) * 2; }\n@mixin m { width: size(3); }\n',
};
const edits = {
  start,
  'a variable': {'lib/_colors.scss': '$one: pink !default;\n$two: blue;\n'},
  'the same again': {'lib/_colors.scss': '$one: pink !default;\n$two: blue;\n'},
  'the entry': {'main.scss': `${main}.more { a: b; }\n`},
  'a second file of that name': {'lib/theme/buttons.scss': '.second { a: b; }\n'},
  'without the first one': {'lib/theme/_buttons.scss': null},
  'in the other syntax': {'lib/theme/buttons.scss': null, 'lib/theme/_buttons.sass': '.sass\n  a: b\n'},
  'a directory instead': {'lib/theme/_buttons.sass': null, 'lib/theme/buttons/_index.scss': '.index { a: b; }\n'},
  'a file before the directory': {'lib/theme/buttons.css': '.css { a: b; }\n'},
  'only for @import': {'lib/_old.import.scss': '.import-only { a: b; }\n'},
  'nearer than the load path': {'_colors.scss': '$one: gold;\n'},
  'not any more': {'_colors.scss': null},
  'an error': {'lib/_colors.scss': '$one: pink !default;\n$two: \n'},
  'its repair': {'lib/_colors.scss': '$one: pink;\n$two: black;\n@warn "careful";\n'},
  'a file gone': {'lib/_old.scss': null, 'lib/_old.import.scss': null},
  'the entry gone': {'main.scss': null},
  'a package': {'node_modules/p/package.json': '{"sass": "a.scss"}', 'node_modules/p/a.scss': 'a { b: a; }', 'node_modules/p/_b.scss': '@warn b;'},
  'its file': {'node_modules/p/a.scss': 'a { b: more; }'},
  'another field': {'node_modules/p/package.json': '{"style": "_b.scss"}'},
  'its exports': {'node_modules/p/package.json': '{"exports": {"default": "./c.scss"}}'},
  'the file for them': {'node_modules/p/c.scss': '@use "b"; c { d: e; }'},
  'the start': {...start, 'lib/theme/buttons.css': null, 'lib/theme/buttons/_index.scss': null},
};

const looks = {
  compile: (compile, options) => compile('main.scss', options),
  'compile from the load path': (compile, options) => compile(`${directory}/main.scss`, {...options, style: 'compressed'}),
};
const texts = {
  compileString: (compile, options) => compile(fs.readFileSync('main.scss', 'utf8'), {...options, url: pathToFileURL('main.scss')}),
  findFileUrl: (compile, {loadPaths, ...options}) => {
    const findFileUrl = url => pathToFileURL(path.join(directory, 'lib', url));
    return compile(fs.readFileSync('main.scss', 'utf8'), {...options, importers: [{findFileUrl}]});
  },
  packages: (compile, {loadPaths, ...options}, sass) =>
    compile('@use "pkg:p"; .after { a: b; }', {...options, importers: [new sass.NodePackageImporter(directory)]}),
  'packages from a file': (compile, {loadPaths, ...options}, sass) => {
    const [url, importers] = [pathToFileURL('other.scss'), [new sass.NodePackageImporter(directory)]];
    return compile('@use "pkg:p"; .after { a: b; }', {...options, url, importers});
  },
  // Its functions answer something else after each edit, or fail.
  functions: (compile, options, {SassNumber, SassList}) => {
    const size = ([x, more]) => {
      if (step % 5 === 3) throw new Error('no size');
      const by = more.keywords.get('by')?.assertNumber().value ?? 1;
      return new SassNumber(x.assertNumber().value * by * (1 + (step >> 1)), 'px');
    };
    const later = step % 2 && compile.name.includes('Async');
    const all = {'size($x, $more...)': later ? async args => size(args) : size, 'same($x)': ([x]) => x, 'list()': () => new SassList(Array(step % 3).fill(new SassNumber(step)))};
    const uses = '.now { a: size(1); b: s.twice(1); c: s.$start; d: inspect(list()); e: same(#F00 1/2); f: call(same(get-function("twice", $module: "s")), 5); @include s.m; }';
    const url = pathToFileURL('functions.scss');
    return compile(`@use "size" as s;\n${fs.readFileSync('main.scss', 'utf8')}${uses}`, {...options, url, functions: all});
  },
};

/** How many edits there were. */
let step = 0;

async function look(compile) {
  const said = [];
  const logger = {warn: (message, {stack}) => said.push([message, stack]), debug: () => {}};
  const options = {loadPaths: ['lib'], logger, sourceMap: true, sourceMapIncludeSources: true};
  try {
    const {css, loadedUrls, sourceMap} = await compile(options);
    return {css, loadedUrls: loadedUrls.map(String), sourceMap, said};
  } catch (error) {
    return {error: error.message, said};
  }
}

let work;
let rebuilds = 0;
subscribe('sass:compile', done => (work = done));
const compilers = [ours.initCompiler(), await ours.initAsyncCompiler()];
let [same, wrong] = [0, 0];
for (const [name, files] of Object.entries(edits)) {
  step++;
  for (const [file, text] of Object.entries(files)) {
    if (text === null) fs.rmSync(file, {force: true});
    else fs.mkdirSync(path.dirname(file), {recursive: true}), fs.writeFileSync(file, text);
  }
  for (const [all, now, later] of [[looks, 'compile', 'compileAsync'], [texts, 'compileString', 'compileStringAsync']]) {
    for (const [how, run] of Object.entries(all)) {
      const expected = await look(options => run(sass[now], options, sass));
      // Twice, so that a session starts at once.
      for (const [compiler, method] of [[compilers[0], now], [compilers[1], later], [compilers[0], now]]) {
        work = undefined;
        const got = await look(options => run(compiler[method].bind(compiler), options, ours));
        if (work && !work.whole && work.statements) rebuilds++;
        // An error of the file system says less later. Dart Sass can say more, as it knows the
        // long name of a folder from before the file was gone.
        const isShorter = expected.error?.endsWith(`main.scss: ${got.error?.replace('main.scss: ', '')}`);
        const isSame = isDeepStrictEqual(got, expected) || isShorter;
        if (isSame) same++;
        else if (wrong++ < 10) console.log(`## ${name}, ${how}, ${method}\n  ${JSON.stringify(expected)}\n  ${JSON.stringify(got)}`);
      }
    }
  }
}
await Promise.all(compilers.map(compiler => compiler.dispose()));
console.log({same, wrong, rebuilds});
process.exitCode = wrong > 0 ? 1 : 0;
