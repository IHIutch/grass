// Compares the source maps of the three projects with Dart Sass.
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
for (const [name, folder, entry, load] of projects) {
  const root = path.join(corpus, folder);
  const asked = promisify(execFile)(binary, ['map', '--root', root, '--entry', entry, '--load-path', load, '--a', 'new'],
    {maxBuffer: 1 << 28});
  const {sourceMap} = sass.compile(path.join(root, entry),
    {sourceMap: true, loadPaths: [path.join(root, load)], logger: sass.Logger.silent});
  const theirs = [sourceMap.sources.map(url => fileURLToPath(url)), sourceMap.mappings];
  const ours = read((await asked).stdout.replace(/\n$/, ''));
  const other = difference(ours, theirs);
  failed ||= other !== null;
  console.log(other ? `${name}: Dart Sass maps ${other[0]}\n  the engine ${other[1]}`
    : `${name}: ${decode(...ours).length} mappings, the same`);
}
if (!failed) console.log('the source maps of three projects are those of Dart Sass');
process.exit(failed ? 1 : 0);
