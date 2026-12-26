// Compares the npm package of the engine with `sass` where the recordings have nothing:
// options about messages, errors, and the valid Sass that the engine refuses.
// usage: node probe.mjs [PACKAGE_DIR]
import fs from 'node:fs';
import {createRequire} from 'node:module';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';

const work = fs.realpathSync(process.env.PARITY_WORK ?? path.join(os.homedir(), '.cache/grass-parity'));
const load = createRequire(import.meta.url);
const [sass, ours] = [path.join(work, 'dart/node_modules/sass'), path.resolve(process.argv[2] ?? fileURLToPath(new URL('../../new-engine/package', import.meta.url)))].map(load);
const scss = path.join(work, 'vite/node_modules/bootstrap/scss');
const at = url => ({url: new URL(url)});
const bootstrap = {...at('file:///project/main.scss'), loadPaths: [scss]};
const files = all => ({
  canonicalize: url => (url.replace(/^x:/, '') in all ? new URL(`x:${url.replace(/^x:/, '')}`) : null),
  load: url => ({contents: all[url.pathname], syntax: 'scss'}),
});
// Dart Sass gives 2 or 0 for the last value, for reasons of its own.
const refused = more => [`@use "x:lib" as *;\n${more}\na { b: $n; }`, {importers: [files({lib: '$n: 1 !default;'})]}];

const cases = {
  'warnings of Bootstrap': ['@import "bootstrap";', bootstrap],
  'all warnings of Bootstrap': ['@import "bootstrap";', {...bootstrap, verbose: true}],
  'without those of dependencies': ['@import "bootstrap"; a { b: if(true, 1, 2); c: 4px/2; }', {...bootstrap, quietDeps: true}],
  'without some kinds': ['@import "bootstrap";', {...bootstrap, silenceDeprecations: ['import', 'if-function']}],
  'without some kinds, all of the others': ['@import "bootstrap";', {...bootstrap, verbose: true, silenceDeprecations: ['import', 'if-function']}],
  'a warning of a dependency that is no deprecation': ['@use "x:lib";', {importers: [files({lib: '@warn "careful"; a { b: 1px/2; }'})], quietDeps: true}],
  'a mixin of a dependency': ['@use "x:lib"; @include lib.m { c: 1px/(1 + 1); }', {importers: [files({lib: '@mixin m { a { b: 1px/(1 + 1); @content; } }'})], quietDeps: true}],
  'an error in a dependency': ['@use "x:lib";', {importers: [files({lib: 'a { b: $c; }'})]}],
  'an error with two places': ['a { b: c } @media x { d { @extend a; } }', at('file:///project/main.scss')],
  'fatal warnings': ['@import "bootstrap";', {...bootstrap, verbose: true, fatalDeprecations: ['color-functions']}],
  'a warning that is fatal in a function': ['@function f($x) { @return $x/2; }\n@warn "w"; a { b: f(4px); }', {fatalDeprecations: ['slash-div']}],
  'an error in color': ['a { b: c } @media x { d { @extend a; } }', {...at('file:///project/main.scss'), alertColor: true, alertAscii: true}],
  'an error without a URL': ['a { b: $c; }', {}],
  'compressed with other characters': ['a { b: "é"; }', {style: 'compressed', sourceMap: true}],
  'without charset': ['a { b: "é"; }', {charset: false, sourceMap: true}],
  'an error of an importer': ['@use "x:lib";', {importers: [{canonicalize() { throw new Error('no network'); }, load() {}}]}],
  'valid Sass that the engine refuses, an @if': refused('x { $n: 1; a: $n; }\n$n: 0;\n@if true { $n: 2; }'),
  'valid Sass that the engine refuses, a loop': refused('$n: 0;\nx { $n: 1; a: $n; }\n@each $x in 1 2 { $n: $x; }'),
};
const plain = value => JSON.parse(JSON.stringify(value ?? null));
const spot = ({offset, line, column}) => ({offset, line, column});
const span = of => of && plain({url: of.url && String(of.url), start: spot(of.start), end: spot(of.end), text: of.text, context: of.context});
function run(of, [source, options]) {
  const said = [];
  const note = kind => (message, more) => said.push(plain({kind, message, id: more.deprecationType?.id, span: span(more.span), stack: more.stack}));
  try {
    const {css, loadedUrls, sourceMap} = of.compileString(source, {...options, logger: {warn: note('warn'), debug: note('debug')}});
    return {said, css, loadedUrls: loadedUrls.map(String), sourceMap: plain(sourceMap)};
  } catch (e) {
    return {said, error: {message: e.message, sassMessage: e.sassMessage, sassStack: e.sassStack, span: span(e.span)}};
  }
}
let wrong = 0;
for (const [name, input] of Object.entries(cases)) {
  const [a, b] = [sass, ours].map(of => run(of, input));
  const differs = ['css', 'loadedUrls', 'sourceMap', 'error', 'said'].filter(key => JSON.stringify(a[key]) !== JSON.stringify(b[key]));
  wrong += differs.length > 0;
  console.log(`${differs.length ? 'DIFFERS' : 'same   '} ${name} (${a.said.length} messages)`);
  for (const key of differs) {
    let [x, y] = [a[key], b[key]];
    if (Array.isArray(x) && x.length === y?.length) [x, y] = [x, y].map((of, _, both) => of[both[0].findIndex((one, i) => JSON.stringify(one) !== JSON.stringify(both[1][i]))]);
    console.log(`  ${key}\n    sass: ${JSON.stringify(x)?.slice(0, 400)}\n    ours: ${JSON.stringify(y)?.slice(0, 400)}`);
  }
}
console.log(`${Object.keys(cases).length - wrong} of ${Object.keys(cases).length} the same`);
