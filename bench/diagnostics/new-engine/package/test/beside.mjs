// Loads this package and another addon with the same allocator into one process,
// in both orders, and compiles 200 times with both:
//   node test/beside.mjs DIRECTORY_OF_GRASS [PACKAGE]
// The other one is `ihiutch-grass@0.15.0`, whose mimalloc 3 keeps its data in
// fixed places of each thread on macOS.
import {spawnSync} from 'node:child_process';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';

const own = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const [grass, ours] = [process.argv[2], process.argv[3] ?? own].map(name => path.resolve(name));
const load = {
  ours: `await import(${JSON.stringify(pathToFileURL(path.join(ours, 'index.mjs')).href)})`,
  grass: `await import(${JSON.stringify(pathToFileURL(path.join(grass, 'index.js')).href)})`,
};
const program = (first, second) => `
const loaded = {};
loaded.${first} = ${load[first]};
loaded.${second} = ${load[second]};
const text = '@use "sass:list"; @for $i from 1 through 400 { .a-#{$i} { width: 1px * $i; b: list.join(a b, "#{$i}"); } } .b { @extend .a-3; }';
const seen = new Set();
for (let i = 0; i < 200; i++) {
  const all = [loaded.grass.compileString(text), loaded.ours.compileString(text)];
  all.push(...(await Promise.all([loaded.ours, loaded.grass, loaded.ours].map(of => of.compileStringAsync(text)))));
  all.forEach(({css}) => seen.add(css.trim()));
}
console.log(seen.size === 1 && [...seen][0].includes('width: 400px') ? 'right' : seen.size + ' different results');
process.exit(0);`;

for (const order of [['grass', 'ours'], ['ours', 'grass']]) {
  const child = spawnSync(process.execPath, ['--input-type=module', '-e', program(...order)], {encoding: 'utf8', timeout: 120_000});
  const result = child.signal ?? (child.status === 0 ? child.stdout.trim() : child.stderr.trim().slice(-500));
  console.log(`${order.join(' and then ')}: ${result}`);
  if (result !== 'right') process.exitCode = 1;
}
