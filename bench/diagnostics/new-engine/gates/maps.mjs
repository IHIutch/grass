// Compares the CSS and source maps of the projects in projects.txt with Dart
// Sass, printed normally and compressed.
// usage: maps.mjs CORPUS_DIR, as corpus.sh makes it, [project...]
import {execFile, execSync} from 'node:child_process';
import {createRequire} from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {promisify} from 'node:util';
import {decode, difference, read} from './fuzz/map.mjs';

const corpus = process.argv[2];
const binary = fileURLToPath(new URL('../target/spec/compare', import.meta.url));
const directory = process.env.SASS
  ?? execSync(`npx -y -p sass@1.109.0 -c 'dirname "$(realpath "$(which sass)")"'`, {encoding: 'utf8'}).trim();
const sass = createRequire(import.meta.url)(directory);
const only = process.argv.slice(3);
const projects = fs.readFileSync(new URL('projects.txt', import.meta.url), 'utf8').trim().split('\n')
  .map(line => line.split(' ')).filter(([name]) => !only.length || only.includes(name));
let failed = projects.length === 0;
for (const [name, folder, entry, load, style] of projects.flatMap(p => [[...p, 'expanded'], [...p, 'compressed']])) {
  const root = fs.realpathSync(path.join(corpus, folder));
  const ask = async what => (await promisify(execFile)(binary, [what, '--root', root, '--entry', entry, '--load-path', load,
    '--a', 'new', '--compressed', style === 'compressed' ? 'yes' : 'no'], {maxBuffer: 1 << 28})).stdout.replace(/\n$/, '');
  const asked = Promise.all(['map', 'css'].map(ask));
  const {css, sourceMap} = sass.compile(path.join(root, entry),
    {style, sourceMap: true, loadPaths: [path.join(root, load)], logger: sass.Logger.silent});
  const theirs = [sourceMap.sources.map(url => fileURLToPath(url)), sourceMap.mappings];
  const [map, ourCss] = await asked, ours = read(map);
  if (css !== ourCss) {
    failed = true;
    console.log(`${name}, ${style}: other CSS`);
  }
  const other = difference(ours, theirs);
  failed ||= other !== null;
  console.log(other ? `${name}, ${style}: Dart Sass maps ${other[0]}\n  the engine ${other[1]}`
    : `${name}, ${style}: ${decode(...ours).length} mappings, the same`);
}
if (!failed) console.log(`the CSS and source maps of ${projects.length} projects are those of Dart Sass`);
process.exit(failed ? 1 : 0);
