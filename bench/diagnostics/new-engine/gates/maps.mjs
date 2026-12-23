// Compares the source maps of the three projects with Dart Sass, and their
// compressed CSS with its map.
// usage: maps.mjs CORPUS_DIR
import {execFile, execSync} from 'node:child_process';
import {createRequire} from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {promisify} from 'node:util';
import {decode, difference, read} from './fuzz/map.mjs';

const corpus = fs.realpathSync(process.argv[2]);
const binary = fileURLToPath(new URL('../target/release/compare', import.meta.url));
const directory = process.env.SASS
  ?? execSync(`npx -y -p sass@1.101.0 -c 'dirname "$(realpath "$(which sass)")"'`, {encoding: 'utf8'}).trim();
const sass = createRequire(import.meta.url)(directory);
const projects = [
  ['Bootstrap', 'bootstrap/scss', 'bootstrap.scss', '.'],
  ['Bulma', 'bulma', 'bulma.scss', '.'],
  ['Grafana', 'grafana', 'public/sass/grafana.dark.scss', 'public/sass'],
];
let failed = false;
for (const [name, folder, entry, load, style] of projects.flatMap(p => [[...p, 'expanded'], [...p, 'compressed']])) {
  const root = path.join(corpus, folder);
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
if (!failed) console.log('the source maps and compressed CSS of three projects are those of Dart Sass');
process.exit(failed ? 1 : 0);
