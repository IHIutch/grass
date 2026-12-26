// Compiles three projects from memory in WebAssembly, and all that places/cases.mjs
// has, and compares it with Dart Sass:
//   node test/memory.mjs DIRECTORY_OF_SASS CORPUS
// With `--experimental-wasm-jspi`, Node.js waits for promises. Without, compiles start over.
import {createRequire} from 'node:module';
import path from 'node:path';
import {checks, project, results} from './places/cases.mjs';
import {projects} from './places/files.mjs';

const [directory, corpus] = process.argv.slice(2);
const require = createRequire(import.meta.url);
const [sass, ours] = [path.resolve(directory), './wasm.cjs'].map(name => require(name));

const say = (name, isSame) => {
  console.log(`${isSame ? 'ok   ' : 'WRONG'} ${name}`);
  if (!isSame) process.exitCode = 1;
};
console.log(typeof WebAssembly.Suspending === 'function' ? 'JSPI' : 'compiles start over');
const {USWDS, ...others} = projects(corpus);
for (const [name, {files, entry}] of Object.entries(others)) {
  for (const later of [undefined, () => undefined]) {
    const [theirs, mine] = [await project(sass, files, entry, later), await project(ours, files, entry, later)];
    say(`${name}${later ? ' with promises' : ''}, ${JSON.parse(mine).css.length} bytes`, theirs === mine);
  }
}
// Elsewhere messages go to the console, where the cases look.
const {write} = process.stderr;
process.stderr.write = text => console.error(String(text).replace(/\n$/, ''));
const theirs = await results(sass, USWDS);
const mine = await results(ours, USWDS);
process.stderr.write = write;
// These need files, which `sass` has here.
for (const name of Object.keys(theirs).filter(name => !/^compile(Async)?\(\)$/.test(name))) {
  if (theirs[name] !== mine[name]) console.log(`${theirs[name].slice(0, 1500)}\n${mine[name].slice(0, 1500)}`);
  if (theirs[name] !== mine[name] || name.startsWith('USWDS')) say(name, theirs[name] === mine[name]);
}
const wrong = await checks(ours, USWDS);
say(`${Object.keys(theirs).length} cases, and ${wrong.join('; ') || 'errors and crashes'}`, wrong.length === 0);
