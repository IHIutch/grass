// Compiles three projects from memory in WebAssembly, and all that places/cases.mjs
// has, and compares it with Dart Sass:
//   node test/memory.mjs DIRECTORY_OF_SASS CORPUS
// With `--experimental-wasm-jspi`, Node.js waits for promises. Without, compiles start over.
import fs from 'node:fs';
import {createRequire} from 'node:module';
import path from 'node:path';
import {checks, project, results} from './places/cases.mjs';

const [directory, corpus] = process.argv.slice(2);
const require = createRequire(import.meta.url);
const [sass, ours] = [path.resolve(directory), './wasm.cjs'].map(name => require(name));

/** The Sass files of a directory, by path. */
export function read(directory) {
  const names = fs.readdirSync(directory, {recursive: true}).filter(name => /\.(scss|sass|css)$/.test(name) && !name.includes('node_modules'));
  return Object.fromEntries(names.map(name => [name, fs.readFileSync(path.join(directory, name), 'utf8')]));
}

const say = (name, isSame) => {
  console.log(`${isSame ? 'ok   ' : 'WRONG'} ${name}`);
  if (!isSame) process.exitCode = 1;
};
console.log(typeof WebAssembly.Suspending === 'function' ? 'JSPI' : 'compiles start over');
for (const [name, folder, entry] of [
  ['Bootstrap', 'bootstrap/scss', '@import "bootstrap"'],
  ['Bulma', 'bulma', '@use "bulma"'],
]) {
  const files = read(path.join(corpus, folder));
  for (const later of [undefined, () => undefined]) {
    const [theirs, mine] = [await project(sass, files, entry, later), await project(ours, files, entry, later)];
    say(`${name}${later ? ' with promises' : ''}, ${JSON.parse(mine).css.length} bytes`, theirs === mine);
  }
}
// Elsewhere messages go to the console, where the cases look.
const {write} = process.stderr;
process.stderr.write = text => console.error(String(text).replace(/\n$/, ''));
const files = read(path.join(corpus, 'uswds/packages'));
const theirs = await results(sass, files);
const mine = await results(ours, files);
process.stderr.write = write;
// These need files, which `sass` has here.
const onDisk = ['compile()', 'compileAsync()', 'NodePackageImporter'];
for (const name of Object.keys(theirs).filter(name => !onDisk.includes(name))) {
  if (theirs[name] !== mine[name]) console.log(`${theirs[name].slice(0, 1500)}\n${mine[name].slice(0, 1500)}`);
  if (theirs[name] !== mine[name] || name.startsWith('USWDS')) say(name, theirs[name] === mine[name]);
}
const wrong = await checks(ours);
say(`${Object.keys(theirs).length} cases, and ${wrong.join('; ') || 'errors and crashes'}`, wrong.length === 0);
